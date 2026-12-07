// The year look back (packages/trust/README.md, "The year look back"): the trust and outside lanes,
// month by month, from `trust rank --all-months` alone, with no digest. Node builtins only.
//
// For each month it takes the top threads of the rank's threads.tsv and outside-threads.tsv for
// that month, fetches each thread once through the scraper's own client (its host, User-Agent,
// pacing, retries and request budget; the response cache under <out>/.cache/http), reads the
// profile of every account in the fetched threads through Consent.checkProfile, and builds
// skeletons with the scraper's own analyze() and buildSkeletons(), exactly as `trust:lanes` builds a
// thread the digest does not hold (lanes.mjs, analyseApart). It decides no consent, topic or tone
// rule of its own; it only refuses more: a thread with an account whose profile could not be read
// is not listed (fail closed).
//
// Writes <out>/skeletons/ (x-<id>.json, index.json, by-post.json), <out>/lanes/<month>.trust.*,
// <month>.outside.*, and <out>/lanes/year.md (with year.json). Who replied to, quoted, reposted or
// liked anything is never written: the rank files hold only counts, and only counts are copied.

import { readFileSync, existsSync, readdirSync, writeFileSync, mkdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { loadConfig } from '../../scraper/src/config.js'
import { Consent } from '../../scraper/src/consent.js'
import { XrpcClient, DEFAULT_USER_AGENT, BudgetExhausted, buildUrl } from '../../scraper/src/http.js'
import * as api from '../../scraper/src/api.js'
import { PostStore, slimProfile, privateProfile } from '../../scraper/src/collect.js'
import { stringifySkeleton, stringifyIndex, laneSkeletonIds, LANE_FORMAT, INDEX_FORMAT } from '../../scraper/src/skeletons.js'
import { showDids } from '../../scraper/src/tagged.js'
import { loadLedger, featuredLookup } from '../../scraper/src/ledger.js'
import { readShowDid, writeOutputs, REPO_ROOT } from '../../scraper/src/run.js'
import { didOfUri } from '../../scraper/src/normalize.js'
import { readTsv } from './compare.mjs'
import { LanesError, TRUST_LANES, analyseApart, verdictFor, refusalText, featuredRule } from './lanes.mjs'
import { tokensEstimate } from './size.mjs'

export const YEAR_FORMAT = 'late-cluster-trust-year/1'
/** Accounts guessed per thread not yet fetched (its author and about four more), for the budget. */
export const ACCOUNTS_PER_THREAD = 5
const REASONS = ['excluded', 'consent', 'aboutShow', 'notFound', 'budget', 'unchecked', 'sameStory']

const readJson = (p) => JSON.parse(readFileSync(p, 'utf8'))
const num = (v) => (v == null || v === '' || v === '-' ? null : Number(v))
const clip = (s, n) => {
  const t = String(s ?? '').replace(/\s+/g, ' ').trim()
  return t.length > n ? t.slice(0, n).replace(/\s+\S*$/, '') + ' …' : t
}
const sig = (x) => (x == null ? '?' : Number(x).toPrecision(3))
const plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`
const MONTH_RE = /^\d{4}-\d{2}$/
const monthStart = (m) => Date.UTC(Number(m.slice(0, 4)), Number(m.slice(5, 7)) - 1, 1)
const monthEnd = (m) => Date.UTC(Number(m.slice(0, 4)), Number(m.slice(5, 7)), 1)
const iso = (ms) => new Date(ms).toISOString()
const bytes = (s) => Buffer.byteLength(s, 'utf8')

/** Every DID a fetched thread holds: authors, quoted authors, mentions, anyone. */
export function didsIn(v, out = new Set(), depth = 0) {
  if (!v || typeof v !== 'object' || depth > 80) return out
  if (Array.isArray(v)) { for (const x of v) didsIn(x, out, depth + 1); return out }
  if (typeof v.did === 'string' && v.did.startsWith('did:')) out.add(v.did)
  for (const k of Object.keys(v)) didsIn(v[k], out, depth + 1)
  return out
}

/** The rank folder, which must be `trust rank --all-months`. */
export function loadYearRank(rankDir) {
  const need = (f) => { if (!existsSync(join(rankDir, f))) throw new LanesError(`${join(rankDir, f)}: not found (run trust rank --all-months first)`) }
  need('rank.json')
  need('threads.tsv')
  const meta = readJson(join(rankDir, 'rank.json'))
  if (meta.format !== 'late-cluster-trust-rank/1') throw new LanesError(`${rankDir}/rank.json: not a trust rank`)
  if (meta.window?.kind !== 'all-months') throw new LanesError(`${rankDir}: ranked as one window (${meta.window?.kind}); the year mode needs trust rank --all-months`)
  const opt = (f) => (existsSync(join(rankDir, f)) ? readTsv(join(rankDir, f)) : null)
  return { meta, threads: readTsv(join(rankDir, 'threads.tsv')), posts: opt('posts.tsv') ?? [], outsideThreads: opt('outside-threads.tsv'), outsidePosts: opt('outside.tsv') ?? [] }
}

/** The handles that asked the show to be left out, from any reviewers/about-show.json given. */
export function askedHandles(files = []) {
  const out = new Set()
  let read = 0
  for (const f of files) {
    const p = existsSync(join(f, 'reviewers', 'about-show.json')) ? join(f, 'reviewers', 'about-show.json') : f
    if (!existsSync(p)) throw new LanesError(`${f}: no about-show.json there`)
    for (const r of readJson(p).optOutRequests ?? []) if (r?.handle) out.add(r.handle)
    read++
  }
  return { handles: [...out].sort(), read }
}

/** Every reviewers/about-show.json under data/weeks/ and data/ranges/: what the weekly scrapes caught. */
export function discoverAboutShow(dataDir = join(REPO_ROOT, 'data')) {
  const found = []
  for (const kind of ['weeks', 'ranges']) {
    const d = join(dataDir, kind)
    if (!existsSync(d)) continue
    for (const w of readdirSync(d).sort()) {
      const p = join(d, w, 'reviewers', 'about-show.json')
      if (existsSync(p)) found.push(p)
    }
  }
  return found
}

/** Walk a response cache, teaching Consent every DID, handle and display name in it (as lanes.mjs does). */
function learnFromCache(consent, cacheDir) {
  if (!existsSync(cacheDir)) return 0
  let read = 0
  const walk = (v, depth) => {
    if (!v || typeof v !== 'object' || depth > 40) return
    if (Array.isArray(v)) { for (const x of v) walk(x, depth + 1); return }
    if (typeof v.did === 'string' && typeof v.handle === 'string') consent.check({ did: v.did, handle: v.handle, displayName: v.displayName, labels: v.labels })
    for (const k of Object.keys(v)) walk(v[k], depth + 1)
  }
  for (const f of readdirSync(cacheDir).filter((x) => x.endsWith('.json')).sort()) {
    try { walk(readJson(join(cacheDir, f)).body, 0); read++ } catch { /* a damaged cache file teaches nothing */ }
  }
  return read
}

/**
 * Each month's candidates for one lane: the first `n` rows of that month in the rank file. Each
 * month was ranked as its own window (as `trust rank --month` ranks it) and the file then ranked
 * by score, so its order within a month is the month's own order; `monthRank`, written by
 * `trust rank --all-months`, says so outright and is used when present.
 */
function monthCandidates(lane, rows, n, postRows, months) {
  const byRoot = new Map()
  for (const p of postRows) {
    const root = p.thread_root && p.thread_root !== '-' ? p.thread_root : p.uri
    const k = `${p.month}\t${root}`
    if (!byRoot.has(k)) byRoot.set(k, [])
    byRoot.get(k).push(p.uri)
  }
  const out = []
  const seen = new Map()
  for (const r of rows ?? []) {
    if (!months.has(r.month)) continue
    const i = (seen.get(r.month) ?? 0) + 1
    seen.set(r.month, i)
    const monthRank = r.monthRank != null && r.monthRank !== '' ? Number(r.monthRank) : i
    if (monthRank > n) continue
    out.push({
      lane, month: r.month, monthRank, threadRank: Number(r.rank), root: r.root, author: r.author ?? didOfUri(r.root),
      score: Number(r.score), actors: lane === 'outside' ? num(r.memberActors) : num(r.actors), memberActors: num(r.memberActors),
      hops: num(r.authorHops), posts: [r.root, ...(byRoot.get(`${r.month}\t${r.root}`) ?? []).filter((u) => u !== r.root)],
      home: null, refused: null, id: null,
    })
  }
  return out
}

/** The rule text for one month's lane: the weekly rule, made a month's. */
const yearRules = {
  trust: (meta, month, n) => `The threads the trust ranking puts first for ${month} (the top ${n} of that month in threads.tsv from trust rank --all-months, ${iso(monthStart(month)).slice(0, 10)} to ${iso(monthEnd(month)).slice(0, 10)}). This is one month of a look back over the year: no digest exists for it, so every thread here was fetched on its own and analysed apart from any weekly digest. What trust is: an EigenTrust score, a personalised PageRank from the show's seed accounts over who follows, replies to, quotes, reposts and likes whom, read from public repos; an account is trusted when accounts the seeds trust interact with it. The scores come from the cluster as it was in ${month}: each action counts at the trust its account had that month. A thread's score is the sum, over the distinct accounts that replied to, quoted, reposted or liked a post in it that month, of that account's trust times the action's weight, each account counted once at its strongest action. Each entry gives that score, how many accounts acted and how many of them are the cluster's (counts only: who acted is never listed), and how far the author is from the seeds by known follows. Engagement counts in the skeletons (likes, reposts, replies, quotes) are as of the fetch, not as of ${month}; a thread or post deleted since is gone, and is counted as not found. Trust orders where to look and decides nothing else: every consent, topic and tone rule still applies to every post, and threads those rules refuse, or that are about the show, are counted and not listed; so is a thread with an account whose profile could not be read. A thread that ranked in more than one month is listed in the month where it ranked highest and noted in the others.${featuredRule(meta.featured, { when: `in ${month}`, month })}`,
  outside: (meta, month, n) => `Threads by accounts outside the cluster that the cluster appreciated in ${month} (the top ${n} of that month in outside-threads.tsv from trust rank --all-months --members, ${iso(monthStart(month)).slice(0, 10)} to ${iso(monthEnd(month)).slice(0, 10)}). This is one month of a look back over the year: no digest exists for it, so every thread here was fetched on its own and analysed apart. Outside means the thread's author is not a member of the cluster given to trust rank, not a seed, not the show and not excluded. The score counts only what members and seeds did that month: each such account that replied to, quoted, reposted or liked a post in the thread, once at its strongest action, times its trust as it was in ${month} (an EigenTrust score from the show's seed accounts: an account is trusted when accounts the seeds trust interact with it). At least ${meta.outside?.limits?.minMemberActors ?? 3} cluster accounts had to act, so one fan cannot carry a thread, and at most ${meta.outside?.limits?.maxPerAuthor ?? 2} threads per author were kept each month. Hops are follow hops from the seeds through the follows the trust crawl has read; the true distance can be shorter, and "no known path" means only that. These authors are not members and did not ask to be looked at: treat each as the tagged lane treats a target outside the cluster. Engagement counts in the skeletons are as of the fetch, not as of ${month}; a thread deleted since is gone, and is counted as not found. Every consent, topic and tone rule applies to their posts as to anyone's, and the cluster's appreciation is a reason to look, never a promise of a place. Who acted is never listed, only how many. A thread that ranked in more than one month is listed in the month where it ranked highest and noted in the others.${featuredRule(meta.featured, { when: `in ${month}`, month })}`,
}

/** The ids a later month's analysis gave that an earlier month already holds: renamed, deterministically. */
function claimIds(sk, month, taken) {
  const rename = new Map()
  for (const id of sk.files.keys()) if (taken.has(id)) rename.set(id, `${id}-${month}`)
  if (rename.size) {
    for (const [from, to] of rename) { const f = sk.files.get(from); sk.files.delete(from); f.id = to; sk.files.set(to, f) }
    for (const [u, id] of sk.storyOfPost) if (rename.has(id)) sk.storyOfPost.set(u, rename.get(id))
    for (const r of sk.index.skeletons) if (rename.has(r.id)) r.id = rename.get(r.id)
  }
  for (const id of sk.files.keys()) taken.add(id)
}

/**
 * Build the year's lanes. With `dryRun`, nothing is fetched or written: the plan is returned.
 * @param {object} a
 * @param {string} a.rankDir a `trust rank --all-months` folder @param {string} a.out
 * @param {number} [a.perMonth] @param {number} [a.outsidePerMonth] @param {number} [a.maxRequests]
 * @param {boolean} [a.force] start even when the plan is over the budget
 * @param {string} [a.membership] membership.json: the cluster, for member flags
 * @param {string[]} [a.aboutShow] about-show.json files (or scrape folders) whose requests to the show count
 * @param {string[]} [a.namesFrom] scrape folders whose response caches teach Consent more names
 * @param {string} [a.from] @param {string} [a.to] months, inclusive
 * @param {number} [a.profileMaxAgeHours] a profile read this recently is not read again
 */
export async function buildYear({ rankDir, out, perMonth = 30, outsidePerMonth = 15, maxRequests = 2000, force = false, membership, aboutShow = [], namesFrom = [], from, to, profileMaxAgeHours = 24, dryRun = false, fetchImpl, sleep, config, ledgerDir, env = process.env, now = Date.now(), log = () => {} }) {
  if (!out) throw new LanesError('--out is required for the year mode')
  rankDir = resolve(rankDir)
  out = resolve(out)
  for (const [k, v] of [['--from', from], ['--to', to]]) if (v != null && !MONTH_RE.test(v)) throw new LanesError(`${k}: expected YYYY-MM, got ${v}`)
  const R = loadYearRank(rankDir)
  config = structuredClone(config ?? loadConfig())
  config.cluster.showAccount = { ...(config.cluster.showAccount ?? {}), did: config.cluster.showAccount?.did ?? readShowDid() }
  const showSet = showDids(config, [readShowDid()].filter(Boolean))
  config.show.accountDids = [...showSet]

  // The cluster: membership.json when given, else the rank's seeds (said so in year.md).
  let memberDids
  let clusterNote
  if (membership) {
    const m = readJson(resolve(membership))
    memberDids = new Set([...(m.members ?? []), ...(m.seeds ?? [])].map((x) => (typeof x === 'string' ? x : x?.did)).filter((d) => typeof d === 'string' && d.startsWith('did:')))
    clusterNote = 'membership.json\'s members and seeds'
  } else {
    memberDids = new Set((R.meta.seeds ?? []).filter((d) => typeof d === 'string' && d.startsWith('did:')))
    clusterNote = 'no --membership was given: only the seeds count as the cluster, so member flags are false for everyone else'
  }

  // Consent: the opt-out list, any request to the show the weekly scrapes caught, and every name
  // in the year's own cache and in any scrape cache given (lanes.mjs's consentFor, without a digest).
  const asked = askedHandles(aboutShow)
  const consent = new Consent({ optOut: [...config.optOut.accounts, ...asked.handles], blockedLabels: config.scoring.blockedLabels, selfDeclaredPatterns: config.safety.selfDeclaredOptOut.patterns, indirectPatterns: config.safety.selfDeclaredOptOut.indirectPatterns ?? [], reviewPatterns: config.safety.bioReview?.patterns ?? [], naming: config.safety.excludedMentions })
  const cacheDir = join(out, '.cache', 'http')
  let cacheFilesRead = learnFromCache(consent, cacheDir)
  for (const f of namesFrom) cacheFilesRead += learnFromCache(consent, join(resolve(f), '.cache', 'http'))

  // The months: every month the rank holds, within --from and --to.
  const months = (R.meta.window?.months ?? []).filter((m) => (!from || m >= from) && (!to || m <= to))
  const monthSet = new Set(months)
  const lanes = {
    trust: monthCandidates('trust', R.threads, perMonth, R.posts, monthSet),
    outside: monthCandidates('outside', R.outsideThreads, outsidePerMonth, R.outsidePosts, monthSet),
  }
  const all = [...lanes.trust, ...lanes.outside]

  // A thread in more than one month is listed where it ranked highest: the best place within its
  // month, then the trust lane before the outside lane, then the higher score, then the earlier month.
  const best = new Map()
  const better = (a, b) => a.monthRank - b.monthRank || (a.lane === b.lane ? 0 : a.lane === 'trust' ? -1 : 1) || b.score - a.score || (a.month < b.month ? -1 : a.month > b.month ? 1 : 0)
  for (const c of all) { const b = best.get(c.root); if (!b || better(c, b) < 0) best.set(c.root, c) }
  for (const c of all) c.home = best.get(c.root).month
  const homes = all.filter((c) => c.home === c.month)

  // Before any request: the show's own threads and excluded authors.
  for (const c of homes) {
    if (showSet.has(c.author)) c.refused = 'aboutShow'
    else if (consent.excludedDid(c.author)) c.refused = 'excluded'
  }
  // Best first across months and lanes, so a tight budget cuts the bottom of every month.
  const order = [...homes].filter((c) => !c.refused).sort((a, b) => a.monthRank - b.monthRank || (a.month < b.month ? -1 : a.month > b.month ? 1 : 0) || (a.lane === 'trust' ? -1 : 1))
  const toFetch = [...new Set(order.map((c) => c.root))]

  const cc = config.client
  const depth = config.lanes?.tagged?.threadDepth ?? 6
  const client = new XrpcClient({
    host: cc.host, userAgent: env.SCRAPER_USER_AGENT || cc.userAgent || DEFAULT_USER_AGENT,
    concurrency: cc.concurrency, minIntervalMs: cc.minIntervalMs, maxRequests,
    maxRetries: cc.maxRetries, backoffBaseMs: cc.backoffBaseMs, timeoutMs: cc.timeoutMs, cacheDir, log,
    ...(fetchImpl ? { fetchImpl } : {}), ...(sleep ? { sleep } : {}),
  })
  const threadUrl = (root) => buildUrl(client.host, 'app.bsky.feed.getPostThread', { uri: root, depth, parentHeight: 0 })
  const checksPath = join(out, '.cache', 'profile-checks.json')
  // did -> when its profile was last read fresh; `gone` -> when a batch that asked for it came
  // back without it (a deleted or deactivated account). Private working state, never output.
  const saved = existsSync(checksPath) ? readJson(checksPath) : {}
  const checks = saved.read ?? {}
  const gone = saved.gone ?? {}
  const maxAge = profileMaxAgeHours * 3600_000
  const recent = (d) => Number.isFinite(checks[d]) && now - checks[d] < maxAge
  const recentlyGone = (d) => Number.isFinite(gone[d]) && now - gone[d] < maxAge

  // The plan: thread fetches not cached, and profile requests (exact for cached threads, guessed
  // for the rest), against the budget.
  let cached = 0
  const knownAccounts = new Set()
  for (const r of toFetch) {
    const hit = await client.readCache(threadUrl(r))
    if (!hit) continue
    cached++
    if (hit.status === 200) for (const d of didsIn(hit.body?.thread)) if (!consent.excludedDid(d)) knownAccounts.add(d)
  }
  const threadRequests = toFetch.length - cached
  const knownToRead = [...knownAccounts].filter((d) => !recent(d) && !recentlyGone(d)).length
  const profileRequests = Math.ceil((knownToRead + ACCOUNTS_PER_THREAD * threadRequests) / 25)
  const plan = {
    months: months.length, threadsConsidered: all.length, threadsListedElsewhere: all.length - homes.length,
    refusedBeforeFetching: homes.filter((c) => c.refused).length,
    threadsToFetch: toFetch.length, threadsCached: cached, threadRequests,
    profileBatches: profileRequests, profileAccountsKnown: knownToRead,
    profileNote: `one getProfiles per 25 accounts: exact for threads already cached, ${ACCOUNTS_PER_THREAD} accounts guessed for each thread not yet fetched; a profile read in the last ${profileMaxAgeHours} hours is not read again`,
    totalRequests: threadRequests + profileRequests, budget: maxRequests,
    overBudget: threadRequests + profileRequests > maxRequests,
    perMonth: Object.fromEntries(months.map((m) => [m, { trust: lanes.trust.filter((c) => c.month === m).length, outside: lanes.outside.filter((c) => c.month === m).length, toFetch: new Set(homes.filter((c) => c.month === m && !c.refused).map((c) => c.root)).size }])),
    outsideRanked: R.outsideThreads != null, cacheFilesRead, askedTheShow: asked.handles.length, aboutShowFilesRead: asked.read,
  }
  if (dryRun) return { dryRun: true, ...plan }
  if (plan.overBudget && !force) {
    throw new LanesError(`the plan needs about ${plan.totalRequests} requests (${threadRequests} thread fetches, ${profileRequests} profile batches), over --max-requests ${maxRequests}: raise it, narrow --from/--to or --per-month, or pass --force to fetch the best of each month within the budget`)
  }

  // Fetch, best first, keeping requests back for the profile checks.
  const warnings = []
  const fetched = new Map() // root -> 'ok' | 'notFound' | 'budget'
  const threadJson = new Map()
  for (const root of toFetch) {
    const isCached = await client.readCache(threadUrl(root))
    const left = toFetch.length - fetched.size
    const reserve = Math.ceil((knownToRead + ACCOUNTS_PER_THREAD * left) / 25)
    if (!isCached && client.remaining() <= reserve) { fetched.set(root, 'budget'); continue }
    try {
      const t = await api.getPostThread(client, root, { depth })
      if (t?.post) { threadJson.set(root, t); fetched.set(root, 'ok') } else fetched.set(root, 'notFound')
    } catch (err) {
      fetched.set(root, err instanceof BudgetExhausted ? 'budget' : 'notFound')
      if (!(err instanceof BudgetExhausted) && !(err?.status >= 400 && err?.status < 500)) warnings.push(`thread: ${err.message}`)
    }
  }
  // Learn every name in the fetched threads before any profile is read or any post analysed.
  const learner = new PostStore(consent)
  for (const t of threadJson.values()) learner.addThread(t)

  // Everyone in a fetched thread, read through Consent.checkProfile: fresh, unless read within
  // the last profileMaxAgeHours (then from the year's own cache). One batch of 25 at a time, so a
  // failed batch is known by its accounts.
  const accountsOf = new Map([...threadJson].map(([root, t]) => [root, didsIn(t)]))
  const appearing = new Set()
  for (const s of accountsOf.values()) for (const d of s) appearing.add(d)
  const todo = [...appearing].filter((d) => !consent.excludedDid(d)).sort()
  const profiles = new Map()
  const bios = new Map()
  const failed = new Map() // did -> 'budget' | 'unchecked'
  const take = (p) => { consent.checkProfile(p); profiles.set(p.did, slimProfile(p)); bios.set(p.did, privateProfile(p)) }
  // An account recently found gone is not asked again within the hours, and stays unchecked.
  for (const d of todo.filter((x) => !recent(x) && recentlyGone(x))) failed.set(d, 'unchecked')
  for (const [list, fresh] of [[todo.filter(recent), false], [todo.filter((d) => !recent(d) && !recentlyGone(d)), true]]) {
    for (let i = 0; i < list.length; i += 25) {
      const batch = list.slice(i, i + 25)
      let why = null
      const got = await api.getProfiles(client, batch, { fresh, onError: (e) => { why = e instanceof BudgetExhausted ? 'budget' : 'unchecked'; warnings.push(`profiles: a batch failed (${e instanceof BudgetExhausted ? 'request budget exhausted' : e.message})`) } })
      for (const p of got) { if (!batch.includes(p.did)) continue; take(p); if (fresh) { checks[p.did] = now; delete gone[p.did] } }
      for (const d of batch) {
        if (profiles.has(d)) continue
        failed.set(d, why ?? 'unchecked')
        if (!why && fresh) gone[d] = now // the batch answered without it: gone, not a failure to retry at once
      }
    }
  }
  mkdirSync(join(out, '.cache'), { recursive: true })
  const sorted = (o) => Object.fromEntries(Object.entries(o).sort())
  writeFileSync(checksPath, JSON.stringify({ read: sorted(checks), gone: sorted(gone) }) + '\n')

  // Each month analysed apart, as of that month: its own window, and the featured rule as the rank
  // read it: at the month's end, or (trust rank --featured-as-of now, the look-back setting) at
  // the moment the rank was made, for every month.
  const ledger = loadLedger(ledgerDir === undefined ? join(REPO_ROOT, 'docs', 'ledger') : ledgerDir, { repoRoot: REPO_ROOT })
  const rankNow = R.meta.featured?.asOfMode === 'now' ? Date.parse(R.meta.featured?.asOf?.time) : NaN
  const files = new Map() // id -> skeleton
  const indexRows = []
  const taken = new Set()
  const analysis = new Map()
  for (const month of months) {
    const mine = [...new Set(homes.filter((c) => c.month === month && fetched.get(c.root) === 'ok').map((c) => c.root))]
    const store = new PostStore(consent)
    for (const r of mine) store.addThread(threadJson.get(r))
    const window = { label: month, kind: 'month', start: monthStart(month), end: monthEnd(month) }
    const a = analyseApart({
      posts: [...store.posts.values()], store, window, skWindow: { label: month, kind: 'month', start: iso(window.start), end: iso(window.end) },
      memberDids, consent, config, profiles, bios, featured: featuredLookup(ledger, Number.isFinite(rankNow) ? rankNow : window.end), showSet,
    })
    if (a.sk) claimIds(a.sk, month, taken)
    analysis.set(month, a)
  }

  // Each home thread to its skeleton, or the reason it is not listed.
  for (const c of homes) {
    if (c.refused) continue
    const f = fetched.get(c.root)
    if (f !== 'ok') { c.refused = f ?? 'notFound'; continue }
    if (consent.excludedDid(c.author)) { c.refused = 'excluded'; continue }
    const missing = [...accountsOf.get(c.root)].filter((d) => !consent.excludedDid(d) && !profiles.has(d))
    if (missing.length) { c.refused = missing.some((d) => failed.get(d) === 'budget') ? 'budget' : 'unchecked'; continue }
    const v = verdictFor(c, { ...analysis.get(c.month), profiles })
    if (v.refused) { c.refused = v.refused; continue }
    c.id = v.id
  }

  // The lanes, month by month; a thread listed in another month is noted, not listed again.
  const lanesOut = {}
  const listedHome = (root) => homes.filter((c) => c.root === root && c.id && !c.refused).sort(better)[0] ?? null
  for (const month of months) {
    const { sk } = analysis.get(month)
    for (const lane of TRUST_LANES) {
      const seen = new Set()
      const counts = { considered: 0, listed: 0, fetched: 0, elsewhere: 0, refused: Object.fromEntries(REASONS.map((k) => [k, 0])) }
      const entries = []
      const elsewhere = []
      for (const c of lanes[lane].filter((x) => x.month === month)) {
        counts.considered++
        if (c.home !== month) {
          counts.elsewhere++
          const h = listedHome(c.root)
          if (h) elsewhere.push({ root: c.root, monthRank: c.monthRank, score: c.score, listedIn: h.month, lane: h.lane, id: h.id })
          continue
        }
        if (!c.refused && seen.has(c.id)) c.refused = 'sameStory'
        if (c.refused) { counts.refused[c.refused]++; continue }
        seen.add(c.id)
        const skel = sk.files.get(c.id)
        const first = !files.has(c.id)
        files.set(c.id, skel)
        skel.rank = null
        skel.outsideCluster = (first || skel.outsideCluster) && !memberDids.has(c.author)
        skel.outsideDigest = true
        skel.month = month
        skel.note = `fetched only because the trust ranking listed it for ${month} in a look back over the year; analysed apart from any digest; engagement counts are as of the fetch, not of ${month}`
        const why = lane === 'trust'
          ? `thread ${c.monthRank} of the trust ranking for ${month} (score ${sig(c.score)}, ${plural(c.actors ?? 0, 'account')} acted${c.memberActors != null ? `, ${c.memberActors} of the cluster` : ''})`
          : `thread ${c.monthRank} by an account outside the cluster for ${month}, appreciated by ${plural(c.memberActors ?? 0, 'cluster account')} (score ${sig(c.score)})`
        if (!skel.lanes.some((l) => l.lane === lane)) skel.lanes.push({ lane, why })
        const posts = [...(skel.context ?? []), ...(skel.posts ?? [])]
        const rp = posts.find((p) => p.uri === c.root) ?? skel.posts?.[0] ?? null
        const a = rp?.author ?? {}
        const marks = skel.marks ?? {}
        const what = marks.leadMarked ? `(lead post marked: ${Object.keys(marks.topics ?? {}).join(', ')})` : clip(skel.headline || rp?.text || '(no text)', config.lanes?.lineChars ?? 90)
        const hops = c.hops == null ? 'no known follow path from the seeds' : `${plural(c.hops, 'follow hop')} from the seeds`
        const who = lane === 'trust'
          ? `trust ${sig(c.score)} from ${plural(c.actors ?? 0, 'account')}${c.memberActors != null ? ` (${c.memberActors} of the cluster)` : ''}`
          : `trust ${sig(c.score)} from ${plural(c.memberActors ?? 0, 'cluster account')}`
        const line = `${what} — ${who}; ${hops}; thread ${c.monthRank} of ${month}${a.small ? '; a small account' : ''}${a.member ? '' : '; not by a member'}; ${plural(skel.stats?.posts ?? 0, 'post')}, reach ${skel.reach?.score ?? '?'}${marks.postsMarked ? `, ${marks.postsMarked} posts marked` : ''}${marks.repostNoted ? `, ${marks.repostNoted} with a repost note` : ''}`
        entries.push({
          rank: entries.length + 1, id: c.id, line, score: c.score, file: `skeletons/${c.id}.json`,
          trustScore: c.score, threadRank: c.threadRank, monthRank: c.monthRank, month, actors: c.actors, memberActors: c.memberActors, authorHops: c.hops,
          outsideCluster: !memberDids.has(c.author),
          root: rp ? { uri: rp.uri, url: rp.url ?? null, did: a.did ?? c.author, handle: rp.handle ?? null, member: !!a.member, small: !!a.small, followers: a.followers ?? null, ...(rp.redacted ? { redacted: true } : {}) } : { uri: c.root, did: c.author },
          marks: { postsMarked: marks.postsMarked ?? 0, leadMarked: !!marks.leadMarked, consentMarked: marks.consentMarked ?? 0, repostNoted: marks.repostNoted ?? 0 },
        })
        counts.fetched++
      }
      counts.listed = entries.length
      const n = lane === 'trust' ? perMonth : outsidePerMonth
      const slice = {
        format: LANE_FORMAT, lane, month, window: month, rule: yearRules[lane](R.meta, month, n),
        rankWindow: { label: R.meta.label ?? null, start: iso(monthStart(month)), end: iso(monthEnd(month)), month },
        ...(lane === 'outside' && R.outsideThreads == null ? { note: 'trust rank was run without --members, so there is no outside ranking to list' } : {}),
        counts, entries, elsewhere,
      }
      slice.skeletons = laneSkeletonIds(slice)
      lanesOut[`${month}.${lane}`] = slice
    }
  }

  // The skeletons' index and by-post map, in the scraper's formats.
  for (const month of months) {
    const { sk } = analysis.get(month)
    for (const r of sk?.index.skeletons ?? []) {
      const f = files.get(r.id)
      if (!f || f.month !== month) continue
      indexRows.push({ ...r, rank: null, month, lanes: f.lanes.map((l) => l.lane), outsideCluster: f.outsideCluster, outsideDigest: true, file: `skeletons/${r.id}.json` })
    }
  }
  const index = {
    format: INDEX_FORMAT, window: { label: months.length ? `${months[0]}_${months.at(-1)}` : null, start: months.length ? iso(monthStart(months[0])) : null, end: months.length ? iso(monthEnd(months.at(-1))) : null },
    note: 'skeletons fetched for a look back over the year from trust rank --all-months, analysed month by month apart from any digest (packages/trust/README.md, "The year look back")',
    counts: { written: indexRows.length, excluded: indexRows.filter((r) => r.excluded).length, posts: indexRows.reduce((k, r) => k + (r.excluded ? 0 : r.posts), 0), postsMarked: indexRows.reduce((k, r) => k + r.postsMarked, 0), outsideCluster: indexRows.filter((r) => r.outsideCluster).length },
    lanes: Object.keys(lanesOut).map((k) => `lanes/${k}.json`),
    skeletons: indexRows,
  }
  const byPost = {}
  for (const [id, f] of [...files].sort((a, b) => (a[0] < b[0] ? -1 : 1))) for (const p of f.posts) byPost[p.uri] = id

  // The last line of defence, as a scrape's: nothing written may name an excluded account.
  const scrubbed = consent.scrub([...files.values()]) + consent.scrub(lanesOut) + consent.scrub(index) + consent.scrub(byPost)
  if (scrubbed) warnings.push(`consent: ${scrubbed} strings still named an excluded account and were redacted at the end; a rule missed them, so report it`)

  // Render, then the table of contents from the bytes actually written.
  const skelText = new Map([...files].map(([id, f]) => [id, stringifySkeleton(f)]))
  const laneFiles = []
  const toc = []
  // Which months' trust rests on a shortened window (the log starts after their trust window does).
  const tw = R.meta.trustWindow ?? null
  const shortDays = new Map((tw?.shortened ?? []).map((x) => [x.month, x.days]))
  for (const month of months) {
    const row = { month, window: { start: iso(monthStart(month)), end: iso(monthEnd(month)) }, trustWindowDays: shortDays.get(month) ?? tw?.windowDays ?? null, trustWindowShortened: tw ? shortDays.has(month) : null, lanes: {}, refused: Object.fromEntries(REASONS.map((k) => [k, 0])), elsewhere: 0, mdBytes: 0, skeletons: 0, skeletonBytes: 0 }
    const ids = new Set()
    for (const lane of TRUST_LANES) {
      const slice = lanesOut[`${month}.${lane}`]
      const md = renderYearLane(slice)
      laneFiles.push([`${month}.${lane}.json`, JSON.stringify(slice, null, 1) + '\n'], [`${month}.${lane}.md`, md])
      row.lanes[lane] = { considered: slice.counts.considered, listed: slice.counts.listed }
      row.elsewhere += slice.counts.elsewhere
      for (const k of REASONS) row.refused[k] += slice.counts.refused[k]
      row.mdBytes += bytes(md)
      for (const id of slice.skeletons) ids.add(id)
    }
    row.skeletons = ids.size
    row.skeletonBytes = [...ids].reduce((k, id) => k + bytes(skelText.get(id) ?? ''), 0)
    row.tokensEstimate = tokensEstimate(row.mdBytes + row.skeletonBytes)
    toc.push(row)
  }
  const year = {
    format: YEAR_FORMAT, rank: { label: R.meta.label ?? null, start: R.meta.window?.start ?? null, end: R.meta.window?.end ?? null },
    limits: { perMonth, outsidePerMonth, maxRequests }, cluster: clusterNote,
    trustWindow: tw ? { windowDays: tw.windowDays, logStarts: tw.logStarts ?? null, shortened: (tw.shortened ?? []).filter((x) => monthSet.has(x.month)) } : null,
    consent: { optOutListed: config.optOut.accounts.length, askedTheShow: asked.handles.length, aboutShowFilesRead: asked.read, namesFromFolders: namesFrom.length },
    note: 'tokens are an estimate: bytes / 4, for each month\'s two lane .md files and the skeletons they point at; read by the pipeline\'s year window (npm run produce -- --year <year>), not by the weekly run',
    months: toc,
    totals: {
      listed: toc.reduce((k, r) => k + r.lanes.trust.listed + r.lanes.outside.listed, 0),
      skeletons: files.size,
      mdBytes: toc.reduce((k, r) => k + r.mdBytes, 0),
      skeletonBytes: [...skelText.values()].reduce((k, t) => k + bytes(t), 0),
      refused: Object.fromEntries(REASONS.map((k) => [k, toc.reduce((n, r) => n + r.refused[k], 0)])),
    },
  }
  year.totals.tokensEstimate = tokensEstimate(year.totals.mdBytes + year.totals.skeletonBytes)
  laneFiles.push(['year.json', JSON.stringify(year, null, 1) + '\n'], ['year.md', renderYearToc(year)])

  mkdirSync(out, { recursive: true })
  await writeOutputs(out, {}, {
    skeletons: [
      ['index.json', stringifyIndex(index)],
      ['by-post.json', JSON.stringify(byPost) + '\n'],
      ...[...skelText].sort((a, b) => (a[0] < b[0] ? -1 : 1)).map(([id, t]) => [`${id}.json`, t]),
    ],
    lanes: laneFiles,
  })
  return { dryRun: false, out, plan, lanes: lanesOut, index, year, warnings, requests: client.stats.requests, cacheHits: client.stats.cacheHits, budgetExhausted: client.budgetHit || homes.some((c) => c.refused === 'budget') }
}

/** One month's lane as short Markdown: the rule, one line per entry, the notes, and what was not listed. */
export function renderYearLane(slice) {
  const out = [`# Lane: ${slice.lane} (${slice.month})`, '', slice.rule, '']
  if (slice.note) out.push(`(${slice.note}.)`, '')
  for (const e of slice.entries) out.push(`${e.rank}. \`${e.id}\` ${e.line} (${e.file})`)
  if (!slice.entries.length) out.push('Nothing listed this month.')
  if (slice.elsewhere.length) {
    out.push('', 'Also ranked this month, listed in the month where it ranked highest:')
    for (const x of slice.elsewhere) out.push(`- thread ${x.monthRank} of ${slice.month}: \`${x.id}\`, listed in ${x.listedIn} (${x.lane})`)
  }
  const c = slice.counts
  out.push('', `Considered ${c.considered}: ${c.listed} listed (each fetched and analysed apart), ${c.elsewhere} ranked higher in another month. Not listed: ${refusalText(c.refused)}.`)
  return out.join('\n') + '\n'
}

const kb = (b) => (b >= 10_240 ? `${(b / 1024).toFixed(0)} KB` : `${b} B`)
const n = (x) => Number(x).toLocaleString('en-GB')
const reasons = (r) => Object.entries(r).filter(([, v]) => v).map(([k, v]) => `${k} ${v}`).join(', ') || 'none'

/** year.md's sentence on the months whose trust rests on fewer days than the trust window. */
export function trustWindowText(tw) {
  if (!tw) return 'Trust windows: this rank does not say which months have a shortened trust window (it was made before trust rank recorded it); run trust rank --all-months again to know.'
  const days = (d) => String(Math.round(Number(d) * 10) / 10)
  if (!tw.shortened?.length) return `Trust windows: every month's trust rests on the full ${days(tw.windowDays)} days of interactions before the month's end.`
  const list = tw.shortened.map((x) => `${x.month} (${days(x.days)} of ${days(tw.windowDays)} days)`).join(', ')
  return `Trust windows: a month's trust counts the interactions in the ${days(tw.windowDays)} days before the month's end, and the trust log starts on ${String(tw.logStarts ?? '?').slice(0, 10)}, so ${tw.shortened.length === 1 ? 'one month rests' : `${tw.shortened.length} months rest`} on a shortened window: ${list}. Their rankings rest on fewer interactions and are thinner; fetch with an earlier --since for a full window.`
}

/** lanes/year.md: per month, what each lane holds, what was refused, and what it costs to read. */
export function renderYearToc(y) {
  const out = [
    `# The year look back: ${y.months[0]?.month ?? '?'} to ${y.months.at(-1)?.month ?? '?'}`,
    '',
    'A table of contents for researchers: one trust lane and one outside lane per month, from trust rank --all-months alone, with no digest. Read the month\'s .md files; each opens with its rule. Tokens are an estimate (bytes / 4) of each month\'s two .md files plus the skeletons they point at. These lanes are the year-end episode\'s research (the owner\'s ruling, 7 December 2026): npm run produce -- --year <year> gives each month to one researcher, who reads that month\'s two pages first and opens only the skeletons it cards. The weekly run does not read them.',
    '',
    trustWindowText(y.trustWindow),
    '',
    `The cluster: ${y.cluster}. Consent: the opt-out list (${plural(y.consent.optOutListed, 'entry').replace(/entrys$/, 'entries')}), ${plural(y.consent.askedTheShow, 'request')} to the show from ${plural(y.consent.aboutShowFilesRead, 'weekly about-show file')}, and the names in the fetched threads${y.consent.namesFromFolders ? ` and in ${plural(y.consent.namesFromFolders, 'scrape cache')}` : ''} (packages/trust/README.md, "The year look back", on how this is weaker than a weekly scrape).`,
    '',
    '| month | window | trust (listed of considered) | outside (listed of considered) | ranked higher elsewhere | not listed, by reason | bytes | tokens (estimate) | files |',
    '|---|---|---|---|---|---|---|---|---|',
  ]
  for (const r of y.months) {
    out.push(`| ${r.month} | ${r.window.start.slice(0, 10)} to ${r.window.end.slice(0, 10)} | ${r.lanes.trust.listed} of ${r.lanes.trust.considered} | ${r.lanes.outside.listed} of ${r.lanes.outside.considered} | ${r.elsewhere} | ${reasons(r.refused)} | ${kb(r.mdBytes + r.skeletonBytes)} | ~${n(r.tokensEstimate)} | [trust](${r.month}.trust.md), [outside](${r.month}.outside.md) |`)
  }
  const t = y.totals
  out.push(`| all | ${y.months[0]?.window.start.slice(0, 10) ?? '?'} to ${y.months.at(-1)?.window.end.slice(0, 10) ?? '?'} | ${t.listed} listed in all | | | ${reasons(t.refused)} | ${kb(t.mdBytes + t.skeletonBytes)} | ~${n(t.tokensEstimate)} | ${plural(t.skeletons, 'skeleton')} |`)
  return out.join('\n') + '\n'
}
