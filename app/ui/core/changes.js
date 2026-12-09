import { button, element, redraw } from '../dom.js'
import { commitShown } from './leads.js'

/**
 * Changes (leads step 24, `[LEAD-38]`; copy-per-task's CPT-10): what a task did in its copy, or
 * what a feature would land, before the person decides it. Opened from a task's drawer where the
 * task has a copy, from a feature's, and from a landing held at the gate.
 *
 * It says first what is compared (`against`): a task against its target's branch from where they
 * part, what an accept brought, a feature against the project's branch, or a landed feature whole;
 * and, where the folder was not read, that committed work alone is shown. Then the files, a page at
 * a time (`changes.list`, the page after the last path shown), and a file's diff when the person
 * opens it (`changes.file`), a part at a time. The page computes no place in either: it sends back
 * the `next` the daemon gave. A page or a part read against another comparison, or of another
 * diff, than the first is of a list or a file that changed under the reader, which is read again
 * from its start.
 *
 * Every path, line and word is drawn as text, never markup.
 */

/** How many times in a row a list or a file is read again from its start before the viewer stops. */
const RESTARTS = 3

/** A file's status as git gives it: the letter the list shows, and its word. */
const STATUS = {
  added: ['A', 'added'],
  modified: ['M', 'modified'],
  deleted: ['D', 'deleted'],
  typechange: ['T', 'type changed'],
  unmerged: ['U', 'unmerged'],
}

const plural = (count, noun, many = `${noun}s`) =>
  `${Number(count).toLocaleString('en')} ${count === 1 ? noun : many}`

/** Bytes, as a person reads a file's size. */
function size(bytes) {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KiB`
  return plural(bytes, 'byte')
}

const wordsOf = (refused) => (refused instanceof Error ? refused.message : String(refused))

/** Whether two comparisons are of the same two commits. */
const sameAgainst = (one, other) => one?.base === other?.base && one?.head === other?.head

/** Whether a comparison reads the folder's files too (uncommitted work), or committed work alone. */
const readsFolder = (against) => against.tree === undefined && against.kind !== 'brought'

/**
 * A path quoted for a shell where it needs it: Windows' shells take double quotes; any other is
 * given single quotes, a quote in it closed and escaped.
 */
function quoted(path) {
  if (/^[\w@%+=:,./-]+$/.test(path)) return path
  if (/Windows/.test(navigator.userAgent) && !/["%]/.test(path)) return `"${path}"`
  return `'${path.replaceAll("'", `'\\''`)}'`
}

/**
 * The command that shows a file's whole change, and the folder it is run in: the copy's, where the
 * comparison reads its files; else the project's, between the two commits.
 */
function diffCommand(against, path, opened) {
  const folder = readsFolder(against) ? opened.folder : opened.directory
  const commits = readsFolder(against) ? [against.base] : [against.base, against.head]
  return { folder, command: ['git', 'diff', ...commits, '--', quoted(path)].join(' ') }
}

/** What is compared, in words: its kind, against what, and why that is the question. */
function againstWords(against, opened) {
  const who = `T-${opened.task}`
  switch (against.kind) {
    case 'target':
      return opened.feature
        ? `${who} against ${against.name}, from where they part: what landing it would bring in now.`
        : `${who} against ${against.name}, from where they part: what accepting it would bring in now.`
    case 'brought':
      return `What ${who}'s accept brought into ${against.name}.`
    case 'before-landing':
      return `The whole feature: everything since before its first landing on ${against.name}.`
    case 'began':
      return `Everything since ${who}'s copy began: ${against.name} could not be compared with it.`
    default:
      return `${who} against ${against.name}.`
  }
}

/** Why only committed work is shown, where the folder was not read. */
const TREE_WORDS = {
  gone: "Committed work only: the copy's folder was removed, or is no worktree any more, so what was not committed there is not shown.",
  moved: "Committed work only: the copy's folder is on another branch, so its files were not read.",
}

/**
 * A diff drawn as rows, a part at a time: each line its sign (a header, a hunk's place, kept,
 * removed, added, git's note), with the old and the new line's number where it has them. A part
 * may end in the middle of a line: that line is held until the next part ends it.
 */
class DiffRows {
  /** The rows, as they are drawn. */
  root = element('div', 'diff-rows')
  #carry = ''
  #old = 0
  #new = 0
  #inHunk = false

  /** `text`, the next part; `last`, whether no part comes after it. */
  feed(text, last) {
    const lines = (this.#carry + text).split('\n')
    this.#carry = last ? '' : lines.pop()
    // A diff ends with a line break: nothing after it is a line.
    if (last && lines.at(-1) === '') lines.pop()
    const rows = document.createDocumentFragment()
    for (const line of lines) rows.append(this.#row(line))
    this.root.append(rows)
  }

  #row(line) {
    let sign
    let old = null
    let added = null
    const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line)
    if (hunk) {
      sign = 'hunk'
      this.#old = Number(hunk[1])
      this.#new = Number(hunk[2])
      this.#inHunk = true
    } else if (!this.#inHunk || line.startsWith('diff --git ')) {
      sign = 'head'
      this.#inHunk = false
    } else if (line.startsWith('+')) {
      sign = 'added'
      added = this.#new++
    } else if (line.startsWith('-')) {
      sign = 'removed'
      old = this.#old++
    } else if (line.startsWith('\\')) {
      sign = 'note'
    } else {
      sign = 'kept'
      old = this.#old++
      added = this.#new++
    }
    const row = element('div', 'diff-row')
    row.dataset.sign = sign
    const number = (value) => {
      const cell = element('span', 'diff-number')
      if (value !== null) cell.dataset.n = String(value)
      return cell
    }
    row.append(number(old), number(added), element('span', 'diff-text', line))
    return row
  }
}

/**
 * The viewer, one task's changes at a time. `page` is `{ daemon, selected() }`: the daemon it
 * reads through, and the project the person has chosen, which an answer is drawn for only while
 * it is still the one the viewer was opened in.
 */
export class ChangesViewer {
  #dialog
  #page
  #task
  #against
  #whole
  #files
  #diff
  /**
   * What it is open for: `{ project, task, title, feature, landed, folder, directory, whole }`:
   * the task's number and title, whether it is a feature and has landed, the copy's folder and
   * the project's, and whether the feature's whole change is asked.
   */
  #opened = null
  /** Each read of the list, and of a file, is of one generation: an answer of an older one is dropped. */
  #generation = 0
  #fileGeneration = 0
  /** The list as read: its first page's comparison, its files, where it goes on, and its counts. */
  #list = null
  /** `reading`, `more`, `read` or `refused`, and the refusal's words. */
  #listState = 'reading'
  #listWords = ''
  /** Why the list or a file was read again from its start, said once, and how many times in a row. */
  #restarted = null
  #restarts = 0
  /** The file open: its entry, how its diff stands, its parts' stamp, where it goes on, its rows. */
  #file = null

  constructor(dialog, page) {
    this.#dialog = dialog
    this.#page = page
    this.#task = dialog.querySelector('.changes-task')
    this.#against = dialog.querySelector('.changes-against')
    this.#whole = dialog.querySelector('.changes-whole')
    this.#files = dialog.querySelector('.changes-files')
    this.#diff = dialog.querySelector('.changes-diff')
    this.#whole
      .querySelector('[name="changes-now"]')
      .addEventListener('click', () => this.#askWhole(false))
    this.#whole
      .querySelector('[name="changes-whole"]')
      .addEventListener('click', () => this.#askWhole(true))
    // The files' list by the keyboard: up and down move from file to file, and open it.
    this.#files.addEventListener('keydown', (event) => {
      if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
      const all = [...this.#files.querySelectorAll('.changes-file')]
      const at = all.indexOf(document.activeElement)
      if (at === -1) return
      event.preventDefault()
      const next =
        all[Math.min(all.length - 1, Math.max(0, at + (event.key === 'ArrowDown' ? 1 : -1)))]
      next.focus()
      next.click()
    })
    dialog.addEventListener('close', () => {
      this.#generation += 1
      this.#fileGeneration += 1
      this.#opened = null
      this.#file = null
      this.#list = null
    })
  }

  /** Whether the viewer is open on `project`'s task `task`. */
  shows(project, task) {
    return this.#dialog.open && this.#opened?.project === project && this.#opened?.task === task
  }

  /**
   * Opens on a task's changes (`opened` as the field says), its list read at once; a file's diff is
   * read when the person opens it.
   */
  open(opened) {
    this.#opened = { whole: false, ...opened }
    this.#task.replaceChildren(
      element('span', 'card-number', `T-${opened.task}`),
      element('span', 'changes-task-title', opened.title ?? ''),
    )
    if (!this.#dialog.open) this.#dialog.showModal()
    this.#restarts = 0
    this.#restarted = null
    void this.#readList()
  }

  /** Whether an answer of `generation` is still for what the viewer shows. */
  #current(generation) {
    if (generation !== this.#generation || !this.#dialog.open || this.#opened === null) return false
    if (this.#page.selected() !== this.#opened.project) {
      this.#dialog.close()
      return false
    }
    return true
  }

  #body(extra = {}) {
    const { project, task, whole } = this.#opened
    return { project, task, ...(whole ? { whole: true } : {}), ...extra }
  }

  /** The feature's change now, or whole: the list read again for it, and no file open. */
  #askWhole(whole) {
    if (this.#opened === null || this.#opened.whole === whole) return
    this.#opened.whole = whole
    this.#restarts = 0
    this.#restarted = null
    void this.#readList()
  }

  /** The list's first page, read anew: every file shown before goes, and the file open with it. */
  async #readList({ keep = null } = {}) {
    this.#generation += 1
    this.#fileGeneration += 1
    const generation = this.#generation
    this.#list = null
    this.#file = null
    this.#listState = 'reading'
    this.#draw()
    let answer
    try {
      answer = await this.#page.daemon('changes.list', this.#body())
    } catch (refused) {
      if (!this.#current(generation)) return
      this.#listState = 'refused'
      this.#listWords = wordsOf(refused)
      this.#draw()
      return
    }
    if (!this.#current(generation)) return
    this.#list = {
      against: answer.against,
      files: [...(answer.files ?? [])],
      next: answer.next ?? null,
      total: answer.total ?? 0,
      carriedHidden: answer.carriedHidden ?? 0,
      unlisted: answer.unlisted ?? 0,
      countsUnread: answer.countsUnread === true,
    }
    this.#listState = 'read'
    this.#draw()
    // The file that was open when the list was read again is opened again, where it still is.
    const again = keep === null ? null : this.#list.files.find((file) => file.path === keep)
    if (again) void this.#openFile(again)
  }

  /**
   * The list's next page, after its last path. A page compared against other commits than the
   * first page is of a list that changed meanwhile: it is read again from its start.
   */
  async #readMore() {
    const list = this.#list
    if (list === null || list.next === null || this.#listState === 'more') return
    const generation = this.#generation
    this.#listState = 'more'
    this.#draw()
    let answer
    try {
      answer = await this.#page.daemon('changes.list', this.#body({ after: list.next }))
    } catch (refused) {
      if (!this.#current(generation)) return
      this.#listState = 'refused'
      this.#listWords = wordsOf(refused)
      this.#draw()
      return
    }
    if (!this.#current(generation)) return
    if (!sameAgainst(answer.against, list.against)) {
      this.#restart(
        'The branch moved while its files were read: they were read again from the start.',
      )
      return
    }
    list.files.push(...(answer.files ?? []))
    list.next = answer.next ?? null
    list.total = answer.total ?? list.total
    list.carriedHidden = answer.carriedHidden ?? list.carriedHidden
    list.unlisted = answer.unlisted ?? list.unlisted
    list.countsUnread = list.countsUnread || answer.countsUnread === true
    this.#listState = 'read'
    this.#restarts = 0
    this.#draw()
  }

  /**
   * The list read again from its start, saying why, the file open opened again where it is still
   * listed; after three in a row, it stops, and says so.
   */
  #restart(why, keep = null) {
    this.#restarts += 1
    if (this.#restarts > RESTARTS) {
      this.#listState = 'refused'
      this.#listWords =
        'It kept changing while it was read: read it again once the work in it is at rest.'
      this.#list = null
      this.#file = null
      this.#draw()
      return
    }
    this.#restarted = why
    void this.#readList({ keep })
  }

  /** A file's diff, read from its start: its first part. */
  async #openFile(entry) {
    this.#fileGeneration += 1
    const generation = this.#generation
    const fileGeneration = this.#fileGeneration
    const rows = new DiffRows()
    this.#file = { entry, state: 'reading', stamp: null, next: null, rows, cut: null }
    this.#draw()
    this.#diff.scrollTop = 0
    await this.#readPart(generation, fileGeneration, 0)
  }

  /**
   * One part of the open file's diff, from `from` (0, or the `next` the last part gave). A part of
   * another diff (its `stamp`) than the first is of a file that changed: it is read again from 0.
   */
  async #readPart(generation, fileGeneration, from) {
    const file = this.#file
    const current = () => this.#current(generation) && fileGeneration === this.#fileGeneration
    let answer
    try {
      answer = await this.#page.daemon(
        'changes.file',
        this.#body({ path: file.entry.path, ...(from === 0 ? {} : { from }) }),
      )
    } catch (refused) {
      if (!current()) return
      file.state = 'refused'
      file.words = wordsOf(refused)
      this.#draw()
      return
    }
    if (!current()) return
    // Compared against other commits than the list: the list is read again, and this file with it.
    if (!sameAgainst(answer.against, this.#list?.against)) {
      this.#restart(
        'The branch moved while the file was read: the list was read again.',
        file.entry.path,
      )
      return
    }
    if (answer.binary) {
      file.state = 'binary'
      this.#draw()
      return
    }
    if (answer.tooLarge) {
      file.state = 'tooLarge'
      file.tooLarge = answer.tooLarge
      this.#draw()
      return
    }
    if (from !== 0 && answer.stamp !== file.stamp) {
      this.#restarts += 1
      if (this.#restarts > RESTARTS) {
        file.state = 'refused'
        file.words =
          'It kept changing while it was read: open it again once the work in it is at rest.'
        this.#draw()
        return
      }
      this.#restarted = 'The file changed while it was read: it was read again from its start.'
      await this.#openFile(file.entry)
      return
    }
    file.stamp = answer.stamp
    file.next = answer.next ?? null
    file.cut = answer.cut ?? null
    file.rows.feed(answer.text ?? '', file.next === null)
    file.state = file.next === null ? 'read' : 'more'
    if (from !== 0) this.#restarts = 0
    this.#draw()
  }

  /** The next part of the open file. */
  #readNext() {
    const file = this.#file
    if (file === null || file.next === null || file.state === 'reading-more') return
    file.state = 'reading-more'
    this.#draw()
    void this.#readPart(this.#generation, this.#fileGeneration, file.next)
  }

  /** Everything drawn from what the viewer holds now. */
  #draw() {
    if (this.#opened === null) return
    const opened = this.#opened
    const wholeOffered = opened.feature && opened.landed
    this.#whole.hidden = !wholeOffered
    for (const [name, pressed] of [
      ['changes-now', !opened.whole],
      ['changes-whole', opened.whole],
    ]) {
      this.#whole.querySelector(`[name="${name}"]`).setAttribute('aria-pressed', String(pressed))
    }
    this.#drawAgainst()
    redraw(this.#files, this.#drawFiles())
    // No file to open: the files' pane alone, with nothing beside it.
    this.#diff.hidden = this.#list !== null && this.#list.files.length === 0
    this.#drawDiff()
  }

  /** What is compared, and the two commits, from the list's first page. */
  #drawAgainst() {
    const list = this.#list
    const parts = []
    if (list !== null) {
      const { against } = list
      this.#against.dataset.kind = against.kind
      const said = element('p', 'changes-against-words', againstWords(against, this.#opened))
      const range = element('p', 'changes-range')
      range.append(
        'from ',
        element('code', 'changes-commit', commitShown(against.base)),
        ' to ',
        readsFolder(against)
          ? element('span', 'changes-commit-folder', "the folder's files, as they are now")
          : element('code', 'changes-commit', commitShown(against.head)),
      )
      range.title = `${against.base} → ${against.head}`
      parts.push(said, range)
      if (against.tree) {
        const tree = element('p', 'changes-tree', TREE_WORDS[against.tree] ?? TREE_WORDS.gone)
        tree.dataset.tree = against.tree
        parts.push(tree)
      }
    } else {
      delete this.#against.dataset.kind
    }
    if (this.#restarted !== null) parts.push(element('p', 'changes-restarted', this.#restarted))
    this.#against.replaceChildren(...parts)
    this.#against.hidden = parts.length === 0
  }

  /** The files' pane: its head and notes, each file, and the way to the next page. */
  #drawFiles() {
    const list = this.#list
    if (this.#listState === 'reading' || (list === null && this.#listState !== 'refused')) {
      return [element('p', 'changes-reading', 'Reading the changes with git…')]
    }
    if (list === null) {
      const said = element('p', 'changes-refused', this.#listWords)
      said.setAttribute('role', 'alert')
      return [said, button('Read again', 'quiet-button', () => void this.#readList())]
    }
    const nodes = []
    const head = element('p', 'changes-files-head')
    head.append(
      element(
        'span',
        'changes-total',
        list.total === 0 ? 'Nothing changed' : `${plural(list.total, 'file')} changed`,
      ),
    )
    nodes.push(head)
    const notes = []
    if (list.carriedHidden > 0) {
      notes.push(
        `${plural(list.carriedHidden, 'carried file')} left out: ConsensFlow carried ${list.carriedHidden === 1 ? 'it' : 'them'} in from the project's own, and ${list.carriedHidden === 1 ? 'it never lands' : 'they never land'}.`,
      )
    }
    if (list.unlisted > 0) {
      notes.push(`${plural(list.unlisted, 'path')} longer than 4,096 bytes not listed.`)
    }
    if (list.countsUnread)
      notes.push("Some files' lines were not counted: git did not count them in its time.")
    if (notes.length > 0) {
      const said = element('ul', 'changes-notes')
      for (const note of notes) said.append(element('li', null, note))
      nodes.push(said)
    }
    if (list.files.length === 0) {
      nodes.push(this.#nothing())
      return nodes
    }
    const files = element('ol', 'changes-list')
    for (const entry of list.files) files.append(this.#fileRow(entry))
    nodes.push(files)
    if (list.next !== null) {
      const more = button(
        this.#listState === 'more'
          ? 'Reading…'
          : `Show more files (${list.files.length.toLocaleString('en')} of ${list.total.toLocaleString('en')} shown)`,
        'quiet-button changes-more',
        () => void this.#readMore(),
      )
      more.disabled = this.#listState === 'more'
      nodes.push(more)
    }
    if (this.#listState === 'refused') {
      const said = element('p', 'changes-refused', this.#listWords)
      said.setAttribute('role', 'alert')
      nodes.push(said)
    }
    return nodes
  }

  /** Nothing changed: for a landed feature, the way to its whole change. */
  #nothing() {
    const opened = this.#opened
    const empty = element('div', 'changes-empty')
    if (opened.feature && opened.landed && !opened.whole) {
      empty.append(
        element('p', null, `T-${opened.task} has landed, and its branch holds nothing new since.`),
        button('Show the whole feature', 'quiet-button', () => this.#askWhole(true)),
      )
    } else {
      empty.append(element('p', null, 'No file differs.'))
    }
    return empty
  }

  /** A file of the list: its status, its path, its lines added and removed, and its marks. */
  #fileRow(entry) {
    const item = element('li')
    item.dataset.key = entry.path
    const [letter, word] = STATUS[entry.status] ?? ['?', entry.status]
    const open = this.#file?.entry.path === entry.path
    const row = button('', 'changes-file', () => {
      if (this.#file?.entry.path !== entry.path || this.#file.state === 'refused') {
        this.#restarts = 0
        this.#restarted = null
        void this.#openFile(entry)
      }
    })
    row.dataset.status = entry.status
    if (open) row.setAttribute('aria-current', 'true')
    const status = element('span', 'changes-status', letter)
    status.title = word
    status.setAttribute('aria-label', word)
    const slash = entry.path.lastIndexOf('/')
    const path = element('span', 'changes-path')
    if (slash !== -1) path.append(element('span', 'changes-dir', entry.path.slice(0, slash + 1)))
    path.append(element('span', 'changes-name', entry.path.slice(slash + 1)))
    const counts = element('span', 'changes-counts')
    if (entry.binary) counts.append(element('span', 'changes-binary', 'binary'))
    else {
      if (entry.added !== undefined)
        counts.append(element('span', 'changes-added', `+${entry.added}`))
      if (entry.removed !== undefined)
        counts.append(element('span', 'changes-removed', `−${entry.removed}`))
    }
    row.append(status, path, counts)
    const marks = [
      entry.uncommitted ? ['uncommitted', 'not committed'] : null,
      entry.untracked ? ['untracked', 'not in git'] : null,
    ].filter(Boolean)
    if (marks.length > 0) {
      const all = element('span', 'changes-marks')
      for (const [kind, words] of marks) {
        const mark = element('span', 'changes-mark', words)
        mark.dataset.mark = kind
        all.append(mark)
      }
      row.append(all)
    }
    item.append(row)
    return item
  }

  /** The diff's pane: the file open and how its diff stands, or the way to open one. */
  #drawDiff() {
    const file = this.#file
    if (file === null) {
      const empty = this.#list?.files.length > 0 ? 'Open a file to read its change.' : ''
      this.#diff.replaceChildren(...(empty ? [element('p', 'changes-pick', empty)] : []))
      this.#diff.dataset.state = 'none'
      return
    }
    this.#diff.dataset.state = file.state
    const head = element('header', 'changes-diff-head')
    const [letter, word] = STATUS[file.entry.status] ?? ['?', file.entry.status]
    const status = element('span', 'changes-status', letter)
    status.dataset.status = file.entry.status
    status.title = word
    head.append(
      status,
      element('h3', 'changes-diff-path', file.entry.path),
      element('span', 'changes-diff-word', word),
    )
    const nodes = [head]
    // The rows read so far stay shown under a later part's refusal.
    const rowsShown =
      ['read', 'more', 'reading-more'].includes(file.state) ||
      (file.state === 'refused' && file.rows.root.childElementCount > 0)
    if (rowsShown) nodes.push(file.rows.root)
    if (file.state === 'reading') nodes.push(element('p', 'changes-reading', 'Reading its change…'))
    if (file.state === 'refused') {
      const said = element('p', 'changes-refused', file.words)
      said.setAttribute('role', 'alert')
      nodes.push(
        said,
        button('Read again', 'quiet-button', () => {
          this.#restarts = 0
          this.#restarted = null
          void this.#openFile(file.entry)
        }),
      )
    }
    if (file.state === 'binary') {
      nodes.push(element('p', 'changes-quiet', 'Binary: git shows no text of it.'))
    }
    if (file.state === 'tooLarge') {
      const sides = [
        file.tooLarge.before !== undefined ? `before, ${size(file.tooLarge.before)}` : null,
        file.tooLarge.after !== undefined ? `after, ${size(file.tooLarge.after)}` : null,
      ].filter(Boolean)
      nodes.push(
        element(
          'p',
          'changes-quiet',
          `Too large to read here (${sides.join('; ')}): ConsensFlow reads a side of 2 MiB at most.`,
        ),
        this.#command(file),
      )
    }
    if (['read', 'more', 'reading-more'].includes(file.state)) {
      if (file.state !== 'read') {
        const more = button(
          file.state === 'reading-more' ? 'Reading…' : 'Show the next part',
          'quiet-button changes-next',
          () => this.#readNext(),
        )
        more.disabled = file.state === 'reading-more'
        nodes.push(more)
      }
      if (file.cut !== null) {
        nodes.push(
          element(
            'p',
            'changes-cut',
            `The diff is longer than ConsensFlow shows: ${file.cut.shown.toLocaleString('en')} of ${file.cut.total.toLocaleString('en')} characters are shown.`,
          ),
          this.#command(file),
        )
      }
    }
    // The rows already drawn stay as they are: a part read is added to them, not drawn again.
    if (rowsShown && this.#diff.children[1] === file.rows.root) {
      const shown = [...this.#diff.children]
      shown[0].replaceWith(head)
      for (const node of shown.slice(2)) node.remove()
      this.#diff.append(...nodes.slice(2))
      return
    }
    this.#diff.replaceChildren(...nodes)
  }

  /** The command that shows the whole of the open file's change, in its folder, to copy. */
  #command(file) {
    const { folder, command } = diffCommand(this.#list.against, file.entry.path, this.#opened)
    const block = element('div', 'changes-command')
    const where = element('p', 'changes-command-where')
    where.append('Run this in ', element('code', 'changes-folder', folder ?? 'the folder'), ':')
    block.append(where, element('code', 'changes-command-line', command))
    return block
  }
}
