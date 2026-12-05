import { element, redraw } from '../dom.js'
import { wordsOf } from './lead-dialog.js'
import {
  coordinatorLanes,
  coordinatorName,
  hueOf,
  LAST_COORDINATOR,
  leadName,
  scopeOf,
  tasksUnder,
} from './leads.js'
import { isLead } from './seat.js'

/** "1 task", "3 tasks": how many of something. */
const counted = (count, one, many = `${one}s`) => `${count} ${count === 1 ? one : many}`

/** The longest part of what a lead leads a line here quotes: the rest is on its card. */
const SCOPE_SHOWN = 160

/** What a coordinator leads, cut to a line's length, or the chief's words. */
const aboutOf = (participant) => {
  if (!isLead(participant)) return 'The chief keeps the whole picture of this project.'
  const scope = scopeOf(participant)
  const cut = scope.length > SCOPE_SHOWN ? `${scope.slice(0, SCOPE_SHOWN).trimEnd()}…` : scope
  return `${leadName(participant)} leads ${cut}${/[.!?…]$/.test(cut) ? '' : '.'}`
}

/** A name as a sentence takes it: "the chief", "Lead 2". */
const named = (participant) => (isLead(participant) ? leadName(participant) : 'the chief')

/**
 * Removing a coordinator is a handover (LEAD-02, design section 7). Only the person removes one,
 * from the page: a lead, or the chief of a project that has a lead; the last coordinator stays.
 * One with nothing open leaves at once. One with open work leaves through this dialog, which
 * names who inherits each feature it owns (its tasks, its folder and its branch with it) and the
 * rest together (its tasks under no feature, its own steps, its questions and what waits to be
 * decided), each by default the chief where there is one, otherwise the oldest other lead, and
 * says that its own conversation stays private, readable in its History.
 *
 * `coordinator.leaving` reads what would be handed over; `coordinator.remove` does it all or
 * nothing, and a refusal is said here, with the dialog kept.
 */
export class HandoverDialog {
  #dialog
  #title
  #about
  #list
  #after
  #refusal
  #confirm
  #page
  /** The coordinator the dialog asks about: its participant. */
  #who = null
  #removing = false

  /** `page.daemon`, `page.act`, `page.note` and `page.board()`, as the lead's dialog has them. */
  constructor(dialog, page) {
    this.#dialog = dialog
    this.#page = page
    this.#title = dialog.querySelector('h2')
    this.#about = dialog.querySelector('.handover-about')
    this.#list = dialog.querySelector('.handover-list')
    this.#after = dialog.querySelector('.handover-after')
    this.#refusal = dialog.querySelector('.dialog-refusal')
    this.#confirm = dialog.querySelector('[name="remove"]')
    this.#confirm.addEventListener('click', () => void this.#remove())
  }

  /**
   * Removes `who`, a coordinator's participant, as the board shows it now: at once where it has
   * nothing open, else after the person has named who takes its work. The last coordinator is
   * never asked about: the page says why.
   */
  async remove(who) {
    const board = this.#page.board()
    const others = coordinatorLanes(board).filter((lane) => lane.participant.handle !== who.handle)
    if (others.length === 0) throw new Error(LAST_COORDINATOR)
    const leaving = await this.#page.daemon('coordinator.leaving', {
      project: who.projectId,
      who: who.id,
    })
    const open =
      (leaving.features ?? []).length +
      ['tasks', 'ownSteps', 'questions', 'toDecide'].reduce(
        (sum, part) => sum + (leaving[part] ?? 0),
        0,
      )
    if (open === 0) {
      await this.#page.act(async () => {
        await this.#page.daemon('coordinator.remove', { project: who.projectId, who: who.id })
        this.#page.note(
          `${coordinatorName(who)} is removed. It had nothing open; its conversation stays in its History.`,
        )
      })
      return
    }
    this.#open(who, leaving, board)
  }

  #open(who, leaving, board) {
    const name = coordinatorName(who)
    const inheritors = coordinatorLanes(board)
      .map((lane) => lane.participant)
      .filter((participant) => participant.handle !== who.handle)
    this.#who = who
    this.#title.textContent = isLead(who) ? `Remove ${name}?` : 'Remove the chief?'
    this.#about.textContent = `${aboutOf(who)} It has open work: say who takes each part of it. Nothing is discarded.`
    this.#dialog.dataset.hue = String(hueOf(who.handle, board) ?? '')
    this.#confirm.textContent = `Hand over and remove ${isLead(who) ? name : 'the chief'}`
    const lines = (leaving.features ?? []).map((feature) =>
      this.#line(
        `T-${feature.number}`,
        `T-${feature.number} · ${feature.title}`,
        featureTakes(feature, board),
        inheritors,
        leaving.default,
      ),
    )
    const rest = restSaid(leaving)
    if (rest !== null) {
      lines.push(this.#line('rest', 'The rest of its work', rest, inheritors, leaving.default))
    }
    redraw(this.#list, lines)
    const heir = inheritors.find((participant) => participant.handle === leaving.default)
    redraw(
      this.#after,
      [
        `Its window closes first, and what was on its way to it is settled.`,
        `Its own conversation stays private: you can read it in its History. Whoever takes its work gets what is on the board (each feature's brief, its decisions, its thread and its code), not the conversation.`,
        `Each who takes something is told once, by number: the features with their folders and branches, the tasks, the results to read and the questions to answer.`,
        heir === undefined ? null : `What reaches ${named(who)} later goes to ${named(heir)}.`,
      ]
        .filter(Boolean)
        .map((words) => element('li', null, words)),
    )
    this.#say('')
    this.#dialog.showModal()
  }

  /** One line of the handover: what it is, what goes with it, and who takes it. */
  #line(key, title, takes, inheritors, chosen) {
    const item = element('li', 'handover-line')
    item.dataset.key = key
    const said = element('div', 'handover-said')
    said.append(element('span', 'handover-title', title), element('span', 'handover-takes', takes))
    const label = element('label', 'handover-heir')
    label.append('Goes to')
    const select = element('select')
    select.name = `heir-${key}`
    select.setAttribute('aria-label', `Who takes ${key === 'rest' ? 'the rest of its work' : key}`)
    for (const participant of inheritors) {
      const option = new Option(coordinatorName(participant), participant.handle)
      select.append(option)
    }
    select.value = chosen
    label.append(select)
    item.append(said, label)
    return item
  }

  #say(words) {
    this.#refusal.textContent = words
    this.#refusal.hidden = words === ''
  }

  /** Who the person named for each line: `{ features: { 'T-9': 'lead-2' }, rest }`. */
  #handover() {
    const handover = {}
    for (const select of this.#list.querySelectorAll('select')) {
      const key = select.name.slice('heir-'.length)
      if (key === 'rest') handover.rest = select.value
      else {
        handover.features ??= {}
        handover.features[key] = select.value
      }
    }
    return handover
  }

  async #remove() {
    if (this.#removing || this.#who === null) return
    const who = this.#who
    const handover = this.#handover()
    this.#removing = true
    let refused = null
    try {
      await this.#page.act(async () => {
        try {
          await this.#page.daemon('coordinator.remove', {
            project: who.projectId,
            who: who.id,
            handover,
          })
          this.#page.note(handedSaid(who, handover, this.#page.board()))
          if (this.#who === who) this.#dialog.close()
        } catch (cause) {
          if (!this.#dialog.open || this.#who !== who) throw cause
          refused = wordsOf(cause)
        }
      })
    } finally {
      this.#removing = false
    }
    if (refused !== null) this.#say(refused)
  }
}

/** What goes with a feature to whoever takes it: its tasks, its branch and its folder. */
function featureTakes(feature, board) {
  const under = tasksUnder(feature.number, board).length
  const branch = feature.feature?.copy?.branch
  return [
    under === 0 ? 'no task under it' : `${counted(under, 'task')} under it`,
    branch ? `its branch ${branch} and its folder` : 'no branch of its own',
  ].join(' · ')
}

/** The rest of a coordinator's work in a line, or null where it has none. */
function restSaid({ tasks = 0, ownSteps = 0, questions = 0, toDecide = 0 }) {
  const parts = [
    tasks === 0 ? null : `${counted(tasks, 'task')} it gave the staff`,
    ownSteps === 0 ? null : counted(ownSteps, 'own step'),
    questions === 0 ? null : `${counted(questions, 'question')} to answer`,
    toDecide === 0 ? null : `${counted(toDecide, 'result')} to decide`,
  ].filter(Boolean)
  return parts.length === 0 ? null : parts.join(' · ')
}

/** What the status line says once the removal is done: where each part went. */
function handedSaid(who, { features = {}, rest }, board) {
  const nameOf = (handle) => {
    const lane = coordinatorLanes(board).find((each) => each.participant.handle === handle)
    return lane ? named(lane.participant) : `@${handle}`
  }
  const parts = [
    ...Object.entries(features).map(([task, heir]) => `${task} is ${nameOf(heir)}'s now`),
    rest === undefined ? null : `the rest is ${nameOf(rest)}'s`,
  ].filter(Boolean)
  return `${coordinatorName(who)} is removed: ${parts.join(', ')}.`
}
