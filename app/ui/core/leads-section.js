import { button, element, redraw } from '../dom.js'
import { HARNESS_NAMES, modelShown } from './board.js'
import {
  CHIEF_HUE,
  chiefLane,
  coordinatorLanes,
  hueOf,
  LAST_COORDINATOR,
  leadLanes,
  leadName,
  MOST_LEADS,
  ownHandsOf,
  scopeOf,
  TOO_MANY_LEADS,
} from './leads.js'

/** "a chief and 2 leads": a project's setup, as the section heads it. */
function setupSaid(chief, leads) {
  const many = leads === 1 ? '1 lead' : `${leads} leads`
  if (leads === 0) return 'This project has a chief alone: the chief leads all the work.'
  return chief
    ? `This project has a chief and ${many}: each lead leads one part of the work, and the chief checks their work.`
    : `This project has ${many} and no chief: what needs a decision comes to you.`
}

/**
 * The Leads section of a project's settings (LEAD-02), one markup in New project and Project
 * settings (`#project-sections`): each lead with what it leads and runs on and whether it works
 * with its own hands, its Edit and its Remove, and Add lead; with three, Add lead makes none and
 * says why. Each lead is changed in the lead's own dialog, the one the chief's card opens.
 *
 * - In Project settings (`hooks.board` is given) the section shows the project's setup (a chief,
 *   leads, or both) and its coordinators: the chief, where the project has a lead, with its
 *   Remove; Add chief where it has none; each lead. A removal is the handover (`hooks.remove`);
 *   the last coordinator's Remove says why it stays.
 * - In New project (no board yet) the section holds the project's first leads, a draft the
 *   project starts with, in the write that makes it (`values`); it shows only where the setup
 *   picked has leads (`setup`). Remove takes one out of the draft, for nothing exists yet.
 */
export class LeadsSection {
  #fieldset
  #setup
  #list
  #none
  #hint
  #add
  #hooks
  /** The board shown, for Project settings; null in New project. */
  #board = null
  /** New project's draft: `{ harness, model, effort, read, scope, ownHands }`, in order. */
  #draft = []

  /**
   * `hooks` for Project settings: `board()` the board of the project the dialog is for,
   * `add(project)`, `edit(lead)`, `remove(who)` and `chief(project)`. For New project:
   * `draft({ lead, number, save })`, the lead's dialog on the draft, and `changed()`, told each
   * time the draft changes.
   */
  constructor(fieldset, hooks) {
    this.#fieldset = fieldset
    this.#setup = fieldset.querySelector('.leads-setup')
    this.#list = fieldset.querySelector('.leads-list')
    this.#none = fieldset.querySelector('.leads-none')
    this.#hint = fieldset.querySelector('.leads-hint')
    this.#add = fieldset.querySelector('[name="lead-add"]')
    this.#hooks = hooks
    this.#add.addEventListener('click', () => void this.#adding())
    this.#draw()
  }

  /** Project settings: the coordinators of `board`, drawn again as the board changes. */
  show(board) {
    this.#board = board
    this.#draw()
  }

  /** New project: no lead yet. */
  reset() {
    this.#draft = []
    this.#say('')
    this.#draw()
  }

  /** New project: the section shows where the setup picked has leads (`leads` or `both`). */
  setup(kind) {
    this.#fieldset.hidden = kind === 'solo'
    if (kind === 'solo') this.#say('')
  }

  /** The leads a new project starts with, as `project.open` takes them; none, an empty list. */
  values() {
    return this.#draft.map((lead) => ({ ...lead }))
  }

  /** How many leads there are: the board's, or the draft's. */
  get #count() {
    return this.#board === null ? this.#draft.length : leadLanes(this.#board).length
  }

  async #adding() {
    if (this.#count >= MOST_LEADS) {
      this.#say(TOO_MANY_LEADS)
      return
    }
    this.#say('')
    try {
      if (this.#board !== null) await this.#hooks.add(this.#board.project.id)
      else {
        await this.#hooks.draft({
          number: this.#draft.length + 1,
          save: (lead) => {
            this.#draft.push(lead)
            this.#draw()
          },
        })
      }
    } catch (cause) {
      this.#say(cause instanceof Error ? cause.message : String(cause))
    }
  }

  async #editing(at) {
    this.#say('')
    try {
      await this.#hooks.draft({
        lead: this.#draft[at],
        number: at + 1,
        save: (lead) => {
          this.#draft[at] = lead
          this.#draw()
        },
      })
    } catch (cause) {
      this.#say(cause instanceof Error ? cause.message : String(cause))
    }
  }

  /** A hook's work, its refusal said under the list. */
  async #run(work) {
    this.#say('')
    try {
      await work()
    } catch (cause) {
      this.#say(cause instanceof Error ? cause.message : String(cause))
    }
  }

  #say(words) {
    this.#hint.textContent = words
    this.#hint.hidden = words === ''
  }

  #draw() {
    const board = this.#board
    // New project redraws what follows from its draft (the harnesses Computer use is shown for).
    if (board === null) this.#hooks.changed?.()
    const items =
      board === null
        ? this.#draft.map((lead, at) => this.#draftItem(lead, at))
        : [...this.#chiefItems(board), ...leadLanes(board).map((lane) => this.#boardItem(lane))]
    redraw(this.#list, items)
    this.#list.hidden = items.length === 0
    this.#none.hidden = items.length > 0
    if (this.#setup !== null) {
      this.#setup.textContent =
        board === null ? '' : setupSaid(chiefLane(board) !== null, leadLanes(board).length)
    }
    const full = this.#count >= MOST_LEADS
    if (full) this.#add.setAttribute('aria-disabled', 'true')
    else this.#add.removeAttribute('aria-disabled')
    this.#add.title = full ? TOO_MANY_LEADS : ''
    // The words stay only while they still hold: a lead removed makes room again.
    if (!full && this.#hint.textContent === TOO_MANY_LEADS) this.#say('')
  }

  /**
   * The chief's line, where the project has a lead: the chief with its Remove (the handover); or,
   * with no chief, the empty place with Add chief. A chief alone has no line: the section is
   * then as it was, "No lead".
   */
  #chiefItems(board) {
    const chief = chiefLane(board)
    if (leadLanes(board).length === 0) return []
    if (chief === null) {
      const item = this.#item('No chief', CHIEF_HUE, 'What needs a decision comes to you.', [
        'a chief added takes no work from the leads',
      ])
      item.dataset.handle = 'no-chief'
      item.dataset.empty = 'true'
      item.append(
        tools(
          button(
            'Add chief',
            'quiet-button',
            () => void this.#run(() => this.#hooks.chief(board.project.id)),
            'Add a chief to this project',
          ),
        ),
      )
      return [item]
    }
    const { participant } = chief
    const item = this.#item(
      'Chief',
      CHIEF_HUE,
      "Keeps the whole picture and checks the leads' work.",
      [
        HARNESS_NAMES[participant.harness] ?? participant.harness,
        participant.ranOn ?? modelShown(participant),
        participant.effort,
      ],
    )
    item.dataset.handle = participant.handle
    item.append(tools(this.#removeButton(participant, 'Remove the chief', board)))
    return [item]
  }

  /** A coordinator's Remove: the handover; the last coordinator's says why it stays. */
  #removeButton(participant, label, board) {
    const last = coordinatorLanes(board).length <= 1
    const remove = button(
      'Remove',
      'quiet-button',
      () => {
        if (last) this.#say(LAST_COORDINATOR)
        else void this.#run(() => this.#hooks.remove(participant))
      },
      label,
    )
    if (last) {
      remove.setAttribute('aria-disabled', 'true')
      remove.title = LAST_COORDINATOR
    }
    return remove
  }

  /** A lead of the board: its name in its colour, what it leads and runs on, Edit and Remove. */
  #boardItem({ participant, pane }) {
    const name = leadName(participant)
    const item = this.#item(name, hueOf(participant.handle, this.#board), scopeOf(participant), [
      HARNESS_NAMES[participant.harness] ?? participant.harness,
      participant.ranOn ?? modelShown(participant),
      participant.effort,
      ownHandsOf(participant) ? 'its own hands' : null,
      pane === null ? 'window closed' : null,
    ])
    item.dataset.handle = participant.handle
    item.append(
      tools(
        button(
          'Edit',
          'quiet-button',
          () => void this.#run(() => this.#hooks.edit(participant)),
          `Edit ${name}`,
        ),
        this.#removeButton(participant, `Remove ${name}`, this.#board),
      ),
    )
    return item
  }

  /** A lead of New project's draft, numbered as it will be: the first is Lead 1. */
  #draftItem(lead, at) {
    const name = `Lead ${at + 1}`
    const item = this.#item(name, at + 1, lead.scope, [
      HARNESS_NAMES[lead.harness] ?? lead.harness,
      lead.model,
      lead.effort,
      lead.ownHands ? 'its own hands' : null,
    ])
    item.append(
      tools(
        button('Edit', 'quiet-button', () => void this.#editing(at), `Edit ${name}`),
        button(
          'Remove',
          'quiet-button',
          () => {
            this.#draft.splice(at, 1)
            this.#draw()
          },
          `Remove ${name}`,
        ),
      ),
    )
    return item
  }

  #item(name, hue, scope, runs) {
    const item = element('li', 'lead-item')
    item.dataset.hue = String(hue)
    item.dataset.key = name
    const said = element('div', 'lead-item-said')
    const words = element('span', 'lead-item-scope', scope)
    words.title = scope
    said.append(
      element('span', 'lead-item-name', name),
      words,
      element('span', 'lead-item-runs', runs.filter(Boolean).join(' · ')),
    )
    item.append(said)
    return item
  }
}

const tools = (...buttons) => {
  const group = element('span', 'lead-item-tools')
  group.append(...buttons)
  return group
}
