/**
 * Leads (LEAD-02, `architecture/leads.md`): a lead is a chief with a scope, beside the chief.
 * The person makes it and talks to it in its own terminal, to the right of the chief's; it gives
 * tasks to the same staff, and their results come back to it. The chief stays the project's one
 * seat for the staff, the settings, the specs and the landings.
 *
 * What the page reads of a lead is what a board gives (`architecture/leads-contracts.md`,
 * section 2): a lane whose participant has `role: 'lead'`, a handle `lead-N`, the harness, model
 * and effort a chief has, and `lead: { scope, ownHands }`; and a task's `addedBy`, where its
 * requester changed (a removed lead's task the chief took over). A project with no lead has no
 * such lane, and every place here answers as the page did before leads.
 */

/** A project has at most three leads at once (the owner's to confirm, LEAD-02 section 2). */
export const MOST_LEADS = 3

/** Why a fourth lead cannot be made, in the ledger's own words (`too-many-leads`). */
export const TOO_MANY_LEADS = `A project has at most ${MOST_LEADS} leads: remove one first.`

/** Whether `participant` is a lead. */
export const isLead = (participant) => participant?.role === 'lead'

/** Whether `participant` coordinates: the chief or a lead, a seat the person talks to. */
export const coordinates = (participant) =>
  participant?.role === 'chief' || participant?.role === 'lead'

/** Whether `handle` is a lead's: `lead-N`, a handle no member is ever given (design section 2). */
export const isLeadHandle = (handle) => /^lead-[1-9][0-9]*$/.test(handle ?? '')

/** A lead's number, from its handle: `lead-2` is 2. */
export const leadNumber = (participant) =>
  Number(/^lead-([1-9][0-9]*)$/.exec(participant?.handle ?? '')?.[1] ?? 0)

/** What the page calls a lead: "Lead 2", as it calls the chief "Chief of Staff". */
export const leadName = (participant) => `Lead ${leadNumber(participant)}`

/** What a lead leads, in the person's own words. */
export const scopeOf = (participant) => participant?.lead?.scope ?? ''

/** Whether a lead works with its own hands. */
export const ownHandsOf = (participant) => participant?.lead?.ownHands === true

/** The leads' lanes on `board`, the oldest first: their place beside the chief is their age. */
export const leadLanes = (board) =>
  (board?.lanes ?? [])
    .filter((lane) => isLead(lane.participant))
    .sort((a, b) => a.participant.id - b.participant.id)

/** Whether `board`'s project has a lead. */
export const hasLeads = (board) => leadLanes(board).length > 0

/** Whether another lead may be made on `board`'s project. */
export const roomForALead = (board) => leadLanes(board).length < MOST_LEADS

/**
 * Each lead's colour on `board`, by handle: 1, 2 or 3, the chief's own being violet. A lead
 * takes its number's colour (`lead-1` the first, `lead-4` the first again), or, where an older
 * lead has that one, the first colour no older lead has: three leads at most, three colours, so
 * no two leads of a project look alike, and a lead keeps its colour while the others come and go
 * but in that one case.
 */
export function leadHues(board) {
  const hues = new Map()
  for (const { participant } of leadLanes(board)) {
    const taken = new Set(hues.values())
    const own = ((leadNumber(participant) + MOST_LEADS - 1) % MOST_LEADS) + 1
    const hue = taken.has(own) ? [1, 2, 3].find((each) => !taken.has(each)) : own
    hues.set(participant.handle, hue)
  }
  return hues
}

/**
 * The colour a seat is drawn in, by `handle`: `chief` for the chief, a lead's number of colour,
 * else none (a member, the human, a lead no longer on the board).
 */
export function hueOf(handle, board) {
  if (handle === 'chief') return 'chief'
  return leadHues(board).get(handle) ?? null
}

/**
 * Whose `task` is: the coordinator that decides it, its requester where that is the chief or a
 * lead on the board, else the chief (a task the human gave, a lead that left: design section 1).
 * `{ handle, lead }`, `lead` being the lead's lane where it is one.
 */
export function ownerOf(task, board) {
  const lead = leadLanes(board).find((lane) => lane.participant.handle === task.requester)
  return lead === undefined
    ? { handle: 'chief', lead: null }
    : { handle: lead.participant.handle, lead }
}

/** Whether a board's tasks say whose they are: its project has a lead, or a task was a lead's. */
export const ownersShown = (board) =>
  hasLeads(board) ||
  [...(board?.open ?? []), ...(board?.lanes ?? []).flatMap((lane) => lane.tasks ?? [])].some(
    (task) => typeof task.addedBy === 'string',
  )

/** States a task is still in hand in: what a removal moves or fails. */
const IN_HAND = ['open', 'queued', 'working', 'waiting', 'paused']

/**
 * What removing `lead` does to its tasks on `board`, as the ledger's one retirement sorts them
 * (design section 7), each list by task number:
 * - `moved`: the tasks it gave the staff, not yet accepted or cancelled, which become the
 *   chief's to decide; the members on them go on;
 * - `failed`: the features the chief handed it, still in hand, which fail, and the chief hears;
 * - `toDecide`: a feature it finished, whose result waits for the chief to accept;
 * - `cancelled`: its own steps (`--self`), still in hand, which are cancelled.
 */
export function removalOf(lead, board) {
  const handle = lead.handle
  const tasks = [...(board?.open ?? []), ...(board?.lanes ?? []).flatMap((lane) => lane.tasks)]
  const seen = new Set()
  const sorted = { moved: [], failed: [], toDecide: [], cancelled: [] }
  for (const task of tasks.sort((a, b) => a.number - b.number)) {
    if (seen.has(task.number) || task.deletedAt) continue
    seen.add(task.number)
    const gave = task.requester === handle
    const holds = task.assignee === handle
    if (gave && holds) {
      if (IN_HAND.includes(task.state)) sorted.cancelled.push(task.number)
    } else if (holds) {
      if (IN_HAND.includes(task.state)) sorted.failed.push(task.number)
      else if (task.state === 'done') sorted.toDecide.push(task.number)
    } else if (gave && [...IN_HAND, 'done', 'failed'].includes(task.state)) {
      sorted.moved.push(task.number)
    }
  }
  return sorted
}

/** "T-3", "T-3 and T-4", "T-3, T-4 and T-7": task numbers in a sentence. */
export const tasksSaid = (numbers) => {
  const named = numbers.map((number) => `T-${number}`)
  return named.length < 2
    ? (named[0] ?? '')
    : `${named.slice(0, -1).join(', ')} and ${named.at(-1)}`
}
