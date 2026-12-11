// The Windows installer (install/install.ps1) against a scripted feed, in
// Windows PowerShell 5.1 and PowerShell 7: what it reads, every check it makes
// before it runs the installer, and what it refuses. Its test copies trust a
// test key, read no uninstall entry of this machine, and find the app under a
// LOCALAPPDATA of the case's own. Running the real installer is the run against
// a real release, install/real-install.mjs. On Linux and macOS, where
// PowerShell 7 may be, only the refusal in plain words is run.

import assert from 'node:assert/strict'
import { Buffer } from 'node:buffer'
import { spawn, spawnSync } from 'node:child_process'
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs'
import net from 'node:net'
import os from 'node:os'
import path from 'node:path'
import { after, before, describe, test } from 'node:test'

import {
  documentOf,
  feedOf,
  INSTALL_PS1,
  makeKey,
  scriptedRelease,
  serve,
  signedName,
  sumsOf,
  testCopy,
  VERSION_ORDER,
} from '../install/kit.mjs'
import { installerTestKey } from './support/installer-test-keys.mjs'
import { endOwned } from './support/owned-child.mjs'
import { PowerShellStartLock, pwshEnvironment } from './support/powershell-start-lock.mjs'

const windows = process.platform === 'win32'
const powershellStarts = new PowerShellStartLock()
const POWERSHELL_READY = '__CONSENSFLOW_TEST_POWERSHELL_READY__'
const UNINSTALL_ENTRY =
  "'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ConsensFlow'"
const MACHINE_ENTRIES =
  "$machineEntries = @('HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ConsensFlow', 'HKLM:\\Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\ConsensFlow')"
// The line that reads this PC's Windows version: the cases' copies say another in its place.
const RUNNING =
  "$running = try { [string](Get-CimInstance Win32_OperatingSystem -ErrorAction Stop).Version } catch { '' }"
// Where the cases keep the uninstall entries they make, each under a name of its own.
const TEST_KEYS = 'HKCU\\Software\\ConsensFlow-installer-tests'

function onPath(program) {
  return spawnSync(windows ? 'where' : 'which', [program], { encoding: 'utf8' }).status === 0
}

const shells = [
  ['Windows PowerShell', 'powershell', windows],
  ['PowerShell 7', 'pwsh', onPath('pwsh')],
].filter(([, , available]) => available)

const setupName = (version) => `ConsensFlow_${version}_x64-setup.exe`

// PowerShell writes a file of this kind into TEMP every time it starts a script, and removes it itself
// (`__PSScriptPolicyTest_myzyvayh.elf.ps1`): a test that takes any sole entry of TEMP for the installer's
// folder found it, and failed (CI run 42055791085, job checks (windows-latest)).
const POWERSHELL_OWN_FILE = '__PSScriptPolicyTest_te5t1ngx.tmp.ps1'
const POWERSHELL_OWN = /^__PSScriptPolicyTest_.*\.ps1$/i

/** What is in a case's TEMP, except PowerShell's own policy probes and Unix .NET's shared-memory folder. */
const inTemp = (folder) =>
  readdirSync(folder).filter(
    (name) => !POWERSHELL_OWN.test(name) && (windows || name !== '.dotnet'),
  )

/** The folder the run of process `pid` made in `temp`, by what the installer names it, once it has. */
const folderOfRun = (temp, pid) =>
  inTemp(temp).find((name) =>
    new RegExp(`^consensflow-install\\.${pid}\\.[0-9a-f]{12}$`).test(name),
  )

/**
 * The folder `dir` as `shell` reads it when it is TEMP: the script names its folders by
 * `[IO.Path]::GetTempPath()`, which gives the long form of a TEMP given in its short one
 * (GitHub's runner's is `C:\Users\RUNNER~1\…`, and the script said `C:\Users\runneradmin\…`).
 * The cases' paths are made below it, so what they expect is what the script says.
 */
async function boundSync(shell, run) {
  return shell === 'pwsh'
    ? powershellStarts.start(() => ({ ready: Promise.resolve(), value: run() }))
    : run()
}

async function asTempOf(shell, dir) {
  if (!windows) return dir
  const read = await boundSync(shell, () =>
    spawnSync(shell, ['-NoProfile', '-NonInteractive', '-Command', '[IO.Path]::GetTempPath()'], {
      encoding: 'utf8',
      env: pwshEnvironment({
        ...process.env,
        TEMP: dir,
        TMP: dir,
        XDG_CACHE_HOME: path.join(dir, 'ps-cache'),
      }),
    }),
  )
  assert.equal(read.status, 0, read.stderr)
  return read.stdout.trim().replace(/\\+$/, '')
}

for (const [label, shell] of shells) {
  // All PowerShell 7 callers in the run take the same file lock until the
  // script has begun; Windows' special-folder cache does not follow XDG.
  const boundStarts = shell === 'pwsh'
  test(`install.ps1 orders versions as SemVer does, in ${label}`, async () => {
    const lines = readFileSync(INSTALL_PS1, 'utf8').split('\n')
    const from = lines.findIndex((line) => line.trim() === '# version order: begin')
    const to = lines.findIndex((line) => line.trim() === '# version order: end')
    assert.ok(from >= 0 && to > from, 'install.ps1 marks its order of versions')
    const work = mkdtempSync(path.join(os.tmpdir(), 'cf-version-order-'))
    try {
      const script = path.join(work, 'order.ps1')
      writeFileSync(
        script,
        `${lines.slice(from + 1, to).join('\n')}\n${VERSION_ORDER.map(([a, b]) => `[bool](Test-CfNewer '${a}' '${b}')`).join('\n')}\n`,
      )
      const ran = await boundSync(shell, () =>
        spawnSync(
          shell,
          ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', script],
          {
            encoding: 'utf8',
            env: pwshEnvironment({ ...process.env, XDG_CACHE_HOME: path.join(work, 'ps-cache') }),
          },
        ),
      )
      assert.equal(ran.status, 0, ran.stderr)
      const said = ran.stdout.trim().split(/\r?\n/)
      VERSION_ORDER.forEach(([a, b, newer], at) => {
        assert.equal(said[at], newer ? 'True' : 'False', `${a} after ${b}`)
      })
    } finally {
      rmSync(work, { recursive: true, force: true })
    }
  })

  // The floor the app holds an update to (app/src-tauri/src/updates/floor.rs), as install.ps1
  // holds a release to it, and the version it reads of a document: run on any machine that has
  // the shell, Windows or not, from the script's own marked lines.
  test(`install.ps1 holds a release to the Windows its latest.json declares, and reads the document's own version, in ${label}`, async () => {
    const lines = readFileSync(INSTALL_PS1, 'utf8').split('\n')
    const from = lines.findIndex((line) => line.trim() === '# system floor: begin')
    const to = lines.findIndex((line) => line.trim() === '# system floor: end')
    assert.ok(from >= 0 && to > from, 'install.ps1 marks its floor')
    const needs = (windows) => ({ consensflow: { minimum_system: { windows } } })
    const UNREADABLE =
      /^the oldest Windows ConsensFlow 3\.0\.7 runs on could not be read from the feed\. See the page/
    const floors = [
      [{}, '10.0.19045', 'ok'],
      [{ consensflow: {} }, '10.0.19045', 'ok'],
      [{ consensflow: { minimum_system: {} } }, '', 'ok'],
      [{ consensflow: { minimum_system: { macos: '99.0' } } }, '10.0.19045', 'ok'],
      [needs('10.0.19045'), '10.0.19045', 'ok'],
      [needs('10.0'), '10.0.19045', 'ok'],
      [needs('10.0.26100'), '10.0.26100.1', 'ok'],
      [needs('10.0.9'), '10.0.10', 'ok'],
      [needs('10.0.26100'), '10.0.26100-beta', 'ok'],
      [
        needs('10.0.22000'),
        '10.0.19045',
        /^ConsensFlow 3\.0\.7 needs Windows 10\.0\.22000 or later, as the feed says\. This PC has Windows 10\.0\.19045\.$/,
      ],
      [needs('99.0'), '10.0.19045', /needs Windows 99\.0 or later/],
      [
        needs('10.0'),
        '',
        /needs Windows 10\.0 or later, as the feed says, and this PC's Windows version could not be read/,
      ],
      [needs('10.0'), 'unknown', /this PC's Windows version could not be read \('unknown'\)/],
      ...[
        needs(10),
        needs('10.0-beta'),
        needs('1.2.3.4'),
        needs(''),
        needs('1234567890'),
        needs({ version: '10.0' }),
        needs(null),
        { consensflow: { minimum_system: '10.0' } },
        { consensflow: { minimum_system: [{ windows: '10.0' }] } },
        { consensflow: '10.0' },
        { consensflow: null },
        { consensflow: [{ minimum_system: { windows: '99.0' } }] },
      ].map((declared) => [declared, '10.0.19045', UNREADABLE]),
    ]
    const versions = [
      [
        JSON.stringify({
          ...JSON.parse(documentOf('3.0.7')),
          extension: { version: '3.0.7-alpha.2' },
        }),
        '3.0.7',
      ],
      [
        JSON.stringify({
          extension: { version: '3.0.7-alpha.2' },
          ...JSON.parse(documentOf('3.0.7')),
        }),
        '3.0.7',
      ],
      ['{"notes":"none","extension":{"version":"3.0.7-alpha.2"}}', ''],
      [`[${documentOf('3.0.7-alpha.2')}]`, ''],
      [` \n [${documentOf('3.0.7-alpha.2')}]`, ''],
      ['{"version":3.07}', ''],
      ['{"Version":"3.0.7"}', ''],
      ['not json', ''],
    ]
    const work = mkdtempSync(path.join(os.tmpdir(), 'cf-system-floor-'))
    try {
      const quoted = (text) => `'${text.replaceAll("'", "''")}'`
      const calls = []
      floors.forEach(([declared, running], at) => {
        const file = path.join(work, `floor-${at}.json`)
        writeFileSync(file, documentOf('3.0.7', declared))
        calls.push(
          `$p = Get-CfFloorProblem (Read-CfDocument ${quoted(file)}) '3.0.7' 'the feed' ${quoted(running)} 'the page'; if ($p) { $p } else { 'ok' }`,
        )
      })
      versions.forEach(([text], at) => {
        const file = path.join(work, `version-${at}.json`)
        writeFileSync(file, text)
        calls.push(`'version=' + (Get-CfDocumentVersion (Read-CfDocument ${quoted(file)}))`)
      })
      const script = path.join(work, 'floor.ps1')
      writeFileSync(
        script,
        `$ErrorActionPreference = 'Stop'\n${lines.slice(from + 1, to).join('\n')}\n${calls.join('\n')}\n`,
      )
      const ran = await boundSync(shell, () =>
        spawnSync(
          shell,
          ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', script],
          {
            encoding: 'utf8',
            env: pwshEnvironment({ ...process.env, XDG_CACHE_HOME: path.join(work, 'ps-cache') }),
          },
        ),
      )
      assert.equal(ran.status, 0, ran.stderr)
      const said = ran.stdout.trim().split(/\r?\n/)
      assert.equal(said.length, floors.length + versions.length, ran.stdout)
      floors.forEach(([declared, running, expected], at) => {
        const what = `${JSON.stringify(declared)} on ${JSON.stringify(running)}`
        if (expected === 'ok') assert.equal(said[at], 'ok', what)
        else assert.match(said[at], expected, what)
      })
      versions.forEach(([text, version], at) => {
        assert.equal(said[floors.length + at], `version=${version}`, text)
      })
    } finally {
      rmSync(work, { recursive: true, force: true })
    }
  })

  describe(`install.ps1 in ${label}`, () => {
    let work
    let key
    let server
    let ownsRegistry = false
    const files = {}
    // Bytes that stand for an installer: the cases stop before one would run.
    const setup = Buffer.from('MZ not an installer')

    function publish(version, options = {}, artifacts = { [setupName(version)]: setup }) {
      for (const at of Object.keys(files)) {
        if (at.includes(`/v${version}/`)) delete files[at]
      }
      Object.assign(files, scriptedRelease('/releases', version, artifacts, key, options))
    }

    /**
     * A fresh case: its own folders, and a test copy that reads uninstall entries of its own
     * (made by `entry`), with `replacements` made too.
     */
    function freshCase(replacements = []) {
      const dir = mkdtempSync(path.join(work, 'case-'))
      const name = path.basename(dir)
      const user = `${installerTestKey(TEST_KEYS, work)}\\${name}-user`
      const machine = `${installerTestKey(TEST_KEYS, work)}\\${name}-machine`
      const script = testCopy(INSTALL_PS1, path.join(dir, 'install.ps1'), key.keyLine, [
        [UNINSTALL_ENTRY, `'${user.replace('HKCU', 'HKCU:')}'`],
        [MACHINE_ENTRIES, `$machineEntries = @('${machine.replace('HKCU', 'HKCU:')}')`],
        ...replacements,
      ])
      // Stop-Process is a recorder in the test copy: the shipped script never calls it, and a
      // plant that makes it end the open app's processes ends nothing and leaves its mark. The
      // marker's path comes through the environment: no quoting of a path in the script.
      const stopped = path.join(dir, 'stopped')
      writeFileSync(
        script,
        `function Stop-Process { [IO.File]::AppendAllText($env:CF_TEST_STOPPED, "stop\`n") }\n${readFileSync(script, 'utf8')}`,
      )
      if (boundStarts) {
        writeFileSync(script, `Write-Output '${POWERSHELL_READY}'\n${readFileSync(script, 'utf8')}`)
      }
      for (const folder of ['tmp', 'local']) mkdirSync(path.join(dir, folder))
      // What PowerShell writes into TEMP itself and removes, here left in it: what a case reads of
      // TEMP is the installer's, and this is none of it (CI run 42055791085, T-1244).
      writeFileSync(path.join(dir, 'tmp', POWERSHELL_OWN_FILE), '')
      return {
        dir,
        script,
        tmp: path.join(dir, 'tmp'),
        local: path.join(dir, 'local'),
        stopped,
        user,
        machine,
      }
    }

    /** Makes the uninstall entry `key` say ConsensFlow `version` is installed in `location`. */
    function entry(key, version, location) {
      for (const [name, value] of [
        ['DisplayName', 'ConsensFlow'],
        ['DisplayVersion', version],
        ['InstallLocation', `"${location}"`],
      ]) {
        const made = spawnSync('reg', ['add', key, '/v', name, '/d', value, '/f'], {
          encoding: 'utf8',
        })
        assert.equal(made.status, 0, made.stderr)
        ownsRegistry = true
      }
    }

    function install(at, args = [], { env = {}, launcher, onStart } = {}) {
      const cache = mkdtempSync(path.join(at.dir, 'ps-cache-'))
      const words = [
        '-NoProfile',
        '-NonInteractive',
        '-ExecutionPolicy',
        'Bypass',
        '-File',
        at.script,
        ...args,
      ]
      const [program, all] = launcher ? [launcher, ['/d', '/c', shell, ...words]] : [shell, words]
      const start = () => {
        const child = spawn(program, all, {
          env: pwshEnvironment({
            ...process.env,
            TEMP: at.tmp,
            TMP: at.tmp,
            TMPDIR: at.tmp,
            LOCALAPPDATA: at.local,
            CF_TEST_STOPPED: at.stopped,
            CONSENSFLOW_RELEASES_URL: `${server.url}/releases`,
            CONSENSFLOW_FEEDS_URL: `${server.url}/feeds`,
            CONSENSFLOW_CHANNEL: '',
            CONSENSFLOW_VERSION: '',
            ...env,
            XDG_CACHE_HOME: cache,
          }),
        })
        onStart?.(child)
        let out = ''
        let readyNow
        const ready = new Promise((resolve) => {
          readyNow = resolve
        })
        child.stdout.on('data', (chunk) => {
          out += chunk
          if (out.includes(POWERSHELL_READY)) readyNow()
        })
        child.stderr.on('data', (chunk) => {
          out += chunk
        })
        const result = new Promise((resolve, reject) => {
          child.on('error', (error) => {
            readyNow()
            reject(error)
          })
          child.on('close', (status) => {
            readyNow()
            resolve({
              status,
              out: out.replaceAll(POWERSHELL_READY, '').replace(/\s*\r?\n\s*/g, ' '),
            })
          })
        })
        // The lock waits for readiness before it returns this promise; a failed spawn can
        // reject first. Keep it observed here and still propagate it to the caller.
        result.catch(() => {})
        return { ready, value: result }
      }
      return boundStarts ? powershellStarts.start(start) : start().value
    }

    function assertRefused(at, ran, words) {
      assert.notEqual(ran.status, 0, ran.out)
      assert.match(ran.out, words)
      assert.match(ran.out, /nothing was installed/)
      assert.deepEqual(inTemp(at.tmp), [], "the run's own folder is gone")
    }

    before(async () => {
      work = mkdtempSync(path.join(os.tmpdir(), 'cf-install-ps1-'))
      work = await asTempOf(shell, work)
      if (windows) {
        const existing = spawnSync('reg', ['query', installerTestKey(TEST_KEYS, work)], {
          encoding: 'utf8',
        })
        assert.notEqual(existing.status, 0, 'the suite registry key already exists')
      }
      key = makeKey()
      Object.assign(
        files,
        feedOf('/feeds', 'stable', '3.0.7'),
        feedOf('/feeds', 'alpha', '3.0.7-alpha.2'),
      )
      for (const version of ['3.0.7-alpha.1', '3.0.7-alpha.2', '3.0.7']) publish(version)
      server = await serve(files)
    })

    after(async () => {
      await server?.close()
      if (windows && ownsRegistry)
        spawnSync('reg', ['delete', installerTestKey(TEST_KEYS, work), '/f'])
      if (work) rmSync(work, { recursive: true, force: true })
    })

    test('each concurrent PowerShell installer has its own Unix cache', {
      skip: windows && 'Windows PowerShell 7 uses a system special folder, not XDG_CACHE_HOME',
    }, async () => {
      const outside = path.join(work, 'outside-cache')
      mkdirSync(outside)
      writeFileSync(path.join(outside, 'keep'), 'untouched')
      const cases = [freshCase(), freshCase()]
      for (const at of cases) {
        writeFileSync(
          at.script,
          [
            `Write-Output '${POWERSHELL_READY}'`,
            '$cache = $env:XDG_CACHE_HOME',
            '[IO.Directory]::CreateDirectory($cache) | Out-Null',
            "[IO.File]::WriteAllText((Join-Path $cache 'who'), $env:CF_CACHE_TEST)",
            "Write-Output ('cache=' + $cache)",
          ].join('\n'),
        )
      }
      const results = await Promise.all(
        cases.map((at, i) =>
          install(at, [], {
            env: { XDG_CACHE_HOME: outside, CF_CACHE_TEST: String(i) },
          }),
        ),
      )
      for (const [i, at] of cases.entries()) {
        assert.equal(results[i].status, 0, results[i].out)
        assert.match(results[i].out.trim(), /^cache=/)
        const cache = results[i].out.trim().slice('cache='.length)
        assert.equal(path.dirname(cache), at.dir)
        assert.match(path.basename(cache), /^ps-cache-/)
        assert.equal(readFileSync(path.join(cache, 'who'), 'utf8'), String(i))
      }
      assert.deepEqual(readdirSync(outside), ['keep'])
      assert.equal(readFileSync(path.join(outside, 'keep'), 'utf8'), 'untouched')
    })

    test('Linux and macOS are refused in plain words', {
      skip: windows && 'this is Windows',
    }, async () => {
      const at = freshCase()
      const from = server.asked.length
      const ran = await install(at)
      const words =
        process.platform === 'linux'
          ? /ConsensFlow is made for macOS and Windows only; there is no Linux build\./
          : /this is the installer for Windows\. On a Mac, run in Terminal: sh install\/install\.sh/
      assertRefused(at, ran, words)
      assert.equal(server.asked.length, from, 'nothing was downloaded')
    })

    describe('on Windows', { skip: !windows && 'the rest runs on Windows' }, () => {
      /** The release a case downloaded, by what it asked the server for. */
      function downloaded(from) {
        return server.asked.slice(from).filter((asked) => !asked.includes('/feeds/'))
      }

      test('an installer that cannot start reports the spawn error', async () => {
        const at = freshCase()
        await assert.rejects(
          install(at, [], { launcher: path.join(at.dir, 'missing-launcher.exe') }),
          {
            code: 'ENOENT',
          },
        )
      })

      test('--help says how to install and uninstall', async () => {
        const ran = await install(freshCase(), ['--help'])
        assert.equal(ran.status, 0, ran.out)
        assert.match(ran.out, /--alpha/)
        assert.match(
          ran.out,
          /Uninstall: Settings > Apps > Installed apps > ConsensFlow > Uninstall/,
        )
      })

      test('an option it does not know, a version that is no release number, and a channel that is none, are refused', async () => {
        assert.match((await install(freshCase(), ['--beta'])).out, /unknown option '--beta'/)
        assert.match(
          (await install(freshCase(), ['--version', 'latest; rm'])).out,
          /a version is a release number/,
        )
        assert.match(
          (await install(freshCase(), [], { env: { CONSENSFLOW_CHANNEL: 'nightly' } })).out,
          /the channel is stable or alpha/,
        )
      })

      test('a PC that is not x64 is refused', async () => {
        const at = freshCase()
        assertRefused(
          at,
          await install(at, [], { env: { PROCESSOR_ARCHITECTURE: 'ARM64' } }),
          /made for x64[\s\S]*this PC's is ARM64/,
        )
      })

      // Each of these stops at the installer's hash, before anything would run: the bytes served
      // under its name are not the ones its SHA256SUMS lists.
      const stopAtHash = (version) =>
        publish(version, { sums: sumsOf({ [setupName(version)]: 'other bytes' }) })

      test("the stable feed's release by default, the alpha feed's with --alpha or CONSENSFLOW_CHANNEL, and --version's without a feed", async () => {
        for (const version of ['3.0.7-alpha.1', '3.0.7-alpha.2', '3.0.7']) stopAtHash(version)
        try {
          const cases = [
            [[], {}, '3.0.7', true],
            [['--alpha'], {}, '3.0.7-alpha.2', true],
            [[], { CONSENSFLOW_CHANNEL: 'alpha' }, '3.0.7-alpha.2', true],
            [['--version', 'v3.0.7-alpha.1'], {}, '3.0.7-alpha.1', false],
            [[], { CONSENSFLOW_VERSION: '3.0.7-alpha.1' }, '3.0.7-alpha.1', false],
          ]
          for (const [args, env, version, feed] of cases) {
            const at = freshCase()
            const from = server.asked.length
            const ran = await install(at, args, { env })
            assertRefused(
              at,
              ran,
              new RegExp(`${setupName(version).replaceAll('.', '\\.')} was changed`),
            )
            assert.equal(
              server.asked.slice(from).some((asked) => asked.includes('/feeds/')),
              feed,
              `${args} ${JSON.stringify(env)}: a feed read`,
            )
            assert.deepEqual(downloaded(from), [
              `/releases/download/v${version}/latest.json`,
              `/releases/download/v${version}/SHA256SUMS`,
              `/releases/download/v${version}/SHA256SUMS.sig`,
              `/releases/download/v${version}/${setupName(version)}`,
            ])
          }
        } finally {
          for (const version of ['3.0.7-alpha.1', '3.0.7-alpha.2', '3.0.7']) publish(version)
        }
      })

      test('a release is held to the Windows its latest.json declares, before anything of it is downloaded', async () => {
        const needs = (windows) => ({ consensflow: { minimum_system: { windows } } })
        const onPc = (version) => [[RUNNING, `$running = '${version}'`]]
        Object.assign(files, feedOf('/feeds', 'stable', '3.0.7', needs('99.0')))
        publish('3.0.7', { latest: documentOf('3.0.7', needs('99.0')) })
        try {
          const own = '/releases/download/v3.0.7/latest.json'
          const checked = [
            own,
            '/releases/download/v3.0.7/SHA256SUMS',
            '/releases/download/v3.0.7/SHA256SUMS.sig',
          ]
          for (const [args, env, asked] of [
            [[], {}, ['/feeds/stable/latest.json', ...checked]],
            [['--version', '3.0.7'], {}, checked],
            [[], { CONSENSFLOW_VERSION: '3.0.7' }, checked],
          ]) {
            const at = freshCase(onPc('10.0.19045'))
            const from = server.asked.length
            assertRefused(
              at,
              await install(at, args, { env }),
              new RegExp(
                `ConsensFlow 3\\.0\\.7 needs Windows 99\\.0 or later, as .*\\/releases\\/download\\/v3\\.0\\.7\\/latest\\.json says\\. This PC has Windows 10\\.0\\.19045\\.`,
              ),
            )
            assert.deepEqual(server.asked.slice(from), asked, 'no installer was downloaded')
          }
          // At the minimum, the release goes on to its checks (here it stops at the installer's hash).
          Object.assign(files, feedOf('/feeds', 'stable', '3.0.7', needs('10.0.19045')))
          publish('3.0.7', {
            latest: documentOf('3.0.7', needs('10.0.19045')),
            sums: sumsOf({ [setupName('3.0.7')]: 'other bytes' }),
          })
          const at = freshCase(onPc('10.0.19045'))
          assertRefused(at, await install(at), /ConsensFlow_3\.0\.7_x64-setup\.exe was changed/)
          // A Windows whose version cannot be read is refused where a minimum is declared.
          const unknown = freshCase(onPc(''))
          assertRefused(
            unknown,
            await install(unknown),
            /needs Windows 10\.0\.19045 or later, as .* says, and this PC's Windows version could not be read/,
          )
        } finally {
          Object.assign(files, feedOf('/feeds', 'stable', '3.0.7'))
          publish('3.0.7')
        }
      })

      test("a release the feed says runs on this PC is held to its own signed latest.json's minimum on the default route too", async () => {
        const needs = (windows) => ({ consensflow: { minimum_system: { windows } } })
        Object.assign(files, feedOf('/feeds', 'stable', '3.0.7', needs('10.0.19045')))
        publish('3.0.7', { latest: documentOf('3.0.7', needs('10.0.26100')) })
        try {
          const at = freshCase([[RUNNING, `$running = '10.0.19045'`]])
          const from = server.asked.length
          assertRefused(
            at,
            await install(at),
            /ConsensFlow 3\.0\.7 needs Windows 10\.0\.26100 or later, as .*\/releases\/download\/v3\.0\.7\/latest\.json says\. This PC has Windows 10\.0\.19045\./,
          )
          assert.ok(
            !server.asked.slice(from).some((asked) => asked.endsWith('-setup.exe')),
            'no installer was downloaded',
          )
          // A latest.json the signed list does not list as it is judges nothing.
          publish('3.0.7', {
            latest: documentOf('3.0.7', needs('10.0.26100')),
            sums: sumsOf({
              [setupName('3.0.7')]: 'other bytes',
              'latest.json': documentOf('3.0.7', needs('10.0.19045')),
            }),
            listsLatest: false,
          })
          const swapped = freshCase([[RUNNING, `$running = '10.0.19045'`]])
          assertRefused(
            swapped,
            await install(swapped),
            /latest\.json is not the file 3\.0\.7's SHA256SUMS lists/,
          )
          publish('3.0.7', {
            sums: sumsOf({ [setupName('3.0.7')]: 'other bytes' }),
            listsLatest: false,
          })
          const unlisted = freshCase([[RUNNING, `$running = '10.0.19045'`]])
          assertRefused(
            unlisted,
            await install(unlisted),
            /3\.0\.7's SHA256SUMS lists no latest\.json/,
          )
        } finally {
          Object.assign(files, feedOf('/feeds', 'stable', '3.0.7'))
          publish('3.0.7')
        }
      })

      test("the feed's version is the one at the top of its document, never one inside another field", async () => {
        publish('3.0.7', { sums: sumsOf({ [setupName('3.0.7')]: 'other bytes' }) })
        try {
          for (const document of [
            JSON.stringify({
              ...JSON.parse(documentOf('3.0.7')),
              extension: { version: '3.0.7-alpha.2' },
            }),
            JSON.stringify({
              extension: { version: '3.0.7-alpha.2' },
              ...JSON.parse(documentOf('3.0.7')),
            }),
          ]) {
            files['/feeds/stable/latest.json'] = document
            const at = freshCase()
            assertRefused(at, await install(at), /ConsensFlow_3\.0\.7_x64-setup\.exe was changed/)
          }
          for (const document of [`[${documentOf('3.0.7')}]`, '{"version":3.07}']) {
            files['/feeds/stable/latest.json'] = document
            const at = freshCase()
            assertRefused(at, await install(at), /the stable update feed at .* names no version/)
          }
        } finally {
          Object.assign(files, feedOf('/feeds', 'stable', '3.0.7'))
          publish('3.0.7')
        }
      })

      test('a named release whose latest.json is not there, or names another release, is refused', async () => {
        try {
          for (const [latest, words] of [
            [null, /could not download .*\/releases\/download\/v3\.0\.7\/latest\.json/],
            [
              documentOf('3.0.7-alpha.1'),
              /\/releases\/download\/v3\.0\.7\/latest\.json names 3\.0\.7-alpha\.1, not 3\.0\.7/,
            ],
          ]) {
            publish('3.0.7', { latest })
            const at = freshCase()
            assertRefused(at, await install(at, ['--version', '3.0.7']), words)
          }
        } finally {
          publish('3.0.7')
        }
      })

      test('a release with no signed SHA256SUMS, as before 3.0.7-alpha.1, is refused', async () => {
        publish('3.0.6', { signature: null })
        const at = freshCase()
        assertRefused(
          at,
          await install(at, ['--version', '3.0.6']),
          /ConsensFlow 3\.0\.6 has no signed SHA256SUMS[\s\S]*before 3\.0\.7-alpha\.1/,
        )
      })

      const flip = (base64, at) => {
        const bytes = Buffer.from(base64, 'base64')
        bytes[at] ^= 1
        return bytes.toString('base64')
      }
      const changeLine = (sig, line, change) => {
        const lines = Buffer.from(sig, 'base64').toString('latin1').split('\n')
        lines[line] = change(lines[line])
        return Buffer.from(lines.join('\n'), 'latin1').toString('base64')
      }
      const signatureCases = [
        [
          'a flipped bit in the signature',
          (_, sig) => changeLine(sig, 1, (line) => flip(line, 40)),
          /the signature does not match the file/,
        ],
        [
          'a flipped bit in the trusted comment',
          (_, sig) => changeLine(sig, 2, (line) => line.replace('timestamp:1', 'timestamp:3')),
          /the trusted comment's signature does not match/,
        ],
        [
          'a flipped bit in the global signature',
          (_, sig) => changeLine(sig, 3, (line) => flip(line, 10)),
          /the trusted comment's signature does not match/,
        ],
        [
          'a signature by another key',
          (text) => makeKey().sign(Buffer.from(text, 'latin1'), signedName('3.0.7')),
          /made by another key/,
        ],
        [
          'a SHA256SUMS signed for another release',
          (text) => key.sign(Buffer.from(text, 'latin1'), signedName('3.0.7-alpha.1')),
          /the signature is for ConsensFlow_3\.0\.7-alpha\.1_SHA256SUMS, not ConsensFlow_3\.0\.7_SHA256SUMS/,
        ],
        [
          'a signature of an update archive',
          (text) => key.sign(Buffer.from(text, 'latin1'), 'ConsensFlow.app.tar.gz'),
          /the signature is for ConsensFlow\.app\.tar\.gz/,
        ],
      ]
      for (const [name, signature, words] of signatureCases) {
        test(`${name} is refused`, async () => {
          publish('3.0.7', { signature })
          try {
            const at = freshCase()
            assertRefused(at, await install(at, ['--version', '3.0.7']), words)
          } finally {
            publish('3.0.7')
          }
        })
      }

      test('a flipped bit in SHA256SUMS is refused', async () => {
        const good = sumsOf({ [setupName('3.0.7')]: setup })
        const changed = Buffer.from(good, 'latin1')
        changed[3] ^= 1
        publish('3.0.7', {
          sums: changed.toString('latin1'),
          signature: key.sign(Buffer.from(good, 'latin1'), signedName('3.0.7')),
        })
        try {
          const at = freshCase()
          assertRefused(
            at,
            await install(at, ['--version', '3.0.7']),
            /the signature does not match the file/,
          )
        } finally {
          publish('3.0.7')
        }
      })

      test('the script trusts the key it names, and no other', async () => {
        const at = freshCase()
        copyFileSync(INSTALL_PS1, at.script)
        assertRefused(at, await install(at, ['--version', '3.0.7']), /made by another key/)
      })

      test('an installer with one byte changed is refused by its SHA-256', async () => {
        const tampered = Buffer.from(setup)
        tampered[4] ^= 1
        publish(
          '3.0.7',
          { sums: sumsOf({ [setupName('3.0.7')]: setup }) },
          { [setupName('3.0.7')]: tampered },
        )
        try {
          const at = freshCase()
          assertRefused(
            at,
            await install(at, ['--version', '3.0.7']),
            /ConsensFlow_3\.0\.7_x64-setup\.exe was changed: its SHA-256 is [0-9a-f]{64}, and the signed SHA256SUMS says/,
          )
        } finally {
          publish('3.0.7')
        }
      })

      test('a SHA256SUMS that lists no installer for the release is refused', async () => {
        publish('3.0.7', { sums: sumsOf({ 'ConsensFlow_3.0.7_aarch64.dmg': 'x' }) })
        try {
          const at = freshCase()
          assertRefused(
            at,
            await install(at, ['--version', '3.0.7']),
            /3\.0\.7's SHA256SUMS lists no ConsensFlow_3\.0\.7_x64-setup\.exe/,
          )
        } finally {
          publish('3.0.7')
        }
      })

      describe('what is checked is what goes in', () => {
        test('the hash of the installer comes from the bytes of SHA256SUMS whose signature was checked', async () => {
          const other = Buffer.from('MZ another installer')
          publish(
            '3.0.7',
            { sums: sumsOf({ [setupName('3.0.7')]: setup }) },
            { [setupName('3.0.7')]: other },
          )
          try {
            const swapped = sumsOf({ [setupName('3.0.7')]: other }).trim()
            const at = freshCase([
              [
                `Write-Host "consensflow: SHA256SUMS is signed by ConsensFlow's update key, for $version"`,
                `Write-Host "consensflow: SHA256SUMS is signed by ConsensFlow's update key, for $version"; [IO.File]::WriteAllText($sums, "${swapped}\`n")`,
              ],
            ])
            assertRefused(
              at,
              await install(at, ['--version', '3.0.7']),
              /ConsensFlow_3\.0\.7_x64-setup\.exe was changed/,
            )
          } finally {
            publish('3.0.7')
          }
        })

        test('the installer is held from its hash until it has run: nothing writes or deletes it', async () => {
          const at = freshCase([
            [
              "$run = Start-Process -FilePath $setup -ArgumentList '/S' -Wait -PassThru",
              "try { [IO.File]::WriteAllText($setup, 'swapped'); Write-Host 'consensflow-test: WRITTEN' } catch { Write-Host 'consensflow-test: HELD' }; try { Remove-Item -LiteralPath $setup -Force; Write-Host 'consensflow-test: DELETED' } catch { Write-Host 'consensflow-test: KEPT' }; $run = [pscustomobject]@{ ExitCode = 0 }",
            ],
          ])
          const ran = await install(at, ['--version', '3.0.7'])
          assert.match(ran.out, /consensflow-test: HELD/)
          assert.match(ran.out, /consensflow-test: KEPT/)
          assert.match(ran.out, /Windows lists ConsensFlow as version 'nothing'/)
          assert.deepEqual(inTemp(at.tmp), [], "the run's own folder is gone")
        })
      })

      describe('what is installed already', () => {
        test('a ConsensFlow newer than the release is kept, unless --version names the release', async () => {
          const at = freshCase()
          entry(at.user, '3.0.8', path.join(at.local, 'ConsensFlow'))
          const from = server.asked.length
          assertRefused(
            at,
            await install(at),
            /ConsensFlow 3\.0\.8 is installed, newer than 3\.0\.7, which the stable channel names\. To go back to 3\.0\.7, run this with --version 3\.0\.7/,
          )
          assert.deepEqual(server.asked.slice(from), ['/feeds/stable/latest.json'])
          stopAtHash('3.0.7')
          try {
            assertRefused(
              at,
              await install(at, ['--version', '3.0.7']),
              /ConsensFlow_3\.0\.7_x64-setup\.exe was changed/,
            )
          } finally {
            publish('3.0.7')
          }
        })

        test('a release is newer than its own alphas', async () => {
          const at = freshCase()
          entry(at.user, '3.0.7', path.join(at.local, 'ConsensFlow'))
          assertRefused(
            at,
            await install(at, ['--alpha']),
            /ConsensFlow 3\.0\.7 is installed, newer than 3\.0\.7-alpha\.2/,
          )
        })

        test('a ConsensFlow installed for every user is not joined by a per-user one', async () => {
          const at = freshCase()
          entry(at.machine, '3.0.6', 'C:\\Program Files\\ConsensFlow')
          const from = server.asked.length
          assertRefused(
            at,
            await install(at, ['--version', '3.0.7']),
            /ConsensFlow 3\.0\.6 is installed for every user of this PC, in C:\\Program Files\\ConsensFlow\. This installer installs for your user only/,
          )
          assert.equal(server.asked.length, from, 'nothing was downloaded')
        })
      })

      describe('an open ConsensFlow', () => {
        /** A program of the app's that runs on its own: a copy of Windows' ping, which has no window. */
        function program(at, name) {
          const dir = path.join(at.local, 'ConsensFlow')
          mkdirSync(dir, { recursive: true })
          const copy = path.join(dir, name)
          copyFileSync(
            path.join(
              process.env.SystemRoot,
              'System32',
              name === 'cmd.exe' ? 'cmd.exe' : 'PING.EXE',
            ),
            copy,
          )
          return copy
        }

        test('is never closed or stopped: the install stops, asks the person to quit it, and installs nothing', async () => {
          const at = freshCase()
          const running = spawn(program(at, 'ConsensFlow.exe'), ['-n', '60', '127.0.0.1'], {
            stdio: 'ignore',
          })
          try {
            const ran = await install(at, ['--version', '3.0.7'])
            assertRefused(
              at,
              ran,
              /ConsensFlow is open\. Quit it, then run this installer again\. Running from .*ConsensFlow.*ConsensFlow\.exe/,
            )
            assert.doesNotMatch(ran.out, /asking it to close/)
            assert.ok(!existsSync(at.stopped), 'nothing was told to stop it')
            assert.equal(running.exitCode, null, 'it still runs')
          } finally {
            running.kill()
          }
        })

        test('another program of the folder is named, and is not asked to close either', async () => {
          const at = freshCase()
          const other = spawn(program(at, 'helper.exe'), ['-n', '60', '127.0.0.1'], {
            stdio: 'ignore',
          })
          try {
            const ran = await install(at, ['--version', '3.0.7'])
            assertRefused(
              at,
              ran,
              /ConsensFlow is open\. Quit it, then run this installer again\. Running from .*helper\.exe/,
            )
            assert.ok(!existsSync(at.stopped), 'nothing was told to stop it')
            assert.equal(other.exitCode, null, 'it still runs')
          } finally {
            other.kill()
          }
        })

        test('opened again right before the installer starts, it is refused', async () => {
          const at = freshCase()
          const ping = program(at, 'ConsensFlow.exe')
          const opened = freshCase([
            [
              'Stop-IfCfOpen $dir\n',
              "Stop-IfCfOpen $dir; [IO.File]::WriteAllText($env:CF_TEST_REOPEN_READY, 'ready'); $watch = [Diagnostics.Stopwatch]::StartNew(); while (-not (Test-Path -LiteralPath $env:CF_TEST_REOPEN_GO)) { if ($watch.Elapsed.TotalSeconds -gt 60) { throw 'test gate timed out' }; Start-Sleep -Milliseconds 50 }\n",
            ],
          ])
          opened.local = at.local
          const ready = path.join(opened.dir, 'reopen-ready')
          const go = path.join(opened.dir, 'reopen-go')
          let installer, reopened, decoy, reopenedClosed, decoyClosed
          let completed = false
          const installing = install(opened, ['--version', '3.0.7'], {
            env: { LOCALAPPDATA: at.local, CF_TEST_REOPEN_READY: ready, CF_TEST_REOPEN_GO: go },
            onStart: (child) => {
              installer = child
            },
          })
          // Handle an early start failure while the gate is being awaited.
          installing.catch(() => {})
          try {
            for (let i = 0; i < 300 && !existsSync(ready); i++) {
              await new Promise((resolve) => setTimeout(resolve, 100))
            }
            assert.ok(existsSync(ready), 'the installer reached the reopen gate')
            reopened = spawn(ping, ['-n', '30', '127.0.0.1'], { stdio: 'ignore' })
            decoy = spawn(ping, ['-n', '30', '127.0.0.1'], { stdio: 'ignore' })
            reopenedClosed = new Promise((resolve) => reopened.once('close', resolve))
            decoyClosed = new Promise((resolve) => decoy.once('close', resolve))
            await Promise.all(
              [reopened, decoy].map(
                (child) =>
                  new Promise((resolve, reject) => {
                    child.once('spawn', resolve)
                    child.once('error', reject)
                  }),
              ),
            )
            await new Promise((resolve) => setTimeout(resolve, 500))
            assert.equal(reopened.exitCode, null, 'the reopened stand-in runs')
            writeFileSync(go, 'go')
            const ran = await installing
            completed = true
            assertRefused(
              opened,
              ran,
              /ConsensFlow in .* was opened again while the install waited/,
            )
            endOwned(reopened)
            await reopenedClosed
            reopened = undefined
            assert.equal(decoy.exitCode, null, 'another process of the same executable survives')
          } finally {
            if (!completed) endOwned(installer)
            endOwned(reopened)
            endOwned(decoy)
            await Promise.all(
              [installing.catch(() => {}), reopenedClosed, decoyClosed].filter(Boolean),
            )
          }
        })

        test('that the install runs inside is not asked to close: the install is refused', async () => {
          const at = freshCase()
          const ran = await install(at, ['--version', '3.0.7'], {
            launcher: program(at, 'cmd.exe'),
          })
          assertRefused(
            at,
            ran,
            /this PowerShell runs inside the ConsensFlow in .*Run this from Windows Terminal/,
          )
        })
      })

      // A run that is killed (TerminateProcess: no `finally` runs) leaves its own folder in the
      // user's temporary folder: consensflow-install.<pid>.<12 hex>. The next run takes away what
      // is unmistakably an earlier run's: by exactly such a name, of a pid that no install runs as
      // (a PowerShell is one that may be, whatever it is doing; so is a process whose command line
      // names install.ps1), never a link, said in full.
      describe("what an earlier install left in the user's temporary folder", () => {
        const children = []
        after(() => {
          for (const child of children) child.kill()
        })
        const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
        async function waitFor(check, what) {
          for (let i = 0; i < 300; i++) {
            if (check()) return
            await wait(100)
          }
          assert.fail(`${what} did not happen in 30 s`)
        }
        /** The pid of a process that ran and ended. */
        async function deadPid() {
          const child = spawn(process.execPath, ['-e', ''])
          await new Promise((resolve) => child.on('exit', resolve))
          return child.pid
        }
        /** A process kept running: a PowerShell, or a program that is none. */
        function running(program, args) {
          const cache = mkdtempSync(path.join(work, 'ps-cache-'))
          const child = spawn(program, args, {
            stdio: 'ignore',
            env: { ...process.env, XDG_CACHE_HOME: cache },
          })
          children.push(child)
          return child.pid
        }
        async function runningShell(program, args) {
          if (!boundStarts) return running(program, args)
          return powershellStarts.start(() => {
            const words = [...args]
            words[words.length - 1] =
              `Write-Output '${POWERSHELL_READY}'; ${words[words.length - 1]}`
            const child = spawn(program, words, {
              stdio: ['ignore', 'pipe', 'ignore'],
              env: pwshEnvironment(process.env),
            })
            children.push(child)
            const ready = new Promise((resolve) => {
              let out = ''
              child.stdout.on('data', (chunk) => {
                out += chunk
                if (out.includes(POWERSHELL_READY)) resolve()
              })
              child.on('error', resolve)
              child.on('close', resolve)
            })
            return { ready, value: child.pid }
          })
        }
        const folderIn = (at, name, files = { 'verify.js': 'x' }) => {
          const folder = path.join(at.tmp, name)
          mkdirSync(folder)
          for (const [file, text] of Object.entries(files))
            writeFileSync(path.join(folder, file), text)
          return folder
        }
        const exact = (words) => words.replaceAll('\\', '\\\\').replaceAll('.', '\\.')

        test("a dead run's folder is removed, a PowerShell's and what only looks similar kept, and a link is never followed", async () => {
          publish('3.0.6', { signature: null })
          const at = freshCase()
          const hex = '0123456789ab'
          const dead = await deadPid()
          const live = await runningShell(shell, [
            '-NoProfile',
            '-NonInteractive',
            '-Command',
            'Start-Sleep -Seconds 120',
          ])
          const other = running(process.execPath, ['-e', 'setTimeout(() => {}, 120000)'])
          const gone = folderIn(at, `consensflow-install.${dead}.${hex}`)
          // A pid no process can have (above a signed 32-bit number): a name nothing of ours made.
          const huge = folderIn(at, `consensflow-install.3000000000.${hex}`)
          const unrelated = folderIn(at, `consensflow-install.${other}.${hex}`)
          const kept = folderIn(at, `consensflow-install.${live}.${hex}`)
          // A junction inside a dead run's folder, to a folder that is someone's: only the junction goes.
          const elsewhere = mkdtempSync(path.join(work, 'elsewhere-'))
          writeFileSync(path.join(elsewhere, 'keep'), 'mine')
          symlinkSync(elsewhere, path.join(gone, 'link'), 'junction')
          const similar = [
            `consensflow-install.${dead}.${hex.slice(0, 11)}`,
            `consensflow-install.${dead}.${hex}c`,
            `consensflow-install.${dead}.${hex.slice(0, 10)}ag`,
            // Windows takes upper case for lower, so this one has other digits than the real ones.
            `consensflow-install.${dead}.${'fedcba987654'.toUpperCase()}`,
            `consensflow-install.0${dead}.${hex}`,
            `consensflow-install.${dead}x.${hex}`,
            `consensflow-install.99999999999.${hex}`,
            // Too many digits for any number the sweep reads a pid into.
            `consensflow-install.${'9'.repeat(20)}.${hex}`,
            `consensflow-install.${dead}.${hex}.bak`,
            `consensflow-install.${dead}`,
            `consensflow-install.${hex}`,
            `xconsensflow-install.${dead}.${hex}`,
          ]
          for (const name of similar) folderIn(at, name)
          // A link by the very shape of a dead run's folder, to a folder somewhere else; and a file.
          symlinkSync(
            elsewhere,
            path.join(at.tmp, `consensflow-install.${dead + 1}.${hex}`),
            'junction',
          )
          writeFileSync(path.join(at.tmp, `consensflow-install.${dead + 2}.${hex}`), 'file')
          const ran = await install(at, ['--version', '3.0.6'])
          assert.notEqual(ran.status, 0, ran.out)
          assert.match(ran.out, /nothing was installed/)
          assert.deepEqual(
            inTemp(at.tmp).sort(),
            [
              path.basename(kept),
              path.basename(huge),
              ...similar,
              `consensflow-install.${dead + 1}.${hex}`,
              `consensflow-install.${dead + 2}.${hex}`,
            ].sort(),
            `only a dead run's folder and the pid that is another program's are gone, and this run's own: ${ran.out}`,
          )
          assert.equal(readFileSync(path.join(elsewhere, 'keep'), 'utf8'), 'mine')
          assert.ok(!existsSync(gone) && !existsSync(unrelated))
          // The refusal is the release's own: this run's folder was there to download into.
          assert.match(ran.out, /ConsensFlow 3\.0\.6 has no signed SHA256SUMS/)
          assert.match(ran.out, new RegExp(`removed ${exact(gone)}`))
          assert.match(ran.out, new RegExp(`removed ${exact(unrelated)}`))
          assert.match(
            ran.out,
            new RegExp(`left ${exact(huge)} alone: no process has a pid so large`),
          )
          assert.match(
            ran.out,
            new RegExp(
              `left ${exact(kept)} alone: process ${live} may be an install that is still going on`,
            ),
          )
          assert.match(
            ran.out,
            new RegExp(`left .*consensflow-install\\.${dead + 1}\\.${hex} alone`),
          )
        })

        // Making a directory symbolic link takes a privilege (an elevated session has it) or
        // Developer Mode: where this user has neither, the test says so, and is skipped.
        test("a symbolic link inside a dead run's folder goes as a link, and its target is left", async (t) => {
          publish('3.0.6', { signature: null })
          const at = freshCase()
          const gone = folderIn(at, `consensflow-install.${await deadPid()}.0123456789ab`)
          const aside = mkdtempSync(path.join(work, 'aside-'))
          writeFileSync(path.join(aside, 'keep'), 'mine')
          try {
            symlinkSync(aside, path.join(gone, 'symbolic'), 'dir')
          } catch (error) {
            return t.skip(
              `this user may not make a directory symbolic link here (${error.code}): it takes a privilege, or Developer Mode`,
            )
          }
          t.diagnostic('the symbolic link was made')
          const ran = await install(at, ['--version', '3.0.6'])
          assert.match(ran.out, new RegExp(`removed ${exact(gone)}`))
          assert.ok(!existsSync(gone), ran.out)
          assert.equal(readFileSync(path.join(aside, 'keep'), 'utf8'), 'mine')
        })

        test('a pid reused by a host named for PowerShell is kept, whatever else its name says', async () => {
          publish('3.0.6', { signature: null })
          const at = freshCase()
          const hosts = mkdtempSync(path.join(work, 'hosts-'))
          const hex = '0123456789ab'
          const kept = []
          // Programs that are no PowerShell, named for a host: only their names say what they are.
          for (const host of ['pwsh-preview', 'powershell-test']) {
            copyFileSync(process.execPath, path.join(hosts, `${host}.exe`))
            const pid = running(path.join(hosts, `${host}.exe`), [
              '-e',
              'setTimeout(() => {}, 120000)',
            ])
            kept.push(folderIn(at, `consensflow-install.${pid}.${hex}`))
          }
          const ran = await install(at, ['--version', '3.0.6'])
          assert.notEqual(ran.status, 0, ran.out)
          for (const folder of kept) {
            assert.ok(existsSync(folder), `${folder} was removed: ${ran.out}`)
            assert.match(
              ran.out,
              new RegExp(`left ${exact(folder)} alone: process \\d+ may be an install`),
            )
          }
        })

        // The sweep reads the owner of a folder as a SID: these copies read another one (what a
        // session that is, or is not, elevated would find), so that both machines hold the same case.
        const READS_OWNER =
          '$owner = (Get-Acl -LiteralPath $path).GetOwner([Security.Principal.SecurityIdentifier]).Value'
        const TAKES_FOR_ITS_OWN = '$mine = @($me.User.Value, $me.Owner.Value)'
        const ADMINISTRATORS = 'S-1-5-32-544'

        test('a folder of another user is left alone, and said', async () => {
          publish('3.0.6', { signature: null })
          // This copy finds SYSTEM the owner of what it looks at, which no session takes for its own.
          const at = freshCase([[READS_OWNER, "$owner = 'S-1-5-18'"]])
          const theirs = folderIn(at, `consensflow-install.${await deadPid()}.0123456789ab`)
          const ran = await install(at, ['--version', '3.0.6'])
          assert.notEqual(ran.status, 0, ran.out)
          assert.ok(existsSync(theirs), `it was removed: ${ran.out}`)
          assert.match(
            ran.out,
            new RegExp(`left ${exact(theirs)} alone: it is not yours \\(its owner is '[^']+'\\)`),
          )
          assert.doesNotMatch(ran.out, /S-1-5-18/, 'the owner is said by its name where it has one')
        })

        test('a folder owned by Administrators is left alone by a session that does not take the group for its own, and said so', async () => {
          publish('3.0.6', { signature: null })
          const at = freshCase([
            [READS_OWNER, `$owner = '${ADMINISTRATORS}'`],
            [TAKES_FOR_ITS_OWN, '$mine = @($me.User.Value)'],
          ])
          const left = folderIn(at, `consensflow-install.${await deadPid()}.0123456789ab`)
          const ran = await install(at, ['--version', '3.0.6'])
          assert.notEqual(ran.status, 0, ran.out)
          assert.ok(existsSync(left), `it was removed: ${ran.out}`)
          assert.match(
            ran.out,
            new RegExp(
              `left ${exact(left)} alone: it is owned by \\S+, which only an elevated PowerShell takes for its own; an elevated PowerShell removes it`,
            ),
          )
          assert.doesNotMatch(ran.out, /not yours/)
          assert.doesNotMatch(ran.out, new RegExp(ADMINISTRATORS), 'the group is said by its name')
        })

        test('a folder owned by what the session takes for its own, the Administrators group in an elevated one, is removed', async () => {
          publish('3.0.6', { signature: null })
          const at = freshCase([
            [READS_OWNER, `$owner = '${ADMINISTRATORS}'`],
            [TAKES_FOR_ITS_OWN, `$mine = @($me.User.Value, '${ADMINISTRATORS}')`],
          ])
          const gone = folderIn(at, `consensflow-install.${await deadPid()}.0123456789ab`)
          const ran = await install(at, ['--version', '3.0.6'])
          assert.match(ran.out, new RegExp(`removed ${exact(gone)}`))
          assert.ok(!existsSync(gone), ran.out)
        })

        test('a folder whose owner cannot be read is left alone, and said', async () => {
          publish('3.0.6', { signature: null })
          // This copy reads the owner of a path that is not there.
          const at = freshCase([
            [
              READS_OWNER,
              '$owner = (Get-Acl -LiteralPath ($path + ".nowhere")).GetOwner([Security.Principal.SecurityIdentifier]).Value',
            ],
          ])
          const left = folderIn(at, `consensflow-install.${await deadPid()}.0123456789ab`)
          const ran = await install(at, ['--version', '3.0.6'])
          assert.notEqual(ran.status, 0, ran.out)
          assert.ok(existsSync(left), `it was removed: ${ran.out}`)
          assert.match(
            ran.out,
            new RegExp(`left ${exact(left)} alone: its owner could not be read`),
          )
        })

        test("this run's own folder is never a dead run's, however its path is spelled", async () => {
          publish('3.0.6', { signature: null })
          // The path the sweep is given for the run's own folder has slashes where Windows has backslashes.
          const at = freshCase([
            [
              '        Remove-CfStaleRuns $tmp\n',
              "        Remove-CfStaleRuns ($tmp.Replace('\\', '/'))\n",
            ],
          ])
          const gone = folderIn(at, `consensflow-install.${await deadPid()}.0123456789ab`)
          const ran = await install(at, ['--version', '3.0.6'])
          assert.match(ran.out, new RegExp(`removed ${exact(gone)}`))
          assert.match(ran.out, /ConsensFlow 3\.0\.6 has no signed SHA256SUMS/)
          assert.deepEqual(
            inTemp(at.tmp),
            [],
            'nothing is left, and the run reached its own refusal',
          )
        })

        test("this run's folder carries its pid, and one killed hard leaves it for the next run to take away", async () => {
          publish('3.0.6', { signature: null })
          const at = freshCase()
          // A server that takes the connection and never answers: the run hangs on its first download.
          const sockets = new Set()
          const hung = net.createServer((socket) => {
            sockets.add(socket)
            socket.on('error', () => {})
          })
          await new Promise((resolve) => hung.listen(0, '127.0.0.1', resolve))
          let child
          let tellStarted
          const started = new Promise((resolve) => {
            tellStarted = resolve
          })
          const first = install(at, ['--version', '3.0.7'], {
            env: { CONSENSFLOW_RELEASES_URL: `http://127.0.0.1:${hung.address().port}/releases` },
            onStart: (running) => {
              child = running
              tellStarted()
            },
          })
          let outcome
          first.then(
            (result) => {
              outcome = { result }
            },
            (error) => {
              outcome = { error }
            },
          )
          try {
            // PowerShell 7 takes its start lock asynchronously, so onStart can come later.
            // If it cannot start, preserve the real lock or spawn error.
            await Promise.race([started, first])
            assert.ok(child, 'the installer must start before its folder is observed')
            await waitFor(() => {
              if (outcome?.error) throw outcome.error
              if (outcome) {
                throw new Error(
                  `the installer ended before making its folder: ${outcome.result.out}`,
                )
              }
              return folderOfRun(at.tmp, child.pid)
            }, 'the run making its folder')
            const folder = folderOfRun(at.tmp, child.pid)
            child.kill()
            await first
            assert.deepEqual(inTemp(at.tmp), [folder], 'the kill left it')
            const ran = await install(at, ['--version', '3.0.6'])
            assert.match(ran.out, new RegExp(`removed ${exact(path.join(at.tmp, folder))}`))
            assert.deepEqual(inTemp(at.tmp), [], 'the next run took it away, and its own')
          } finally {
            await Promise.race([started, first.catch(() => {})])
            if (child && child.exitCode === null && child.signalCode === null) child.kill()
            for (const socket of sockets) socket.destroy()
            await first.catch(() => {})
            await new Promise((resolve) => hung.close(resolve))
          }
        })
      })
    })
  })
}
