// The hand-off from `trust rank` to the researchers: two lanes in the scraper's lane shape
// (packages/trust/README.md, "Trust lanes"). Node builtins only.
//
// `lanes/trust.json` takes the top threads of the trust ranking (threads.tsv) and
// `lanes/outside.json` the top threads rooted outside the cluster (outside-threads.tsv). A thread
// the digest already holds points at its skeleton. Any other is fetched through the scraper's own
// client (its host, User-Agent, pacing, request budget and the response cache under the digest
// folder's .cache) and built into a skeleton exactly as the tagged lane builds an outside-cluster
// target: the scraper's Consent, analyze() and buildSkeletons(), every mark and consent rule
// applied by its code, the profiles of everyone in the thread read fresh. This file composes the
// scraper's functions; it decides no consent, topic or tone rule of its own.
//
// Nothing in the digest folder changes: the new skeletons, their index and their by-post map go
// to <out>/trust/, and the lanes to <out>/lanes/trust.* and outside.*, new files beside the
// scraper's lanes. Who replied to, quoted, reposted or liked anything is never written: the rank
// files hold only counts, and only counts are copied.

import { readFileSync, existsSync, readdirSync, statSync, writeFileSync, renameSync, mkdirSync } from 'node:fs'
import { join, relative, resolve } from 'node:path'
import { loadConfig } from '../../scraper/src/config.js'
import { Consent } from '../../scraper/src/consent.js'
import { XrpcClient, DEFAULT_USER_AGENT, BudgetExhausted, buildUrl } from '../../scraper/src/http.js'
import * as api from '../../scraper/src/api.js'
import { PostStore, slimProfile, privateProfile } from '../../scraper/src/collect.js'
import { analyze } from '../../scraper/src/digest.js'
import { buildSkeletons, stringifySkeleton, stringifyIndex, laneSkeletonIds, LANE_FORMAT, INDEX_FORMAT } from '../../scraper/src/skeletons.js'
import { showDids, findTags, tagSets } from '../../scraper/src/tagged.js'
import { showMatcher } from '../../scraper/src/show.js'
import { buildPrivate } from '../../scraper/src/bios.js'
import { loadLedger, featuredLookup } from '../../scraper/src/ledger.js'
import { readShowDid, writeOutputs, REPO_ROOT } from '../../scraper/src/run.js'
import { didOfUri } from '../../scraper/src/normalize.js'
import { readTsv } from './compare.mjs'

export class LanesError extends Error {}

export const TRUST_LANES = ['trust', 'outside']

const readJson = (p) => JSON.parse(readFileSync(p, 'utf8'))
const num = (v) => (v == null || v === '' || v === '-' ? null : Number(v))
const clip = (s, n) => {
  const t = String(s ?? '').replace(/\s+/g, ' ').trim()
  return t.length > n ? t.slice(0, n).replace(/\s+\S*$/, '') + ' …' : t
}
const sig = (x) => (x == null ? '?' : Number(x).toPrecision(3))
const plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`

/** The digest folder and the rank folder, read and checked. */
export function loadInputs({ digestDir, rankDir }) {
  const need = (p, what) => { if (!existsSync(p)) throw new LanesError(`${p}: not found (${what})`) }
  need(join(digestDir, 'digest.json'), 'run npm run scrape for the window first')
  need(join(digestDir, 'skeletons', 'index.json'), 'a scrape folder with skeletons/')
  need(join(rankDir, 'rank.json'), 'run trust rank first')
  need(join(rankDir, 'threads.tsv'), 'run trust rank first')
  const digest = readJson(join(digestDir, 'digest.json'))
  if (!String(digest.format ?? '').startsWith('late-cluster-digest/')) throw new LanesError(`${digestDir}/digest.json: not a digest`)
  const meta = readJson(join(rankDir, 'rank.json'))
  if (meta.format !== 'late-cluster-trust-rank/1') throw new LanesError(`${rankDir}/rank.json: not a trust rank`)
  const opt = (f) => (existsSync(join(rankDir, f)) ? readTsv(join(rankDir, f)) : null)
  const m = join(digestDir, 'membership.json')
  const membership = existsSync(m) ? readJson(m) : null
  const about = join(digestDir, 'reviewers', 'about-show.json')
  const index = readJson(join(digestDir, 'skeletons', 'index.json'))
  const bp = join(digestDir, 'skeletons', 'by-post.json')
  return {
    digestDir, rankDir, digest, meta, membership, index,
    byPost: existsSync(bp) ? readJson(bp) : {},
    aboutShow: existsSync(about) ? readJson(about) : null,
    threads: readTsv(join(rankDir, 'threads.tsv')),
    posts: opt('posts.tsv') ?? [],
    outsideThreads: opt('outside-threads.tsv'),
    outsidePosts: opt('outside.tsv') ?? [],
  }
}

/** The cluster: membership.json's members and seeds, else the digest's members. */
export function clusterDids(I) {
  const list = I.membership ? [...(I.membership.members ?? []), ...(I.membership.seeds ?? [])] : (I.digest.members ?? [])
  return new Set(list.map((x) => (typeof x === 'string' ? x : x?.did)).filter((d) => typeof d === 'string' && d.startsWith('did:')))
}

/**
 * The scraper's consent filter, as a scrape builds it, plus what this digest learned: the handles
 * of anyone who asked the show to be left out (reviewers/about-show.json), and every DID, handle
 * and display name in the digest's response cache (its private input), so an excluded account is
 * matched by every name the scrape saw for it.
 */
export function consentFor(config, I, { cacheDir } = {}) {
  const asked = (I.aboutShow?.optOutRequests ?? []).map((r) => r.handle).filter(Boolean)
  const consent = new Consent({ optOut: [...config.optOut.accounts, ...asked], blockedLabels: config.scoring.blockedLabels, selfDeclaredPatterns: config.safety.selfDeclaredOptOut.patterns, indirectPatterns: config.safety.selfDeclaredOptOut.indirectPatterns ?? [], reviewPatterns: config.safety.bioReview?.patterns ?? [], naming: config.safety.excludedMentions })
  let read = 0
  if (cacheDir && existsSync(cacheDir)) {
    const walk = (v, depth) => {
      if (!v || typeof v !== 'object' || depth > 40) return
      if (Array.isArray(v)) { for (const x of v) walk(x, depth + 1); return }
      if (typeof v.did === 'string' && typeof v.handle === 'string') consent.check({ did: v.did, handle: v.handle, displayName: v.displayName, labels: v.labels })
      for (const k of Object.keys(v)) walk(v[k], depth + 1)
    }
    for (const f of readdirSync(cacheDir).filter((x) => x.endsWith('.json')).sort()) {
      try { walk(readJson(join(cacheDir, f)).body, 0); read++ } catch { /* a damaged cache file teaches nothing */ }
    }
  }
  return { consent, cacheFilesRead: read, askedTheShow: asked.length }
}

/** A lane's candidates: the top rows of a rank file, with the posts of each thread the rank listed. */
function candidates(lane, rows, n, postRows) {
  const byRoot = new Map()
  for (const p of postRows) {
    const root = p.thread_root && p.thread_root !== '-' ? p.thread_root : p.uri
    if (!byRoot.has(root)) byRoot.set(root, [])
    byRoot.get(root).push(p.uri)
  }
  return (rows ?? []).slice(0, n).map((r) => ({
    lane, threadRank: Number(r.rank), root: r.root, author: r.author ?? didOfUri(r.root),
    score: Number(r.score), actors: lane === 'outside' ? num(r.memberActors) : num(r.actors), memberActors: num(r.memberActors),
    hops: num(r.authorHops), posts: [r.root, ...(byRoot.get(r.root) ?? []).filter((u) => u !== r.root)],
    refused: null, id: null, inDigest: false,
  }))
}

/** One sentence on the featured rule, when trust rank ran with it: the factors in force. */
const featuredNote = (I) => featuredRule(I.meta.featured, { when: 'in this window' })

const RULES = {
  trust: (I, n) => `The threads the trust ranking puts first for this window (the top ${n} of threads.tsv from trust rank, ${I.meta.window?.start?.slice(0, 10)} to ${I.meta.window?.end?.slice(0, 10)}). What trust is: an EigenTrust score, a personalised PageRank from the show's seed accounts over who follows, replies to, quotes, reposts and likes whom, read from public repos; an account is trusted when accounts the seeds trust interact with it. A thread's score is the sum, over the distinct accounts that replied to, quoted, reposted or liked a post in it inside the window, of that account's trust times the action's weight, each account counted once at its strongest action. Each entry gives that score, how many accounts acted and how many of them are the cluster's (counts only: who acted is never listed), how far the author is from the seeds by known follows, and whether the digest already holds the thread and at what story rank. A thread the digest does not hold was fetched and analysed apart from it, so it changes no other story, score or rank. Trust orders where to look and decides nothing else: every consent, topic and tone rule still applies to every post, and threads those rules refuse, or that are about the show, are counted and not listed.${featuredNote(I)}`,
  outside: (I, n) => `Threads by accounts outside the cluster that the cluster appreciated (the top ${n} of outside-threads.tsv from trust rank --members, ${I.meta.window?.start?.slice(0, 10)} to ${I.meta.window?.end?.slice(0, 10)}). Outside means the thread's author is not a member of this window's cluster, not a seed, not the show and not excluded. The score counts only what members and seeds did: each such account that replied to, quoted, reposted or liked a post in the thread, once at its strongest action, times its trust (an EigenTrust score from the show's seed accounts: an account is trusted when accounts the seeds trust interact with it). At least ${I.meta.outside?.limits?.minMemberActors ?? 3} cluster accounts had to act, so one fan cannot carry a thread, and at most ${I.meta.outside?.limits?.maxPerAuthor ?? 2} threads per author were kept. Hops are follow hops from the seeds through the follows the trust crawl has read; the true distance can be shorter, and "no known path" means only that. These authors are not members and did not ask to be looked at: treat each as the tagged lane treats a target outside the cluster. Every consent, topic and tone rule applies to their posts as to anyone's, their threads were fetched and analysed apart from the digest, and the cluster's appreciation is a reason to look, never a promise of a place. Who acted is never listed, only how many.${featuredNote(I)}`,
}

/**
 * Build the two lanes. With `dryRun`, nothing is fetched or written: the plan is returned.
 * @param {object} a
 * @param {string} a.digestDir @param {string} a.rankDir @param {string} [a.out] default digestDir
 * @param {number} [a.top] @param {number} [a.outsideTop] @param {number} [a.maxRequests]
 * @param {Function} [a.fetchImpl] for tests @param {object} [a.config] the scraper's config (default: loaded)
 * @param {string|null} [a.ledgerDir] default docs/ledger @param {object} [a.env]
 */
export async function buildLanes({ digestDir, rankDir, out, top = 40, outsideTop = 40, maxRequests, dryRun = false, fetchImpl, sleep, config, ledgerDir, env = process.env, log = () => {} }) {
  digestDir = resolve(digestDir)
  out = resolve(out ?? digestDir)
  const I = loadInputs({ digestDir, rankDir: resolve(rankDir) })
  config = structuredClone(config ?? loadConfig())
  config.cluster.showAccount = { ...(config.cluster.showAccount ?? {}), did: config.cluster.showAccount?.did ?? readShowDid() }
  const showSet = showDids(config, [readShowDid()].filter(Boolean))
  config.show.accountDids = [...showSet]
  const memberDids = clusterDids(I)
  const cacheDir = join(digestDir, '.cache', 'http')
  const { consent, cacheFilesRead, askedTheShow } = consentFor(config, I, { cacheDir })
  const window = { label: I.digest.window.label, kind: I.digest.window.kind ?? 'range', start: Date.parse(I.digest.window.start), end: Date.parse(I.digest.window.end) }
  const indexRows = new Map((I.index.skeletons ?? []).map((r) => [r.id, r]))

  const lanes = {
    trust: candidates('trust', I.threads, top, I.posts),
    outside: candidates('outside', I.outsideThreads, outsideTop, I.outsidePosts),
  }
  const all = [...lanes.trust, ...lanes.outside]

  // Before any request: the show's own threads, excluded authors, and what the digest holds.
  for (const c of all) {
    if (showSet.has(c.author)) c.refused = 'aboutShow'
    else if (consent.excludedDid(c.author)) c.refused = 'excluded'
    if (c.refused) continue
    const hit = c.posts.map((u) => I.byPost[u]).find(Boolean)
    if (hit) {
      c.id = hit
      c.inDigest = true
      if (indexRows.get(hit)?.excluded) c.refused = 'consent'
    }
  }
  // Both lanes' best first, taken in turn, so a tight budget cuts the bottom of each.
  const turns = []
  for (let i = 0; i < Math.max(lanes.trust.length, lanes.outside.length); i++) turns.push(lanes.trust[i], lanes.outside[i])
  const toFetch = [...new Set(turns.filter((c) => c && !c.refused && !c.inDigest).map((c) => c.root))]
  const cc = config.client
  const depth = config.lanes?.tagged?.threadDepth ?? 6
  const client = new XrpcClient({
    host: cc.host, userAgent: env.SCRAPER_USER_AGENT || cc.userAgent || DEFAULT_USER_AGENT,
    concurrency: cc.concurrency, minIntervalMs: cc.minIntervalMs, maxRequests: maxRequests ?? cc.maxRequests,
    maxRetries: cc.maxRetries, backoffBaseMs: cc.backoffBaseMs, timeoutMs: cc.timeoutMs, cacheDir, log,
    ...(fetchImpl ? { fetchImpl } : {}), ...(sleep ? { sleep } : {}),
  })
  const threadUrl = (root) => buildUrl(client.host, 'app.bsky.feed.getPostThread', { uri: root, depth, parentHeight: 0 })
  const digestRootAuthors = [...new Set(all.filter((c) => !c.refused && c.inDigest).map((c) => c.author))].sort()

  if (dryRun) {
    let cached = 0
    for (const r of toFetch) if (await client.readCache(threadUrl(r))) cached++
    const count = (lane) => ({ considered: lanes[lane].length, inDigest: lanes[lane].filter((c) => c.inDigest && !c.refused).length, toFetch: lanes[lane].filter((c) => !c.refused && !c.inDigest).length, refusedBeforeFetching: lanes[lane].filter((c) => c.refused).length })
    return {
      dryRun: true,
      lanes: { trust: count('trust'), outside: count('outside') },
      outsideRanked: I.outsideThreads != null,
      threadsToFetch: toFetch.length, threadsCached: cached,
      threadRequests: toFetch.length - cached,
      digestProfileRequests: Math.ceil(digestRootAuthors.length / 25),
      note: 'then one profile request per 25 authors and mentioned accounts found in the fetched threads (always fresh, never from the cache), known only once the threads are read',
      budget: client.maxRequests, cacheFilesRead,
    }
  }

  // Fetch, through the scraper's client and PostStore, as the tagged lane does.
  const store = new PostStore(consent)
  const warnings = []
  const fetched = new Map()
  // Requests kept back for the profile checks, one per 25 accounts: the roots' authors already in
  // the digest, and about four new accounts a thread.
  const reserve = Math.ceil((digestRootAuthors.length + 4 * toFetch.length) / 25)
  for (const root of toFetch) {
    if (client.remaining() <= reserve && !(await client.readCache(threadUrl(root)))) { fetched.set(root, 'budget'); continue }
    try {
      const t = await api.getPostThread(client, root, { depth })
      if (t?.post) { store.addThread(t); fetched.set(root, 'ok') } else fetched.set(root, 'notFound')
    } catch (err) {
      fetched.set(root, err instanceof BudgetExhausted ? 'budget' : 'notFound')
      if (!(err instanceof BudgetExhausted)) warnings.push(`thread: ${err.message}`)
    }
  }
  // Everyone who can appear, read fresh: the profile is where an account says no, and must be current.
  const appearing = new Set(digestRootAuthors)
  for (const p of store.posts.values()) { appearing.add(p.authorDid); for (const m of p._mentions ?? []) appearing.add(m.did) }
  const profiles = new Map()
  const bios = new Map()
  const todo = [...appearing].filter((d) => d && !consent.excludedDid(d)).sort()
  for (const p of await api.getProfiles(client, todo, { fresh: true, onError: (e) => warnings.push(`profiles: a batch failed (${e instanceof BudgetExhausted ? 'request budget exhausted' : e.message})`) })) {
    consent.checkProfile(p)
    profiles.set(p.did, slimProfile(p))
    bios.set(p.did, privateProfile(p))
  }

  // Analysed apart from the digest, exactly as run.js analyses a tagged outside thread.
  const featured = featuredLookup(loadLedger(ledgerDir === undefined ? join(REPO_ROOT, 'docs', 'ledger') : ledgerDir, { repoRoot: REPO_ROOT }), window.end)
  const { dOut, sk, aboutShowUris } = analyseApart({
    posts: [...store.posts.values()], store, window, span: [Date.parse(I.meta.window?.start), Date.parse(I.meta.window?.end)],
    skWindow: I.digest.window, memberDids, consent, config, profiles, bios, featured, showSet,
  })

  // Each fetched thread to its skeleton, or the reason it is not listed.
  for (const c of all) {
    if (c.refused) continue
    if (c.inDigest) { if (consent.excludedDid(c.author)) c.refused = 'excluded'; continue }
    const f = fetched.get(c.root)
    if (f !== 'ok') { c.refused = f ?? 'notFound'; continue }
    if (consent.excludedDid(c.author)) { c.refused = 'excluded'; continue }
    const v = verdictFor(c, { dOut, sk, aboutShowUris, profiles })
    if (v.refused) { c.refused = v.refused; continue }
    if (indexRows.has(v.id)) { c.inDigest = true }
    c.id = v.id
  }

  // The new skeletons: only those an entry points at, each with its lane hints.
  const newFiles = new Map()
  const lanesOut = {}
  for (const lane of TRUST_LANES) {
    const seen = new Set()
    const counts = { considered: lanes[lane].length, listed: 0, inDigest: 0, fetched: 0, refused: { excluded: 0, consent: 0, aboutShow: 0, notFound: 0, budget: 0, sameStory: 0 } }
    const entries = []
    for (const c of lanes[lane]) {
      if (!c.refused && seen.has(c.id)) c.refused = 'sameStory'
      if (c.refused) { counts.refused[c.refused]++; continue }
      seen.add(c.id)
      const fromDigest = c.inDigest
      const file = fromDigest ? join(digestDir, indexRows.get(c.id)?.file ?? join('skeletons', `${c.id}.json`)) : join(out, 'trust', `${c.id}.json`)
      const skel = fromDigest ? (existsSync(file) ? readJson(file) : null) : sk.files.get(c.id)
      if (!fromDigest) {
        // Outside the cluster when the thread's author is not a member; a story two lanes share
        // is outside only if it is for both.
        const first = !newFiles.has(c.id)
        newFiles.set(c.id, skel)
        skel.rank = null
        skel.outsideCluster = (first || skel.outsideCluster) && !memberDids.has(c.author)
        skel.outsideDigest = true
        skel.note = 'fetched only because the trust ranking listed it; analysed apart from the digest, so it changes no story, score or rank there; in no lane but trust and outside'
        const why = lane === 'trust'
          ? `thread ${c.threadRank} of the trust ranking (score ${sig(c.score)}, ${plural(c.actors ?? 0, 'account')} acted${c.memberActors != null ? `, ${c.memberActors} of the cluster` : ''})`
          : `thread ${c.threadRank} by an account outside the cluster, appreciated by ${plural(c.memberActors ?? 0, 'cluster account')} (score ${sig(c.score)})`
        if (!skel.lanes.some((l) => l.lane === lane)) skel.lanes.push({ lane, why })
      }
      const posts = [...(skel?.context ?? []), ...(skel?.posts ?? [])]
      const rp = posts.find((p) => p.uri === c.root) ?? skel?.posts?.[0] ?? null
      const a = rp?.author ?? {}
      const storyRank = fromDigest ? indexRows.get(c.id)?.rank ?? null : null
      const marks = skel?.marks ?? {}
      const what = marks.leadMarked ? `(lead post marked: ${Object.keys(marks.topics ?? {}).join(', ')})` : clip(skel?.headline || rp?.text || '(no text)', config.lanes?.lineChars ?? 90)
      const hops = c.hops == null ? 'no known follow path from the seeds' : `${plural(c.hops, 'follow hop')} from the seeds`
      const who = lane === 'trust'
        ? `trust ${sig(c.score)} from ${plural(c.actors ?? 0, 'account')}${c.memberActors != null ? ` (${c.memberActors} of the cluster)` : ''}`
        : `trust ${sig(c.score)} from ${plural(c.memberActors ?? 0, 'cluster account')}`
      const where = fromDigest ? (storyRank != null ? `in the digest at story rank ${storyRank}` : 'in the digest, outside its ranking') : 'fetched apart from the digest'
      const line = `${what} — ${who}; ${hops}; ${where}${a.small ? '; a small account' : ''}${a.member ? '' : '; not by a member'}; ${plural(skel?.stats?.posts ?? 0, 'post')}, reach ${skel?.reach?.score ?? '?'}${marks.postsMarked ? `, ${marks.postsMarked} posts marked` : ''}${marks.repostNoted ? `, ${marks.repostNoted} with a repost note` : ''}`
      entries.push({
        rank: entries.length + 1, id: c.id, line, score: c.score,
        file: relative(out, file),
        trustScore: c.score, threadRank: c.threadRank, actors: c.actors, memberActors: c.memberActors, authorHops: c.hops,
        inDigest: fromDigest, storyRank,
        outsideCluster: !memberDids.has(c.author),
        root: rp ? { uri: rp.uri, url: rp.url ?? null, did: a.did ?? c.author, handle: rp.handle ?? null, member: !!a.member, small: !!a.small, followers: a.followers ?? null, ...(rp.redacted ? { redacted: true } : {}) } : { uri: c.root, did: c.author },
        marks: { postsMarked: marks.postsMarked ?? 0, leadMarked: !!marks.leadMarked, consentMarked: marks.consentMarked ?? 0, repostNoted: marks.repostNoted ?? 0 },
      })
      if (fromDigest) counts.inDigest++
      else counts.fetched++
    }
    counts.listed = entries.length
    const n = lane === 'trust' ? top : outsideTop
    const slice = {
      format: LANE_FORMAT, lane, window: I.digest.window.label, rule: RULES[lane](I, n),
      rankWindow: { label: I.meta.label ?? null, start: I.meta.window?.start ?? null, end: I.meta.window?.end ?? null },
      ...(lane === 'outside' && I.outsideThreads == null ? { note: 'trust rank was run without --members, so there is no outside ranking to list' } : {}),
      counts, entries,
    }
    slice.skeletons = laneSkeletonIds(slice)
    lanesOut[lane] = slice
  }
  // The index of the new skeletons, in the scraper's index shape, and the digest's skeletons the
  // lanes point at (their files are left as they are; the hint is recorded here).
  const rows = (sk?.index.skeletons ?? []).filter((r) => newFiles.has(r.id)).map((r) => {
    const f = newFiles.get(r.id)
    return { ...r, rank: null, lanes: f.lanes.map((l) => l.lane), outsideCluster: f.outsideCluster, outsideDigest: true, file: `trust/${r.id}.json` }
  })
  const laneHints = {}
  for (const lane of TRUST_LANES) for (const e of lanesOut[lane].entries) if (e.inDigest) (laneHints[e.id] ??= []).push(lane)
  const index = {
    format: INDEX_FORMAT, window: { label: I.digest.window.label, start: I.digest.window.start, end: I.digest.window.end },
    note: 'skeletons fetched for the trust and outside lanes, apart from the digest (packages/trust/README.md, "Trust lanes"); the digest\'s own skeletons/ is unchanged',
    counts: { written: rows.length, excluded: rows.filter((r) => r.excluded).length, posts: rows.reduce((n, r) => n + (r.excluded ? 0 : r.posts), 0), postsMarked: rows.reduce((n, r) => n + r.postsMarked, 0), outsideCluster: rows.filter((r) => r.outsideCluster).length, byLane: Object.fromEntries(TRUST_LANES.map((l) => [l, lanesOut[l].entries.length])) },
    lanes: TRUST_LANES.map((l) => `lanes/${l}.json`),
    laneHints,
    skeletons: rows,
  }
  const byPost = {}
  for (const [id, f] of newFiles) for (const p of f.posts) byPost[p.uri] = id

  // The last line of defence, as a scrape's: nothing written may name an excluded account.
  const scrubbed = consent.scrub([...newFiles.values()]) + consent.scrub(lanesOut) + consent.scrub(index) + consent.scrub(byPost)
  if (scrubbed) warnings.push(`consent: ${scrubbed} strings still named an excluded account and were redacted at the end; a rule missed them, so report it`)

  await writeOutputs(out, {}, {
    trust: [
      ['index.json', stringifyIndex(index)],
      ['by-post.json', JSON.stringify(byPost) + '\n'],
      ...[...newFiles].map(([id, f]) => [`${id}.json`, stringifySkeleton(f)]),
    ],
  })
  mkdirSync(join(out, 'lanes'), { recursive: true })
  for (const lane of TRUST_LANES) {
    for (const [name, text] of [[`${lane}.json`, JSON.stringify(lanesOut[lane], null, 1) + '\n'], [`${lane}.md`, renderTrustLane(lanesOut[lane])]]) {
      const p = join(out, 'lanes', name)
      writeFileSync(p + '.tmp', text)
      renameSync(p + '.tmp', p)
    }
  }
  return { dryRun: false, out, lanes: lanesOut, index, warnings, requests: client.stats.requests, cacheHits: client.stats.cacheHits, budgetExhausted: client.budgetHit || all.some((c) => c.refused === 'budget'), cacheFilesRead, askedTheShow }
}

/**
 * Fetched threads analysed apart from any digest, exactly as run.js analyses a tagged thread
 * outside the cluster: findTags, analyze() with the scraper's config, buildPrivate and
 * buildSkeletons(..., outside: true), story ids made `x-`. `span` widens the analysis window to
 * the rank's window; the posts' own times widen it further, as run.js does.
 */
export function analyseApart({ posts, store, window, span = [], skWindow, memberDids, consent, config, profiles, bios, featured, showSet }) {
  if (!posts.length) return { dOut: null, sk: null, aboutShowUris: new Set() }
  const times = posts.map((p) => Date.parse(p.time)).filter(Number.isFinite)
  const [s0, s1] = span
  const outWindow = { ...window, start: Math.min(window.start, Number.isFinite(s0) ? s0 : Infinity, ...times), end: Math.max(window.end, Number.isFinite(s1) ? s1 : 0, ...times.map((t) => t + 1)) }
  const tags = findTags(posts, { lookup: (u) => store.posts.get(u) ?? null, dids: showSet, matcher: showMatcher(config.show), cfg: config.lanes?.tagged ?? {}, window: outWindow })
  const dOut = analyze({
    posts, memberDids, members: [], reposts: new Map(), window: outWindow, baselineStart: outWindow.start, baselineWeeks: 0, priorPosts: [], consent, scoring: config.scoring, profiles,
    featured, safety: config.safety, show: { ...config.show, performableThreads: { ...(config.show.performableThreads ?? {}), count: 0 } }, games: {}, tagged: tagSets(tags),
  })
  for (const st of dOut.stories) st.id = 'x-' + st.id.replace(/^s-/, '')
  const priv = buildPrivate({ bios, consent, members: [], authors: dOut.authors, memberDids })
  const sk = buildSkeletons({ d: dOut, window: skWindow, profiles, bios, memberDids, bioReview: new Set(priv.review.keys()), featured, config, outside: true })
  return { dOut, sk, aboutShowUris: new Set(dOut.reviewers.aboutShow.posts.map((p) => p.uri)) }
}

/**
 * A fetched thread's skeleton, or why it is not listed: about the show (its own thread, a post
 * about it or addressed to it), consent (the root withheld or dropped, or its story left out), or
 * budget (its author's fresh profile was not read). The thread must have been fetched and its
 * author not excluded; the caller checks both first.
 */
export function verdictFor(c, { dOut, sk, aboutShowUris, profiles }) {
  if (!dOut) return { refused: 'consent' }
  const rootPost = dOut.postsByUri.get(c.root) ?? dOut.context.get(c.root)
  if (dOut.addressedByUri.has(c.root) || aboutShowUris.has(c.root) || rootPost?.aboutShow) return { refused: 'aboutShow' }
  if (!rootPost) return { refused: 'consent' }
  const id = c.posts.map((u) => sk.storyOfPost.get(u)).find(Boolean)
  if (!id) return { refused: dOut.stories.some((s) => s.aboutShow && (s._posts ?? s.posts).some((p) => p.uri === c.root)) ? 'aboutShow' : 'consent' }
  if (sk.files.get(id).excluded) return { refused: 'consent' }
  if (!profiles.has(c.author)) return { refused: 'budget' }
  return { refused: null, id }
}

/** What each refusal reason means, in the order a lane's footer gives them. */
export const REFUSAL_WORDS = {
  excluded: 'excluded (the opt-out list, a request to the show, or !no-unauthenticated)',
  consent: 'for consent (the root post or its story withheld by the consent or label rules)',
  aboutShow: 'about the show (for reviewers)',
  notFound: 'not found',
  budget: 'not fetched, or a profile not read, within the request budget',
  unchecked: 'not checked: an account in the thread whose profile could not be read',
  sameStory: 'the same story as one above',
}

/** The footer's "Not listed" clause: every reason the lane's counts hold, with the JSON's own numbers. */
export function refusalText(refused = {}) {
  const keys = [...Object.keys(REFUSAL_WORDS).filter((k) => k in refused), ...Object.keys(refused).filter((k) => !(k in REFUSAL_WORDS)).sort()]
  return keys.map((k) => `${refused[k]} ${REFUSAL_WORDS[k] ?? k}`).join(', ')
}

const fmtFactor = (x) => String(Math.round(Number(x) * 10000) / 10000)
const kAgo = (k) => (k === 1 ? 'the guests of the latest aired episode' : k === 2 ? 'those of the episode before' : `those last featured ${k} aired episodes back`)

/**
 * One sentence on the featured rule as it was in force: the factors actually applied, from
 * rank.json's `featured` (or one month of its `byMonth`), never a default. `when` names the
 * period ("this window", "this month"); `f.asOf` says as of when.
 */
export function featuredRule(f, { when = 'this window', month = null } = {}) {
  if (!f?.enabled) return ''
  const m = month && f.byMonth ? f.byMonth[month] : null
  const by = (m ?? f).byFactor ?? []
  const now = f.asOfMode === 'now'
  const day = String((m ?? f).asOf?.time ?? '').slice(0, 10)
  const asOf = (m ?? f).asOf?.episode
    ? `as if ${(m ?? f).asOf.episode} were the latest aired episode`
    : now
      ? `as of ${day || 'the day the ranking was made'}, the ledger as it stood when the ranking was made (trust rank --featured-as-of now), so every episode aired by then counts${month ? ', in this month as in every other' : ''}`
      : `as of ${day || 'the end of the window'}`
  const stale = month && f.enabled && !f.byMonth && !now && !f.asOfMode
    ? ' (this rank was made before the rule was evaluated month by month, so these factors are as of the end of the whole window for every month; run trust rank --all-months again for each month\'s own)'
    : ''
  // A look back ranked as of each month's end: say why that is not the look back's setting.
  const lookBack = month && f.byMonth && !now && !(m ?? f).asOf?.episode
    ? ' (as of the end of this month, so an episode aired later lowers nothing here and today\'s guests count in full; a look back made today is ranked with trust rank --featured-as-of now, which counts every episode aired so far in every month)'
    : ''
  const skip = f.countEmptyEpisodes === false ? '; aired episodes that featured nobody are not counted' : ''
  if (!by.length) return ` Accounts the show featured in aired episodes would have the scores of their threads lowered, but none had been featured ${asOf}, so no score ${when} was lowered${stale}${lookBack}.`
  const parts = by.map((b) => `times ${fmtFactor(b.factor)} for ${kAgo(b.k)} (${plural(b.accounts, 'account')})`)
  return ` Accounts the show featured recently have the scores of their threads ${when} lowered, ${asOf}: ${parts.join(', ')}; the factor recovers towards 1 with each aired episode since${skip}${stale}${lookBack}. So the ranking leans toward people the show has not had on.`
}

/** A trust lane as short Markdown: the rule, one line per entry, and what was not listed. */
export function renderTrustLane(slice) {
  const out = [`# Lane: ${slice.lane} (${slice.window})`, '', slice.rule, '']
  if (slice.note) out.push(`(${slice.note}.)`, '')
  for (const e of slice.entries) out.push(`${e.rank}. \`${e.id}\` ${e.line}${e.inDigest ? '' : ` (${e.file})`}`)
  if (!slice.entries.length) out.push('Nothing in this window.')
  const r = slice.counts.refused
  out.push('', `Considered ${slice.counts.considered}: ${slice.counts.listed} listed (${slice.counts.inDigest} already in the digest, ${slice.counts.fetched} fetched). Not listed: ${refusalText(r)}.`)
  return out.join('\n') + '\n'
}
