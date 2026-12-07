import { button, element, icon, iconButton, redraw } from '../dom.js'
import { EmulatorRegistry, paneKey } from '../term.js'
import { TerminalLink } from '../terminal-link.js'
import {
  ICONS,
  identity,
  lamp,
  laneName,
  laneOrder,
  laneStatus,
  outShort,
  tryAgain,
} from './board.js'
import { DockStrip } from './dock-strip.js'
import { LATER } from './lead-steps.js'
import {
  CHIEF_HUE,
  chiefless,
  hasLeads,
  hueOf,
  leadName,
  ownHandsOf,
  roomForALead,
  scopeOf,
  TOO_MANY_LEADS,
} from './leads.js'
import { coordinates, isChief, isLead } from './seat.js'

/** A session in `#showing`: its project's id and its handle. */
const showingKey = (project, handle) => `${project}:${handle}`
/** A seat beside another: the chief's Add lead, which shrinks to it on a narrow card. */
const ADD_SEAT = ['M12 5v14', 'M5 12h14']
/** Scissors: what a window printed first was cut from its history. */
const CUT = [
  'M8.5 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z',
  'M8.5 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z',
  'M8.1 8.4 20 17',
  'M8.1 15.6 20 7',
]

/**
 * What a window's chip in the dock's map says: the chief, a lead by its number, a session by its
 * name, a member by its handle.
 */
const chipLabel = (participant) =>
  isChief(participant)
    ? 'Chief'
    : isLead(participant)
      ? leadName(participant)
      : participant.member
        ? participant.session
        : `@${participant.handle}`

/** Which seat a lane is, across projects: its project's id and its handle. */
const seatKey = (lane, board) =>
  `${lane.participant.projectId ?? board.project.id}:${lane.participant.handle}`

/**
 * What the chief is doing, then what it runs on: the line under its name on
 * its card; out of quota, with the human's way to try it again now. A closed lead's card
 * (`closed`) says why it is out, and its Try again now, in its closed form: its head says it
 * short, once.
 */
function about(lane, board, now, onTryAgain, { closed = false } = {}) {
  const [state, text] = laneStatus(lane, board, now)
  const short = closed && state === 'out'
  const status = element('span', 'terminal-status', short ? outShort(lane, now) : text)
  status.dataset.state = state
  const line = element('div', 'terminal-about')
  line.append(status, element('span', 'terminal-meta', identity(lane.participant)))
  // A busy model is tried again after a back-off no press shortens (T-1357).
  if (state === 'out' && !lane.busy && !short) {
    line.append(tryAgain(lane.participant, () => onTryAgain(lane.participant)))
  }
  return line
}

/**
 * The live windows beside the board: one row of terminals, scrolling
 * sideways, each as tall as the dock (how wide is the page's: the chief's
 * the whole dock beside the board; with the board folded, the whole row
 * alone and three-quarters of it once another card joins).
 * The chief's comes first, then the sessions' the human asked to see, in the
 * order they came into the dock. A terminal that comes in opens at the right end, scrolled
 * into view and with the keyboard; no terminal already open is resized or
 * moved by it, and one that leaves closes its gap, the cards to its right
 * moving left. The chief's card is always in the dock: the board has a row
 * for the chief only while a task is on it, so its card says what the chief
 * is doing and runs on, and switches it. While the chief's window is down
 * (starting, being switched) its card is there all the
 * same, with no terminal. A session's terminal (the task of a member in any role:
 * a worker's, a reviewer's, an integrator's, an image designer's) stays out of the dock until the
 * human shows it from its lane, and leaves when they hide it, from its lane
 * or its card, which also lets its window go once nothing holds it open.
 * Only live windows: one that ends leaves with its card, and its lane says
 * it is closed and opens it again on its conversation. While a window
 * lives, in the dock or not, its emulator takes all its output and keeps its
 * scrollback, its size and the human's half-typed input, across project
 * switches too.
 */
export class TerminalsView {
  #stage
  #registry
  #link
  /** The app, and the status line a refusal of it shows in. */
  #invoke
  #report
  #cards = new Map()
  #onChange
  /** The human asking to switch the chief, from its card. */
  #onSwitchChief
  /** The human asking to read everything kept of a participant's conversations, from its card. */
  #onHistory
  /** The human starting (`on`) or stopping a meeting with the chief, from its card. */
  #onMeeting
  #onOwnHands
  /** The human making a lead, from the chief's card; changing one, from its own card. */
  #onAddLead
  #onEditLead
  /** The human turning a lead's own hands on or off, from its card. */
  #onLeadOwnHands
  /** The human opening a lead's window again, from its card while its window has ended. */
  #onReopenLead
  /** The human opening the chief's window again, in a project with a lead (`chief.reopen`). */
  #onReopenChief
  /** The human adding a chief, or opening Project settings, from the empty chief's place. */
  #onAddChief
  #onProjectSettings
  /** The human trying the chief again before its quota resets, from its card. */
  #onTryAgain
  /** The human hiding a session's terminal, from its card: the page takes the card out and tells the daemon. */
  #onHideTerminal
  /**
   * The cards of the seats whose windows are down, by handle, each made the first time it is:
   * the chief's (starting, being switched), its head alone; a lead's (its window ended by
   * itself, or it opens again), its head and the way to open it. Each its own card.
   */
  #windowless = new Map()
  /** The chief's place while the project has no chief: one card, made the first time. */
  #empty = null
  /**
   * The window that ended under a file being dragged, by its name and where
   * its card was, until the drag ends: a drop there says the window went.
   */
  #gone = null
  /** The card last brought into view: a redraw scrolls only when it changes. */
  #shownKey = null
  /**
   * The card lit as the window typed into: the one last brought into view, until the keyboard
   * goes into another's terminal (a click there, Ctrl+Tab, the dock's map).
   */
  #lit = null
  /** The person's way along the row: its gestures, keys and map. */
  #strip
  /** The number the next card to come into the dock takes: the dock keeps its cards in that order. */
  #arrivals = 0
  /**
   * The sessions whose terminals the human asked to see, by `showingKey`.
   * One stays in the dock while its window lives; the session's next window
   * waits to be shown again. The page keeps it, not the browser: a showing
   * belongs to one window's life, so a reload starts with the chief's
   * terminal alone, and Show terminal brings a session's back.
   */
  #showing = new Set()
  /** The host's notices of typing that may be missing, one row for each, under the command bar. */
  #noticeList

  constructor(
    stage,
    {
      map = null,
      notices,
      invoke,
      pageId,
      report,
      createEmulator,
      onChange = () => {},
      onSwitchChief = () => {},
      onHistory = () => {},
      onMeeting = () => {},
      onOwnHands = () => {},
      onAddLead = () => {},
      onEditLead = () => {},
      onLeadOwnHands = () => {},
      onReopenLead = () => {},
      onReopenChief = () => {},
      onAddChief = () => {},
      onProjectSettings = () => {},
      onTryAgain = () => {},
      onHideTerminal = () => {},
    },
  ) {
    this.#stage = stage
    this.#noticeList = notices
    this.#onChange = onChange
    this.#onSwitchChief = onSwitchChief
    this.#onHistory = onHistory
    this.#onMeeting = onMeeting
    this.#onOwnHands = onOwnHands
    this.#onAddLead = onAddLead
    this.#onEditLead = onEditLead
    this.#onLeadOwnHands = onLeadOwnHands
    this.#onReopenLead = onReopenLead
    this.#onReopenChief = onReopenChief
    this.#onAddChief = onAddChief
    this.#onProjectSettings = onProjectSettings
    this.#onTryAgain = onTryAgain
    this.#onHideTerminal = onHideTerminal
    this.#registry = new EmulatorRegistry({
      ...(createEmulator ? { createEmulator } : {}),
      onData: (pane, data) => void this.#link.input(pane, data),
      onReply: (pane, data) => void this.#link.reply(pane, data),
      onResize: (pane, cols, rows) => this.#link.resize(pane, cols, rows),
      onLink: (url) => void this.#openLink(url),
    })
    this.#link = new TerminalLink({
      invoke,
      registry: this.#registry,
      report,
      pageId,
      onTruncated: (pane) => this.#truncated(pane),
      // A window the person sees is one whose card is in the dock.
      shown: (pane) => this.#cards.get(paneKey(pane))?.card.parentElement === this.#stage,
      notices: { draw: (owed) => this.#drawNotices(owed) },
      // Until this document's epoch is acknowledged, the terminals are visibly read-only.
      onGate: (open) => {
        this.#stage.dataset.input = open ? 'open' : 'closed'
        if (open) delete this.#stage.dataset.reconnecting
        else this.#stage.dataset.reconnecting = 'Reconnecting: typing is paused'
      },
    })
    this.#invoke = invoke
    this.#report = report
    this.#strip = new DockStrip(stage, map, {
      focus: (card) => {
        const entry = this.#windowOf(card)
        if (entry !== undefined) this.#registry.get(entry.pane)?.terminal?.focus()
      },
    })
    // The window typed into is lit: the keyboard going into a terminal lights its card.
    stage.addEventListener('focusin', (event) => {
      if (!event.target?.closest?.('.terminal-host')) return
      const entry = this.#windowOf(event.target.closest('.terminal-card'))
      if (entry === undefined || entry.key === this.#lit) return
      this.#lit = entry.key
      for (const other of this.#cards.values()) {
        if (other.card.isConnected) other.card.dataset.focused = String(other === entry)
      }
      this.#strip.redraw()
    })
  }

  /** This document's activation was answered with its epoch: the terminals take input. */
  open(epoch) {
    this.#link.open(epoch)
  }

  /** A place among what is typed in `pane`, taken where a drop is made; null (and said) while the terminals are read-only. */
  holdPlace(pane) {
    return this.#link.holdPlace(pane)
  }

  /** A place a drop did not use: its number is let go. */
  releasePlace(place) {
    this.#link.releasePlace(place)
  }

  /** What the host owes the person (at activation or by a pull of its list): drawn, until dismissed. */
  receive(owed) {
    this.#link.receive(owed)
  }

  /** Ask the host what it owes the person. */
  pull() {
    return this.#link.pull()
  }

  /**
   * The host's list as rows, one for each notice, by the host's id. A row is drawn once and its
   * words never change (the host replaces a notice that says something else, under a new id);
   * a row that is not on the list any more (replaced, folded) goes, and one the person
   * dismissed is not drawn again. Order is the list's.
   */
  #drawNotices(owed) {
    const ids = new Set(owed.map((notice) => String(notice.id)))
    for (const row of [...this.#noticeList.children]) {
      if (row.dataset.notice !== undefined && !ids.has(row.dataset.notice)) row.remove()
    }
    for (const notice of owed) {
      const { row, created } = this.#row(`notice:${notice.id}`)
      if (created) {
        row.dataset.notice = String(notice.id)
        row.dataset.state = notice.kind === 'window' && notice.closed ? 'closed' : 'open'
        if (notice.kind === 'window') row.dataset.generation = String(notice.generation)
        // The window it is about first, picked out: its words are the notice's, whole.
        const words = this.#noticeWords(notice)
        const called = notice.kind === 'window' ? (notice.name ?? `Window ${notice.window}`) : ''
        const named = called !== '' && words.startsWith(called)
        row.firstElementChild.replaceChildren(
          ...(named ? [element('strong', 'input-notice-window', called)] : []),
          named ? words.slice(called.length) : words,
        )
      }
    }
    this.#noticeList.hidden = this.#noticeList.children.length === 0
  }

  /** What a notice says, from what the host knew when it made it: the window by name and generation. */
  #noticeWords(notice) {
    if (notice.kind === 'folded') {
      const places = notice.count === 1 ? 'place' : 'places'
      return `Input was also lost in ${notice.count} more ${places}. Check what appeared in your other windows.`
    }
    const called = notice.name ?? `Window ${notice.window}`
    if (notice.closed && notice.dropped) {
      return `${called} has closed. A file you dropped into it just before may not have arrived.`
    }
    if (notice.closed) {
      return `${called} (window ${notice.generation}) has closed. Typing sent to it just before may not have arrived.`
    }
    if (notice.dropped) {
      return `${called}: A file you dropped here was not typed. Drop it again.`
    }
    if (notice.failed) {
      return `${called}: Check whether your last typing appeared, then restart the project before typing again.`
    }
    return `${called}: Some of your typing may not have reached this window. Check what appeared.`
  }

  /** The row for `window`, made if it is not there: whether it was made now, and the row. */
  #row(window) {
    let row = [...this.#noticeList.children].find((item) => item.dataset.window === window)
    let created = false
    if (row === undefined) {
      created = true
      row = element('li', 'input-notice')
      row.dataset.window = window
      const words = element('span', 'input-notice-text')
      const dismiss = button('Dismiss', 'quiet-button input-notice-dismiss', () => {
        const id = Number(row.dataset.notice)
        row.remove()
        this.#noticeList.hidden = this.#noticeList.children.length === 0
        if (Number.isSafeInteger(id)) this.#link.dismiss(id)
      })
      row.append(words, dismiss)
      this.#noticeList.append(row)
    }
    return { row, created }
  }

  /**
   * A link the human clicked in a window, opened by the app in their browser. The app says what
   * it will open (a web page, not too long), whatever a program printed; a refusal shows.
   */
  async #openLink(url) {
    try {
      const opened = await this.#invoke('open_link', { url })
      if (opened?.ok !== true) {
        this.#report(
          new Error(`The link did not open: ${opened?.error ?? 'no answer from the app'}`),
        )
      }
    } catch (cause) {
      this.#report(cause)
    }
  }

  /** The page's output subscription stands: the windows may be drawn again from their history. */
  subscribed() {
    this.#link.subscribed()
  }

  /** The page has read its board since its subscription: the windows not shown may follow. */
  refreshed() {
    this.#link.refreshed()
  }

  /** Whether the page's output subscription stands. */
  get isSubscribed() {
    return this.#link.isSubscribed
  }

  /** Bytes from the pane host; a pane the board has not drawn yet still gets them. */
  output(message) {
    this.#link.output(message, (sent) => this.#emulator(sent))
  }

  /** The emulators, keyed `id:generation`: what the packaged smoke reads the screen from. */
  get registry() {
    return this.#registry
  }

  /**
   * Typed input for a pane, on the same path a keystroke takes, as it was typed: on Windows
   * too, where the console host the app ships gives a window that reads key presses (Devin,
   * Codex) every character written to it as text whole. Written as win32-input-mode keys
   * instead, one such key makes that host hold every lone Escape after it, and the
   * Escapes of an interrupt never arrive (T-548, zeewin).
   */
  input(pane, data) {
    return this.#link.input(pane, data)
  }

  /**
   * A file is dragged over the page at `point` (in the page's pixels; null
   * once the drag has ended): the running window under it shows that a drop
   * goes there, and no other does. Where there is none (the board, a dialog,
   * the chief's card while its window is down), none shows it.
   */
  markDrop(point) {
    if (point === null) this.#gone = null
    const over = point === null ? undefined : this.#windowOf(this.#cardAt(point))
    for (const entry of this.#cards.values()) {
      if (entry === over) entry.card.dataset.drop = 'true'
      else delete entry.card.dataset.drop
    }
  }

  /**
   * The running window a file dropped at `point` goes to: its pane, its name,
   * and the harness it runs, whose window may not take every character. With no window
   * there, `{ missed }` says why where the drop was meant for one (the chief's
   * card while its window is down, the place of a window that ended under the
   * file); anywhere else on the page, null.
   */
  dropTarget(point) {
    const card = this.#cardAt(point)
    const entry = this.#windowOf(card)
    if (entry !== undefined) {
      const name = laneName(entry.participant)
      return { pane: entry.pane, name, harness: entry.harness }
    }
    const missed = this.#missed(card, point)
    return missed === null ? null : { missed }
  }

  /**
   * Types `text` into the window of `pane` as a paste, by the xterm `paste`
   * that the human's takes, so the program gets the markers it asked for and
   * the keys go on the way any paste goes; with `focus`, the
   * keyboard is the window's after it, so what the human types next follows.
   * False where the window has closed since, and nothing is typed.
   */
  pasteInto(pane, text, { focus, place = null }) {
    const emulator = this.#registry.get(pane)
    if (emulator === null) return false
    if (place !== null) this.#link.withPlace(place, () => emulator.paste(text))
    else emulator.paste(text)
    if (focus) emulator.terminal?.focus()
    return true
  }

  /**
   * Why a drop at `point` that no window takes was meant for one, or null:
   * on a card, which with no window is a seat's while its window is down,
   * or where the window that ended under the file was.
   */
  #missed(card, { x, y }) {
    if (card !== null) {
      const seat = [...this.#windowless.values()].find((each) => each.card === card)
      if (seat !== undefined) return `${laneName(seat.participant)}'s window is not running`
    }
    const box = this.#gone?.box
    const there = box && x >= box.left && x < box.right && y >= box.top && y < box.bottom
    return there ? `${this.#gone.name}'s window has closed` : null
  }

  /**
   * The card at `point`, in the page's pixels, whatever is drawn over it: none
   * under a dialog, and none where a window ended under the file — a card
   * drawn over that place since is not the window the drop was meant for.
   */
  #cardAt({ x, y }) {
    const box = this.#gone?.box
    if (box && x >= box.left && x < box.right && y >= box.top && y < box.bottom) return null
    return document.elementFromPoint(x, y)?.closest('.terminal-card') ?? null
  }

  /** The entry of the window `card` is the card of; none for another card, or none. */
  #windowOf(card) {
    return [...this.#cards.values()].find((entry) => entry.card === card)
  }

  /**
   * Whether the dock may hold a window of `project`: one its board placed
   * here, or one whose output came before any board showed it.
   */
  holds(project) {
    return [...this.#cards.values()].some(
      (entry) => entry.project === project || entry.project === null,
    )
  }

  /**
   * What the boards just read say about the windows here, whichever project
   * is shown. A window that ended, or gave way to a newer one, goes with its
   * card: a last frame left in the strip still shows the agent's prompt and
   * reads as open beside a lane that says it is closed. Only its own
   * project's board says so (its lane has no window or another one, its
   * session is gone), or the project itself, closed or deleted. A window
   * whose output came first is placed once a board shows it. `open` holds
   * the ids of the projects open now.
   */
  reconcile(boards, open) {
    const lanes = boards.flatMap((board) =>
      board.lanes.map((lane) => ({ project: board.project.id, lane })),
    )
    for (const entry of [...this.#cards.values()]) {
      if (entry.project === null) {
        const shown = lanes.find(({ lane }) => lane.pane?.id === entry.pane.id)
        // No board shows it yet, or one read before it opened: it waits.
        if (shown === undefined || shown.lane.pane.generation < entry.pane.generation) continue
        if (shown.lane.pane.generation > entry.pane.generation) {
          this.#retire(entry.key)
          continue
        }
        entry.project = shown.project
        entry.handle = shown.lane.participant.handle
      }
      if (!open.has(entry.project)) {
        this.#retire(entry.key)
        continue
      }
      const board = boards.find((board) => board.project.id === entry.project)
      if (board === undefined) continue
      // Its lane is the one whose window it is, whatever the lane is called now: a member edited
      // to another model is renamed, its windows with it, and a window at work goes on (HMD-12).
      const lane = board.lanes.find(
        (lane) => lane.pane !== null && paneKey(lane.pane) === entry.key,
      )
      if (lane === undefined) this.#retire(entry.key)
    }
  }

  /**
   * Keep a terminal for every lane of the project `board` is for that has a
   * live one (a closed project has none); dock those the human may see now,
   * the chief's card first and the others in the order they came into the
   * dock, and bring `focused` into view if it is one of them. A card in the
   * dock keeps its place and its size: one that comes in goes after the
   * others (those that come together, in lane order) and one that leaves
   * closes its gap. The rest stay alive, off screen, with their scrollback:
   * a session's not shown, and another project's. Switching projects loses
   * nothing.
   */
  render(board, { focused }) {
    this.#draw(board, focused)
    // A card that came into the dock is drawn from its history at once.
    this.#link.schedule()
  }

  #draw(board, focused) {
    const project = board?.project.id ?? null
    const ordered = board?.project.state === 'open' ? laneOrder(board.lanes) : []
    for (const lane of ordered) {
      // A window over for good never comes back, whatever a board says.
      if (lane.pane === null || this.#link.retired(paneKey(lane.pane))) continue
      const entry = this.#card(lane.pane, { lane, board })
      // The next number puts a card that comes in at the right end; one
      // that leaves gives its number up, and takes a new one if it comes back.
      if (!this.#docked(entry)) entry.arrival = null
      else if (entry.arrival === null) entry.arrival = this.#arrivals++
    }
    const live = [...this.#cards.values()].filter((entry) => entry.project === project)
    // The seats: the chief's, then each lead's, the oldest first (`laneOrder` has them so). Each
    // keeps its place in the dock while its window is down, on a card of its own: switching the
    // chief may be the way on, and a lead's card is where it opens again.
    const seats = ordered.filter((lane) => coordinates(lane.participant))
    const leads = hasLeads(board)
    const seatAt = new Map(seats.map((lane, at) => [lane.participant.handle, at]))
    const docked = live
      .filter((entry) => this.#docked(entry))
      .sort(
        (a, b) =>
          (seatAt.get(a.handle) ?? seats.length) - (seatAt.get(b.handle) ?? seats.length) ||
          a.arrival - b.arrival,
      )
    const placed = []
    for (const lane of seats) {
      const own = docked.filter((entry) => entry.handle === lane.participant.handle)
      if (own.length > 0) placed.push(...own.map((entry) => ({ entry, lane })))
      else placed.push({ entry: null, lane, card: this.#windowlessCard(lane, board) })
    }
    // A project of leads has the chief's place empty, first in the row, with what the chief's
    // top bar has that is the person's (design section 2).
    if (chiefless(board) && ordered.length > 0) {
      placed.unshift({ entry: null, lane: null, card: this.#emptyChief(board), empty: true })
    }
    // A seat is its project's: one the board no longer places, another project's after a
    // switch too, goes with its card.
    for (const key of [...this.#windowless.keys()]) {
      if (
        !placed.some(
          ({ entry, lane }) => entry === null && lane !== null && seatKey(lane, board) === key,
        )
      ) {
        this.#windowless.get(key).card.remove()
        this.#windowless.delete(key)
      }
    }
    placed.push(
      ...docked
        .filter((entry) => !seatAt.has(entry.handle))
        .map((entry) => ({ entry, lane: null })),
    )
    const cards = placed.filter(({ entry }) => entry !== null).map(({ entry }) => entry)
    const wanted = placed.map(({ entry, card }) => entry?.card ?? card)
    if (wanted.length === 0) {
      this.#stage.replaceChildren(element('p', 'stage-empty', 'No terminal is open yet.'))
      this.#strip.update([])
      return
    }
    this.#place(wanted)
    this.#strip.update(
      placed.map(({ entry, lane, card, empty }) => {
        if (empty) return { card, name: "the chief's place", label: 'No chief', hue: CHIEF_HUE }
        const participant = entry?.participant ?? lane.participant
        const hue = leads && coordinates(participant) ? hueOf(participant.handle, board) : null
        return {
          card: entry?.card ?? card,
          name: laneName(participant),
          label: chipLabel(participant),
          ...(hue === null ? {} : { hue: String(hue) }),
        }
      }),
    )
    // With no terminal in the dock, there is none to bring into view.
    if (cards.length === 0) return
    const shown = cards.find((entry) => entry.handle === focused) ?? cards[0]
    const fresh = shown.key !== this.#shownKey
    if (fresh) this.#lit = shown.key
    const lit = cards.find((entry) => entry.key === this.#lit) ?? shown
    for (const entry of cards) entry.card.dataset.focused = String(entry === lit)
    for (const { pane } of cards) this.#registry.fit(pane)
    // A redraw follows the board every few seconds: scrolling and focusing
    // on each one would drag the human back from a card they scrolled to.
    if (!fresh) return
    this.#shownKey = shown.key
    this.#strip.halt()
    shown.card.scrollIntoView({ inline: 'nearest', block: 'nearest' })
    requestAnimationFrame(() => this.#registry.get(shown.pane)?.terminal?.focus())
  }

  /**
   * The stage's cards, `wanted` in order, touched only where they change: a
   * card that left is taken out, one that came in is put in its place, and
   * the cards already there stay as they are. A card taken out and put back
   * blurs the terminal with the keyboard and reflows the row.
   */
  #place(wanted) {
    for (const child of [...this.#stage.children]) {
      if (!wanted.includes(child)) child.remove()
    }
    let next = this.#stage.firstElementChild
    for (const card of wanted) {
      if (card === next) next = next.nextElementSibling
      else this.#stage.insertBefore(card, next)
    }
  }

  /**
   * The human closed a participant's terminal: its card goes now, even while
   * the window is still on its way out, and does not come back for it. A new
   * terminal of the same participant is a new pane and shows as usual.
   */
  forget(project, handle) {
    for (const [key, entry] of [...this.#cards]) {
      if (entry.project === project && entry.handle === handle) this.#retire(key)
    }
    this.#onChange()
  }

  /** Whether the human asked to see a session's terminal: its lane offers to hide it. */
  shows(project, handle) {
    return this.#showing.has(showingKey(project, handle))
  }

  /**
   * The human asks to see a session's terminal: its card comes into the
   * dock with everything its window wrote since it opened. One asked for
   * before its window is up (a closed one shown) comes in when it is. One
   * already in the dock keeps its place and comes into view again, though
   * it was the last brought into view and the human has scrolled away.
   */
  show(project, handle) {
    this.#showing.add(showingKey(project, handle))
    const entry = [...this.#cards.values()].find(
      (other) => other.project === project && other.handle === handle,
    )
    if (entry?.key === this.#shownKey) this.#shownKey = null
    this.#onChange()
  }

  /**
   * A session's terminal is hidden: its card leaves the dock. Telling the
   * daemon, which closes the window once it is free, is the page's
   * (`onHideTerminal`), for a card's Hide as for a lane's.
   */
  hide(project, handle) {
    this.#showing.delete(showingKey(project, handle))
    this.#onChange()
  }

  /** Whether a card is in the dock: a session's once the human shows it, any other while it lives. */
  #docked(entry) {
    return !entry.session || this.#showing.has(showingKey(entry.project, entry.handle))
  }

  /**
   * A window over for good: its card and emulator go, and its pane never
   * gets them again. Its session's next window waits to be shown. One that
   * ends under a file being dragged leaves its name and its place to `#gone`.
   */
  #retire(key) {
    const entry = this.#cards.get(key)
    if (entry !== undefined) {
      if (entry.card.dataset.drop === 'true') {
        const box = entry.card.getBoundingClientRect()
        this.#gone = { name: laneName(entry.participant), box }
      }
      entry.card.remove()
      this.#showing.delete(showingKey(entry.project, entry.handle))
    }
    this.#cards.delete(key)
    this.#link.retire(key)
  }

  /**
   * A pane's card and emulator. Output may arrive before any board has shown
   * the pane (or for a project not shown): its card waits, with no project,
   * until a board places it: `placed` is its lane and the board. `arrival` is the number it took coming into the dock,
   * null while it is not in it.
   */
  #card(pane, placed = null) {
    const key = paneKey(pane)
    let entry = this.#cards.get(key)
    if (entry === undefined) {
      const card = element('section', 'terminal-card')
      const head = element('header', 'terminal-head')
      const host = element('div', 'terminal-host')
      card.append(head, host)
      entry = {
        key,
        pane,
        card,
        head,
        host,
        handle: null,
        harness: null,
        participant: null,
        project: null,
        session: false,
        arrival: null,
      }
      this.#cards.set(key, entry)
      this.#registry.ensure(pane, host)
      // A page that reloaded gets the window's history before anything live.
      this.#link.begin(pane)
    }
    if (placed !== null) {
      const { lane, board } = placed
      this.#head(entry, lane, board)
      // A window renamed with its member (HMD-12) is still the one the human showed.
      const was = entry.handle
      if (
        was !== null &&
        was !== lane.participant.handle &&
        this.#showing.delete(showingKey(board.project.id, was))
      ) {
        this.#showing.add(showingKey(board.project.id, lane.participant.handle))
      }
      entry.handle = lane.participant.handle
      // The harness the window was launched with, which the daemon says with its pane: a member
      // edited to another harness runs it from its next window, and this one goes on as it was
      // (T-1336). What a file dropped on it may carry is that harness's.
      entry.harness = pane.harness ?? lane.participant.harness
      entry.project = board.project.id
      entry.session = lane.participant.member !== null
    }
    return entry
  }

  /**
   * The window's history begins after what it printed first (the host keeps the last of it): a
   * band across the top of the window says that, and where what it shows begins. It takes the
   * room of no row: the terminal fits under it.
   */
  #truncated(pane) {
    const host = this.#cards.get(paneKey(pane))?.host
    if (host === undefined || host.querySelector('.terminal-truncated') !== null) return
    host.dataset.truncated = 'true'
    const notice = element('div', 'terminal-truncated')
    notice.setAttribute('role', 'note')
    notice.append(
      icon(CUT),
      element('span', 'terminal-truncated-what', 'Earlier output was not kept: '),
      element('span', 'terminal-truncated-where', 'history starts at the top of the scrollback'),
    )
    host.prepend(notice)
  }

  /**
   * A seat's card while its window is down: its head, and no terminal. The chief's has its head
   * alone, as it always had. A lead's says its window has closed, that it opens again by itself
   * when a message is due to it, and opens it again at the person's word (LEAD-02, section 6).
   */
  #windowlessCard(lane, board) {
    // Kept by project and handle: two projects each have a lead-1, and a chief.
    const key = seatKey(lane, board)
    let seat = this.#windowless.get(key)
    if (seat === undefined) {
      const card = element('section', 'terminal-card')
      const head = element('header', 'terminal-head')
      card.append(head)
      seat = { card, head, participant: null }
      this.#windowless.set(key, seat)
    }
    this.#head(seat, lane, board)
    // A lead's, and the chief's where the project has a lead: its window that ended by itself
    // closes its own lane alone (design section 6), and its card says how it opens again. A
    // chief's in a project with no lead has its head alone, as it always had: a body it had
    // beside a lead goes.
    const body = seat.card.querySelector('.seat-closed')
    if (isLead(lane.participant) || (isChief(lane.participant) && hasLeads(board))) {
      const words = body ?? element('div', 'seat-closed')
      redraw(words, this.#closedWords(seat, lane, board))
      if (!words.isConnected) seat.card.append(words)
    } else {
      body?.remove()
    }
    return seat.card
  }

  /**
   * The chief's place in a project with no chief (design section 2): empty, first in the row and
   * as big as the chief's card, with what the chief's top bar has that is the person's (Add
   * lead, Add chief, Project settings) and what having no chief means.
   */
  #emptyChief(board) {
    if (this.#empty === null) {
      const card = element('section', 'terminal-card seat-empty')
      card.dataset.seat = CHIEF_HUE
      card.dataset.empty = 'true'
      card.setAttribute('aria-label', "The chief's place: this project has no chief")
      const head = element('header', 'terminal-head')
      const body = element('div', 'seat-closed')
      card.append(head, body)
      // One place for every project: its buttons, kept across redraws, read the project it is
      // drawn for now (`project`), never the one they were made for.
      this.#empty = { card, head, body, participant: null, project: { projectId: null } }
    }
    const { head, body, project } = this.#empty
    // The buttons act on the project the board shows now.
    project.projectId = board.project.id
    this.#empty.room = roomForALead(board)
    redraw(head, [
      element('span', 'lamp'),
      element('span', 'terminal-name', 'No chief'),
      this.#addLead(this.#empty, board, project),
      (() => {
        const group = element('span', 'terminal-tools')
        group.append(
          // Add chief is `chief.add`, step 23b's (`lead-steps.js`).
          ...(LATER.chiefAdd
            ? [button('Add chief', 'quiet-button', () => this.#onAddChief(project.projectId))]
            : []),
          button('Project settings', 'quiet-button', () =>
            this.#onProjectSettings(project.projectId),
          ),
        )
        return group
      })(),
    ])
    redraw(body, [
      element('p', 'seat-closed-words', 'This project has no chief.'),
      element(
        'p',
        'seat-closed-about',
        "Its leads own its features and land them. What a chief would take comes to you: questions with no task, results of features, what needs a decision, in For you. A chief added keeps the whole picture and checks the leads' work; it takes nothing from them.",
      ),
      ...(LATER.chiefAdd
        ? [button('Add chief', 'primary-button', () => this.#onAddChief(project.projectId))]
        : []),
    ])
    return this.#empty.card
  }

  /**
   * What a lead's card says while its window is down: that it opens (being launched); that it
   * is out, why, as the chief's card says it, and its Try again now, for nothing opens it while
   * it is out (design section 6), so it has no Open terminal; or that its window ended, and the
   * way to open it again on its conversation.
   */
  #closedWords(seat, lane, board) {
    const name = laneName(lane.participant)
    const [state, said] = laneStatus(lane, board, Date.now()) ?? ['closed', '']
    // Opening, or opening again on what was picked (Switch chief, a lead started afresh): its
    // head says on what; nothing here to press.
    if (state === 'starting' || state === 'switching' || lane.activity?.state === 'starting') {
      return [element('p', 'seat-closed-words', `${name}'s window is opening.`)]
    }
    if (state === 'out') {
      return [
        element('p', 'seat-closed-words', `${name}'s window has closed.`),
        element('p', 'seat-closed-why', said),
        // A busy model is tried again after a back-off no press shortens (T-1357).
        ...(lane.busy
          ? []
          : [tryAgain(lane.participant, () => this.#onTryAgain(seat.participant))]),
        element(
          'p',
          'seat-closed-about',
          lane.busy ? 'Nothing opens it before then.' : 'Nothing opens it while it is out.',
        ),
      ]
    }
    const chief = isChief(lane.participant)
    // The chief's window opened again at the person's word is `chief.reopen`, step 22's
    // (`lead-steps.js`): until then its card says only that it closed.
    if (chief && !LATER.chiefReopen) {
      return [element('p', 'seat-closed-words', `${name}'s window has closed.`)]
    }
    return [
      element('p', 'seat-closed-words', `${name}'s window has closed.`),
      element(
        'p',
        'seat-closed-about',
        `${chief ? 'The project stays open, and the leads go on. ' : ''}It opens again by itself when a message is due to it, or now, on its own conversation.`,
      ),
      button(
        'Open terminal',
        'primary-button',
        // A button kept across redraws acts on the participant as it is now (`#head`).
        () =>
          chief ? this.#onReopenChief(seat.participant) : this.#onReopenLead(seat.participant),
        `Open ${name}'s terminal again`,
      ),
    ]
  }

  /**
   * A card's head: whose window it is, its lamp, and what is done with it
   * there. Every card reads its participant's whole history. The chief's says
   * what the chief is doing and runs on, switches it, and meets it: in a
   * meeting, its Stop counts what the meeting holds. Only a session's
   * terminal hides, as on its board row, and the daemon closes its window once
   * nothing holds it open; deleting the session is its row's alone. Only an
   * open project's cards are drawn: nothing on a closed one acts.
   */
  #head(entry, lane, board) {
    const { participant } = lane
    const name = laneName(participant)
    const now = Date.now()
    // A button kept across redraws acts on the participant, and the meeting, as they are now.
    entry.participant = participant
    // The chief's card while its window is down has no window to name.
    if (entry.pane !== undefined) {
      this.#link.nameWindow(entry.pane, name)
    }
    entry.meeting = Boolean(board.project?.meeting)
    entry.ownHands = board.project?.ownHands === true
    // Whether another lead may be made, as the board says it now: a kept button reads it pressed.
    entry.room = roomForALead(board)
    const history = button(
      'History',
      'quiet-button',
      () => this.#onHistory(entry.participant),
      `Read everything kept of ${name}'s conversations`,
    )
    // The chief's buttons wrap together, at the head's end, when the card is narrow.
    const chiefTools = () => {
      const group = element('span', 'terminal-tools')
      const ownHands = button('Do with your own hands', 'quiet-button own-hands', () =>
        this.#onOwnHands(entry.participant, !entry.ownHands),
      )
      ownHands.setAttribute('role', 'switch')
      ownHands.setAttribute('aria-checked', String(entry.ownHands))
      ownHands.title =
        'The chief does the work itself and uses the board only when you ask. It hears of a change when it is next at rest.'
      group.append(
        ownHands,
        history,
        button(
          'Switch chief',
          'quiet-button',
          () => this.#onSwitchChief(entry.participant),
          'Switch the chief to another harness or model',
        ),
        button(
          entry.meeting ? `Stop meeting (${(board.held ?? []).length})` : 'Start meeting',
          'quiet-button',
          () => this.#onMeeting(entry.participant, !entry.meeting),
        ),
      )
      return group
    }
    // A lead's: its own hands, its history, and its Edit, which changes or removes it.
    const leadTools = () => {
      const group = element('span', 'terminal-tools')
      const ownHands = button('Do with your own hands', 'quiet-button own-hands', () =>
        this.#onLeadOwnHands(entry.participant, !ownHandsOf(entry.participant)),
      )
      ownHands.setAttribute('role', 'switch')
      ownHands.setAttribute('aria-checked', String(ownHandsOf(participant)))
      ownHands.title = `${name} does the work itself and uses the board only when you ask. It hears of a change when it is next at rest.`
      group.append(
        ownHands,
        history,
        button(
          'Edit lead',
          'quiet-button',
          () => this.#onEditLead(entry.participant),
          // Says what Edit changes now: what it runs on is step 11d's, Remove step 10c's.
          `Edit ${name}: what it leads${LATER.leadSwitch ? ' and runs on' : ''}${LATER.removal ? ', or remove it' : ''}`,
        ),
      )
      return group
    }
    const lead = isLead(participant)
    const tools = isChief(participant)
      ? [this.#addLead(entry, board), chiefTools(), about(lane, board, now, this.#onTryAgain)]
      : lead
        ? [
            (() => {
              // What it leads, of any length: its first words here, the whole on its tip.
              const scope = element('span', 'terminal-scope', scopeOf(participant))
              scope.title = scopeOf(participant)
              return scope
            })(),
            leadTools(),
            // A seat's card with no window has no pane: its closed form says the rest.
            about(lane, board, now, this.#onTryAgain, { closed: entry.pane === undefined }),
          ]
        : [
            element('span', 'terminal-meta', participant.harness ?? ''),
            history,
            ...(participant.member === null
              ? []
              : [
                  iconButton(
                    ICONS.hide,
                    'Hide terminal',
                    () => this.#onHideTerminal(entry.participant),
                    `Hide ${name}'s terminal`,
                  ),
                ]),
          ]
    redraw(entry.head, [lamp(lane, now), element('span', 'terminal-name', name), ...tools])
    entry.card.setAttribute(
      'aria-label',
      lead ? `${name}'s terminal: ${scopeOf(participant)}` : `${name}'s terminal`,
    )
    entry.card.dataset.handle = participant.handle
    entry.card.dataset.role = participant.role
    // With leads, each seat is drawn in its colour and shares the dock's width with the others.
    const seat = hasLeads(board) && coordinates(participant)
    if (seat) entry.card.dataset.seat = String(hueOf(participant.handle, board))
    else delete entry.card.dataset.seat
  }

  /**
   * The chief's Add lead, beside its name, for a lead's seat is beside the chief's: the dialog
   * with everything a lead has. With three leads it makes none, and says why, on its tip and,
   * pressed, in the status line.
   */
  #addLead(entry, board, project = null) {
    const full = !roomForALead(board)
    const add = button(
      '',
      'quiet-button add-lead',
      () => {
        if (entry.room) this.#onAddLead(project ?? entry.participant)
        else this.#report(new Error(TOO_MANY_LEADS))
      },
      full ? `Add lead: ${TOO_MANY_LEADS}` : 'Add a lead: a coordinator that owns features',
    )
    add.title = full
      ? TOO_MANY_LEADS
      : 'A lead owns features: you talk to it in its own terminal, it gives tasks to the staff, and it lands each feature itself.'
    if (full) add.setAttribute('aria-disabled', 'true')
    // Its words give way to its sign on a narrow card, so the chief's head keeps its lines.
    add.append(icon(ADD_SEAT), element('span', 'add-lead-words', 'Add lead'))
    return add
  }

  /**
   * The emulator a message from the pane host is for. Its pane is the
   * message's id and generation, not the message itself, which a card made
   * for it would keep, bytes and all, for as long as its window lives.
   */
  #emulator({ id, generation }) {
    const pane = { id, generation }
    this.#card(pane)
    return this.#registry.get(pane)
  }
}
