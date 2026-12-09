import { HARNESS_NAMES } from './board.js'
import { ChiefPicker, ModelLists, readEveryHarness } from './dialogs.js'
import { LATER } from './lead-steps.js'
import { chiefLane, leadName, ownHandsOf, roomForALead, scopeOf, TOO_MANY_LEADS } from './leads.js'
import { holdEnter } from './project-sections.js'

/** The words of a refusal, whatever it was thrown as. */
export const wordsOf = (cause) => (cause instanceof Error ? cause.message : String(cause))

/** What a lead's pick says it runs on: "Claude Code · claude-opus-5-5 · high". */
export const runsSaid = ({ harness, model, effort }) =>
  [HARNESS_NAMES[harness] ?? harness, model, effort].filter(Boolean).join(' · ')

/**
 * What a lead is, said before one is made: with a chief, beside it; with none, what needs a
 * decision comes to the person; in New project, whichever the project will be.
 */
const LEAD_IS = {
  chief:
    "A lead owns features beside the chief. You talk to it in its own terminal; it gives tasks to the project's staff, their results come back to it, and it lands each feature on the project's branch itself. The chief reads its evidence and may send a feature back to it.",
  chiefless:
    "A lead owns features. You talk to it in its own terminal; it gives tasks to the project's staff, their results come back to it, and it lands each feature on the project's branch itself. This project has no chief: what needs a decision comes to you.",
  draft:
    "A lead owns features. You talk to it in its own terminal; it gives tasks to the project's staff, their results come back to it, and it lands each feature on the project's branch itself.",
}

/**
 * Where a lead's features are built (the feature's page, section 2), said before the lead is
 * made: a branch and a folder each, a git worktree of the project's repository outside its
 * folder. A project that can have none (`noCopyBecause`, as the daemon read it) says why.
 */
export function featuresSaid(noCopyBecause = null) {
  return noCopyBecause
    ? `Its features get no branch or folder of their own here: ${noCopyBecause}. It and its tasks work in the project's folder, and ConsensFlow lands nothing for it.`
    : "Each feature it takes on gets its own branch and its own folder: a git worktree of the project's repository, outside the project's folder. Its tasks are built there, and it lands the feature on the project's branch from there, after it has looked at what would land."
}

/**
 * The coordinator's dialog (LEAD-02): everything a lead has, in one dialog, to make one or to
 * change one. What it leads, in the person's own words of any length; its harness, model and
 * effort, from that harness's own lists read as the dialog opens, as the chief's and the
 * members' are; and whether it works with its own hands. Before a lead is made, it says that
 * each feature gets its own branch and folder.
 *
 * - **Add** (the chief's card, the empty chief's place, Project settings): `lead.add` makes the
 *   lead, and its terminal opens beside the chief's place. A fourth is never asked for.
 * - **Edit** (the lead's card, Project settings): what it leads and its own hands change under
 *   its open window (`lead.change`), and it is told at its next rest; another harness, model or
 *   effort switches it (`lead.switch`), which the dialog says before Save, and its Save says so
 *   too. With its window open, Switch chief's two controls go with it: whether it finishes its
 *   turn first and whether it is asked first where things stand. A lead with no turn to wait
 *   for (its project closed, its window closed, out of quota) is switched at once, and is
 *   offered neither. Remove is here (`page.onRemove`, the handover).
 * - **A new project's** (New project's Leads section): nothing is saved; the dialog hands the
 *   lead to the section's draft, which the project starts with.
 * - **A chief** (`chief`, a project of leads): the same pick and own hands, without what it
 *   leads; `chief.add` makes it, and it takes no work from the leads.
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
  #features
  #featuresWords
  #scope
  #ownHands
  #afresh
  /** Switch chief's two controls, for an edit's new pick: when it switches, and asked first. */
  #when
  #askFirst
  /** What it runs on: picked to make one; in an edit, only where a lead may be switched. */
  #pick
  #refusal
  #submit
  #remove
  /**
   * What the dialog is open for: `{ kind, project, lead, save }`. `kind` is `add`, `edit`,
   * `draft` or `chief`; `lead` the lead edited (its participant, or a draft's entry), `save` a
   * draft's.
   */
  #opened = null
  /** The pick the dialog opened on, for an edit: another is a switch. */
  #initial = null
  /** Whether a save is on its way: a second press waits for its answer. */
  #saving = false

  /**
   * `page.daemon` asks the daemon, `page.act` runs a change and redraws the page, `page.note`
   * tells the person what came of it, `page.board()` is the board shown, and
   * `page.onRemove(lead)` asks to remove a lead (the handover).
   */
  constructor(dialog, page) {
    this.#dialog = dialog
    this.#form = dialog.querySelector('form')
    this.#page = page
    this.#title = dialog.querySelector('h2')
    this.#help = dialog.querySelector('.lead-dialog-help')
    this.#features = dialog.querySelector('.lead-features')
    this.#featuresWords = dialog.querySelector('.lead-features-words')
    this.#scope = dialog.querySelector('.lead-scope')
    this.#pick = dialog.querySelector('.lead-pick')
    this.#ownHands = dialog.querySelector('.lead-own-hands')
    this.#afresh = dialog.querySelector('.lead-afresh')
    this.#when = dialog.querySelector('.lead-when')
    this.#askFirst = dialog.querySelector('.lead-note')
    this.#refusal = dialog.querySelector('.dialog-refusal')
    this.#submit = dialog.querySelector('[type="submit"]')
    this.#remove = this.#form.elements.leadRemove
    holdEnter(this.#form)
    this.#lists = new ModelLists(page.daemon)
    this.#picker = new ChiefPicker(this.#form, this.#lists, {
      fields: 'lead',
      who: { a: 'the lead', its: "the lead's" },
      switchHelp: false,
    })
    for (const name of ['leadHarness', 'leadModel', 'leadEffort']) {
      this.#form.elements[name].addEventListener('change', () => this.#saySwitch())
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

  /** Opens to add a chief to `project`, a project of leads (design section 2). */
  async chief(project) {
    await this.#open({ kind: 'newChief', project, lead: null })
  }

  /**
   * Opens for New project's draft: a new lead (`lead` null) or one of the draft's, numbered
   * `number`, which `save(values)` takes; nothing goes to the daemon.
   */
  async draft({ lead = null, number, save }) {
    await this.#open({ kind: 'draft', project: null, lead, number, save })
  }

  async #open(opened) {
    const { kind, lead } = opened
    // Where its features will be built, as git says it for this project (`copies.because`):
    // asked only to make a lead of a project that exists.
    const [{ missing }, { noCopyBecause = null }] = await Promise.all([
      this.#page.daemon('harnesses.missing'),
      kind === 'add'
        ? this.#page.daemon('copies.because', { project: opened.project })
        : Promise.resolve({}),
    ])
    const board = this.#page.board()
    // Asked for a project the person has gone on from while it read (another chosen, its board
    // loaded yet or not): it is not opened over the other project, where its Save would go to
    // the first.
    if (!this.#isShown(opened.project)) return
    const editing = lead !== null
    const chief = kind === 'newChief'
    const name = kind === 'draft' ? `Lead ${opened.number}` : editing ? leadName(lead) : null
    const shown = board?.project.id === opened.project ? board : null
    this.#opened = opened
    this.#title.textContent = chief ? 'Add a chief' : editing ? `Edit ${name}` : 'Add a lead'
    this.#help.textContent = chief
      ? "The chief keeps the whole picture: it reads every lead's evidence, may send a feature back with a defect, and takes what comes to you now for want of a chief. Adding it takes no work from the leads: their features, tasks and questions stay theirs."
      : editing
        ? `What ${name} leads and whether it works with its own hands change in its open window, which is told at its next rest.`
        : kind === 'draft'
          ? LEAD_IS.draft
          : chiefLane(shown) === null && shown !== null
            ? LEAD_IS.chiefless
            : LEAD_IS.chief
    // Before a lead is made: where each of its features will be built.
    this.#features.hidden = chief || kind === 'edit'
    this.#featuresWords.textContent = featuresSaid(noCopyBecause)
    this.#scope.hidden = chief
    this.#ownHands.textContent = chief
      ? 'Do with your own hands: the chief does the work itself and uses the board only when you ask'
      : 'Do with your own hands: it does the work itself and uses the board only when you ask'
    this.#picker.speakOf(
      chief ? { a: 'the chief', its: "the chief's" } : { a: 'the lead', its: "the lead's" },
    )
    this.#submit.textContent = editing
      ? 'Save'
      : kind === 'draft'
        ? 'Add'
        : chief
          ? 'Add chief'
          : 'Add lead'
    // Remove is the handover, step 10c's (`lead-steps.js`).
    this.#remove.hidden = kind !== 'edit' || !LATER.removal
    // Another harness, model or effort switches a lead, step 11d's (`lead-steps.js`): until then
    // an edit changes what it leads and its own hands alone.
    const picks = kind !== 'edit' || LATER.leadSwitch
    this.#pick.hidden = !picks
    this.#pick.disabled = !picks
    if (kind === 'edit') {
      this.#remove.textContent = `Remove ${name}`
      this.#remove.setAttribute('aria-label', `Remove ${name}`)
    }
    this.#say('')
    const form = this.#form
    form.elements.leadScope.value = editing ? (lead.scope ?? scopeOf(lead)) : ''
    form.elements.leadOwnHands.checked = editing
      ? (lead.ownHands ?? ownHandsOf(lead)) === true
      : false
    // Each switch starts from the gentle one, as Switch chief's: it finishes its turn, unasked.
    form.elements.leadWhen.value = 'turn'
    form.elements.leadNote.checked = false
    // Each harness's models are read only where there is a pick to make from them.
    if (picks) {
      readEveryHarness(this.#lists, missing)
      this.#picker.fill(missing)
    }
    this.#initial = null
    this.#saySwitch()
    this.#dialog.showModal()
    if (chief) form.elements.leadHarness.focus()
    else form.elements.leadScope.focus()
    if (editing && picks) {
      const runs = {
        harness: lead.harness,
        model: lead.ranOn ?? lead.model,
        effort: lead.effort ?? null,
      }
      await this.#picker.pick(runs)
      // What the dialog opened on is what the person compares a new pick with.
      if (this.#opened === opened) {
        this.#initial = this.#runs()
        this.#saySwitch()
      }
    }
  }

  /**
   * Whether `project` is the one the page has chosen and the board it shows, as Project
   * settings asks (`dialogs.js`): the choice changes before the new board is drawn. A draft
   * (no project yet) is New project's, always shown.
   */
  #isShown(project) {
    if (project === null) return true
    return this.#page.selected() === project && this.#page.board()?.project.id === project
  }

  /** The harness, model and effort picked now. */
  #runs() {
    const { harness, model, effort = null } = this.#picker.values()
    return { harness, model, effort }
  }

  /** Whether an edit's pick differs from what the lead runs on: Save switches it. */
  #switchingNow() {
    if (!LATER.leadSwitch || this.#opened?.kind !== 'edit' || this.#initial === null) return false
    const now = this.#runs()
    return ['harness', 'model', 'effort'].some((part) => now[part] !== this.#initial[part])
  }

  /**
   * Whether the lead edited has a turn to wait for, as the daemon decides a switch waits
   * (contract section 3.2.1): its project open, its window open, not out of quota. Read from
   * the board shown now.
   */
  #hasTurn() {
    const { kind, project, lead } = this.#opened ?? {}
    if (kind !== 'edit') return false
    const board = this.#page.board()
    if (board?.project.id !== project || board.project.state !== 'open') return false
    const lane = board.lanes.find((one) => one.participant.id === lead.id)
    if (!lane || lane.pane == null || lane.activity?.state === 'closed') return false
    const { outUntil = null } = lane.participant
    return outUntil === null || !(Date.parse(outUntil) > Date.now())
  }

  /**
   * Before Save: another harness, model or effort switches the lead, which is said, with
   * Switch chief's two controls where it has a turn to wait for; and Save says so.
   */
  #saySwitch() {
    const switching = this.#switchingNow()
    const controls = switching && this.#hasTurn()
    this.#afresh.hidden = !switching
    this.#when.hidden = !controls
    this.#when.disabled = !controls
    this.#askFirst.hidden = !controls
    if (this.#opened?.kind === 'edit') {
      this.#submit.textContent = switching ? 'Save and switch' : 'Save'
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
    const chief = opened.kind === 'newChief'
    const scope = form.elements.leadScope.value.trim()
    if (!chief && scope === '') {
      this.#say('Say what it leads, in your own words.')
      form.elements.leadScope.focus()
      return
    }
    const picks = opened.kind !== 'edit' || LATER.leadSwitch
    // An edit that keeps what the lead runs on needs no model picked: its own words and hands
    // are saved though its harness's list is refused, empty or lacks its model.
    const needsPick = opened.kind !== 'edit' || this.#switchingNow()
    if (picks && needsPick && !this.#picker.picked()) return
    const ownHands = form.elements.leadOwnHands.checked
    const picked = picks ? this.#picker.values() : null
    if (opened.kind === 'draft') {
      opened.save({ ...picked, scope, ownHands })
      this.#dialog.close()
      return
    }
    // Its project is no longer the one chosen and shown: nothing is sent, to it or to the
    // other, and the dialog goes; the person asks again where they are.
    if (!this.#isShown(opened.project)) {
      this.#dialog.close()
      return
    }
    this.#saving = true
    this.#say('')
    let refused = null
    try {
      await this.#page.act(async () => {
        try {
          if (chief) await this.#chiefMade(opened, picked, ownHands)
          else if (opened.kind === 'add') await this.#made(opened, picked, scope, ownHands)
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

  /** A new lead, made: its terminal opens beside the chief's place. */
  async #made({ project }, picked, scope, ownHands) {
    const answer = await this.#page.daemon('lead.add', { project, ...picked, scope, ownHands })
    const name = answer?.lead ? leadName(answer.lead) : 'The lead'
    this.#page.note(`${name} is made: its terminal opens beside the chief's place.`)
  }

  /** A chief, added to a project of leads: its terminal opens first in the row. */
  async #chiefMade({ project }, picked, ownHands) {
    await this.#page.daemon('chief.add', { project, ...picked, ownHands })
    this.#page.note(
      'The chief is added: its terminal opens first in the row, and the leads keep their work.',
    )
  }

  /**
   * A lead changed: what it leads and its own hands under its open window, which hears of them
   * at rest; another harness, model or effort switches it, now or after its turn and asked
   * first or not, as picked. Each only where it changed.
   */
  async #changed({ project, lead }, picked, scope, ownHands) {
    const name = leadName(lead)
    const change = {}
    if (scope !== scopeOf(lead)) change.scope = scope
    if (ownHands !== ownHandsOf(lead)) change.ownHands = ownHands
    const switching = this.#switchingNow()
    // Read before anything is sent: what the person saw is what is asked. With no turn to wait
    // for, the daemon switches at once whatever is sent, and the page says so.
    const waits = this.#hasTurn()
    const when = waits ? this.#form.elements.leadWhen.value : 'now'
    const note = waits && this.#form.elements.leadNote.checked
    if (Object.keys(change).length > 0) {
      await this.#page.daemon('lead.change', { project, lead: lead.id, ...change })
    }
    if (switching) {
      await this.#page.daemon('lead.switch', { project, lead: lead.id, ...picked, when, note })
      const runs = runsSaid(picked)
      this.#page.note(
        note
          ? `${name} writes down where things stand, then is switched to ${runs}.`
          : when === 'turn'
            ? `${name} is switched to ${runs} after its turn.`
            : `${name} is switched to ${runs}: its first message hands its work over.`,
      )
    } else if (change.ownHands !== undefined) {
      this.#page.note(`${name} is told at its next rest.`)
    } else if (change.scope !== undefined) {
      this.#page.note(`What ${name} leads is changed: it is told at its next rest.`)
    }
  }
}
