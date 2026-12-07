// The one place that knows the trust package's files and commands (packages/trust), as
// src/scraper.mjs is for the scraper's. The trust and outside lanes joined the workflow by the
// owner's ruling of 7 December 2026 (docs/WORKFLOW.md, stages 1 and 2, and "The year window").
//
//   data/trust/<label>/repos.tsv                   the warm trust log (gitignored): who follows, replies
//                                                  to, quotes, reposts and likes whom. Never read by a
//                                                  subagent below the auditor; only counts leave it.
//   npm run trust -- crawl|rank …                  the Rust command (cargo, Rust >= rustMin)
//   node packages/trust/bin/seeds.mjs              the seeds' DIDs from a scrape folder
//   npm run trust:lanes -- --digest <dir> --rank <rank dir> [--top n] [--outside-top n]
//                                                  <digest>/lanes/trust.*, outside.* and <digest>/trust/
//   npm run trust:lanes -- --rank <all-months dir> --out data/year/<label> …
//                                                  data/year/<label>/lanes/year.md, <month>.*, skeletons/
//
// Weekly, stage 1's tool step prepares the lanes for the digest's exact window and records what
// it did in production/scope/trust.json. It degrades and never breaks the run: every way it can
// fail is a plain sentence in scope/coverage.md, and research runs on the scraper's lanes alone.
import { createHash } from 'node:crypto'
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { writeJson } from './repo.mjs'

export const TRUST_INDEX = 'trust/index.json'
export const RECORD = 'scope/trust.json'
export const YEAR_RECORD = 'scope/year.json'

const readJson = (f, fallback = null) => {
  try {
    return JSON.parse(readFileSync(f, 'utf8'))
  } catch {
    return fallback
  }
}
const lastLine = (s) => String(s ?? '').trim().split('\n').filter(Boolean).at(-1)?.slice(0, 240) ?? ''
const rel = (ctx, abs) => ctx.paths.rel(abs)
const prodFile = (ctx, f) => join(ctx.paths.production, f)
const fileSha = (f) => (existsSync(f) ? createHash('sha256').update(readFileSync(f)).digest('hex').slice(0, 12) : null)
const textSha = (s) => createHash('sha256').update(String(s)).digest('hex').slice(0, 12)

/** is trust on for this run: the config's switch, and not --no-trust */
export const trustOn = (ctx) => ctx.config.trust?.enabled === true && !ctx.noTrust

/** the weekly record of stage 1's trust step, or null when there is none */
export const trustRecord = (ctx) => readJson(prodFile(ctx, RECORD))

/** did this run make the weekly trust lanes: on, recorded as made, and the lane file still there (a rescrape replaces lanes/) */
export function trustLanesMade(ctx) {
  if (ctx.mode === 'year' || !trustOn(ctx)) return false
  const r = trustRecord(ctx)
  return r?.made === true && existsSync(join(ctx.digestDir, 'lanes', 'trust.json'))
}

/** the research lanes the trust step adds to a weekly run, or none */
export const trustLanes = (ctx) => (trustLanesMade(ctx) ? ctx.config.trust.lanes ?? [] : [])

// ---------------------------------------------------------------- cargo

/** "cargo 1.97.0 (c980f48 2026-06-30)" → [1, 97, 0], or null */
export function parseVersion(s) {
  const m = /(\d+)\.(\d+)(?:\.(\d+))?/.exec(String(s ?? ''))
  return m ? [Number(m[1]), Number(m[2]), Number(m[3] ?? 0)] : null
}
export function versionAtLeast(v, min) {
  const want = parseVersion(min) ?? [0, 0, 0]
  for (let k = 0; k < 3; k++) if (v[k] !== want[k]) return v[k] > want[k]
  return true
}

/** why the trust command cannot run here, or null: cargo missing, too old, or its version unreadable */
export function cargoProblem(ctx) {
  const min = ctx.config.trust?.rustMin ?? '1.90'
  const r = ctx.tools.exec('trust-cargo', 'cargo', ['--version'], { timeoutMs: 60_000 })
  if (r.code !== 0) return `cargo is not installed here or did not run (exit ${r.code}${lastLine(r.out) ? `: ${lastLine(r.out)}` : ''}); the trust command needs Rust ${min} or newer (packages/trust/README.md, "Run it")`
  const v = parseVersion(r.out)
  if (!v) return `cargo's version could not be read ("${lastLine(r.out)}"); the trust command needs Rust ${min} or newer`
  if (!versionAtLeast(v, min)) return `cargo is ${v.join('.')}, older than the ${min} the trust command needs (rustup toolchain install 1.97.0, then RUSTUP_TOOLCHAIN=1.97.0; packages/trust/README.md, "Run it")`
  return null
}

// ---------------------------------------------------------------- weekly: stage 1

/** the digest's window as `trust rank` takes it, or null */
const windowOf = (d) => (d?.window?.start && d?.window?.end ? { label: String(d.window.label ?? 'window').replace(/[^A-Za-z0-9_.-]+/g, '-'), start: d.window.start, end: d.window.end } : null)

/**
 * Stage 1's trust step for a weekly run. With trust.enabled false it does nothing and returns null
 * (the weekly run is exactly what it was). Otherwise it returns the record it wrote to
 * production/scope/trust.json: { made, reason, steps, … }. A record for the same digest and the same
 * settings is reused, so resuming the scope stage does not crawl again; delete the record to retry.
 */
export function prepareTrustLanes(ctx, { print = () => {} } = {}) {
  const t = ctx.config.trust
  if (t?.enabled !== true) return null
  const file = prodFile(ctx, RECORD)
  const key = { digest: fileSha(join(ctx.digestDir, 'digest.json')), settings: textSha(JSON.stringify(t)), off: Boolean(ctx.noTrust) }
  const prev = readJson(file)
  if (prev && JSON.stringify(prev.key) === JSON.stringify(key)) return prev
  const log = join(ctx.root, 'data', 'trust', t.label ?? 'weekly')
  const rec = { format: 'late-cluster-trust-record/1', key, made: false, reason: null, log: rel(ctx, log), steps: [] }
  const stop = (reason) => {
    rec.reason = reason
    writeJson(file, rec)
    print(`  trust lanes not made: ${reason}`)
    return rec
  }
  const step = (name, r) => {
    rec.steps.push({ step: name, code: r.code, last: lastLine(r.out) })
    return r
  }
  if (ctx.noTrust) return stop('trust is switched off for this run (--no-trust)')
  const w = windowOf(ctx.scrapeDigest)
  if (!w) return stop("the digest has no window start and end, so there is no window to rank")
  const cargo = cargoProblem(ctx)
  if (cargo) return stop(cargo)
  const c = t.crawl ?? {}
  const hasLog = () => existsSync(join(log, 'repos.tsv'))
  if (!hasLog() && !c.coldStart) return stop(`there is no trust log at ${rel(ctx, log)}/ and trust.crawl.coldStart is false, so none is started here: start one by hand (packages/trust/README.md, "Running a window both ways", steps 1 to 3, with --dir ${rel(ctx, log)})`)
  if (!hasLog() && !(c.maxRepos > 0)) return stop(`there is no trust log at ${rel(ctx, log)}/ and the crawl budget (trust.crawl.maxRepos) is zero`)
  const dd = rel(ctx, ctx.digestDir)
  const seeds = `${rel(ctx, log)}/seeds.txt`
  const s = step('seeds', ctx.tools.exec('trust-seeds', 'node', ['packages/trust/bin/seeds.mjs', '--from', dd, '--out', seeds]))
  if (s.code !== 0) return stop(`the seeds could not be read from the digest folder (exit ${s.code}: ${lastLine(s.out)})`)
  if (c.maxRepos > 0) {
    print(`  trust: refreshing the log at ${rel(ctx, log)}/ (at most ${c.maxRepos} repos)`)
    const r = step('crawl', ctx.tools.npm('trust', ['crawl', '--dir', rel(ctx, log), '--seeds', seeds, '--since', String(c.since ?? '125d'), '--max-repos', String(c.maxRepos), '--max-rounds', String(c.maxRounds ?? 2)]))
    if (r.code !== 0 && !hasLog()) return stop(`the crawl fetched nothing (exit ${r.code}: ${lastLine(r.out)}): the network refused or failed, so there is no log to rank`)
    rec.crawl = { refreshed: true, code: r.code, last: lastLine(r.out), ...(r.code !== 0 ? { note: 'the refresh did not finish cleanly (a repo failed and will be asked for again); the log is ranked as it stands' } : {}) }
  } else rec.crawl = { refreshed: false, note: 'trust.crawl.maxRepos is 0: the log is ranked as it stands' }
  const membership = join(ctx.digestDir, 'membership.json')
  const rankDir = `${rel(ctx, log)}/rank/${w.label}`
  const rankArgs = ['rank', '--dir', rel(ctx, log), '--seeds', seeds, '--since', w.start, '--until', w.end, '--label', w.label, '--max-per-author', String(t.maxPerAuthor ?? 2), ...(existsSync(membership) ? ['--members', `${dd}/membership.json`] : [])]
  if (!existsSync(membership)) rec.membershipMissing = true
  const r = step('rank', ctx.tools.npm('trust', rankArgs))
  if (r.code !== 0 || !existsSync(join(ctx.root, rankDir, 'rank.json'))) return stop(`trust rank failed (exit ${r.code}: ${lastLine(r.out)})`)
  const tops = t.tops ?? {}
  const l = step('lanes', ctx.tools.npm('trust:lanes', ['--digest', dd, '--rank', rankDir, '--top', String(tops.trust ?? 40), '--outside-top', String(tops.outside ?? 40), ...(tops.maxRequests ? ['--max-requests', String(tops.maxRequests)] : [])]))
  if (l.code !== 0 || !existsSync(join(ctx.digestDir, 'lanes', 'trust.json'))) return stop(`trust:lanes failed (exit ${l.code}: ${lastLine(l.out)}): the network refused or a thread could not be read`)
  Object.assign(rec, summarise(ctx, { log, rankDir: join(ctx.root, rankDir) }))
  rec.made = true
  writeJson(file, rec)
  print(`  trust lanes made: trust ${rec.lanes.trust?.listed ?? 0} listed, outside ${rec.lanes.outside?.listed ?? 0} listed`)
  return rec
}

/** the figures the scope auditor judges the trust side by: counts only, never who acted */
export function summarise(ctx, { log, rankDir }) {
  const meta = readJson(join(rankDir, 'rank.json'), {})
  const u = meta.unfetchedShare
  const shares = typeof u === 'number' ? [u] : u && typeof u === 'object' ? Object.values(u).map((x) => (typeof x === 'number' ? x : x?.share)).filter((x) => typeof x === 'number') : []
  const top = existsSync(join(log, 'crawl-top.tsv')) ? /^# month=(\S+) round=(\d+) stable=(\d+)/m.exec(readFileSync(join(log, 'crawl-top.tsv'), 'utf8')) : null
  const lanes = {}
  for (const lane of ['trust', 'outside']) {
    const j = readJson(join(ctx.digestDir, 'lanes', `${lane}.json`))
    if (!j) continue
    const c = j.counts ?? {}
    lanes[lane] = { considered: c.considered ?? 0, listed: c.listed ?? (j.entries ?? []).length, inDigest: c.inDigest ?? 0, fetched: c.fetched ?? 0, refused: c.refused ?? {}, storyRanks: (j.entries ?? []).filter((e) => e.inDigest).map((e) => e.storyRank ?? null), note: j.note ?? null }
  }
  return {
    rank: { dir: rel(ctx, rankDir), window: meta.window ?? null, unfetchedShare: shares.length ? shares.reduce((a, b) => a + b, 0) / shares.length : null, unfetchedShareMean: typeof meta.unfetchedShareMean === 'number' ? meta.unfetchedShareMean : null, reposFetched: meta.reposFetched ?? null, threadsOverAuthorCap: meta.counts?.threadsOverAuthorCap ?? null, warnings: (meta.warnings ?? []).length },
    stability: top ? { month: top[1], round: Number(top[2]), stableRounds: Number(top[3]), of: ctx.config.trust?.stableRounds ?? 2 } : null,
    lanes,
  }
}

const pct = (x) => (typeof x === 'number' ? `${Math.round(1000 * x) / 10}%` : 'not recorded')
const refusals = (r = {}) => Object.entries(r).filter(([, v]) => v).map(([k, v]) => `${k} ${v}`).join(', ') || 'none'
const ranks = (xs) => {
  const known = xs.filter((x) => typeof x === 'number').sort((a, b) => a - b)
  const out = known.length ? `at story ranks ${known.join(', ')}` : ''
  const off = xs.length - known.length
  return [out, off ? `${off} outside the digest's ranking` : ''].filter(Boolean).join(', and ')
}

/** the section of scope/coverage.md on the trust lanes: plain sentences, made or not */
export function trustMd(rec) {
  const L = ['', '## Trust lanes', '']
  if (!rec.made) {
    L.push(`The trust and outside lanes were not made for this window: ${rec.reason}. Research runs on the scraper's lanes alone.`)
    return L.join('\n') + '\n'
  }
  L.push(`The trust and outside lanes were made for the digest's exact window from the trust log at \`${rec.log}/\` (\`${rec.rank.dir}\`). Trust orders where to look and promises nobody a place; who reacted is never known or written, only counts.`, '')
  L.push(`- **Unfetched share:** ${pct(rec.rank.unfetchedShareMean ?? rec.rank.unfetchedShare)} of the trust rests on accounts whose repos the crawl has not read${rec.rank.reposFetched != null ? ` (${rec.rank.reposFetched} repos in the log)` : ''}. It fell about one point per hundred repos on the first real crawl; what matters is whether the top of the ranking holds still.`)
  L.push(`- **Crawl:** ${rec.crawl?.refreshed ? `refreshed this run (exit ${rec.crawl.code}): ${rec.crawl.last || 'no summary line'}${rec.crawl.note ? `. ${rec.crawl.note}` : ''}` : rec.crawl?.note ?? 'not refreshed'}.`)
  L.push(`- **Stability:** ${rec.stability ? `the last crawl round (${rec.stability.month}, round ${rec.stability.round}) had ${rec.stability.stableRounds} stable round${rec.stability.stableRounds === 1 ? '' : 's'} running (the crawl stops at ${rec.stability.of})` : 'no crawl round is recorded (crawl-top.tsv), so stability is not known'}.`)
  for (const lane of ['trust', 'outside']) {
    const x = rec.lanes[lane]
    if (!x) continue
    L.push(`- **${lane}:** ${x.listed} listed of ${x.considered} considered; ${x.inDigest} the digest already held${x.inDigest ? ` (${ranks(x.storyRanks)})` : ''}, ${x.fetched} fetched apart from it. Not listed, by reason: ${refusals(x.refused)}.${x.note ? ` (${x.note}.)` : ''}`)
  }
  if (rec.membershipMissing) L.push("- **Outside:** the digest folder has no membership.json, so trust rank ran without --members and the outside lane is empty.")
  if (rec.rank.threadsOverAuthorCap) L.push(`- **Author cap:** ${rec.rank.threadsOverAuthorCap} threads were left out for the cap of threads per author.`)
  return L.join('\n') + '\n'
}

// ---------------------------------------------------------------- the year window

/** the months of a year folder that have lanes: [{ month, trust, outside, listed }] from lanes/year.json */
export function yearMonths(dir) {
  const y = readJson(join(dir, 'lanes', 'year.json'))
  return (y?.months ?? []).map((m) => ({ month: m.month, listed: (m.lanes?.trust?.listed ?? 0) + (m.lanes?.outside?.listed ?? 0) }))
}

/** a month's two lane pages, as paths inside the year folder */
export const monthPages = (month) => [`lanes/${month}.trust.md`, `lanes/${month}.outside.md`]

/** the skeleton ids a month's two lanes point at */
export function monthSkeletons(dir, month) {
  const ids = []
  for (const lane of ['trust', 'outside']) {
    const j = readJson(join(dir, 'lanes', `${month}.${lane}.json`))
    for (const id of j?.skeletons ?? (j?.entries ?? []).map((e) => e.id)) if (id && !ids.includes(id)) ids.push(id)
  }
  return ids
}

/** what is wrong with a year folder, or [] */
export function yearFolderProblems(dir, relDir) {
  const out = []
  if (!existsSync(join(dir, 'lanes', 'year.json'))) return [`${relDir}/lanes/year.json is missing`]
  if (!existsSync(join(dir, 'skeletons', 'index.json'))) out.push(`${relDir}/skeletons/index.json is missing`)
  for (const { month } of yearMonths(dir)) for (const lane of ['trust', 'outside']) for (const x of ['json', 'md']) if (!existsSync(join(dir, 'lanes', `${month}.${lane}.${x}`))) out.push(`${relDir}/lanes/${month}.${lane}.${x} is missing`)
  if (!yearMonths(dir).length) out.push(`${relDir}/lanes/year.json lists no month`)
  return out
}

/** the newest membership.json a weekly scrape left on this machine (the cluster for member flags) */
export function newestMembership(root) {
  const hits = []
  for (const base of ['data/weeks', 'data/ranges']) {
    const d = join(root, base)
    if (!existsSync(d)) continue
    for (const n of readdirSync(d)) {
      const f = join(d, n, 'membership.json')
      if (existsSync(f)) hits.push({ f, t: statSync(f).mtimeMs })
    }
  }
  return hits.sort((a, b) => b.t - a.t)[0]?.f ?? null
}

/** the runbook a year run stops with when it cannot make the year's lanes itself */
export function yearRunbook(ctx) {
  const y = ctx.config.trust?.year ?? {}
  const log = `data/trust/${y.label ?? 'year'}`
  const out = rel(ctx, ctx.digestDir)
  return [
    `On a machine with Rust ${ctx.config.trust?.rustMin ?? '1.90'} or newer that can reach Bluesky (packages/trust/README.md, "The year look back"):`,
    `  node packages/trust/bin/seeds.mjs --from data/weeks/<a recent week> --out ${log}/seeds.txt`,
    `  npm run trust -- crawl --dir ${log} --seeds ${log}/seeds.txt --since 455d --max-repos 500 --max-rounds 10`,
    `  npm run trust -- rank --dir ${log} --seeds ${log}/seeds.txt --all-months --members data/weeks/<week>/membership.json --per-month ${y.rankPerMonth ?? 50} --max-per-author ${ctx.config.trust?.maxPerAuthor ?? 2} --featured-as-of now`,
    `  npm run trust:lanes -- --rank ${log}/rank/all-months --out ${out} --membership data/weeks/<week>/membership.json --from ${ctx.year}-01 --to ${ctx.year}-12 --dry-run`,
    `  npm run trust:lanes -- --rank ${log}/rank/all-months --out ${out} --membership data/weeks/<week>/membership.json --from ${ctx.year}-01 --to ${ctx.year}-12`,
    `then run npm run produce -- --year ${ctx.year} again.`,
  ].join('\n')
}

/**
 * Stage 1's tool step for a year run: verify data/year/<year>/, or make it from the warm log when
 * the log exists (rank every month, then the year lanes), else stop with the runbook. Never crawls:
 * reading a year's repos is gigabytes and is started by hand. Returns { failed } or the record.
 */
export function prepareYear(ctx, { print = () => {} } = {}) {
  const dir = ctx.digestDir
  const relDir = rel(ctx, dir)
  const y = ctx.config.trust?.year ?? {}
  const rec = { format: 'late-cluster-year-record/1', year: ctx.year, folder: relDir, made: false, steps: [] }
  const fail = (why) => ({ failed: `${why}\n${yearRunbook(ctx)}` })
  if (!existsSync(join(dir, 'lanes', 'year.json'))) {
    if (ctx.config.trust?.enabled !== true) return fail(`there are no year lanes at ${relDir}/ and trust.enabled is false, so they are not made here`)
    const log = join(ctx.root, 'data', 'trust', y.label ?? 'year')
    if (!existsSync(join(log, 'repos.tsv'))) return fail(`there are no year lanes at ${relDir}/ and no trust log at ${rel(ctx, log)}/ to make them from`)
    const cargo = cargoProblem(ctx)
    if (cargo) return fail(`there are no year lanes at ${relDir}/, and the trust log cannot be ranked here: ${cargo}`)
    const membership = newestMembership(ctx.root)
    if (!membership) return fail('no scrape on this machine left a membership.json (npm run scrape -- --membership-only writes one), so the cluster is not known')
    const seeds = `${rel(ctx, log)}/seeds.txt`
    if (!existsSync(join(ctx.root, seeds))) {
      const s = ctx.tools.exec('trust-seeds', 'node', ['packages/trust/bin/seeds.mjs', '--from', rel(ctx, membership), '--out', seeds])
      rec.steps.push({ step: 'seeds', code: s.code, last: lastLine(s.out) })
      if (s.code !== 0) return fail(`the seeds could not be read (exit ${s.code}: ${lastLine(s.out)})`)
    }
    print(`  year: ranking every month of the log at ${rel(ctx, log)}/`)
    const r = ctx.tools.npm('trust', ['rank', '--dir', rel(ctx, log), '--seeds', seeds, '--all-months', '--members', rel(ctx, membership), '--per-month', String(y.rankPerMonth ?? 50), '--max-per-author', String(ctx.config.trust?.maxPerAuthor ?? 2), '--featured-as-of', 'now'])
    rec.steps.push({ step: 'rank', code: r.code, last: lastLine(r.out) })
    if (r.code !== 0) return fail(`trust rank --all-months failed (exit ${r.code}: ${lastLine(r.out)})`)
    const l = ctx.tools.npm('trust:lanes', ['--rank', `${rel(ctx, log)}/rank/all-months`, '--out', relDir, '--membership', rel(ctx, membership), '--from', `${ctx.year}-01`, '--to', `${ctx.year}-12`, '--per-month', String(y.perMonth ?? 30), '--outside-per-month', String(y.outsidePerMonth ?? 15), '--max-requests', String(y.maxRequests ?? 2000)])
    rec.steps.push({ step: 'lanes', code: l.code, last: lastLine(l.out) })
    if (l.code !== 0) return fail(`trust:lanes in year mode stopped (exit ${l.code}: ${lastLine(l.out)}); over the budget it refuses to start: see its --dry-run, then raise --max-requests or pass --force by hand`)
    rec.made = true
  }
  const problems = yearFolderProblems(dir, relDir)
  if (problems.length) return fail(`the year folder is not complete: ${problems.join('; ')}`)
  rec.months = yearMonths(dir)
  writeJson(prodFile(ctx, YEAR_RECORD), rec)
  return rec
}

/** the year's figures for the scope review: coverage by month, refusals, shortened trust windows, concentration */
export function yearCoverage(ctx) {
  const dir = ctx.digestDir
  const y = readJson(join(dir, 'lanes', 'year.json'), {})
  const entries = []
  for (const m of y.months ?? []) for (const lane of ['trust', 'outside']) for (const e of readJson(join(dir, 'lanes', `${m.month}.${lane}.json`), {}).entries ?? []) entries.push({ month: m.month, lane, did: e.root?.did ?? null, handle: e.root?.handle ?? null, member: e.root?.member === true })
  const by = new Map()
  for (const e of entries) {
    const k = e.did ?? e.handle ?? '?'
    by.set(k, { handle: e.handle ?? k, n: (by.get(k)?.n ?? 0) + 1 })
  }
  const ranked = [...by.values()].sort((a, b) => b.n - a.n || (a.handle < b.handle ? -1 : 1))
  const share = (n) => (entries.length ? Math.round((100 * n) / entries.length) : null)
  const d = ctx.digest
  const featured = entries.filter((e) => { const a = e.handle ? d.accounts.get(String(e.handle).toLowerCase()) : null; return a?.featuredBefore }).length
  return {
    year: ctx.year,
    folder: rel(ctx, dir),
    rank: y.rank ?? null,
    trustWindow: y.trustWindow ?? null,
    cluster: y.cluster ?? null,
    months: (y.months ?? []).map((m) => ({ month: m.month, trust: m.lanes?.trust ?? null, outside: m.lanes?.outside ?? null, elsewhere: m.elsewhere ?? 0, refused: m.refused ?? {}, trustWindowDays: m.trustWindowDays ?? null, shortened: m.trustWindowShortened === true, tokens: m.tokensEstimate ?? null })),
    totals: y.totals ?? null,
    entries: entries.length,
    authors: by.size,
    top10Share: share(ranked.slice(0, 10).reduce((t, a) => t + a.n, 0)),
    top10: ranked.slice(0, 10),
    threeOrMore: ranked.filter((a) => a.n >= 3),
    memberShare: share(entries.filter((e) => e.member).length),
    featuredShare: share(featured),
    emptyMonths: (y.months ?? []).filter((m) => !((m.lanes?.trust?.listed ?? 0) + (m.lanes?.outside?.listed ?? 0))).map((m) => m.month),
  }
}

export function yearCoverageMd(c) {
  const v = (x) => (x == null ? 'n/a' : `${x} %`)
  const L = [`# The year's lanes, ${c.year}`, '', `For the scope review: the year's trust and outside lanes in \`${c.folder}/\` (its table of contents is \`${c.folder}/lanes/year.md\`). No digest exists for a year; these figures are from the lanes alone. Trust orders where to look and promises nobody a place; who reacted is never known or written.`, '']
  L.push('| month | trust (listed of considered) | outside (listed of considered) | ranked higher elsewhere | not listed, by reason | trust window | tokens (estimate) |', '|---|---|---|---|---|---|---|')
  for (const m of c.months) L.push(`| ${m.month} | ${m.trust ? `${m.trust.listed} of ${m.trust.considered}` : '?'} | ${m.outside ? `${m.outside.listed} of ${m.outside.considered}` : '?'} | ${m.elsewhere} | ${refusals(m.refused)} | ${m.shortened ? `shortened, ${m.trustWindowDays} days` : m.trustWindowDays != null ? `${m.trustWindowDays} days` : 'not recorded'} | ${m.tokens ?? '?'} |`)
  L.push('')
  if (c.totals) L.push(`The year: ${c.totals.listed ?? '?'} listed, ${c.totals.skeletons ?? '?'} skeletons; not listed, by reason: ${refusals(c.totals.refused)}.`, '')
  if (c.emptyMonths.length) L.push(`Months with nothing listed: ${c.emptyMonths.join(', ')}.`, '')
  L.push(c.trustWindow?.shortened?.length ? `Shortened trust windows: ${c.trustWindow.shortened.map((x) => `${x.month} (${x.days} days)`).join(', ')}; those months rest on fewer interactions.` : 'Trust windows: no month in the folder is recorded as shortened.', '')
  L.push('**Concentration**', '', '| measure | value |', '|---|---|')
  L.push(`| entries listed over the year | ${c.entries} |`, `| distinct thread authors | ${c.authors} |`, `| share of entries by the ten most frequent authors | ${v(c.top10Share)} |`, `| share of entries by members of the cluster | ${v(c.memberShare)} |`, `| share of entries by accounts the show has featured | ${v(c.featuredShare)} |`, '')
  L.push(`The ten most frequent authors: ${c.top10.map((a) => `@${a.handle} (${a.n})`).join(', ') || 'none'}.`, '')
  if (c.threeOrMore.length) L.push(`Authors holding three or more entries: ${c.threeOrMore.map((a) => `@${a.handle} (${a.n})`).join(', ')}.`, '')
  if (c.cluster) L.push(`The cluster: ${c.cluster}.`, '')
  return L.join('\n') + '\n'
}
