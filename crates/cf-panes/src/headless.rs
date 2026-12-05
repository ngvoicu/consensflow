//! The headless pane host, and what the window's shares with it: the pane
//! handlers (here over stdin and stdout instead of a webview), the drain on the
//! way out, and the frame limit and paste timing both are built with. The headless
//! host tells the exits of the windows it ends as it stops; the window's quit does not.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cf_bridge::{Bridge, BridgeBuilder};
use cf_proto::bridge::Role;
use serde_json::json;

use crate::arbiter::{EnterTiming, InputArbiter};
use crate::input_queue::InputQueue;
use crate::output_hub::{OutputHub, PaneOutputMessage};
use crate::pane_handlers::{register_pane_handlers, register_typed};
use crate::pty::{PaneError, PaneKey, PaneTable};

/// The largest frame the pane host's bridge carries; one over it is refused.
pub const MAX_FRAME_BYTES: usize = cf_proto::bridge::HOST_DAEMON_MAX_FRAME_BYTES;
/// A paste's Enter goes once the window has drawn it and then printed
/// nothing for 120 ms, never sooner than 10 ms, at 2 s whatever it drew. A
/// fixed 10 ms was a Mac's speed: through Windows' ConPTY the paste was still
/// going in when its Enter came, and Devin took the Enter into it; and 120 ms
/// of silence was not enough either, since Devin reads a long paste silently
/// before it draws it. A window whose harness declared how it reads a paste
/// ([`cf_proto::panes::SilentPaste`]) has a delivery's Enter wait the longer of this and
/// that, for the paste's length: one that redraws while it reads never goes quiet for
/// 120 ms, and a long brief was still being read at 2 s (T-1127).
pub const ENTER: EnterTiming = EnterTiming {
    least_ms: 10,
    drawn_after_ms: 0,
    quiet_ms: 120,
    most_ms: 2_000,
};

/// How long a host that has ended every window waits for their exits to be told, before
/// it closes its output. An exit is told a moment after the close that ended its window:
/// when the window's output has ended (the terminal's last bytes are read for a second at
/// most) and its program's status is read (a second at most), which is a fraction of a
/// second when the program has gone. The bound is those two and a second more. A rig
/// gives a host five seconds to stop, and a close that looks at what a window left runs
/// two seconds of that; an exit not told by then is not told (the host is gone), for
/// what holds it back (a program that cannot be proven gone, whose proof is waited for up
/// to thirty seconds; a peer that reads nothing) will not end within a stop's time.
pub const FAREWELL: Duration = Duration::from_secs(3);

/// How long what the host told is given to be written, once it has nothing more to say: a
/// peer that reads, or is gone, takes it at once; one that holds its pipe and reads nothing
/// is not waited for, and the output is cut off (on Windows, where a blocked write cannot be
/// cut off, the host ends without it).
const FLUSH: Duration = Duration::from_secs(2);

/// What a test says to make threads refuse to start: the closes of the panes (`close_all`,
/// [`reap_until_clean`]) must end the windows on the thread that asks all the same.
#[cfg(feature = "test-support")]
static REFUSE_THREADS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Makes the closes of the panes find no thread to run on, or lets them again (a test's).
#[cfg(feature = "test-support")]
pub fn refuse_threads(refuse: bool) {
    REFUSE_THREADS.store(refuse, std::sync::atomic::Ordering::SeqCst);
}

/// A thread's builder, or why none can be made.
fn new_thread(name: &str) -> std::io::Result<std::thread::Builder> {
    #[cfg(feature = "test-support")]
    if REFUSE_THREADS.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(std::io::Error::other("no thread (a test refuses them)"));
    }
    Ok(std::thread::Builder::new().name(name.to_string()))
}

/// Ends every pane the table still holds, all at once, each by `close`, and a window
/// whose programs ignore the request does not make the others wait for it.
fn close_all(panes: &PaneTable, close: fn(&PaneTable, &PaneKey) -> Result<(), PaneError>) {
    if let Ok(open) = panes.list() {
        std::thread::scope(|scope| {
            for pane in open {
                let key = PaneKey::new(pane.id.clone(), pane.generation);
                // A thread that cannot be made does not leave the pane open: it is closed
                // here, on this thread, after the others it did start.
                let started = new_thread("consensflow-close").and_then(|thread| {
                    thread.spawn_scoped(scope, move || {
                        let _ = close(panes, &key);
                    })
                });
                if started.is_err() {
                    let _ = close(panes, &PaneKey::new(pane.id, pane.generation));
                }
            }
        });
    }
}

/// Ends every pane the table still holds, all at once: each is closed as
/// `PaneTable::kill` closes one (asked to end and given its grace; on Windows
/// ended at once). A quit's: no one is told what a window left running, and its
/// tree is not looked at, so the quit does not wait for the second look.
pub fn reap_all(panes: &PaneTable) {
    close_all(panes, PaneTable::reap);
}

/// How [`reap_until_clean`] ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reaped {
    /// The table holds no pane, no close is under way and no program's end is unproven: no
    /// window it held can still run.
    Clean,
    /// Something was still being ended when the time was out (a program that uses its whole
    /// grace, a close that does not return).
    TooLate,
    /// A program's end was never proven, now or before: it may run still.
    Unconfirmed,
}

/// Closes every window the table holds, as [`reap_all`] does, and then waits for every close
/// that had taken a pane out of it, and closes again what came into it meanwhile, until no
/// window of the table can still run, or `within` is out. A table that is not clean by then
/// is left to its closes (they end on their own); the caller is told, so that it starts
/// nothing beside what may still run.
pub fn reap_until_clean(panes: &Arc<PaneTable>, within: Duration) -> Reaped {
    let deadline = Instant::now() + within;
    loop {
        let (done, reaped) = std::sync::mpsc::channel();
        let closing = Arc::clone(panes);
        let started = new_thread("consensflow-reap").and_then(|thread| {
            thread.spawn(move || {
                reap_all(&closing);
                let _ = done.send(());
            })
        });
        match started {
            Ok(_) => {
                if reaped
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .is_err()
                {
                    return Reaped::TooLate;
                }
            }
            // No thread can be made: the windows are closed on this one, however long a
            // program takes (it is its grace and then its end), and what it proves is read
            // as after any close. Nothing is left open for want of a thread.
            Err(_) => reap_all(panes),
        }
        loop {
            let Ok(pending) = panes.pending() else {
                return Reaped::TooLate;
            };
            if pending.unconfirmed != 0 {
                return Reaped::Unconfirmed;
            }
            if pending.is_clean() {
                return Reaped::Clean;
            }
            // A pane that came into the table since the look closes again.
            if pending.open != 0 {
                break;
            }
            if Instant::now() >= deadline {
                return Reaped::TooLate;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if Instant::now() >= deadline {
            return Reaped::TooLate;
        }
    }
}

/// [`reap_all`] for a stop that has a peer to hear it: each window is closed as the
/// daemon's `pane.kill` closes one, with a look at what it leaves running, which its
/// exit (`pane.exit`) names. A window with work in it makes the stop wait for the
/// second look (`SETTLE`); the windows are looked at together.
pub fn end_all(panes: &PaneTable) {
    close_all(panes, PaneTable::kill);
}

/// The pane host's end once its peer has ended its input: the launches admitted before
/// are waited for, every window is ended, and the exit of each (`pane.exit`: how it
/// ended, what its screen showed, what it left running) is told before the host closes
/// its own output, [`FAREWELL`] at most; then the input queue is drained and the output
/// is ended, after what was told is written. The peer reads it to the output's end: the
/// rig's last word is every exit the host told. (The window's quit tells no one, for the
/// daemon is gone before it reaps: `reap_all`.)
///
/// # Errors
///
/// The bridge failed in a way that left it unable to say when it closed.
pub fn shut_down(bridge: &Bridge, panes: &PaneTable, inputs: &InputQueue) -> Result<(), String> {
    bridge
        .wait_launches_closed()
        .map_err(|error| error.to_string())?;
    end_all(panes);
    let _ = panes.exits_told_within(FAREWELL);
    inputs.close_and_drain();
    if !bridge.end_output(FLUSH) {
        // A peer that reads nothing leaves the writer blocked in a write that only Unix can
        // interrupt: the host's own end ends it, and nothing is left to wait for.
        return Ok(());
    }
    bridge.wait_closed().map_err(|error| error.to_string())
}

/// The variable that has the headless host take the human's keys (`pane.typed`)
/// where it is `1`: the rig sets it, to type into a window as the app's page does.
/// The bundled host is started without it, and takes no keys as the human's.
pub const HUMAN_KEYS: &str = "CONSENSFLOW_TEST_HUMAN_KEYS";

/// Whether the host takes the human's keys, [`HUMAN_KEYS`] being `value`.
fn takes_human_keys(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|value| value == "1")
}

/// The headless pane helper, running the WINDOW's handlers.
///
/// The Rust daemon speaks to the window through this code, over stdin and
/// stdout instead of a webview: there is no second copy of the pane
/// operations for it to keep in step. This is `register_pane_handlers`,
/// the same `InputQueue` and the same drain the window uses.
///
/// Serves until the peer closes the transport, then ends what it opened and tells how
/// each ended ([`shut_down`]). `human_keys` is what [`HUMAN_KEYS`] is in the
/// environment, if anything.
// Its errors go to its stderr: the helper's own log, which the integration rig reads.
#[allow(clippy::print_stderr)]
pub fn run_headless(human_keys: Option<&std::ffi::OsStr>) -> Result<(), String> {
    let panes = Arc::new(PaneTable::new());
    let output = Arc::new(OutputHub::new());
    let arbiter = Arc::new(InputArbiter::new(ENTER));
    let inputs = Arc::new(InputQueue::new(Arc::clone(&panes), Arc::clone(&arbiter)));

    let mut builder = BridgeBuilder::new(Role::Host, MAX_FRAME_BYTES);
    // The peer ends the input to stop the host, which has the exits of its windows to tell.
    builder.keep_output_after_eof();
    register_pane_handlers(
        &mut builder,
        Arc::clone(&panes),
        Arc::clone(&arbiter),
        Arc::clone(&output),
        Arc::clone(&inputs),
    );
    if takes_human_keys(human_keys) {
        register_typed(&mut builder, Arc::clone(&inputs));
    }
    builder.on_error(|error| eprintln!("consensflow-bridge: {error}"));

    let bridge = builder
        .serve(
            std::io::stdin(),
            std::io::stdout(),
            &json!({"v":1,"kind":"consensflow-bridge"}),
        )
        .map_err(|error| error.to_string())?;

    // No page to draw into, so a pane's bytes go back over the same bridge, as
    // a stream: a burst waits for the peer to read instead of closing the
    // bridge. Registered after `serve` on purpose: whatever a pane produced in
    // between is parked in the hub and drains into this sink the moment it
    // attaches.
    let sink = bridge.clone();
    output.register_sink(Arc::new(move |message: PaneOutputMessage| {
        sink.stream_event("pane.output", json!(message)).is_ok()
    }));

    // The same order the window shuts down in, and for the same reason: the
    // peer's EOF is what closes admission, so the drain can only run after it.
    shut_down(&bridge, &panes, &inputs)
}
