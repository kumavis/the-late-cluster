#!/usr/bin/env node
// npm run trust:lanes -- --digest <scrape folder> --rank <rank folder> [--top 40] [--outside-top 40]
//                        [--max-requests N] [--out <folder>] [--dry-run]
//
// The trust and outside lanes for researchers (packages/trust/README.md, "Trust lanes"): the top
// threads of `trust rank`, each pointing at the digest's skeleton when it has one, else fetched
// and built into a skeleton by the scraper's own code. Writes <out>/lanes/trust.*, outside.* and
// <out>/trust/; changes nothing else. Not part of the weekly pipeline.
// Exit 0 done, 1 refused or failed, 2 bad arguments.
import { parseArgs } from 'node:util'
import { resolve } from 'node:path'
import { buildLanes, LanesError } from '../lib/lanes.mjs'

const USAGE = `usage: npm run trust:lanes -- --digest <scrape folder> --rank <trust rank folder>
         [--top 40] [--outside-top 40] [--max-requests <n>] [--out <folder>] [--dry-run]
`
let args
try {
  args = parseArgs({
    options: {
      digest: { type: 'string' }, rank: { type: 'string' }, top: { type: 'string' }, 'outside-top': { type: 'string' },
      'max-requests': { type: 'string' }, out: { type: 'string' }, 'dry-run': { type: 'boolean' }, help: { type: 'boolean' },
    },
  }).values
} catch (e) {
  process.stderr.write(`error: ${e.message}\n${USAGE}`)
  process.exit(2)
}
if (args.help) { process.stdout.write(USAGE); process.exit(0) }
const whole = (v, name, dflt) => {
  if (v == null) return dflt
  const n = Number(v)
  if (!Number.isInteger(n) || n < 0) { process.stderr.write(`error: --${name} must be a whole number, got ${v}\n${USAGE}`); process.exit(2) }
  return n
}
if (!args.digest || !args.rank) { process.stderr.write(`error: --digest and --rank are required\n${USAGE}`); process.exit(2) }
const top = whole(args.top, 'top', 40)
const outsideTop = whole(args['outside-top'], 'outside-top', 40)
const maxRequests = whole(args['max-requests'], 'max-requests', undefined)

try {
  const r = await buildLanes({ digestDir: resolve(args.digest), rankDir: resolve(args.rank), out: args.out ? resolve(args.out) : undefined, top, outsideTop, maxRequests, dryRun: !!args['dry-run'], log: (m) => process.stderr.write(m + '\n') })
  if (r.dryRun) {
    const l = (k) => `${k}: ${r.lanes[k].considered} considered, ${r.lanes[k].inDigest} already in the digest, ${r.lanes[k].toFetch} to fetch, ${r.lanes[k].refusedBeforeFetching} refused before fetching`
    process.stdout.write(`trust:lanes (dry run, nothing fetched or written)\n  ${l('trust')}\n  ${l('outside')}${r.outsideRanked ? '' : ' (the rank folder has no outside-threads.tsv: run trust rank with --members)'}\n`)
    process.stdout.write(`  requests: ${r.threadRequests} thread fetches (${r.threadsToFetch} threads, ${r.threadsCached} already cached) + ${r.digestProfileRequests} profile requests for the authors of threads already in the digest,\n  ${r.note}; budget ${r.budget}\n`)
  } else {
    for (const w of r.warnings) process.stderr.write(`warning: ${w}\n`)
    const l = (k) => { const c = r.lanes[k].counts; return `${k} ${c.listed}/${c.considered} listed (${c.inDigest} in the digest, ${c.fetched} fetched)` }
    process.stdout.write(`trust:lanes: ${l('trust')}; ${l('outside')}; ${r.index.counts.written} new skeletons; ${r.requests} requests (${r.cacheHits} cached)${r.budgetExhausted ? ', request budget exhausted' : ''} -> ${r.out}/lanes, ${r.out}/trust\n`)
  }
} catch (e) {
  process.stderr.write(`error: ${e instanceof LanesError ? e.message : e.stack}\n`)
  process.exit(1)
}
