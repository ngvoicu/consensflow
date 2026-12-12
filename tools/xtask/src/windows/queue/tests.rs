use std::time::Duration;

use super::*;

/// A queue in a folder of its own, whose tickets are not beaten (an hour) so that the times a
/// case names are the only times there are.
fn queues() -> (tempfile::TempDir, Queues) {
    let dir = tempfile::tempdir().unwrap();
    let queues = Queues::at(dir.path(), Duration::from_secs(3600));
    (dir, queues)
}

fn who(tree: &str) -> Who {
    Who {
        tree: tree.to_owned(),
        command: format!("cargo test in {tree}"),
    }
}

/// Midnight of a day, in milliseconds: a time a case counts from.
const DAY: i64 = 1_800_000_000_000;

#[test]
fn runs_are_ahead_of_each_other_in_the_order_they_came() {
    let (_dir, queues) = queues();
    let first = queues.join("zeewin2", &who("a"), DAY).unwrap();
    let second = queues.join("zeewin2", &who("b"), DAY + 5_000).unwrap();
    let third = queues.join("zeewin2", &who("c"), DAY + 6_000).unwrap();
    let now = DAY + 10_000;
    assert_eq!(first.ahead(now).unwrap(), []);
    assert_eq!(
        second.ahead(now).unwrap(),
        [Ahead {
            who: who("a"),
            since_ms: 10_000
        }]
    );
    let behind: Vec<String> = third
        .ahead(now)
        .unwrap()
        .into_iter()
        .map(|run| run.who.tree)
        .collect();
    assert_eq!(behind, ["a", "b"]);
    // Another machine's queue is its own.
    let other = queues.join("winhost", &who("d"), DAY + 1).unwrap();
    assert_eq!(other.ahead(now).unwrap(), []);
    assert_eq!(queues.queued("zeewin2", now).unwrap(), 3);
    assert_eq!(queues.queued("winhost", now).unwrap(), 1);
    assert_eq!(queues.queued("nowhere", now).unwrap(), 0);
}

#[test]
fn a_ticket_goes_with_its_run_however_the_run_ends() {
    let (dir, queues) = queues();
    let ticket = queues.join("zeewin2", &who("a"), DAY).unwrap();
    assert_eq!(fs::read_dir(dir.path().join("zeewin2")).unwrap().count(), 1);
    drop(ticket);
    assert_eq!(fs::read_dir(dir.path().join("zeewin2")).unwrap().count(), 0);
}

#[test]
fn a_ticket_nobody_touches_is_a_run_that_was_killed_and_holds_no_one_back() {
    let (dir, queues) = queues();
    let killed = queues.join("zeewin2", &who("killed"), DAY).unwrap();
    let waiting = queues
        .join("zeewin2", &who("waiting"), DAY + 1_000)
        .unwrap();
    // The first was touched at DAY and the next run looks 31 s later: six beats gone.
    let later = DAY + 31_000;
    assert!(waiting.ahead(later).unwrap().is_empty());
    // The killed run's ticket was taken away by the look that found it dead; the waiting run's
    // own, touched a second later, is within its time.
    assert_eq!(fs::read_dir(dir.path().join("zeewin2")).unwrap().count(), 1);
    assert_eq!(queues.queued("zeewin2", later).unwrap(), 1);
    drop(killed);
    assert_eq!(queues.queued("zeewin2", later).unwrap(), 1);
}

#[test]
fn a_ticket_taken_away_while_its_run_lives_is_made_again_in_its_place() {
    let (dir, queues) = queues();
    let first = queues.join("zeewin2", &who("a"), DAY).unwrap();
    let second = queues.join("zeewin2", &who("b"), DAY + 1_000).unwrap();
    let mine = fs::read_dir(dir.path().join("zeewin2"))
        .unwrap()
        .map(|file| file.unwrap().path())
        .max()
        .unwrap();
    fs::remove_file(&mine).unwrap();
    let ahead = second.ahead(DAY + 2_000).unwrap();
    assert_eq!(ahead.len(), 1, "a still goes first");
    assert!(mine.exists(), "the second's ticket is back under its name");
    drop(first);
}

#[test]
fn a_run_keeps_its_ticket_alive_by_touching_it() {
    let dir = tempfile::tempdir().unwrap();
    let queues = Queues::at(dir.path(), Duration::from_millis(20));
    let now = SystemClock.now_ms();
    let ticket = queues.join("zeewin2", &who("a"), now - 3_600_000).unwrap();
    let file = fs::read_dir(dir.path().join("zeewin2"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    // Written an hour ago as far as its name and its touch say; the thread has touched it since.
    let until = std::time::Instant::now() + Duration::from_secs(120);
    loop {
        let touched = fs::metadata(&file).unwrap().modified().unwrap();
        let touched_ms =
            i64::try_from(touched.duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap();
        let age = SystemClock.now_ms() - touched_ms;
        if age < 5_000 {
            break;
        }
        assert!(std::time::Instant::now() < until, "never touched: {age} ms");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(ticket);
}

/// A pace whose time moves only as the wait pauses, and that hears a stop after `stop_after`
/// pauses if it is given one.
struct Slow {
    now: i64,
    pauses: Vec<u64>,
    stop_after: Option<usize>,
}

impl Slow {
    fn at(now: i64) -> Self {
        Self {
            now,
            pauses: Vec::new(),
            stop_after: None,
        }
    }
}

impl Pace for Slow {
    fn now_ms(&mut self) -> i64 {
        self.now
    }

    fn pause(&mut self, ms: u64) -> bool {
        self.pauses.push(ms);
        self.now += i64::try_from(ms).unwrap();
        self.stop_after.is_none_or(|n| self.pauses.len() < n)
    }

    fn stopped_after_failure(&mut self) -> bool {
        false
    }
}

/// What a wait said, and how it ended: `Go(lines)`, `Refused(why)` or `Stopped`.
fn waited(
    queues: Option<&Queues>,
    minutes: u32,
    answers: &mut dyn Iterator<Item = Result<Ready, String>>,
    pace: &mut Slow,
) -> (String, Vec<String>) {
    let mut said = Vec::new();
    let came = wait(
        queues,
        "zeewin2",
        &who("mine"),
        minutes,
        &mut || {
            answers
                .next()
                .expect("the machine was asked more often than the case planned")
        },
        pace,
        &mut |line| {
            said.push(line.to_owned());
            Ok(())
        },
    );
    let ended = match came {
        Ok(Waited::Go(lines, ticket)) => format!("Go({lines:?}, ticket {})", ticket.is_some()),
        Ok(Waited::Refused(why)) => format!("Refused({why})"),
        Ok(Waited::Stopped) => "Stopped".to_owned(),
        Err(error) => format!("Error({error})"),
    };
    (ended, said)
}

fn busy(why: &str) -> Result<Ready, String> {
    Ok(Ready::Refused(why.to_owned()))
}

fn go() -> Result<Ready, String> {
    Ok(Ready::Go(vec!["on it".to_owned()]))
}

#[test]
fn a_run_with_no_one_ahead_and_a_machine_that_is_ready_goes_at_once_holding_its_place() {
    let (dir, queues) = queues();
    let mut pace = Slow::at(DAY);
    let (ended, said) = waited(Some(&queues), 60, &mut [go()].into_iter(), &mut pace);
    assert_eq!(ended, r#"Go(["on it"], ticket true)"#);
    assert!(said.is_empty() && pace.pauses.is_empty());
    // The ticket was dropped with the result above: nothing is left.
    assert_eq!(fs::read_dir(dir.path().join("zeewin2")).unwrap().count(), 0);
}

#[test]
fn a_run_behind_another_waits_for_it_and_says_where_it_stands_and_goes_when_it_has_gone() {
    let (_dir, queues) = queues();
    // The elder came two minutes ago and has been beaten since: alive for three pauses, then gone.
    let elder = queues
        .join("zeewin2", &who("elder"), DAY - 120_000)
        .unwrap();
    touch(&elder.path, &elder.text, DAY).unwrap();
    let (elder_path, elder_text) = (elder.path.clone(), elder.text.clone());
    let mut pace = Slow::at(DAY);
    let mut elder = Some(elder);
    let mut answers = std::iter::from_fn(|| Some(go()));
    let mut said = Vec::new();
    let mut looks = 0;
    let came = {
        let mut pace_with_exit = Exiting {
            slow: &mut pace,
            on_pause: &mut |n| {
                looks = n;
                if n == 3 {
                    drop(elder.take());
                } else {
                    touch(
                        &elder_path,
                        &elder_text,
                        DAY + 10_000 * i64::try_from(n).unwrap(),
                    )
                    .unwrap();
                }
            },
        };
        wait(
            Some(&queues),
            "zeewin2",
            &who("mine"),
            60,
            &mut || answers.next().unwrap(),
            &mut pace_with_exit,
            &mut |line| {
                said.push(line.to_owned());
                Ok(())
            },
        )
    };
    assert!(matches!(came, Ok(Waited::Go(_, Some(_)))));
    assert_eq!(looks, 3);
    // It said where it stood when it came and again each minute: 0 s, then at 30 s it was
    // still the same, so the next line is the minute's.
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("waiting for zeewin2, 0 s of up to 60 min: 2nd in the queue for zeewin2; the run ahead is elder (cargo test in elder), here for 2 min"),
        "{said:?}"
    );
}

/// A pace that tells what it waited on.
struct Exiting<'a, 'b> {
    slow: &'a mut Slow,
    on_pause: &'b mut dyn FnMut(usize),
}

impl Pace for Exiting<'_, '_> {
    fn now_ms(&mut self) -> i64 {
        self.slow.now_ms()
    }

    fn pause(&mut self, ms: u64) -> bool {
        let kept = self.slow.pause(ms);
        (self.on_pause)(self.slow.pauses.len());
        kept
    }

    fn stopped_after_failure(&mut self) -> bool {
        false
    }
}

#[test]
fn a_run_whose_machine_stays_busy_ends_when_its_time_is_up_saying_how_long_it_waited_and_why() {
    let (dir, queues) = queues();
    let mut pace = Slow::at(DAY);
    let (ended, said) = waited(
        Some(&queues),
        3,
        &mut std::iter::from_fn(|| Some(busy("zeewin2 is busy: poker-lab's job holds it")))
            .take(400),
        &mut pace,
    );
    assert_eq!(
        ended,
        "Refused(zeewin2 is still busy after waiting 3 min (as far as --wait 3 goes): zeewin2 is busy: poker-lab's job holds it)"
    );
    // It looked at the busy machine after 30 s, then every minute, until the three were up, and
    // said so at the start and then each minute.
    assert_eq!(pace.pauses, [30_000, 60_000, 60_000, 60_000]);
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(
        said[1].starts_with("waiting for zeewin2, 1 min of up to 3 min: "),
        "{said:?}"
    );
    assert_eq!(fs::read_dir(dir.path().join("zeewin2")).unwrap().count(), 0);
}

#[test]
fn a_run_told_not_to_wait_asks_once_takes_no_ticket_and_refuses_as_it_did() {
    let (dir, queues) = queues();
    let mut pace = Slow::at(DAY);
    let (ended, said) = waited(
        Some(&queues),
        0,
        &mut [busy("zeewin2 is short of disk")].into_iter(),
        &mut pace,
    );
    assert_eq!(ended, "Refused(zeewin2 is short of disk)");
    assert!(said.is_empty() && pace.pauses.is_empty());
    assert!(!dir.path().join("zeewin2").exists(), "no ticket was taken");
    let (ended, _) = waited(Some(&queues), 0, &mut [go()].into_iter(), &mut pace);
    assert_eq!(ended, r#"Go(["on it"], ticket false)"#);
}

#[test]
fn a_run_with_no_queue_to_keep_waits_for_the_machine_alone_as_long_as_it_is_told() {
    let mut pace = Slow::at(DAY);
    let (ended, _) = waited(
        None,
        60,
        &mut std::iter::from_fn(|| Some(busy("zeewin2 is busy"))).take(400),
        &mut pace,
    );
    assert!(
        ended.starts_with("Refused(zeewin2 is still busy after waiting 60 min"),
        "{ended}"
    );
    // 30 s, then a minute each: the look at 30 min 30 s... the sixty-first pause ends the hour.
    assert_eq!(pace.pauses.len(), 61);
}

#[test]
fn a_stop_ends_the_wait_and_the_ticket_goes() {
    let (dir, queues) = queues();
    let mut pace = Slow::at(DAY);
    pace.stop_after = Some(2);
    let (ended, _) = waited(
        Some(&queues),
        60,
        &mut std::iter::from_fn(|| Some(busy("busy"))).take(400),
        &mut pace,
    );
    assert_eq!(ended, "Stopped");
    assert_eq!(fs::read_dir(dir.path().join("zeewin2")).unwrap().count(), 0);
}

#[test]
fn a_machine_that_cannot_be_asked_is_the_error_it_was() {
    let (_dir, queues) = queues();
    let mut pace = Slow::at(DAY);
    let (ended, _) = waited(
        Some(&queues),
        60,
        &mut [Err("zeewin2 did not say what it has free".to_owned())].into_iter(),
        &mut pace,
    );
    assert_eq!(ended, "Error(zeewin2 did not say what it has free)");
}

#[test]
fn the_queue_is_in_the_folder_the_environment_names_else_in_the_home_folder() {
    let named = Env::from_vars([("CF_WINDOWS_QUEUES", "/q"), ("HOME", "/home/me")]);
    assert_eq!(Queues::of(&named).unwrap().root, Path::new("/q"));
    let home = Env::from_vars([("HOME", "/home/me")]);
    assert_eq!(
        Queues::of(&home).unwrap().root,
        Path::new("/home/me/.cf-windows-queues")
    );
    assert!(Queues::of(&Env::default()).is_none());
}

#[test]
fn what_a_ticket_says_of_its_run_is_its_tree_and_its_command_cut_short() {
    let long: Vec<String> = (0..60).map(|n| format!("word{n}")).collect();
    let said = Who::of(Path::new("/trees/windows-machines-3"), &long);
    assert_eq!(said.tree, "windows-machines-3");
    assert_eq!(said.command.chars().count(), 80);
    assert!(said.command.ends_with('…'));
    let short = Who::of(Path::new("/trees/t"), &["cargo".into(), "test".into()]);
    assert_eq!(short.command, "cargo test");
}

/// A wait behind an elder that came `before_ms` ago, beaten at every look and gone after
/// `leaves_after` pauses: how it ended, what it said, and the pauses it made.
fn wait_behind_an_elder(before_ms: i64, leaves_after: usize) -> (bool, Vec<String>, Vec<u64>) {
    let (_dir, queues) = queues();
    let elder = queues
        .join("zeewin2", &who("elder"), DAY - before_ms)
        .unwrap();
    touch(&elder.path, &elder.text, DAY).unwrap();
    let (path, text) = (elder.path.clone(), elder.text.clone());
    let mut elder = Some(elder);
    let mut pace = Slow::at(DAY);
    let mut said = Vec::new();
    let mut answers = std::iter::from_fn(|| Some(go()));
    let came = {
        let mut pace = Exiting {
            slow: &mut pace,
            on_pause: &mut |n| {
                if n == leaves_after {
                    drop(elder.take());
                } else {
                    touch(&path, &text, DAY + 10_000 * i64::try_from(n).unwrap()).unwrap();
                }
            },
        };
        wait(
            Some(&queues),
            "zeewin2",
            &who("mine"),
            60,
            &mut || answers.next().unwrap(),
            &mut pace,
            &mut |line| {
                said.push(line.to_owned());
                Ok(())
            },
        )
    };
    (matches!(came, Ok(Waited::Go(..))), said, pace.pauses)
}

/// A run behind a run that came seconds ago said where it stood at every look: the seconds the
/// elder had been there were in the words, and each look made them new (T-777, P3-4).
#[test]
fn a_run_behind_another_says_where_it_stands_once_in_the_first_minute_whatever_the_seconds_the_other_has_been_there(
) {
    let (went, said, pauses) = wait_behind_an_elder(5_000, 5);
    assert!(went);
    assert_eq!(
        pauses, [10_000; 5],
        "the queue is looked at every ten seconds"
    );
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].ends_with("here for 5 s"), "{said:?}");
}

/// A run told not to wait goes behind no one: while a live run is queued for the machine it is
/// refused, in the words the default choice uses, before the machine is asked (T-777, P2-2).
#[test]
fn a_run_told_not_to_wait_is_refused_while_runs_are_queued_for_the_machine_and_never_asks_it() {
    let (_dir, queues) = queues();
    let _elder = queues.join("zeewin2", &who("elder"), DAY).unwrap();
    let mut pace = Slow::at(DAY + 1_000);
    let (ended, said) = waited(Some(&queues), 0, &mut std::iter::empty(), &mut pace);
    assert_eq!(ended, "Refused(zeewin2 is busy: 1 run is queued for it)");
    assert!(said.is_empty() && pace.pauses.is_empty());
    let _second = queues.join("zeewin2", &who("second"), DAY + 500).unwrap();
    let (ended, _) = waited(Some(&queues), 0, &mut std::iter::empty(), &mut pace);
    assert_eq!(ended, "Refused(zeewin2 is busy: 2 runs are queued for it)");
    // A run that was killed is none: its ticket is thirty-one seconds old.
    let mut later = Slow::at(DAY + 31_000 + 500);
    let (ended, _) = waited(Some(&queues), 0, &mut [go()].into_iter(), &mut later);
    assert_eq!(ended, r#"Go(["on it"], ticket false)"#);
}

/// A clock set back (a person, a machine woken from a snapshot) must not put a run that comes
/// after it ahead of the runs that were there: it is named after the newest of them (T-777, P3-5).
#[test]
fn a_run_that_comes_after_the_clock_was_set_back_is_still_behind_the_runs_that_were_there() {
    let (_dir, queues) = queues();
    let first = queues.join("zeewin2", &who("a"), DAY).unwrap();
    // The clock is a minute back, and the first run has beaten its ticket since (its thread
    // touches it at every beat, with the clock as it is now).
    let back = DAY - 60_000;
    touch(&first.path, &first.text, back + 3_000).unwrap();
    let second = queues.join("zeewin2", &who("b"), back + 4_000).unwrap();
    let ahead: Vec<String> = second
        .ahead(back + 4_000)
        .unwrap()
        .into_iter()
        .map(|run| run.who.tree)
        .collect();
    assert_eq!(ahead, ["a"]);
    assert!(first.ahead(back + 4_000).unwrap().is_empty());
    // Two runs of one process in one millisecond are told apart as before.
    let third = queues.join("zeewin2", &who("c"), back + 4_000).unwrap();
    assert_eq!(third.ahead(back + 4_000).unwrap().len(), 2);
}

/// What a run killed before the clock was set back leaves is a ticket touched in the future: no
/// run that is beating has one a few seconds ahead, so it is a dead run's, and it holds no one
/// back until the clock has passed it. A touch a moment ahead is a run's (T-777, P3-5).
#[test]
fn a_ticket_touched_in_the_future_is_a_run_killed_before_the_clock_was_set_back() {
    let (_dir, queues) = queues();
    let _killed = queues.join("zeewin2", &who("killed"), DAY).unwrap();
    let back = DAY - 300_000;
    assert_eq!(queues.queued("zeewin2", back).unwrap(), 0);
    let waiting = queues.join("zeewin2", &who("waiting"), back).unwrap();
    assert!(waiting.ahead(back + 1_000).unwrap().is_empty());
    assert_eq!(queues.queued("zeewin2", back + 1_000).unwrap(), 1);
    // Two processes' clocks a few milliseconds apart: not a step.
    let (_other, queues) = self::queues();
    let _beating = queues
        .join("zeewin2", &who("beating"), DAY + 3_000)
        .unwrap();
    assert_eq!(queues.queued("zeewin2", DAY).unwrap(), 1);
}

/// A machine that cannot be read once the wait is on does not end it: one probe of the laptop
/// that did not answer must not cost a run its place after fifty minutes (T-777, P3-6). The
/// first look is the run's own answer, and ends it as before.
#[test]
fn a_machine_that_cannot_be_read_once_the_wait_is_on_does_not_end_it_and_is_said() {
    let (_dir, queues) = queues();
    let mut pace = Slow::at(DAY);
    let (ended, said) = waited(
        Some(&queues),
        60,
        &mut [
            busy("zeewin2 is busy"),
            Err("zeelin could not be read".to_owned()),
            go(),
        ]
        .into_iter(),
        &mut pace,
    );
    assert_eq!(ended, r#"Go(["on it"], ticket true)"#);
    assert!(
        said.iter()
            .any(|line| line.ends_with("zeewin2 could not be asked: zeelin could not be read")),
        "{said:?}"
    );
}

#[test]
fn a_machine_that_cannot_be_read_all_the_wait_ends_it_with_the_error_when_the_time_is_up() {
    let (_dir, queues) = queues();
    let mut pace = Slow::at(DAY);
    let answers = std::iter::once(busy("zeewin2 is busy"))
        .chain(std::iter::from_fn(|| {
            Some(Err("zeelin could not be read".to_owned()))
        }))
        .take(400);
    let (ended, _) = waited(Some(&queues), 3, &mut answers.into_iter(), &mut pace);
    assert_eq!(
        ended,
        "Error(zeewin2 could not be asked in 3 min of waiting (--wait 3): zeelin could not be read)"
    );
}

/// The queue is a folder on this Mac and is looked at every ten seconds; the laptop is two ssh
/// sessions, and a run ahead of the queue whose machine is busy looks at it every half minute,
/// then every minute (T-777, P3-7: 720 pairs of sessions in an hour against one holder).
#[test]
fn a_run_ahead_of_the_queue_looks_at_a_busy_machine_every_half_minute_then_every_minute() {
    let (_dir, queues) = queues();
    let mut pace = Slow::at(DAY);
    let (ended, _) = waited(
        Some(&queues),
        60,
        &mut [busy("b"), busy("b"), busy("b"), busy("b"), go()].into_iter(),
        &mut pace,
    );
    assert_eq!(ended, r#"Go(["on it"], ticket true)"#);
    assert_eq!(pace.pauses, [30_000, 60_000, 60_000, 60_000]);
}

/// A wait behind a live elder (the machine, busy, is asked once the elder is taken for dead), with `on_pause(n)` run at the `n`th pause; how it ended, in words.
#[cfg(unix)]
fn waited_behind_an_elder(
    queues: &Queues,
    minutes: u32,
    on_pause: &mut dyn FnMut(usize),
) -> String {
    let _elder = queues.join("zeewin2", &who("elder"), DAY - 1_000).unwrap();
    let mut slow = Slow::at(DAY);
    let mut paced = Exiting {
        slow: &mut slow,
        on_pause,
    };
    let came = wait(
        Some(queues),
        "zeewin2",
        &who("mine"),
        minutes,
        &mut || busy("held"),
        &mut paced,
        &mut |_| Ok(()),
    );
    match came {
        Ok(Waited::Go(..)) => "Go".to_owned(),
        Ok(Waited::Refused(why)) => format!("Refused({why})"),
        Ok(Waited::Stopped) => "Stopped".to_owned(),
        Err(error) => format!("Error({error})"),
    }
}

/// A run's own ticket is the last in the folder: the one that sorts after the elder's.
#[cfg(unix)]
fn own_ticket(dir: &Path) -> PathBuf {
    let mut names: Vec<_> = fs::read_dir(dir.join("zeewin2"))
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    names.sort();
    names.pop().unwrap()
}

/// Whether a folder can be made unreadable here: a mode that holds on a Mac and not on Windows.
#[cfg(unix)]
fn deny(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_ticket_that_cannot_be_made_again_ends_the_wait_with_that_failure() {
    let (dir, queues) = queues();
    let folder = dir.path().join("zeewin2");
    let ended = waited_behind_an_elder(&queues, 60, &mut |n| {
        if n == 1 {
            // Taken away, and the folder closed to new files.
            fs::remove_file(own_ticket(dir.path())).unwrap();
            deny(&folder, 0o555);
        }
    });
    deny(&folder, 0o755);
    assert!(
        ended.starts_with("Error(could not make again the queue ticket "),
        "{ended}"
    );
}

#[cfg(unix)]
#[test]
fn a_queue_that_cannot_be_read_refuses_a_run_told_not_to_wait_and_does_not_let_it_go() {
    let (dir, queues) = queues();
    let _elder = queues.join("zeewin2", &who("elder"), DAY).unwrap();
    let folder = dir.path().join("zeewin2");
    deny(&folder, 0o000);
    let mut pace = Slow::at(DAY);
    let (ended, _) = waited(Some(&queues), 0, &mut [go()].into_iter(), &mut pace);
    deny(&folder, 0o755);
    assert!(
        ended.starts_with("Error(could not read the queue in "),
        "{ended}"
    );
}

#[cfg(unix)]
#[test]
fn a_queue_that_cannot_be_read_while_waiting_ends_the_wait_with_that_failure() {
    let (dir, queues) = queues();
    let folder = dir.path().join("zeewin2");
    let ended = waited_behind_an_elder(&queues, 60, &mut |n| {
        if n == 1 {
            // Its own ticket is there and can be touched; the listing is what is closed.
            deny(&folder, 0o311);
        }
    });
    deny(&folder, 0o755);
    assert!(
        ended.starts_with("Error(could not read the queue in "),
        "{ended}"
    );
}

#[test]
fn a_queue_folder_that_is_not_there_holds_no_one_and_is_no_failure() {
    let (dir, queues) = queues();
    assert_eq!(queues.queued("zeewin2", DAY).unwrap(), 0);
    assert!(!dir.path().join("zeewin2").exists());
}

/// A Mac that slept: its beats stopped, the run behind took its ticket for a dead run's and
/// removed it, and the run woken makes it again under the same name. That is no failure: it keeps
/// its place, ahead of the run that looked while it slept.
#[test]
fn a_run_woken_after_its_ticket_was_taken_for_dead_makes_it_again_under_its_name_and_keeps_its_place(
) {
    let (dir, queues) = queues();
    let slept = queues.join("zeewin2", &who("slept"), DAY).unwrap();
    let behind = queues.join("zeewin2", &who("behind"), DAY + 1_000).unwrap();
    let name = slept.path.clone();
    // Past the time a ticket may go untouched: the look of the run behind removes it.
    let woken = DAY + 40_000;
    assert!(behind.ahead(woken).unwrap().is_empty());
    assert!(!name.exists(), "taken for a dead run's");
    // The run wakes and looks: no failure, its ticket is back under its name, and it goes first.
    assert!(slept.ahead(woken + 500).unwrap().is_empty());
    assert!(name.exists());
    assert_eq!(fs::read_dir(dir.path().join("zeewin2")).unwrap().count(), 2);
    // The run behind (its own ticket was touched when it looked) is behind it again.
    let ahead = behind.ahead(woken + 1_000).unwrap();
    assert_eq!(ahead.len(), 1);
    assert_eq!(ahead[0].who, who("slept"));
}

/// What an `Error` says, for a case that holds one: `Error(...)` as `waited` words it.
#[cfg(unix)]
fn ended_in_words(came: Result<Waited, Error>) -> String {
    match came {
        Ok(Waited::Go(lines, ticket)) => format!("Go({lines:?}, ticket {})", ticket.is_some()),
        Ok(Waited::Refused(why)) => format!("Refused({why})"),
        Ok(Waited::Stopped) => "Stopped".to_owned(),
        Err(error) => format!("Error({error})"),
    }
}

/// The ticket of a run is taken away as a dead one's by another run between the moment its owner
/// finds it there and the moment it opens it (a Mac that slept, woken as the run behind looks): it
/// is made again under its name, and that is no failure.
#[test]
fn a_ticket_taken_away_between_the_look_and_the_touch_is_made_again_under_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.ticket");
    fs::write(&path, "tree\ncommand\n").unwrap();
    touch_after(&path, "tree\ncommand\n", DAY, &mut || {
        fs::remove_file(&path).unwrap();
    })
    .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "tree\ncommand\n");
    let touched = fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(touched, UNIX_EPOCH + Duration::from_millis(DAY as u64));
}

#[test]
fn a_beat_that_meets_its_ticket_taken_away_makes_it_again_and_the_wait_goes_on() {
    let (_dir, queues) = queues();
    let ticket = queues.join("zeewin2", &who("a"), DAY).unwrap();
    beat_after(
        &ticket.path,
        &ticket.text,
        &ticket.failed,
        DAY + 1_000,
        &mut || fs::remove_file(&ticket.path).unwrap(),
    );
    assert!(ticket.path.exists());
    assert!(ticket.ahead(DAY + 2_000).unwrap().is_empty());
}

/// The beat is driven by hand here: the first failure is what the wait and the run's end are told,
/// whatever the beats after it did.
#[test]
fn the_first_failure_of_a_beat_is_kept_though_a_later_beat_works() {
    let (_dir, queues) = queues();
    let ticket = queues.join("zeewin2", &who("a"), DAY).unwrap();
    // A folder in the ticket's place cannot be opened for writing.
    fs::remove_file(&ticket.path).unwrap();
    fs::create_dir(&ticket.path).unwrap();
    beat_after(
        &ticket.path,
        &ticket.text,
        &ticket.failed,
        DAY + 1_000,
        &mut || {},
    );
    fs::remove_dir(&ticket.path).unwrap();
    beat_after(
        &ticket.path,
        &ticket.text,
        &ticket.failed,
        DAY + 2_000,
        &mut || {},
    );
    let error = ticket.ahead(DAY + 3_000).unwrap_err().to_string();
    assert!(
        error.starts_with("could not keep alive the queue ticket "),
        "{error}"
    );
    // Told once.
    assert!(ticket.beat_failure().is_none());
}

/// A queue that cannot be listed when the run comes is no queue it may wait outside of: the order
/// of the runs is its whole use, and a run that went on alone would go before the older ones.
#[cfg(unix)]
#[test]
fn a_queue_that_cannot_be_listed_when_the_run_comes_ends_it_with_the_cause_and_it_goes_alone_never()
{
    let (dir, queues) = queues();
    let elder = queues.join("zeewin2", &who("elder"), DAY).unwrap();
    let folder = dir.path().join("zeewin2");
    deny(&folder, 0o000);
    let mut pace = Slow::at(DAY);
    let (ended, said) = waited(Some(&queues), 60, &mut [go()].into_iter(), &mut pace);
    deny(&folder, 0o755);
    drop(elder);
    assert!(
        ended.starts_with("Error(could not take a place in the queue in "),
        "{ended} {said:?}"
    );
}

/// Both machines' queues cannot be read: the default names the first as not free and takes the
/// second, and the second's queue ends the run as the first's would.
#[cfg(unix)]
#[test]
fn with_both_queues_unreadable_a_run_is_ended_on_either_machine_by_its_queue() {
    let (dir, queues) = queues();
    let elders: Vec<_> = ["zeewin2", "winhost"]
        .iter()
        .map(|machine| queues.join(machine, &who("elder"), DAY).unwrap())
        .collect();
    for machine in ["zeewin2", "winhost"] {
        deny(&dir.path().join(machine), 0o000);
    }
    let mut ends = Vec::new();
    for machine in ["zeewin2", "winhost"] {
        let came = wait(
            Some(&queues),
            machine,
            &who("mine"),
            60,
            &mut || go(),
            &mut Slow::at(DAY),
            &mut |_| Ok(()),
        );
        ends.push(ended_in_words(came));
    }
    for machine in ["zeewin2", "winhost"] {
        deny(&dir.path().join(machine), 0o755);
    }
    drop(elders);
    for ended in &ends {
        assert!(
            ended.starts_with("Error(could not take a place in the queue in "),
            "{ends:?}"
        );
    }
}

/// A queue that cannot be made (a folder that is a file) is no place to wait outside of either.
#[test]
fn a_queue_folder_that_cannot_be_made_ends_the_run_with_the_cause() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("not-a-folder");
    fs::write(&file, "").unwrap();
    let queues = Queues::at(&file, Duration::from_secs(3600));
    let mut pace = Slow::at(DAY);
    let (ended, said) = waited(Some(&queues), 60, &mut [go()].into_iter(), &mut pace);
    assert!(
        ended.starts_with("Error(could not take a place in the queue in "),
        "{ended}"
    );
    assert!(said.is_empty(), "{said:?}");
}

/// The thread of a ticket meets it taken away: it waits on the ticket being there again, with a
/// deadline that only a thread that never ran reaches.
#[test]
fn the_thread_of_a_ticket_taken_away_makes_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let queues = Queues::at(dir.path(), Duration::from_millis(20));
    let ticket = queues
        .join("zeewin2", &who("a"), SystemClock.now_ms())
        .unwrap();
    fs::remove_file(&ticket.path).unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(120);
    while !ticket.path.exists() {
        assert!(std::time::Instant::now() < until, "never made again");
        std::thread::sleep(Duration::from_millis(5));
    }
}
