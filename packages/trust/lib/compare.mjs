// The comparison: the scraper's digest for a window against `trust rank` for the same window.
// Pure given its inputs, Node builtins only. See packages/trust/README.md, "Running a window
// both ways".
//
// Consent: nothing here reads or prints the text of any post. Every account and post goes
// through the scraper's own opt-out logic (its Consent class and config/optout.json), and
// posts the digest marks `redacted`, about the show or consent-marked, and stories it leaves
// out for consent or moves to the reviewers, are withheld from both sides before anything is
// ranked or printed; they are counted, never named. The show's own account is set aside on the
// trust side to match: its posts, and every thread rooted on one, are withheld and counted.

import { readFileSync, existsSync, statSync } from 'node:fs'
import { join, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { Consent, exclusionReasons } from '../../scraper/src/consent.js'
import { loadConfig } from '../../scraper/src/config.js'
import { showDids } from '../../scraper/src/tagged.js'
import { readShowDid } from '../../scraper/src/run.js'

export const REPO = fileURLToPath(new URL('../../..', import.meta.url))
export const OPTOUT = join(REPO, 'packages', 'scraper', 'config', 'optout.json')
const DAY = 86_400_000

export class CompareError extends Error {}

/** The DID in an at-uri. */
export const authorOf = (uri) => (typeof uri === 'string' && uri.startsWith('at://') ? uri.slice(5).split('/')[0] || null : null)

export function readTsv(path) {
  const lines = readFileSync(path, 'utf8').split('\n').filter((l) => l.length)
  if (!lines.length) return []
  const head = lines[0].split('\t')
  return lines.slice(1).map((l) => {
    const f = l.split('\t')
    return Object.fromEntries(head.map((h, i) => [h, f[i] ?? '']))
  })
}

const readJson = (p) => JSON.parse(readFileSync(p, 'utf8'))

/**
 * A scrape's folder (or its digest.json): the digest, and when there membership.json,
 * posts.jsonl and skeletons/by-post.json (every kept post's story id, beyond the 40 posts a
 * story carries in digest.json).
 */
export function loadDigest(path) {
  if (!existsSync(path)) throw new CompareError(`${path}: not found (run npm run scrape for the window first)`)
  const dir = statSync(path).isDirectory() ? path : dirname(path)
  const file = statSync(path).isDirectory() ? join(path, 'digest.json') : path
  if (!existsSync(file)) throw new CompareError(`${dir}: no digest.json (run npm run scrape for the window first)`)
  const digest = readJson(file)
  if (!String(digest.format ?? '').startsWith('late-cluster-digest/')) throw new CompareError(`${file}: not a digest (format ${JSON.stringify(digest.format)})`)
  const m = join(dir, 'membership.json')
  const membership = existsSync(m) ? readJson(m) : null
  const pj = join(dir, 'posts.jsonl')
  const posts = existsSync(pj) ? readFileSync(pj, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l)) : []
  const bp = join(dir, 'skeletons', 'by-post.json')
  const byPost = existsSync(bp) ? readJson(bp) : {}
  return { dir, file, digest, membership, posts, byPost }
}

/** `trust rank`'s folder: rank.json, posts.tsv, threads.tsv, accounts.tsv. */
export function loadRank(dir) {
  for (const f of ['rank.json', 'posts.tsv', 'threads.tsv', 'accounts.tsv']) {
    if (!existsSync(join(dir, f))) throw new CompareError(`${dir}: no ${f} (run trust rank for the window first)`)
  }
  const meta = readJson(join(dir, 'rank.json'))
  if (meta.format !== 'late-cluster-trust-rank/1') throw new CompareError(`${dir}/rank.json: not a trust rank (format ${JSON.stringify(meta.format)})`)
  return { dir, meta, posts: readTsv(join(dir, 'posts.tsv')), threads: readTsv(join(dir, 'threads.tsv')), accounts: readTsv(join(dir, 'accounts.tsv')) }
}

export function loadOptOut(path = OPTOUT) {
  const o = readJson(path)
  if (!Array.isArray(o.accounts)) throw new CompareError(`${path}: expected { "accounts": [...] }`)
  return o
}

/**
 * The show's own account, as the scraper resolves it (src/tagged.js showDids: show.config.json's
 * bluesky.did unless cluster.json's showAccount.did overrides it, and any DID among show.json's
 * handles), with both DIDs kept when they differ, and the handles in show.json and
 * show.config.json, matched below against every handle either side has seen.
 */
export function loadShow({ repo = REPO, configDir } = {}) {
  const config = loadConfig(configDir)
  const fromRoot = readShowDid(repo)
  const dids = showDids({ ...config, cluster: { ...config.cluster, showAccount: { ...(config.cluster.showAccount ?? {}), did: config.cluster.showAccount?.did ?? fromRoot } } }, [fromRoot])
  let rootHandle = null
  try { rootHandle = JSON.parse(readFileSync(join(repo, 'show.config.json'), 'utf8')).bluesky?.handle ?? null } catch { /* none */ }
  const handles = [...new Set([rootHandle, ...(config.show?.handles ?? [])].filter((h) => typeof h === 'string' && h && !h.startsWith('did:')).map((h) => h.toLowerCase().replace(/^@/, '')))]
  return { dids: [...dids].sort(), handles }
}

/** Spearman's rho for pairs of distinct ranks (no ties): 1 - 6 Σd² / (n(n²-1)). */
export function spearman(pairs) {
  const n = pairs.length
  if (n < 2) return null
  const rerank = (k) => {
    const order = pairs.map((p, i) => [p[k], i]).sort((a, b) => a[0] - b[0])
    const r = new Array(n)
    order.forEach(([, i], j) => { r[i] = j + 1 })
    return r
  }
  const a = rerank(0)
  const b = rerank(1)
  const d2 = a.reduce((s, x, i) => s + (x - b[i]) ** 2, 0)
  return Math.round((1 - (6 * d2) / (n * (n * n - 1))) * 1000) / 1000
}

const share = (n, d) => (d ? Math.round((n / d) * 1000) / 1000 : null)
const pct = (x) => (x == null ? 'n/a' : `${Math.round(x * 100)}%`)

/** Authors holding this many of a side's top N are listed by name in "Concentration". */
export const REPEAT_AUTHOR_MIN = 3
/** How many of the strongest trust accounts that are not members are listed. */
export const OUTSIDERS = 15
/** How many of the members trust ranks lowest are listed. */
export const LEAST = 10

/** Share of `items` from their ten most frequent authors, and every author holding REPEAT_AUTHOR_MIN or more. */
function topAuthorShare(authors) {
  const by = new Map()
  for (const a of authors) if (a) by.set(a, (by.get(a) ?? 0) + 1)
  const counts = [...by.values()].sort((a, b) => b - a)
  const repeated = [...by].filter(([, k]) => k >= REPEAT_AUTHOR_MIN).sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1))
  return { items: authors.length, authors: by.size, top10: share(counts.slice(0, 10).reduce((s, x) => s + x, 0), authors.length), repeated }
}

/**
 * @param {object} a
 * @param {object} a.digest   from loadDigest
 * @param {object} a.rank     from loadRank
 * @param {object} a.optOut   the scraper's optout.json
 * @param {object} [a.show] the show's own account: { dids, handles } (loadShow)
 * @param {number} a.top
 * @param {boolean} a.allowWindowMismatch
 * @returns {{ json, md }}
 */
export function compare({ digest: D, rank: R, optOut, show = { dids: [], handles: [] }, top = 30, allowWindowMismatch = false }) {
  const digest = D.digest
  const meta = R.meta

  // ---- windows
  const dw = { start: Date.parse(digest.window?.start), end: Date.parse(digest.window?.end) }
  const rw = { start: Date.parse(meta.window?.start), end: Date.parse(meta.window?.end) }
  if (![dw.start, dw.end, rw.start, rw.end].every(Number.isFinite)) throw new CompareError('a window has no start or end')
  const offBy = Math.max(Math.abs(dw.start - rw.start), Math.abs(dw.end - rw.end))
  if (offBy > DAY && !allowWindowMismatch) {
    throw new CompareError(
      `the windows differ by ${Math.round(offBy / 3_600_000)} hours: the digest covers ${digest.window.start} to ${digest.window.end}, ` +
      `the trust ranking ${meta.window.start} to ${meta.window.end}. Rank the digest's window ` +
      `(trust rank ... --since ${digest.window.start} --until ${digest.window.end}), or pass --allow-window-mismatch`,
    )
  }

  // ---- consent: the scraper's opt-out list, matched by DID and by every handle seen
  const consent = new Consent({ optOut: optOut.accounts ?? [] })
  const authors = digest.authors ?? {}
  const members = digest.members ?? []
  for (const [did, a] of Object.entries(authors)) consent.see(did, a?.handle, a?.displayName)
  for (const m of members) consent.see(m.did, m.handle, m.displayName)
  for (const r of R.accounts) if (r.handle && r.handle !== '-') consent.see(r.did, r.handle)
  const excluded = (did) => !did || consent.excludedDid(did)
  const withheld = { accounts: 0, digestStories: 0, trustPosts: 0, trustThreads: 0, showTrustPosts: 0, showTrustThreads: 0 }

  // The show's own account: its DIDs, and any account either side has seen under its handles.
  const showSet = new Set(show.dids ?? [])
  const showHandles = new Set((show.handles ?? []).map((h) => String(h).toLowerCase()))
  const seenHandle = (did, h) => { if (did && h && showHandles.has(String(h).toLowerCase().replace(/^@/, ''))) showSet.add(did) }
  for (const [did, a] of Object.entries(authors)) seenHandle(did, a?.handle)
  for (const m of members) seenHandle(m.did, m.handle)
  for (const r of R.accounts) seenHandle(r.did, r.handle)
  const isShow = (did) => !!did && showSet.has(did)

  // Handles only for accounts the digest itself lists; anyone else by DID.
  const handleOf = new Map()
  for (const m of members) if (m.handle) handleOf.set(m.did, m.handle)
  for (const [did, a] of Object.entries(authors)) if (a?.handle) handleOf.set(did, a.handle)
  const who = (did) => (handleOf.has(did) ? `@${handleOf.get(did)}` : did)

  // Posts the digest marks: never printed, on either side.
  const marked = new Set()
  const isMarked = (p) => !!(p?.redacted || p?.aboutShow || exclusionReasons(p).length || p?.outOfBounds?.topics?.includes('redacted'))
  for (const p of D.posts) if (isMarked(p) || excluded(p.authorDid ?? authorOf(p.uri))) marked.add(p.uri)
  const storyPosts = (s) => [...(s.posts ?? []), ...(s.context ?? [])]
  for (const s of digest.stories ?? []) {
    const out = !!(s.aboutShow || s.outOfBounds)
    for (const p of storyPosts(s)) {
      if (out || isMarked(p) || excluded(p.authorDid ?? authorOf(p.uri))) marked.add(p.uri)
      for (const q of [p.inReplyTo, p.quoted]) if (q?.uri && (isMarked(q) || excluded(authorOf(q.uri)))) marked.add(q.uri)
    }
    if (out && s.anchor?.kind === 'thread' && String(s.anchor.value).startsWith('at://')) marked.add(s.anchor.value)
  }
  // Posts beyond the ones a story carries in digest.json, from skeletons/by-post.json.
  const extraUris = new Map()
  const withheldIds = new Set((digest.stories ?? []).filter((s) => s.aboutShow || s.outOfBounds).map((s) => s.id))
  for (const [u, id] of Object.entries(D.byPost ?? {})) {
    if (withheldIds.has(id)) marked.add(u)
    if (!extraUris.has(id)) extraUris.set(id, [])
    extraUris.get(id).push(u)
  }
  const blocked = (uri) => !uri || marked.has(uri) || excluded(authorOf(uri))

  // ---- accounts
  const seedsScraper = new Set([...(digest.stats?.cluster?.seedList ?? []).map((s) => s.did), ...members.filter((m) => m.seed).map((m) => m.did)].filter(Boolean))
  const seedsTrust = new Set(meta.seeds ?? [])
  const seedMark = (did) => [seedsScraper.has(did) && 'scraper', seedsTrust.has(did) && 'trust'].filter(Boolean).join('+') || null
  const scoreOf = new Map((D.membership?.members ?? []).map((m) => [m.did, m.score]))
  const memberList = members.filter((m) => {
    if (excluded(m.did)) { withheld.accounts++; return false }
    return true
  })
  const scored = memberList.filter((m) => Number.isFinite(scoreOf.get(m.did))).length
  const memberOrder = scored === memberList.length && scored > 0
    ? [...memberList].sort((a, b) => Number(!!b.seed) - Number(!!a.seed) || scoreOf.get(b.did) - scoreOf.get(a.did) || (a.did < b.did ? -1 : 1))
    : memberList
  const memberRank = new Map(memberOrder.map((m, i) => [m.did, i + 1]))
  const trustAccounts = R.accounts.filter((r) => {
    if (excluded(r.did)) { withheld.accounts++; return false }
    return true
  }).map((r, i) => ({ did: r.did, trustRank: i + 1, trust: Number(r.trust), fetched: r.fetched === 'yes' }))
  const trustOf = new Map(trustAccounts.map((r) => [r.did, r]))
  const topTrust = trustAccounts.slice(0, top)
  const overlap = topTrust.filter((r) => memberRank.has(r.did))
  const trustRankOf = (m) => trustOf.get(m.did)?.trustRank ?? Infinity
  const accountRow = (did) => ({
    did, label: who(did), seed: seedMark(did), memberRank: memberRank.get(did) ?? null, membershipScore: scoreOf.get(did) ?? null,
    trustRank: trustOf.get(did)?.trustRank ?? null, trust: trustOf.get(did)?.trust ?? null, fetched: trustOf.get(did)?.fetched ?? null,
  })
  const accounts = {
    members: memberOrder.length,
    membershipScore: scored === memberList.length && scored > 0 ? 'membership.json' : 'not in the digest: members are in the digest\'s order (seeds first, then the cluster score)',
    trustListed: trustAccounts.length,
    top,
    overlap: overlap.length,
    overlapShare: share(overlap.length, topTrust.length),
    spearman: spearman(overlap.map((r) => [memberRank.get(r.did), r.trustRank])),
    membersInTrustList: memberOrder.filter((m) => trustOf.has(m.did)).length,
    spearmanAllListedMembers: spearman(memberOrder.filter((m) => trustOf.has(m.did)).map((m) => [memberRank.get(m.did), trustOf.get(m.did).trustRank])),
    // From the whole of trust's list, not only its top N: when the top N are all members,
    // the outsiders are further down, and they are the point of the table.
    notMembersListed: trustAccounts.filter((r) => !memberRank.has(r.did) && !isShow(r.did)).length,
    strongestNotMembers: trustAccounts.filter((r) => !memberRank.has(r.did) && !isShow(r.did)).slice(0, OUTSIDERS).map((r) => accountRow(r.did)),
    // The members trust ranks lowest: those trust does not list at all first (listed: false),
    // then the lowest trust ranks.
    membersNotInTrustList: memberOrder.filter((m) => !trustOf.has(m.did)).length,
    leastTrustedMembers: [...memberOrder]
      .sort((x, y) => {
        const a = trustRankOf(x), b = trustRankOf(y)
        if (a !== b) return a === Infinity ? -1 : b === Infinity ? 1 : b - a
        return memberRank.get(y.did) - memberRank.get(x.did)
      })
      .slice(0, LEAST).map((m) => ({ ...accountRow(m.did), listed: trustOf.has(m.did) })),
    overlapAccounts: overlap.map((r) => accountRow(r.did)),
  }

  // ---- stories and threads
  const stories = [...(digest.stories ?? [])].sort((a, b) => a.rank - b.rank)
  const usable = stories.filter((s) => {
    if (s.aboutShow || s.outOfBounds) { withheld.digestStories++; return false }
    return true
  })
  // Positions among the usable stories, so "the digest's top k" means the same on both sides.
  const usablePos = new Map(usable.map((s, i) => [s.id, i + 1]))
  const uriToStory = new Map()
  const storyUris = (s) => {
    const u = new Set()
    for (const p of storyPosts(s)) { u.add(p.uri); if (p.reply?.root) u.add(p.reply.root) }
    if (s.anchor?.kind === 'thread' && String(s.anchor.value).startsWith('at://')) u.add(s.anchor.value)
    return [...u].filter(Boolean)
  }
  for (const s of stories) for (const u of storyUris(s)) if (!uriToStory.has(u)) uriToStory.set(u, s)
  const storyById = new Map(stories.map((s) => [s.id, s]))
  for (const [u, id] of Object.entries(D.byPost ?? {})) if (!uriToStory.has(u) && storyById.has(id)) uriToStory.set(u, storyById.get(id))

  // The show's own posts and threads rooted on them: what the digest sets aside as about the show.
  const showPost = (uri) => isShow(authorOf(uri))
  const trustPosts = R.posts.filter((p) => {
    const ok = !blocked(p.uri) && !(p.thread_root !== '-' && blocked(p.thread_root))
    if (!ok) { withheld.trustPosts++; return false }
    if (isShow(p.author) || showPost(p.uri) || (p.thread_root !== '-' && showPost(p.thread_root))) { withheld.showTrustPosts++; return false }
    return true
  }).map((p, i) => ({ ...p, pos: i + 1 }))
  const trustThreads = R.threads.filter((t) => {
    if (blocked(t.root)) { withheld.trustThreads++; return false }
    if (isShow(t.author) || showPost(t.root)) { withheld.showTrustThreads++; return false }
    return true
  }).map((t, i) => ({ ...t, pos: i + 1 }))
  const postByUri = new Map()
  for (const p of trustPosts) if (!postByUri.has(p.uri)) postByUri.set(p.uri, p)
  const threadByRoot = new Map()
  for (const t of trustThreads) if (!threadByRoot.has(t.root)) threadByRoot.set(t.root, t)
  const postsOfThread = new Map()
  for (const p of trustPosts) {
    const k = p.thread_root !== '-' ? p.thread_root : p.uri
    if (!postsOfThread.has(k)) postsOfThread.set(k, [])
    postsOfThread.get(k).push(p)
  }

  const leadOf = (s) => storyPosts(s).map((p) => p.uri).find((u) => !blocked(u)) ?? null
  const leadAuthor = (s) => s.posts?.[0]?.authorDid ?? authorOf(s.posts?.[0]?.uri) ?? authorOf(s.anchor?.value)
  const scraperTop = usable.slice(0, Math.max(top, 30))
  const storyRows = scraperTop.map((s) => {
    let thread = null
    let post = null
    for (const u of [...storyUris(s), ...(extraUris.get(s.id) ?? [])]) {
      const p = postByUri.get(u)
      if (p && (!post || p.pos < post)) post = p.pos
      for (const t of [threadByRoot.get(u), p && threadByRoot.get(p.thread_root !== '-' ? p.thread_root : p.uri)]) if (t && (!thread || t.pos < thread)) thread = t.pos
    }
    return { id: s.id, rank: s.rank, kind: s.kind ?? null, lead: leadOf(s), posts: s.stats?.posts ?? null, members: s.stats?.members ?? null, trustThreadRank: thread, trustPostRank: post }
  })
  const storyRef = (s) => (s ? (s.aboutShow || s.outOfBounds ? { id: null, rank: null, withheld: true } : { id: s.id, rank: s.rank }) : null)
  const threadRows = trustThreads.slice(0, Math.max(top, 30)).map((t) => {
    let s = uriToStory.get(t.root) ?? null
    for (const p of postsOfThread.get(t.root) ?? []) if (!s) s = uriToStory.get(p.uri) ?? null
    return { root: t.root, author: t.author, label: who(t.author), trustRank: t.pos, score: Number(t.score), featuredFactor: t.featuredFactor ? Number(t.featuredFactor) : null, posts: Number(t.posts), actors: Number(t.actors), rootKnown: t.root_known === '1', story: storyRef(s) }
  })
  const postRows = trustPosts.slice(0, Math.max(top, 30)).map((p) => {
    const s = uriToStory.get(p.uri) ?? (p.thread_root !== '-' ? uriToStory.get(p.thread_root) : null) ?? null
    return { uri: p.uri, author: p.author, label: who(p.author), trustRank: p.pos, score: Number(p.score), actors: Number(p.actors), textKnown: p.text_known === '1', story: storyRef(s) }
  })
  const at = (k) => ({
    k,
    storiesWithTrustTopK: storyRows.slice(0, k).filter((r) => (r.trustThreadRank ?? Infinity) <= k || (r.trustPostRank ?? Infinity) <= k).length,
    trustThreadsInStoryTopK: threadRows.slice(0, k).filter((r) => r.story && !r.story.withheld && (usablePos.get(r.story.id) ?? Infinity) <= k).length,
    storiesFoundAtAll: storyRows.slice(0, k).filter((r) => r.trustThreadRank || r.trustPostRank).length,
    threadsInDigestAtAll: threadRows.slice(0, k).filter((r) => r.story && !r.story.withheld).length,
  })
  const overlapAt = [at(10), at(30)]

  // ---- what each alone found
  const onlyScraper = storyRows.slice(0, top).filter((r) => !r.trustThreadRank && !r.trustPostRank)
  const onlyTrust = threadRows.slice(0, top).filter((r) => !r.story)

  // ---- concentration
  const featuredBefore = (did) => {
    const a = authors[did]
    if (!a) return null
    return !!(a.featuredPrevious || a.featuredEarlier || (a.timesFeatured ?? 0) > 0)
  }
  const concentration = (dids) => {
    const f = dids.map(featuredBefore)
    const known = f.filter((x) => x != null)
    const base = topAuthorShare(dids)
    return { ...base, repeated: base.repeated.map(([did, items]) => ({ did, label: who(did), items })), featured: known.filter(Boolean).length, featuredKnown: known.length, featuredShare: share(known.filter(Boolean).length, known.length), featuredUnknown: f.length - known.length }
  }
  const conc = {
    scraper: concentration(usable.slice(0, top).map(leadAuthor)),
    trust: concentration(trustThreads.slice(0, top).map((t) => t.author)),
  }

  const json = {
    format: 'late-cluster-trust-compare/1',
    note: 'Private working data: rankings of who attends to whom, derived from public records. Under /data/ (gitignored); never commit, quote or post it. No post text.',
    top,
    windows: { digest: { start: digest.window.start, end: digest.window.end, label: digest.window.label }, trust: { start: meta.window.start, end: meta.window.end, label: meta.label }, offByHours: Math.round(offBy / 360_000) / 10, mismatchAllowed: offBy > DAY },
    digest: {
      file: D.file, label: digest.window.label, source: digest.window.source ?? null, previousEpisode: digest.window.previousEpisode ?? null,
      generatedAt: digest.run?.generatedAt ?? null, members: memberOrder.length, seeds: seedsScraper.size, stories: stories.length, storiesInJson: stories.length,
      windowPosts: digest.stats?.posts?.window ?? null, membership: D.membership ? 'membership.json found' : 'no membership.json',
    },
    trust: {
      dir: R.dir, label: meta.label, months: meta.window?.months ?? [], likes: meta.likes, seeds: (meta.seeds ?? []).length, unfetchedShareMean: meta.unfetchedShareMean,
      configHash: meta.configHash, counts: meta.counts, followers: meta.followers ?? null, warnings: meta.warnings ?? [],
      featured: featuredRule(meta.featured),
    },
    withheld,
    show: { dids: [...showSet].sort(), handles: [...showHandles].sort() },
    accounts,
    stories: { scraperTop: storyRows.slice(0, top), trustThreads: threadRows.slice(0, top), trustPosts: postRows.slice(0, top), overlapAt },
    onlyScraper,
    onlyTrust,
    concentration: conc,
  }
  return { json, md: renderMarkdown(json) }
}

/** The featured-author rule `trust rank` ran with (rank.json's `featured`), counts only; null when the rank predates it. */
function featuredRule(f) {
  if (!f || typeof f !== 'object') return null
  if (!f.enabled) return { enabled: false, why: f.why ?? null }
  return {
    enabled: true, lastFactor: f.lastFactor, recovery: f.recovery, roles: f.roles ?? null, asOf: f.asOf ?? null,
    airedEpisodes: f.airedEpisodes ?? [], accountsDampened: f.accountsDampened ?? 0, byFactor: f.byFactor ?? [], ledgerHash: f.ledgerHash ?? null,
  }
}

const esc = (s) => String(s ?? '').replace(/\|/g, '\\|')
const n = (x) => (x == null ? '-' : String(x))

export function renderMarkdown(j) {
  const L = []
  const a = j.accounts
  L.push(`# The current approach and EigenTrust, side by side: ${j.digest.label}`)
  L.push('')
  L.push('> **Private working data.** Rankings of who attends to whom, derived from public records. It lives under `/data/` (gitignored) and is never committed, quoted or posted. It holds addresses, handles and counts, and no post text. Opted-out accounts, and posts the digest marks redacted, about the show or consent-marked, are left out of both sides and only counted, and so are the show\'s own posts and the threads rooted on them.')
  L.push('')
  L.push(`Window: the digest ${j.windows.digest.start} to ${j.windows.digest.end}; trust ${j.windows.trust.start} to ${j.windows.trust.end}${j.windows.mismatchAllowed ? ` (**they differ by ${j.windows.offByHours} hours; allowed by --allow-window-mismatch**)` : ''}. Top ${j.top} on each side.`)
  L.push('')
  L.push('## How to read this')
  L.push('')
  L.push(`The current approach is the scraper's: a cluster of members grown from the seeds, and stories ranked by breadth, building, engagement and lift. The EigenTrust approach ranks accounts by how much the seeds trust them month by month (follows and interactions, likes ${j.trust.likes ? 'included' : 'left out'}), then ranks posts and threads by the trust of the accounts that replied to, quoted, reposted${j.trust.likes ? ' or liked' : ''} them. High overlap means trust confirms the digest; what trust alone finds is where the show is not looking; what only the digest finds is what the cluster's own signals see and trust does not. Trust's ranking rests on the repos it has read: ${pct(j.trust.unfetchedShareMean)} of its trust (mean over the window's months) sits on accounts it has not fetched, so read it with that in mind. "Not in the digest" can mean ranked below the ${j.digest.storiesInJson} stories digest.json keeps. Ranks on the trust side are counted after the consent filtering above.`)
  L.push('')
  L.push('## 1. Accounts')
  L.push('')
  L.push(`- Members: ${a.members} (membership score: ${a.membershipScore}). Trust lists ${a.trustListed} accounts.`)
  L.push(`- Overlap: ${a.overlap} of trust's top ${Math.min(a.top, a.trustListed)} accounts are members (${pct(a.overlapShare)}). Rank correlation on the overlap (Spearman): ${n(a.spearman)}. Over all ${a.membersInTrustList} members trust lists: ${n(a.spearmanAllListedMembers)}.`)
  L.push('')
  const acctTable = (rows, title) => {
    L.push(`**${title}**`)
    L.push('')
    L.push('| account | trust rank | member rank | fetched | seed |')
    L.push('|---|---:|---:|---|---|')
    for (const r of rows) L.push(`| ${esc(r.label)} | ${r.trustRank ?? (r.listed === false ? 'not listed' : '-')} | ${n(r.memberRank)} | ${r.fetched == null ? '-' : r.fetched ? 'yes' : 'no'} | ${n(r.seed)} |`)
    if (!rows.length) L.push('| (none) | | | | |')
    L.push('')
  }
  acctTable(a.strongestNotMembers, `The strongest trust accounts that are not members (the first ${a.strongestNotMembers.length} of ${a.notMembersListed} in trust's whole list of ${a.trustListed}, the show's own account left out)`)
  acctTable(a.leastTrustedMembers, a.membersNotInTrustList
    ? `The members trust ranks lowest (${a.membersNotInTrustList} of ${a.members} members are not in trust's ${a.trustListed} listed accounts: they come first, marked "not listed"; then the lowest trust ranks)`
    : `The members trust ranks lowest (every member is in trust's ${a.trustListed} listed accounts: these have its lowest ranks)`)
  L.push('## 2. Stories')
  L.push('')
  for (const o of j.stories.overlapAt) {
    L.push(`- At ${o.k}: ${o.storiesWithTrustTopK} of the digest's top ${o.k} stories hold one of trust's top ${o.k} threads or posts (${o.storiesFoundAtAll} are found by trust at all); ${o.trustThreadsInStoryTopK} of trust's top ${o.k} threads sit in one of the digest's top ${o.k} stories (${o.threadsInDigestAtAll} are in the digest at all).`)
  }
  L.push('')
  L.push(`**The digest's top ${j.top} stories, and where trust ranks them**`)
  L.push('')
  L.push('| rank | story | kind | posts | members | trust thread rank | trust post rank |')
  L.push('|---:|---|---|---:|---:|---:|---:|')
  for (const r of j.stories.scraperTop) L.push(`| ${r.rank} | ${r.id} | ${n(r.kind)} | ${n(r.posts)} | ${n(r.members)} | ${r.trustThreadRank ?? 'not found by trust'} | ${n(r.trustPostRank)} |`)
  L.push('')
  L.push(`**Trust's top ${j.top} threads, and the digest story that holds them**`)
  L.push('')
  L.push('| trust rank | thread root | author | posts | actors | digest story |')
  L.push('|---:|---|---|---:|---:|---|')
  const story = (s) => (!s ? 'not in the digest' : s.withheld ? 'in a story withheld for consent or about the show' : `${s.id} (rank ${s.rank})`)
  for (const r of j.stories.trustThreads) L.push(`| ${r.trustRank} | ${r.root} | ${esc(r.label)} | ${r.posts} | ${r.actors} | ${story(r.story)} |`)
  L.push('')
  L.push('## 3. What each alone found')
  L.push('')
  L.push(`**Only the digest** (${j.onlyScraper.length} of its top ${j.top} stories are not found by trust at all)`)
  L.push('')
  for (const r of j.onlyScraper) L.push(`- ${r.id}, rank ${r.rank}, ${n(r.kind)}: ${n(r.posts)} posts, ${n(r.members)} members; lead ${r.lead ?? '(withheld)'}`)
  if (!j.onlyScraper.length) L.push('- (none)')
  L.push('')
  L.push(`**Only trust** (${j.onlyTrust.length} of its top ${j.top} threads are not in the digest)`)
  L.push('')
  for (const r of j.onlyTrust) L.push(`- trust rank ${r.trustRank}: ${r.root} by ${r.label}, ${r.posts} posts, ${r.actors} actors${r.rootKnown ? '' : ' (root unknown: the post alone)'}`)
  if (!j.onlyTrust.length) L.push('- (none)')
  L.push('')
  L.push('## 4. Concentration')
  L.push('')
  const c = j.concentration
  const cl = (x, what) => `${what}: ${x.items} items from ${x.authors} authors; the top 10 authors hold ${pct(x.top10)}; featured by the show before: ${x.featured} of ${x.featuredKnown} known (${pct(x.featuredShare)})${x.featuredUnknown ? `, ${x.featuredUnknown} authors the digest does not list` : ''}.`
  L.push(`- ${cl(c.scraper, `The digest's top ${j.top} stories (by lead author)`)}`)
  L.push(`- ${cl(c.trust, `Trust's top ${j.top} threads (by root author)`)}`)
  const f = j.trust.featured
  if (f?.enabled) {
    const by = f.byFactor.length ? f.byFactor.map((b) => `${b.accounts} at ${b.factor} (k = ${b.k})`).join(', ') : 'nobody'
    const asOf = f.asOf?.episode ? `as if ${f.asOf.episode} were the latest` : f.asOf?.time ? `as of ${f.asOf.time.slice(0, 10)}` : ''
    L.push(`- Trust's ranking dampens the authors the show featured: a post's or thread's score times 1 - (1 - ${f.lastFactor}) × ${f.recovery}^(k-1), k being the aired episodes since the author's last appearance${f.roles ? ` as ${f.roles.join(' or ')}` : ''} (aired: ${f.airedEpisodes.join(', ') || 'none'}${asOf ? `; ${asOf}` : ''}). Accounts dampened: ${by}. The shares above are of the dampened ranking.`)
  } else if (f && !f.enabled) {
    L.push(`- Trust's ranking does not dampen featured authors in this run${f.why ? ` (${f.why})` : ''}.`)
  }
  L.push('')
  L.push(`Authors holding ${REPEAT_AUTHOR_MIN} or more of a side's top ${j.top} (a reading aid; neither ranking is changed by it):`)
  L.push('')
  const rep = (x) => (x.repeated.length ? x.repeated.map((r) => `${esc(r.label)} ${r.items}`).join(', ') : '(none)')
  L.push(`- The digest: ${rep(c.scraper)}`)
  L.push(`- Trust: ${rep(c.trust)}`)
  L.push('')
  L.push('## 5. The two runs')
  L.push('')
  const w = j.withheld
  L.push(`- Digest: ${j.digest.file}; window ${j.digest.label} (${n(j.digest.source)}); generated ${n(j.digest.generatedAt)}; ${j.digest.members} members, ${j.digest.seeds} seeds, ${n(j.digest.windowPosts)} posts, ${j.digest.stories} stories in digest.json; ${j.digest.membership}.`)
  L.push(`- Trust: ${j.trust.dir}; months ${j.trust.months.join(', ')}; likes ${j.trust.likes ? 'on' : 'off'}; ${j.trust.seeds} seeds; unfetched share ${pct(j.trust.unfetchedShareMean)}; ${n(j.trust.counts?.postsScored)} posts and ${n(j.trust.counts?.threadsScored)} threads scored from ${n(j.trust.counts?.actionsCounted)} actions; config ${j.trust.configHash}.${j.trust.warnings.length ? ` Warnings: ${j.trust.warnings.join('; ')}.` : ''}`)
  L.push(`- Withheld, counted only: for consent, ${w.accounts} accounts, ${w.digestStories} digest stories (with those about the show), ${w.trustPosts} trust posts, ${w.trustThreads} trust threads; the show's own posts and threads rooted on them, ${w.showTrustPosts} trust posts and ${w.showTrustThreads} trust threads.`)
  L.push('')
  return L.join('\n')
}
