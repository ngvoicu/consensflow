import { button, element, redraw } from '../dom.js'
import { HARNESS_NAMES, modelShown } from './board.js'
import {
  hueOf,
  leadLanes,
  leadName,
  MOST_LEADS,
  ownHandsOf,
  scopeOf,
  TOO_MANY_LEADS,
} from './leads.js'

/**
 * The Leads section of a project's settings (LEAD-02), one markup in New project and Project
 * settings (`#project-sections`): each lead with what it leads and runs on and whether it works
 * with its own hands, its Edit and its Remove, and Add lead; with three, Add lead makes none and
 * says why. Each lead is changed in the lead's own dialog, the one the chief's card opens.
 *
 * - In Project settings (`hooks.board` is given) the section shows the board's leads, and the
 *   dialog saves each change as it is made; Remove asks first (`hooks.remove`).
 * - In New project (no board yet) the section holds the project's first leads, a draft the
 *   project starts with, in the write that makes it (`values`); Remove takes one out of the
 *   draft, for nothing exists yet.
 */
export class LeadsSection {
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
   * `add(project)`, `edit(lead)` and `remove(lead)`. For New project: `draft({ lead, number,
   * save })`, the lead's dialog on the draft.
   */
  constructor(fieldset, hooks) {
    this.#list = fieldset.querySelector('.leads-list')
    this.#none = fieldset.querySelector('.leads-none')
    this.#hint = fieldset.querySelector('.leads-hint')
    this.#add = fieldset.querySelector('[name="lead-add"]')
    this.#hooks = hooks
    this.#add.addEventListener('click', () => void this.#adding())
    this.#draw()
  }

  /** Project settings: the leads of `board`, drawn again as the board changes. */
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

  #say(words) {
    this.#hint.textContent = words
    this.#hint.hidden = words === ''
  }

  #draw() {
    const items =
      this.#board === null
        ? this.#draft.map((lead, at) => this.#draftItem(lead, at))
        : leadLanes(this.#board).map((lane) => this.#boardItem(lane))
    redraw(this.#list, items)
    this.#list.hidden = items.length === 0
    this.#none.hidden = items.length > 0
    const full = this.#count >= MOST_LEADS
    if (full) this.#add.setAttribute('aria-disabled', 'true')
    else this.#add.removeAttribute('aria-disabled')
    this.#add.title = full ? TOO_MANY_LEADS : ''
    // The words stay only while they still hold: a lead removed makes room again.
    if (!full && this.#hint.textContent === TOO_MANY_LEADS) this.#say('')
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
        button('Edit', 'quiet-button', () => void this.#hooks.edit(participant), `Edit ${name}`),
        button('Remove', 'quiet-button', () => this.#hooks.remove(participant), `Remove ${name}`),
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
    said.append(
      element('span', 'lead-item-name', name),
      element('span', 'lead-item-scope', scope),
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
