// trust:lanes's year mode (no digest) and trust:size on its folder, on fixtures in the shapes
// `trust rank --all-months --members` writes, against a mocked AppView (the scraper's own client
// with a fake fetch). Node builtins only; no network, no cargo.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, existsSync, statSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { loadConfig } from '../../scraper/src/config.js'
import { LanesError } from '../lib/lanes.mjs'
import { buildYear } from '../lib/year.mjs'
import { sizeReport, renderSize, tokensEstimate } from '../lib/size.mjs'

const BIN = fileURLToPath(new URL('../bin/', import.meta.url))
const did = (k) => `did:plc:year${k.repeat(20).slice(0, 20)}`
const S = did('s'); const M1 = did('a'); const M2 = did('b'); const ACTOR = did('z')
const O1 = did('o'); const O2 = did('p'); const O3 = did('q'); const O4 = did('r'); const O5 = did('t'); const O6 = did('u'); const O7 = did('v'); const GONE = did('g')
const NAME = { [S]: 'seed', [M1]: 'member-one', [M2]: 'member-two', [ACTOR]: 'quiet-actor', [O1]: 'outsider', [O2]: 'opted', [O3]: 'logged-out', [O4]: 'fan', [O5]: 'labelled', [O6]: 'febposter', [O7]: 'deleter', [GONE]: 'vanished' }
const handle = (d) => `${NAME[d]}.example.test`
const uri = (d, k) => `at://${d}/app.bsky.feed.post/${k}`
const NOW = Date.parse('2026-12-06T12:00:00Z')

function view(d, k, o = {}) {
  const at = o.at ?? '2026-01-10T12:00:00.000Z'
  return {
    uri: uri(d, k), cid: 'c', author: { did: d, handle: handle(d), displayName: NAME[d], labels: [] },
    record: { $type: 'app.bsky.feed.post', text: o.text ?? `a post by ${NAME[d]} about synth patches`, createdAt: at, ...(o.reply ? { reply: { root: { uri: o.reply }, parent: { uri: o.reply } } } : {}) },
    indexedAt: at, likeCount: 5, repostCount: 1, replyCount: 1, quoteCount: 0, labels: (o.labels ?? []).map((val) => ({ val })),
    ...(o.quote ? { embed: { $type: 'app.bsky.embed.record#view', record: { $type: 'app.bsky.embed.record#viewRecord', uri: o.quote.uri, cid: 'c', author: o.quote.author, value: o.quote.record, indexedAt: o.quote.indexedAt } } } : {}),
  }
}

const THREADS = {
  [uri(M1, 'jan1')]: { root: view(M1, 'jan1', { text: 'the January thread about the tram choir rehearsals' }), replies: [view(M2, 'r1', { reply: uri(M1, 'jan1'), text: 'the altos were magnificent', at: '2026-01-10T13:00:00.000Z' })] },
  [uri(M2, 'long')]: { root: view(M2, 'long', { text: 'a long thread that ran from January into February about a modular rack', at: '2026-01-28T10:00:00.000Z' }), replies: [view(M1, 'r2', { reply: uri(M2, 'long'), text: 'still going in February', at: '2026-02-03T10:00:00.000Z' })] },
  [uri(O3, 'x')]: { root: view(O3, 'x', { text: 'a long post about my garden and its many tomatoes' }), replies: [] },
  [uri(O4, 'show')]: { root: view(O4, 'show', { text: 'watched The Late Cluster last night, the crow bit got me' }), replies: [] },
  [uri(O5, 'l')]: { root: view(O5, 'l', { text: 'something labelled', labels: ['porn'] }), replies: [] },
  [uri(O6, 'feb')]: { root: view(O6, 'feb', { text: 'a February post with a reply from an account that is gone', at: '2026-02-10T10:00:00.000Z' }), replies: [view(GONE, 'r3', { reply: uri(O6, 'feb'), text: 'agreed', at: '2026-02-10T11:00:00.000Z' })] },
  // A quote of the long thread: the scraper's analysis joins it to that story, so it is the same story.
  [uri(M1, 'feb2')]: { root: view(M1, 'feb2', { text: 'the second February thread about bus timetables as sheet music', at: '2026-02-20T10:00:00.000Z', quote: view(M2, 'long', { text: 'a long thread that ran from January into February about a modular rack', at: '2026-01-28T10:00:00.000Z' }) }), replies: [] },
  [uri(O1, 'a')]: { root: view(O1, 'a', { text: 'I mapped every tram stop in the city to a chord progression' }), replies: [view(M1, 'r4', { reply: uri(O1, 'a'), text: 'this is wonderful', at: '2026-01-10T13:00:00.000Z' })] },
}

function fakeAppView({ noUnauth = [O3], missing = [GONE], profilesFail = false } = {}) {
  const requested = []
  const fetchImpl = async (url) => {
    requested.push(url)
    const u = new URL(url)
    const nsid = u.pathname.split('/').pop()
    const ok = (b) => new Response(JSON.stringify(b), { status: 200 })
    if (nsid === 'app.bsky.feed.getPostThread') {
      const t = THREADS[u.searchParams.get('uri')]
      if (!t) return new Response(JSON.stringify({ error: 'NotFound', message: 'Post not found' }), { status: 400 })
      return ok({ thread: { $type: 'app.bsky.feed.defs#threadViewPost', post: t.root, replies: t.replies.map((r) => ({ $type: 'app.bsky.feed.defs#threadViewPost', post: r, replies: [] })) } })
    }
    if (nsid === 'app.bsky.actor.getProfiles') {
      if (profilesFail) return new Response(JSON.stringify({ error: 'InvalidRequest', message: 'no' }), { status: 400 })
      return ok({ profiles: u.searchParams.getAll('actors').filter((a) => NAME[a] && !missing.includes(a)).map((a) => ({ did: a, handle: handle(a), displayName: NAME[a], description: 'synths and trams', followersCount: a === O1 ? 120 : 1000, labels: noUnauth.includes(a) ? [{ val: '!no-unauthenticated' }] : [] })) })
    }
    return new Response(JSON.stringify({ error: 'MethodNotImplemented' }), { status: 501 })
  }
  return { fetchImpl, requested }
}

const tsv = (head, rows) => [head.join('\t'), ...rows.map((r) => r.join('\t'))].join('\n') + '\n'
const featuredCols = (head, rows) => {
  const i = head.indexOf('score') + 1
  return [[...head.slice(0, i), 'rawScore', 'featuredFactor', ...head.slice(i)], rows.map((r) => [...r.slice(0, i), r[i - 1], '1', ...r.slice(i)])]
}

/** The `monthRank` column `trust rank --all-months` writes: each row's place in its own month. */
const withMonthRank = ([head, rows]) => {
  const m = head.indexOf('month')
  const seen = new Map()
  return [[...head, 'monthRank'], rows.map((r) => { const i = (seen.get(r[m]) ?? 0) + 1; seen.set(r[m], i); return [...r, String(i)] })]
}

/** A `trust rank --all-months --members` folder over January and February 2026, and a membership file. */
function fixtures({ monthRank = true, featured = {} } = {}) {
  const mr = (x) => (monthRank ? withMonthRank(x) : x)
  const root = mkdtempSync(join(tmpdir(), 'trust-year-'))
  const R = join(root, 'rank')
  mkdirSync(R, { recursive: true })
  writeFileSync(join(root, 'membership.json'), JSON.stringify({ format: 'late-cluster-membership/1', seeds: [{ did: S, handle: handle(S) }], members: [{ did: M1 }, { did: M2 }, { did: ACTOR }] }))
  writeFileSync(join(R, 'rank.json'), JSON.stringify({
    format: 'late-cluster-trust-rank/1', label: 'all-months',
    window: { kind: 'all-months', start: '2026-01-01T00:00:00Z', end: '2026-03-01T00:00:00Z', months: ['2026-01', '2026-02'] },
    seeds: [S, ACTOR], outside: { limits: { minMemberActors: 3, maxPerAuthor: 2, minHops: 0, top: 300 } },
    featured: {
      enabled: true, lastFactor: 0.75, recovery: 0.5, asOf: { time: '2026-03-01T00:00:00Z' }, byFactor: [{ k: 1, factor: 0.75, accounts: 1 }, { k: 2, factor: 0.875, accounts: 2 }],
      asOfMode: 'window', perMonth: true,
      ...featured,
      byMonth: featured.byMonth === null ? undefined : {
        '2026-01': { asOf: { time: '2026-02-01T00:00:00Z' }, airedEpisodes: [], byFactor: [] },
        '2026-02': { asOf: { time: '2026-03-01T00:00:00Z' }, airedEpisodes: ['e1', 'e2'], byFactor: [{ k: 1, factor: 0.75, accounts: 1 }, { k: 2, factor: 0.875, accounts: 2 }] },
      },
    },
    trustWindow: { windowDays: 90, logStarts: '2025-12-20T00:00:00Z', shortened: [{ month: '2026-01', days: 43 }] },
  }))
  // Ranked by score over both months, as --all-months writes it; each row carries its month.
  writeFileSync(join(R, 'threads.tsv'), tsv(...mr(featuredCols(['rank', 'score', 'root', 'author', 'month', 'posts', 'actors', 'root_known', 'memberActors', 'authorHops'], [
    ['1', '9.000000e-2', uri(M1, 'jan1'), M1, '2026-01', '2', '12', '1', '8', '1'],
    ['2', '8.000000e-2', uri(M2, 'long'), M2, '2026-02', '2', '11', '1', '7', '1'],
    ['3', '7.000000e-2', uri(O3, 'x'), O3, '2026-01', '1', '9', '0', '6', '-'],
    ['4', '6.000000e-2', uri(O6, 'feb'), O6, '2026-02', '2', '8', '0', '5', '2'],
    ['5', '5.000000e-2', uri(M2, 'long'), M2, '2026-01', '1', '6', '1', '4', '1'],
    ['6', '4.000000e-2', uri(O4, 'show'), O4, '2026-01', '1', '8', '0', '5', '2'],
    ['7', '3.500000e-2', uri(O2, 'a'), O2, '2026-02', '1', '7', '0', '4', '-'],
    ['8', '3.000000e-2', uri(O5, 'l'), O5, '2026-01', '1', '7', '0', '4', '-'],
    ['9', '2.000000e-2', uri(O7, 'gone'), O7, '2026-01', '1', '6', '0', '3', '-'],
    ['10', '1.000000e-2', uri(M1, 'feb2'), M1, '2026-02', '1', '5', '1', '3', '1'],
  ]))))
  writeFileSync(join(R, 'posts.tsv'), tsv(...featuredCols(['rank', 'score', 'uri', 'author', 'month', 'actors', 'replies', 'quotes', 'reposts', 'likes', 'thread_root', 'text_known'], [
    ['1', '5.000000e-2', uri(M1, 'jan1'), M1, '2026-01', '5', '1', '0', '1', '3', uri(M1, 'jan1'), '1'],
  ])))
  writeFileSync(join(R, 'outside-threads.tsv'), tsv(...mr(featuredCols(['rank', 'score', 'root', 'author', 'month', 'posts', 'memberActors', 'authorHops', 'authorTrustRank', 'root_known'], [
    ['1', '3.000000e-2', uri(O1, 'a'), O1, '2026-01', '1', '5', '2', '40', '1'],
    ['2', '2.000000e-2', uri(O1, 'a'), O1, '2026-02', '1', '4', '2', '40', '1'],
  ]))))
  writeFileSync(join(R, 'outside.tsv'), tsv(...featuredCols(['rank', 'score', 'uri', 'author', 'month', 'memberActors', 'replies', 'quotes', 'reposts', 'likes', 'thread_root', 'authorHops', 'authorTrustRank', 'text_known'], [
    ['1', '3.000000e-2', uri(O1, 'a'), O1, '2026-01', '5', '1', '0', '1', '3', uri(O1, 'a'), '2', '40', '0'],
  ])))
  return { root, R, Y: join(root, 'year'), membership: join(root, 'membership.json') }
}

function testConfig() {
  const c = structuredClone(loadConfig())
  c.optOut.accounts = [O2]
  return c
}

const read = (dir) => {
  const out = {}
  const walk = (d) => { for (const e of readdirSync(d, { withFileTypes: true })) { const p = join(d, e.name); if (e.isDirectory()) walk(p); else out[p.slice(dir.length + 1)] = readFileSync(p, 'utf8') } }
  walk(dir)
  return out
}
const outputs = (dir) => Object.fromEntries(Object.entries(read(dir)).filter(([f]) => !f.startsWith('.cache')))
const json = (p) => JSON.parse(readFileSync(p, 'utf8'))
const run = (F, o = {}) => buildYear({ rankDir: F.R, out: F.Y, membership: F.membership, perMonth: 10, outsidePerMonth: 5, sleep: async () => {}, config: testConfig(), ledgerDir: null, env: {}, now: NOW, ...o })

test('year: two months, a thread in both listed once, every refusal reason counted and never listed', async () => {
  const F = fixtures()
  const app = fakeAppView()
  const r = await run(F, { fetchImpl: app.fetchImpl })
  const L = join(F.Y, 'lanes')
  for (const f of ['2026-01.trust.json', '2026-01.trust.md', '2026-01.outside.json', '2026-01.outside.md', '2026-02.trust.json', '2026-02.trust.md', '2026-02.outside.json', '2026-02.outside.md', 'year.md', 'year.json']) assert.ok(existsSync(join(L, f)), f)

  const jan = json(join(L, '2026-01.trust.json'))
  const feb = json(join(L, '2026-02.trust.json'))
  assert.equal(jan.format, 'late-cluster-lane/1')
  assert.deepEqual([jan.lane, jan.month, jan.window], ['trust', '2026-01', '2026-01'])
  // January: jan1 listed; the long thread ranked higher in February, so it is noted here.
  assert.deepEqual(jan.entries.map((e) => [e.rank, e.monthRank, e.threadRank, e.id.slice(0, 2)]), [[1, 1, 1, 'x-']])
  assert.equal(jan.entries[0].file, `skeletons/${jan.entries[0].id}.json`)
  assert.deepEqual(jan.counts.refused, { excluded: 1, consent: 1, aboutShow: 1, notFound: 1, budget: 0, unchecked: 0, sameStory: 0 })
  assert.equal(jan.counts.elsewhere, 1)
  assert.equal(jan.elsewhere.length, 1)
  assert.equal(jan.elsewhere[0].listedIn, '2026-02')
  assert.equal(jan.elsewhere[0].monthRank, 3)
  // February: the long thread listed (thread 1 of the month), the gone replier's thread unchecked,
  // the opted-out author excluded before any request.
  const long = feb.entries.find((e) => e.root.uri === uri(M2, 'long'))
  assert.ok(long, 'the long thread is listed in February')
  assert.equal(long.monthRank, 1)
  assert.equal(jan.elsewhere[0].id, long.id)
  assert.equal(feb.counts.refused.unchecked, 1, 'an account in the thread whose profile could not be read: fail closed')
  assert.equal(feb.counts.refused.excluded, 1)
  assert.equal(feb.counts.refused.sameStory, 1, 'the quote of the long thread is the same story')
  assert.equal(feb.entries.length, 1)
  assert.deepEqual(feb.skeletons, feb.entries.map((e) => e.id))

  // Outside: the same thread in both months, listed in January (the higher score at the same place).
  const oj = json(join(L, '2026-01.outside.json'))
  const of = json(join(L, '2026-02.outside.json'))
  assert.equal(oj.entries.length, 1)
  assert.equal(oj.entries[0].outsideCluster, true)
  assert.equal(oj.entries[0].root.small, true, 'the small-account flag from the profile (120 followers)')
  assert.equal(of.entries.length, 0)
  assert.equal(of.counts.elsewhere, 1)
  assert.equal(of.elsewhere[0].listedIn, '2026-01')

  // The skeletons, by the scraper's code, with their index and by-post map in the existing formats.
  const sk = json(join(F.Y, long.file))
  assert.equal(sk.format, 'late-cluster-skeleton/1')
  assert.equal(sk.rank, null)
  assert.equal(sk.month, '2026-02')
  assert.ok(sk.posts.some((p) => p.text === 'still going in February'), 'exact text')
  const ix = json(join(F.Y, 'skeletons', 'index.json'))
  assert.equal(ix.format, 'late-cluster-skeletons/1')
  assert.deepEqual(ix.skeletons.map((x) => x.id).sort(), [...new Set([...jan.skeletons, ...feb.skeletons, ...oj.skeletons])].sort())
  assert.ok(ix.skeletons.every((x) => x.file === `skeletons/${x.id}.json` && existsSync(join(F.Y, x.file))))
  assert.ok(ix.lanes.includes('lanes/2026-02.outside.json'))
  const bp = json(join(F.Y, 'skeletons', 'by-post.json'))
  assert.equal(bp[uri(M2, 'long')], long.id)

  // The rule: the month, as-of-the-fetch counts, deleted threads gone, and the factors in force that month.
  const janMd = readFileSync(join(L, '2026-01.trust.md'), 'utf8')
  const febMd = readFileSync(join(L, '2026-02.trust.md'), 'utf8')
  assert.match(janMd, /^# Lane: trust \(2026-01\)/)
  assert.match(janMd, /for 2026-01/)
  assert.match(janMd, /from the cluster as it was in 2026-01/)
  assert.match(janMd, /as of the fetch, not as of 2026-01/)
  assert.match(janMd, /deleted since is gone/)
  assert.match(janMd, /none had been featured as of 2026-02-01/)
  assert.match(febMd, /times 0\.75 for the guests of the latest aired episode \(1 account\), times 0\.875 for those of the episode before \(2 accounts\)/)
  assert.doesNotMatch(febMd, /times 0\.5\b/)
  assert.match(janMd, /listed in 2026-02 \(trust\)/)
  assert.match(readFileSync(join(L, '2026-01.outside.md'), 'utf8'), /did not ask to be looked at/)
  // The footer gives every reason with the JSON's numbers.
  assert.match(janMd, /Not listed: 1 excluded .*, 1 for consent .*, 1 about the show .*, 1 not found, 0 not fetched.*, 0 not checked.*, 0 the same story/)

  // year.md: per month the counts, refusals by reason, bytes and estimated tokens, and the window.
  const y = json(join(L, 'year.json'))
  const toc = readFileSync(join(L, 'year.md'), 'utf8')
  assert.match(toc, /\| 2026-01 \| 2026-01-01 to 2026-02-01 \| 1 of 6 \| 1 of 1 \| 1 \| excluded 1, consent 1, aboutShow 1, notFound 1 \|/)
  assert.match(toc, /\| 2026-02 \| 2026-02-01 to 2026-03-01 \| 1 of 4 \| 0 of 1 \| 1 \| excluded 1, unchecked 1, sameStory 1 \|/)
  assert.match(toc, /tokens \(estimate\)/)
  assert.match(toc, /the year-end episode's research \(the owner's ruling, 7 December 2026\)/)
  const m1 = y.months[0]
  const bytesOf = (...f) => f.reduce((n, p) => n + statSync(join(F.Y, p)).size, 0)
  assert.equal(m1.mdBytes, bytesOf('lanes/2026-01.trust.md', 'lanes/2026-01.outside.md'))
  assert.equal(m1.skeletonBytes, bytesOf(...[...new Set([...jan.skeletons, ...oj.skeletons])].map((id) => `skeletons/${id}.json`)))
  assert.equal(m1.tokensEstimate, tokensEstimate(m1.mdBytes + m1.skeletonBytes))

  // No actor's identity and no refused author anywhere in what was written.
  const out = outputs(F.Y)
  assert.ok(Object.keys(out).length >= 14, Object.keys(out).join(' '))
  for (const [f, text] of Object.entries(out)) {
    for (const d of [ACTOR, NAME[ACTOR], S, O2, NAME[O2], O3, NAME[O3], O4, O5, O7, GONE, O6]) assert.ok(!text.includes(d), `${f} names ${d}`)
  }
  // Requests: 9 threads (the opted-out one never asked), then profiles; never the opted-out account.
  assert.equal(app.requested.filter((u) => u.includes('getPostThread')).length, 9)
  assert.ok(!app.requested.some((u) => u.includes(encodeURIComponent(O2))), 'an opted-out account is never asked about')
  assert.ok(app.requested.every((u) => u.startsWith('https://public.api.bsky.app/xrpc/')))
  assert.equal(r.requests, app.requested.length)
})

test('year: a second run resumes from the cache with no request, byte-identical; old profiles are read again', async () => {
  const F = fixtures()
  await run(F, { fetchImpl: fakeAppView().fetchImpl })
  const first = outputs(F.Y)
  const app = fakeAppView()
  const r = await run(F, { fetchImpl: app.fetchImpl })
  assert.equal(app.requested.length, 0, app.requested.join('\n'))
  assert.equal(r.requests, 0)
  assert.deepEqual(outputs(F.Y), first)
  // A day later the profiles are read again, fresh; the threads still come from the cache.
  const later = fakeAppView()
  await run(F, { fetchImpl: later.fetchImpl, now: NOW + 25 * 3600_000 })
  assert.ok(later.requested.length > 0)
  assert.ok(later.requested.every((u) => u.includes('getProfiles')), later.requested.join('\n'))
  assert.deepEqual(outputs(F.Y), first)
})

test('year: the dry run plans the budget and a real run over it refuses to start unless forced', async () => {
  const F = fixtures()
  const app = fakeAppView()
  const plan = await run(F, { fetchImpl: app.fetchImpl, dryRun: true, maxRequests: 5 })
  assert.equal(app.requested.length, 0)
  assert.ok(!existsSync(F.Y), 'nothing written')
  assert.equal(plan.months, 2)
  assert.equal(plan.threadsConsidered, 12)
  assert.equal(plan.threadsListedElsewhere, 2)
  assert.equal(plan.refusedBeforeFetching, 1, 'the opted-out author')
  assert.equal(plan.threadsToFetch, 9)
  assert.equal(plan.threadRequests, 9)
  assert.equal(plan.profileBatches, Math.ceil((5 * 9) / 25))
  assert.equal(plan.totalRequests, 9 + 2)
  assert.equal(plan.overBudget, true)
  assert.deepEqual(plan.perMonth['2026-01'], { trust: 6, outside: 1, toFetch: 6 })

  await assert.rejects(run(F, { fetchImpl: app.fetchImpl, maxRequests: 5 }), (e) => e instanceof LanesError && /over --max-requests 5/.test(e.message))
  assert.equal(app.requested.length, 0, 'refused before any request')

  // Forced: the best of each month within the budget, the rest counted as the budget's.
  const forced = await run(F, { fetchImpl: app.fetchImpl, maxRequests: 5, force: true })
  assert.ok(forced.requests <= 5)
  const refusedBudget = ['2026-01', '2026-02'].flatMap((m) => ['trust', 'outside'].map((l) => json(join(F.Y, 'lanes', `${m}.${l}.json`)).counts.refused.budget)).reduce((a, b) => a + b, 0)
  assert.ok(refusedBudget >= 3, `budget refusals: ${refusedBudget}`)
  assert.equal(json(join(F.Y, 'lanes', '2026-01.trust.json')).entries[0]?.monthRank, 1, 'the best of the month first')

  // The plan after: what is cached costs nothing, and the profiles of cached threads are counted exactly.
  const again = await run(F, { fetchImpl: app.fetchImpl, dryRun: true })
  assert.ok(again.threadsCached >= 1)
  assert.equal(again.threadRequests, again.threadsToFetch - again.threadsCached)
})

test('year: a profile that cannot be read fails closed, and nothing is listed', async () => {
  const F = fixtures()
  await run(F, { fetchImpl: fakeAppView({ profilesFail: true }).fetchImpl })
  const L = join(F.Y, 'lanes')
  for (const m of ['2026-01', '2026-02']) {
    for (const l of ['trust', 'outside']) {
      const slice = json(join(L, `${m}.${l}.json`))
      assert.equal(slice.entries.length, 0, `${m} ${l}`)
    }
  }
  const y = json(join(L, 'year.json'))
  assert.equal(y.totals.listed, 0)
  assert.ok(y.totals.refused.unchecked >= 4, JSON.stringify(y.totals.refused))
  assert.equal(json(join(F.Y, 'skeletons', 'index.json')).skeletons.length, 0)
})

test('year: deterministic: a fresh folder from the same cache gives the same files', async () => {
  const A = fixtures()
  const B = fixtures()
  await run(A, { fetchImpl: fakeAppView().fetchImpl })
  await run(B, { fetchImpl: fakeAppView().fetchImpl })
  const strip = (o, root) => JSON.stringify(o).split(root).join('<root>')
  assert.equal(strip(outputs(A.Y), A.root), strip(outputs(B.Y), B.root))
})

test('year: trust:size works on the year folder, per month and in total', async () => {
  const F = fixtures()
  await run(F, { fetchImpl: fakeAppView().fetchImpl })
  const r = sizeReport(F.Y)
  assert.equal(r.format, 'late-cluster-lane-sizes-year/1')
  assert.deepEqual(r.months.map((m) => m.month), ['2026-01', '2026-02'])
  const y = json(join(F.Y, 'lanes', 'year.json'))
  for (const [i, m] of r.months.entries()) {
    assert.equal(m.mdBytes, y.months[i].mdBytes)
    assert.equal(m.skeletonBytes, y.months[i].skeletonBytes)
    assert.equal(m.tokensEstimate, tokensEstimate(m.mdBytes + m.skeletonBytes))
    assert.equal(m.missingSkeletons, 0)
  }
  const files = readdirSync(join(F.Y, 'skeletons')).filter((f) => f.startsWith('x-'))
  assert.equal(r.totals.skeletons, files.length)
  assert.equal(r.totals.skeletonBytes, files.reduce((n, f) => n + statSync(join(F.Y, 'skeletons', f)).size, 0))
  assert.match(renderSize(r), /2026-02/)
  assert.match(renderSize(r), /tokens \(estimate\)/)
  const cli = spawnSync(process.execPath, [join(BIN, 'size.mjs'), '--digest', F.Y, '--json'], { encoding: 'utf8' })
  assert.equal(cli.status, 0, cli.stderr)
  assert.deepEqual(JSON.parse(cli.stdout), JSON.parse(JSON.stringify(r)))
})

test('year: the command line: dry run, a weekly rank refused, bad arguments', async () => {
  const F = fixtures()
  const base = [join(BIN, 'lanes.mjs'), '--rank', F.R, '--out', F.Y]
  const dry = spawnSync(process.execPath, [...base, '--dry-run', '--max-requests', '5', '--membership', F.membership], { encoding: 'utf8' })
  assert.equal(dry.status, 0, dry.stderr)
  assert.match(dry.stdout, /dry run, nothing fetched or written/)
  assert.match(dry.stdout, /2026-01: 6 trust, 1 outside, 6 threads to fetch/)
  assert.match(dry.stdout, /over the budget/)
  assert.ok(!existsSync(F.Y))
  // Over the budget, a real run refuses (exit 1) before any request (the client would fail offline anyway).
  const real = spawnSync(process.execPath, [...base, '--max-requests', '5'], { encoding: 'utf8' })
  assert.equal(real.status, 1)
  assert.match(real.stderr, /over --max-requests 5/)
  for (const bad of [[join(BIN, 'lanes.mjs'), '--rank', F.R], [...base, '--top', '3'], [...base, '--from', '2026-1'], [join(BIN, 'lanes.mjs'), '--digest', F.root, '--rank', F.R, '--per-month', '3']]) {
    assert.equal(spawnSync(process.execPath, bad, { encoding: 'utf8' }).status, 2, bad.join(' '))
  }
  // A rank of one window is not a year.
  const meta = json(join(F.R, 'rank.json'))
  writeFileSync(join(F.R, 'rank.json'), JSON.stringify({ ...meta, window: { kind: 'range', start: 'a', end: 'b' } }))
  await assert.rejects(run(F, { fetchImpl: fakeAppView().fetchImpl, dryRun: true }), /needs trust rank --all-months/)
})

test('year: monthRank is derivable from the file order; the column, when written, gives the same lanes', async () => {
  const A = fixtures()
  const B = fixtures({ monthRank: false })
  assert.match(readFileSync(join(A.R, 'threads.tsv'), 'utf8').split('\n')[0], /\tmonthRank$/)
  await run(A, { fetchImpl: fakeAppView().fetchImpl })
  await run(B, { fetchImpl: fakeAppView().fetchImpl })
  const strip = (o, root) => JSON.stringify(o).split(root).join('<root>')
  assert.equal(strip(outputs(A.Y), A.root), strip(outputs(B.Y), B.root))
})

test('year: year.md says which months have a shortened trust window', async () => {
  const F = fixtures()
  await run(F, { fetchImpl: fakeAppView().fetchImpl })
  const L = join(F.Y, 'lanes')
  const y = json(join(L, 'year.json'))
  assert.deepEqual(y.trustWindow, { windowDays: 90, logStarts: '2025-12-20T00:00:00Z', shortened: [{ month: '2026-01', days: 43 }] })
  assert.deepEqual(y.months.map((m) => [m.month, m.trustWindowDays, m.trustWindowShortened]), [['2026-01', 43, true], ['2026-02', 90, false]])
  const toc = readFileSync(join(L, 'year.md'), 'utf8')
  assert.match(toc, /the trust log starts on 2025-12-20, so one month rests on a shortened window: 2026-01 \(43 of 90 days\)\. Their rankings rest on fewer interactions and are thinner/)
  // --from past the short month: nothing to say but the full window.
  const G = fixtures()
  await run(G, { fetchImpl: fakeAppView().fetchImpl, from: '2026-02' })
  assert.match(readFileSync(join(G.Y, 'lanes', 'year.md'), 'utf8'), /every month's trust rests on the full 90 days/)
})

test('year: the featured rule says which as-of the rank used, and that the look back uses now', async () => {
  // As of each month's end (the rank's default): the rule says so, and names the look-back setting.
  const F = fixtures()
  await run(F, { fetchImpl: fakeAppView().fetchImpl })
  const janMd = readFileSync(join(F.Y, 'lanes', '2026-01.trust.md'), 'utf8')
  assert.match(janMd, /as of the end of this month, so an episode aired later lowers nothing here/)
  assert.match(janMd, /a look back made today is ranked with trust rank --featured-as-of now/)
  // As of now: one ledger for every month, said in every month's rule.
  const N = fixtures({ featured: { asOfMode: 'now', asOfModeFrom: '--featured-as-of', perMonth: false, asOf: { time: '2026-12-06T00:00:00Z' }, byMonth: null } })
  assert.equal(json(join(N.R, 'rank.json')).featured.byMonth, undefined)
  await run(N, { fetchImpl: fakeAppView().fetchImpl })
  for (const m of ['2026-01', '2026-02']) {
    const md = readFileSync(join(N.Y, 'lanes', `${m}.trust.md`), 'utf8')
    assert.match(md, /as of 2026-12-06, the ledger as it stood when the ranking was made \(trust rank --featured-as-of now\), so every episode aired by then counts, in this month as in every other: times 0\.75 for the guests of the latest aired episode/)
    assert.doesNotMatch(md, /made before the rule was evaluated month by month/)
    assert.doesNotMatch(md, /as of the end of this month/)
  }
})
