//! The ledger as its callers hold it: opened on a file, it answers one
//! operation at a time, each its concern's, and runs it on its store, which no
//! caller reaches. Its operations are in a file per concern: projects, staff,
//! conversations, tasks, messages, wake-up calls, and what the page reads.

mod conversations;
mod copies;
mod features;
mod messages;
mod model_lists;
mod page_reads;
mod projects;
mod staff;
mod tasks;
mod wake_ups;

use std::path::Path;
use std::time::Duration;

use cf_base::time::{Clock, SystemClock};
use rusqlite::{Connection, ErrorCode};
use serde_json::Value;

use crate::messages::{reconcile_answered_on_open, reconcile_released, release_stranded};
use crate::model::LedgerError;
use crate::names;
use crate::schema::{migrate, MIGRATIONS};
use crate::store::Store;
use crate::tasks::note_stranded_waits;

/// An event as it is logged: when, of which project, what kind, and its data.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub at: String,
    pub project: i64,
    pub kind: String,
    pub data: Value,
}

/// What a ledger is given: the time, a fresh name for each session, and
/// someone told every event as it is logged.
pub struct Options {
    pub clock: Box<dyn Clock>,
    pub names: Box<dyn FnMut() -> String>,
    pub trace: Box<dyn FnMut(&Event)>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            clock: Box::new(SystemClock),
            names: Box::new(|| names::session_name(names::random_unit)),
            trace: Box::new(|_| {}),
        }
    }
}

/// What a test does with the calls it watches ([`Ledger::watch`]): told the
/// call's name and the id it was given, it may fail it.
#[cfg(feature = "test-support")]
pub type Watcher = Box<dyn FnMut(&str, Option<i64>) -> Result<(), LedgerError>>;

/// The ledger of a home, open.
pub struct Ledger {
    store: Store,
    #[cfg(feature = "test-support")]
    watcher: std::cell::RefCell<Option<Watcher>>,
    // Dropped after `store`, so an outstanding borrow cannot drop the test
    // home while this ledger still has a file open in it.
    #[cfg(feature = "test-support")]
    test_file_owners: Vec<Box<dyn std::any::Any>>,
}

#[cfg(feature = "test-support")]
struct DeferredTestFileReleases(std::cell::RefCell<Vec<std::rc::Rc<std::cell::RefCell<Ledger>>>>);

#[cfg(feature = "test-support")]
impl Drop for DeferredTestFileReleases {
    fn drop(&mut self) {
        // A fixture can be dropped inside an outstanding borrow. By the time
        // the test thread exits its stack and local tasks are gone, so retry
        // before the retained home is allowed to drop.
        for ledger in self.0.get_mut().drain(..) {
            if let Ok(mut ledger) = ledger.try_borrow_mut() {
                ledger.let_go_of_its_file();
            }
        }
    }
}

#[cfg(feature = "test-support")]
thread_local! {
    static DEFERRED_TEST_FILE_RELEASES: DeferredTestFileReleases =
        const { DeferredTestFileReleases(std::cell::RefCell::new(Vec::new())) };
}

/// How long a start tries again for the ledger's lock before it is refused as `ledger-locked`.
/// Node tried once, and so did this until two starts at the same moment were both refused (the
/// issue `two-first-starts-at-once-on-a-new-home-can-both-be-refused`): each took the shared
/// lock on its way to the exclusive one, and in exclusive locking mode a connection whose
/// exclusive lock is refused keeps its shared one, so each held what refused the other for as
/// long as it lived, whatever SQLite's own wait. A refused try now lets go of its connection
/// whole, and the start tries again with a new one after a pause chance picks
/// ([`again_while_locked`]): one of them is first. A ledger another daemon holds is refused once
/// the time is over, never sooner.
const HOLD_WAIT: Duration = Duration::from_millis(500);

/// `attempt`, made again after a pause of 1 to 8 ms that chance picks, while it is refused as
/// `ledger-locked` and [`HOLD_WAIT`] is not over. Each attempt opens its own connection and lets
/// go of it when it is refused.
fn again_while_locked<T>(
    mut attempt: impl FnMut() -> Result<T, LedgerError>,
) -> Result<T, LedgerError> {
    use std::hash::{BuildHasher, Hasher};
    let deadline = std::time::Instant::now() + HOLD_WAIT;
    loop {
        match attempt() {
            Err(failed)
                if failed.code() == Some("ledger-locked")
                    && std::time::Instant::now() < deadline =>
            {
                let chance = std::collections::hash_map::RandomState::new()
                    .build_hasher()
                    .finish();
                std::thread::sleep(Duration::from_millis(1 + chance % 8));
            }
            answered => return answered,
        }
    }
}

/// Opens the ledger at `file`, made or brought to this build's schema: the
/// one instance that holds it. Another holder refuses it (`ledger-locked`),
/// as does a file that is no ledger (`ledger-unreadable`) and one a newer
/// build wrote (`ledger-newer`). A file the Node daemon last held is taken
/// as it left it: rows it left under a carrier it never knew of are queued
/// messages of their own again (`messages::release_stranded`). The tasks of what
/// was let go of, there or by migration 0019 (what rode in every carrier an
/// earlier build began to paste), are reconciled once, by the first start after
/// it that gets that far (`messages::reconcile_released`). An older waiting task
/// whose answer is on its way is reconciled on open. A task that waits
/// for a cancelled one, which a cancel up to 3.0.5 left behind, is told to the
/// chief once (`tasks::note_stranded_waits`).
pub fn open_ledger(file: &Path, options: Options) -> Result<Ledger, LedgerError> {
    open_ledger_as(file, options, true)
}

/// [`open_ledger`] for a ledger that is there: it is held ([`hold_ledger`]) and known to be
/// ConsensFlow's, and then opened. Nothing is made: a ledger that went (moved, a link left
/// dangling) between the look at it and this open is refused and never made again empty
/// beside the board it was.
pub fn open_existing_ledger(file: &Path, options: Options) -> Result<Ledger, LedgerError> {
    hold_ledger(file)?.open(options)
}

/// The eight tables every released ledger has, from schema version 1 to this build's:
/// migration 1 makes them and sets `user_version` in one transaction.
const TABLES_OF_EVERY_RELEASE: [&str; 8] = [
    "project",
    "participant",
    "conversation",
    "task",
    "task_need",
    "message",
    "transcript",
    "event",
];

/// A ledger of a file that is ConsensFlow's, held by this instance alone and with nothing of it
/// written: [`Held::open`] makes the first writes.
pub struct Held {
    db: Connection,
    file: std::path::PathBuf,
}

/// The ledger at `file`, held and known to be ConsensFlow's, with nothing of it written.
///
/// SQLite is given no leave to make the file. Before any statement that writes it asks, of
/// the file as it is: at least one page, a `user_version` of 1 or more, and the eight tables
/// every release has (the tables are asked once the instance lock is taken, so what is
/// asked is what is held). A file that fails the look is `ledger-unreadable` and is never
/// migrated; a file another instance holds is `ledger-locked`, and one a newer build wrote
/// `ledger-newer` (at [`Held::open`]).
pub fn hold_ledger(file: &Path) -> Result<Held, LedgerError> {
    again_while_locked(|| hold_once(file))
}

/// One try of [`hold_ledger`], on a connection of its own.
fn hold_once(file: &Path) -> Result<Held, LedgerError> {
    let mut flags = rusqlite::OpenFlags::default();
    flags.remove(rusqlite::OpenFlags::SQLITE_OPEN_CREATE);
    let db = Connection::open_with_flags(file, flags)?;
    // SQLite's own default waits five seconds for a lock: a second instance
    // is refused at once instead, after [`again_while_locked`]'s tries.
    db.busy_timeout(Duration::ZERO)?;
    let looked = (|| {
        let unreadable = |what: &str| {
            Err(LedgerError::refused_with(
                "ledger-unreadable",
                format!("{} is not a ConsensFlow ledger: {what}", file.display()),
                409,
            ))
        };
        // A file with no page in it is no ledger that was; it is asked before the lock is
        // taken, which would make the page of a new database.
        let pages: i64 = db.query_row("PRAGMA page_count", [], |row| row.get(0))?;
        if pages == 0 {
            return unreadable("the file is empty");
        }
        db.execute_batch("PRAGMA locking_mode = EXCLUSIVE")?;
        // In exclusive mode the first lock is kept until the connection closes; taking it
        // here is what makes this connection the only one. A transaction that changes
        // nothing writes nothing.
        db.execute_batch("BEGIN EXCLUSIVE; COMMIT")?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < 1 {
            return unreadable("it has no schema version");
        }
        let tables: i64 = db.query_row(
            &format!(
                "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name IN ({})",
                crate::model::sql_list(&TABLES_OF_EVERY_RELEASE)
            ),
            [],
            |row| row.get(0),
        )?;
        if tables != TABLES_OF_EVERY_RELEASE.len() as i64 {
            return unreadable("it lacks the tables every ConsensFlow ledger has");
        }
        Ok(())
    })();
    if let Err(cause) = looked {
        drop(db);
        return Err(opening_refusal(file, cause));
    }
    Ok(Held {
        db,
        file: file.to_path_buf(),
    })
}

impl Held {
    /// The first writes: the ledger in WAL, brought to this build's schema, and reconciled.
    pub fn open(self, options: Options) -> Result<Ledger, LedgerError> {
        finish(self.db, &self.file, options)
    }
}

/// A whole ledger of this build's schema, made in a new file at `staging` and closed.
///
/// The file is made new (a name that is there is refused). Every write of the build goes in
/// the memory journal with no wait for the disk, in exclusive locking mode: no file is ever
/// beside it, and nothing of it counts until it is put at the ledger's name, so no step of
/// the build is waited for. The close is checked. A failure leaves the file made: the
/// caller removes it.
pub fn make_ledger(staging: &Path) -> Result<(), LedgerError> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(staging)
        .map_err(|failed| {
            LedgerError::Sqlite(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
                Some(format!("{}: {failed}", staging.display())),
            ))
        })?;
    let mut flags = rusqlite::OpenFlags::default();
    flags.remove(rusqlite::OpenFlags::SQLITE_OPEN_CREATE);
    let db = Connection::open_with_flags(staging, flags)?;
    let built = (|| {
        db.execute_batch("PRAGMA locking_mode = EXCLUSIVE")?;
        db.execute_batch("PRAGMA journal_mode = MEMORY")?;
        db.execute_batch("PRAGMA synchronous = OFF")?;
        db.execute_batch("PRAGMA foreign_keys = ON")?;
        migrate(&db, &MIGRATIONS)
    })();
    let closed = db.close().map_err(|(_, cause)| LedgerError::from(cause));
    built.and(closed)
}

fn open_ledger_as(file: &Path, options: Options, create: bool) -> Result<Ledger, LedgerError> {
    let db = again_while_locked(|| lock_once(file, create))?;
    finish(db, file, options)
}

/// One try of [`open_ledger_as`]'s lock, on a connection of its own: the connection, held.
fn lock_once(file: &Path, create: bool) -> Result<Connection, LedgerError> {
    let mut flags = rusqlite::OpenFlags::default();
    if !create {
        flags.remove(rusqlite::OpenFlags::SQLITE_OPEN_CREATE);
    }
    let db = Connection::open_with_flags(file, flags)?;
    // SQLite's own default waits five seconds for a lock: a second instance
    // is refused at once instead, after [`again_while_locked`]'s tries.
    db.busy_timeout(Duration::ZERO)?;
    db.execute_batch("PRAGMA foreign_keys = ON")?;
    let held = (|| {
        db.execute_batch("PRAGMA locking_mode = EXCLUSIVE")?;
        // In exclusive mode the first write lock is kept until the connection
        // closes; taking it here is what makes this connection the only one.
        db.execute_batch("BEGIN EXCLUSIVE; COMMIT")
    })();
    if let Err(cause) = held {
        drop(db);
        return Err(opening_refusal(file, cause.into()));
    }
    Ok(db)
}

/// What `open_ledger` and [`Held::open`] share once the ledger is held.
fn finish(db: Connection, file: &Path, options: Options) -> Result<Ledger, LedgerError> {
    db.execute_batch("PRAGMA foreign_keys = ON")?;
    let ready = (|| {
        db.execute_batch("PRAGMA journal_mode = WAL")?;
        db.execute_batch(&format!(
            "PRAGMA synchronous = {}",
            synchronous(cfg!(feature = "test-support"))
        ))?;
        migrate(&db, &MIGRATIONS)
    })();
    if let Err(cause) = ready {
        drop(db);
        return Err(opening_refusal(file, cause));
    }
    let mut store = Store::new(db, options.clock, options.names, options.trace);
    release_stranded(&mut store)?;
    reconcile_released(&mut store)?;
    reconcile_answered_on_open(&mut store)?;
    note_stranded_waits(&mut store)?;
    Ok(Ledger {
        store,
        #[cfg(feature = "test-support")]
        watcher: std::cell::RefCell::new(None),
        #[cfg(feature = "test-support")]
        test_file_owners: Vec::new(),
    })
}

/// How much of its disk a ledger waits for at each commit: the product's waits
/// until the commit is on the disk (`FULL`), and so does every build that ships.
/// The ledgers the tests open (`test-support`, which no build that ships has) go
/// with their folders, and no test reads one back from a disk that lost power:
/// they wait for nothing. On Windows a commit waited for is a flush: the daemon's
/// test that writes 20,000 of them (`pages_through_thousands_of_conversations`)
/// took 63 s on zeewin, and 14 s without the wait (2026-10-22).
fn synchronous(for_tests: bool) -> &'static str {
    if for_tests {
        "OFF"
    } else {
        "FULL"
    }
}

/// What an opening that failed tells: a held file, or one that is no ledger,
/// said as the ledger says it; anything else as it came.
fn opening_refusal(file: &Path, cause: LedgerError) -> LedgerError {
    let LedgerError::Sqlite(rusqlite::Error::SqliteFailure(failure, message)) = &cause else {
        return cause;
    };
    match failure.code {
        ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => LedgerError::refused_with(
            "ledger-locked",
            format!("another ConsensFlow has {} open", file.display()),
            409,
        ),
        ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase => LedgerError::refused_with(
            "ledger-unreadable",
            format!(
                "{} is not a readable ConsensFlow ledger: {}",
                file.display(),
                message.clone().unwrap_or_else(|| failure.to_string())
            ),
            409,
        ),
        _ => cause,
    }
}

#[cfg(feature = "test-support")]
impl Ledger {
    /// Keep a fixture's home until the file is closed, even if the fixture
    /// drops while this ledger is borrowed by a task.
    pub fn keep_test_file_owner(&mut self, owner: impl std::any::Any) {
        self.test_file_owners.push(Box::new(owner));
    }

    /// Close a fixture's file now, or retry when its test thread ends if a
    /// borrow is still active. The ledger retains the home until it closes.
    pub fn finish_test_fixture(ledger: &std::rc::Rc<std::cell::RefCell<Self>>) {
        if let Ok(mut ledger) = ledger.try_borrow_mut() {
            ledger.let_go_of_its_file();
        } else {
            DEFERRED_TEST_FILE_RELEASES.with(|pending| {
                pending.0.borrow_mut().push(std::rc::Rc::clone(ledger));
            });
        }
    }

    /// A test is over: lets go of the file, the connection on it closed and a ledger on memory
    /// left in its place, so that the folder the file is in can be removed. Windows will not
    /// remove a folder from under a file that is open, and something else may still hold this
    /// ledger when its fixture goes (a task left in a local set, a clone in a closure): the
    /// folders of such tests stayed for good, with their `consensflow.db` (T-1333).
    pub fn let_go_of_its_file(&mut self) {
        if let Ok(memory) = Connection::open_in_memory() {
            self.store.db = memory;
            self.test_file_owners.clear();
        }
    }

    /// Tells `watcher` of each read of `projects` and `next_delivery`, and
    /// each write of `pause_task` (by its task's number), `take_back` (by the
    /// message's id) and `set_conversation_role_text` (by the conversation's),
    /// before it is made: the engine's tests count them, or fail one.
    pub fn watch(&mut self, watcher: Watcher) {
        *self.watcher.get_mut() = Some(watcher);
    }

    /// Tells the watcher, if there is one, of the call about to be made.
    pub(crate) fn watched(&self, call: &str, id: Option<i64>) -> Result<(), LedgerError> {
        match self.watcher.borrow_mut().as_mut() {
            Some(watcher) => watcher(call, id),
            None => Ok(()),
        }
    }

    /// Writes `sql` as it is: rows a ledger written before a rule of this build
    /// can hold and no door of it writes (a session with several tasks), for the
    /// engine's tests to meet.
    pub fn write_raw(&mut self, sql: &str) -> Result<(), LedgerError> {
        Ok(self.store.db.execute_batch(sql)?)
    }

    /// Holds each value SQLite makes or loads whole to `bytes` at most
    /// (`SQLITE_LIMIT_LENGTH`): a read that loads a longer value whole fails,
    /// "string or blob too big", where one that reads only its size, the
    /// values before it in its row or its first bytes goes on. What a test
    /// proves a read never loads a long value by.
    pub fn limit_value_length(&self, bytes: usize) -> Result<(), LedgerError> {
        self.store.db.set_limit(
            rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
            i32::try_from(bytes).unwrap_or(i32::MAX),
        )?;
        Ok(())
    }

    /// The removal's write with nothing of step 10b in it (leads step 10a's fixture): the
    /// checks and the `handover` rows, the questions handed over, one plain note of ConsensFlow's
    /// for each inheritor linked as its summary, and the retirement, in one write that leaves
    /// nothing where any step refuses. Each inheritor and the id of its note, the rest's first.
    #[cfg(feature = "test-support")]
    pub fn retire_for_tests(
        &mut self,
        project: i64,
        left: i64,
        features: &[(i64, i64)],
        rest: i64,
    ) -> Result<Vec<(i64, i64)>, LedgerError> {
        self.store.write(|store| {
            let heirs = crate::handover::open(store, project, left, features, rest)?;
            crate::handover::hand_questions(store, &heirs)?;
            let mut notes = Vec::new();
            for to in heirs.all() {
                let body = format!(
                    "(test) participant {} was removed; you inherit some of its work.",
                    heirs.left.id
                );
                let note = crate::queue::queue(
                    store,
                    project,
                    &crate::queue::Queued {
                        to,
                        kind: "note",
                        body: &body,
                        ..crate::queue::Queued::default()
                    },
                )?;
                crate::handover::link_summary(store, heirs.left.id, to, note)?;
                notes.push((to, note));
            }
            crate::handover::retire(store, &heirs)?;
            Ok(notes)
        })
    }

    /// The store, for a unit test of the crate's own functions.
    #[cfg(test)]
    pub(crate) fn store_for_tests(&self) -> &crate::store::Store {
        &self.store
    }

    /// The store, written by a unit test of the crate's own functions.
    #[cfg(test)]
    pub(crate) fn store_for_tests_mut(&mut self) -> &mut crate::store::Store {
        &mut self.store
    }

    /// The SQLite connection itself: what a test counts the pages and steps a
    /// read takes by, and writes rows by in bulk.
    pub fn sqlite(&self) -> &rusqlite::Connection {
        &self.store.db
    }
}

impl Ledger {
    /// Why the ledger can go on no more, if it cannot: a rollback did not take
    /// and a transaction is open still. It refuses every write from then on
    /// (`ledger-broken`); a connection that is out of its transaction stays
    /// usable.
    pub fn broken(&self) -> Option<&str> {
        self.store.broken()
    }

    /// Told once, with the cause, the moment the ledger breaks: from inside
    /// the operation that broke it, so what it does must not use the ledger.
    pub fn on_broken(&mut self, hook: Box<dyn FnMut(&str)>) {
        self.store.on_broken(hook);
    }

    /// SQLite's own consistency check of the whole file: `ok` when sound.
    pub fn integrity(&mut self) -> Result<String, LedgerError> {
        self.store.refuse_if_broken()?;
        Ok(self
            .store
            .db
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))?)
    }

    /// Closes the file; the lock goes with it.
    pub fn close(self) -> Result<(), LedgerError> {
        self.store.db.close().map_err(|(_, cause)| cause.into())
    }

    /// Closes the file where the ledger is shared and cannot be given up
    /// (the daemon's, borrowed per call by every task that reads or writes
    /// the board): the lock goes with it, as with [`Ledger::close`]. What is
    /// left holds an empty database in memory, so the ledger is a value
    /// still, and every operation after this fails as SQLite fails for a
    /// table that is not there: nothing may use it again.
    pub fn close_in_place(&mut self) -> Result<(), LedgerError> {
        let open = std::mem::replace(&mut self.store.db, Connection::open_in_memory()?);
        open.close().map_err(|(_, cause)| cause.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synchronous_of(ledger: &Ledger) -> i64 {
        ledger
            .sqlite()
            .query_row("PRAGMA synchronous", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn the_product_waits_for_its_disk_at_each_commit_and_a_ledger_for_tests_waits_for_none() {
        assert_eq!(synchronous(false), "FULL");
        assert_eq!(synchronous(true), "OFF");
    }

    #[test]
    fn a_ledger_opened_with_the_test_support_waits_for_no_disk() {
        let folder = tempfile::tempdir().unwrap();
        let ledger =
            open_ledger(&folder.path().join("consensflow.db"), Options::default()).unwrap();
        // SQLite's own numbers: 0 is OFF, 2 is FULL.
        assert_eq!(synchronous_of(&ledger), 0);
    }
}
