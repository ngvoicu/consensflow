//! A test's engine, as the setup of Node's dispatcher suite made it: a real
//! ledger on a temporary file, at a clock that moves when the test says (from
//! 2026-09-19 12:00 UTC) and naming sessions from a fixed list; the fake pane
//! host and adapter; the other seams' fakes; and the engine made with them, its
//! work run to stillness by the engine's own executor, which the kit drains.
//! What the engine asks of its seams is written down ([`Recorder`]) for the
//! Node trace of the same test to be held against.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;

use cf_base::time::Clock;
use cf_harness::seams::Time;
use cf_harness::testing::ManualTime;
use cf_ledger::{
    open_ledger, Ledger, NewProject, NewTask, Options, ProjectView, TaskCreated, TaskThread,
};
use cf_proto::cf_word::CfWord;
use cf_proto::specs::AppSpecs;
use serde_json::{json, Value};

use super::adapter::FakeAdapter;
use super::adapters::{FakeAdapters, FakeRecords};
use super::background::FakeBackground;
use super::copies::FakeCopies;
use super::executor::Answer;
use super::host::FakeHost;
use super::operations::{answer, nothing};
use super::recorder::Recorder;
use super::seams::{
    CountingLaunchIds, FakeAppSettings, FakeComputerUse, FakeCredentials, FakeLaunchFiles, FakeLog,
    FakePaneEnv, FakeRoles, FakeTrace, MODELS,
};
use super::time::TestTime;
use crate::dispatcher::Dispatcher;
use crate::runtime::Executor;
use crate::seams::{Adapters, EngineError, Limits, Seams};

/// 2026-09-19T12:00:00.000Z, where every test's clock starts.
pub const START_MS: i64 = 1_789_819_200_000;

/// The names the ledger gives sessions, in turn.
const NAMES: [&str; 6] = [
    "amber-pine",
    "brisk-birch",
    "calm-brook",
    "coral-canyon",
    "crisp-cedar",
    "dusky-cliff",
];

/// The ledger's clock: the test's.
struct TestClock(Rc<ManualTime>);

impl Clock for TestClock {
    fn now_ms(&mut self) -> i64 {
        self.0.wall_ms()
    }
}

/// What a test's ledger is opened with: the test's clock, the names in turn, and each
/// event it logs written down.
fn ledger_options(time: &Rc<ManualTime>, recorder: &Recorder) -> Options {
    let named = Cell::new(0);
    let told = recorder.clone();
    Options {
        clock: Box::new(TestClock(Rc::clone(time))),
        names: Box::new(move || {
            let name = NAMES[named.get() % NAMES.len()];
            named.set(named.get() + 1);
            name.to_owned()
        }),
        trace: Box::new(move |event| {
            told.event(json!({
                "at": event.at,
                "project": event.project,
                "kind": event.kind,
                "data": event.data,
            }));
        }),
    }
}

/// What a test's engine is made with besides the defaults.
pub struct Made {
    /// The harnesses the fake adapter answers for.
    pub harnesses: Vec<&'static str>,
    /// Codex has a fake of its own ([`Context::codex`]), so a test sees which
    /// harness a window opened on (`withCodex`).
    pub codex: bool,
    /// The settle of the pacing ([`Limits::settle_ms`]): none, unless the case is
    /// the pacing's.
    pub settle_ms: i64,
    /// The unit of the tries of a failed turn ([`Limits::turn_retry_ms`]): the daemon's own,
    /// 30 seconds, so that every case runs as the product ships; 0 is no tries, which a case
    /// asks for plainly with [`Context::tries_off`].
    pub turn_retry_ms: i64,
}

impl Default for Made {
    fn default() -> Self {
        Self {
            // The fake answers for any harness; Pi is here for a mixed staff.
            harnesses: vec!["claude-code", "pi"],
            codex: false,
            settle_ms: 0,
            turn_retry_ms: Limits::default().turn_retry_ms,
        }
    }
}

/// The variable that runs the kit in its paced mode: every case that asks for no settle
/// of its own runs with the daemon's, counted as passed at the first look at rest, so the
/// gate's other rules meet every path the kit drives (`npm run test:kit-paced`). Cases
/// held to Node's traces are not held to them then: the gate's looks are none of Node's.
pub const PACED_VARIABLE: &str = "CF_KIT_PACED";

/// Whether the kit runs in its paced mode ([`PACED_VARIABLE`]).
pub fn paced_mode() -> bool {
    cf_base::env::Env::from_process()
        .text(PACED_VARIABLE)
        .is_some()
}

/// A test's engine and everything it is made with.
pub struct Context {
    pub executor: Rc<Executor>,
    pub recorder: Recorder,
    pub ledger: Rc<RefCell<Ledger>>,
    /// The clock a test moves ([`Context::advance`]).
    pub time: Rc<ManualTime>,
    /// The timers an engine's sleeps wait on, which the clock never sees.
    pub timers: Rc<TestTime>,
    pub host: Rc<FakeHost>,
    /// What the host says of the work a window's turn left running.
    pub background: Rc<FakeBackground>,
    pub adapter: Rc<FakeAdapter>,
    /// The fake of Codex's own, which answers for it when the test made it so.
    pub codex: Rc<FakeAdapter>,
    /// What the app says, as a test sets it.
    pub app_settings: Rc<FakeAppSettings>,
    /// The role texts the engine is given, which a test may say were rewritten.
    pub roles: Rc<FakeRoles>,
    pub trace: Rc<FakeTrace>,
    pub log: Rc<FakeLog>,
    /// What the engine gives a window's environment: a test may say its home is the project's.
    pub pane_env: Rc<FakePaneEnv>,
    pub launch_files: Rc<FakeLaunchFiles>,
    /// The launch ids and the tokens, which a test may say the system cannot give.
    pub launch_ids: Rc<CountingLaunchIds>,
    pub credentials: Rc<FakeCredentials>,
    /// What the machine says of computer use: none of it, unless a test says so.
    pub computer_use: Rc<FakeComputerUse>,
    /// The machine that makes copies: no git at all, unless a test keeps copies somewhere.
    pub copies: Rc<FakeCopies>,
    pub dispatcher: Rc<Dispatcher>,
    /// What the engine is made with, for the engines a restart makes.
    pub(super) seams: Seams,
    /// The engines a restart made ([`Context::make`]), dropped with the test.
    pub(super) restarted: RefCell<Vec<Rc<Dispatcher>>>,
    file: PathBuf,
    // Last, so the ledger's file goes after the ledger.
    _lets_go: LetsGoOfTheFile,
    _dir: Rc<tempfile::TempDir>,
}

/// Lets the ledger go of its file when the context goes (T-1333), whatever else still holds the
/// ledger (a task left in a local set): Windows will not remove a folder from under a file that is
/// open, and the folders of such tests stayed for good, with their `consensflow.db`. A weak hold,
/// so that [`Context::close`] still finds the ledger held by nothing else.
struct LetsGoOfTheFile(std::rc::Weak<RefCell<Ledger>>);

impl Drop for LetsGoOfTheFile {
    fn drop(&mut self) {
        if let Some(ledger) = self.0.upgrade() {
            Ledger::finish_test_fixture(&ledger);
        }
    }
}

impl Context {
    pub fn new() -> Self {
        Self::made(Made::default())
    }

    /// A context whose failed turns are not tried again: a failed end fails its task at once,
    /// as on main before N35. For a case whose point is the failed task's own words or moves,
    /// which are the same at the third failed end; every other case runs as the daemon does.
    pub fn tries_off() -> Self {
        Self::made(Made {
            turn_retry_ms: 0,
            ..Made::default()
        })
    }

    pub fn made(made: Made) -> Self {
        let paced = paced_mode();
        let dir = Rc::new(
            tempfile::Builder::new()
                .prefix("cf-dispatch-")
                .tempdir()
                .expect("a temporary folder"),
        );
        let file = dir.path().join("consensflow.db");
        let recorder = Recorder::default();
        let time = Rc::new(ManualTime::new(START_MS));
        let timers = Rc::new(TestTime::new(Rc::clone(&time), recorder.clone()));
        let mut ledger = open_ledger(&file, ledger_options(&time, &recorder)).expect("a ledger");
        ledger.keep_test_file_owner(Rc::clone(&dir));
        let ledger = Rc::new(RefCell::new(ledger));
        let executor = Rc::new(Executor::strict());
        let host = FakeHost::new(recorder.clone());
        let background = FakeBackground::new();
        let adapter = FakeAdapter::new(recorder.clone());
        let codex = adapter.another();
        let mut table = FakeAdapters::new(&adapter, &made.harnesses);
        if made.codex {
            table = table.with("codex", &codex);
        }
        let adapters = Rc::new(table);
        let app_settings = Rc::new(FakeAppSettings {
            app_specs: RefCell::new(AppSpecs::default()),
            app_specs_asked: Cell::new(0),
        });
        let roles = Rc::new(FakeRoles {
            recorder: recorder.clone(),
            rewritten: RefCell::new(String::new()),
            with_staff: Cell::new(false),
            with_held: Cell::new(false),
            with_scopes: Cell::new(false),
            cf: RefCell::new(CfWord::bare()),
        });
        let trace = Rc::new(FakeTrace {
            recorder: recorder.clone(),
            lines: RefCell::new(Vec::new()),
            forgets: Cell::new(false),
            forget_fails: RefCell::new(None),
            forgotten: RefCell::new(Vec::new()),
        });
        let pane_env = Rc::new(FakePaneEnv {
            recorder: recorder.clone(),
            home_is_the_project: std::cell::Cell::new(false),
        });
        let log = Rc::new(FakeLog {
            recorder: recorder.clone(),
            failures: RefCell::new(Vec::new()),
            warnings: RefCell::new(Vec::new()),
            infos: RefCell::new(Vec::new()),
        });
        let launch_files = Rc::new(FakeLaunchFiles {
            recorder: recorder.clone(),
            forgotten: RefCell::new(Vec::new()),
        });
        let computer_use = Rc::new(FakeComputerUse::default());
        let copies = Rc::new(FakeCopies::default());
        let launch_ids = Rc::new(CountingLaunchIds::default());
        let credentials = Rc::new(FakeCredentials {
            recorder: recorder.clone(),
            ledger: Rc::clone(&ledger),
            fails: RefCell::new(None),
            question_starts: RefCell::new(Vec::new()),
        });
        let seams = Seams {
            ledger: Rc::clone(&ledger),
            host: Rc::clone(&host) as Rc<_>,
            background: Rc::clone(&background) as Rc<_>,
            adapters: Rc::clone(&adapters) as Rc<dyn Adapters>,
            records: Rc::new(FakeRecords::new(adapters)),
            time: Rc::clone(&timers) as Rc<dyn Time>,
            launch_ids: Rc::clone(&launch_ids) as Rc<_>,
            credentials: Rc::clone(&credentials) as Rc<_>,
            pane_env: Rc::clone(&pane_env) as Rc<_>,
            app_settings: Rc::clone(&app_settings) as Rc<_>,
            roles: Rc::clone(&roles) as Rc<_>,
            trace: Rc::clone(&trace) as Rc<_>,
            log: Rc::clone(&log) as Rc<_>,
            launch_files: Rc::clone(&launch_files) as Rc<_>,
            spawn: Rc::clone(&executor) as Rc<_>,
            computer_use: Rc::clone(&computer_use) as Rc<_>,
            copies: Rc::clone(&copies) as Rc<_>,
            limits: Limits {
                arrival_ms: 30_000,
                launch_ms: 120_000,
                open_ms: 60_000,
                max_attempts: 3,
                // No pacing, so every case keeps the timing it was written with; a
                // case of the pacing's own asks for a settle (`Made::settle_ms`). In the
                // kit's paced mode, a case that asks for none has the daemon's settle,
                // counted as passed at the first look at rest.
                settle_ms: if paced && made.settle_ms == 0 {
                    Limits::default().settle_ms
                } else {
                    made.settle_ms
                },
                settle_from_first_look: paced && made.settle_ms == 0,
                // The tries are the daemon's own unless a case says it runs with them off
                // (`Context::tries_off`): the suite runs as the product ships.
                turn_retry_ms: made.turn_retry_ms,
            },
        };
        let dispatcher = Dispatcher::new(seams.clone());
        host.attach(&dispatcher);
        let lets_go = LetsGoOfTheFile(Rc::downgrade(&ledger));
        Self {
            executor,
            recorder,
            ledger,
            time,
            timers,
            host,
            background,
            adapter,
            codex,
            app_settings,
            roles,
            trace,
            log,
            pane_env,
            launch_files,
            launch_ids,
            credentials,
            computer_use,
            copies,
            dispatcher,
            seams,
            restarted: RefCell::new(Vec::new()),
            file,
            _lets_go: lets_go,
            _dir: dir,
        }
    }

    /// Runs `work` and all it begins to stillness: its answer.
    pub fn run<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> T {
        self.finish(self.executor.start(work))
    }

    /// Runs what was started, and all it begins, until `answer` is there. A
    /// sleep the work waits on ends once nothing else can move, as a timer
    /// does in JavaScript's loop, the earliest first.
    pub fn finish<T>(&self, answer: Answer<T>) -> T {
        loop {
            self.drain();
            if answer.ended() || !self.timers.fire_next() {
                break;
            }
        }
        answer
            .take()
            .expect("the work waits on nothing the test releases")
    }

    /// Runs everything started to stillness, its sleeps not ended: what
    /// waits on one keeps waiting, as before a timer is due.
    pub fn settle(&self) {
        self.drain();
    }

    /// Runs everything that can move, a harness's launch plan made on a thread of its own
    /// (a production adapter's) waited out: the work it wakes runs too, so that a case reads
    /// the same state however long the system takes over it.
    fn drain(&self) {
        self.executor.drain();
        let began = std::time::Instant::now();
        while cf_harness::testing::plans_under_way() {
            assert!(
                began.elapsed() < std::time::Duration::from_secs(60),
                "a launch's plan did not end"
            );
            std::thread::yield_now();
            self.executor.drain();
        }
    }

    /// One pass, everything it began run to stillness.
    pub fn pass(&self) -> Result<(), EngineError> {
        let dispatcher = Rc::clone(&self.dispatcher);
        let pass = self.operation("pass", json!([]), nothing, async move {
            dispatcher.pass().await
        });
        self.run(pass)
    }

    /// A project opened (`dispatcher.openProject`), `request` as the API
    /// gives it, run to stillness.
    pub fn open_project(&self, request: Value) -> Result<Option<ProjectView>, EngineError> {
        self.opened(request, staffed)
    }

    /// A project opened as [`Context::open_project`] opens one, but with a request that says
    /// nothing of the compaction left as it is: the ledger gives it the size a new project
    /// starts on (T-1400).
    pub fn open_project_as_asked(
        &self,
        request: Value,
    ) -> Result<Option<ProjectView>, EngineError> {
        self.opened(request, as_node_asked)
    }

    fn opened(
        &self,
        request: Value,
        read: fn(&Value) -> Value,
    ) -> Result<Option<ProjectView>, EngineError> {
        let dispatcher = Rc::clone(&self.dispatcher);
        let asked = request.clone();
        let opening = self.operation("openProject", json!([request]), answer, async move {
            let request = NewProject::from_json(&read(&asked))?;
            dispatcher.open_project(request).await
        });
        self.run(opening)
    }

    /// A project with its chief window up, `workers` (standard workers on
    /// Claude Code) its staff from the start (`withStaff`).
    pub fn with_staff(&self, workers: &[&str]) -> ProjectView {
        let staff: Vec<Value> = workers
            .iter()
            .map(|agent| member(agent, "worker", "standard"))
            .collect();
        // Several standard workers hold one slot, as the update leaves a slot several hold:
        // all take work until the person meets the rule (the tests stand them in for one another).
        cf_ledger::testing::without_the_slot_rule(|| self.open_project(app(staff)))
            .expect("a project with its staff")
            .expect("the project, not deleted")
    }

    /// A tiered staff (`withTiers`): standard workers (`workers`), a light
    /// worker, and two standard reviewers.
    pub fn with_tiers(&self, workers: &[&str]) -> ProjectView {
        let mut staff: Vec<Value> = workers
            .iter()
            .map(|agent| member(agent, "worker", "standard"))
            .collect();
        staff.extend([
            member("hera", "worker", "light"),
            member("calliope", "reviewer", "standard"),
            member("astraeus", "reviewer", "standard"),
        ]);
        cf_ledger::testing::without_the_slot_rule(|| self.open_project(app(staff)))
            .expect("a project with its tiers")
            .expect("the project, not deleted")
    }

    /// [`Context::open_project`] for a staff that seats several members in one slot, as the
    /// update leaves a slot several hold: the ledger refuses such a list now, and the router
    /// still ranks the members of one (all take work until the person meets the rule).
    pub fn open_project_overflowing(
        &self,
        request: Value,
    ) -> Result<Option<ProjectView>, EngineError> {
        cf_ledger::testing::without_the_slot_rule(|| self.open_project(request))
    }

    /// The project as the ledger has it now.
    pub fn project(&self, project: i64) -> ProjectView {
        self.ledger
            .borrow()
            .project(project)
            .expect("the ledger read")
            .unwrap_or_else(|| panic!("no project {project}"))
    }

    /// The id of `handle` in `project`, as the ledger has it now.
    pub fn id(&self, project: i64, handle: &str) -> i64 {
        self.project(project)
            .participants
            .into_iter()
            .find(|participant| participant.handle == handle)
            .map(|participant| participant.id)
            .unwrap_or_else(|| panic!("no @{handle} in project {project}"))
    }

    /// A task from the chief to `to` by name (`ledger.createTask`).
    pub fn give(&self, project: i64, to: &str, body: &str) -> TaskCreated {
        self.create_task(
            project,
            NewTask {
                from: "chief".to_owned(),
                to: Some(to.to_owned()),
                body: body.to_owned(),
                ..NewTask::default()
            },
        )
    }

    /// A task as the ledger is asked for it (`ledger.createTask`).
    pub fn create_task(&self, project: i64, task: NewTask) -> TaskCreated {
        self.ledger
            .borrow_mut()
            .create_task(project, &task)
            .expect("a task")
    }

    /// Task `number` of `project`, with its thread.
    pub fn task(&self, project: i64, number: i64) -> TaskThread {
        self.ledger
            .borrow()
            .task(project, number)
            .expect("the ledger read")
            .expect("the task")
    }

    /// Moves the clock on by `ms`.
    pub fn advance(&self, ms: i64) {
        self.time.settle_at(self.time.wall_ms() + ms);
    }

    /// Sets the machine's time by `ms`, back where it is negative: the wall clock steps, no
    /// time passes on the clock that does not (`Time::monotonic_ms`).
    pub fn step_wall(&self, ms: i64) {
        self.timers.step_wall(ms);
    }

    /// The ledger's file, changed by `change` while no ledger holds it, as an earlier
    /// build or a start that stopped partway left it, and opened again as a start
    /// opens it.
    pub fn edit_ledger(&self, change: impl FnOnce(&std::path::Path)) {
        let mut ledger = self.ledger.borrow_mut();
        ledger.close_in_place().expect("the file is given up");
        change(&self.file);
        *ledger = open_ledger(&self.file, ledger_options(&self.time, &self.recorder))
            .expect("the ledger opens again");
        ledger.keep_test_file_owner(Rc::clone(&self._dir));
    }

    /// The ledger as the version before the staff as slots left it, and opened as a start
    /// opens it: every row the ledger holds now is copied, table by table and column by
    /// column where the earlier schema has them, into a ledger of that schema (the
    /// migrations before the update), and the file is opened again, so the update runs
    /// over it as it runs over a person's. For a test that seats a staff the slot rule now
    /// refuses (members several to a slot) and must find it whole after the update.
    pub fn reopen_as_before_the_update(&self) {
        let seated = || -> Vec<String> {
            let ledger = self.ledger.borrow();
            let mut read = ledger
                .sqlite()
                .prepare(
                    "SELECT quote(id) || quote(project_id) || quote(handle) || quote(backup_of)
                            || quote(member_id) || quote(left_at)
                       FROM participant ORDER BY id",
                )
                .expect("the staff read");
            read.query_map([], |row| row.get(0))
                .expect("the staff")
                .map(Result::unwrap)
                .collect()
        };
        let before = seated();
        assert!(!before.is_empty(), "a staff to carry over the update");
        self.edit_ledger(|file| {
            use rusqlite::Connection;
            let earlier = file.with_file_name("before-the-update.db");
            let _ = std::fs::remove_file(&earlier);
            let new = Connection::open(&earlier).expect("the earlier ledger");
            cf_ledger::migrate(&new, &cf_ledger::MIGRATIONS[..43]).expect("the earlier schema");
            new.execute_batch("PRAGMA foreign_keys = OFF")
                .expect("keys off");
            new.execute(
                "ATTACH DATABASE ?1 AS now",
                [file.to_str().expect("a path")],
            )
            .expect("the ledger as it is");
            let tables: Vec<String> = new
                .prepare(
                    "SELECT name FROM main.sqlite_master WHERE type = 'table'
                        AND name NOT LIKE 'sqlite_%' ORDER BY name",
                )
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            let columns = |schema: &str, table: &str| -> Vec<String> {
                new.prepare(&format!("PRAGMA {schema}.table_info(\"{table}\")"))
                    .unwrap()
                    .query_map([], |row| row.get::<_, String>(1))
                    .unwrap()
                    .map(Result::unwrap)
                    .collect()
            };
            for table in tables {
                let held = columns("now", &table);
                let shared: Vec<String> = columns("main", &table)
                    .into_iter()
                    .filter(|column| held.contains(column))
                    .collect();
                if shared.is_empty() {
                    continue;
                }
                let list = shared
                    .iter()
                    .map(|column| format!("\"{column}\""))
                    .collect::<Vec<_>>()
                    .join(", ");
                new.execute_batch(&format!(
                    "INSERT INTO main.\"{table}\" ({list}) SELECT {list} FROM now.\"{table}\""
                ))
                .unwrap_or_else(|failed| panic!("{table} copied to the earlier ledger: {failed}"));
            }
            new.execute_batch("DETACH DATABASE now").expect("detached");
            drop(new);
            for suffix in ["", "-wal", "-shm"] {
                let name = format!("{}{suffix}", file.display());
                let _ = std::fs::remove_file(&name);
            }
            std::fs::rename(&earlier, file).expect("the earlier ledger in place");
        });
        assert_eq!(
            self.ledger
                .borrow()
                .sqlite()
                .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .expect("the schema"),
            cf_ledger::SCHEMA_VERSION as i64,
            "the update ran"
        );
        assert_eq!(
            seated(),
            before,
            "the update keeps every member, session and backup where it was"
        );
    }

    /// The test is over: nothing may have failed unseen, and the engine and
    /// the ledger are closed, its file left to read.
    pub fn close(self) -> Closed {
        let failures = self.log.failures.borrow().clone();
        assert!(failures.is_empty(), "nothing failed unseen: {failures:?}");
        let events = self.recorder.events();
        let Self {
            executor,
            ledger,
            dispatcher,
            restarted,
            host,
            adapter,
            seams,
            credentials,
            file,
            _dir: dir,
            ..
        } = self;
        drop((
            executor,
            dispatcher,
            restarted,
            host,
            adapter,
            seams,
            credentials,
        ));
        let ledger = Rc::try_unwrap(ledger)
            .unwrap_or_else(|_| panic!("something of the test still holds the ledger"));
        drop(ledger.into_inner());
        let dir =
            Rc::try_unwrap(dir).unwrap_or_else(|_| panic!("something still holds the test home"));
        Closed { events, file, dir }
    }
}

/// The project `withStaff` and `withTiers` open: `/work/app`, the chief on
/// apollo, `staff` from the start.
fn app(staff: Vec<Value>) -> Value {
    json!({
        "directory": "/work/app",
        "name": "app",
        "chief": { "harness": "claude-code", "model": "claude-opus-5" },
        "staff": staff,
    })
}

/// A project's request as a test gives it, as Node's was given (each member named by its
/// ready-made agent, `{agent: 'zeus', …}`), as this ledger takes it (harness-models): the
/// agent's name is the member's model's name, so its handle is the one Node's had, and its
/// model is the one Node's roster gave that agent ([`MODELS`]), none for any other, as
/// Node's roster gave none. A request that says nothing of the compaction stays on each
/// harness's own point here, as every project of these tests has been (the launches and the
/// events they hold are those of a project with no size): a size, or `null`, said by the
/// test is kept, and the default a new project starts on is held by
/// [`Context::open_project_as_asked`] and the ledger's own tests (T-1400).
pub fn staffed(request: &Value) -> Value {
    let mut request = as_node_asked(request);
    if let Value::Object(fields) = &mut request {
        fields.entry("compaction").or_insert(Value::Null);
    }
    request
}

/// [`staffed`]'s request, with nothing of the compaction said for the test.
fn as_node_asked(request: &Value) -> Value {
    let mut request = request.clone();
    if let Some(Value::Array(staff)) = request.get_mut("staff") {
        for member in staff.iter_mut() {
            *member = modelled(member);
        }
    }
    request
}

/// A member as a test gives it, as this ledger takes it: see [`staffed`].
pub fn modelled(member: &Value) -> Value {
    let mut member = member.clone();
    if let Value::Object(fields) = &mut member {
        if let Some(Value::String(agent)) = fields.shift_remove("agent") {
            if let Some((_, model)) = MODELS.iter().find(|(name, _)| *name == agent) {
                fields.insert("model".to_owned(), json!(model));
            }
            fields.insert("modelName".to_owned(), json!(agent));
        }
    }
    member
}

/// A member of a project's first staff, on Claude Code.
fn member(agent: &str, role: &str, tier: &str) -> Value {
    json!({ "agent": agent, "harness": "claude-code", "role": role, "tier": tier })
}

/// A test's engine, closed: what it asked of its seams, and its ledger's
/// file, there until this is dropped.
pub struct Closed {
    pub events: Vec<serde_json::Value>,
    pub file: PathBuf,
    pub dir: tempfile::TempDir,
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows will not remove a folder from under a file that is open, and a task left in a local
    /// set may hold the ledger when the context goes: the folder stayed for good, with its
    /// `consensflow.db` (T-1333). The ledger lets go of its file with the context.
    #[test]
    fn a_context_leaves_nothing_of_its_folder_though_something_still_holds_its_ledger() {
        let context = Context::new();
        let folder = context.file.parent().unwrap().to_path_buf();
        assert!(
            folder.join("consensflow.db").exists(),
            "the ledger's file is there"
        );
        let held = Rc::clone(&context.ledger);
        drop(context);
        assert!(
            !folder.exists(),
            "the folder of the context is gone, the ledger held or not: {folder:?}"
        );
        drop(held);
    }

    #[test]
    fn a_borrowed_ledger_releases_the_context_home_when_its_test_thread_ends() {
        let folder = std::thread::spawn(|| {
            let context = Context::new();
            let folder = context.file.parent().unwrap().to_path_buf();
            let ledger = Rc::clone(&context.ledger);
            let borrowed = ledger.borrow_mut();
            drop(context);
            assert!(folder.exists());
            drop(borrowed);
            folder
        })
        .join()
        .unwrap();
        assert!(!folder.exists(), "the context left {folder:?}");
    }
}
