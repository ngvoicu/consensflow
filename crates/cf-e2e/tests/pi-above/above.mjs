// What a published Pi puts in the system prompt it writes for a session in a folder that has a
// skill and a context file of someone's above it, offline, on Pi's own stand-in model (no login,
// no endpoint). It is the proof behind the kit's table of what is read from above (K4 section 9,
// row 15; `crates/cf-e2e/src/live/ground.rs` reads the same `reads.json`): the discovery is Pi's
// default, the folders are the run's. Run by the kit's offline proof (`cf_e2e::pi_proof`, `cargo
// xtask live pi-pin`) against each installed Pi it proves, the run's own `program` folder:
//
//   node above.mjs <the Pi's program folder> <fresh work folder>
//   node above.mjs --prove <the Pi's program folder> <fresh work folder>   (each rule out)
//
// Each failure is said with the assertion it is (`[context-list]`, `[skills-list]`, `[git-list]`,
// `[context-reaches]`, `[skill-visible]`, `[git-resolves]`, `[clear]`, `[off]`, `[loaded]`).
//
// It makes its own decoys (a `.agents/skills/decoy-skill` and an `AGENTS.md` in folders it made),
// never anyone's, and reads nothing else: both folders must be real folders under the real
// temporary folder, outside the real home, with nothing of what Pi reads from above on the way up;
// else it refuses to run. It prints only what the decoys came to, as true or false, and exits 1
// where any of them is not what the rule says: found below the decoys, not found with nothing
// above, not found with Pi's own discovery switched off, and the list of names it reads equal to
// the installed loader's own (`reads.json`).
import { spawnSync } from 'node:child_process'
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { dirname, join, resolve, sep } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

process.on('uncaughtException', () => {
  // A file system's error is said as one, never with its path.
  console.error('[error] the fixture met an error it does not say')
  process.exit(3)
})
process.on('unhandledRejection', () => {
  console.error('[error] the fixture met an error it does not say')
  process.exit(3)
})
const here = dirname(fileURLToPath(import.meta.url))
const argv = process.argv.slice(2)
const proving = argv[0] === '--prove'
const [piGiven, workGiven] = proving ? argv.slice(1) : argv
if (!piGiven || !workGiven) throw new Error('usage: above.mjs [--prove] <pi folder> <fresh work folder>')

const reads = JSON.parse(readFileSync(join(here, 'reads.json'), 'utf8'))
const sabotage = process.env.ABOVE_SABOTAGE ?? ''
// A rule out: one name taken from a group of the table, which that group's assertion must find.
if (sabotage === 'drop-context') reads.context = reads.context.slice(1)
if (sabotage === 'drop-skills') reads.skills = []
if (sabotage === 'drop-git') reads.git = []
const NAMES = [...new Set(Object.values(reads).flat().map((name) => name.split('/')[0]))]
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
for (const start of [workParent, dirname(piRoot)]) {
  for (let dir = start; ; dir = dirname(dir)) {
    for (const name of NAMES) {
      // A lookup that follows no link (a link, whole or broken, is there); any failure but a
      // plain absence is a refusal, as the kit's own check has it.
      let there
      try {
        lstatSync(join(dir, name))
        there = true
      } catch (failed) {
        if (failed?.code === 'ENOENT' || failed?.code === 'ENOTDIR') there = false
        else refuse('a folder above could not be looked at')
      }
      if (there) refuse(`something Pi reads from above lies above ${start === workParent ? 'the work folder' : 'the Pi folder'}`)
    }
    if (dirname(dir) === dir) break
  }
}

const pkg = join(piRoot, 'node_modules/@earendil-works')
// The files really loaded lie in the checked program: its entry and its whole tree, no link of it
// leading out, and no `node_modules` or `package.json` above it that a bare import could reach.
const leadsOut = (dir) => {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name)
    if (entry.isSymbolicLink()) {
      if (!within(real(path), piRoot)) return true
    } else if (entry.isDirectory() && leadsOut(path)) return true
  }
  return false
}
const loadedFailures = []
try {
  if (leadsOut(piRoot)) loadedFailures.push('[loaded] a link of the program leads outside it')
} catch {
  loadedFailures.push('[loaded] a file system error')
}
for (let dir = dirname(piRoot); ; dir = dirname(dir)) {
  for (const name of ['node_modules', 'package.json']) {
    if (existsSync(join(dir, name))) loadedFailures.push(`[loaded] ${name} lies above the program`)
  }
  if (dirname(dir) === dir) break
}
const entry = real(join(pkg, 'pi-coding-agent/dist/index.js'))
if (!within(entry, piRoot)) loadedFailures.push('[loaded] the entry is not in the program')
const pc = await import(pathToFileURL(entry).href)
const ai = await import(pathToFileURL(real(join(pkg, 'pi-ai/dist/index.js'))).href)

// The loader's own list of names, read from its source, equal to reads.json.
const dist = join(pkg, 'pi-coding-agent/dist/core')
const source = (file) => readFileSync(join(dist, file), 'utf8')
const listed = /const candidates = \[([^\]]*)\]/.exec(source('resource-loader.js'))
if (!listed) throw new Error("the loader's list of context files was not found")
const candidates = listed[1].split(',').map((name) => name.trim().replace(/^"|"$/g, '')).filter(Boolean)
const failures = [...loadedFailures]
if (JSON.stringify([...candidates].sort()) !== JSON.stringify([...reads.context].sort())) {
  failures.push("[context-list] reads.json's context files are not the loader's list")
}
const readsSkills = /join\(dir, "\.agents", "skills"\)/.test(source('package-manager.js'))
if (readsSkills !== reads.skills.includes('.agents/skills')) failures.push("[skills-list] reads.json's skills are not the loader's")
const readsGit = /join\(dir, "\.git"\)/.test(source('footer-data-provider.js')) || /join\(dir, "\.git"\)/.test(source('package-manager.js'))
if (readsGit !== reads.git.includes('.git')) failures.push("[git-list] reads.json's Git names are not the loader's")

mkdirSync(work, { recursive: true })
process.env.HOME = join(work, 'home')
mkdirSync(process.env.HOME)
const decoy = (root, contextName) => {
  mkdirSync(join(root, '.agents/skills/decoy-skill'), { recursive: true })
  writeFileSync(join(root, '.agents/skills/decoy-skill/SKILL.md'), '---\nname: decoy-skill\ndescription: DECOY-SKILL-WORDS\n---\nbody\n')
  writeFileSync(join(root, contextName), 'DECOY-CONTEXT-WORDS\n')
}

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

const expect = (assertion, label, got, skill, context) => {
  console.log(`${label}: skill ${got.skill}, context ${got.context}`)
  if (skill !== null && got.skill !== skill) failures.push(`[${assertion}] ${label}: skill is not ${skill}`)
  if (context !== null && got.context !== context) failures.push(`[${assertion}] ${label}: context is not ${context}`)
}

// One decoy for each context name Pi reads, each in a tree of its own: each reaches the context.
for (const [at, name] of reads.context.entries()) {
  const above = join(work, `above-${at}`)
  decoy(above, name)
  mkdirSync(join(above, 'run'), { recursive: true })
  expect('context-reaches', `under a decoy with ${name}`, await run(`under-${at}`, join(above, 'run'), { off: sabotage === 'off' }), null, true)
}
// A skill above is visible.
expect('skill-visible', 'under a decoy skill', await run('skill', join(work, 'above-0', 'run'), { off: sabotage === 'off' }), true, null)
// A `.git` above changes what the loader resolves as the repository: the skills walk stops at the
// repository's root, so a skill above a `.git` between it and the folder is no longer seen.
const repo = join(work, 'above-git')
decoy(repo, 'AGENTS.md')
mkdirSync(join(repo, 'project', sabotage === 'git' ? 'not-git' : '.git'), { recursive: true })
mkdirSync(join(repo, 'project', 'run'), { recursive: true })
expect('git-resolves', 'under a .git below a decoy skill', await run('git', join(repo, 'project', 'run')), false, null)
const clear = join(work, 'clear')
mkdirSync(clear, { recursive: true })
if (sabotage === 'everywhere') decoy(work, 'AGENTS.md')
expect('clear', 'with nothing above', await run('clear', clear), false, false)
const above = join(work, 'above-0')
expect('off', 'under a decoy, discovery switched off', await run('off', join(above, 'run'), { off: true }), false, false)

if (failures.length) {
  console.error(`the proof does not hold: ${failures.join('; ')}`)
  process.exit(1)
}
if (proving) {
  // The proof with each rule out must fail on its own assertion: Pi's discovery off where the
  // decoys must be found, the decoys everywhere where nothing may be, no `.git` where one must
  // stop the walk, and a name taken out of each group of the table.
  for (const [mode, assertion] of [['off', 'context-reaches'], ['everywhere', 'clear'], ['git', 'git-resolves'], ['drop-context', 'context-list'], ['drop-skills', 'skills-list'], ['drop-git', 'git-list']]) {
    const fresh = join(workParent, `${work.split(sep).pop()}-${mode}`)
    const ran = spawnSync(process.execPath, [fileURLToPath(import.meta.url), piRoot, fresh], {
      env: { ...process.env, ABOVE_SABOTAGE: mode },
      encoding: 'utf8',
    })
    if (ran.status !== 1 || !ran.stderr.includes(`[${assertion}]`)) {
      console.error(`the proof with ${mode} out ended ${ran.status}, not 1 on [${assertion}]`)
      process.exit(1)
    }
    console.log(`with its rule out (${mode}): the proof fails on [${assertion}], as it must`)
  }
}
process.exit(0)
