// The installers against a real release, as the CI's installers job runs them
// on macOS and Windows (npm run install:real):
//
//   node install/real-install.mjs [--channel alpha|stable] [--dir DIR] [--shell powershell|pwsh] [--upgrade] [--downgrade] [--no-open]
//
// It reads the channel's feed on GitHub, and installs the release it names:
//
// - with the script as it is published (install/install.sh on a Mac,
//   install.ps1 on Windows), from GitHub, where the release has a signed
//   SHA256SUMS (3.0.7-alpha.1 and later);
// - else from a mirror on this machine: the release's own files from GitHub (its
//   SHA256SUMS and its DMG or installer, checked against each other), with a
//   signature of that SHA256SUMS by a key made for the run, installed by a test
//   copy of the script that trusts that key and differs from it in nothing else.
//
// First, from the mirror, a copy of the DMG or installer with one byte changed
// must be refused, with nothing installed. With --upgrade, the release before it
// is installed first (from the mirror), opened (unless --no-open), and the
// install of the new one must ask it to quit (a Mac) or stop and ask the person to (Windows), and upgrade it where it is. Each
// install is then held to the version: the app's own (Info.plist, Windows'
// uninstall entry) and the `cf` inside it. With --downgrade, the feed's release
// is installed (from the mirror), a feed naming the release before it must be
// refused for it (an installed ConsensFlow newer than the release is kept), and
// that release named with --version must go in in its place and open (unless
// --no-open); the run then ends with the feed's release installed again, an
// upgrade.
//
// On a Mac the app goes to DIR (--dir), which a run outside GitHub Actions must name: the
// ConsensFlow in /Applications is never touched by it. On Windows the per-user
// installer puts it where it puts it, over a ConsensFlow already installed for
// the user (the one its uninstall entry names): a run outside GitHub Actions refuses where
// there is one, unless --dir names the folder it is installed in, which says
// that this run may replace it. Outside GitHub Actions --upgrade and --downgrade run with
// --no-open on both: a ConsensFlow in use is never joined by another, nor ended
// (a Mac's is asked to stop, a Windows one's processes are stopped, the daemon
// too). GitHub Actions is told by GITHUB_ACTIONS, which only its runners set: CI
// is set by a great many tools, and by developers for their own.

import { Buffer } from 'node:buffer'
import { spawn, spawnSync } from 'node:child_process'
import crypto from 'node:crypto'
import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { parseArgs } from 'node:util'
import {
  PowerShellStartLock,
  pwshEnvironment,
  watchReady,
} from '../tests/support/powershell-start-lock.mjs'
import {
  documentOf,
  INSTALL_PS1,
  INSTALL_SH,
  makeKey,
  scriptedRelease,
  serve,
  testCopy,
} from './kit.mjs'
import { endListedProcesses } from './real-install-processes.mjs'

const GITHUB = 'https://github.com/ngvoicu/consensflow/releases'
/** Where the update feeds are served: the feeds branch, raw. */
const FEEDS = 'https://raw.githubusercontent.com/ngvoicu/consensflow/refs/heads/feeds'
const API = 'https://api.github.com/repos/ngvoicu/consensflow/releases?per_page=30'
const mac = process.platform === 'darwin'

const { values: options } = parseArgs({
  options: {
    channel: { type: 'string', default: 'alpha' },
    dir: { type: 'string' },
    shell: { type: 'string', default: 'powershell' },
    upgrade: { type: 'boolean', default: false },
    downgrade: { type: 'boolean', default: false },
    'no-open': { type: 'boolean', default: false },
  },
})

const pwsh = !mac && /^pwsh(?:\.exe)?$/i.test(path.win32.basename(options.shell))
const powershellStarts = new PowerShellStartLock()
const POWERSHELL_READY = '__CONSENSFLOW_PWSH_START_READY__'

function say(words) {
  console.log(`real-install: ${words}`)
}

function fail(words) {
  console.error(`real-install: ${words}`)
  process.exit(1)
}

async function download(url) {
  const headers =
    url.startsWith('https://api.github.com/') && process.env.GITHUB_TOKEN
      ? { authorization: `Bearer ${process.env.GITHUB_TOKEN}` }
      : {}
  const response = await fetch(url, { headers })
  if (!response.ok) return null
  return Buffer.from(await response.arrayBuffer())
}

/** The file of a release this platform installs. */
function artifactOf(version) {
  return mac ? `ConsensFlow_${version}_aarch64.dmg` : `ConsensFlow_${version}_x64-setup.exe`
}

const fetched = new Map()

/**
 * The release `version`'s SHA256SUMS and file, from GitHub, held to each other, and its
 * latest.json where it has one (downloaded once a run).
 */
async function releaseFiles(version) {
  if (!fetched.has(version)) fetched.set(version, await fetchRelease(version))
  return fetched.get(version)
}

async function fetchRelease(version) {
  const name = artifactOf(version)
  const sums = await download(`${GITHUB}/download/v${version}/SHA256SUMS`)
  const file = await download(`${GITHUB}/download/v${version}/${name}`)
  if (!sums || !file) fail(`could not download ${version}'s SHA256SUMS and ${name} from GitHub`)
  const listed = sums
    .toString('latin1')
    .split('\n')
    .find((line) => line.endsWith(`  ${name}`))
  const hash = crypto.createHash('sha256').update(file).digest('hex')
  if (!listed?.startsWith(hash))
    fail(`${name} from GitHub does not hash to what ${version}'s SHA256SUMS lists`)
  const latest = await download(`${GITHUB}/download/v${version}/latest.json`)
  return { sums: sums.toString('latin1'), name, file, latest: latest?.toString('utf8') }
}

/** The release before `version` that has this platform's file, by GitHub's list of releases. */
async function previousOf(version) {
  const list = JSON.parse((await download(API))?.toString('utf8') ?? '[]')
  const names = list.map((release) => release.tag_name.replace(/^v/, ''))
  const at = names.indexOf(version)
  const before = list
    .slice(at + 1)
    .find((release) =>
      release.assets.some((asset) => asset.name === artifactOf(release.tag_name.replace(/^v/, ''))),
    )
  if (at < 0 || !before)
    fail(`GitHub lists no release before ${version} with ${artifactOf('<version>')}`)
  return before.tag_name.replace(/^v/, '')
}

/** Runs the script at `script` with `env`, saying what it says; resolves to its status and words. */
function runScript(script, env, args = []) {
  const [program, words] = mac
    ? ['/bin/sh', [script, ...args]]
    : [
        options.shell,
        [
          '-NoProfile',
          '-ExecutionPolicy',
          'Bypass',
          '-Command',
          `${pwsh ? `[Console]::Out.Write('${POWERSHELL_READY}'); ` : ''}Get-Content -Raw -LiteralPath '${script}' | Invoke-Expression`,
        ],
      ]
  const start = () => {
    const baseEnv = { ...process.env, ...env }
    const child = spawn(program, words, { env: pwsh ? pwshEnvironment(baseEnv) : baseEnv })
    let out = ''
    const forward = (chunk) => {
      out += chunk
      process.stdout.write(chunk)
    }
    const ready = pwsh ? watchReady(child.stdout, POWERSHELL_READY, forward) : Promise.resolve()
    if (!pwsh) child.stdout.on('data', forward)
    child.stderr.on('data', forward)
    const result = new Promise((resolve) => {
      child.on('error', (error) => {
        forward(error.message)
        resolve({ status: 1, out })
      })
      child.on('close', (status) => resolve({ status, out }))
    })
    return { ready: pwsh ? Promise.race([ready, result]) : ready, value: result }
  }
  return pwsh ? powershellStarts.start(start) : start().value
}

// The `cf` asked for its version runs as a person's terminal runs it: without the variables a
// ConsensFlow window gives its member, under which it is that member's `cf` (as when this runs
// in one).
const cfEnv = Object.fromEntries(
  Object.entries(process.env).filter(([name]) => !name.toUpperCase().startsWith('CONSENSFLOW_')),
)

/** The version installed, as the app says it, and as the `cf` inside it says it. */
function installed(dir) {
  if (mac) {
    const app = path.join(dir, 'ConsensFlow.app')
    if (!existsSync(app)) return null
    const plist = spawnSync(
      '/usr/libexec/PlistBuddy',
      ['-c', 'Print :CFBundleShortVersionString', path.join(app, 'Contents/Info.plist')],
      { encoding: 'utf8' },
    )
    const cf = spawnSync(path.join(app, 'Contents/Resources/cli/bin/cf'), ['--version'], {
      encoding: 'utf8',
      env: cfEnv,
    })
    return { app: plist.stdout.trim(), cf: cf.stdout.trim(), where: app }
  }
  const entry = windowsEntry()
  if (!entry) return null
  const cf = spawnSync(path.join(entry.where, 'cli', 'bin', 'cf.exe'), ['--version'], {
    encoding: 'utf8',
    env: cfEnv,
  })
  return { app: entry.version, cf: cf.stdout.trim(), where: entry.where }
}

/** The ConsensFlow Windows lists for this user, by the per-user installer's uninstall entry: its version and folder, or null. */
function windowsEntry() {
  const entry = spawnSync(
    'powershell',
    [
      '-NoProfile',
      '-Command',
      "$e = Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ConsensFlow' -ErrorAction SilentlyContinue; if ($e) { $e.DisplayVersion; $e.InstallLocation.Trim('\"') }",
    ],
    { encoding: 'utf8' },
  )
  const [version, where] = entry.stdout.trim().split(/\r?\n/)
  return version && where ? { version, where } : null
}

/** Whether two Windows folders are the same one, as Windows takes names: by case, and either slash. */
function sameFolder(a, b) {
  const plain = (folder) => path.win32.resolve(folder).replace(/\\+$/, '').toLowerCase()
  return plain(a) === plain(b)
}

function expectInstalled(dir, version) {
  const found = installed(dir)
  if (!found || found.app !== version || found.cf !== version)
    fail(
      `after the install, the app says ${found?.app ?? 'nothing'} and its cf ${found?.cf ?? 'nothing'}, not ${version}`,
    )
  say(`installed ${version} in ${found.where}: the app and its cf say ${version}`)
  if (mac) {
    for (const words of [
      ['codesign', ['--verify', '--deep', '--strict', found.where]],
      ['/usr/sbin/spctl', ['--assess', '--type', 'execute', found.where]],
    ]) {
      const ran = spawnSync(words[0], words[1], { encoding: 'utf8' })
      if (ran.status !== 0) fail(`${words[0]} refuses the installed app: ${ran.stderr}`)
    }
  }
}

/** The processes of the installed app. */
function running(dir) {
  const where = installed(dir)?.where
  if (!where) return []
  if (mac) {
    return spawnSync('ps', ['-axo', 'pid=,comm='], { encoding: 'utf8' })
      .stdout.split('\n')
      .filter((line) => line.includes(`${where}/Contents/`))
  }
  const ran = spawnSync(
    'powershell',
    [
      '-NoProfile',
      '-Command',
      `@(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith('${where}\\', 'OrdinalIgnoreCase') }).Count`,
    ],
    { encoding: 'utf8' },
  )
  return Array.from({ length: Number(ran.stdout.trim()) || 0 })
}

async function openApp(dir) {
  const where = installed(dir).where
  if (mac) spawnSync('open', ['-g', where])
  else spawn(path.join(where, 'ConsensFlow.exe'), [], { detached: true, stdio: 'ignore' }).unref()
  for (let i = 0; i < 120; i++) {
    if (running(dir).length > 0) {
      await new Promise((resolve) => setTimeout(resolve, 15000))
      say(`the installed app is open (${running(dir).length} processes)`)
      return
    }
    await new Promise((resolve) => setTimeout(resolve, 1000))
  }
  fail('the installed app did not open within two minutes')
}

/** Ends the processes of the app this run installed and opened: the run's own, by their path. */
function closeApp(dir) {
  const where = installed(dir)?.where
  if (!where) return
  if (mac) {
    endListedProcesses(running(dir))
  } else {
    spawnSync(
      'powershell',
      [
        '-NoProfile',
        '-Command',
        `Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith('${where}\\', 'OrdinalIgnoreCase') } | Stop-Process -Force`,
      ],
      { encoding: 'utf8' },
    )
  }
}

/**
 * A mirror on this machine of the releases `versions`, signed by `key`, with the feed naming the
 * last: each release's own latest.json, so the oldest system it declares is held to this machine's
 * as the published script holds it (one with none, from before the feeds, is given a document of
 * its version that declares none), and the feed a copy of the last one's.
 */
async function mirror(versions, key, tamper) {
  const files = {}
  for (const version of versions) {
    const { sums, name, file, latest } = await releaseFiles(version)
    const served = Buffer.from(file)
    if (tamper && version === versions.at(-1)) served[Math.floor(served.length / 2)] ^= 1
    Object.assign(
      files,
      scriptedRelease('/releases', version, { [name]: served }, key, { sums, latest }),
    )
  }
  const last = versions.at(-1)
  Object.assign(files, {
    [`/feeds/${options.channel}/latest.json`]:
      files[`/releases/download/v${last}/latest.json`] ?? documentOf(last),
  })
  return serve(files)
}

if (!['alpha', 'stable'].includes(options.channel)) fail('--channel is alpha or stable')
if (!process.env.GITHUB_ACTIONS) {
  if (mac && !options.dir)
    fail(
      'on a Mac outside GitHub Actions, name the folder to install into with --dir (the ConsensFlow in /Applications is never touched)',
    )
  // The installer puts ConsensFlow over the one Windows lists, and a run that opens and ends it
  // (--downgrade) stops its processes by their path, the daemon too.
  const listed = mac ? null : windowsEntry()
  if (listed && !(options.dir && sameFolder(options.dir, listed.where)))
    fail(
      `on Windows outside GitHub Actions, ConsensFlow ${listed.version} is installed in ${listed.where}, and this run would replace it: if that is a ConsensFlow to replace (a test machine's), name its folder with --dir "${listed.where}"`,
    )
  // A second ConsensFlow opened on a machine in use would start a second daemon on its home, and
  // the one opened here is ended by its path.
  if ((options.upgrade || options.downgrade) && !options['no-open'])
    fail(
      'outside GitHub Actions, --upgrade and --downgrade run with --no-open: the ConsensFlow in use is never joined by another, nor ended',
    )
}
const dir = mac ? path.resolve(options.dir ?? '/Applications') : null
if (dir) mkdirSync(dir, { recursive: true })
const installEnv = mac ? { CONSENSFLOW_INSTALL_DIR: dir } : {}

const feed = JSON.parse(
  (await download(`${FEEDS}/${options.channel}/latest.json`))?.toString('utf8') ?? 'null',
)
if (!feed?.version) fail(`the ${options.channel} feed on GitHub names no version`)
const version = feed.version
const signed = (await download(`${GITHUB}/download/v${version}/SHA256SUMS.sig`)) !== null
say(
  `the ${options.channel} feed names ${version}; its SHA256SUMS is ${signed ? 'signed: it is installed from GitHub' : 'not signed (before 3.0.7-alpha.1): it is installed from a mirror'}`,
)

const work = mkdtempSync(path.join(os.tmpdir(), 'cf-real-install-'))
try {
  const key = makeKey()
  const copy = testCopy(
    mac ? INSTALL_SH : INSTALL_PS1,
    path.join(work, mac ? 'install.sh' : 'install.ps1'),
    key.keyLine,
  )
  const before = JSON.stringify(installed(dir))

  // A copy of the file with one byte changed is refused, and nothing is installed.
  const tampered = await mirror([version], key, true)
  try {
    const ran = await runScript(copy, {
      ...installEnv,
      CONSENSFLOW_RELEASES_URL: `${tampered.url}/releases`,
      CONSENSFLOW_FEEDS_URL: `${tampered.url}/feeds`,
      CONSENSFLOW_CHANNEL: options.channel,
      CONSENSFLOW_VERSION: '',
    })
    if (
      ran.status === 0 ||
      !/was changed: its SHA-256 is/.test(ran.out) ||
      !/nothing was installed/.test(ran.out)
    )
      fail('the changed file was not refused')
    if (JSON.stringify(installed(dir)) !== before)
      fail('the refused install changed what is installed')
    say(`${artifactOf(version)} with one byte changed was refused, and nothing was installed`)
  } finally {
    await tampered.close()
  }

  if (options.upgrade) {
    const previous = await previousOf(version)
    const local = await mirror([previous, version], key, false)
    try {
      const first = await runScript(copy, {
        ...installEnv,
        CONSENSFLOW_RELEASES_URL: `${local.url}/releases`,
        CONSENSFLOW_FEEDS_URL: `${local.url}/feeds`,
        CONSENSFLOW_VERSION: previous,
      })
      if (first.status !== 0) fail(`the install of ${previous} failed`)
      expectInstalled(dir, previous)
      if (!options['no-open']) await openApp(dir)
      const upgrade = () =>
        runScript(copy, {
          ...installEnv,
          CONSENSFLOW_RELEASES_URL: `${local.url}/releases`,
          CONSENSFLOW_FEEDS_URL: `${local.url}/feeds`,
          CONSENSFLOW_CHANNEL: options.channel,
          CONSENSFLOW_VERSION: '',
        })
      if (!options['no-open'] && !mac) {
        // Windows' installer asks the person to quit an open ConsensFlow and installs nothing.
        const refused = await upgrade()
        if (
          refused.status === 0 ||
          !/ConsensFlow is open\. Quit it, then run this installer again\./.test(refused.out)
        )
          fail('the install did not stop for the open app and ask for it to be quit')
        expectInstalled(dir, previous)
        closeApp(dir)
      }
      const second = await upgrade()
      if (second.status !== 0) fail(`the upgrade from ${previous} to ${version} failed`)
      if (!options['no-open'] && mac && !/was asked to quit/.test(second.out))
        fail('the upgrade did not ask the open app to quit')
      if (running(dir).length > 0) fail('the app still runs after the upgrade')
      expectInstalled(dir, version)
      say(
        `${previous} was upgraded to ${version} where it was${options['no-open'] ? '' : `, once the open app had quit when asked${mac ? '' : ' (Windows: the install stopped for it first)'}`}`,
      )
    } finally {
      await local.close()
    }
  }

  if (options.downgrade) {
    const previous = await previousOf(version)
    // The feed's release in, then a feed that names the release before it.
    const newer = await mirror([version], key, false)
    try {
      const first = await runScript(copy, {
        ...installEnv,
        CONSENSFLOW_RELEASES_URL: `${newer.url}/releases`,
        CONSENSFLOW_FEEDS_URL: `${newer.url}/feeds`,
        CONSENSFLOW_VERSION: version,
      })
      if (first.status !== 0) fail(`the install of ${version} failed`)
      expectInstalled(dir, version)
    } finally {
      await newer.close()
    }
    const older = await mirror([version, previous], key, false)
    try {
      const kept = await runScript(copy, {
        ...installEnv,
        CONSENSFLOW_RELEASES_URL: `${older.url}/releases`,
        CONSENSFLOW_FEEDS_URL: `${older.url}/feeds`,
        CONSENSFLOW_CHANNEL: options.channel,
        CONSENSFLOW_VERSION: '',
      })
      if (kept.status === 0 || !/is installed( in .*)?, newer than/.test(kept.out))
        fail(`a feed naming ${previous} was not refused with ${version} installed`)
      expectInstalled(dir, version)
      say(`a feed naming ${previous} was refused: ${version}, newer, is kept`)
      const back = await runScript(copy, {
        ...installEnv,
        CONSENSFLOW_RELEASES_URL: `${older.url}/releases`,
        CONSENSFLOW_FEEDS_URL: `${older.url}/feeds`,
        CONSENSFLOW_VERSION: previous,
      })
      if (back.status !== 0) fail(`the install of ${previous} named with --version failed`)
      expectInstalled(dir, previous)
      if (!options['no-open']) {
        await openApp(dir)
        closeApp(dir)
      }
      say(
        `${version} was taken back to ${previous}, named with --version${options['no-open'] ? '' : ', and it opens'}`,
      )
    } finally {
      await older.close()
    }
  }

  if (signed) {
    const ran = await runScript(
      mac ? INSTALL_SH : INSTALL_PS1,
      {
        ...installEnv,
        CONSENSFLOW_CHANNEL: options.channel,
        CONSENSFLOW_VERSION: '',
        CONSENSFLOW_RELEASES_URL: '',
        CONSENSFLOW_FEEDS_URL: '',
      },
      [],
    )
    if (ran.status !== 0) fail(`the published script did not install ${version} from GitHub`)
  } else {
    const local = await mirror([version], key, false)
    try {
      const ran = await runScript(copy, {
        ...installEnv,
        CONSENSFLOW_RELEASES_URL: `${local.url}/releases`,
        CONSENSFLOW_FEEDS_URL: `${local.url}/feeds`,
        CONSENSFLOW_CHANNEL: options.channel,
        CONSENSFLOW_VERSION: '',
      })
      if (ran.status !== 0) fail(`the install of ${version} from the mirror failed`)
    } finally {
      await local.close()
    }
  }
  expectInstalled(dir, version)
  say(
    `ConsensFlow ${version} installed ${signed ? 'from GitHub with the published script' : 'from the mirror (its release has no signed SHA256SUMS)'}`,
  )
} finally {
  rmSync(work, { recursive: true, force: true })
}
