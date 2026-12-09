import { button, element, icon, redraw } from '../dom.js'
import { stateLabel } from './board.js'
import { commitShown } from './leads.js'
import { holdEnter } from './project-sections.js'

/**
 * The copies of a project's code (leads step 24, `[LEAD-38]`; copy-per-task's CPT-11): each a
 * folder and a branch of its own that a task or a feature worked in, kept on disk until the
 * person removes it, and the build folders a cancel frees in one.
 *
 * - **The section**, last in Project settings, is put in only where the project has a copy
 *   (`copies.list` counts one) or names a build folder: a project that never had a copy has no
 *   such section, and its settings are as they always were. A row says what the ledger knows of
 *   a copy (`copies.list`, no git); git is read for one copy alone, when the person opens its
 *   row (`copy.look`), never for every row.
 * - **Remove** asks first, in a dialog of its own that reads the copy again as it opens, so what
 *   it says goes is what is there then: the folder, the carried files, what git ignores (a folder
 *   as one line) and what an index flag hides; and that the branch stays, with the commits only
 *   it holds. There is no force: what git will not remove unforced, ConsensFlow does not.
 * - **The note of a deleted project** names the folders and branches it leaves on disk.
 *
 * Everything a copy, git or the daemon says is drawn as text, never markup: a path or a branch
 * holds whatever its maker typed.
 */

/** `count` and its noun, one or many: "1 file", "1,204 files". */
export const plural = (count, noun, many = `${noun}s`) =>
  `${Number(count).toLocaleString('en')} ${count === 1 ? noun : many}`

/** What a copy's mark says it is in the middle of (`busy`). */
const BUSY = {
  accept: 'being accepted',
  land: 'being landed',
  remove: 'being removed',
}

/** Why Remove is off for a marked copy, in the words the daemon would refuse it with. */
const BUSY_WHY = {
  accept: 'An accept is bringing work in or out of it: try again once it ends.',
  land: 'It is being landed: try again once the landing ends.',
  remove: 'It is being removed.',
}

const CHEVRON = ['m9 6 6 6-6 6']

/** A copy as its row and the dialogs name it: its task's. */
const copyName = (copy) => `T-${copy.task}'s copy`

/** How long ago `iso` was, in a few words. */
function ago(iso, now = Date.now()) {
  const minutes = Math.max(0, Math.round((now - Date.parse(iso)) / 60_000))
  if (!Number.isFinite(minutes)) return ''
  if (minutes < 1) return 'just now'
  if (minutes < 60) return `${minutes} min ago`
  const hours = Math.round(minutes / 60)
  if (hours < 48) return `${hours} h ago`
  return `${Math.round(hours / 24)} days ago`
}

/**
 * A list of paths, `{ count, first }`, as the daemon names them (the first 100 at most, in git's
 * order): each a line, and how many more there are.
 */
function pathLines(paths, className = 'copy-paths') {
  const list = element('ul', className)
  for (const path of paths?.first ?? []) list.append(element('li', null, path))
  const more = (paths?.count ?? 0) - (paths?.first?.length ?? 0)
  if (more > 0) list.append(element('li', 'copy-paths-more', `and ${plural(more, 'more')}`))
  return list
}

/** The words of a refusal: the daemon's, as the page was given them. */
const wordsOf = (refused) => (refused instanceof Error ? refused.message : String(refused))

/**
 * What a Remove answered, in words for the status line: removed, gone already, or removed with
 * something left in the folder.
 */
function outcomeWords(copy, answer) {
  const name = copyName(copy)
  const branch = answer.copy?.branch ?? copy.branch
  if (answer.left) {
    return `${name} is removed from git, but its folder still holds ${leftCount(answer.left)}: delete ${answer.left.count === 1 ? 'it' : 'them'} by hand.`
  }
  if (answer.gone) {
    return `${name} was gone already: it is marked removed, and nothing was deleted. Its branch ${branch} stays.`
  }
  return `${name} is removed. Its branch ${branch} stays in the repository.`
}

/** How much a removal left in the folder: "3 things", "10,000 or more things". */
const leftCount = (left) =>
  left.more
    ? `${Number(left.count).toLocaleString('en')} or more files and folders`
    : plural(left.count, 'file or folder', 'files and folders')

/**
 * What came of a Remove, drawn: removed, gone already, removed with what is left in the folder
 * (its paths, the programs that hold them, and that it is deleted by hand), or refused in the
 * daemon's words. `folder` is where it was.
 */
function outcomeBlock(copy, outcome) {
  const block = element('div', 'copy-outcome')
  if (outcome.refused !== undefined) {
    block.dataset.tone = 'refused'
    const words = element('p', 'copy-outcome-words', outcome.refused)
    words.setAttribute('role', 'alert')
    block.append(
      words,
      element(
        'p',
        'copy-outcome-after',
        'The list of copies was read again, so it says what is on disk now.',
      ),
    )
    return block
  }
  const { answer } = outcome
  block.dataset.tone = answer.left ? 'left' : 'removed'
  block.append(element('p', 'copy-outcome-words', outcomeWords(copy, answer)))
  if (answer.left) {
    const left = answer.left
    const where = element('p', 'copy-outcome-after')
    where.append('Left in ', element('code', 'copy-code', copy.folder), ':')
    block.append(where, pathLines({ count: left.count, first: left.first }, 'copy-paths copy-left'))
    if (left.more) {
      block.append(
        element('p', 'copy-outcome-after', 'There may be more: the count stopped at 10,000.'),
      )
    }
    if ((left.holders ?? []).length > 0) {
      block.append(
        element(
          'p',
          'copy-outcome-after copy-holders',
          `Held open by ${left.holders.length === 1 ? 'the program with process id' : 'the programs with process ids'} ${left.holders.join(', ')}: close ${left.holders.length === 1 ? 'it' : 'them'} first.`,
        ),
      )
    }
  }
  return block
}

/**
 * The copies section of one project's settings, put in the dialog only where it has something
 * to say. `page` is what it acts through: `daemon`, `act` (a change, and the page drawn again),
 * `note`, `report`, and `project()`, the project the dialog is open for, none while it is shut.
 * `remove` is the Remove dialog. `mount(section)` puts the section in its place, the last of the
 * dialog's.
 */
export class KeptCopies {
  #page
  #remove
  #mount
  #template
  /** The section while it is in the dialog, else null. */
  #section = null
  #count
  #refusal
  #outcomeShown
  #list
  #more
  #folders
  #foldersHint
  #foldersSaved
  #foldersSave
  /** The project the section shows, and the opening it is of: an answer of an earlier one is dropped. */
  #project = null
  #generation = 0
  /** The copies read, in the ledger's order (oldest first), how many in all, and where the next page begins. */
  #copies = []
  #total = 0
  #next = null
  /** A read of the list on its way: `start` (the whole list) or `more` (its next page). */
  #reading = null
  /** A read of the whole list asked while another was on its way. */
  #again = false
  /** The list's refusal, in the daemon's words, or null. */
  #refused = null
  /** The rows open, by copy id, and each one's look: `{ state: 'reading' | 'read' | 'refused', look, words }`. */
  #opened = new Set()
  #looks = new Map()
  /** The copies whose Remove is on its way, by id. */
  #removing = new Set()
  /** What the last Remove came to, said at the section's top: `{ copy, outcome }`. */
  #outcome = null
  /** The build folders as the project keeps them, and a save on its way. */
  #kept = []
  #saving = false

  constructor(template, page, remove, mount) {
    this.#template = template
    this.#page = page
    this.#remove = remove
    this.#mount = mount
  }

  /**
   * The project's copies, read for the dialog about to open: `{ copies, total, next }`, or
   * `{ refused }` with the daemon's words. Never throws: a list that cannot be read keeps no
   * dialog shut.
   */
  async read(project) {
    try {
      const {
        copies = [],
        total = 0,
        next = null,
      } = await this.#page.daemon('copies.list', {
        project,
      })
      return { copies, total, next }
    } catch (refused) {
      return { refused: wordsOf(refused) }
    }
  }

  /**
   * The section for `project` (its view) as the dialog opens, from what `read` answered: put in
   * where a copy is counted or a build folder named, else taken out. Every row starts shut, and
   * nothing of the last opening is kept.
   */
  show(project, read) {
    this.#generation += 1
    this.#project = project.id
    this.#opened.clear()
    this.#looks.clear()
    this.#removing.clear()
    this.#outcome = null
    this.#reading = null
    this.#again = false
    this.#saving = false
    this.#kept = project.copies?.buildFolders ?? []
    this.#refused = read.refused ?? null
    this.#copies = read.copies ?? []
    this.#total = read.total ?? 0
    this.#next = read.next ?? null
    const shown =
      this.#total > 0 || this.#kept.length > 0 || (this.#refused !== null && project.copies != null)
    if (!shown) {
      this.#section?.remove()
      return
    }
    this.#put()
    this.#folders.value = this.#kept.join('\n')
    this.#sayFolders(null)
    this.#foldersSaved.textContent = ''
    this.#draw()
  }

  /** The section built once, from its template, and put in the dialog. */
  #put() {
    if (this.#section === null) {
      const section = this.#template.content.firstElementChild.cloneNode(true)
      this.#section = section
      this.#count = section.querySelector('.copies-count')
      this.#refusal = section.querySelector('.copies-refusal')
      this.#outcomeShown = section.querySelector('.copies-outcome')
      this.#list = section.querySelector('.copies-list')
      this.#more = section.querySelector('.copies-more')
      this.#folders = section.querySelector('[name="build-folders"]')
      this.#foldersHint = section.querySelector('.build-folders-hint')
      this.#foldersSaved = section.querySelector('.build-folders-saved')
      this.#foldersSave = section.querySelector('[name="build-folders-save"]')
      section
        .querySelector('[name="copies-read"]')
        .addEventListener('click', () => void this.#readAgain())
      this.#more.querySelector('button').addEventListener('click', () => void this.#readMore())
      this.#foldersSave.addEventListener('click', () => void this.#saveFolders())
      this.#folders.addEventListener('input', () => {
        this.#foldersSaved.textContent = ''
      })
      holdEnter(section)
    }
    if (!this.#section.isConnected) this.#mount(this.#section)
  }

  /** Whether an answer for opening `generation` still has its section to say it in. */
  #current(generation) {
    return (
      generation === this.#generation &&
      this.#section?.isConnected === true &&
      this.#page.project() === this.#project
    )
  }

  /**
   * The list read again from its start: after a Remove, or when the person asks. One asked while
   * a read is on its way is made once that one is answered.
   */
  async #readAgain() {
    if (this.#section === null) return
    if (this.#reading !== null) {
      this.#again = true
      return
    }
    const generation = this.#generation
    const project = this.#project
    this.#reading = 'start'
    this.#draw()
    const read = await this.read(project)
    if (!this.#current(generation)) return
    this.#reading = null
    this.#refused = read.refused ?? null
    if (read.refused === undefined) {
      this.#copies = read.copies
      this.#total = read.total
      this.#next = read.next
      // What was open is shut: its look was of the list before.
      this.#opened.clear()
      this.#looks.clear()
    }
    this.#draw()
    this.#readAsked()
  }

  /** A read of the whole list asked while another read was on its way, made now. */
  #readAsked() {
    if (!this.#again) return
    this.#again = false
    void this.#readAgain()
  }

  /** The list's next page, after the last copy shown: the page sends back the `next` it was given. */
  async #readMore() {
    if (this.#next === null || this.#reading !== null) return
    const generation = this.#generation
    this.#reading = 'more'
    this.#draw()
    let answer
    try {
      answer = await this.#page.daemon('copies.list', { project: this.#project, after: this.#next })
    } catch (refused) {
      if (!this.#current(generation)) return
      this.#reading = null
      this.#refused = wordsOf(refused)
      this.#draw()
      this.#readAsked()
      return
    }
    if (!this.#current(generation)) return
    this.#reading = null
    this.#refused = null
    const seen = new Set(this.#copies.map((copy) => copy.id))
    this.#copies.push(...(answer.copies ?? []).filter((copy) => !seen.has(copy.id)))
    this.#total = answer.total ?? this.#total
    this.#next = answer.next ?? null
    this.#draw()
    this.#readAsked()
  }

  /** A row opened or shut: opened, its copy is read with git (`copy.look`), that one alone. */
  #toggle(copy) {
    if (this.#opened.has(copy.id)) {
      this.#opened.delete(copy.id)
      this.#draw()
      return
    }
    this.#opened.add(copy.id)
    void this.#look(copy)
  }

  async #look(copy) {
    const generation = this.#generation
    const asked = { state: 'reading' }
    this.#looks.set(copy.id, asked)
    this.#draw()
    let look
    try {
      ;({ look } = await this.#page.daemon('copy.look', { project: this.#project, copy: copy.id }))
    } catch (refused) {
      if (!this.#current(generation) || this.#looks.get(copy.id) !== asked) return
      this.#looks.set(copy.id, { state: 'refused', words: wordsOf(refused) })
      this.#draw()
      return
    }
    if (!this.#current(generation) || this.#looks.get(copy.id) !== asked) return
    this.#looks.set(copy.id, { state: 'read', look })
    this.#draw()
  }

  /** Remove asked for a copy: its dialog, which reads it again before anything can go. */
  #askRemove(copy) {
    const generation = this.#generation
    const project = this.#project
    this.#remove.open(project, copy, {
      started: () => {
        if (!this.#current(generation)) return
        this.#removing.add(copy.id)
        this.#draw()
      },
      done: (outcome) => {
        this.#removing.delete(copy.id)
        if (!this.#current(generation)) return
        this.#outcome = { copy, outcome }
        void this.#readAgain()
      },
    })
  }

  /** The build folders saved, all at once, as the person wrote them, one a line. */
  async #saveFolders() {
    if (this.#saving || this.#section === null) return
    const generation = this.#generation
    const project = this.#project
    const folders = this.#folders.value
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line !== '')
    this.#saving = true
    this.#sayFolders(null)
    this.#foldersSaved.textContent = ''
    this.#drawFolders()
    await this.#page.act(async () => {
      try {
        const { project: view } = await this.#page.daemon('project.build_folders', {
          project,
          folders,
        })
        const kept = view?.copies?.buildFolders ?? folders
        if (this.#current(generation)) {
          this.#kept = kept
          this.#folders.value = kept.join('\n')
          this.#foldersSaved.textContent = 'Saved'
        }
        this.#page.note(
          kept.length === 0
            ? 'No build folders: a cancel frees none.'
            : `Build folders saved: ${kept.join(', ')}.`,
        )
      } catch (refused) {
        if (this.#current(generation)) this.#sayFolders(wordsOf(refused))
        throw refused
      }
    })
    if (generation !== this.#generation) return
    this.#saving = false
    this.#drawFolders()
  }

  #sayFolders(words) {
    this.#foldersHint.hidden = words === null
    this.#foldersHint.textContent = words ?? ''
    this.#folders.setAttribute('aria-invalid', String(words !== null))
  }

  #drawFolders() {
    this.#foldersSave.disabled = this.#saving
    this.#foldersSave.textContent = this.#saving ? 'Saving…' : 'Save build folders'
  }

  /** The section drawn from what it holds now, in place: a row the keyboard is on keeps it. */
  #draw() {
    if (this.#section === null) return
    const shown = this.#copies.length
    this.#count.textContent =
      this.#reading === 'start'
        ? 'Reading the copies…'
        : this.#total === 0
          ? 'No copy on disk now.'
          : `${plural(this.#total, 'copy', 'copies')} on disk`
    this.#section.dataset.reading = String(this.#reading !== null)
    this.#refusal.hidden = this.#refused === null
    this.#refusal.textContent =
      this.#refused === null ? '' : `The copies could not be read: ${this.#refused}`
    this.#outcomeShown.hidden = this.#outcome === null
    redraw(
      this.#outcomeShown,
      this.#outcome === null ? [] : [outcomeBlock(this.#outcome.copy, this.#outcome.outcome)],
    )
    redraw(
      this.#list,
      this.#copies.map((copy) => this.#row(copy)),
    )
    this.#list.hidden = shown === 0
    this.#more.hidden = this.#next === null
    const more = this.#more.querySelector('button')
    more.disabled = this.#reading !== null
    more.textContent =
      this.#reading === 'more'
        ? 'Reading…'
        : `Show more copies (${shown.toLocaleString('en')} of ${this.#total.toLocaleString('en')} shown)`
    this.#drawFolders()
  }

  /** Why Remove is off for `copy` now, or null where it may be asked. */
  #removeOff(copy) {
    if (this.#removing.has(copy.id)) return 'It is being removed.'
    const asked = this.#looks.get(copy.id)
    const look = asked?.state === 'read' ? asked.look : null
    const busy = look?.copy?.busy ?? copy.busy
    if (busy) return BUSY_WHY[busy] ?? `It is ${busy}.`
    if (look?.copy?.removedAt) return 'It was removed already.'
    if (look && !look.removable) return look.because?.[0]?.words ?? 'Remove is off now.'
    return null
  }

  /**
   * A copy's row: its task and title, whether it is a feature's own or brought into one, its
   * marks, its branch and folder; Remove; and, opened, what git says of it.
   */
  #row(copy) {
    const open = this.#opened.has(copy.id)
    const item = element('li', 'copy-item')
    item.dataset.key = `copy-${copy.id}`
    item.dataset.copy = String(copy.id)
    item.dataset.state = copy.state ?? 'gone'
    if (open) item.dataset.open = 'true'
    const head = element('div', 'copy-row')
    const toggle = button('', 'copy-open', () => this.#toggle(copy))
    toggle.setAttribute('aria-expanded', String(open))
    const said = element('span', 'copy-said')
    const first = element('span', 'copy-line')
    first.append(
      element('span', 'card-number copy-task', `T-${copy.task}`),
      element(
        'span',
        copy.title ? 'copy-title' : 'copy-title copy-title-gone',
        copy.title ?? 'a deleted task',
      ),
    )
    const marks = this.#marks(copy)
    if (marks.length > 0) {
      const all = element('span', 'copy-marks')
      all.append(...marks)
      first.append(all)
    }
    const where = element('span', 'copy-where')
    where.append(
      element('code', 'copy-branch', copy.branch),
      element('span', 'copy-folder', copy.folder),
    )
    said.append(first, where)
    toggle.append(icon(CHEVRON), said)
    const off = this.#removeOff(copy)
    const remove = button(
      this.#removing.has(copy.id) ? 'Removing…' : 'Remove…',
      'danger-button copy-remove',
      () => this.#askRemove(copy),
      `Remove ${copyName(copy)}…`,
    )
    remove.disabled = off !== null
    if (off !== null) remove.title = off
    head.append(toggle, remove)
    item.append(head)
    if (open) item.append(this.#part(copy))
    return item
  }

  /** A copy's marks, from the ledger: whose it is, whether work is in it, what it is in the middle of. */
  #marks(copy) {
    const mark = (text, tone) => {
      const said = element('span', 'copy-mark', text)
      said.dataset.tone = tone
      return said
    }
    const marks = []
    if (copy.state) marks.push(mark(stateLabel({ state: copy.state }) ?? copy.state, copy.state))
    if (copy.feature) marks.push(mark('feature', 'feature'))
    if (copy.into) marks.push(mark(`into T-${copy.into}`, 'into'))
    if (!copy.madeAt) marks.push(mark('never made', 'quiet'))
    if ((copy.atWork ?? []).length > 0) {
      marks.push(
        mark(`${copy.atWork.map((number) => `T-${number}`).join(', ')} at work in it`, 'work'),
      )
    }
    const busy = this.#removing.has(copy.id) ? 'remove' : copy.busy
    if (busy) marks.push(mark(BUSY[busy] ?? busy, 'busy'))
    if (copy.freeBuild) marks.push(mark('build folders to free', 'build'))
    return marks
  }

  /** What an opened row says: its look as it is read, refused, or read. */
  #part(copy) {
    const part = element('div', 'copy-part')
    part.dataset.key = `part-${copy.id}`
    const asked = this.#looks.get(copy.id) ?? { state: 'reading' }
    part.dataset.look = asked.state
    if (asked.state === 'reading') {
      part.append(element('p', 'copy-reading', 'Reading it with git…'))
      return part
    }
    if (asked.state === 'refused') {
      const said = element('p', 'copy-refused', asked.words)
      said.setAttribute('role', 'alert')
      part.append(
        said,
        button('Read again', 'quiet-button', () => void this.#look(copy)),
      )
      return part
    }
    part.append(lookFacts(asked.look, copy))
    const because = asked.look.because ?? []
    if (asked.look.copy?.removedAt) {
      part.append(
        becauseBlock([
          {
            kind: 'already-removed',
            words: `It was removed already: its branch ${asked.look.copy.branch} is still in the repository.`,
          },
        ]),
      )
    } else if (!asked.look.removable && because.length > 0) {
      part.append(becauseBlock(because))
    }
    return part
  }
}

/** Why Remove would be refused now, each in the daemon's words, in its order. */
function becauseBlock(because) {
  const block = element('div', 'copy-because')
  block.append(element('p', 'copy-because-head', 'Remove is off now:'))
  const list = element('ul', 'copy-because-list')
  for (const reason of because) {
    const line = element('li', null, reason.words)
    line.dataset.kind = reason.kind
    list.append(line)
  }
  block.append(list)
  return block
}

/**
 * What a look says of a copy, a fact a line: its task and its folder as git sees it, its commits
 * against the branch its accept brings it into, what is not committed, what was carried in, what
 * git ignores or an index flag hides, and the windows and tasks at work in it.
 */
function lookFacts(look, listed) {
  const copy = { ...listed, ...look.copy }
  const facts = element('dl', 'copy-facts')
  const row = (term, tone, ...said) => {
    const name = element('dt', null, term)
    const value = element('dd')
    if (tone) value.dataset.tone = tone
    value.append(...said)
    facts.append(name, value)
  }
  const task = copy.state
    ? `${stateLabel({ state: copy.state }) ?? copy.state}${copy.feature ? ', a feature' : ''}${copy.into ? `, brought into T-${copy.into} on its accept` : ''}`
    : 'deleted from the board'
  row('Task', null, `T-${copy.task}: ${task}`)
  if (copy.feature) {
    row(
      'Landed',
      copy.landed ? 'ok' : null,
      copy.landed ? element('code', 'copy-code', commitShown(copy.landed)) : 'not landed',
    )
  }
  row('Made', null, copy.madeAt ? ago(copy.madeAt) : 'never: no folder was made for it')
  row('Folder', ...folderSaid(look))
  if (look.target) {
    const into = look.target.task
      ? `T-${look.target.task}'s branch ${look.target.name}`
      : look.target.name
    if ((look.notIn ?? 0) > 0) {
      row(
        'Commits',
        'keep',
        `${plural(look.notIn, 'commit')} only on its branch, not in ${into}: the branch keeps ${look.notIn === 1 ? 'it' : 'them'}`,
      )
    } else row('Commits', 'ok', `Every commit of its branch is in ${into}`)
  } else {
    row('Commits', null, "Not counted: the project's folder has no branch checked out")
  }
  if (look.uncommitted) {
    row(
      'Not committed',
      'danger',
      `${plural(look.uncommitted.count, 'file')}`,
      pathLines(look.uncommitted),
    )
  }
  if (copy.carried > 0 || look.carriedChanged || look.carriedGoes) {
    const said = [`${plural(copy.carried ?? 0, 'file')} ConsensFlow carried in`]
    if (look.carriedGoes)
      said.push(`${plural(look.carriedGoes, 'unchanged one')}, which Remove deletes`)
    if (look.carriedChanged) said.push(`${plural(look.carriedChanged.count, 'changed one')} since`)
    row(
      'Carried in',
      look.carriedChanged ? 'danger' : null,
      said.join(' · '),
      ...(look.carriedChanged ? [pathLines(look.carriedChanged)] : []),
    )
  }
  if (look.ignored) {
    row(
      'Ignored',
      null,
      `${plural(look.ignored.count, 'file or folder', 'files and folders')} git ignores`,
      pathLines(look.ignored),
    )
  }
  if (look.flagged) {
    row(
      'Hidden',
      'keep',
      `${plural(look.flagged.count, 'file')} flagged assume-unchanged or skip-worktree: git shows no change of ${look.flagged.count === 1 ? 'it' : 'theirs'}`,
      pathLines(look.flagged),
    )
  }
  if ((look.windows ?? []).length > 0) {
    row(
      'Windows',
      'work',
      `${look.windows.map((handle) => `@${handle}`).join(', ')} ${look.windows.length === 1 ? 'has a window' : 'have windows'} open in it`,
    )
  }
  if ((copy.atWork ?? []).length > 0) {
    row('At work', 'work', `${copy.atWork.map((number) => `T-${number}`).join(', ')} at work in it`)
  }
  if (copy.freeBuild) row('Build', null, 'Its build folders wait to be freed')
  return facts
}

/** What git says of a copy's folder, in a few words, and its tone. */
function folderSaid(look) {
  if (look.gone) {
    return [
      'keep',
      'Gone: the folder is not there, and git does not list it. Remove only marks it removed',
    ]
  }
  const wrong = [
    look.there ? null : 'not there',
    look.registered ? null : "not git's worktree any more",
    look.there && look.registered && !look.onBranch ? 'not on its branch' : null,
    look.locked ? 'locked (git worktree lock)' : null,
    look.midOperation ? `in the middle of a ${look.midOperation}` : null,
  ].filter(Boolean)
  if (wrong.length === 0) return ['ok', "On its branch, as git's worktree"]
  const said = wrong.join(', ')
  return ['danger', `${said.charAt(0).toUpperCase()}${said.slice(1)}`]
}

/**
 * Remove, asked of one copy: a dialog that reads the copy with git as it opens (`copy.look`), says
 * what goes and what stays, and only then lets the person remove it (`copy.remove`, which takes
 * no force). It waits as long as git takes, up to the daemon's eleven minutes, says how long so
 * far, and can be shut meanwhile: the removal goes on, and the list says what came of it.
 */
export class RemoveCopyDialog {
  #dialog
  #page
  #title
  #where
  #body
  #keep
  #confirm
  /** What it was opened for: `{ project, copy, on }`, and the look read for it. */
  #asked = null
  #look = null
  /** The clock of the Remove shown on its way. */
  #clock = null

  /** `page` is `{ daemon, act, note, project() }`: what the Remove runs through. */
  constructor(dialog, page) {
    this.#dialog = dialog
    this.#page = page
    this.#title = dialog.querySelector('#copy-remove-title')
    this.#where = dialog.querySelector('.copy-remove-where')
    this.#body = dialog.querySelector('.copy-remove-body')
    this.#keep = dialog.querySelector('[name="copy-keep"]')
    this.#confirm = dialog.querySelector('[name="copy-remove"]')
    this.#keep.addEventListener('click', () => dialog.close())
    this.#confirm.addEventListener('click', () => void this.#removeIt())
    dialog.addEventListener('close', () => {
      this.#asked = null
      this.#look = null
      this.#stopClock()
    })
  }

  /**
   * Opens on `copy` of `project`, read again with git before anything can be removed. `on` is
   * told of the Remove: `started()`, then `done(outcome)` however it ended, the dialog open or
   * not: `{ answer }`, or `{ refused }` with the daemon's words.
   */
  async open(project, copy, on) {
    if (this.#dialog.open) return
    const asked = { project, copy, on }
    this.#asked = asked
    this.#look = null
    this.#title.textContent = `Remove ${copyName(copy)}?`
    this.#where.replaceChildren(
      element('code', 'copy-branch', copy.branch),
      element('span', 'copy-folder', copy.folder),
    )
    this.#dialog.showModal()
    await this.#read(asked)
  }

  async #read(asked) {
    this.#drawReading()
    let look
    try {
      ;({ look } = await this.#page.daemon('copy.look', {
        project: asked.project,
        copy: asked.copy.id,
      }))
    } catch (refused) {
      if (!this.#shown(asked)) return
      this.#drawLookRefused(asked, wordsOf(refused))
      return
    }
    if (!this.#shown(asked)) return
    this.#look = look
    this.#drawLook(asked.copy, look)
  }

  /** Whether the dialog is still open for what `asked` was, for the project it was asked in. */
  #shown(asked) {
    if (this.#asked !== asked || !this.#dialog.open) return false
    if (this.#page.project() !== asked.project) {
      this.#dialog.close()
      return false
    }
    return true
  }

  #buttons({ keep = 'Keep it', confirm = null, busy = false }) {
    this.#keep.textContent = keep
    this.#confirm.hidden = confirm === null
    this.#confirm.textContent = confirm ?? 'Remove copy'
    this.#confirm.disabled = confirm === null || busy
  }

  #drawReading() {
    const reading = element('p', 'copy-remove-reading', 'Reading what is in it now, with git…')
    this.#body.replaceChildren(reading)
    this.#body.dataset.state = 'reading'
    this.#buttons({ confirm: 'Remove copy', busy: true })
  }

  #drawLookRefused(asked, words) {
    const said = element('p', 'copy-remove-refused', words)
    said.setAttribute('role', 'alert')
    this.#body.replaceChildren(
      said,
      element('p', 'dialog-help', 'Nothing can be removed until it is read: nothing was changed.'),
      button('Read again', 'quiet-button', () => void this.#read(asked)),
    )
    this.#body.dataset.state = 'refused'
    this.#buttons({})
  }

  /**
   * What the look says goes and what stays; where Remove would be refused now, why instead, and
   * no button to press.
   */
  #drawLook(copy, look) {
    const folder = look.copy?.folder ?? copy.folder
    const branch = look.copy?.branch ?? copy.branch
    // Refused now: why, each reason in the daemon's words, and nothing to press.
    if (!look.copy?.removedAt && !look.removable) {
      this.#body.replaceChildren(becauseBlock(look.because ?? []))
      this.#body.dataset.state = 'refused'
      this.#buttons({ keep: 'Close' })
      return
    }
    if (look.copy?.removedAt) {
      this.#body.replaceChildren(
        becauseBlock([
          {
            kind: 'already-removed',
            words: `It was removed already: its branch ${branch} is still in the repository.`,
          },
        ]),
      )
      this.#body.dataset.state = 'removed'
      this.#buttons({ keep: 'Close' })
      return
    }
    const goes = element('ul', 'copy-goes')
    goes.setAttribute('aria-label', 'Goes')
    const line = (list, ...said) => {
      const item = element('li')
      item.append(...said)
      list.append(item)
      return item
    }
    if (look.gone) {
      line(
        goes,
        'Nothing on disk: the folder is gone already, and git does not list it. Remove only marks the copy removed.',
      )
    } else {
      line(goes, 'The folder ', element('code', 'copy-code', folder), ', and everything in it.')
      if (look.carriedGoes) {
        line(
          goes,
          `${plural(look.carriedGoes, 'file')} ConsensFlow carried in: unchanged copies of the project's own, which a new copy carries again.`,
        )
      }
      if (look.ignored) {
        line(
          goes,
          `${plural(look.ignored.count, 'file or folder', 'files and folders')} git ignores, a folder as one line:`,
          pathLines(look.ignored),
        )
      }
      if (look.flagged) {
        line(
          goes,
          `${plural(look.flagged.count, 'file')} flagged assume-unchanged or skip-worktree, whose changes git does not show: whatever changed in ${look.flagged.count === 1 ? 'it goes' : 'them goes'} too:`,
          pathLines(look.flagged),
        ).dataset.tone = 'keep'
      }
      line(goes, 'Anything saved in the folder after this was read.')
    }
    const stays = element('ul', 'copy-stays')
    stays.setAttribute('aria-label', 'Stays')
    line(
      stays,
      'The branch ',
      element('code', 'copy-code', branch),
      ', with every commit on it, in the repository.',
    )
    if (look.target && (look.notIn ?? 0) > 0) {
      const into = look.target.task
        ? `T-${look.target.task}'s branch ${look.target.name}`
        : look.target.name
      line(
        stays,
        `${plural(look.notIn, 'commit')} only on this branch, not in ${into}: the branch is the one place ${look.notIn === 1 ? 'it is' : 'they are'}.`,
      ).dataset.tone = 'keep'
    }
    this.#body.replaceChildren(
      element('h3', 'copy-remove-head', 'Goes'),
      goes,
      element('h3', 'copy-remove-head copy-remove-stays', 'Stays'),
      stays,
    )
    this.#body.dataset.state = 'ready'
    this.#buttons({ confirm: look.gone ? 'Mark removed' : 'Remove copy' })
  }

  /** The Remove itself, once: no field but the project and the copy, and never a force. */
  async #removeIt() {
    const asked = this.#asked
    // Once for each opening: a Remove shut on its way goes on, and another copy's may be asked.
    if (asked === null || asked.since !== undefined || !this.#look?.removable) return
    asked.since = Date.now()
    this.#drawRemoving(asked)
    asked.on.started?.()
    let outcome
    await this.#page.act(async () => {
      try {
        const answer = await this.#page.daemon('copy.remove', {
          project: asked.project,
          copy: asked.copy.id,
        })
        outcome = { answer }
        this.#page.note(outcomeWords(asked.copy, answer))
      } catch (refused) {
        outcome = { refused: wordsOf(refused) }
        throw refused
      }
    })
    asked.on.done?.(outcome)
    if (this.#asked !== asked || !this.#dialog.open) return
    this.#stopClock()
    this.#body.replaceChildren(outcomeBlock(asked.copy, outcome))
    this.#body.dataset.state = outcome.refused === undefined ? 'removed' : 'failed'
    this.#buttons({ keep: 'Close' })
    this.#keep.focus()
  }

  #drawRemoving({ copy, since }) {
    const clock = element('span', 'copy-remove-clock', '0:00')
    const said = element('p', 'copy-remove-running')
    said.append(element('span', 'copy-remove-dot'), `Removing ${copyName(copy)}… `, clock)
    this.#body.replaceChildren(
      said,
      element(
        'p',
        'dialog-help',
        'git removes the folder now. A large copy can take some minutes: you can close this, and it goes on. The list of copies says what came of it.',
      ),
    )
    this.#body.dataset.state = 'removing'
    this.#buttons({ keep: 'Close', confirm: 'Removing…', busy: true })
    this.#stopClock()
    this.#clock = setInterval(() => {
      const seconds = Math.floor((Date.now() - since) / 1000)
      clock.textContent = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`
    }, 1000)
  }

  #stopClock() {
    clearInterval(this.#clock)
    this.#clock = null
  }
}

/**
 * What a project's delete left on disk (`DeletedProject.copies`): every copy with a folder named,
 * a removed one with `removedAt`, whose folder went and whose branch did not. Words for the status
 * line, or null where it left nothing.
 */
export function leftOnDisk(name, copies) {
  const folders = copies.filter((copy) => copy.folder && !copy.removedAt).length
  const branches = copies.filter((copy) => copy.branch).length
  if (folders + branches === 0) return null
  const parts = [
    folders > 0 ? plural(folders, 'copy folder') : null,
    branches > 0 ? plural(branches, 'branch', 'branches') : null,
  ].filter(Boolean)
  return `${name} is deleted. Its ${parts.join(' and ')} stay on disk.`
}

/**
 * The dialog that says what a deleted project left: how many folders and branches, where the
 * branches are (the project's repository), and each copy's branch and folder.
 */
export function showDeleted(dialog, project, copies) {
  dialog.querySelector('#deleted-title').textContent = `${project.name} is deleted`
  const folders = copies.filter((copy) => copy.folder && !copy.removedAt).length
  const branches = copies.filter((copy) => copy.branch).length
  const said = dialog.querySelector('.deleted-said')
  said.replaceChildren(
    `Its ${[
      folders > 0 ? plural(folders, 'copy folder') : null,
      branches > 0 ? plural(branches, 'branch', 'branches') : null,
    ]
      .filter(Boolean)
      .join(' and ')} stay on disk. The branches are in the repository at `,
    element('code', 'copy-code', project.directory ?? ''),
    '.',
  )
  const list = dialog.querySelector('.deleted-copies')
  list.replaceChildren(
    ...copies.map((copy) => {
      const item = element('li', 'deleted-copy')
      item.append(element('span', 'card-number', `T-${copy.task}`))
      const where = element('span', 'copy-where')
      if (copy.branch) where.append(element('code', 'copy-branch', copy.branch))
      where.append(
        copy.removedAt
          ? element('span', 'copy-folder copy-folder-gone', 'its folder was removed already')
          : element('span', 'copy-folder', copy.folder ?? ''),
      )
      item.append(where)
      return item
    }),
  )
  dialog.showModal()
}
