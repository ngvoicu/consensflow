#!/usr/bin/env node

import { copyFile, mkdir, readFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

import { build } from 'esbuild'

const APP = dirname(dirname(fileURLToPath(import.meta.url)))
const VENDOR = join(APP, 'ui', 'vendor')

await mkdir(VENDOR, { recursive: true })

await build({
  bundle: true,
  format: 'esm',
  logLevel: 'warning',
  minify: true,
  outfile: join(VENDOR, 'xterm.js'),
  platform: 'browser',
  stdin: {
    contents:
      "export { Terminal } from '@xterm/xterm'; export { FitAddon } from '@xterm/addon-fit';",
    resolveDir: APP,
    sourcefile: 'xterm-entry.js',
  },
  target: ['safari15'],
})

await copyFile(
  join(APP, 'node_modules', '@xterm', 'xterm', 'css', 'xterm.css'),
  join(VENDOR, 'xterm.css'),
)

// Mermaid, for the diagrams of a project's specs: one file the specs viewer imports only when
// it draws one, so the page loads without it and draws offline.
// esbuild preserves inline license comments. These packages also ship standalone texts.
const notices = await Promise.all(
  ['dompurify', 'katex'].map(async (name) => {
    const text = await readFile(join(APP, 'node_modules', name, 'LICENSE'), 'utf8')
    if (text.includes('*/')) throw new Error(`Cannot embed ${name} license as a comment`)
    return `/*! ${name}\n${text.replaceAll('\r\n', '\n').trim()}\n*/`
  }),
)
await build({
  bundle: true,
  format: 'esm',
  footer: { js: notices.join('\n') },
  logLevel: 'warning',
  minify: true,
  outfile: join(VENDOR, 'mermaid.js'),
  platform: 'browser',
  stdin: {
    contents: "export { default } from 'mermaid'",
    resolveDir: APP,
    sourcefile: 'mermaid-entry.js',
  },
  target: ['safari15'],
})

process.stdout.write('ui: xterm 6, addon-fit and mermaid 11 bundled locally\n')
