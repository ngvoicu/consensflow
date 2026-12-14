# What Node answered: cf-harness's recordings

These files were recorded from Node's harness code (launch and channels, the
harnesses' record readers and quota, the harness admin and the detection beside
it, the stale Claude hooks), which is gone, and are fixed. Nothing records them
again: they hold the Rust harness code to what Node answered, and a change that
moves one is made in the file by hand, on purpose, with the reason in the commit.
The recorders ran Node's modules and went with them; they are in the flip release
`v3.0.0-alpha.82`, and in `21297242`, the commit before they were deleted.

| Folder | What Node answered | Read by |
|---|---|---|
| `launch/` | `tables.json`: the pure functions of the launch (windows' command lines, admissions, the record states, the console text and the rest). `scenarios.<platform>.json`: each adapter's scenarios played (Claude Code, Codex, Pi, Devin), a set a platform, since a launch names the platform's own paths and programs. `coverage.json` is written by hand: it counts every table and every harness's scenarios, and says which Rust test answers each, or the landing it waits for | `../launch/` |
| `records/` | `sequences.json.gz`: the scenarios of the chunked suite, each record written a piece at a time with a look after each. `suite.json.gz`: the cases of the completion and harness-version suites. `sweep.json.gz`: each JSONL fixture with one part of a record changed. `tables.json`: quota's functions and `localeCompare`, as tables. A scenario file holds one scenario a line, gzipped; readings are compared after unzipping, never as bytes (zlib's header names the platform that wrote it). The recorder set `TZ` first, for the resets that name no zone. The fixtures the scenarios read are `tests/engine/fixtures/completion` | `../records/` |
| `admin/` | `tables.json`: the layouts that are no more than a text, which hold on every system. `scenarios.<platform>.json`: each scenario played, one set a platform, since a CLI is found at the platform's own places under its own names and a path is joined with its own separator; the Windows one was recorded on Windows | `../admin/` |
| `claude/` | `stale-hooks.json`: what `staleClaudeHooks` reported over settings files given as `text`, as the `hex` of bytes that are no text, or as neither for none: the `events` it named, or what it `throws` | `../host_payloads.rs` |

## Where the Rust code departs from what Node answered

A departure is kept on purpose, and the recordings it moves are moved by hand,
once, with the reason here and in the commit.

- **Claude Code launches drop `--add-dir` (matching ConsensFlow 4).** Node's
  Claude launch passed `--add-dir <launch>/role` beside
  `--append-system-prompt-file`, and later `--add-dir <specmint>` for a chief's
  own Specmint copy. Recent Claude Code releases stop every start on a
  per-session `"Adding a new directory:"` trust dialog for `--add-dir` whose
  wording and footer hints keep changing. Claude Code reads
  `--append-system-prompt-file` without `--add-dir`, and a chief's own Specmint
  copy now goes into `permissions.additionalDirectories` of the launch's
  `--settings` file, which grants access without prompting. In each of
  `launch/scenarios.darwin.json` and `launch/scenarios.win32.json`, the 39
  Claude launch `argv` arrays had their `"--add-dir",
  "$ROOT/consensflow/integrations/claude/<id>/role"` pair removed; all other
  recorded fields and files on disk stay as they were.

- **T-2552 Codex broker admission has its own deadline and safe cause.** Node's
  recording starts a three-second delivery clock before `pane.claim`; Rust now
  starts a fresh ten-second broker budget after a successful claim and guards
  the deadline when its connection opens. Uncertain replies carry a sanitized
  structured `DeliveryCause` rather than the generic `native-queue-admission`.
  In each launch recording, 52 Codex broker steps in 20 scenarios move for
  the new expiry, timers, pending/settled outcomes, and diagnostic reasons.
  In particular a claim held over the old limit may now reach the broker, and
  requests still within the new budget remain pending. The scenario names
  preserve the original Node cases; all other recorded behavior stays as it was.

- **T-2377 Pi's own word says whether its turn runs.** Node's Pi reader settled a turn by the
  extension's settlement file naming the last step, or by the session file's own time being 120 s
  old, and read the extension's working marker as a turn in flight while no file was there. Rust
  reads the extension's word of Pi's run state (`<launch>.state.json`, the brain's
  `architecture/pi-turn-state.md`); with none, the quiet is counted from the last entry a request
  can follow, by that entry's own time, and the older extension's files are no word. No
  recording was edited: the records player holds each Pi look to Node's but for its turn
  (`inFlight`, `settlement`, `failed`), and an older marker's look with no file to Node's empty
  turn; it counts those looks (128) and holds their words, quota and failures' words to Node's.
  In both platforms' launch recordings the extension's text and its hash were replaced by the new
  extension's in every Pi scenario, and the steps that wrote the older extension's files were
  edited by hand to write its word instead: the working marker became a `working` word, each
  settlement file naming a leaf a `rest` word at that leaf after one ended run, whose last end is
  that leaf (T-2401 wrote the word's `last` in place of its list of ends).

- **T-1986 Codex's launch survives a slow first start.** Node's launch gave Codex's
  app-server ten seconds from its spawn to answer both requests. Rust gives it ten
  seconds for the reply to `initialize` and then sixty for the read of the
  configuration, asks the whole dialogue once more after either silence, and says in
  the refusal which of the two it was (a protocol error is refused at once, in Node's
  words, never asked again). In each of the Darwin and Windows launch recordings the
  two scenarios of a silent app-server (`says nothing in ten seconds`, `answers
  initialize and then nothing`) were edited by hand: a second scripted child, a second
  `advance`, and the records of those steps as the Rust launch plays them; their first
  record is Node's own, but for the read's timer of 60000 in place of 10000.

- **The Admin's verdict is the launch's own check (T-1969, P2 A2).** For Codex, Devin and Muse
  Code a row's `setup` and its version are the launch's check of the CLI, asked through the
  launches' own map of probes and not through the admin's capture: a probe runs in no folder of
  its own, with 30 s and 128 KiB (Node's probe took 3 s and 8 KiB, in the home), and a Codex is
  also asked `queue --help`, which Node's scenarios never scripted. In both platforms'
  recordings every step that looked at a Codex gained its `setup` (`unchecked`: the scenario
  scripts no queue), and every step that asked one of the three for its version moved its
  recorded call. A CLI's `--version` is asked once as the file is on disk, so three scenarios
  (the row kept five minutes, the look dated when it began, the update whose first look is
  older than five minutes) no longer ask for the later answers their effects held: those are
  dropped. The steps were moved by hand, once, to what the admin now says. A probe whose last
  caller stopped waiting (a look cut at its time) leaves the map, so a CLI's version a cut look
  never got is asked again at the next look: the look dated when it began holds a second answer
  for it, and its step 4 records the second `--version` run (T-2068).

- **Tested releases on the Admin row (T-1968).** Both platform scenarios now
  include `tested` after `update`, including on missing harnesses. The installed
  release is read only from the CLI's own complete version line (or Muse's pin),
  and a recognized release is also the displayed and compared version. The
  scenario runner masks `tested.newest` as `<newest tested>` so a declaration
  bump does not rewrite the recordings. The threshold and the feed/CLI/declaration
  round trip have separate assertions; the other recorded fields are unchanged.

- **T-1715 shorter adapter text.** In each of the Darwin and Windows launch
  recordings, 88 recorded role files use the shorter Codex introduction and 88
  recorded child configuration files use its shorter identity/board sentence.
  Three Darwin scenarios that simulate a Windows Devin launch and 106 Windows
  recorded files use the shorter Windows path instruction. These are literal
  edits to the file contents in the recordings; the scenarios, launch assembly,
  paths, and native Codex instructions are unchanged.

- **A Codex input told twice** (2026-10-10, found by the live image-designer
  test). Codex writes the input of a turn twice, in the same turn and with the
  same words: as the model's message (`response_item`, a user's message with an
  id like `msg_…`) and as the item it completes itself (`item_completed`, a
  `UserMessage` under an id of its own). Node's reader listed both (its case was
  named "native ids survive duplicate text"), so a task's transcript showed the
  brief twice. The Rust reader lists the input once, as the telling that came first
  and under its id, and counts: two inputs that say the same words are two
  items, the same words in another turn are another item, and a message with
  no twin (the environment Codex adds, a fork's inherited message) stays.
  `records/` moved for it in 39 of its 399 scenarios, all of them Codex's, in
  every reading that lists such an input: 6 of `sequences`, 13 of `suite`, 20 of
  `sweep`. Each such reading lost the repeated user item and nothing else (its
  other items, their order, `inFlight`, `failed`, `quota` and `settlement` are
  Node's); no look was added or taken, so the counts in `../records/main.rs` stand.
- **A Claude window on a Mac is denied reads of the Music and Photos libraries** (2026-11-03,
  T-1194, a user's Mac showed "Allow ConsensFlow to access your music, video activity, and media
  library in Apple Music?" over a Claude Code window). Node wrote a window's settings file with
  `permissions` holding the permission mode alone. On a Mac the Rust adapter adds `deny`, four
  reads (`Read(~/Music)`, `Read(~/Music/**)`, `Read(~/Pictures/*.photoslibrary)` and its
  contents), unless the window's folder is inside one of them (`claude/install.rs`,
  `private_reads`). `launch/scenarios.darwin.json` moved for it in the 43 settings files its
  Claude scenarios recorded (`tools/move_claude_private_reads_goldens.py`, which can be run again
  after a merge); the Windows recording is as Node left it, since nothing is denied there.
- **A Claude window opened again on a turn the app's quit cut** (2026-10-11, the
  human's report that the daemon seemed not to send responses; found by
  `npm run live:resume-cut` and `npm run live:restart-cut`). The quit ends a
  window with its turn at work, and the daemon that starts again resumed the
  chief on that conversation (since 2026-10-12 the human's Resume does, and a
  start opens nothing): a record whose last turn has no end. Claude 2.1.296
  resumed there waits at its prompt, status idle, and writes nothing of the turn;
  Node read such a window at work for good, since its record said the turn was
  in flight, and nothing was delivered to the chief until the human typed to it.
  The Rust adapter reads a window opened with no message of its own at rest, by
  Claude's status, while its record holds no more than it did when the window
  was opened (`shared/left_open.rs`). `launch/` moved for it in one step of
  one scenario, `claude: a conversation Claude kept is resumed on its session,
  and its window looks there`, step 5, in both platforms' recordings, which now
  carry a `kept` difference there: Node's answer `settled: false`, Rust's `true`.
  Pi has the same rule, with its extension's word for a window that has seen no
  turn begin; it moved none of the recordings.

- **A turn that ends with agents pending** (2026-10-11, found when a chief's
  result waited twelve minutes for its four research agents). Claude Code writes,
  on the `turn_duration` that ends a turn, how many background agents and
  workflows are still running (`pendingBackgroundAgentCount`,
  `pendingWorkflowCount`; left out when none). Node's reader took a record that
  named any as no end of the turn, which then stayed in flight until the last
  agent finished, and every message for the window waited. The Rust reader takes
  it for the end of the turn, as it takes a stop hook's summary (a ConsensFlow
  window's Stop hook makes Claude Code write one before every `turn_duration`),
  and says the agents are pending (`agentsPending`, said only when true, which no
  reading of Node's has). A count that is no count (a string, a fraction, a number
  below 0) is still no end of the turn. `records/` moved for it in 4 of its 399
  scenarios, all of `suite`: the readings of `claude-v263` and `claude-v265`
  (captures of Claude Code 2.1.263 and 2.1.265, whose `turn_duration` 2.1.305,
  the newest seen, still writes) whose records say a count of 1 (of agents and
  of workflows, two each) are settled, the answers a turn's end completes are
  complete, and they say `agentsPending`; the six that say a count of none (−1,
  `"0"`, `null`) are Node's still. No look was
  added or taken, so the counts in `../records/main.rs` stand.

- **A Devin wire log replaced** (2026-10-16, Astra's and Sol's reviews of the fix of
  the field report B1). Node took a wire log that shrank for one replaced and read it
  from its start, and any other for the one it had read: one as long as the last was
  read as nothing new, and one emptied kept the old offset, so what was written in it
  next was read from where the old one ended. Since a window's readiness reads the
  permission mode from it, a configuration rewritten from `bypass` to `normal` at its
  size was read as `bypass`. The Rust reader takes a log that shrank, that begins
  with other bytes than the ones it read, or that was written to and did not grow,
  for another, and reads it from its start, the mode of the one before forgotten
  (`devin/wire_log.rs`). `launch/` moved for it in one step of each of two
  scenarios, in both platforms' recordings, which now carry a `kept` difference
  there: `devin: a wire log replaced by one of the same size is not seen to change`,
  step 5, and `devin: a wire log emptied and written again is read on from where
  the old one ended`, step 7, where Node's answer is the window at rest and Rust's
  the window switched to the conversation the new log names.

- **A Codex window opened on a thread waits for its broker to name it**
  (2026-10-20, a 2-hour live run on Windows of 2026-10-19: a Codex chief opened again
  at rest after the app's restart read "starting" for 78 minutes, and nothing
  reached it). Node's `started` of a window opened on a thread answered at once,
  with no question of the broker, so a broker that never named the thread was
  never noticed. The Rust adapter asks the broker as it does for a new window,
  for at most the same minute (`codex/adapter.rs`). `launch/` moved for it in
  one step of one scenario, in both platforms' recordings: `codex: a conversation
  Codex kept is resumed on its thread, and its window has nothing to learn`, step
  2, which is now served the broker's word that the window shows its thread, and
  records the one `GET /session` it asks; its answer is Node's, `null`. And the
  broker is asked once more at the deadline (the reviews of round 1: a thread named
  after the last look before it was the window's, and the chief was closed at
  work), which moved one more step: `codex: a thread never named in a minute is an
  error`, step 3, which records one `GET /session` more, at the minute; its answer
  is Node's.

- **A Codex record is read by the names Codex writes** (2026-10-21, 3.0.6 item 10).
  Node's reader took other names where the usual one was none: `Text` for a
  content part's `text`, a record's `id` for its `call_id` and for a sub-agent's
  `agent_thread_id`, and for a command's `aggregated_output` its `formatted_output`
  or its `stdout` and `stderr` joined. No rollout of Codex holds one of them in
  place of the usual name (619 rollouts on the Mac, 0.77 to 0.163.0, and 119 on
  Windows), so the Rust reader reads the usual names only
  (`codex/record.rs`, `codex/record/fields.rs`). `records/` moved for it in one
  scenario of `sweep`: `sweep 7: codex/errored-task-complete.jsonl, record 8,
  payload.item.agent_thread_id nulled`. Node took the record's `id` for the
  nulled name, so the sub-agent it started was never reported done and the turn
  stayed in flight; the record now names no agent, and the turn is settled. Its
  one look read `inFlight: true` and `settlement: in-flight`, and reads `false`
  and `settled` now; its items, `failed` and `quota` are Node's.

- **A Claude message goes on after the advisor's answer in an item of its own**
  (2026-10-26 and 2026-11-08, T-262 and T-878: T-593's result, m-4165 on 3.0.6-alpha.2,
  began with the line its worker wrote before it asked the advisor). Claude Code writes
  the advisor's call and its result (`server_tool_use` and `advisor_tool_result`) as
  blocks of the message that asks it, a record a block, so a message can say something,
  call the advisor, hold its answer and go on. Node's reader made that message one item
  whose text joined every record's, placed after the advisor's tool item by its last
  record, so a worker's final answer began with the words it wrote before the call. The
  Rust reader ends the message's item where it holds a result and goes on in an item of
  its own, whose id is the uuid of the record that goes on; the record that holds the
  result alone is no place of the words before it (`claude/record/items.rs`,
  `replay.rs`). Only a `tool_result` or an `advisor_tool_result` block is a result
  (`project.rs`), so no other server tool's call splits a message, as none made a tool
  item before. `records/` moved for it in 36 of its 372 scenarios, all Claude's, in 49
  readings: 15 readings of 2 scenarios of `sequences`, 22 of 22 of `suite` and 12 of 12
  of `sweep`. In 47 of them the one item of such a message is two, the words before the
  result (incomplete, at the time of the last record that said something of them) and
  those after it (with Node's `complete` and `at`), with the advisor's tool item between
  them; the first item's text is Node's up to the result, and the two texts, joined with
  a line between, are Node's (in two of them, looks of `read in pieces` taken before the
  message went on, the second item has no words yet, and the first alone is Node's
  text). In the other 2 the message has said nothing after the result yet, and its
  item's `at` is its last record before the result, not the result's. Nothing else of
  any reading moved, and no look was added or taken, so the counts in
  `../records/main.rs` stand.

- **No first message on a command line** (2026-10-24, T-432). A worker sent SIGINT
  to every process whose `ps` line matched "xtask plants", and two other workers'
  Claude windows closed: Node's adapters gave Claude Code, Pi and Codex their
  window's first message, a task's brief, as the last argument of the window's
  command line, which every process on the machine reads (`/bin/ps` is set-uid root
  on macOS) and every kill or wait by pattern matches. Claude Code's, Pi's and
  Codex's windows now open with none, and are delivered it once they are up as
  every later message is (`FirstMessage::Delivered`); Devin still reads its own from
  a file. Pi's role text goes by its file,
  which `--append-system-prompt` reads where the path names one. `launch/` moved for
  it: in `tables.json`, the 162 windows of Claude Code, Pi and Codex given a seed
  lost it from the end of their arguments; in each platform's scenarios, the 108
  launches of those three given a message lost it from the end of their `argv`, and
  Pi's 59 launches name the role's file after `--append-system-prompt` in place of
  its text (the file `--skill` names). Nothing else of a step moved.

- **A message through Pi's inbox is its owner's alone** (2026-10-26, T-762, the
  class of Calliope's P2 on T-697: every file the harness writes that holds a
  prompt is owner-only). Node made the folders of Pi's channel with its default
  `0o777` and wrote each message's record with `0o666`, so under a usual umask a
  message's words were anyone's to read beside a launch's own files, which are
  `0o700` and `0o600`. The Rust channel makes the inbox and the acknowledgements'
  folder `0o700` and writes the record, and its temporary, `0o600`
  (`pi/channel/send.rs`). `launch/` moved for it in the macOS recording alone
  (Windows keeps no modes), in 29 steps of 22 Pi scenarios: 65 modes, the `inbox`
  and `ack` folders from 493 to 448 (21 each) and the `inbox/m-….json` records and
  their `.tmp` from 420 to 384 (23). Nothing else moved: with those modes put back,
  each step reads as Node recorded it.

- **No file URLs** (2026-10-29, T-569, RMOC-20 of a harness's removal). Node turned a path
  into a file URL (`toFileUrl`) for the one harness that was given its folders as URLs,
  and the launch player read a root in five forms besides the plain one (JSON text, a URI,
  a second URI, form-encoded, and a file URL). No harness asks for one now: Rust has
  no such function, and the player keeps the plain root. `launch/tables.json` lost its
  `fileUrl` table (295 rows) and `coverage.json` its row; nothing else moved, and each
  other table has the rows it had. The move is `tools/drop_file_url_goldens.py`.

## The launch scenarios

A scenario of `launch/scenarios.<platform>.json` is data, and the Rust player
(`../launch/scenarios.rs`) plays it step by step. Some steps set the scene and
record nothing: stand-in CLIs (`executable`, found and never run; `standIn`,
answering by its arguments), files and folders (`write`, `append`, `mkdir`,
`remove`), a SQLite store of a harness's own (`db`: `open`, `exec`, `run` with its
`params`, `close`), a harness's own status files, what the engine tells a window
(`opened`, `follow`), and whether looks at a harness's record wait to be released
(`holdLooks`). The others are recorded:

- `prepare`, `observe`, `ready`, `deliver` and `started` begin that work on the
  adapter or its window, through a pane host that answers each request as the
  step scripts it (`answers`), at once or held (`{held: true}`), for the pane
  `p1-zeus` of generation 1 unless the step names its `pane`; a peer on loopback
  that answers each `fetch` by its route as the step scripts it (`served`); and
  the programs `spawn` starts (`children`), a prepare's too.
- `release` answers a held host request (`release: op, answer`), a held fetch
  (`release: 'GET /session', answer`) or a held look (`release: 'look'`);
  `releaseBody` ends a held body (`releaseBody: route, body`).
- `advance` moves the clock by that many milliseconds, firing the timers due on
  the way one at a time.
- `close` closes the window as the engine does: its launch's files go, and the
  work still waiting on it keeps its hold.

After each, the work begun runs until it settles or waits on something a step
controls: a held request, a held look, a timer.

Nothing waits on the machine. The clock starts at 2026-09-19T12:00:00Z and moves
only when a step advances it; randomness is the stream the Rust fakes hand out,
byte `i` being `(i * 7 + 3) % 256`; a free port on loopback is the next from 41000
up; and `fetch` is the scripted peer. What an adapter makes with the system's
default modes comes out as the mask 022 leaves it, on every machine. Timers fire
when due, one at a time, the first armed of those due together first, and the work
runs until it holds still before the next fires. (Node fired timers due together
in one go; the recorder refused a scenario where that would differ. One
difference stays, on purpose: on a slow disk Node could fire a later timer while
file work was in flight, and Rust never does.)

A step's record is the same on every run. Every path under the root is `$ROOT/…`
(in a file URL, a URL's query and JSON text as well), the bundle's `bin` is
`$ROOT/bundle/bin`, the hash that names Pi's bundle is `$HASH`, Node itself
`$NODE`, the process the run was `$PID`, one long dead `$DEAD`, and a second live
one a scenario names `$OTHER`. It lists the work that settled (its step, and what
it answered or threw), the work still waiting, the requests asked of the host and,
when there were any, of the peer (`fetches`), the size of every random draw, and
what the step did to the tree under the root. A step may carry `kept`: a
difference Rust keeps from Node on purpose, why, and how Rust's own work settles
instead.

## The records scenarios

A scenario of `records/` is data: its steps write files and stores under a root,
move the clock and look, and the Rust player (`../records/play.rs`) plays the same
steps against its own readers. Everything a reader reads of time is the
scenario's: the clock is stubbed and moves only by a step (it starts at
2026-09-21T12:26:40.000Z), and every file step sets the file's mtime to the clock,
one millisecond after the step before it. What a look read is written compactly:
each item once, in `items`, and each reading once, in `readings`; a look names its
reading, and when the cached reader handed back an object it had handed back
before, the look it handed it to (`sameAs`, and `quotaSameAs` for the quota). A
reason that is ConsensFlow's own sentence is kept as it is; one that is the
platform's (an errno line, SQLite's words, V8's) is written `unreadable:
«platform»`, since only its prefix is promised (`tables.json` carries the list of
ConsensFlow's own).

## The admin scenarios

A scenario of `admin/` is `{ name, env, files, effects, steps, kept }`:

- `env`: the environment the admin is given; `$ROOT` in any text is the
  scenario's own folder, made afresh.
- `files`: what the folder holds before the first step: `{ path, text,
  executable, mode }`, `{ path, link }` or `{ dir }`.
- `effects`: what the world answers, never the machine's own. `run`: the
  programs the admin runs (a version probe, an update), by the program's name and
  its arguments, each a list of answers in the order asked: `{ stdout, stderr }`,
  `{ error: { message, killed, stdout, stderr } }` as `execFile` rejects, or `{
  held: true }`. `latest`: the release each harness's feed says (`{ value }`,
  `{ error }` or `{ held }`). `fetch`: the answers of the network, in the order
  asked: `{ status, chunks }` (a redirect is a status `fetch` refuses), or `{
  failure }` (`refused`, `cut`, `stall`, `stall-body`).
- `steps`: `check` (`id`, `refresh`), `update` (`id`), `source` (`id`,
  `executable`), `detect`; each begun under its `name` and run until it waits on
  something a step controls; `release` (`kind`, `call`, `answer`) answers a held
  call; `advance` (`ms`) moves the clock, firing the timeouts due on the way;
  `write` and `remove` change the files.
- `kept`: a difference Rust keeps from Node on purpose: `{ step, name, why, rust
  }`, `rust` the answer Rust gives where Node's is recorded.

Nothing waits on the machine: the clock starts at 2026-09-19T12:00:00Z and moves
only when a step advances it, and `execFile` and `fetch` answer as scripted. A
step's record lists what settled (in the order begun: by name, with its result or
its `error`), what still waits, and the calls it made, by program (`capture`), by
harness (`latest`) and by address (`fetch`), each in its own order: which of two
harnesses asks first is up to the runtime. A path under the folder is `$ROOT/…`,
and the hash that names a bundle of an extension is `$HASH`.

- **A torn line of a record or a wire log** (2026-10-22, T-223 and T-248, from
  T-187's dry run and Calliope's reviews T-213 and T-246). A short write (a full
  disk, a process killed in a large write) leaves part of a record, and the next
  append makes one line of it and itself, which is not JSON for good. Node failed
  every look at a record holding one (`malformed JSONL at record N`), and every read
  of a Devin wire log holding one. The harnesses go on past such a line, and so does
  Rust: `shared/record/jsonl.rs` passes it over once a record follows it or its wait
  is over, and `devin/wire.rs` passes it over as `devin/wire_log.rs` did. `records/`
  moved for it in 12 looks, which `tests/records/main.rs` holds to what Rust reads
  instead. `launch/` moved for it in three steps of two scenarios, in both
  platforms' recordings, which now carry a `kept` difference there: `devin: a wire
  log with a line that is no JSON names no conversation, however many follow it`,
  step 5 (whose `kept` names the operation it settles, `op` 3, the `started` the
  minute's wait ends), where Node's answer is that Devin never said which session it
  opened and Rust's the session the line after it names; and `devin: a message is
  refused for a log that is not there, and for one that cannot be read`, steps 8 and
  10, where Node refused the message as the conversation unavailable and Rust as
  another conversation displayed, the torn line saying nothing.

- **A Codex window's role is on no command line** (2026-10-26, T-698). Node gave a
  Codex window its role as `-c developer_instructions=<JSON>` on the supervisor's
  command line, which the supervisor put on the app-server's and the TUI's as well:
  every user of the machine reads a command line (`ps` is setuid root on macOS), and
  a pattern that matched a role's words matched the window. The Rust adapter writes
  the same text (Codex's own instructions, then the role) to
  `integrations/codex/<launch>/developer-instructions.md`, 0600 in a folder 0700,
  and names it in the window's environment (`CF_CODEX_ROLE_FILE`); the supervisor
  reads it and its broker gives it to the TUI's main thread starts as their
  `developerInstructions`. `launch/` moved for it in 93 steps of the Codex
  scenarios, in both platforms' recordings: each launch's command line lost the
  two words of the setting and nothing else, its environment gained the variable
  after the bridge's, and its step's `tree` gained the launch's folder (and the
  folders above it the scenario had not made yet) and the file, whose `text` is the
  setting's JSON string read, where the file is new or its text changed; a step
  that closes the window lost them again (`removed`), as `forget_launch` removes
  them. The darwin rows were checked equal to what Rust reads, row for row; the
  win32 rows were moved the same way, paths written with `/` and no mode, as the
  recordings write every path. `no_codex_launch_of_either_platform_puts_its_role_on_a_command_line`
  holds both files to it. The move is `tools/move_codex_role_goldens.py`, which
  leaves a step already moved as it is: after a merge brings rows of the old shape,
  run it on each file and let the scenarios test check it, rather than merging these
  files by hand.
- **A hook run by the window's own `cf` by its whole path** (2026-11-01, T-1049). A window's
  shell can find another `cf` first on its PATH (Devin's login zsh on the Mac, Claude Code's
  login Git Bash on Windows, the Cloud Foundry CLI: T-972's live kit), so the question hooks of
  Claude Code and Devin, which Node wrote as the word (`cf hook claude`, `cf hook devin`), are run
  as Devin's session hook always was: by the bundle's `cf`, quoted (`'$ROOT/bundle/bin/cf' hook
  claude`; `cf.exe` on Windows). `launch/scenarios.darwin.json` and `scenarios.win32.json` moved
  for it, by hand: the `command` of that hook in the settings file of every Claude member's
  launch (42 a file) and in the config of every Devin member's (104 on the Mac, 105 on Windows),
  and nothing else.

- **A sub-agent starts without the window's role** (2026-11-01, T-1053, from T-766's
  probes of 2026-10-26). A member's sub-agent was given the member's role: a Codex child
  held it in its developer message on every route, and four of four children that could
  not answer something asked the board as the member (`cf ask`); a Claude Code
  `general-purpose` child listed the role's skill and, asked to, loaded it. Node wrote
  neither file below. `launch/` moved for it in 134 steps of each platform's
  recordings, and in nothing but these:
  - 41 steps of 40 Claude Code scenarios: the role's file
    (`role/.claude/skills/consensflow-<role>/SKILL.md`) opens with
    `disable-model-invocation: true` in its front matter, in one of its own before a text
    that has none (every scenario's role is such a text), so no model lists or loads it
    as a skill (`claude::install::not_for_the_model`); the window has the role in its
    system prompt as before;
  - 93 steps of 81 Codex scenarios: beside the role's file is `sub-agents.toml`, with its
    mode, whose `developer_instructions` are Codex's own and then the sentence that the
    child is not the window's agent (`codex::role::children`), made and removed with the
    role's file; and the launch's environment names it in `CF_CODEX_SUBAGENT_FILE`, after
    the role's variable, and the agent types it is for in `CF_CODEX_SUBAGENT_TYPES` after
    that: `default,explorer,worker`, Codex's own three, for no recording's configuration
    defines one of its own (one the owner defines stays theirs). The supervisor names the
    file to the app-server alone, for each of those types, with Codex 0.166.0's own words
    for it (`-c agents.<type>.config_file=…`, `-c agents.<type>.description=…`,
    `cf_proto::codex::agent_types`), which no recording holds.
  `no_codex_launch_of_either_platform_puts_its_role_on_a_command_line` holds every Codex
  launch of both files to naming it. A one-off mover replayed each scenario's files
  and wrote each step's `tree`; it was removed after the migration.

- **A failed Pi turn is settled by the session file's quiet, as a stopped or an aborted
  one is** (2026-11-01, T-781). Node's Pi reader settled a turn whose last step stopped
  or was aborted once the file had been quiet for 120 s, and never one whose last step
  failed: a failure with no evidence from the extension read `settlement: unknown`, with
  nothing in flight, for good, and the dispatcher publishes that as Working. Pi writes a
  new step for each retry (at most 60 s apart), so a failed step with nothing after it
  for 120 s is the last, as the other two are. `records/` moved for it in three readings
  of two scenarios, each a quiet 429 that says the quota is exhausted: `sequences`,
  `pi/provider-429.jsonl, read in pieces (quiet)`, the fourth and fifth readings, and
  `suite`, `pi: a 429, quiet, is exhausted`. `settlement` is `settled` in each where
  Node's was `unknown`; `inFlight`, `failed`, `quota` and the items are Node's. The
  other Pi readings are unmoved (a failure that is not yet quiet is in flight in
  both, and the extension's evidence settled it already). Moved by hand.
- **A Pi provider error is not a failed turn while Pi may retry** (T-1958, N35).
  A recorded first error had `failed: true` while the turn was in flight, so a
  dispatcher look could fail its working task during Pi's own retries. A failed
  Pi step now reads failed only when the extension's boundary or the quiet
  fallback settles it. In `records/`, nine in-flight readings of seven Pi
  scenarios moved from `failed: true` to `failed: false`; the quota, items,
  settlement and settled failures remain as before. The Pi refused-request
  observation in `launch/` moved the same one field on each platform. The new
  tests replay T-1939's recordings at every prefix and through the dispatcher.
- **A launch tells Pi that the pane draws hyperlinks** (2026-11-08, T-1315, the reviews of T-1291).
  The pane is xterm.js and draws OSC 8, but Pi (1.5.0) knows only the terminals it lists, and
  `ConsensFlow` is none: it printed a link as `words (address)` text, which Pi's own rows, written
  with CR/LF, cut where its width ended. Node started it with no such variable. Every Pi window now
  starts with `PI_HYPERLINKS=1` (its `detectCapabilities`), the last variable of its environment
  and for that launch alone: no settings file of the owner's is written, and Pi's own
  `terminal.hyperlinks` setting is read after the variable, so an owner's choice wins. Nothing else
  in Pi's tree reads the variable, but the commands a window runs inherit it, and one that imports
  Pi's TUI library can write OSC 8 into piped output (T-1323 reproduced it); the general
  `supports-hyperlinks` package ignores it, so the commands that use it are unchanged. **Claude
  Code is not given one** (taken out again, T-1323): `FORCE_HYPERLINK=1` is the switch of its
  check, but `supports-hyperlinks` answers it before it asks whether stdout is a terminal, so the
  commands the window runs inherited it and wrote OSC 8 into their output (ESLint's pretty
  formatter, piped, `--no-color`), which breaks a `grep` of the saved text; its own `hyperlinks`
  capability is one an attached client sends, not a setting of the owner's. Codex sends OSC 8
  already; Devin has a settings-level `disable_osc` and no variable that turns hyperlinks on;
  Muse has none. `launch/` moved for it in each prepared answer of Pi, 59 in each platform's file,
  and in nothing else. The move is `tools/move_harness_hyperlink_goldens.py`, which leaves an
  answer already moved as it is: after a merge brings rows of the old shape, run it on each file
  and let the scenarios test check it.
- **The offers a launch turns off** (2026-11-03, T-1183). Node started Claude Code with no
  variable of its own and Codex with two settings. Their offers that wait in a window for a
  key nobody presses are turned off for each launch alone: every Claude Code window starts
  with `CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY=1` (its surveys take a digit under the prompt),
  and every Codex window with `-c notice.hide_rate_limit_model_nudge=true`,
  `-c features.tool_suggest=false` and `-c features.skill_mcp_dependency_install=false` after
  `allow_login_shell=false`. `launch/` moved for it in each prepared answer of those two
  harnesses, 39 of Claude Code's and 92 of Codex's in each platform's file, and in nothing
  else. The move is `tools/move_harness_dialog_goldens.py`, which leaves an answer already
  moved as it is: after a merge brings rows of the old shape, run it on each file and let
  the scenarios test check it.
- **A Devin turn its own launch began is no window at rest before it ends** (2026-11-10, T-1403,
  from the review of T-1401). A turn that this window's launch began on its wire log (Devin's own
  work streamed, a tool's `blocked`) and has not ended there (`cause`) reads at work, whatever the
  record shows, the snapshot of a turn the window was opened on (`left_open`) as well: Devin's
  compactor can leave a chain that holds none of the turn's message, and the record alone then
  read the window at rest, so a Stop was paid while Devin worked on. Node read the record alone. `launch/` moved for it in 17 steps of eight scenarios, in
  both platforms' recordings, each now with a `kept` difference, `settled: false` where Node said
  `true`: 16 in the seven scenarios whose hand-written wire puts Devin's words (of a refusal, or
  words that are not one) in message chunks and writes no end line (the refusal Devin is seen to write ends the turn,
  `cause: quota_exhausted`, and the hold reads it ended; a prompt refused by a JSON-RPC error,
  known only from Devin's binary, names no conversation and ends nothing), and step 3
  of `devin: a wire log Devin wrote itself (native-tui.json) is read as it grew, in pieces cut in
  the middle of a line`, where the log is cut inside the turn's `{"cause":"`.
- **A Devin look reads its wire log once the record is back** (2026-11-11, T-1423, from the
  review T-1411 of T-1403). Node read the record and the launch's wire log at once, each as it
  was when the look began, so a look could pair a record that already shows a turn's effect with
  a log from before the turn opened, and read the window at rest while Devin worked. The log is
  now read after the record, in the same look. `launch/` moved for it in one step, in both
  platforms' recordings, with a `kept` difference: step 14 of `devin: a look reads the wire log
  as it is when it begins, and the record when released`, whose log says, while the record is
  held, that the window moved to another conversation; the look sees the move (`switched`,
  `settled: false`, what Node said at the next look, step 15) where Node saw it a look later.
- **A prompt a Devin log lists new among its steps opens its turn** (2026-11-11, T-1432, A5-23;
  the records' move T-1504). Devin lists a session's prompts on a `steps` line of its own; one
  listed for the first time after the log's first such line is a message a turn took in, and
  that turn is open until its `cause`. Devin 3000.12.43 says back no `/bypass <message>` given to
  a window opened again silent on a cut turn, and its first streamed word can come minutes
  later, so the listing is the only line that says the turn began. Node opened a turn only at
  Devin's work, its `working` or a message said back, a line or a few later. In Devin
  3000.10.21's own logs (`tests/engine/fixtures/completion/devin/native-tui.json` and
  `worker-tui.json`) every such listing is followed by that turn's streamed reply and then its
  `cause` (`complete`, and `cancelled` for `CANCEL_THIS_TURN`); in the 57 logs kept of 3000.11
  and 3000.12.43, all 164 are followed by the turn's own work, and by its `cause` in all but the
  22 launches cut in their turn. `records/` moved for it in 18 looks of two scenarios of
  `sequences`, each read by both readers: `devin: native-tui.json read a row and a wire piece at
  a time`, steps 57, 61, 63, 143, 145 and 147, and `devin: worker-tui.json read a row and a wire
  piece at a time`, steps 45, 47, 49, 85, 89, 91, 209, 213, 215, 243, 245 and 247: the looks from
  the listing to the reply's first chunk. Each reads `inFlight: true` and `settlement:
  in-flight` where Node read `false` and `unknown` (`settled` at 209 to 247, where Node still
  read the turn before as the last); the items, `asking`, `failed` and `quota` are Node's, no
  look was added or taken, and the counts in `../records/main.rs` stand. Moved by hand: each
  moved look names a reading of the same items read in flight, an existing one where the
  scenario had it. `launch/` moved for it in step 3 of `devin: a wire log Devin wrote itself
  (worker-tui.json)`, in both platforms' recordings, with a `kept` difference (`settled: false`
  where Node said `true`). A `steps` line that lists ids anew with no prompt behind them (after
  Devin's "Revert to step", a fork or a compaction) would open a turn no `cause` ends; no kept
  log shows one.

On T-1730 the 106 Windows Devin launch steps in `launch/scenarios.win32.json`
were moved by hand to drop the redundant "On Windows," from the paths sentence.
The three Mac-recorded launch steps that simulate Windows received the same edit;
no other launch step was changed.
