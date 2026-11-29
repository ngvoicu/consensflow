// An extension of the kit's own, given to the run's Pi by the offline proof (K4 section 9, row 3):
// once a session starts it writes the session's system prompt and the folder Pi runs in to the
// file `PROBE_OUT` names, and shuts the session. It reads nothing else and sends nothing.
import { writeFileSync } from 'node:fs'

export default function (pi) {
  pi.on('session_start', (_event, ctx) => {
    writeFileSync(process.env.PROBE_OUT, JSON.stringify({ prompt: ctx.getSystemPrompt(), cwd: process.cwd() }))
    ctx.shutdown()
  })
}
