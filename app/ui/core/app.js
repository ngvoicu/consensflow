import { button, element, redraw } from '../dom.js'
import { initializeUpdates } from '../updates.js'
import { BoardView, TaskDrawer } from './board.js'
import { ChangesViewer } from './changes.js'
import { focusWhatIsClicked } from './click-focus.js'
import { leftOnDisk, showDeleted } from './copies.js'
import { NewProjectDialog, ProjectSettingsDialog, SwitchChiefDialog } from './dialogs.js'
import { listenForFileDrops } from './file-drop.js'
import { HandoverDialog } from './handover-dialog.js'
import { HistoryViewer } from './history-viewer.js'
import { Layout } from './layout.js'
import { LeadDialog } from './lead-dialog.js'
import {
  boardTasks,
  hueOf,
  isLeadHandle,
  isRetiredChiefHandle,
  leadName,
  ownerOf,
  ownersShown,
  scopeOf,
  tasksUnder,
  underOf,
} from './leads.js'
import { ProjectMenu } from './project-menu.js'
import { poolName, readRoles } from './roles.js'
import { coordinates, holdsMemberSeat, isLead } from './seat.js'
import { SpecsSettings } from './specs-settings.js'
import { SpecsViewer } from './specs-viewer.js'
import { TerminalsView } from './terminals.js'

/**
 * The page: the projects on the left, the chosen project's board in the
 * middle, and on the right, in a strip that scrolls sideways, the chief's
 * window and the sessions' the human asks to see, so the human reads the
 * board and talks to any of them.
 * Everything it shows comes from the daemon through the app's
 * `daemon_request`, and it redraws when the daemon says something changed. It
 * keeps nothing of its own but what is on screen.
 */

focusWhatIsClicked()

const tauri = window.__TAURI__ ?? {}
const invoke = tauri.core?.invoke
const listen = tauri.event?.listen
const Channel = tauri.core?.Channel

const $ = (selector) => document.querySelector(selector)
const main = $('.main')
const projectList = $('#projects')
const projectTitle = $('#project-title')
const projectDirectory = $('#project-directory')
const inboxButton = $('#inbox-button')
const specsButton = $('#specs-button')
const projectSettingsButton = $('#project-settings-button')
const boardRoot = $('#board')
const stage = $('#stage')
const status = $('#status')

/**
 * No notes for the human, in the shape the daemon reads their unread ones:
 * the newest one frame holds, how many there are and how many came.
 */
const NO_NOTES = { messages: [], total: 0, shown: 0 }

const state = {
  projects: [],
  selected: null,
  board: null,
  inbox: NO_NOTES,
  // Whether Specs shows for a project (`{ project, on, present }`): specs on for it, or its
  // specs folder holding a file, read after its board and never waited for. The daemon stops at
  // the first file, and remembers it for a moment.
  specsPresent: null,
  /** The harnesses not installed here, as `harnesses.missing` said them last. */
  missing: [],
  /** What the app says of specs for every project and the Specmint it bundles, as last read. */
  specs: null,
  focus: 'chief',
  openTask: null,
}

// The status line says what just happened, then goes: a note after a few
// seconds, a refusal a little later, so it is read; left, it sat over the
// windows long after it meant anything ("btb is deleted.").
const NOTE_MS = 6_000
const REFUSAL_MS = 12_000
let statusTimer = null
function say(text, tone, ms) {
  status.textContent = text
  status.dataset.tone = tone
  clearTimeout(statusTimer)
  statusTimer = setTimeout(() => {
    status.textContent = ''
    delete status.dataset.tone
  }, ms)
}

function report(cause) {
  say(cause instanceof Error ? cause.message : String(cause), 'error', REFUSAL_MS)
}

function note(text) {
  say(text, 'info', NOTE_MS)
}

async function daemon(operation, body = {}) {
  const result = await invoke('daemon_request', { operation, body })
  // A request the app could not hand to the daemon says why in `detail`.
  if (result?.ok !== true) {
    throw new Error(result?.detail ?? result?.error ?? `${operation} did not answer`)
  }
  return result
}

/**
 * The harnesses not installed here, read again: Add member and the chief's pickers offer none of
 * them; and the staff's roles, which the pickers offer and the board names.
 */
async function readMissing() {
  const { missing = [], roles } = await daemon('harnesses.missing')
  state.missing = missing
  readRoles(roles)
}

/**
 * What the app says of specs for every project (whether, the folder and the variant, and what a
 * project that names none then uses) and the Specmint it bundles, read again: each dialog that
 * shows them reads as it opens, and Settings' Specs hands the page what a change answered. Read
 * once the saves Settings' Specs asked for are answered: the app asks each on a worker of its own,
 * and a read that overtook a save would leave the page an older answer than the save's.
 */
async function readSpecs() {
  await specsSettings.settled()
  state.specs = await daemon('specs.get')
}

// The daemon down: the banner says why and what comes next, and stays until
// the daemon is back, when everything is read again.
const daemonDown = $('#daemon-down')

/**
 * Where the banner is drawn. It is the page's line under the command bar, which an open modal
 * and its backdrop cover: so while one is open it is shown in the top layer, over the dialog,
 * where the human sees it; and shown again whenever another modal opens, to stay over that one.
 * It takes no clicks, so the dialog it is over is as it was.
 */
function placeDaemonDown() {
  const over = !daemonDown.hidden && document.querySelector('dialog[open]') !== null
  if (daemonDown.matches(':popover-open')) daemonDown.hidePopover()
  if (over) {
    daemonDown.popover = 'manual'
    daemonDown.showPopover()
  } else {
    daemonDown.removeAttribute('popover')
  }
}
new MutationObserver(placeDaemonDown).observe(document.body, {
  attributes: true,
  attributeFilter: ['open'],
  subtree: true,
})

/**
 * The status line says a restart's outcome for this long: the banner goes when the daemon is
 * up, and what became of the windows and the projects is read after it.
 */
const RESTART_NOTE_MS = 30_000

/**
 * The daemon's state, as the app tells it. `closing`: the cause says what the app is doing
 * (closing the windows of the daemon that stopped) and nothing follows it, since the app
 * is not starting the daemon yet. `ledger`: the cause is the whole message of a ledger that cannot be
 * saved to, shown as it is. `notice`: said once, when the daemon is up again.
 */
function daemonStatus({ available, cause, retrying, closing, ledger, notice }) {
  const wasDown = !daemonDown.hidden
  daemonDown.hidden = available
  if (available) {
    placeDaemonDown()
    if (wasDown) void act(readMissing)
    if (notice) say(notice, 'info', RESTART_NOTE_MS)
    return
  }
  if (ledger) {
    // ConsensFlow cannot save to its ledger: the daemon's words are the whole message (what
    // to restore, to quit, to reopen, to check and to resume), with nothing of the page's own.
    daemonDown.replaceChildren(cause)
    placeDaemonDown()
    return
  }
  const next = retrying
    ? closing
      ? []
      : [' Starting it again…']
    : [' Quit ConsensFlow and open it again.']
  daemonDown.replaceChildren(
    element('strong', null, 'The daemon is not running.'),
    ...(cause ? [` ${sentence(cause)}`] : []),
    ...next,
  )
  placeDaemonDown()
}

/** "It stopped." for "it stopped": a cause read as a sentence of its own. */
const sentence = (text) =>
  `${text.charAt(0).toUpperCase()}${text.slice(1)}${/[.!?…]$/.test(text) ? '' : '.'}`

/**
 * Runs an action and redraws; a refusal shows in the status line. The redraw
 * happens either way, so a control the human already moved (a role box, say)
 * goes back to what the ledger holds when the daemon refuses the change.
 */
async function act(work) {
  try {
    await work()
  } catch (cause) {
    report(cause)
  }
  await refresh()
}

/**
 * A member, or the chief, out of quota tried again before its reset: the
 * human ran its harness on another account, or a bigger plan.
 */
const tryAgain = (participant) =>
  act(async () => {
    await daemon('member.back', { project: participant.projectId, participant: participant.handle })
    note(`Trying @${participant.handle} again: what waited for it goes on.`)
  })

// Changes (CPT-10): what a task changed in its copy, or what a feature would land, for the project
// it was opened in while that is the one chosen.
const changesViewer = new ChangesViewer($('#changes-dialog'), {
  daemon,
  selected: () => state.selected,
})

/**
 * The Changes viewer opened on task `number` of `project`, as `task` says it (its drawer's view,
 * or its card on the board): its title, whether it is a feature and has landed, and its copy's
 * folder, beside the project's own.
 */
function openChanges(project, number, task) {
  const copy = task?.feature?.copy ?? task?.copy
  changesViewer.open({
    project,
    task: number,
    title: task?.title ?? '',
    feature: Boolean(task?.feature),
    landed: (task?.feature?.landed?.length ?? 0) > 0,
    folder: copy?.folder ?? null,
    directory: state.projects.find((one) => one.id === project)?.directory ?? null,
  })
}

// A crowded cell's cards are listed in the stack dialog, the board's own.
const board = new BoardView(boardRoot, $('#stack-dialog'), {
  onRead: (message) => act(() => daemon('message.read', { message: message.id })),
  // A question put to the person, with no chief to take it: answered from For you.
  // Whether the answer was given, for the board to let its draft go.
  onAnswer: async (message, words) => {
    let given = false
    await act(async () => {
      await daemon('question.answer', {
        project: state.board.project.id,
        message: message.id,
        words,
      })
      given = true
      note(`Your answer goes to @${message.sender}.`)
    })
    return given
  },
  onSystemSettings: (pane) => act(() => daemon('computer_use.open', { pane })),
  // What waits for the human's approval goes on, goes back, or is declined with a word to its sender.
  onApprove: (message) =>
    act(async () => {
      await daemon('message.approve', { message: message.id })
      note(
        message.kind === 'note' && message.reason === 'landing'
          ? `m-${message.id} approved; @${message.sender} is told what happened.`
          : `m-${message.id} goes on to @${message.recipient}.`,
      )
    }),
  onDecline: (message) =>
    act(async () => {
      await daemon('message.decline', { message: message.id })
      note(`m-${message.id} declined; @${message.sender} is told.`)
    }),
  // Each control acts on the project of the board it is on: not yet the one
  // the human just chose, while that one's board is on its way.
  onOpenTask: (number) => act(() => openTask(state.board.project.id, number)),
  // A landing held at the gate: what its feature would land.
  onChanges: (number) =>
    openChanges(
      state.board.project.id,
      number,
      boardTasks(state.board).find((task) => task.number === number),
    ),
  onShowTerminal: (participant, opened) => showSession(participant, opened),
  onHideTerminal: (participant) => hideSession(participant),
  onTryAgain: (participant) => tryAgain(participant),
  onVacation: async (participant) => {
    try {
      await daemon(participant.vacationSince ? 'member.vacation_back' : 'member.vacation', {
        project: participant.projectId,
        member: participant.handle,
      })
      return null
    } catch (cause) {
      report(cause)
      return cause instanceof Error ? cause.message : String(cause)
    } finally {
      await refresh()
    }
  },
  onEndSession: (participant) =>
    act(async () => {
      await daemon('session.end', { project: participant.projectId, handle: participant.handle })
      note(
        `@${participant.handle} is off the board, its conversation kept: a follow-up brings it back. Its tasks stay on @${participant.member}'s lane.`,
      )
    }),
  onResume: (project) =>
    act(async () => {
      await daemon('project.resume', { project: project.id })
      state.focus = 'chief'
    }),
  onDeleteFinished: (project, { deletable, kept }) =>
    askToDeleteTasks(
      project.id,
      deletable,
      deletable.length === 0
        ? 'No finished task can be deleted now'
        : `Delete ${deletable.length} finished task${deletable.length === 1 ? '' : 's'}?`,
      kept,
    ),
})

// The drawer's actions are on its task's own project.
const drawer = new TaskDrawer($('#task-drawer'), {
  onClose: () => closeTask(),
  onCancel: (task) =>
    act(() => daemon('task.cancel', { project: task.projectId, task: task.number })),
  onPause: (task) =>
    act(async () => {
      await daemon('task.pause', { project: task.projectId, task: task.number })
      note(`T-${task.number} is paused; its work waits.`)
    }),
  onReassign: (task) =>
    act(async () => {
      await daemon('task.reassign', { project: task.projectId, task: task.number })
      note(`T-${task.number} is back on the board for another ${poolName(task)}.`)
    }),
  onTryAgain: (participant) => tryAgain(participant),
  // A removed lead's history, from the drawer of a task that was its.
  onHistory: (participant) => void historyViewer.open(participant),
  // A feature's task, or the feature a task is under, from the drawer.
  onOpenTask: (number) => act(() => openTask(state.board.project.id, number)),
  // A feature sent back to its owner by the person, with what is wrong (`feature.reopen`).
  onSendBack: (task, words) =>
    act(async () => {
      await daemon('feature.reopen', { project: task.projectId, task: task.number, words })
      note(`T-${task.number} is sent back to its owner, with your words: it is at work again.`)
    }),
  onFinish: (task) =>
    act(async () => {
      const { jobs = 0, agents = 0 } = await daemon('task.finish', {
        project: task.projectId,
        task: task.number,
      })
      // Finishing ends nothing the turn left: it runs until its window closes, or past it
      // where the host cannot tell what is the window's.
      const left =
        jobs + agents === 0
          ? 'Nothing it left running was ended.'
          : `What it waits on is not ended: ${jobs + agents === 1 ? 'it may run' : 'they may run'} on until its window closes, or past it where the host cannot tell what is the window's.`
      note(`T-${task.number} is finished: what its worker said last is its result. ${left}`)
    }),
  onResume: (task) =>
    act(async () => {
      const { task: resumed } = await daemon('task.resume', {
        project: task.projectId,
        task: task.number,
      })
      // A task paused in the backlog had no window: it only waits for a member again.
      const back =
        task.assignee === null
          ? `T-${task.number} is back on the board.`
          : `T-${task.number} is back on the board: the window that had it has ended.`
      note(resumed.state === 'open' ? back : `T-${task.number} resumes in @${resumed.assignee}.`)
    }),
  onDelete: (task) => askToDeleteTasks(task.projectId, [task.number], `Delete T-${task.number}?`),
  // What the task changed in its copy, or what the feature would land.
  onChanges: (task) => openChanges(task.projectId, task.number, task),
  // The drawer covers the dock: it closes, and the task's window is in front.
  onShowTerminal: (participant, opened) => {
    closeTask()
    showSession(participant, opened)
  },
  // What a task's window wrote, read when its fold opens.
  onTranscript: async (task) => {
    try {
      drawer.fill(
        task,
        await daemon('task.transcript', { project: task.projectId, task: task.number }),
      )
    } catch (cause) {
      report(cause)
    }
  },
})

// The packaged smoke watches acks and arrivals here, on the real paths.
let ackObserver = null
let outputObserver = null

/**
 * A session's terminal is in the dock only once the human asks to see it:
 * showing it unfolds the dock and brings it to the front, and a closed one
 * opens first, on its own conversation. A window opened so stays until the
 * human hides it, or its session or its project ends; one they hid that has
 * not closed yet is theirs again. A window open for its task, which they
 * only look at, closes with the task.
 */
function showSession(participant, { closed, hidden }) {
  if (!closed && !hidden) {
    showTerminal(participant)
    return
  }
  // A lead's window that ended opens again on its conversation (LEAD-02, section 6).
  if (isLead(participant)) {
    reopenLead(participant)
    return
  }
  void act(async () => {
    await daemon('session.open', { project: participant.projectId, handle: participant.handle })
    showTerminal(participant)
  })
}

/**
 * The human hides a session's terminal, from its lane or its card: the card
 * leaves the dock at once, and the daemon, told the window is no longer the
 * human's, closes it once it holds no task and its agent is not at work.
 */
function hideSession(participant) {
  terminals.hide(participant.projectId, participant.handle)
  void act(() =>
    daemon('session.hide', { project: participant.projectId, handle: participant.handle }),
  )
}

/** A lead's window that ended, opened again at the person's word: its card is in front. */
function reopenLead(lead) {
  void act(async () => {
    await daemon('lead.reopen', { project: lead.projectId, lead: lead.id })
    showTerminal(lead)
  })
}

/** A session's terminal the human asked to see: in the dock, unfolded, in front. */
function showTerminal(participant) {
  layout.unfold('dock')
  state.focus = participant.handle
  terminals.show(participant.projectId, participant.handle)
}

// window.name belongs to this webview across reloads, including when storage
// is unavailable. The ordinal lets the host reject an older subscription
// that was delayed before it ever reached the host.
const savedPage = /^consensflow-page-v1:([0-9a-f-]{36}):([1-9][0-9]*)$/i.exec(window.name)
const priorPage = savedPage ? Number(savedPage[2]) : 0
const canAdvancePage =
  savedPage && Number.isSafeInteger(priorPage) && priorPage < Number.MAX_SAFE_INTEGER
const pageSession = canAdvancePage ? savedPage[1] : crypto.randomUUID()
const pageNumber = canAdvancePage ? priorPage + 1 : 1
const pageId = `${pageSession}:${pageNumber}`
window.name = `consensflow-page-v1:${pageId}`
// This document's own nonce: the host answers a preparation with its epoch for it, and this
// page echoes that exact pair to activate. A dead document cannot echo a fresh one.
const pageNonce = crypto.randomUUID()
const terminals = new TerminalsView(stage, {
  // The dock's map: its windows in the row's order, which are in view, the way to each.
  map: $('#dock-map'),
  // The host's notices of typing that may be missing: a line of their own under the command bar.
  notices: $('#input-notices'),
  pageId,
  invoke: (command, args) => {
    if (command === 'pane_ack') ackObserver?.(args)
    return invoke(command, args)
  },
  report,
  createEmulator: tauri.test?.createEmulator,
  onChange: () => render(),
  // The chief is switched from its card in the dock, and tried again there when out of quota.
  onSwitchChief: (chief) => act(() => switchChief.open(chief)),
  // Every card reads its participant's whole history.
  onHistory: (participant) => void historyViewer.open(participant),
  // The human meets the chief from its card: what comes for it waits until the Stop.
  onMeeting: (chief, on) => act(() => daemon('project.meeting', { project: chief.projectId, on })),
  onOwnHands: (chief, ownHands) =>
    act(() => daemon('project.own_hands', { project: chief.projectId, ownHands })),
  // A lead is made from the chief's card, changed from its own, and its own hands are its own.
  onAddLead: (chief) => act(() => leadDialog.add(chief.projectId)),
  onEditLead: (lead) => act(() => leadDialog.edit(lead)),
  onLeadOwnHands: (lead, ownHands) =>
    act(async () => {
      await daemon('lead.change', { project: lead.projectId, lead: lead.id, ownHands })
      note(
        ownHands
          ? `${leadName(lead)} does the work itself and uses the board only when you ask.`
          : `${leadName(lead)} works through the staff again.`,
      )
    }),
  onReopenLead: (lead) => reopenLead(lead),
  // The chief's window that ended in a project with a lead opens again at the person's word.
  onReopenChief: (chief) =>
    act(async () => {
      await daemon('chief.reopen', { project: chief.projectId })
      showTerminal(chief)
    }),
  // The empty chief's place of a project of leads: a chief added, or the project's settings.
  onAddChief: (project) => act(() => leadDialog.chief(project)),
  onProjectSettings: (project) => act(() => openSettings(project)),
  onTryAgain: (chief) => tryAgain(chief),
  // A session's terminal is hidden from its card as from its lane.
  onHideTerminal: (participant) => hideSession(participant),
})

// A fold changes the room the board and the windows have: both draw again.
const layout = new Layout({ onFold: () => render() })

/**
 * How many items a task's window wrote. Only the count: even that walks the
 * window's whole copy, so it is read when a drawer opens or its task changed.
 */
const written = async (project, number) =>
  (await daemon('task.transcript', { project, task: number, limit: 0 })).total

const closedProject = (id) => state.projects.find((project) => project.id === id)?.state !== 'open'

/** A task's drawer; one asked for in a project the human has left since stays shut. */
async function openTask(project, number) {
  const [{ task }, total] = await Promise.all([
    daemon('task.get', { project, task: number }),
    written(project, number),
  ])
  if (state.selected !== project) return
  state.openTask = { project, number, total }
  drawer.show(task, {
    total,
    closed: closedProject(project),
    terminal: terminalOf(task),
    held: heldOf(task),
    resumeWait: resumeWaitOf(task),
    backupOf: backupOf(task),
    waitingMember: waitingMemberOf(task),
    ...whoseTask(task),
  })
}

/**
 * What the worker of `task` is waited for on in the background (`{jobs, agents}`), on
 * the board shown: its lane says, and only while the task works. Null when it waits
 * on nothing.
 */
function heldOf(task) {
  const lane = state.board?.lanes.find((l) => l.participant.handle === task.assignee)
  return task.state === 'working' && lane?.held?.task === task.number ? lane.held : null
}

/** The reason this task's resume words still wait for its own window. */
function resumeWaitOf(task) {
  const lane = state.board?.lanes.find((l) => l.participant.handle === task.assignee)
  return lane?.resumeWait?.task === task.number ? lane.resumeWait : null
}

/** The member whose availability can hold this task, including a session's owner. */
function waitingMemberOf(task) {
  const lanes = state.board?.lanes ?? []
  const assignee = lanes.find((lane) => lane.participant.handle === task.assignee)
  if (assignee === undefined) return null
  const handle = assignee.participant.member ?? assignee.participant.handle
  const owner = lanes.find((lane) => lane.participant.handle === handle)
  if (owner === undefined || !holdsMemberSeat(owner.participant)) return null
  return { participant: owner.participant, busy: owner.busy ?? null }
}

/**
 * The member whose backup has `task`, on the board shown: the backup itself or a session of it
 * is its assignee. Null for any other task. A member and its backup are one member on the board,
 * so the task's sidebar is where it says the backup runs it.
 */
function backupOf(task) {
  const lanes = state.board?.lanes ?? []
  const assignee = lanes.find((l) => l.participant.handle === task.assignee)?.participant
  const handle = assignee?.member ?? assignee?.handle
  const backup = lanes.find((l) => l.participant.handle === handle)?.participant
  if (backup?.backupOf == null) return null
  return lanes.find((l) => l.participant.id === backup.backupOf)?.participant.handle ?? null
}

/**
 * The window that works on `task`, on the board shown, and whether it is
 * closed: a session's, or the chief's or a lead's own; a member itself has none.
 */
function terminalOf(task) {
  const lane = state.board?.lanes.find((l) => l.participant.handle === task.assignee)
  if (lane === undefined) return null
  const { participant } = lane
  if (participant.member === null && !coordinates(participant)) return null
  return { participant, closed: lane.pane === null, hidden: lane.hidden === true }
}

/**
 * The coordinator `task` names that is no longer on the board, which was removed: a lead
 * (`lead-N`) or a retired chief (`chief-N`, the handle the ledger gave it as it left), by the
 * handle it has now, which its History is read by: `{ handle, how }`, `added` where it gave the
 * task (its `addedBy` once its requester changed, or its own step's requester) and `done` where
 * it held it (a feature that failed with it); else null. A member who left is none of these.
 */
function removedLeadOf(task, board) {
  const on = (handle) => (board?.lanes ?? []).some((lane) => lane.participant.handle === handle)
  const gone = (handle) => (isLeadHandle(handle) || isRetiredChiefHandle(handle)) && !on(handle)
  if (gone(task.addedBy)) return { handle: task.addedBy, how: 'added' }
  if (gone(task.requester)) return { handle: task.requester, how: 'added' }
  if (gone(task.assignee)) return { handle: task.assignee, how: 'done' }
  return null
}

/**
 * Whose `task` is, for its drawer, where the board shown has leads or features, or the task was a
 * lead's (LEAD-02): the chief's, a lead's or the person's by name, what the lead leads, who
 * oversees a feature, the feature a task is under and the tasks under a feature, the lead that
 * does it where it is not its own, and a lead that was removed, whose history opens from there;
 * and whether its assignee is the chief or a lead, whose own work is neither paused, finished
 * nor reassigned from the drawer.
 */
function whoseTask(task) {
  const board = state.board
  const assignee = board?.lanes.find((l) => l.participant.handle === task.assignee)?.participant
  const said = {
    coordinated: assignee !== undefined && coordinates(assignee),
    underIt: task.feature ? tasksUnder(task.number, board) : [],
  }
  const removed = removedLeadOf(task, board)
  if (!ownersShown(board) && removed === null && !task.feature) return said
  const { handle, lead } = ownerOf(task, board)
  const doer =
    assignee !== undefined &&
    isLead(assignee) &&
    assignee.handle !== lead?.participant.handle &&
    !task.feature
      ? assignee
      : null
  const number = underOf(task)
  const feature = number === null ? null : boardTasks(board).find((each) => each.number === number)
  said.owner = {
    name: lead ? leadName(lead.participant) : handle === 'human' ? 'You' : 'The chief',
    hue: (lead ? hueOf(lead.participant.handle, board) : hueOf(handle, board)) ?? 'human',
    scope: lead ? scopeOf(lead.participant) : null,
    doneBy: doer ? leadName(doer) : null,
    removed,
    feature: Boolean(task.feature),
    overseer: task.feature ? overseerSaid(task.feature) : null,
    under: number === null ? null : { number, title: feature?.title ?? '' },
  }
  return said
}

/** Who oversees a feature, as its drawer says it: the chief, or the person. */
const overseerSaid = (feature) =>
  feature.overseer === 'human' ? 'you oversee it' : 'the chief oversees it'

function closeTask() {
  state.openTask = null
  drawer.hide()
}

/**
 * The open task read again, once the board is drawn: a task that went (its
 * project shown no more, closed or deleted) closes its drawer, and nothing
 * it says keeps the board from drawing. Its drawer changes only where the
 * task did.
 */
async function rereadTask() {
  const opened = state.openTask
  if (opened === null) return
  const { project, number } = opened
  if (state.board?.project.id !== project) {
    closeTask()
    return
  }
  try {
    const { task } = await daemon('task.get', { project, task: number })
    if (!drawer.shows(task)) opened.total = await written(project, number)
    // Closed, or another task opened, while these were on their way.
    if (state.openTask !== opened) return
    drawer.show(task, {
      total: opened.total,
      closed: closedProject(project),
      terminal: terminalOf(task),
      held: heldOf(task),
      resumeWait: resumeWaitOf(task),
      backupOf: backupOf(task),
      waitingMember: waitingMemberOf(task),
      ...whoseTask(task),
    })
  } catch (cause) {
    closeTask()
    report(cause)
  }
}

let refreshing = null
let again = false

/**
 * The board of a `board.get` answer, whose roles are kept first: a card and a lane name the role
 * a task waits for and a member holds by the daemon's table, which comes with every board, so a
 * board is never drawn without the roles it names (`cf_ledger::roles`).
 */
function boardOf(read) {
  readRoles(read.roles)
  return read.board
}

async function refresh() {
  if (refreshing !== null) {
    again = true
    return refreshing
  }
  refreshing = (async () => {
    // Whether this read of the board began once the output subscription stood.
    const sinceSubscribed = terminals.isSubscribed
    try {
      const { projects } = await daemon('projects.list')
      state.projects = projects
      if (!projects.some((project) => project.id === state.selected)) {
        state.selected = (projects.find((s) => s.state === 'open') ?? projects[0])?.id ?? null
      }
      // A board is drawn only for the project it was read for: one the human
      // left while it was on its way is read again for the one chosen now.
      const selected = state.selected
      const open = projects.filter((project) => project.state === 'open')
      // The other open projects whose windows the dock holds: their own
      // boards say when those end. One that cannot be read says nothing yet.
      const elsewhere = open
        .filter((project) => project.id !== selected && terminals.holds(project.id))
        .map((project) => daemon('board.get', { project: project.id }).then(boardOf, () => null))
      const [board, inbox, ...others] = await Promise.all([
        selected === null ? null : daemon('board.get', { project: selected }).then(boardOf),
        selected === null
          ? NO_NOTES
          : daemon('inbox.get', { project: selected, participant: 'human', unread: true }),
        ...elsewhere,
      ])
      if (state.selected !== selected) {
        again = true
        return
      }
      state.board = board
      state.inbox = inbox
      if (selected !== null) void readPresence(selected)
      terminals.reconcile(
        [board, ...others].filter((read) => read !== null),
        new Set(open.map((project) => project.id)),
      )
      render()
      projectSettings.render()
      projectMenu.follow()
      await rereadTask()
    } catch (cause) {
      report(cause)
    } finally {
      refreshing = null
      // Whether it drew a board or not, the windows not shown may now be drawn again.
      if (sinceSubscribed) terminals.refreshed()
      if (again) {
        again = false
        void refresh()
      }
    }
  })()
  return refreshing
}

/** Each read of whether a specs folder holds a file is numbered: only the last asked is shown. */
let presenceReads = 0
/** The read asked for again once the daemon no longer answers it from memory. */
let presenceAgain = null

/**
 * Whether the Specs button shows for project `project`: specs on for it, or its specs folder
 * holding a file — read apart from the board, which never waits for it (a folder on a drive
 * that does not answer would hold the board, its inbox and its windows until the daemon gave
 * up on it), and shown when it comes, for the project the board still shows. A folder that
 * cannot be read holds no file, and a daemon that cannot answer says neither. An answer the
 * daemon gave from memory says when it reads the folder again: it is asked once more then, so
 * the button never keeps what the folder said before a spec was written.
 */
async function readPresence(project) {
  const read = ++presenceReads
  clearTimeout(presenceAgain)
  presenceAgain = null
  const said = await daemon('specs.present', { project }).catch(() => ({}))
  if (read !== presenceReads || state.board?.project.id !== project) return
  state.specsPresent = { project, on: said.on === true, present: said.present === true }
  specsButton.hidden = !(state.specsPresent.on || state.specsPresent.present)
  if (typeof said.readAgainIn === 'number') {
    presenceAgain = setTimeout(() => void readPresence(project), said.readAgainIn + 50)
  }
}

function render() {
  renderProjects()
  // Everything here is the board's, under the project it was read for.
  const project = state.board?.project ?? null
  projectTitle.textContent = project?.name ?? 'No project'
  projectDirectory.textContent = project?.directory ?? ''
  // What For you lists for the human, shown or not: their unread notes, the questions put to them
  // still to answer and a lead's feature results still to read (LEAD-36).
  const waiting = state.inbox.total
  inboxButton.textContent = waiting === 0 ? 'Inbox' : `Inbox (${waiting})`
  inboxButton.dataset.waiting = String(waiting > 0)
  // A closed project's board is read-only: nothing runs, so nothing on it may act. Its board
  // and its tasks still read. Its settings change all the same, for they are what its chief
  // starts with, which the Resume does: Project settings opens for it as for an open project.
  const suspended = project?.state === 'suspended'
  main.dataset.suspended = String(suspended)
  projectSettingsButton.disabled = project === null
  // Specs shows while specs are on for the project or its specs folder holds a file: from the
  // setting being saved, before anything is written, and from the board's first read after the
  // chief writes its first spec, open or closed (`readPresence`).
  specsButton.hidden = !(
    project !== null &&
    state.specsPresent?.project === project.id &&
    (state.specsPresent.on || state.specsPresent.present)
  )
  const lanes = state.board?.lanes ?? []
  if (!lanes.some((lane) => lane.participant.handle === state.focus)) state.focus = 'chief'
  if (state.board === null) {
    boardRoot.replaceChildren(
      element(
        'p',
        'board-empty',
        'Start a project to see its board: choose New project and pick the project folder.',
      ),
    )
  } else {
    board.render({
      board: state.board,
      inbox: state.inbox,
      shows: (participant) => terminals.shows(participant.projectId, participant.handle),
    })
  }
  terminals.render(state.board, { focused: state.focus })
}

// Deleting a project is confirmed in a dialog that names it.
const deleteDialog = $('#delete-dialog')
const deleteTitle = $('#delete-title')
let deleting = null
function askToDelete(project) {
  deleting = project
  deleteTitle.textContent = `Delete ${project.name}?`
  deleteDialog.showModal()
}
$('#delete-confirm').addEventListener('click', () => {
  const project = deleting
  deleteDialog.close()
  if (project === null) return
  void act(async () => {
    const { project: deleted } = await daemon('project.delete', { project: project.id })
    if (state.selected === project.id) state.selected = null
    // A delete removes no copy's folder and no branch: what it left on disk is said, and where.
    const copies = deleted?.copies ?? []
    const left = leftOnDisk(project.name, copies)
    if (left === null) {
      note(`${project.name} is deleted.`)
      return
    }
    note(left)
    showDeleted(
      $('#deleted-dialog'),
      { ...project, directory: deleted.directory ?? project.directory },
      copies,
    )
  })
})
deleteDialog.addEventListener('close', () => {
  deleting = null
})

// Deleting finished tasks is confirmed in a dialog that says what goes and
// what stays: one task from its drawer, or every finished task that may go
// from the Finished heading, with those kept because a task still needs them.
// With nothing that may go it only says so, and what keeps each task.
const deleteTasksDialog = $('#delete-tasks-dialog')
const deleteTasksTitle = $('#delete-tasks-title')
const deleteTasksHelp = $('#delete-tasks-help')
const deleteTasksNothing = $('#delete-tasks-nothing')
const deleteTasksGoing = $('#delete-tasks-going')
const deleteTasksKept = $('#delete-tasks-kept')
const deleteTasksKeep = $('#delete-tasks-keep')
const deleteTasksConfirm = $('#delete-tasks-confirm')
let deletingTasks = null
/** Task numbers in a sentence: "T-5", "T-5 and T-8", "T-5, T-8 and T-9". */
const tasksNamed = (numbers) => {
  const names = numbers.map((number) => `T-${number}`)
  return names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`
}
/**
 * Asks to delete `numbers` of `project`, none when nothing may go. `kept` is
 * null for one task from its drawer; for the Finished heading it lists those
 * that stay, each with the tasks that need it.
 */
function askToDeleteTasks(project, numbers, title, kept = null) {
  deletingTasks = { project, numbers }
  const nothing = numbers.length === 0
  deleteTasksTitle.textContent = title
  deleteTasksHelp.hidden = nothing
  deleteTasksNothing.hidden = !nothing
  const going = kept !== null && !nothing
  deleteTasksGoing.hidden = !going
  deleteTasksGoing.textContent = going
    ? `${tasksNamed(numbers)} ${numbers.length === 1 ? 'goes' : 'go'}.`
    : ''
  deleteTasksKept.replaceChildren(
    ...(kept ?? []).map(({ number, neededBy }) =>
      element(
        'li',
        null,
        `T-${number} stays: ${tasksNamed(neededBy)} still need${neededBy.length === 1 ? 's' : ''} it, and it failed: the chief can still reopen it.`,
      ),
    ),
  )
  deleteTasksKept.hidden = (kept ?? []).length === 0
  deleteTasksConfirm.hidden = nothing
  deleteTasksKeep.textContent = nothing ? 'Close' : 'Keep'
  deleteTasksDialog.showModal()
}
// The ask is used up here, not when the dialog closes: a close event comes
// later than the close, and would cancel an ask made again in between.
$('#delete-tasks-confirm').addEventListener('click', () => {
  const asked = deletingTasks
  deletingTasks = null
  deleteTasksDialog.close()
  if (asked === null) return
  const { project, numbers } = asked
  void act(async () => {
    await daemon('tasks.delete', { project, tasks: numbers })
    if (state.openTask?.project === project && numbers.includes(state.openTask.number)) {
      closeTask()
    }
    note(
      numbers.length === 1
        ? `T-${numbers[0]} is deleted.`
        : `${numbers.length} finished tasks are deleted.`,
    )
  })
})

/** The human chooses a project: its board is the one to read and show, its chief's window in front. */
function choose(id) {
  state.selected = id
  state.focus = 'chief'
  closeTask()
}

/**
 * Shows project `id`: chosen, unless it is the choice already (the human may have chosen
 * another, whose board is on its way while the board still shows `id`: asked for after it,
 * `id` is the choice again), and its board waited for unless the board shows it (a read
 * already on its way may be of the project chosen before, and the next one is of this).
 * Whether the board shown is its now, which it is not where the project is gone or its board
 * could not be read (the page has said why).
 */
async function showProject(id) {
  if (state.selected !== id) choose(id)
  if (state.board?.project.id !== id) {
    await refresh()
    while (refreshing !== null) await refreshing
  }
  return state.board?.project.id === id
}

function renderProjects() {
  const shown = state.board?.project.id ?? null
  const items = state.projects.map((project) => {
    const item = element('li', 'project')
    // The item names its project: a redraw keeps it only for that one.
    item.dataset.project = String(project.id)
    item.dataset.current = String(project.id === shown)
    const select = button('', 'project-select', () => {
      choose(project.id)
      void refresh()
    })
    select.setAttribute('aria-current', String(project.id === shown))
    // A closed project says so by its buttons (Delete, Resume), not by a pill.
    select.append(element('span', 'project-name', project.name))
    // The line the human wrote under the name, whole, on as many rows as it takes.
    if (project.description) {
      select.append(element('span', 'project-description', project.description))
    }
    item.append(select)
    const open = project.state === 'open'
    const tools = element('div', 'project-tools')
    // A closed project may go for good; the ask is confirmed in a dialog.
    if (!open) {
      tools.append(
        button('Delete', 'quiet-button', () => askToDelete(project), `Delete ${project.name}`),
      )
    }
    const verb = open ? 'Close' : 'Resume'
    tools.append(
      button(
        verb,
        'quiet-button',
        () => act(() => daemon(open ? 'project.close' : 'project.resume', { project: project.id })),
        `${verb} ${project.name}`,
      ),
    )
    item.append(tools)
    return item
  })
  if (items.length === 0) items.push(element('li', 'projects-empty', 'No projects yet.'))
  redraw(projectList, items)
}

// A right-click on a project (or the context-menu key, or Shift+F10, on the one the
// keyboard is on) opens its menu: rename it, write a line under its name, or open its
// Project settings or its specs (the project is shown first, if the board shows another).
// An open menu follows each refresh; with its project gone and no other in the list, the
// keyboard goes to New project.
const projectMenu = new ProjectMenu(
  {
    list: projectList,
    menu: $('#project-menu'),
    rename: $('#rename-dialog'),
    describe: $('#describe-dialog'),
    settings: $('#project-settings-dialog'),
    specs: $('#specs-viewer-dialog'),
    fallback: $('#new-project'),
  },
  {
    project: (id) => state.projects.find((project) => project.id === id),
    daemon,
    act,
    note,
    openSettings: (id) => act(() => openSettings(id)),
    openSpecs: (id) => openSpecs(id),
  },
)

// The specs viewer: the specs folder of the project asked for, read through the daemon. The
// button asks for the project the board shows; the menu for its own, shown first.
const specsViewer = new SpecsViewer($('#specs-viewer-dialog'), { daemon })

// The history viewer: everything kept of a participant's conversations, read through the daemon.
const historyViewer = new HistoryViewer($('#history-dialog'), { daemon })
specsButton.addEventListener('click', () => {
  const { project } = state.board
  void specsViewer.open(project.id, project.name)
})

/** The specs viewer on project `id`, which is shown first if it is not. */
async function openSpecs(id) {
  try {
    if (!(await showProject(id))) return
    await specsViewer.open(id, state.board.project.name)
  } catch (cause) {
    report(cause)
  }
}

// The notes are in For you, at the top of the board: a folded board unfolds for them.
inboxButton.addEventListener('click', () => {
  layout.unfold('board')
  boardRoot.querySelector('.foryou')?.scrollIntoView({ block: 'start' })
})

// A coordinator's dialogs (LEAD-02): a lead made from the chief's card, the empty chief's place
// or the Leads section, changed from its own card or the section; a chief added to a project of
// leads; and either removed through the handover, which names who takes its work.
const handover = new HandoverDialog($('#handover-dialog'), {
  board: () => state.board,
  daemon,
  act,
  note,
})
const leadDialog = new LeadDialog($('#lead-dialog'), {
  board: () => state.board,
  selected: () => state.selected,
  daemon,
  act,
  note,
  onRemove: (lead) => act(() => handover.remove(lead)),
})
/** The coordinators' dialogs, as the project dialogs' Leads section opens them. */
const leads = {
  add: (project) => leadDialog.add(project),
  edit: (lead) => leadDialog.edit(lead),
  remove: (who) => handover.remove(who),
  chief: (project) => leadDialog.chief(project),
  draft: (opened) => leadDialog.draft(opened),
}

// Project settings (the staff, human approval, wake-up calls and specs), for the project
// asked for: drawn from its board while the board shown is its; opening it reads again which
// harnesses are installed. The button asks for the project the board shows.
const projectSettings = new ProjectSettingsDialog($('#project-settings-dialog'), {
  board: () => state.board,
  selected: () => state.selected,
  missing: () => state.missing,
  specs: () => state.specs,
  readSpecs,
  daemon,
  act,
  note,
  report,
  leads,
})
projectSettingsButton.addEventListener('click', () =>
  act(() => openSettings(state.board.project.id)),
)

/**
 * Project settings opened on project `id`, which is shown first if it is not: the dialog of
 * the board's button, for the project the human asked for. One the human chooses another
 * project before it is up is not opened.
 */
async function openSettings(id) {
  if (!(await showProject(id))) return
  await readMissing()
  await projectSettings.open(id)
}

// New project: the native folder picker first, then the chief's harness, model and effort
// and the project's settings: the staff (the last project's there already), human approval,
// wake-up calls and specs, which the project starts with. The project it starts is shown.
const newProject = new NewProjectDialog($('#new-project-dialog'), {
  specs: () => state.specs,
  readSpecs,
  daemon,
  act,
  leads,
  onStart: (project) => {
    state.selected = project.id
    state.focus = 'chief'
  },
})
$('#new-project').addEventListener('click', async () => {
  if (typeof tauri.dialog?.open !== 'function') {
    report('The folder picker is not available in this window.')
    return
  }
  try {
    const directory = await tauri.dialog.open({
      title: 'Choose the project folder',
      directory: true,
      multiple: false,
    })
    if (typeof directory !== 'string' || directory.length === 0) return
    await newProject.open(directory)
  } catch (cause) {
    report(cause)
  }
})

// Switch chief opens only while the project it was asked for is the one
// chosen; once the switch is taken, the chief's window is the one in front.
const switchChief = new SwitchChiefDialog($('#switch-chief-dialog'), {
  selected: () => state.selected,
  board: () => state.board,
  daemon,
  act,
  onSwitch: () => {
    state.focus = 'chief'
  },
})

// The harnesses screen is the daemon's own page, framed in a dialog of its own at
// the address and token the app hands the page. A key pressed in a frame never
// reaches the dialog around it, so the screen hands Escape up. Closing it gives the
// focus back to the Settings button (its dialog closed as the screen opened) and
// reads again which harnesses are installed: one may have been on it. Asked as the
// app starts, a screen's address waits for the daemon's start: the status line says
// so, and one screen is asked for at a time, so clicks meanwhile queue nothing (T-978).
const settingsButton = $('#settings-button')
const settingsDialog = $('#settings-dialog')
settingsButton.addEventListener('click', () => settingsDialog.showModal())
/** How long a screen's address is waited for before the status line says why. */
const SCREEN_WAIT_SAID_MS = 300
let screenAsked = false
for (const entry of settingsDialog.querySelectorAll('[data-agents-page]')) {
  const page = entry.dataset.agentsPage
  const dialog = document.getElementById(entry.getAttribute('aria-controls'))
  const frame = dialog.querySelector('iframe')
  entry.addEventListener('click', () => {
    settingsDialog.close()
    if (screenAsked) return
    screenAsked = true
    const waiting = `${entry.textContent.trim()} opens once ConsensFlow's daemon is up.`
    const saying = setTimeout(() => note(waiting), SCREEN_WAIT_SAID_MS)
    void act(async () => {
      try {
        const screen = await invoke('agents_screen', { page })
        if (screen?.ok !== true) {
          throw new Error(screen?.error ?? 'The harnesses screen is not available.')
        }
        // A screen opened before keeps what the human left on it.
        if (frame.src !== screen.url) frame.src = screen.url
        dialog.showModal()
      } finally {
        clearTimeout(saying)
        if (status.textContent === waiting) {
          status.textContent = ''
          delete status.dataset.tone
        }
        screenAsked = false
      }
    })
  })
  window.addEventListener('message', (event) => {
    if (event.source === frame.contentWindow && event.data === 'consensflow:close') dialog.close()
  })
  dialog.addEventListener('close', () => {
    settingsButton.focus()
    void act(readMissing)
  })
}

// Specs is no daemon screen but a dialog of the page: what it reads and keeps is the
// page's own (`specs.get`, `specs.set`), the same that every project's Specs section says
// what following the app means by. It opens as the screens do, Settings closed behind it,
// and gives the focus back to the Settings button as it closes.
const specsSettings = new SpecsSettings($('#specs-dialog'), {
  daemon,
  report,
  specs: () => state.specs,
  readSpecs,
  setSpecs: (specs) => {
    state.specs = specs
    // What the app says of specs may turn them on for the project shown, or name it another
    // folder: whether Specs shows is read again at once.
    const project = state.board?.project.id
    if (project !== undefined) void readPresence(project)
  },
})
$('#specs-settings-button').addEventListener('click', () =>
  act(async () => {
    settingsDialog.close()
    await specsSettings.open()
  }),
)
$('#specs-dialog').addEventListener('close', () => settingsButton.focus())

async function establishPanePage() {
  let epoch = null
  for (const command of ['pane_page_prepare', 'pane_page_activate']) {
    let failures = 0
    for (;;) {
      let timer
      try {
        const args =
          command === 'pane_page_prepare'
            ? { pageId, nonce: pageNonce }
            : { pageId, nonce: pageNonce, epoch }
        const answer = await Promise.race([
          invoke(command, args),
          new Promise((_, reject) => {
            timer = setTimeout(() => reject(new Error('pane page call timed out')), 1500)
          }),
        ])
        if (answer?.ok === true && Number.isSafeInteger(answer.epoch)) {
          if (command === 'pane_page_prepare') {
            if (answer.nonce !== pageNonce) throw new Error('pane page answer is not this document')
            epoch = answer.epoch
          } else {
            // The terminals take input only now; what the host owes the person is drawn from
            // its list, and stays until the person dismisses it.
            terminals.open(epoch)
            terminals.receive(answer)
          }
          break
        }
        if (answer?.ok === false) {
          report('This page is no longer current. Reload ConsensFlow before typing again.')
          return false
        }
      } catch {
        // Both page registration steps are idempotent for this document.
      } finally {
        clearTimeout(timer)
      }
      failures += 1
      if (failures === 5) report('Keep this window open while its terminals reconnect.')
      await new Promise((resolve) => setTimeout(resolve, 100))
    }
  }
  return true
}

// What the host owes the person is asked for at activation, once the board has loaded, on a
// timer while the page sits idle, and when the page comes into view: an event can be lost, an
// answer too, and a notice nobody asked for again would sit on the host for good.
const LOSS_PULL_MS = 3000
function keepAskingForLosses() {
  let pulling = false
  const pull = async () => {
    if (pulling) return
    pulling = true
    try {
      await terminals.pull()
    } catch {
      // Asked again at the next turn.
    } finally {
      pulling = false
    }
  }
  setInterval(pull, LOSS_PULL_MS)
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) void pull()
  })
  return pull
}

let pullLosses = () => {}

async function start() {
  if (typeof invoke !== 'function') {
    report('ConsensFlow is not running this page.')
    return
  }
  // Listening comes first: subscribing to the output is when the app tells
  // the page the daemon's state, and an event sent before a listener is lost.
  if (typeof listen === 'function') {
    try {
      let pending = false
      await listen('state-changed', (event) => {
        // A window that wrote more changes only what an open fold shows.
        if (event?.payload?.reason === 'transcript') {
          drawer.reread()
          return
        }
        if (pending) return
        pending = true
        setTimeout(() => {
          pending = false
          void refresh()
        }, 50)
      })
      await listen('daemon-status', (event) => daemonStatus(event.payload))
      // The host's event is a hint to ask: what it owes is pulled, whatever the event said.
      await listen('pane-input-lost', () => void pullLosses())
      // A file dropped on a terminal window types its path there.
      await listenForFileDrops({
        listen,
        invoke,
        focus: (id) => invoke('focus_after_drop', { id }),
        dock: terminals,
        report,
      })
    } catch (cause) {
      report(cause)
    }
  }
  // Updates are the app's, not the daemon's, and listen for the menu's Check for
  // Updates before anything waits on the daemon: its start may wait on a slow login
  // shell for half a minute, and a click before a listener is lost.
  await initializeUpdates({
    invoke,
    listen,
    getState: () => ({
      tabs: state.board
        ? [
            {
              name: state.board.project.name,
              panes: state.board.lanes
                .filter((lane) => lane.pane !== null)
                .map((lane) => ({ ...lane.pane, name: `@${lane.participant.handle}` })),
            },
          ]
        : [],
    }),
  })
  // The board is read at once, not when the daemon next changes: a page waiting on its host
  // reads, and only its terminals wait.
  const boardRead = readMissing()
    .catch((cause) => report(cause))
    .then(() => refresh())
    .catch((cause) => report(cause))
  if (typeof Channel === 'function') {
    if (!(await establishPanePage())) return
    const channel = new Channel()
    channel.onmessage = (message) => {
      outputObserver?.(message)
      terminals.output(message)
    }
    // Once, for the life of the page: a second subscription ends the first.
    const subscribed = await invoke('subscribe_output', { pageId, onOutput: channel })
    // Only now may a window's history be pulled: the subscription fixed where it ends.
    if (subscribed?.ok === true) terminals.subscribed()
  }
  await boardRead
  // The board was read after the subscription stood, or the board read that follows it will say so:
  // a window not shown does not wait for a refresh nothing may ask for.
  if (terminals.isSubscribed) terminals.refreshed()
  document.body.dataset.ready = 'true'
  // The board has loaded: what the host owes the person is asked for again, and on a timer.
  pullLosses = keepAskingForLosses()
  void pullLosses()
  const selftest = window.__CONSENSFLOW_SELFTEST__
  if (selftest !== null && typeof selftest === 'object') {
    const { runSelftest } = await import('../selftest.js')
    void runSelftest({
      config: selftest,
      invoke,
      daemon: (operation, body) => invoke('daemon_request', { operation, body }),
      refresh,
      registry: terminals.registry,
      sendInput: (pane, data) => terminals.input(pane, data),
      onAck: (observer) => {
        ackObserver = observer
      },
      onOutput: (observer) => {
        outputObserver = observer
      },
    })
  }
}

void start()
