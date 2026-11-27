// What a published Pi puts in the system prompt it writes for a session in a folder that has a
// skill and a context file of someone's above it, offline, on Pi's own stand-in model (no login,
// no endpoint). It is the proof behind the kit's guard for a live Pi window's folder
// (`crates/cf-e2e/src/live/above.rs`): the discovery is Pi's default, the folders are the run's.
//
//   sh tests/pi-loop/get-pi.sh 1.6.1 <fresh folder>        (from origin/wt/pi-turn-state)
//   node above.mjs <that Pi's folder> <fresh work folder>   (both under TMPDIR, outside the home)
//   node above.mjs --prove <that Pi's folder> <fresh work folder>    (the proof, with its rule out)
//
// It makes its own decoys (a `.agents/skills/decoy-skill` and an `AGENTS.md` in folders it made),
// never anyone's, and reads nothing else: both folders must be real folders under the real
// temporary folder, outside the real home, with nothing of what Pi reads from above on the way up;
// else it refuses to run. It prints only what the decoys came to, as true or false, and exits 1
// where any of them is not what the rule says: found below the decoys, not found with nothing
// above, not found with Pi's own discovery switched off, and the list of names it reads equal to
// the installed loader's own (`reads.json`).
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { dirname, join, resolve, sep } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const argv = process.argv.slice(2)
const proving = argv[0] === '--prove'
const [piGiven, workGiven] = proving ? argv.slice(1) : argv
if (!piGiven || !workGiven) throw new Error('usage: above.mjs [--prove] <pi folder> <fresh work folder>')

const reads = JSON.parse(readFileSync(join(here, 'reads.json'), 'utf8'))
const NAMES = [...reads.context, '.agents', '.pi', '.claude', '.codex', '.devin', '.muse', '.git', 'CLAUDE.local.md']
const within = (path, root) => path === root || path.startsWith(root + sep)
const real = (path) => realpathSync(path)
const tmp = real(tmpdir())
const home = real(homedir())

const refuse = (why) => {
  console.error(`refused: ${why}`)
  process.exit(2)
}
const piRoot = real(resolve(piGiven))
const workParent = real(dirname(resolve(workGiven)))
const work = join(workParent, resolve(workGiven).split(sep).pop())
for (const [name, path] of [['the Pi folder', piRoot], ['the work folder', work]]) {
  if (!within(path, tmp)) refuse(`${name} is not under the real temporary folder`)
  if (within(path, home)) refuse(`${name} is under the real home`)
}
if (existsSync(work)) refuse('the work folder is not fresh')
// Nothing Pi reads from above may lie on the way up from either folder (a lookup that cannot be
// made is a refusal too).
for (const start of [workParent, piRoot]) {
  for (let dir = start; ; dir = dirname(dir)) {
    for (const name of NAMES) {
      let there
      try {
        there = existsSync(join(dir, name))
      } catch {
        refuse('a folder above could not be looked at')
      }
      if (there) refuse(`something Pi reads from above lies above ${start === piRoot ? 'the Pi folder' : 'the work folder'}`)
    }
    if (dirname(dir) === dir) break
  }
}

const pkg = join(piRoot, 'node_modules/@earendil-works')
const pc = await import(pathToFileURL(join(pkg, 'pi-coding-agent/dist/index.js')).href)
const ai = await import(pathToFileURL(join(pkg, 'pi-ai/dist/index.js')).href)

// The loader's own list of names, read from its source, equal to reads.json.
const dist = join(pkg, 'pi-coding-agent/dist/core')
const source = (file) => readFileSync(join(dist, file), 'utf8')
const listed = /const candidates = \[([^\]]*)\]/.exec(source('resource-loader.js'))
if (!listed) throw new Error("the loader's list of context files was not found")
const candidates = listed[1].split(',').map((name) => name.trim().replace(/^"|"$/g, '')).filter(Boolean)
const failures = []
if (JSON.stringify([...candidates].sort()) !== JSON.stringify([...reads.context].sort())) {
  failures.push("reads.json's context files are not the loader's list")
}
if (!/join\(dir, "\.agents", "skills"\)/.test(source('package-manager.js'))) failures.push('the loader no longer reads .agents/skills above')
if (!/join\(dir, "\.git"\)/.test(source('footer-data-provider.js')) && !/join\(dir, "\.git"\)/.test(source('package-manager.js'))) {
  failures.push('the loader no longer reads .git above')
}

mkdirSync(work, { recursive: true })
process.env.HOME = join(work, 'home')
mkdirSync(process.env.HOME)
const decoy = (root, contextName) => {
  mkdirSync(join(root, '.agents/skills/decoy-skill'), { recursive: true })
  writeFileSync(join(root, '.agents/skills/decoy-skill/SKILL.md'), '---\nname: decoy-skill\ndescription: DECOY-SKILL-WORDS\n---\nbody\n')
  writeFileSync(join(root, contextName), 'DECOY-CONTEXT-WORDS\n')
}

const sabotage = process.env.ABOVE_SABOTAGE ?? ''
const run = async (label, cwd, { off = false } = {}) => {
  const agentDir = join(work, `agent-${label}`)
  mkdirSync(agentDir)
  const faux = ai.fauxProvider({ provider: 'stand-in', models: [{ id: 'stand-in-model', contextWindow: 200_000 }] })
  let prompt = ''
  let session
  faux.setResponses([
    async () => {
      prompt = JSON.stringify(session.systemPrompt ?? '')
      return ai.fauxAssistantMessage('done')
    },
  ])
  const settingsManager = pc.SettingsManager.inMemory({})
  const loader = new pc.DefaultResourceLoader({ cwd, agentDir, settingsManager, ...(off ? { noSkills: true, noContextFiles: true } : {}) })
  await loader.reload()
  ;({ session } = await pc.createAgentSession({
    cwd,
    agentDir,
    model: faux.getModel(),
    settingsManager,
    resourceLoader: loader,
    sessionManager: pc.SessionManager.create(cwd, join(work, `sessions-${label}`)),
  }))
  session.agent.streamFunction = faux.provider.streamSimple
  session._modelRuntime.hasConfiguredAuth = () => true
  await session.prompt('hello')
  return { skill: prompt.includes('DECOY-SKILL-WORDS'), context: prompt.includes('DECOY-CONTEXT-WORDS') }
}

const expect = (label, got, skill, context) => {
  console.log(`${label}: skill ${got.skill}, context ${got.context}`)
  if (got.skill !== skill || got.context !== context) failures.push(`${label} is not skill ${skill}, context ${context}`)
}

// One decoy for each context name Pi reads, each in a tree of its own.
for (const [at, name] of reads.context.entries()) {
  const above = join(work, `above-${at}`)
  decoy(above, name)
  mkdirSync(join(above, 'run'), { recursive: true })
  expect(`under a decoy with ${name}`, await run(`under-${at}`, join(above, 'run'), { off: sabotage === 'off' }), true, true)
}
const clear = join(work, 'clear')
mkdirSync(clear, { recursive: true })
if (sabotage === 'everywhere') decoy(work, 'AGENTS.md')
expect('with nothing above', await run('clear', clear), false, false)
const above = join(work, 'above-0')
expect('under a decoy, discovery switched off', await run('off', join(above, 'run'), { off: true }), false, false)

if (failures.length) {
  console.error(`the proof does not hold: ${failures.join('; ')}`)
  process.exit(1)
}
if (proving) {
  // The proof with its rule out must fail: Pi's discovery off where the decoys must be found, and
  // the decoys everywhere where nothing may be.
  for (const mode of ['off', 'everywhere']) {
    const fresh = join(workParent, `${work.split(sep).pop()}-${mode}`)
    const ran = spawnSync(process.execPath, [fileURLToPath(import.meta.url), piRoot, fresh], {
      env: { ...process.env, ABOVE_SABOTAGE: mode },
      encoding: 'utf8',
    })
    if (ran.status !== 1) {
      console.error(`the proof with sabotage ${mode} ended ${ran.status}, not 1`)
      process.exit(1)
    }
    console.log(`with its rule out (${mode}): the proof fails, as it must`)
  }
}
process.exit(0)
