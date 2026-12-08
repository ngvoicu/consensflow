/**
 * Leads (LEAD-02, `architecture/leads.md`, revised 2026-11-29): a project's coordinators are a
 * chief, one to three leads, or both. A lead owns features: the person makes it and talks to it
 * in its own terminal, beside the chief's place; it gives tasks to the project's one staff, their
 * results come back to it, and it lands each feature on the project's branch itself. The chief,
 * where the project has one, keeps the whole picture and checks any of it from the evidence.
 *
 * What the page reads is what a board gives (`architecture/leads-contracts.md`, section 2): a
 * lane whose participant has `role: 'lead'`, a handle `lead-N`, the harness, model and effort a
 * chief has, and `lead: { scope, ownHands }`; a task's `addedBy`, where its requester changed; a
 * feature's `feature` (its owner, its overseer, its folder and branch, what landed and what was
 * checked) and a task's `under` (`T-9`, the feature it is under). A project with no lead and no
 * feature has none of these, and every place here answers as the page did before leads.
 */

import { isChief, isLead } from './seat.js'

/** A project has at most three leads at once (the owner's yes, 2026-11-29). */
export const MOST_LEADS = 3

/** Why a fourth lead cannot be made, in the ledger's own words (`too-many-leads`). */
export const TOO_MANY_LEADS = `A project has at most ${MOST_LEADS} leads: remove one first.`

/** Why the last coordinator stays, in the ledger's own words (`last-coordinator`). */
export const LAST_COORDINATOR = 'A project keeps one coordinator: add another first.'

/** Whether `handle` is a lead's: `lead-N`, a handle no member is ever given (design section 2). */
export const isLeadHandle = (handle) => /^lead-[1-9][0-9]*$/.test(handle ?? '')

/**
 * Whether `handle` is a removed chief's: the ledger gives a chief it retires `chief-N`, so that
 * `@chief` names the chief now (leads-removal-handover); a handle no member is ever given.
 */
export const isRetiredChiefHandle = (handle) => /^chief-[1-9][0-9]*$/.test(handle ?? '')

/**
 * What the page calls a coordinator that was removed, by the handle it has now: "Lead 2", or
 * "@chief-1" for a retired chief, the one a later chief does not answer to.
 */
export const removedName = (handle) =>
  isLeadHandle(handle) ? leadName({ handle }) : `@${handle}`

/** A lead's number, from its handle: `lead-2` is 2. */
export const leadNumber = (participant) =>
  Number(/^lead-([1-9][0-9]*)$/.exec(participant?.handle ?? '')?.[1] ?? 0)

/** What the page calls a lead: "Lead 2", as it calls the chief "Chief of Staff". */
export const leadName = (participant) => `Lead ${leadNumber(participant)}`

/** What a coordinator is called: "Chief of Staff", or "Lead 2". */
export const coordinatorName = (participant) =>
  isLead(participant) ? leadName(participant) : 'Chief of Staff'

/** What a lead leads, in the person's own words, of any length. */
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

/** The chief's lane on `board`, or null: a project of leads has none (design section 2). */
export const chiefLane = (board) =>
  (board?.lanes ?? []).find((lane) => isChief(lane.participant)) ?? null

/**
 * Whether `board`'s project has no chief: it has leads and no chief's lane. A board that names
 * no coordinator at all is a board not yet read, not a project without a chief.
 */
export const chiefless = (board) => hasLeads(board) && chiefLane(board) === null

/** The coordinators' lanes, the chief's first, then each lead's, the oldest first. */
export const coordinatorLanes = (board) => [
  ...(chiefLane(board) === null ? [] : [chiefLane(board)]),
  ...leadLanes(board),
]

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

/** The chief's colour, as `data-hue` and `data-seat` name it: the page's violet. */
export const CHIEF_HUE = 'chief'

/**
 * The colour a seat is drawn in, by `handle`: the chief's for the chief, a lead's number of
 * colour, else none (a member, the human, a lead no longer on the board).
 */
export function hueOf(handle, board) {
  if (handle === chiefLane(board)?.participant.handle) return CHIEF_HUE
  return leadHues(board).get(handle) ?? null
}

/** Every task a board holds once: its lanes' and those waiting for a member (`open`). */
export function boardTasks(board) {
  const seen = new Map()
  for (const task of [
    ...(board?.lanes ?? []).flatMap((lane) => lane.tasks ?? []),
    ...(board?.open ?? []),
  ]) {
    if (!seen.has(task.number)) seen.set(task.number, task)
  }
  return [...seen.values()]
}

/** The feature `task` is under, by number (`under: 'T-9'` is 9), or null. */
export const underOf = (task) => {
  const number = Number(/^T-([1-9][0-9]*)$/.exec(task?.under ?? '')?.[1] ?? 0)
  return number === 0 ? null : number
}

/** The tasks under the feature numbered `number` on `board`, by number. */
export const tasksUnder = (number, board) =>
  boardTasks(board)
    .filter((task) => underOf(task) === number)
    .sort((a, b) => a.number - b.number)

/**
 * Whose `task` is (design section 1): a feature's owner; for a task under a feature, that
 * feature's owner, who gave it; else its decider, the requester while it is a coordinator on the
 * board, otherwise the chief, and with no chief the person. `{ handle, lead }`, `lead` being the
 * lead's lane where it is one, and `handle` the human's where the person decides.
 */
export function ownerOf(task, board) {
  const lanes = board?.lanes ?? []
  const coordinator = (handle) =>
    lanes.find((lane) => lane.participant.handle === handle && isLead(lane.participant)) ??
    lanes.find((lane) => lane.participant.handle === handle && isChief(lane.participant)) ??
    null
  const under = underOf(task)
  const feature = under === null ? null : boardTasks(board).find((each) => each.number === under)
  const handle = task.feature?.owner ?? feature?.feature?.owner ?? task.requester
  const lane = coordinator(handle)
  if (lane !== null) {
    return { handle, lead: isLead(lane.participant) ? lane : null }
  }
  const chief = chiefLane(board)
  return { handle: chief?.participant.handle ?? 'human', lead: null }
}

/**
 * Whether a board's tasks say whose they are: its project has a lead, a task was a lead's, or a
 * task is a feature or under one.
 */
export const ownersShown = (board) =>
  hasLeads(board) ||
  boardTasks(board).some(
    (task) =>
      typeof task.addedBy === 'string' || task.feature !== undefined || underOf(task) !== null,
  )

/** A commit as the board names it: its first seven characters. */
export const commitShown = (commit) => String(commit ?? '').slice(0, 7)

/** The feature's last landing, or null: `{ commit, branch, by, at, was }`. */
export function landingOf(feature) {
  const last = feature?.landed?.at(-1)
  if (last === undefined) return null
  return {
    commit: commitShown(last.head),
    branch: last.branch,
    by: last.by,
    at: last.at,
    was: commitShown(last.targetWas),
  }
}

/** Whether a check passed: the view's `result` is `passed` or `failed`. */
const passed = (check) => check.result === 'passed'

/**
 * What the board says of a feature's checks (the feature's page, section 5): the last check
 * and the last independent pass, against the last landing. `{ state, commit, by }`:
 * - `verified`: an independent check passed on the commit that last landed (or, before any
 *   landing, the last one checked);
 * - `older`: the last independent pass is of an earlier commit than the one that last landed;
 * - `own`: only checks by its owner or by who wrote under it passed, never called verified;
 * - `failed`: the last check failed;
 * - `none`: nothing was checked.
 */
export function checkOf(feature) {
  const checks = feature?.checked ?? []
  const last = checks.at(-1)
  if (last === undefined) return { state: 'none', commit: null, by: null }
  if (!passed(last)) return { state: 'failed', commit: commitShown(last.head), by: last.by }
  const independent = checks.filter((check) => passed(check) && check.independent === true).at(-1)
  if (independent === undefined) {
    return {
      state: 'own',
      commit: commitShown(last.head),
      by: last.by === feature.owner ? 'its owner' : 'who wrote it',
    }
  }
  const landed = feature?.landed?.at(-1)
  const same = landed === undefined || independent.head === landed.head
  return {
    state: same ? 'verified' : 'older',
    commit: commitShown(independent.head),
    by: independent.by,
  }
}

/** The landing fact, short, as a feature's card says it: "landed e4f5a6b", "not landed". */
export const landedShort = (feature) => {
  const landed = landingOf(feature)
  return landed === null ? 'not landed' : `landed ${landed.commit}`
}

/** The check fact, short, as a feature's card says it. */
export function checkedShort(feature) {
  const { state, commit } = checkOf(feature)
  return {
    verified: `verified ${commit}`,
    older: `last verified ${commit}`,
    own: `checked ${commit}`,
    failed: `check failed ${commit}`,
    none: 'not verified',
  }[state]
}

/** The check fact in full, as the drawer and a card's label say it (`by` a handle or words). */
export function checkedSaid(feature) {
  const { state, commit, by } = checkOf(feature)
  const named = by === null ? '' : by.includes(' ') ? ` by ${by}` : ` by @${by}`
  return {
    verified: `verified ${commit}${named}`,
    older: `last verified ${commit}${named}`,
    own: `checked ${commit}${named}, not independently`,
    failed: `check failed at ${commit}${named}`,
    none: 'not verified',
  }[state]
}

/** "T-3", "T-3 and T-4", "T-3, T-4 and T-7": task numbers in a sentence. */
export const tasksSaid = (numbers) => {
  const named = numbers.map((number) => `T-${number}`)
  return named.length < 2
    ? (named[0] ?? '')
    : `${named.slice(0, -1).join(', ')} and ${named.at(-1)}`
}
