#!/usr/bin/env node
// npm run trust:compare -- --digest data/weeks/<w> --rank data/trust/<label>/rank/<label> [--top 30] [--out <dir>]
//
// The scraper's digest and `trust rank` for the same window, side by side: compare.json and
// compare.md (packages/trust/README.md, "Running a window both ways"). Node builtins only.
// The output is private working data and goes under /data/ (gitignored) by default.
// Exit 0 done, 1 refused (a missing input, windows that differ), 2 bad arguments.
import { parseArgs } from 'node:util'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join, resolve, relative, isAbsolute } from 'node:path'
import { compare, loadDigest, loadRank, loadOptOut, loadShow, CompareError, REPO, OPTOUT } from '../lib/compare.mjs'

const USAGE = `usage: npm run trust:compare -- --digest <scrape folder or digest.json> --rank <trust rank folder>
         [--top 30] [--out <dir>] [--optout <optout.json>] [--allow-window-mismatch]
`
let args
try {
  args = parseArgs({
    options: {
      digest: { type: 'string' }, rank: { type: 'string' }, top: { type: 'string' }, out: { type: 'string' },
      optout: { type: 'string' }, 'allow-window-mismatch': { type: 'boolean' }, help: { type: 'boolean' },
    },
  }).values
} catch (e) {
  process.stderr.write(`error: ${e.message}\n${USAGE}`)
  process.exit(2)
}
if (args.help) { process.stdout.write(USAGE); process.exit(0) }
const top = args.top == null ? 30 : Number(args.top)
if (!args.digest || !args.rank || !Number.isInteger(top) || top < 1) {
  process.stderr.write(`error: ${!args.digest || !args.rank ? '--digest and --rank are required' : `--top must be a positive whole number, got ${args.top}`}\n${USAGE}`)
  process.exit(2)
}
try {
  const digest = loadDigest(resolve(args.digest))
  const rank = loadRank(resolve(args.rank))
  const { json, md } = compare({ digest, rank, optOut: loadOptOut(args.optout ? resolve(args.optout) : OPTOUT), show: loadShow(), top, allowWindowMismatch: !!args['allow-window-mismatch'] })
  const out = resolve(args.out ?? join(REPO, 'data', 'compare', `${digest.digest.window.label}__${rank.meta.label}`))
  const rel = relative(REPO, out)
  if (!rel.startsWith('..') && !isAbsolute(rel) && !rel.startsWith('data')) {
    process.stderr.write(`warning: ${rel} is inside the repository but not under data/: this file must never be committed\n`)
  }
  mkdirSync(out, { recursive: true })
  writeFileSync(join(out, 'compare.json'), JSON.stringify(json, null, 2) + '\n')
  writeFileSync(join(out, 'compare.md'), md)
  const a = json.accounts
  process.stdout.write(`compare: accounts overlap ${a.overlap}/${Math.min(top, a.trustListed)} (Spearman ${a.spearman ?? 'n/a'}); stories at 10: ${json.stories.overlapAt[0].storiesWithTrustTopK}, at 30: ${json.stories.overlapAt[1].storiesWithTrustTopK} -> ${out}\n`)
} catch (e) {
  process.stderr.write(`error: ${e instanceof CompareError ? e.message : e.stack}\n`)
  process.exit(1)
}
