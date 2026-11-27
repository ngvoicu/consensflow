// What a published Pi puts in the system prompt it writes for a session in a folder that has a
// skill and a context file of someone's above it, offline, on Pi's own stand-in model (no login,
// no endpoint). It is the proof behind the kit's guard for a live Pi window's folder
// (`crates/cf-e2e/src/live/above.rs`): the discovery is Pi's default, the folders are the run's.
//
//   sh tests/pi-loop/get-pi.sh 1.6.0 <fresh folder>        (from origin/wt/pi-turn-state)
//   node above.mjs <that Pi's folder> <fresh work folder>   (both under TMPDIR, outside the home)
//
// It makes its own decoy `.agents/skills/decoy-skill` and `AGENTS.md` in the work folder, never
// the person's, runs a session in `<work>/above/run` and one in `<work>/clear`, and prints whether
// each system prompt holds the decoy's words.
import { mkdirSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

const [piRoot, work] = process.argv.slice(2).map((arg) => resolve(arg))
if (!piRoot || !work) throw new Error('usage: above.mjs <pi folder> <fresh work folder>')
const account = resolve(homedir())
if (work === account || work.startsWith(`${account}/`)) throw new Error('the work folder must lie outside the home')
mkdirSync(work)
process.env.HOME = join(work, 'home')
mkdirSync(process.env.HOME)

const pkg = join(piRoot, 'node_modules/@earendil-works')
const pc = await import(pathToFileURL(join(pkg, 'pi-coding-agent/dist/index.js')).href)
const ai = await import(pathToFileURL(join(pkg, 'pi-ai/dist/index.js')).href)

const above = join(work, 'above')
mkdirSync(join(above, '.agents/skills/decoy-skill'), { recursive: true })
writeFileSync(join(above, '.agents/skills/decoy-skill/SKILL.md'), '---\nname: decoy-skill\ndescription: DECOY-SKILL-WORDS\n---\nbody\n')
writeFileSync(join(above, 'AGENTS.md'), 'DECOY-CONTEXT-WORDS\n')
const folders = { under: join(above, 'run'), clear: join(work, 'clear') }
for (const folder of Object.values(folders)) mkdirSync(folder, { recursive: true })

for (const [name, cwd] of Object.entries(folders)) {
  const agentDir = join(work, `agent-${name}`)
  mkdirSync(agentDir)
  const faux = ai.fauxProvider({ provider: 'stand-in', models: [{ id: 'stand-in-model', contextWindow: 200_000 }] })
  let prompt = ''
  faux.setResponses([
    async (context) => {
      prompt = JSON.stringify(context?.systemPrompt ?? session.systemPrompt ?? '')
      return ai.fauxAssistantMessage('done')
    },
  ])
  const settingsManager = pc.SettingsManager.inMemory({})
  const loader = new pc.DefaultResourceLoader({ cwd, agentDir, settingsManager })
  await loader.reload()
  const skills = loader.getSkills().skills.map((skill) => skill.name)
  const contexts = loader.getAgentsFiles().agentsFiles.map((file) => file.path)
  const { session } = await pc.createAgentSession({
    cwd,
    agentDir,
    model: faux.getModel(),
    settingsManager,
    resourceLoader: loader,
    sessionManager: pc.SessionManager.create(cwd, join(work, `sessions-${name}`)),
  })
  session.agent.streamFunction = faux.provider.streamSimple
  session._modelRuntime.hasConfiguredAuth = () => true
  await session.prompt('hello')
  console.log(`  (the system prompt is ${prompt.length} characters)`)
  console.log(`${name}: cwd ${cwd}\n  the loader found skills [${skills}] and context files [${contexts}]\n  skill words in the system prompt: ${prompt.includes('DECOY-SKILL-WORDS')}\n  context words in the system prompt: ${prompt.includes('DECOY-CONTEXT-WORDS')}`)
}
process.exit(0)
