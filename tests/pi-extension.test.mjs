import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import {
  access,
  chmod,
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rm,
  rmdir,
  symlink,
  writeFile,
} from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, it } from 'node:test'
import {
  compactionOf,
  createDeliveryExtension as createExtension,
  piVersionOf,
  writesWord,
} from '../hosts/pi-extension/consensflow-delivery.mjs'

// A Pi from the line that gets the word, unless a test says another.
const createDeliveryExtension = (pi, options = {}) =>
  createExtension(pi, { piVersion: '1.6.1', ...options })

import { cargoMissing, rustPi } from './rust-channels.mjs'

function fakePi() {
  const handlers = new Map()
  const sent = []
  let firstSend
  const sentOnce = new Promise((resolve) => {
    firstSend = resolve
  })
  return {
    sentOnce,
    handlers,
    sent,
    on(event, handler) {
      handlers.set(event, handler)
    },
    sendUserMessage(content) {
      sent.push(content)
      firstSend()
    },
  }
}

function context(isIdle, { sessionId = 'native-pi-session', leafId = 'leaf-1' } = {}) {
  return {
    isIdle,
    sessionManager: {
      getSessionId: () => sessionId,
      getLeafId: () => leafId,
    },
  }
}

async function exists(path) {
  try {
    await access(path)
    return true
  } catch {
    return false
  }
}

async function waitFor(path, timeoutMs = 300) {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    if (await exists(path)) return JSON.parse(await readFile(path, 'utf8'))
    await new Promise((resolve) => setTimeout(resolve, 5))
  }
  throw new Error(`timed out waiting for ${path}`)
}

/** Whether the extension's word says Pi rests after a run's end. */
function restWritten(s) {
  try {
    const word = JSON.parse(readFileSync(join(s.settled, 'launch-pi-test.state.json'), 'utf8'))
    return word.state === 'rest' && word.ended > 0
  } catch {
    return false
  }
}

async function setup(
  record,
  {
    idle = true,
    // The record's life, as the channel gives it: long, so a busy runner reads
    // it before it expires (1 s once expired one before its other refusal);
    // a test about expiry sets its own.
    ackTimeoutMs = 30_000,
    editor = '',
    hasUI = true,
    mode = 'tui',
    leaf,
    pendingMessages = false,
    watchInbox,
    pollMs,
    compaction,
    compactionLimitMs,
    usage,
    // Pi's `compact()` awaits `abort()` before it sets its compaction state: Pi reads idle
    // until the test says the compaction has begun (`started()`).
    compactionStartsLater = false,
    inHandMs,
    // The extension's clock, where a test moves it itself (`{ t }`, milliseconds).
    clock,
    // Whether the timer's first pass follows `session_start` (a test of the start alone says no).
    firstPass = true,
    // The version of the Pi (`piVersion`): one from the line, unless a test says another.
    piVersion = '1.6.1',
  } = {},
) {
  const root = await mkdtemp(join(tmpdir(), 'consensflow-pi-extension-'))
  const inbox = join(root, 'inbox')
  const ack = join(root, 'ack')
  const quarantine = join(root, 'quarantine')
  const settled = join(root, 'settled')
  const expired = join(root, 'expired')
  await Promise.all([mkdir(inbox), mkdir(ack), mkdir(quarantine)])
  const pi = fakePi()
  const logs = []
  const extension = createDeliveryExtension(pi, {
    inbox,
    ack,
    quarantine,
    settled,
    expired,
    launchId: 'launch-pi-test',
    logger: { error: (...args) => logs.push(args.join(' ')) },
    ...(watchInbox ? { watchInbox } : {}),
    ...(pollMs ? { pollMs } : {}),
    ...(compaction !== undefined ? { compaction } : {}),
    ...(compactionLimitMs !== undefined ? { compactionLimitMs } : {}),
    ...(inHandMs !== undefined ? { inHandMs } : {}),
    ...(clock !== undefined ? { now: () => clock.t } : {}),
    piVersion,
  })
  let currentIdle = idle
  // Pi's own compaction state, as Pi 1.4.0 and 1.5.0 keep it: `isIdle()` is false from the
  // moment a compaction begins until its state is cleared (`!this._isAgentRunActive &&
  // !this.isCompacting`, dist/core/agent-session.js), whoever began it.
  let piCompacting = false
  const ctx = context(() => currentIdle && !piCompacting)
  ctx.hasUI = hasUI
  ctx.mode = mode
  ctx.hasPendingMessages = () => pendingMessages
  ctx.sessionManager.getLeafEntry = () => leaf
  ctx.ui = { getEditorText: () => editor }
  // Pi's own context reading and compaction (ExtensionContext, Pi 1.4.0 and 1.5.0): the
  // reading the test gives, and each compaction, which the test ends itself in Pi's order.
  let currentUsage = usage
  const compactions = []
  ctx.getContextUsage = () => currentUsage
  const tell = (name, event) => pi.handlers.get(name)?.(event, ctx)
  // A compaction, begun by `ctx.compact()` (reason `manual`, its `options`) or by Pi itself at
  // its own point (`threshold`, `overflow`): Pi is not idle from its start; the extension is
  // told `session_before_compact`. It ends complete (`session_compact`, told while Pi is still
  // compacting, then its state cleared), failed or cancelled (its state cleared, then
  // `session_compact_failed`), and only then the caller's callback, as `compact()` returns.
  const begin = (reason, options, later = false) => {
    const started = () => {
      piCompacting = true
      void tell('session_before_compact', {
        type: 'session_before_compact',
        reason,
        willRetry: false,
      })
    }
    if (!later) started()
    const handle = {
      options,
      reason,
      started,
      complete: async (result = { tokensBefore: 150_005, summary: 'the summary' }) => {
        await tell('session_compact', { type: 'session_compact', reason, willRetry: false })
        piCompacting = false
        options?.onComplete?.(result)
      },
      fail: async (message = 'the summary model failed') => {
        piCompacting = false
        await tell('session_compact_failed', {
          type: 'session_compact_failed',
          reason,
          errorMessage: `Compaction failed: ${message}`,
          aborted: false,
          willRetry: false,
        })
        options?.onError?.(new Error(message))
      },
      // Pi clears its state and tells no extension (it tells `session_compact` only where it
      // finds the entry it saved).
      endUntold: async () => {
        piCompacting = false
      },
      cancel: async () => {
        piCompacting = false
        await tell('session_compact_failed', {
          type: 'session_compact_failed',
          reason,
          aborted: true,
          willRetry: false,
        })
        options?.onError?.(new Error('Compaction cancelled'))
      },
    }
    compactions.push(handle)
    return handle
  }
  ctx.compact = (options) => {
    begin('manual', options, compactionStartsLater)
  }
  // `ctx.abort()`: Pi aborts what is at work, a compaction too (`abortCompaction()`), which then
  // ends as cancelled when the test lets it (`aborts`, `cancel`).
  let aborts = 0
  ctx.abort = () => {
    aborts += 1
  }
  const payload =
    typeof record?.id === 'string' &&
    /^m-[a-f0-9]+$/.test(record.id) &&
    record.expiresAt === undefined
      ? { ...record, expiresAt: Date.now() + ackTimeoutMs }
      : record
  if (record !== null)
    await writeFile(join(inbox, `${record.file ?? record.id}.json`), `${JSON.stringify(payload)}\n`)
  await pi.handlers.get('session_start')({}, ctx)
  // The timer's first pass: `session_start` itself sends nothing.
  if (firstPass) await extension.pass(true)
  return {
    ack,
    quarantine,
    settled,
    expired,
    close: async () => {
      await pi.handlers.get('session_shutdown')()
      await rm(root, { recursive: true, force: true })
    },
    extension,
    inbox,
    logs,
    pi,
    setIdle(value) {
      currentIdle = value
    },
    setEditor(value) {
      editor = value
    },
    setUsage(value) {
      currentUsage = value
    },
    compactions,
    aborts: () => aborts,
    /** Pi compacts by itself, at its own point. */
    piCompacts: (reason = 'threshold') => begin(reason),
    ctx,
  }
}

const envelopeRecord = {
  id: 'm-00000000000000000000000000000051',
  type: 'message',
  launchId: 'launch-pi-test',
  session: 'native-pi-session',
  text: 'exact task text',
}
const envelope = envelopeRecord.text

describe('consensflow Pi extension', () => {
  it('keeps a published brief in the inbox until its acknowledgement', async () => {
    const s = await setup(null, { idle: false })
    try {
      await s.pi.handlers.get('agent_start')({}, s.ctx)
      const file = join(s.inbox, `${envelopeRecord.id}.json`)
      await writeFile(
        file,
        `${JSON.stringify({ ...envelopeRecord, expiresAt: Date.now() + 30_000 })}\n`,
      )
      await s.extension.pass()
      assert.equal(existsSync(file), true, 'a brief waiting for Pi stays in the inbox')
      let atSend
      s.pi.sendUserMessage = (text) => {
        atSend = { waiting: existsSync(file), taken: existsSync(`${file}.taken`), text }
      }
      s.setIdle(true)
      await s.pi.handlers.get('agent_settled')({ aborted: false }, s.ctx)
      await s.extension.pass()
      assert.deepEqual(atSend, { waiting: true, taken: false, text: envelope })
    } finally {
      await s.close()
    }
  })

  // Text the human left in the editor holds nothing and stays there (the
  // owner's choice, 2026-10-01): Pi's own send never touches the editor.
  for (const [name, editor] of [
    ['unsent text', 'my unfinished question'],
    ['a whitespace draft', ' '],
    ['no editor text at all', null],
  ]) {
    it(`delivers past ${name} and leaves the editor as it was`, async () => {
      const s = await setup(
        { ...envelopeRecord, text: envelope, session: 'native-pi-session' },
        { editor },
      )
      try {
        assert.deepEqual(s.pi.sent, [envelope])
        assert.equal(s.ctx.ui.getEditorText(), editor)
      } finally {
        await s.close()
      }
    })
  }

  for (const [name, options] of [
    ['a headless run', { hasUI: false }],
    ['an RPC run', { mode: 'rpc' }],
  ]) {
    it(`refuses ${name} at the native send boundary`, async () => {
      const s = await setup(
        { ...envelopeRecord, text: envelope, session: 'native-pi-session' },
        options,
      )
      try {
        assert.deepEqual(s.pi.sent, [])
        assert.equal(
          (await waitFor(join(s.ack, 'm-00000000000000000000000000000051.json'))).reason,
          'native TUI unavailable',
        )
      } finally {
        await s.close()
      }
    })
  }

  it('refuses a delivery addressed to a different native Pi session', async () => {
    const s = await setup({ ...envelopeRecord, text: envelope, session: 'previous-session' })
    try {
      assert.deepEqual(s.pi.sent, [])
      assert.equal(
        (await waitFor(join(s.ack, 'm-00000000000000000000000000000051.json'))).reason,
        'native session changed',
      )
    } finally {
      await s.close()
    }
  })

  it('delivers once its run has ended, at the next pass, leaving text typed meanwhile in the editor', async () => {
    const s = await setup(null, { idle: false })
    try {
      await s.pi.handlers.get('agent_start')({}, s.ctx)
      await writeFile(
        join(s.inbox, `${envelopeRecord.id}.json`),
        `${JSON.stringify({ ...envelopeRecord, expiresAt: Date.now() + 30_000 })}\n`,
      )
      await s.extension.pass()
      assert.deepEqual(s.pi.sent, [], 'nothing goes in while a run is on')
      s.setEditor('new draft')
      s.setIdle(true)
      await s.pi.handlers.get('agent_settled')({ aborted: false }, s.ctx)
      assert.deepEqual(s.pi.sent, [], 'nothing goes in inside agent_settled')
      await s.extension.pass()
      assert.deepEqual(s.pi.sent, [envelope])
      assert.equal(s.ctx.ui.getEditorText(), 'new draft')
    } finally {
      await s.close()
    }
  })

  // Windows refuses a rename for a moment where another program has the file open (a scanner).
  // A verdict written once and given up left the message unanswered for good, and its channel
  // with an admission it could not know (seen on Windows' CI).
  it('writes its verdict although the system refuses the move into place for a moment', async () => {
    const s = await setup(null, { watchInbox: () => ({ close() {} }), firstPass: false })
    const id = envelopeRecord.id
    const answer = join(s.ack, `${id}.json`)
    // Windows refuses a move onto a folder; elsewhere a folder that takes no new entry refuses
    // the move of a file it already holds.
    let allow
    if (process.platform === 'win32') {
      await mkdir(answer)
      allow = () => rmdir(answer)
    } else {
      await writeFile(`${answer}.tmp`, '')
      await chmod(s.ack, 0o500)
      allow = () => chmod(s.ack, 0o700)
    }
    let allowed
    try {
      await writeFile(
        join(s.inbox, `${id}.json`),
        `${JSON.stringify({ ...envelopeRecord, session: 'previous-session', expiresAt: Date.now() + 30_000 })}\n`,
      )
      allowed = new Promise((resolve, reject) =>
        setTimeout(() => allow().then(resolve, reject), 40),
      )
      await s.extension.pass()
      await allowed
      const said = await waitFor(answer, 2000).catch((cause) => {
        throw new Error(`${cause.message}; the extension said: ${s.logs.join('; ')}`)
      })
      assert.equal(said.reason, 'native session changed')
    } finally {
      await allowed
      await s.close()
    }
  })

  it('delivers an inbox arrival immediately when Pi is already idle', async () => {
    const s = await setup({ ...envelopeRecord, text: envelope })
    try {
      assert.deepEqual(s.pi.sent, [envelope])
      await s.pi.handlers.get('message_start')(
        { message: { role: 'user', content: [{ type: 'text', text: envelope }] } },
        s.ctx,
      )
      assert.deepEqual(await waitFor(join(s.ack, 'm-00000000000000000000000000000051.json')), {
        id: 'm-00000000000000000000000000000051',
        admitted: true,
        mode: 'tui',
      })
      assert.equal(await exists(join(s.inbox, 'm-00000000000000000000000000000051.json')), false)
    } finally {
      await s.close()
    }
  })

  it('delivers an inbox arrival whose watch event was lost: the inbox is read anyway', async () => {
    // A watcher that never reports, as a macOS watch that lost the event under load.
    const s = await setup(null, {
      watchInbox: () => ({ close() {} }),
      pollMs: 50,
    })
    try {
      await writeFile(
        join(s.inbox, `${envelopeRecord.id}.json`),
        `${JSON.stringify({ ...envelopeRecord, expiresAt: Date.now() + 5000 })}\n`,
      )
      const deadline = Date.now() + 2000
      while (s.pi.sent.length === 0 && Date.now() < deadline) {
        await new Promise((resolve) => setTimeout(resolve, 20))
      }
      assert.deepEqual(s.pi.sent, [envelope])
    } finally {
      await s.close()
    }
  })

  it('leaves an arrival waiting while a run is on and delivers it at the pass after its end', async () => {
    const id = 'm-00000000000000000000000000000052'
    const text = envelope.replaceAll('m-00000000000000000000000000000051', id)
    const s = await setup(null, { idle: false })
    try {
      await s.pi.handlers.get('turn_start')({}, s.ctx)
      await writeFile(
        join(s.inbox, `${id}.json`),
        `${JSON.stringify({ ...envelopeRecord, id, text, expiresAt: Date.now() + 30_000 })}\n`,
      )
      await s.extension.pass()
      assert.deepEqual(s.pi.sent, [])
      assert.equal(await exists(join(s.ack, `${id}.json`)), false, 'unanswered while a run is on')
      s.setIdle(true)
      await s.pi.handlers.get('agent_settled')({ aborted: false }, s.ctx)
      await s.extension.pass()
      assert.deepEqual(s.pi.sent, [text])
      await s.pi.handlers.get('message_start')(
        { message: { role: 'user', content: [{ type: 'text', text }] } },
        s.ctx,
      )
      assert.deepEqual(await waitFor(join(s.ack, `${id}.json`)), {
        id,
        admitted: true,
        mode: 'tui',
      })
    } finally {
      await s.close()
    }
  })

  it('quarantines an invalid id once without using it in any ack path', async () => {
    const s = await setup({
      id: '../escaped-ack',
      type: 'message',
      file: 'invalid',
      text: '[consensflow delivery invalid]\n',
    })
    try {
      await new Promise((resolve) => setTimeout(resolve, 25))
      assert.equal(await exists(join(s.inbox, 'invalid.json')), false)
      assert.equal(await exists(join(s.quarantine, 'invalid.json')), true)
      assert.equal(await exists(join(s.ack, '..', 'escaped-ack.json')), false)
      assert.equal(s.logs.filter((line) => line.includes('invalid message id')).length, 1)
      assert.deepEqual(JSON.parse(await readFile(join(s.quarantine, 'invalid.json'), 'utf8')), {
        id: '../escaped-ack',
        type: 'message',
        file: 'invalid',
        text: '[consensflow delivery invalid]\n',
      })
      await s.extension.pass()
      assert.equal(s.logs.filter((line) => line.includes('invalid message id')).length, 1)
    } finally {
      await s.close()
    }
  })

  it('acks unknown admission when no user message event arrives and then removes the inbox record', async () => {
    const s = await setup(
      {
        ...envelopeRecord,
        id: 'm-00000000000000000000000000000054',
        text: envelope.replaceAll(
          'm-00000000000000000000000000000051',
          'm-00000000000000000000000000000054',
        ),
      },
      // The admission window is also the record's expiry: 20 ms expired it on
      // a loaded machine before the inbox was even read, and it was refused.
      { ackTimeoutMs: 500 },
    )
    try {
      assert.deepEqual(
        await waitFor(join(s.ack, 'm-00000000000000000000000000000054.json'), 3000),
        {
          id: 'm-00000000000000000000000000000054',
          admitted: null,
          reason: 'admission-unknown',
        },
      )
      assert.equal(await exists(join(s.inbox, 'm-00000000000000000000000000000054.json')), false)
    } finally {
      await s.close()
    }
  })

  it('moves an expired inbox record aside and refuses it without sending', async () => {
    const s = await setup({
      ...envelopeRecord,
      id: 'm-00000000000000000000000000000058',
      text: envelope.replaceAll(
        'm-00000000000000000000000000000051',
        'm-00000000000000000000000000000058',
      ),
      expiresAt: Date.now() - 1,
    })
    try {
      assert.deepEqual(await waitFor(join(s.ack, 'm-00000000000000000000000000000058.json')), {
        id: 'm-00000000000000000000000000000058',
        admitted: false,
        bytesWritten: 0,
        reason: 'expired-before-send',
      })
      assert.equal(await exists(join(s.inbox, 'm-00000000000000000000000000000058.json')), false)
      assert.equal(await exists(join(s.expired, 'm-00000000000000000000000000000058.json')), true)
      assert.deepEqual(s.pi.sent, [])
    } finally {
      await s.close()
    }
  })

  // At a launch, a resume, /new, /resume or a fork: the sampled state at once, whatever the leaf
  // (a quit cut a turn, an error, a call), with no run on and no end to take.
  for (const [name, options, state] of [
    [
      'an idle Pi on an answer',
      {
        leaf: { id: 'leaf-1', type: 'message', message: { role: 'assistant', stopReason: 'stop' } },
      },
      'rest',
    ],
    [
      'an idle Pi on a user message',
      { leaf: { id: 'leaf-1', type: 'message', message: { role: 'user' } } },
      'rest',
    ],
    [
      'an idle Pi on an error',
      {
        leaf: {
          id: 'leaf-1',
          type: 'message',
          message: { role: 'assistant', stopReason: 'error' },
        },
      },
      'rest',
    ],
    ['an idle Pi with messages pending', { pendingMessages: true }, 'rest'],
  ]) {
    it(`says ${state} at the session's start for ${name}`, async () => {
      // The start alone: no pass of the timer after it and no inbox event, so the word is
      // session_start's own.
      const s = await setup(null, {
        ...options,
        firstPass: false,
        watchInbox: () => ({ close() {} }),
      })
      try {
        const word = await waitFor(join(s.settled, 'launch-pi-test.state.json'))
        assert.deepEqual(
          [
            word.launchId,
            word.sessionId,
            word.state,
            word.leaf,
            word.begun,
            word.ended,
            word.last,
            word.held,
            word.pid,
          ],
          ['launch-pi-test', 'native-pi-session', state, 'leaf-1', 0, 0, null, null, process.pid],
        )
        assert.equal(s.pi.sent.length, 0)
      } finally {
        await s.close()
      }
    })
  }

  it('says which conversation the window shows, at start and after a /new or /resume', async () => {
    const s = await setup(null)
    try {
      assert.deepEqual(await waitFor(join(s.settled, 'launch-pi-test.shown.json')), {
        launchId: 'launch-pi-test',
        sessionId: 'native-pi-session',
      })
      // Pi opens the other conversation in a new runtime of the extension.
      await s.pi.handlers.get('session_shutdown')({ reason: 'new' })
      s.ctx.sessionManager.getSessionId = () => 'new-pi-session'
      await s.pi.handlers.get('session_start')({ reason: 'new' }, s.ctx)
      assert.deepEqual(
        JSON.parse(await readFile(join(s.settled, 'launch-pi-test.shown.json'), 'utf8')),
        { launchId: 'launch-pi-test', sessionId: 'new-pi-session' },
      )
    } finally {
      await s.close()
    }
  })

  const wordOf = (s) =>
    JSON.parse(readFileSync(join(s.settled, 'launch-pi-test.state.json'), 'utf8'))

  for (const hook of ['before_agent_start', 'agent_start', 'turn_start']) {
    it(`says working first thing at ${hook}, before a later extension's handler`, async () => {
      const s = await setup(null)
      try {
        assert.equal(wordOf(s).state, 'rest')
        // Pi sets its run flag, then calls the hook.
        s.setIdle(false)
        assert.equal(
          await s.pi.handlers.get(hook)({}, s.ctx),
          undefined,
          'it changes nothing of the run',
        )
        const word = wordOf(s)
        assert.deepEqual([word.state, word.begun, word.ended], ['working', 1, 0])
        // The run's other beginning hooks begin nothing more.
        for (const again of ['before_agent_start', 'agent_start', 'turn_start']) {
          await s.pi.handlers.get(again)({}, s.ctx)
        }
        assert.equal(wordOf(s).begun, 1)
      } finally {
        await s.close()
      }
    })
  }

  it("writes a run's end at agent_settled with its leaf and Pi's flag, and rest only at the next pass", async () => {
    const s = await setup(null, { idle: false })
    try {
      await s.pi.handlers.get('agent_start')({}, s.ctx)
      s.setIdle(true)
      await s.pi.handlers.get('agent_settled')({ aborted: true }, s.ctx)
      const inside = wordOf(s)
      assert.deepEqual(
        [inside.state, inside.begun, inside.ended, inside.last],
        ['working', 1, 1, { leaf: 'leaf-1', aborted: true }],
        'never rest inside a handler: the state stays as it was',
      )
      await s.extension.pass()
      assert.equal(wordOf(s).state, 'rest')
      // A message entering a run changes nothing of the word.
      await s.pi.handlers.get('message_start')(
        { message: { role: 'user', content: [{ type: 'text', text: 'new prompt' }] } },
        s.ctx,
      )
      assert.equal(wordOf(s).state, 'rest')
      // A settle with no flag (Pi before 1.1.0) says none.
      await s.pi.handlers.get('agent_start')({}, s.ctx)
      await s.pi.handlers.get('agent_settled')({}, s.ctx)
      assert.deepEqual([wordOf(s).ended, wordOf(s).last], [2, { leaf: 'leaf-1', aborted: null }])
    } finally {
      await s.close()
    }
  })

  // Pi is not idle from a run's start to its settle, as a real Pi says (`isIdle()`).
  const run = async (s, event = { aborted: false }) => {
    s.setIdle(false)
    await s.pi.handlers.get('agent_start')({}, s.ctx)
    s.setIdle(true)
    await s.pi.handlers.get('agent_settled')(event, s.ctx)
  }

  it('keeps the counts and the last end through an instance Pi starts again in the session, and only the counts in another', async () => {
    const s = await setup(null)
    try {
      for (let n = 1; n <= 3; n += 1) await run(s, { aborted: n === 3 })
      const word = wordOf(s)
      assert.deepEqual([word.ended, word.last], [3, { leaf: 'leaf-1', aborted: true }])
      assert.equal('ends' in word, false, 'no list of ends')
      // Pi's `/reload`: this instance shuts down, and another starts on the same session and launch.
      await s.pi.handlers.get('session_shutdown')({ reason: 'reload' })
      assert.equal(
        await exists(join(s.settled, 'launch-pi-test.state.json')),
        true,
        'the word stays at shutdown',
      )
      const again = fakePi()
      createDeliveryExtension(again, {
        settled: s.settled,
        launchId: 'launch-pi-test',
        pollMs: 60_000,
      })
      await again.handlers.get('session_start')({ reason: 'reload' }, s.ctx)
      assert.deepEqual(
        [wordOf(s).ended, wordOf(s).begun, wordOf(s).last],
        [3, 3, { leaf: 'leaf-1', aborted: true }],
      )
      // A new session: the counts go on, its last end is its own.
      await again.handlers.get('session_shutdown')({ reason: 'new' })
      s.ctx.sessionManager.getSessionId = () => 'another-session'
      const third = fakePi()
      createDeliveryExtension(third, {
        settled: s.settled,
        launchId: 'launch-pi-test',
        pollMs: 60_000,
      })
      await third.handlers.get('session_start')({ reason: 'new' }, s.ctx)
      assert.deepEqual(
        [wordOf(s).ended, wordOf(s).sessionId, wordOf(s).last],
        [3, 'another-session', null],
      )
      await third.handlers.get('session_shutdown')({ reason: 'quit' })
    } finally {
      await s.close()
    }
  })

  it('starts a new launch from nought, whatever an earlier launch left in the folder', async () => {
    const s = await setup(null)
    try {
      for (let n = 1; n <= 3; n += 1) await run(s)
      await s.pi.handlers.get('session_shutdown')({ reason: 'quit' })
      const earlier = join(s.settled, 'launch-pi-test.state.json')
      assert.equal(wordOf(s).ended, 3)
      // A new launch beside it: its own file, which is not there yet.
      const next = fakePi()
      createDeliveryExtension(next, {
        settled: s.settled,
        launchId: 'launch-pi-next',
        pollMs: 60_000,
      })
      await next.handlers.get('session_start')({ reason: 'startup' }, s.ctx)
      const own = JSON.parse(await readFile(join(s.settled, 'launch-pi-next.state.json'), 'utf8'))
      assert.deepEqual(
        [own.launchId, own.begun, own.ended, own.last],
        ['launch-pi-next', 0, 0, null],
      )
      await next.handlers.get('session_shutdown')({ reason: 'quit' })
      // A file under its own name that holds another launch's word is not read either.
      const copied = join(s.settled, 'launch-pi-third.state.json')
      await writeFile(copied, await readFile(earlier, 'utf8'))
      const third = fakePi()
      createDeliveryExtension(third, {
        settled: s.settled,
        launchId: 'launch-pi-third',
        pollMs: 60_000,
      })
      await third.handlers.get('session_start')({ reason: 'startup' }, s.ctx)
      const word = JSON.parse(await readFile(copied, 'utf8'))
      assert.deepEqual(
        [word.launchId, word.begun, word.ended, word.last],
        ['launch-pi-third', 0, 0, null],
      )
      await third.handlers.get('session_shutdown')({ reason: 'quit' })
    } finally {
      await s.close()
    }
  })

  it('sends nothing from session_start: a message waiting then goes at the timer pass after it', async () => {
    const s = await setup(null, { pollMs: 60_000 })
    try {
      await s.pi.handlers.get('session_shutdown')({ reason: 'reload' })
      const file = join(s.inbox, `${envelopeRecord.id}.json`)
      await writeFile(
        file,
        `${JSON.stringify({ ...envelopeRecord, expiresAt: Date.now() + 30_000 })}\n`,
      )
      const again = fakePi()
      const second = createDeliveryExtension(again, {
        inbox: s.inbox,
        ack: s.ack,
        settled: s.settled,
        launchId: 'launch-pi-test',
        pollMs: 60_000,
        watchInbox: () => ({ close() {} }),
      })
      await again.handlers.get('session_start')({}, s.ctx)
      assert.equal(wordOf(s).state, 'rest', 'the word, at once')
      assert.deepEqual(again.sent, [])
      assert.equal(existsSync(file), true, 'still waiting when session_start returns')
      await second.pass(true)
      assert.deepEqual(again.sent, [envelope])
      await again.handlers.get('session_shutdown')({})
    } finally {
      await s.close()
    }
  })

  it('holds a submitted prompt in hand from its input hook: busy, and no message goes in ahead of it', async () => {
    const s = await setup(null, { inHandMs: 200 })
    try {
      assert.equal(
        await s.pi.handlers.get('input')({ type: 'input', text: 'the human typed this' }, s.ctx),
        undefined,
      )
      assert.equal(wordOf(s).state, 'busy')
      await writeFile(
        join(s.inbox, `${envelopeRecord.id}.json`),
        `${JSON.stringify({ ...envelopeRecord, expiresAt: Date.now() + 30_000 })}\n`,
      )
      await s.extension.pass()
      assert.deepEqual(s.pi.sent, [])
      assert.equal((await waitFor(join(s.ack, `${envelopeRecord.id}.json`))).reason, 'chief busy')
      // Its run begins (Pi sets its run flag first): the prompt is the run's.
      s.setIdle(false)
      await s.pi.handlers.get('before_agent_start')({}, s.ctx)
      assert.equal(wordOf(s).state, 'working')
      // An input while a run is on is the run's (a steer, a follow-up): nothing in hand after it.
      await s.pi.handlers.get('input')({ type: 'input', text: 'steer' }, s.ctx)
      s.setIdle(true)
      await s.pi.handlers.get('agent_settled')({ aborted: false }, s.ctx)
      await s.extension.pass()
      assert.equal(wordOf(s).state, 'rest')
    } finally {
      await s.close()
    }
  })

  it('lets a prompt in hand go once its hold has passed with no run begun', async () => {
    const s = await setup(null, { inHandMs: 150 })
    try {
      await s.pi.handlers.get('input')(
        { type: 'input', text: 'handled by another extension' },
        s.ctx,
      )
      await s.extension.pass()
      assert.equal(wordOf(s).state, 'busy')
      await new Promise((resolve) => setTimeout(resolve, 200))
      await s.extension.pass()
      assert.equal(wordOf(s).state, 'rest')
    } finally {
      await s.close()
    }
  })

  it('keeps a prompt in hand through a /reload of the same session, until its run begins or its first hold has passed', async () => {
    const clock = { t: 1_000_000 }
    const s = await setup(null, { inHandMs: 30_000, clock })
    try {
      await s.pi.handlers.get('input')({ type: 'input', text: 'the human typed this' }, s.ctx)
      assert.deepEqual([wordOf(s).state, wordOf(s).held], ['busy', 1_000_000])
      // Pi's `/reload` while another extension's `input` handler still holds the prompt.
      clock.t += 10_000
      await s.pi.handlers.get('session_shutdown')({ reason: 'reload' })
      const file = join(s.inbox, `${envelopeRecord.id}.json`)
      await writeFile(
        file,
        `${JSON.stringify({ ...envelopeRecord, expiresAt: Date.now() + 60_000 })}\n`,
      )
      const again = fakePi()
      const second = createDeliveryExtension(again, {
        inbox: s.inbox,
        ack: s.ack,
        settled: s.settled,
        launchId: 'launch-pi-test',
        pollMs: 60_000,
        inHandMs: 30_000,
        now: () => clock.t,
        watchInbox: () => ({ close() {} }),
      })
      await again.handlers.get('session_start')({ reason: 'reload' }, s.ctx)
      assert.deepEqual(
        [wordOf(s).state, wordOf(s).held],
        ['busy', 1_000_000],
        'the new instance holds it',
      )
      await second.pass(true)
      assert.deepEqual(again.sent, [], 'no message goes in ahead of it')
      assert.equal((await waitFor(join(s.ack, `${envelopeRecord.id}.json`))).reason, 'chief busy')
      // Thirty seconds from its submission, not from the reload: let go.
      clock.t += 20_000
      await second.pass(true)
      assert.deepEqual([wordOf(s).state, wordOf(s).held], ['rest', null])
      await again.handlers.get('session_shutdown')({ reason: 'quit' })
      // Another session takes no prompt in hand from the one before.
      const third = fakePi()
      createDeliveryExtension(third, {
        settled: s.settled,
        launchId: 'launch-pi-test',
        pollMs: 60_000,
        now: () => clock.t,
      })
      await s.pi.handlers.get('input')({ type: 'input', text: 'again' }, s.ctx)
      s.ctx.sessionManager.getSessionId = () => 'another-session'
      await third.handlers.get('session_start')({ reason: 'new' }, s.ctx)
      assert.deepEqual([wordOf(s).sessionId, wordOf(s).held], ['another-session', null])
      await third.handlers.get('session_shutdown')({ reason: 'quit' })
    } finally {
      await s.close()
    }
  })

  it('holds its own send in hand until the run begins', async () => {
    const s = await setup(null)
    try {
      await writeFile(
        join(s.inbox, `${envelopeRecord.id}.json`),
        `${JSON.stringify({ ...envelopeRecord, expiresAt: Date.now() + 30_000 })}\n`,
      )
      await s.extension.pass()
      assert.deepEqual(s.pi.sent, [envelope])
      assert.equal(wordOf(s).state, 'busy', 'sent and not begun')
      await s.pi.handlers.get('agent_start')({}, s.ctx)
      assert.equal(wordOf(s).state, 'working')
    } finally {
      await s.close()
    }
  })

  it('ends a run Pi dropped at the first timer pass that finds Pi idle, never at an inbox pass', async () => {
    const s = await setup(null, { idle: false })
    try {
      await s.pi.handlers.get('before_agent_start')({}, s.ctx)
      s.setIdle(true)
      for (let n = 0; n < 5; n += 1) await s.extension.pass()
      assert.deepEqual(
        [wordOf(s).state, wordOf(s).ended],
        ['working', 0],
        'inbox events end no run',
      )
      await s.extension.pass(true)
      assert.deepEqual([wordOf(s).ended, wordOf(s).last.aborted], [1, null])
      await s.extension.pass(true)
      assert.equal(wordOf(s).state, 'rest')
    } finally {
      await s.close()
    }
  })

  it('begins no run at a timer pass that finds Pi busy with no run: a compaction at rest', async () => {
    const s = await setup(null, { watchInbox: () => ({ close() {} }) })
    try {
      const compaction = s.piCompacts()
      for (let n = 0; n < 3; n += 1) await s.extension.pass(true)
      assert.deepEqual([wordOf(s).state, wordOf(s).begun, wordOf(s).ended], ['busy', 0, 0])
      await compaction.complete()
      await s.extension.pass(true)
      assert.deepEqual([wordOf(s).state, wordOf(s).begun, wordOf(s).ended], ['rest', 0, 0])
    } finally {
      await s.close()
    }
  })

  it('writes the word only on a Pi from 1.2.0, its version compared part by part', () => {
    for (const version of ['1.2.0', '1.2.1', '1.6.1', '1.10.0', '2.0.0', '10.0.0', '1.2.0-beta.1'])
      assert.equal(writesWord(version), true, version)
    for (const version of [
      '0.87.0',
      '1.1.0',
      '1.1.9',
      '0.99.99',
      '1.2',
      'v1.6.1',
      '',
      null,
      undefined,
      16,
    ])
      assert.equal(writesWord(version), false, String(version))
  })

  for (const [name, piVersion] of [
    ['0.87.0', '0.87.0'],
    ['1.1.0', '1.1.0'],
    ['a Pi that says no version', null],
    ['one that says no three numbers', 'dev'],
  ]) {
    it(`writes no word, ever, on ${name}, and gates the inbox by Pi alone`, async () => {
      const s = await setup(null, { watchInbox: () => ({ close() {} }), piVersion })
      try {
        const file = join(s.settled, 'launch-pi-test.state.json')
        assert.equal(existsSync(file), false, "no word at the session's start")
        await s.pi.handlers.get('input')({ type: 'input', text: 'the human typed this' }, s.ctx)
        await s.pi.handlers.get('before_agent_start')({}, s.ctx)
        // As before the word, Pi's own idleness gates: a message can go in before a run's first
        // request (the limit), and waits while Pi works.
        await writeFile(
          join(s.inbox, 'm-00000000000000000000000000000052.json'),
          `${JSON.stringify({ ...envelopeRecord, id: 'm-00000000000000000000000000000052', text: 'first', expiresAt: Date.now() + 30_000 })}\n`,
        )
        await s.extension.pass(true)
        assert.deepEqual(s.pi.sent, ['first'], 'Pi idle: in')
        await s.pi.handlers.get('before_agent_start')({}, s.ctx)
        await s.pi.handlers.get('message_start')(
          { message: { role: 'user', content: [{ type: 'text', text: 'first' }] } },
          s.ctx,
        )
        s.pi.sent.length = 0
        await writeFile(
          join(s.inbox, `${envelopeRecord.id}.json`),
          `${JSON.stringify({ ...envelopeRecord, expiresAt: Date.now() + 30_000 })}\n`,
        )
        s.setIdle(false)
        await s.extension.pass(true)
        assert.deepEqual(s.pi.sent, [])
        assert.equal(existsSync(join(s.ack, `${envelopeRecord.id}.json`)), false, 'left waiting')
        s.setIdle(true)
        await s.pi.handlers.get('agent_settled')({ aborted: false }, s.ctx)
        await s.extension.pass(true)
        assert.deepEqual(s.pi.sent, [envelope])
        // The launch's next instance writes none either.
        await s.pi.handlers.get('session_shutdown')({ reason: 'reload' })
        const again = fakePi()
        createDeliveryExtension(again, {
          settled: s.settled,
          launchId: 'launch-pi-test',
          pollMs: 60_000,
          piVersion,
        })
        await again.handlers.get('session_start')({ reason: 'reload' }, s.ctx)
        await again.handlers.get('session_shutdown')({ reason: 'quit' })
        assert.equal(existsSync(file), false, 'no word, ever')
      } finally {
        await s.close()
      }
    })
  }

  it("reads the version of the Pi it runs in from Pi's own package above the script Node runs", async () => {
    const root = await mkdtemp(join(tmpdir(), 'consensflow-pi-version-'))
    try {
      // As npm lays a published Pi out: its CLI at dist/bundle/cli.js, a link to it in .bin.
      const make = async (name, version) => {
        const pkg = join(root, 'node_modules', ...name.split('/'))
        await mkdir(join(pkg, 'dist', 'bundle'), { recursive: true })
        await writeFile(join(pkg, 'package.json'), JSON.stringify({ name, version }))
        await writeFile(join(pkg, 'dist', 'bundle', 'cli.js'), '')
        return join(pkg, 'dist', 'bundle', 'cli.js')
      }
      const cli = await make('@earendil-works/pi-coding-agent', '1.6.1')
      await mkdir(join(root, 'node_modules', '.bin'), { recursive: true })
      const link = join(root, 'node_modules', '.bin', 'pi')
      await symlink(cli, link).catch(() => {})
      assert.equal(await piVersionOf(cli), '1.6.1')
      if (existsSync(link))
        assert.equal(await piVersionOf(link), '1.6.1', 'through the link npm makes')
      assert.equal(
        await piVersionOf(await make('@mariozechner/pi-coding-agent', '0.87.0')),
        '0.87.0',
      )
      // A managed launcher or a wrapper script that runs Pi from a folder of its own: its nearest
      // package.json is another's, or there is none, so no version and no word, whatever Pi it runs.
      const manager = join(root, 'manager')
      await mkdir(join(manager, 'bin'), { recursive: true })
      await writeFile(
        join(manager, 'package.json'),
        JSON.stringify({ name: 'pi-manager', version: '1.6.1' }),
      )
      await writeFile(join(manager, 'bin', 'pi.mjs'), `import '${cli}'\n`)
      assert.equal(
        await piVersionOf(join(manager, 'bin', 'pi.mjs')),
        null,
        'a launcher of its own package',
      )
      await mkdir(join(root, 'wrapper'), { recursive: true })
      await writeFile(join(root, 'wrapper', 'pi'), `#!/bin/sh\nexec node '${cli}' "$@"\n`)
      assert.equal(
        await piVersionOf(join(root, 'wrapper', 'pi')),
        null,
        'a wrapper with no package of Pi above it',
      )
      assert.equal(writesWord(await piVersionOf(join(manager, 'bin', 'pi.mjs'))), false)
      // Another package's script, or none: no version.
      assert.equal(await piVersionOf(await make('something-else', '9.9.9')), null)
      assert.equal(await piVersionOf(join(root, 'nothing', 'here.js')), null)
      assert.equal(await piVersionOf(undefined), null)
    } finally {
      await rm(root, { recursive: true, force: true })
    }
  })

  it('starts working, one run more begun than ended, where a new instance finds Pi at work (a reload with a prompt let go)', async () => {
    const s = await setup(null, { inHandMs: 30_000 })
    try {
      await s.pi.handlers.get('input')({ type: 'input', text: 'the human typed this' }, s.ctx)
      assert.deepEqual([wordOf(s).state, wordOf(s).begun, wordOf(s).ended], ['busy', 0, 0])
      // Across the shutdown the word holds the prompt in hand and the counts.
      await s.pi.handlers.get('session_shutdown')({ reason: 'reload' })
      assert.deepEqual(
        [wordOf(s).state, typeof wordOf(s).held, wordOf(s).begun],
        ['busy', 'number', 0],
      )
      // The prompt let go during the shutdown: Pi's run is at its request before the new instance
      // starts.
      s.setIdle(false)
      const again = fakePi()
      createDeliveryExtension(again, {
        settled: s.settled,
        launchId: 'launch-pi-test',
        pollMs: 60_000,
        inHandMs: 30_000,
      })
      await again.handlers.get('session_start')({ reason: 'reload' }, s.ctx)
      assert.deepEqual(
        [wordOf(s).state, wordOf(s).begun, wordOf(s).ended, wordOf(s).held],
        ['working', 1, 0, null],
        'the run is on, the prompt its own',
      )
      // Its hooks begin nothing more; its end ends it.
      await again.handlers.get('before_agent_start')({}, s.ctx)
      assert.equal(wordOf(s).begun, 1)
      s.setIdle(true)
      await again.handlers.get('agent_settled')({ aborted: false }, s.ctx)
      assert.deepEqual([wordOf(s).begun, wordOf(s).ended], [1, 1])
      await again.handlers.get('session_shutdown')({ reason: 'quit' })
    } finally {
      await s.close()
    }
  })

  it("starts working where Pi is not idle at a session's start, busy where Pi said it compacts", async () => {
    // Pi's own run flag on (a retry's back-off, a request): a run, whatever is on the wire.
    const s = await setup(null, {
      idle: false,
      firstPass: false,
      watchInbox: () => ({ close() {} }),
    })
    try {
      assert.deepEqual(
        [wordOf(s).state, wordOf(s).begun, wordOf(s).ended, wordOf(s).compacting],
        ['working', 1, 0, false],
      )
      // Pi tells a compaction: the word says so, and the next instance that finds Pi not idle is
      // busy, not a run.
      s.setIdle(true)
      await s.pi.handlers.get('agent_settled')({ aborted: false }, s.ctx)
      await s.extension.pass(true)
      s.setIdle(false)
      await s.pi.handlers.get('session_before_compact')(
        { type: 'session_before_compact', reason: 'manual' },
        s.ctx,
      )
      assert.deepEqual([wordOf(s).state, wordOf(s).compacting], ['busy', true])
      await s.pi.handlers.get('session_shutdown')({ reason: 'reload' })
      const again = fakePi()
      createDeliveryExtension(again, {
        settled: s.settled,
        launchId: 'launch-pi-test',
        pollMs: 60_000,
      })
      await again.handlers.get('session_start')({ reason: 'reload' }, s.ctx)
      assert.deepEqual(
        [wordOf(s).state, wordOf(s).begun, wordOf(s).ended, wordOf(s).compacting],
        ['busy', 1, 1, true],
      )
      s.setIdle(true)
      await again.handlers.get('session_compact')(
        { type: 'session_compact', reason: 'manual' },
        s.ctx,
      )
      assert.equal(wordOf(s).compacting, false)
      await again.handlers.get('session_shutdown')({ reason: 'quit' })
    } finally {
      await s.close()
    }
  })

  it("counts a run that began and ended while no instance was there (inside the old one's shutdown)", async () => {
    const s = await setup(null, { inHandMs: 30_000 })
    try {
      await s.pi.handlers.get('input')({ type: 'input', text: 'the human typed this' }, s.ctx)
      assert.deepEqual([wordOf(s).state, wordOf(s).begun, wordOf(s).leaf], ['busy', 0, 'leaf-1'])
      await s.pi.handlers.get('session_shutdown')({ reason: 'reload' })
      // The prompt ran and was answered while the old instance was shutting down.
      s.ctx.sessionManager.getLeafId = () => 'answer-1'
      s.ctx.sessionManager.getBranch = () => [
        { type: 'message', id: 'leaf-1', message: { role: 'assistant' } },
        { type: 'message', id: 'user-1', message: { role: 'user' } },
        { type: 'message', id: 'answer-1', message: { role: 'assistant' } },
      ]
      const again = fakePi()
      createDeliveryExtension(again, {
        settled: s.settled,
        launchId: 'launch-pi-test',
        pollMs: 60_000,
        inHandMs: 30_000,
      })
      await again.handlers.get('session_start')({ reason: 'reload' }, s.ctx)
      assert.deepEqual(
        [wordOf(s).state, wordOf(s).begun, wordOf(s).ended, wordOf(s).held, wordOf(s).last],
        ['rest', 1, 1, null, { leaf: 'answer-1', aborted: null }],
      )
      // A prompt in hand again, and only entries of another kind after the leaf (a label, a
      // person's entry): no run ended; the prompt stays in hand.
      await again.handlers.get('input')({ type: 'input', text: 'again' }, s.ctx)
      await again.handlers.get('session_shutdown')({ reason: 'reload' })
      s.ctx.sessionManager.getBranch = () => [
        { type: 'message', id: 'answer-1', message: { role: 'assistant' } },
        { type: 'label', id: 'label-1' },
      ]
      const third = fakePi()
      createDeliveryExtension(third, {
        settled: s.settled,
        launchId: 'launch-pi-test',
        pollMs: 60_000,
        inHandMs: 30_000,
      })
      await third.handlers.get('session_start')({ reason: 'reload' }, s.ctx)
      assert.deepEqual(
        [wordOf(s).state, wordOf(s).begun, wordOf(s).ended],
        ['busy', 1, 1],
        'no answer after the leaf: nothing counted',
      )
      await third.handlers.get('session_shutdown')({ reason: 'quit' })
    } finally {
      await s.close()
    }
  })

  it('keeps a message it sent through a /reload: never sent again, admitted once it runs', async () => {
    const s = await setup(null, { watchInbox: () => ({ close() {} }) })
    try {
      await writeFile(
        join(s.inbox, `${envelopeRecord.id}.json`),
        `${JSON.stringify({ ...envelopeRecord, expiresAt: Date.now() + 30_000 })}\n`,
      )
      await s.extension.pass(true)
      assert.deepEqual(s.pi.sent, [envelope])
      assert.equal(wordOf(s).sent, envelopeRecord.id)
      // Another extension's `input` handler holds it, and Pi reloads.
      await s.pi.handlers.get('session_shutdown')({ reason: 'reload' })
      const again = fakePi()
      const second = createDeliveryExtension(again, {
        inbox: s.inbox,
        ack: s.ack,
        settled: s.settled,
        launchId: 'launch-pi-test',
        pollMs: 60_000,
        watchInbox: () => ({ close() {} }),
      })
      await again.handlers.get('session_start')({ reason: 'reload' }, s.ctx)
      await second.pass(true)
      assert.deepEqual(again.sent, [], 'not sent again')
      assert.equal(existsSync(join(s.ack, `${envelopeRecord.id}.json`)), false, 'and not refused')
      // It runs: admitted.
      await again.handlers.get('message_start')(
        { message: { role: 'user', content: [{ type: 'text', text: envelope }] } },
        s.ctx,
      )
      const ack = await waitFor(join(s.ack, `${envelopeRecord.id}.json`))
      assert.deepEqual([ack.admitted, ack.mode], [true, 'tui'])
      for (let n = 0; n < 60 && wordOf(s).sent !== null; n += 1)
        await new Promise((resolve) => setTimeout(resolve, 5))
      assert.equal(wordOf(s).sent, null, 'no message sent and unacknowledged')
      await again.handlers.get('session_shutdown')({ reason: 'quit' })
    } finally {
      await s.close()
    }
  })
})

it('a Pi session switch at admission reports a retryable zero-byte refusal', {
  skip: cargoMissing,
}, async () => {
  const s = await setup(null)
  try {
    const result = await rustPi().send(
      {
        session: 'native-pi-session',
        pane: 'chief-pane',
        generation: 1,
        claim: async () => {
          s.ctx.sessionManager.getSessionId = () => 'new-pi-session'
          return { ok: true }
        },
        launch: {
          channel: {
            kind: 'pi-extension',
            inbox: s.inbox,
            ack: s.ack,
            launchId: 'launch-pi-test',
            // The refusal comes back at once; the window is for a loaded machine.
            ackTimeoutMs: 10_000,
          },
        },
      },
      envelopeRecord.text,
    )
    assert.equal(result.error, 'failed-with-zero-bytes')
    assert.equal(result.ack.reason, 'native session changed')
    assert.equal(result.admitted, false)
    assert.equal(result.bytesWritten, 0)
    assert.deepEqual(s.pi.sent, [])
  } finally {
    await s.close()
  }
})

// The size a project chose for its members to compact at (smaller-contexts, SCX-28 to
// SCX-30, T-1265): Pi has no flag or variable for it, so ConsensFlow's extension asks Pi
// to compact at the window's next rest once its context is past the size. `ctx.compact()`
// aborts a turn at work, so it is asked only at a rest: idle, nothing pending, the turn not
// aborted by the human. A size at or above the model's window leaves Pi's own point.
describe('compaction at a rest', () => {
  const window = 1_000_000
  const past = { tokens: 150_005, contextWindow: window, percent: 15 }

  // A run that begins and ends, then the poll's pass that writes `rest` and asks at that rest.
  const settle = async (s, event = {}) => {
    await s.pi.handlers.get('agent_start')({}, s.ctx)
    await s.pi.handlers.get('agent_settled')(event, s.ctx)
    await s.extension.pass()
  }

  it('asks Pi once to compact at a rest once the context is past the size', async () => {
    const s = await setup(null, { compaction: 100_000, usage: past })
    try {
      await settle(s)
      assert.equal(s.compactions.length, 1)
      // A second rest while the first compaction is at work asks for none.
      await settle(s)
      assert.equal(s.compactions.length, 1)
    } finally {
      await s.close()
    }
  })

  // The word the engine holds the close of a done task's window by (T-1475): the extension
  // says it asked for a compaction before it asks, and takes the word back as that compaction
  // ends, however it ends; Pi's own compaction and another extension's never have one.
  describe('its word that it asked for a compaction', () => {
    const wordOf = (s) => join(s.settled, 'launch-pi-test.compacting.json')
    // The word goes by an unlink the callbacks do not wait for: the engine reads the file on its
    // own passes, so a short wait for it to be gone is the same as its look.
    const gone = async (s, ms = 1_000) => {
      const deadline = Date.now() + ms
      while ((await exists(wordOf(s))) && Date.now() < deadline) {
        await new Promise((resolve) => setTimeout(resolve, 5))
      }
      return !(await exists(wordOf(s)))
    }

    it('writes it before it asks, with the launch, the conversation and the time', async () => {
      const s = await setup(null, { compaction: 100_000, usage: past })
      try {
        const before = Date.now()
        let atTheAsk
        const ask = s.ctx.compact
        s.ctx.compact = (options) => {
          atTheAsk = {
            word: existsSync(wordOf(s)),
            rest: restWritten(s),
          }
          ask(options)
        }
        await settle(s)
        assert.equal(s.compactions.length, 1)
        const word = JSON.parse(await readFile(wordOf(s), 'utf8'))
        assert.deepEqual(Object.keys(word).sort(), ['launchId', 'sessionId', 'startedAt'])
        assert.equal(word.launchId, 'launch-pi-test')
        assert.equal(word.sessionId, 'native-pi-session')
        assert.ok(word.startedAt >= before && word.startedAt <= Date.now())
        // Both stood by the time Pi was asked: no window is found free without the word.
        assert.deepEqual(atTheAsk, { word: true, rest: true })
      } finally {
        await s.close()
      }
    })

    // The engine takes a task as done once Pi's word says `rest`: it never finds that word
    // without the compaction's beside it, whatever the order the disk is read in.
    it('is in place before the word that Pi rests, which the result is taken by', async () => {
      const violations = []
      for (let round = 0; round < 6; round += 1) {
        const s = await setup(null, { compaction: 100_000, usage: past })
        try {
          let writing = true
          const watcher = (async () => {
            while (writing) {
              if (restWritten(s) && !existsSync(wordOf(s))) {
                violations.push(round)
              }
              await new Promise((resolve) => setImmediate(resolve))
            }
          })()
          await settle(s)
          writing = false
          await watcher
          assert.equal(await exists(wordOf(s)), true)
        } finally {
          await s.close()
        }
      }
      assert.deepEqual(violations, [])
    })

    for (const end of ['complete', 'fail', 'cancel']) {
      it(`stands while it compacts and is taken back when it ends (${end})`, async () => {
        const s = await setup(null, { compaction: 100_000, usage: past })
        try {
          await settle(s)
          assert.equal(await exists(wordOf(s)), true, 'the word stands while it compacts')
          await new Promise((resolve) => setTimeout(resolve, 50))
          assert.equal(await exists(wordOf(s)), true, 'and goes on standing')
          await s.compactions[0][end]()
          assert.equal(await gone(s), true, 'taken back as it ends')
        } finally {
          await s.close()
        }
      })
    }

    // Pi tells its extensions the end of a compaction only where it finds the entry it saved, and
    // always calls the callback of the ask: each alone takes the word back.
    for (const [name, end] of [
      ['the compaction was completed', () => ({ ok: ['session_compact'] })],
      ['the compaction failed', () => ({ ok: ['session_compact_failed'] })],
    ]) {
      it(`is taken back by Pi's word that ${name}, before the callback of the ask comes`, async () => {
        const s = await setup(null, { compaction: 100_000, usage: past })
        try {
          await settle(s)
          assert.equal(await exists(wordOf(s)), true)
          for (const event of end().ok) await s.pi.handlers.get(event)({ reason: 'manual' }, s.ctx)
          assert.equal(await gone(s), true)
        } finally {
          await s.close()
        }
      })
    }

    for (const [name, call] of [
      ['complete', (options) => options.onComplete({})],
      ['fail', (options) => options.onError(new Error('the summary model failed'))],
    ]) {
      it(`is taken back by the callback of the ask when Pi tells no event of the end (${name})`, async () => {
        const s = await setup(null, { compaction: 100_000, usage: past })
        try {
          await settle(s)
          assert.equal(await exists(wordOf(s)), true)
          call(s.compactions[0].options)
          assert.equal(await gone(s), true)
        } finally {
          await s.close()
        }
      })
    }

    // T-1477: no word, no compaction. A word that cannot be written leaves the engine nothing
    // to hold the window by, and the ordinary close then cuts the summary: the original fault.
    it('asks for no compaction at a rest where its word cannot be written, says so once, and asks at a later one', async () => {
      const s = await setup(null, { compaction: 100_000, usage: past })
      try {
        // A folder where the word's file goes: the rename of the word onto it fails.
        await mkdir(wordOf(s), { recursive: true })
        await settle(s)
        await settle(s)
        assert.equal(s.compactions.length, 0, 'no ask without the word')
        assert.equal(s.logs.length, 1, 'said once')
        assert.match(s.logs[0], /compaction at work/)
        // Pi's rest is written all the same: the result is the chief's.
        assert.equal(restWritten(s), true)
        // The folder gone, a later rest asks, with its word.
        await rm(wordOf(s), { recursive: true })
        await settle(s)
        assert.equal(s.compactions.length, 1)
        assert.equal(await exists(wordOf(s)), true)
        assert.equal(s.logs.length, 1)
      } finally {
        await s.close()
      }
    })

    it('asks for no compaction where the word has no conversation to name', async () => {
      const s = await setup(null, { compaction: 100_000, usage: past })
      try {
        s.ctx.sessionManager.getSessionId = () => undefined
        await settle(s)
        assert.equal(s.compactions.length, 0)
        assert.equal(await exists(wordOf(s)), false)
        s.ctx.sessionManager.getSessionId = () => 'native-pi-session'
        await settle(s)
        assert.equal(s.compactions.length, 1)
      } finally {
        await s.close()
      }
    })

    // A reader that never takes a half-written word for none: the word is written under another
    // name and moved into place, as the settlement evidence is (a rename replaces a file a reader
    // has open on Windows too: Rust's reads open it sharing delete). Node's own open does not share
    // delete, so on Windows it can be refused (EPERM, EBUSY or EACCES) while the rename replaces the
    // file: that is the file being replaced, not a torn word, and this reader opens it again, a few
    // times, and counts it as never read if it never gets in (T-1499: CI run 43112168023).
    it('is never seen half written by a reader that reads it while it is written', async () => {
      const s = await setup(null, { compaction: 100_000, usage: past })
      const replacing = new Set(['EPERM', 'EBUSY', 'EACCES'])
      try {
        let reading = true
        const seen = []
        const reader = (async () => {
          while (reading) {
            for (let tries = 1; ; tries += 1) {
              try {
                const text = await readFile(wordOf(s), 'utf8')
                JSON.parse(text)
                seen.push('whole')
              } catch (cause) {
                if (replacing.has(cause?.code) && tries < 20) {
                  await new Promise((resolve) => setTimeout(resolve, 5))
                  continue
                }
                if (replacing.has(cause?.code)) seen.push(`never read: ${cause?.message}`)
                else if (cause?.code !== 'ENOENT') seen.push(`torn: ${cause?.message}`)
              }
              break
            }
            await new Promise((resolve) => setImmediate(resolve))
          }
        })()
        for (let round = 0; round < 40; round += 1) {
          await settle(s)
          await s.compactions.at(-1).complete()
          await gone(s)
        }
        reading = false
        await reader
        assert.deepEqual(
          seen.filter((one) => one !== 'whole'),
          [],
        )
        assert.ok(seen.includes('whole'), 'the reader never read the word whole')
        assert.equal(s.compactions.length, 40)
      } finally {
        await s.close()
      }
    })

    // T-1477: a reopen's words wait for the compaction (Busy, no attempt spent) and go in once,
    // the compaction having ended; and one that never ends is ended at the limit, the word taken
    // back, Pi told to abort it, so that nothing waits past it.
    it('ends a compaction that never ends at its limit: aborts it, takes the word back and lets one message in', async () => {
      const s = await setup(null, { compaction: 100_000, usage: past, compactionLimitMs: 80 })
      try {
        await settle(s)
        assert.equal(await exists(wordOf(s)), true)
        await arrive(s, 1)
        await s.extension.pass()
        assert.equal((await ackOf(s, 1)).reason, 'chief busy')
        assert.deepEqual(s.pi.sent, [])
        // Nothing of Pi's ends it: the limit does.
        assert.equal(await gone(s, 2_000), true, 'the word is taken back at the limit')
        assert.equal(s.aborts(), 1, 'Pi is told to abort it, once')
        assert.ok(s.logs.some((line) => /did not end/.test(line)))
        // Pi's abort ends it, late: the callback finds the ask over, and takes nothing more.
        await s.compactions[0].cancel()
        await arrive(s, 2)
        await s.extension.pass()
        await sentWithin(s, 1)
        assert.deepEqual(s.pi.sent, [envelope], 'one message, once')
        await new Promise((resolve) => setTimeout(resolve, 100))
        await s.extension.pass()
        assert.deepEqual(s.pi.sent, [envelope])
      } finally {
        await s.close()
      }
    })

    it('does not abort a compaction that ended before its limit', async () => {
      const s = await setup(null, { compaction: 100_000, usage: past, compactionLimitMs: 2000 })
      try {
        await settle(s)
        await s.compactions[0].complete()
        await new Promise((resolve) => setTimeout(resolve, 2200))
        assert.equal(s.aborts(), 0)
        assert.equal(s.logs.length, 0)
      } finally {
        await s.close()
      }
    })

    it('does not let the end of an ask past its limit end the next ask', async () => {
      const s = await setup(null, { compaction: 100_000, usage: past, compactionLimitMs: 200 })
      try {
        await settle(s)
        await gone(s, 2_000)
        // Pi ends the first one without a word (its state is clear), a rest after the limit asks
        // again, and the first one's callback, late, is not this one's end.
        await s.compactions[0].endUntold()
        await settle(s)
        assert.equal(s.compactions.length, 2)
        s.compactions[0].options.onError(new Error('Compaction cancelled'))
        await new Promise((resolve) => setTimeout(resolve, 30))
        assert.equal(await exists(wordOf(s)), true, 'the second ask is still at work')
      } finally {
        await s.close()
      }
    })

    it('is taken back too when Pi refuses the ask at once', async () => {
      const s = await setup(null, { compaction: 100_000, usage: past })
      try {
        s.ctx.compact = () => {
          throw new Error('no compaction here')
        }
        await settle(s)
        assert.equal(await gone(s), true)
        assert.equal(s.logs.length, 1)
      } finally {
        await s.close()
      }
    })

    it('is taken back when the window shuts down under the compaction', async () => {
      const s = await setup(null, { compaction: 100_000, usage: past })
      try {
        await settle(s)
        assert.equal(await exists(wordOf(s)), true)
        await s.pi.handlers.get('session_shutdown')()
        assert.equal(await exists(wordOf(s)), false)
      } finally {
        await s.close()
      }
    })

    for (const [name, options] of [
      ['a project that chose no size', { usage: past }],
      ['a context at the size or under it', { compaction: 150_005, usage: past }],
    ]) {
      it(`has none for ${name}`, async () => {
        const s = await setup(null, options)
        try {
          await settle(s)
          assert.equal(await exists(wordOf(s)), false)
        } finally {
          await s.close()
        }
      })
    }

    for (const end of ['complete', 'fail', 'cancel', 'endUntold']) {
      it(`has none for a compaction Pi began itself (${end})`, async () => {
        const s = await setup(null, { compaction: 100_000, usage: undefined })
        try {
          const compaction = s.piCompacts('threshold')
          await new Promise((resolve) => setTimeout(resolve, 50))
          assert.equal(await exists(wordOf(s)), false)
          await compaction[end]()
          assert.equal(await exists(wordOf(s)), false)
        } finally {
          await s.close()
        }
      })
    }

    it("leaves none for a compaction Pi begins after the extension's own has ended", async () => {
      const s = await setup(null, { compaction: 100_000, usage: past })
      try {
        await settle(s)
        assert.equal(s.compactions.length, 1)
        await s.compactions[0].complete()
        assert.equal(await gone(s), true)
        // The compaction ended: Pi's own, later, has events and no word.
        const own = s.piCompacts('threshold')
        await own.complete()
        await new Promise((resolve) => setTimeout(resolve, 50))
        assert.equal(await exists(wordOf(s)), false)
      } finally {
        await s.close()
      }
    })
  })

  it('asks Pi for no second compaction in the moment before the first has begun, when Pi still reads idle', async () => {
    const s = await setup(null, { compaction: 100_000, usage: past, compactionStartsLater: true })
    try {
      await settle(s)
      assert.equal(s.compactions.length, 1)
      assert.equal(s.ctx.isIdle(), true, 'Pi has not set its compaction state yet')
      await settle(s)
      assert.equal(s.compactions.length, 1)
      // And a handover in that moment is refused busy: a message sent then would start a turn
      // that the compaction's own abort() ends.
      await arrive(s, 1)
      await s.extension.pass()
      assert.equal((await ackOf(s, 1)).reason, 'chief busy')
      s.compactions[0].started()
      // The compaction leaves the context under the size, as Pi's does.
      s.setUsage({ tokens: 40_000, contextWindow: window, percent: 4 })
      await s.compactions[0].complete()
      await arrive(s, 2)
      await s.extension.pass()
      await sentWithin(s, 1)
      assert.deepEqual(s.pi.sent, [envelope])
    } finally {
      await s.close()
    }
  })

  for (const [name, options, event] of [
    ['a project that chose no size', { usage: past }, {}],
    ['a context at the size or under it', { compaction: 150_005, usage: past }, {}],
    [
      'a size at or above the model window',
      // Pi's estimate can run past the window before Pi's own overflow handling: the size is
      // passed, but a size at the window is no point of ours.
      { compaction: 262_144, usage: { tokens: 270_000, contextWindow: 262_144, percent: 103 } },
      {},
    ],
    [
      'a context Pi cannot say yet (just after a compaction)',
      { compaction: 100_000, usage: { tokens: null, contextWindow: window, percent: null } },
      {},
    ],
    ['no reading at all', { compaction: 100_000, usage: undefined }, {}],
    ['a turn the human aborted', { compaction: 100_000, usage: past }, { aborted: true }],
    ['a window not idle', { compaction: 100_000, usage: past, idle: false }, {}],
    ['messages pending', { compaction: 100_000, usage: past, pendingMessages: true }, {}],
  ]) {
    it(`asks for no compaction for ${name}`, async () => {
      const s = await setup(null, options)
      try {
        await settle(s, event)
        assert.equal(s.compactions.length, 0)
      } finally {
        await s.close()
      }
    })
  }

  const idOf = (n) => `m-${String(n).padStart(32, '0')}`
  const arrive = (s, n, more = {}) =>
    writeFile(
      join(s.inbox, `${idOf(n)}.json`),
      `${JSON.stringify({ ...envelopeRecord, id: idOf(n), expiresAt: Date.now() + 30_000, ...more })}\n`,
    )
  // A runner's disk can be slow to remove a refused message (an antivirus scans the folder), and a
  // read that comes meanwhile waits behind it: the answer is waited for longer than the other
  // tests' 300 ms.
  const ackOf = (s, n, ms = 5_000) => waitFor(join(s.ack, `${idOf(n)}.json`), ms)
  const sentWithin = async (s, count, ms = 2_000) => {
    const deadline = Date.now() + ms
    while (s.pi.sent.length < count && Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 10))
    }
  }
  // Who began the compaction: ConsensFlow's extension at a rest past the size, or Pi itself at
  // its own point (no size chosen).
  const sources = {
    ours: async () => {
      const s = await setup(null, { compaction: 100_000, usage: past })
      await settle(s)
      assert.equal(s.compactions.length, 1)
      return [s, s.compactions[0]]
    },
    "Pi's own": async () => {
      const s = await setup(null)
      return [s, s.piCompacts('threshold')]
    },
  }

  for (const [source, start] of Object.entries(sources)) {
    // ConsensFlow's own compaction always ends in its callback; only Pi may end one untold.
    const ends =
      source === 'ours'
        ? ['complete', 'fail', 'cancel']
        : ['complete', 'fail', 'cancel', 'endUntold']
    for (const end of ends) {
      it(`refuses every delivery as busy while ${source} compaction runs, and delivers exactly one after it ends (${end})`, async () => {
        const [s, compaction] = await start()
        try {
          // Pi is not idle for the whole compaction, as real Pi keeps it.
          assert.equal(s.ctx.isIdle(), false)
          for (const n of [1, 2, 3]) {
            await arrive(s, n)
            await s.extension.pass()
            // Pi's own word for a window at work: no attempt of the message is spent on it.
            assert.equal((await ackOf(s, n)).reason, 'chief busy', `attempt ${n}`)
          }
          assert.deepEqual(s.pi.sent, [], 'nothing goes in while Pi compacts')
          await compaction[end]()
          await arrive(s, 4)
          await s.extension.pass()
          await sentWithin(s, 1)
          assert.deepEqual(s.pi.sent, [envelope])
          // None of the refused ones comes back later.
          await new Promise((resolve) => setTimeout(resolve, 100))
          await s.extension.pass()
          assert.deepEqual(s.pi.sent, [envelope])
        } finally {
          await s.close()
        }
      })
    }
  }

  it('keeps the expiry and session checks while Pi compacts', async () => {
    const s = await setup(null)
    try {
      s.piCompacts('threshold')
      await arrive(s, 1, { session: 'previous-session' })
      await arrive(s, 2, { expiresAt: Date.now() - 1 })
      await s.extension.pass()
      assert.equal((await ackOf(s, 1)).reason, 'native session changed')
      assert.equal(
        (await waitFor(join(s.expired, '..', 'ack', `${idOf(2)}.json`), 5_000)).reason,
        'expired-before-send',
      )
      assert.deepEqual(s.pi.sent, [])
    } finally {
      await s.close()
    }
  })

  it('leaves a delivery waiting, unanswered, in a run that compacts in its middle and goes on', async () => {
    const s = await setup(null, { idle: false })
    try {
      await s.pi.handlers.get('agent_start')({}, s.ctx)
      const compaction = s.piCompacts('threshold')
      await arrive(s, 1)
      await s.extension.pass()
      await assert.rejects(ackOf(s, 1, 300), /timed out/)
      await compaction.complete()
      await arrive(s, 2)
      await s.extension.pass()
      await assert.rejects(ackOf(s, 2, 300), /timed out/)
      assert.deepEqual(s.pi.sent, [])
    } finally {
      await s.close()
    }
  })

  it('leaves a delivery waiting, unanswered, while Pi works a turn and compacts nothing', async () => {
    const s = await setup(null, { idle: false })
    try {
      await s.pi.handlers.get('agent_start')({}, s.ctx)
      await arrive(s, 1)
      await s.extension.pass()
      await assert.rejects(ackOf(s, 1, 300), /timed out/)
      assert.deepEqual(s.pi.sent, [])
    } finally {
      await s.close()
    }
  })

  it('asks again at a later rest after a compaction that failed', async () => {
    const s = await setup(null, { compaction: 100_000, usage: past })
    try {
      await settle(s)
      await s.compactions[0].fail('Nothing to compact (session too small)')
      await settle(s)
      assert.equal(s.compactions.length, 2)
      assert.ok(s.logs.some((line) => line.includes('Nothing to compact')))
    } finally {
      await s.close()
    }
  })

  it('reads the size its launch gave it from CF_COMPACTION_TOKENS, and nothing else as one', () => {
    assert.equal(compactionOf({ CF_COMPACTION_TOKENS: '400000' }), 400_000)
    for (const text of [undefined, '', '0', '-400000', '400k', '4e5', '400000.5', ' 400000']) {
      assert.equal(compactionOf({ CF_COMPACTION_TOKENS: text }), undefined, String(text))
    }
    assert.equal(compactionOf({ CF_COMPACTION: '400000' }), undefined, 'another name')
    assert.equal(compactionOf(undefined), undefined)
  })
})

// The same, through the real Rust channel (`pi-send`, the daemon's own handover): a Pi window
// that compacts, whoever began it, answers Busy to every handover however many lifetimes the
// compaction outlasts, which the adapter reads as Busy and the engine gives back the attempt
// for (`Admission::Busy`); once it ends, completed, failed or cancelled, the next handover goes
// in, once. Before, real Pi's `isIdle()` was false all along, the extension left each message
// unanswered, and each ended `expired-before-send`, a failed attempt (T-1272).
for (const source of ['ours', "Pi's own"]) {
  for (const end of ['complete', 'fail', 'cancel']) {
    it(`hands over nothing but Busy while ${source} compaction runs, and one message after it ends (${end}), through the real channel`, {
      skip: cargoMissing,
    }, async () => {
      const usage = { tokens: 150_005, contextWindow: 1_000_000, percent: 15 }
      const s =
        source === 'ours'
          ? await setup(null, { compaction: 100_000, usage, pollMs: 10 })
          : await setup(null, { pollMs: 10 })
      // Real Pi says it took a message as its turn begins (`message_start`).
      s.pi.sendUserMessage = (text) => {
        s.pi.sent.push(text)
        setTimeout(
          () =>
            s.pi.handlers.get('message_start')(
              { message: { role: 'user', content: [{ type: 'text', text }] } },
              s.ctx,
            ),
          5,
        )
      }
      try {
        let compaction
        if (source === 'ours') {
          // Pi is not idle while its run is on, and is idle again when it says the run settled. An
          // idle Pi in the middle of a run would let a timer pass (every 10 ms here) end the run as
          // dropped, and the settle then counts a second run, which asks for a second compaction.
          s.setIdle(false)
          await s.pi.handlers.get('agent_start')({}, s.ctx)
          s.setIdle(true)
          await s.pi.handlers.get('agent_settled')({}, s.ctx)
          await s.extension.pass()
          compaction = s.compactions[0]
        } else {
          compaction = s.piCompacts('threshold')
        }
        const channel = rustPi()
        const handover = (ackTimeoutMs) =>
          channel.send(
            {
              session: 'native-pi-session',
              pane: 'member-pane',
              generation: 1,
              claim: async () => ({ ok: true }),
              launch: {
                channel: {
                  kind: 'pi-extension',
                  inbox: s.inbox,
                  ack: s.ack,
                  launchId: 'launch-pi-test',
                  ackTimeoutMs,
                },
              },
            },
            envelopeRecord.text,
          )
        // Three handovers with a short life, each after the one before has expired: the
        // compaction outlasts them all. The life is long enough for a slow runner's disk to
        // answer within it (150 ms was enough on the Mac and zeewin2).
        for (const attempt of [1, 2, 3]) {
          const result = await handover(600)
          // What the extension said and left, for a handover that got no verdict.
          const left = JSON.stringify({ said: s.logs, inbox: await readdir(s.inbox) })
          assert.equal(
            result.ack?.reason,
            'chief busy',
            `attempt ${attempt}: ${JSON.stringify(result)} ${left}`,
          )
          assert.equal(result.admitted, false, `attempt ${attempt}`)
          assert.equal(result.bytesWritten, 0, `attempt ${attempt}`)
          await new Promise((resolve) => setTimeout(resolve, 700))
        }
        assert.deepEqual(s.pi.sent, [], 'nothing went in while Pi compacted')
        await compaction[end]()
        const delivered = await handover(10_000)
        assert.equal(delivered.admitted, true, JSON.stringify(delivered))
        await new Promise((resolve) => setTimeout(resolve, 200))
        assert.deepEqual(s.pi.sent, [envelopeRecord.text], 'exactly one delivery after it')
      } finally {
        await s.close()
      }
    })
  }
}
