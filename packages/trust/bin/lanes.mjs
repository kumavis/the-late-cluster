#!/usr/bin/env node
// npm run trust:lanes -- --digest <scrape folder> --rank <rank folder> [--top 40] [--outside-top 40]
//                        [--max-requests N] [--out <folder>] [--dry-run]
// npm run trust:lanes -- --rank <rank folder made with --all-months> --out data/year/<label>
//                        [--per-month 30] [--outside-per-month 15] [--max-requests 2000] [--force]
//                        [--membership <membership.json>] [--about-show <file>]... [--names-from <scrape folder>]...
//                        [--from YYYY-MM] [--to YYYY-MM] [--profile-max-age-hours 24] [--dry-run]
//
// The trust and outside lanes for researchers (packages/trust/README.md, "Trust lanes"): the top
// threads of `trust rank`, each pointing at the digest's skeleton when it has one, else fetched
// and built into a skeleton by the scraper's own code. Writes <out>/lanes/trust.*, outside.* and
// <out>/trust/; changes nothing else. Without --digest it is the year look back ("The year look
// back"): month by month from `trust rank --all-months` alone, every thread fetched, written to
// <out>/skeletons/ and <out>/lanes/<month>.*, year.md. The weekly lanes are read by stage 2 of the
// weekly run, the year's by the year window (npm run produce -- --year <year>), since the owner's
// ruling of 7 December 2026.
// Exit 0 done, 1 refused or failed, 2 bad arguments.
import { parseArgs } from 'node:util'
import { resolve } from 'node:path'
import { buildLanes, LanesError } from '../lib/lanes.mjs'
import { buildYear, discoverAboutShow } from '../lib/year.mjs'

const USAGE = `usage: npm run trust:lanes -- --digest <scrape folder> --rank <trust rank folder>
         [--top 40] [--outside-top 40] [--max-requests <n>] [--out <folder>] [--dry-run]
       npm run trust:lanes -- --rank <trust rank --all-months folder> --out data/year/<label>
         [--per-month 30] [--outside-per-month 15] [--max-requests 2000] [--force]
         [--membership <membership.json>] [--about-show <file>]... [--names-from <scrape folder>]...
         [--from YYYY-MM] [--to YYYY-MM] [--profile-max-age-hours 24] [--dry-run]
`
let args
try {
  args = parseArgs({
    options: {
      digest: { type: 'string' }, rank: { type: 'string' }, top: { type: 'string' }, 'outside-top': { type: 'string' },
      'max-requests': { type: 'string' }, out: { type: 'string' }, 'dry-run': { type: 'boolean' }, help: { type: 'boolean' },
      'per-month': { type: 'string' }, 'outside-per-month': { type: 'string' }, force: { type: 'boolean' }, membership: { type: 'string' },
      'about-show': { type: 'string', multiple: true }, 'names-from': { type: 'string', multiple: true }, from: { type: 'string' }, to: { type: 'string' },
      'profile-max-age-hours': { type: 'string' },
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
const bad = (m) => { process.stderr.write(`error: ${m}\n${USAGE}`); process.exit(2) }
if (!args.rank) bad('--rank is required')
const yearMode = !args.digest
const yearOnly = ['per-month', 'outside-per-month', 'force', 'membership', 'about-show', 'names-from', 'from', 'to', 'profile-max-age-hours'].filter((k) => args[k] != null)
const weekOnly = ['top', 'outside-top'].filter((k) => args[k] != null)
if (yearMode && !args.out) bad('without --digest this is the year mode, and --out is required (data/year/<label>)')
if (yearMode && weekOnly.length) bad(`--${weekOnly[0]} is for the weekly mode (with --digest); the year mode takes --per-month and --outside-per-month`)
if (!yearMode && yearOnly.length) bad(`--${yearOnly[0]} is for the year mode (without --digest)`)
for (const k of ['from', 'to']) if (args[k] != null && !/^\d{4}-\d{2}$/.test(args[k])) bad(`--${k} must be YYYY-MM, got ${args[k]}`)
const log = (m) => process.stderr.write(m + '\n')

try {
  if (yearMode) {
    const aboutShow = [...new Set([...(args['about-show'] ?? []).map((f) => resolve(f)), ...discoverAboutShow()])]
    const r = await buildYear({
      rankDir: resolve(args.rank), out: resolve(args.out), perMonth: whole(args['per-month'], 'per-month', 30), outsidePerMonth: whole(args['outside-per-month'], 'outside-per-month', 15),
      maxRequests: whole(args['max-requests'], 'max-requests', 2000), force: !!args.force, membership: args.membership, aboutShow, namesFrom: args['names-from'] ?? [],
      from: args.from, to: args.to, profileMaxAgeHours: whole(args['profile-max-age-hours'], 'profile-max-age-hours', 24), dryRun: !!args['dry-run'], log,
    })
    const p = r.dryRun ? r : r.plan
    const plan = `${p.months} months; ${p.threadsConsidered} threads considered (${p.threadsListedElsewhere} ranked higher in another month, ${p.refusedBeforeFetching} refused before fetching)\n  requests: ${p.threadRequests} thread fetches (${p.threadsToFetch} threads, ${p.threadsCached} already cached) + about ${p.profileBatches} profile batches = about ${p.totalRequests}, budget ${p.budget}\n  (${p.profileNote})`
    if (r.dryRun) {
      process.stdout.write(`trust:lanes year (dry run, nothing fetched or written)\n  ${plan}\n`)
      for (const [m, x] of Object.entries(p.perMonth)) process.stdout.write(`  ${m}: ${x.trust} trust, ${x.outside} outside, ${x.toFetch} threads to fetch\n`)
      if (!p.outsideRanked) process.stdout.write('  (the rank folder has no outside-threads.tsv: run trust rank --all-months with --members)\n')
      if (p.overBudget) process.stdout.write(`  over the budget: a real run refuses to start without --force (or raise --max-requests)\n`)
    } else {
      for (const w of r.warnings) process.stderr.write(`warning: ${w}\n`)
      process.stdout.write(`trust:lanes year: ${r.year.totals.listed} listed over ${r.year.months.length} months; ${r.index.counts.written} skeletons; ${r.requests} requests (${r.cacheHits} cached)${r.budgetExhausted ? ', request budget exhausted (run again to resume)' : ''} -> ${r.out}/lanes/year.md\n`)
    }
    process.exit(0)
  }
  const top = whole(args.top, 'top', 40)
  const outsideTop = whole(args['outside-top'], 'outside-top', 40)
  const maxRequests = whole(args['max-requests'], 'max-requests', undefined)
  const r = await buildLanes({ digestDir: resolve(args.digest), rankDir: resolve(args.rank), out: args.out ? resolve(args.out) : undefined, top, outsideTop, maxRequests, dryRun: !!args['dry-run'], log })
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
