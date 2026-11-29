// Pi's own rule of a managed install, on an installed Pi the kit proves (K4 section 9, row 1): the
// control that the kit's refusal of `PI_MANAGED_INSTALL_ROOT` stands on. Started by the kit's
// offline proof (`cf_e2e::pi_proof`) on the run's own `program` folder, in folders of its own:
//
//   node managed.mjs <the Pi's program folder> <fresh work folder>
//
// Given a managed install that is not its own (a decoy's, in the installer's layout), Pi's
// `--version` leaves the decoy's staging; given a throwaway one that is its own (its `releases`
// holding the running package), it removes the staging: the test can see a cleaning. It prints
// only what the staging folders came to, and exits 1 where either is not so (`[foreign-kept]`,
// `[own-cleaned]`).
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, realpathSync, symlinkSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'

process.on('uncaughtException', () => {
  console.error('[error] the fixture met an error it does not say')
  process.exit(3)
})
const [programGiven, work] = process.argv.slice(2)
if (!programGiven || !work) throw new Error('usage: managed.mjs <program folder> <fresh work folder>')
const program = realpathSync(programGiven)
const cli = join(program, 'node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js')
if (existsSync(work)) throw new Error('the work folder is not fresh')
const marker = JSON.stringify({ kind: 'pi-managed-install', schemaVersion: 1, layout: 'releases-v1' })
const managedRoot = (name, releases) => {
  const root = join(work, name)
  mkdirSync(join(root, 'staging/update-decoy'), { recursive: true })
  writeFileSync(join(root, 'staging/update-decoy/staged'), 'staged')
  writeFileSync(join(root, 'managed-install.json'), marker)
  releases(join(root, 'releases'))
  return root
}
const foreign = managedRoot('foreign', (releases) => mkdirSync(join(releases, '1.0.0'), { recursive: true }))
// Its own: the running package below its `releases` (Pi resolves that folder before it asks), as
// the installer lays a release out.
const own = managedRoot('own', (releases) => symlinkSync(dirname(program), releases))
const home = join(work, 'home')
mkdirSync(join(home, 'agent'), { recursive: true })
const version = (root) =>
  spawnSync(process.execPath, [cli, '--version'], {
    cwd: work,
    env: {
      PATH: '/usr/bin:/bin',
      HOME: home,
      PI_CODING_AGENT_DIR: join(home, 'agent'),
      TMPDIR: work,
      PI_OFFLINE: '1',
      PI_TELEMETRY: '0',
      PI_MANAGED_INSTALL_ROOT: root,
    },
    encoding: 'utf8',
  })
version(foreign)
version(own)
const foreignKept = existsSync(join(foreign, 'staging/update-decoy'))
const ownCleaned = !existsSync(join(own, 'staging/update-decoy'))
console.log(`a managed install not its own: staging kept ${foreignKept}; its own: staging cleaned ${ownCleaned}`)
const failures = []
if (!foreignKept) failures.push("[foreign-kept] Pi cleaned a managed install's staging that is not its own")
if (!ownCleaned) failures.push('[own-cleaned] Pi left its own managed staging: the control sees no cleaning')
if (failures.length) {
  console.error(failures.join('; '))
  process.exit(1)
}
process.exit(0)
