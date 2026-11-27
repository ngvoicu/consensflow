import { element, redraw } from '../dom.js'
import { HARNESS_NAMES } from './board.js'
import { ChiefPicker, ModelLists, readEveryHarness } from './dialogs.js'
import {
  hueOf,
  leadName,
  ownHandsOf,
  removalOf,
  roomForALead,
  scopeOf,
  TOO_MANY_LEADS,
  tasksSaid,
} from './leads.js'
import { holdEnter } from './project-sections.js'

/** The words of a refusal, whatever it was thrown as. */
const wordsOf = (cause) => (cause instanceof Error ? cause.message : String(cause))

/** What a lead's pick says it runs on: "Claude Code · claude-opus-5-5 · high". */
export const runsSaid = ({ harness, model, effort }) =>
  [HARNESS_NAMES[harness] ?? harness, model, effort].filter(Boolean).join(' · ')

/**
 * The lead's dialog (LEAD-02): everything a lead has, in one dialog, to make one or to change
 * one. What it leads, in a few of the person's words; its harness, model and effort, from that
 * harness's own lists read as the dialog opens, as the chief's and the members' are; and
 * whether it works with its own hands.
 *
 * - **Add** (the chief's card, Project settings): `lead.add` makes the lead, and its terminal
 *   opens to the right of the chief's. A fourth is never asked for: the dialog says why.
 * - **Edit** (the lead's card, Project settings): what it leads and its own hands change under
 *   its open window (`lead.change`), and it is told at its next rest; another harness, model or
 *   effort starts it afresh (`lead.switch`), which the dialog says before Save, and its Save
 *   says so too. Remove is here, and asks first.
 * - **A new project's** (New project's Leads section): nothing is saved; the dialog hands the
 *   lead to the section's draft, which the project starts with.
 *
 * The dialog acts on the project it was opened for, whichever the page shows meanwhile.
 */
export class LeadDialog {
  #dialog
  #form
  #page
  #lists
  #picker
  #title
  #help
  #afresh
  #refusal
  #submit
  #remove
  /**
   * What the dialog is open for: `{ kind, project, lead, save }`. `kind` is `add`, `edit` or
   * `draft`; `lead` the lead edited (its participant, or a draft's entry), `save` a draft's.
   */
  #opened = null
  /** The pick the dialog opened on, for an edit: another is a fresh start. */
  #initial = null
  /** Whether a save is on its way: a second press waits for its answer. */
  #saving = false

  /**
   * `page.daemon` asks the daemon, `page.act` runs a change and redraws the page, `page.note`
   * tells the person what came of it, `page.board()` is the board shown, and
   * `page.onRemove(lead)` asks to remove a lead (the removal's own dialog).
   */
  constructor(dialog, page) {
    this.#dialog = dialog
    this.#form = dialog.querySelector('form')
    this.#page = page
    this.#title = dialog.querySelector('h2')
    this.#help = dialog.querySelector('[data-help="lead"]')
    this.#afresh = dialog.querySelector('.lead-afresh')
    this.#refusal = dialog.querySelector('.dialog-refusal')
    this.#submit = dialog.querySelector('[type="submit"]')
    this.#remove = this.#form.elements.leadRemove
    holdEnter(this.#form)
    this.#lists = new ModelLists(page.daemon)
    this.#picker = new ChiefPicker(this.#form, this.#lists, {
      fields: 'lead',
      who: { a: 'the lead', its: "the lead's" },
    })
    for (const name of ['leadHarness', 'leadModel', 'leadEffort']) {
      this.#form.elements[name].addEventListener('change', () => this.#sayAfresh())
    }
    this.#form.addEventListener('submit', (event) => {
      event.preventDefault()
      void this.#save()
    })
    this.#remove.addEventListener('click', () => {
      const { lead } = this.#opened ?? {}
      dialog.close()
      if (lead) page.onRemove(lead)
    })
    dialog.querySelector('[value="cancel"]').addEventListener('click', () => dialog.close())
  }

  /** Opens to make a lead in `project`: with three already, it says why there is no fourth. */
  async add(project) {
    const board = this.#page.board()
    if (board?.project.id === project && !roomForALead(board)) throw new Error(TOO_MANY_LEADS)
    await this.#open({ kind: 'add', project, lead: null })
  }

  /** Opens to change `lead`, a lead's participant, on what it runs on now. */
  async edit(lead) {
    await this.#open({ kind: 'edit', project: lead.projectId, lead })
  }

  /**
   * Opens for New project's draft: a new lead (`lead` null) or one of the draft's, numbered
   * `number`, which `save(values)` takes; nothing goes to the daemon.
   */
  async draft({ lead = null, number, save }) {
    await this.#open({ kind: 'draft', project: null, lead, number, save })
  }

  async #open(opened) {
    const { missing } = await this.#page.daemon('harnesses.missing')
    const { kind, lead } = opened
    const editing = lead !== null
    const name = kind === 'draft' ? `Lead ${opened.number}` : editing ? leadName(lead) : null
    this.#opened = opened
    this.#title.textContent = editing ? `Edit ${name}` : 'Add a lead'
    this.#help.textContent = editing
      ? `What ${name} leads and whether it works with its own hands change in its open window: it is told at its next rest.`
      : "A lead is a second chief for one part of the work. You talk to it in its own terminal, to the right of the chief's; it gives tasks to the same staff, and their results come back to it. The chief keeps the staff, the settings, the specs and the landings."
    this.#submit.textContent = editing ? 'Save' : kind === 'draft' ? 'Add' : 'Add lead'
    this.#remove.hidden = kind !== 'edit'
    if (kind === 'edit') this.#remove.setAttribute('aria-label', `Remove ${name}`)
    this.#say('')
    const form = this.#form
    form.elements.leadScope.value = editing ? (lead.scope ?? scopeOf(lead)) : ''
    form.elements.leadOwnHands.checked = editing
      ? (lead.ownHands ?? ownHandsOf(lead)) === true
      : false
    readEveryHarness(this.#lists, missing)
    this.#picker.fill(missing)
    this.#initial = null
    this.#sayAfresh()
    this.#dialog.showModal()
    form.elements.leadScope.focus()
    if (editing) {
      const runs = {
        harness: lead.harness,
        model: lead.ranOn ?? lead.model,
        effort: lead.effort ?? null,
      }
      await this.#picker.pick(runs)
      // What the dialog opened on is what the person compares a new pick with.
      if (this.#opened === opened) {
        this.#initial = this.#runs()
        this.#sayAfresh()
      }
    }
  }

  /** The harness, model and effort picked now. */
  #runs() {
    const { harness, model, effort = null } = this.#picker.values()
    return { harness, model, effort }
  }

  /** Whether an edit's pick differs from what the lead runs on: Save starts it afresh. */
  #afreshNow() {
    if (this.#opened?.kind !== 'edit' || this.#initial === null) return false
    const now = this.#runs()
    return ['harness', 'model', 'effort'].some((part) => now[part] !== this.#initial[part])
  }

  /** Before Save: another harness, model or effort starts the lead afresh, and Save says so. */
  #sayAfresh() {
    const afresh = this.#afreshNow()
    this.#afresh.hidden = !afresh
    if (this.#opened?.kind === 'edit') {
      this.#submit.textContent = afresh ? 'Save and start afresh' : 'Save'
    }
  }

  #say(words) {
    this.#refusal.textContent = words
    this.#refusal.hidden = words === ''
  }

  async #save() {
    if (this.#saving || this.#opened === null) return
    const opened = this.#opened
    const form = this.#form
    const scope = form.elements.leadScope.value.trim()
    if (scope === '') {
      this.#say('Say in a few words what it leads.')
      form.elements.leadScope.focus()
      return
    }
    if (!this.#picker.picked()) return
    const ownHands = form.elements.leadOwnHands.checked
    const picked = this.#picker.values()
    if (opened.kind === 'draft') {
      opened.save({ ...picked, scope, ownHands })
      this.#dialog.close()
      return
    }
    this.#saving = true
    this.#say('')
    let refused = null
    try {
      await this.#page.act(async () => {
        try {
          if (opened.kind === 'add') await this.#made(opened, picked, scope, ownHands)
          else await this.#changed(opened, picked, scope, ownHands)
          if (this.#opened === opened) this.#dialog.close()
        } catch (cause) {
          // A dialog the person left meanwhile has no one to say it to: the status line does.
          if (!this.#dialog.open || this.#opened !== opened) throw cause
          refused = wordsOf(cause)
        }
      })
    } finally {
      this.#saving = false
    }
    if (refused !== null) this.#say(refused)
  }

  /** A new lead, made: its terminal opens beside the chief's. */
  async #made({ project }, picked, scope, ownHands) {
    const answer = await this.#page.daemon('lead.add', { project, ...picked, scope, ownHands })
    const name = answer?.lead ? leadName(answer.lead) : 'The lead'
    this.#page.note(`${name} leads ${scope}: its terminal opens beside the chief's.`)
  }

  /**
   * A lead changed: what it leads and its own hands under its open window, which hears of them
   * at rest; another harness, model or effort starts it afresh. Each only where it changed.
   */
  async #changed({ project, lead }, picked, scope, ownHands) {
    const name = leadName(lead)
    const change = {}
    if (scope !== scopeOf(lead)) change.scope = scope
    if (ownHands !== ownHandsOf(lead)) change.ownHands = ownHands
    const afresh = this.#afreshNow()
    if (Object.keys(change).length > 0) {
      await this.#page.daemon('lead.change', { project, lead: lead.id, ...change })
    }
    if (afresh) await this.#page.daemon('lead.switch', { project, lead: lead.id, ...picked })
    if (afresh) {
      this.#page.note(
        `${name} starts afresh on ${runsSaid(picked)}: its tasks are still its own, and its first message says where they are.`,
      )
    } else if (Object.keys(change).length > 0) {
      this.#page.note(`${name} is told at its next rest.`)
    }
  }
}

/**
 * Removing a lead (LEAD-02, section 7), asked first: what becomes of it, from the board as it is
 * now, before the person confirms. Its tasks become the chief's; a feature it was handed fails,
 * and the chief hears; one it finished waits for the chief; its own steps are cancelled; what
 * waits for it goes to the chief; its window closes, and its conversation stays in History.
 * `lead.remove` does it all or nothing: a refusal is said here, and the dialog stays.
 */
export class RemoveLeadDialog {
  #dialog
  #title
  #about
  #what
  #refusal
  #confirm
  #page
  /** The lead the dialog asks about: its participant. */
  #lead = null
  #removing = false

  /** `page.daemon`, `page.act`, `page.note` and `page.board()`, as the lead's dialog has them. */
  constructor(dialog, page) {
    this.#dialog = dialog
    this.#page = page
    this.#title = dialog.querySelector('h2')
    this.#about = dialog.querySelector('.remove-lead-about')
    this.#what = dialog.querySelector('.remove-lead-what')
    this.#refusal = dialog.querySelector('.dialog-refusal')
    this.#confirm = dialog.querySelector('[name="remove"]')
    this.#confirm.addEventListener('click', () => void this.#remove())
  }

  /** Asks about removing `lead`, a lead's participant, as the board shows it now. */
  open(lead) {
    const board = this.#page.board()
    const name = leadName(lead)
    this.#lead = lead
    this.#title.textContent = `Remove ${name}?`
    this.#about.textContent = `${name} leads ${scopeOf(lead)}. Its tasks become the chief's.`
    this.#dialog.dataset.hue = String(hueOf(lead.handle, board) ?? '')
    this.#confirm.textContent = `Remove ${name}`
    redraw(
      this.#what,
      consequences(removalOf(lead, board)).map((line) => element('li', null, line)),
    )
    this.#say('')
    this.#dialog.showModal()
  }

  #say(words) {
    this.#refusal.textContent = words
    this.#refusal.hidden = words === ''
  }

  async #remove() {
    if (this.#removing || this.#lead === null) return
    const lead = this.#lead
    const name = leadName(lead)
    this.#removing = true
    let refused = null
    try {
      await this.#page.act(async () => {
        try {
          await this.#page.daemon('lead.remove', { project: lead.projectId, lead: lead.id })
          this.#page.note(`${name} is removed: its tasks are the chief's now.`)
          if (this.#lead === lead) this.#dialog.close()
        } catch (cause) {
          if (!this.#dialog.open || this.#lead !== lead) throw cause
          refused = wordsOf(cause)
        }
      })
    } finally {
      this.#removing = false
    }
    if (refused !== null) this.#say(refused)
  }
}

/** What a removal does, a line each, from what it sorted of the lead's tasks (`removalOf`). */
function consequences({ moved, failed, toDecide, cancelled }) {
  const one = (numbers, singular, plural) => (numbers.length === 1 ? singular : plural)
  return [
    moved.length > 0
      ? `${tasksSaid(moved)}, ${one(moved, 'which it gave the staff, becomes', 'which it gave the staff, become')} the chief's to decide. Whoever works on ${one(moved, 'it', 'them')} goes on.`
      : 'It has given the staff no task the chief would take over.',
    failed.length > 0
      ? `${tasksSaid(failed)}, ${one(failed, 'which the chief handed it, fails', 'which the chief handed it, fail')}, and the chief is told.`
      : null,
    toDecide.length > 0
      ? `${tasksSaid(toDecide)}, ${one(toDecide, 'which it finished, waits', 'which it finished, wait')} for the chief to accept ${one(toDecide, 'it', 'them')}.`
      : null,
    cancelled.length > 0
      ? `${one(cancelled, 'Its own step', 'Its own steps')} ${tasksSaid(cancelled)} ${one(cancelled, 'is', 'are')} cancelled.`
      : null,
    'What waits for it, results and questions among them, goes to the chief, with one note that sums it up.',
    'Its window closes. Its conversation stays in History.',
  ].filter(Boolean)
}
