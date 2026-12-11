import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const read = (file) => readFileSync(new URL(file, import.meta.url), 'utf8').replaceAll('\r\n', '\n')

test('the offline diagram bundle carries the DOMPurify and KaTeX license texts', () => {
  const bundle = read('../app/ui/vendor/mermaid.js')
  // Pin the reviewed license texts so this also runs in a source checkout without app dependencies.
  const digests = {
    dompurify: '283ea6cc2997a1a70da0049e09adf9317bb60ca1b51279b65196b83a69e1996b',
    katex: 'd3c8c167dfa0a8a7f2ace9fc23ddfb89e609adc13b113e958bede249592b852d',
  }
  for (const [name, digest] of Object.entries(digests)) {
    const license = bundle.split(`/*! ${name}\n`).at(1)?.split('\n*/')[0]
    assert.ok(license, name)
    assert.equal(createHash('sha256').update(license).digest('hex'), digest, name)
  }
})
