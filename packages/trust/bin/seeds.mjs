#!/usr/bin/env node
// node packages/trust/bin/seeds.mjs --from data/weeks/<w> [--out seeds.txt]
//
// Writes the seeds' DIDs, one per line, from the scraper's membership.json or digest.json, for
// `trust fetch --dids`, `crawl --seeds`, `solve --seeds` and `rank --seeds`. Node builtins only.
// Exit 0 done, 1 refused, 2 bad arguments.
import { parseArgs } from 'node:util'
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { CompareError, loadOptOut, OPTOUT } from '../lib/compare.mjs'
import { seedSource, seedsFrom, seedsText } from '../lib/seeds.mjs'

const USAGE = 'usage: node packages/trust/bin/seeds.mjs --from <membership.json | digest.json | scrape folder> [--out <file>] [--optout <optout.json>]\n'
let args
try {
  args = parseArgs({ options: { from: { type: 'string' }, out: { type: 'string' }, optout: { type: 'string' }, help: { type: 'boolean' } } }).values
} catch (e) {
  process.stderr.write(`error: ${e.message}\n${USAGE}`)
  process.exit(2)
}
if (args.help) { process.stdout.write(USAGE); process.exit(0) }
if (!args.from) { process.stderr.write(`error: --from is required\n${USAGE}`); process.exit(2) }
try {
  const s = seedsFrom(seedSource(resolve(args.from)), loadOptOut(args.optout ? resolve(args.optout) : OPTOUT))
  if (!s.dids.length) throw new CompareError(`${s.from}: no seeds with a DID`)
  const text = seedsText(s)
  if (args.out) {
    mkdirSync(dirname(resolve(args.out)), { recursive: true })
    writeFileSync(resolve(args.out), text)
    process.stderr.write(`seeds: ${s.dids.length} DIDs -> ${args.out}\n`)
  } else process.stdout.write(text)
} catch (e) {
  process.stderr.write(`error: ${e instanceof CompareError ? e.message : e.stack}\n`)
  process.exit(1)
}
