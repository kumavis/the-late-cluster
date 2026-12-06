// trust:lanes and trust:size on fixtures in the shapes the scraper and `trust rank` write, against a
// mocked AppView (the scraper's own client with a fake fetch). Node builtins only; no network, no cargo.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, existsSync, statSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { loadConfig } from '../../scraper/src/config.js'
import { buildLanes } from '../lib/lanes.mjs'
import { sizeReport, renderSize, tokensEstimate } from '../lib/size.mjs'

const BIN = fileURLToPath(new URL('../bin/', import.meta.url))
const did = (k) => `did:plc:lanes${k.repeat(19).slice(0, 19)}`
const S = did('s'); const M1 = did('a'); const M2 = did('b'); const ACTOR = did('z')
const O1 = did('o'); const O2 = did('p'); const O3 = did('q'); const O4 = did('r'); const O5 = did('t'); const O6 = did('u')
const NAME = { [S]: 'seed', [M1]: 'member-one', [M2]: 'member-two', [ACTOR]: 'quiet-actor', [O1]: 'outsider', [O2]: 'opted', [O3]: 'logged-out', [O4]: 'fan', [O5]: 'labelled', [O6]: 'replier' }
const handle = (d) => `${NAME[d]}.example.test`
const uri = (d, k) => `at://${d}/app.bsky.feed.post/${k}`
const START = '2026-11-27T00:00:00.000Z'
const END = '2026-12-04T00:00:00.000Z'
const LABEL = '2026-11-27T0000Z_2026-12-04T0000Z'

/** A PostView as the AppView returns it. */
function view(d, k, o = {}) {
  const at = o.at ?? '2026-11-29T12:00:00.000Z'
  return {
    uri: uri(d, k), cid: 'c', author: { did: d, handle: handle(d), displayName: NAME[d], labels: o.authorLabels ?? [] },
    record: { $type: 'app.bsky.feed.post', text: o.text ?? `a post by ${NAME[d]} about synth patches`, createdAt: at, ...(o.reply ? { reply: { root: { uri: o.reply }, parent: { uri: o.reply } } } : {}) },
    indexedAt: at, likeCount: o.likes ?? 5, repostCount: 1, replyCount: 1, quoteCount: 0, labels: (o.labels ?? []).map((val) => ({ val })),
  }
}

// The threads the AppView serves: each root with one reply by an outsider who is not a member.
const THREADS = {
  [uri(M2, 'old')]: { root: view(M2, 'old', { text: 'the modular rack I finished last spring, all hand-wired', at: '2026-06-01T10:00:00.000Z' }), replies: [view(O6, 'r1', { reply: uri(M2, 'old'), text: 'the wiring is so tidy', at: '2026-06-01T11:00:00.000Z' })] },
  [uri(O1, 'a')]: { root: view(O1, 'a', { text: 'I mapped every tram stop in the city to a chord progression' }), replies: [view(M1, 'r2', { reply: uri(O1, 'a'), text: 'this is wonderful', at: '2026-11-29T13:00:00.000Z' })] },
  [uri(O3, 'x')]: { root: view(O3, 'x', { text: 'a long post about my garden and its many tomatoes' }), replies: [] },
  [uri(O4, 'show')]: { root: view(O4, 'show', { text: 'watched The Late Cluster last night, the crow bit got me' }), replies: [] },
  [uri(O5, 'l')]: { root: view(O5, 'l', { text: 'something labelled', labels: ['porn'] }), replies: [] },
  [uri(O6, 'late')]: { root: view(O6, 'late', { text: 'a thread the budget never reaches' }), replies: [] },
}

function fakeAppView({ noUnauth = [O3] } = {}) {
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
      return ok({ profiles: u.searchParams.getAll('actors').filter((a) => NAME[a]).map((a) => ({ did: a, handle: handle(a), displayName: NAME[a], description: 'synths and trams', followersCount: a === O1 ? 120 : 1000, labels: noUnauth.includes(a) ? [{ val: '!no-unauthenticated' }] : [] })) })
    }
    return new Response(JSON.stringify({ error: 'MethodNotImplemented' }), { status: 501 })
  }
  return { fetchImpl, requested }
}

const tsv = (head, rows) => [head.join('\t'), ...rows.map((r) => r.join('\t'))].join('\n') + '\n'
/** trust rank's columns since the featured rule: rawScore and featuredFactor after score. */
const featuredCols = (head, rows) => {
  const i = head.indexOf('score') + 1
  return [[...head.slice(0, i), 'rawScore', 'featuredFactor', ...head.slice(i)], rows.map((r) => [...r.slice(0, i), r[i - 1], '1', ...r.slice(i)])]
}

/** A scrape folder and a rank folder. */
function fixtures() {
  const root = mkdtempSync(join(tmpdir(), 'trust-lanes-'))
  const D = join(root, 'digest')
  const R = join(root, 'rank')
  for (const d of [join(D, 'skeletons'), join(D, 'lanes'), R]) mkdirSync(d, { recursive: true })
  writeFileSync(join(D, 'digest.json'), JSON.stringify({ format: 'late-cluster-digest/1', window: { label: LABEL, kind: 'range', start: START, end: END }, members: [] }))
  writeFileSync(join(D, 'membership.json'), JSON.stringify({ format: 'late-cluster-membership/1', seeds: [{ did: S, handle: handle(S) }], members: [{ did: M1 }, { did: M2 }, { did: ACTOR }] }))
  const skPost = { uri: uri(M1, 'd1'), url: 'https://bsky.app/x', handle: handle(M1), time: START, text: 'the digest already has this one', hasText: true, author: { did: M1, handle: handle(M1), member: true, small: false, followers: 900 }, counts: { likes: 9 } }
  const skel = { format: 'late-cluster-skeleton/1', id: 's-digest0001', rank: 3, window: LABEL, kind: 'thread', headline: 'the digest already has this one', lanes: [{ lane: 'talk', why: 'a conversation' }], stats: { posts: 4 }, reach: { score: 80 }, marks: { postsMarked: 0, leadMarked: false, topics: {}, consentMarked: 0, repostNoted: 0 }, excluded: null, context: [], posts: [skPost] }
  writeFileSync(join(D, 'skeletons', 's-digest0001.json'), JSON.stringify(skel, null, 1) + '\n')
  writeFileSync(join(D, 'skeletons', 's-other00002.json'), JSON.stringify({ ...skel, id: 's-other00002', rank: 1, posts: [{ ...skPost, uri: uri(M1, 'd2'), text: 'x'.repeat(4000) }] }) + '\n')
  writeFileSync(join(D, 'skeletons', 'index.json'), JSON.stringify({ format: 'late-cluster-skeletons/1', window: { label: LABEL }, counts: { written: 2 }, lanes: ['lanes/talk.json'], skeletons: [{ id: 's-other00002', rank: 1, lanes: ['talk'], excluded: false, file: 'skeletons/s-other00002.json' }, { id: 's-digest0001', rank: 3, lanes: ['talk'], excluded: false, file: 'skeletons/s-digest0001.json' }] }))
  writeFileSync(join(D, 'skeletons', 'by-post.json'), JSON.stringify({ [uri(M1, 'd1')]: 's-digest0001', [uri(M1, 'd2')]: 's-other00002' }) + '\n')
  writeFileSync(join(D, 'lanes', 'talk.json'), JSON.stringify({ format: 'late-cluster-lane/1', lane: 'talk', window: LABEL, rule: 'talk', skeletons: ['s-other00002', 's-digest0001'], entries: [{ rank: 1, id: 's-other00002', line: 'a', score: 2 }, { rank: 2, id: 's-digest0001', line: 'b', score: 1 }] }) + '\n')
  writeFileSync(join(D, 'lanes', 'talk.md'), '# Lane: talk\n\n1. a\n2. b\n')
  writeFileSync(join(R, 'rank.json'), JSON.stringify({ format: 'late-cluster-trust-rank/1', label: LABEL, window: { kind: 'range', start: '2026-11-27T00:00:00Z', end: '2026-12-04T00:00:00Z' }, seeds: [S, ACTOR], outside: { limits: { minMemberActors: 3, maxPerAuthor: 2, minHops: 0, top: 300 } } }))
  writeFileSync(join(R, 'threads.tsv'), tsv(...featuredCols(['rank', 'score', 'root', 'author', 'month', 'posts', 'actors', 'root_known', 'memberActors', 'authorHops'], [
    ['1', '9.000000e-2', uri(M1, 'd1'), M1, '2026-11', '3', '12', '1', '8', '1'],
    ['2', '8.000000e-2', uri(M2, 'old'), M2, '2026-11', '1', '10', '1', '7', '1'],
    ['3', '7.000000e-2', uri(O3, 'x'), O3, '2026-11', '1', '9', '0', '6', '-'],
    ['4', '6.000000e-2', uri(O4, 'show'), O4, '2026-11', '1', '8', '0', '5', '2'],
    ['5', '5.000000e-2', uri(O5, 'l'), O5, '2026-11', '1', '7', '0', '4', '-'],
    ['6', '4.000000e-2', uri(O6, 'late'), O6, '2026-11', '1', '6', '0', '3', '-'],
  ])))
  writeFileSync(join(R, 'posts.tsv'), tsv(...featuredCols(['rank', 'score', 'uri', 'author', 'month', 'actors', 'replies', 'quotes', 'reposts', 'likes', 'thread_root', 'text_known'], [
    ['1', '5.000000e-2', uri(M1, 'd1'), M1, '2026-11', '5', '1', '0', '1', '3', uri(M1, 'd1'), '1'],
  ])))
  writeFileSync(join(R, 'outside-threads.tsv'), tsv(...featuredCols(['rank', 'score', 'root', 'author', 'month', 'posts', 'memberActors', 'authorHops', 'authorTrustRank', 'root_known'], [
    ['1', '3.000000e-2', uri(O1, 'a'), O1, '2026-11', '1', '5', '2', '40', '1'],
    ['2', '2.000000e-2', uri(O2, 'a'), O2, '2026-11', '1', '4', '-', '-', '0'],
  ])))
  writeFileSync(join(R, 'outside.tsv'), tsv(...featuredCols(['rank', 'score', 'uri', 'author', 'month', 'memberActors', 'replies', 'quotes', 'reposts', 'likes', 'thread_root', 'authorHops', 'authorTrustRank', 'text_known'], [
    ['1', '3.000000e-2', uri(O1, 'a'), O1, '2026-11', '5', '1', '0', '1', '3', uri(O1, 'a'), '2', '40', '0'],
  ])))
  return { root, D, R }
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

test('lanes: in the digest, fetched, refused for consent, about the show, opted out, and the budget', async () => {
  const { D, R } = fixtures()
  const before = read(D)
  const app = fakeAppView()
  const r = await buildLanes({ digestDir: D, rankDir: R, top: 6, outsideTop: 5, maxRequests: 6, fetchImpl: app.fetchImpl, sleep: async () => {}, config: testConfig(), ledgerDir: null, env: {} })

  const trust = JSON.parse(readFileSync(join(D, 'lanes', 'trust.json'), 'utf8'))
  assert.equal(trust.format, 'late-cluster-lane/1')
  assert.equal(trust.lane, 'trust')
  assert.equal(trust.window, LABEL)
  // 1: the digest's skeleton; 2: fetched (a member's older thread)
  assert.deepEqual(trust.entries.map((e) => [e.rank, e.id.slice(0, 2), e.inDigest]), [[1, 's-', true], [2, 'x-', false]])
  const [inDigest, fetched] = trust.entries
  assert.equal(inDigest.id, 's-digest0001')
  assert.equal(inDigest.storyRank, 3)
  assert.equal(inDigest.file, join('skeletons', 's-digest0001.json'))
  assert.deepEqual([inDigest.trustScore, inDigest.actors, inDigest.memberActors, inDigest.authorHops], [0.09, 12, 8, 1])
  assert.match(inDigest.line, /trust 0\.0900 from 12 accounts \(8 of the cluster\); 1 follow hop from the seeds; in the digest at story rank 3/)
  assert.equal(fetched.storyRank, null)
  assert.equal(fetched.outsideCluster, false, "a member's thread is not outside the cluster")
  assert.equal(fetched.file, join('trust', `${fetched.id}.json`))
  // 3: the author's fresh profile says !no-unauthenticated; 4: about the show; 5: a porn label; 6: past the budget
  assert.deepEqual(trust.counts.refused, { excluded: 1, consent: 1, aboutShow: 1, notFound: 0, budget: 1, sameStory: 0 })
  assert.deepEqual(trust.skeletons, trust.entries.map((e) => e.id))

  const outside = JSON.parse(readFileSync(join(D, 'lanes', 'outside.json'), 'utf8'))
  assert.equal(outside.entries.length, 1, 'the opted-out author is not listed')
  assert.equal(outside.counts.refused.excluded, 1)
  const o = outside.entries[0]
  assert.equal(o.outsideCluster, true)
  assert.equal(o.root.small, true, 'the small-account flag comes from the fresh profile (120 followers)')
  assert.equal(o.authorHops, 2)
  assert.match(o.line, /trust 0\.0300 from 5 cluster accounts; 2 follow hops from the seeds; fetched apart from the digest; a small account; not by a member/)

  // The new skeletons, built by the scraper's code, under trust/ with their own index.
  const sk = JSON.parse(readFileSync(join(D, o.file), 'utf8'))
  assert.equal(sk.format, 'late-cluster-skeleton/1')
  assert.equal(sk.rank, null)
  assert.equal(sk.outsideCluster, true)
  assert.deepEqual(sk.lanes.map((l) => l.lane), ['outside'])
  assert.equal(sk.posts[0].text, 'I mapped every tram stop in the city to a chord progression', 'exact text')
  const ix = JSON.parse(readFileSync(join(D, 'trust', 'index.json'), 'utf8'))
  assert.equal(ix.format, 'late-cluster-skeletons/1')
  assert.deepEqual(ix.skeletons.map((x) => x.id).sort(), [fetched.id, o.id].sort())
  assert.deepEqual(ix.laneHints, { 's-digest0001': ['trust'] })
  const bp = JSON.parse(readFileSync(join(D, 'trust', 'by-post.json'), 'utf8'))
  assert.equal(bp[uri(O1, 'a')], o.id)

  // The .md opens with the rule in plain words.
  const md = readFileSync(join(D, 'lanes', 'outside.md'), 'utf8')
  assert.match(md, /^# Lane: outside/)
  assert.match(md, /did not ask to be looked at/)
  assert.match(readFileSync(join(D, 'lanes', 'trust.md'), 'utf8'), /What trust is: an EigenTrust score/)

  // Every file the digest had is byte-identical; only lanes/trust.*, lanes/outside.* and trust/ are new.
  const after = read(D)
  for (const [f, text] of Object.entries(before)) assert.equal(after[f], text, f)
  const added = Object.keys(after).filter((f) => !(f in before) && !f.startsWith('.cache')).sort()
  assert.deepEqual(added.filter((f) => !f.startsWith('trust/')), ['lanes/outside.json', 'lanes/outside.md', 'lanes/trust.json', 'lanes/trust.md'])

  // Who acted is never written: the actor in rank.json's seeds and the members file appears in no
  // file written. Nor does the opted-out author, the logged-out one, the show's fan or the labelled post.
  assert.ok(added.length >= 7, added.join(' '))
  for (const f of added) {
    for (const d of [ACTOR, NAME[ACTOR], O2, O3, O4, O5]) assert.ok(!after[f].includes(d), `${f} names ${d}`)
  }
  // Requests: the budget of 6 is spent on 5 thread fetches and one profile batch, read fresh.
  assert.equal(r.requests, 6)
  assert.ok(r.budgetExhausted)
  assert.ok(!app.requested.some((u) => u.includes(encodeURIComponent(O2))), 'an opted-out account is never asked about')
  assert.ok(app.requested.every((u) => u.startsWith('https://public.api.bsky.app/xrpc/')))
})

test('lanes: a second run is byte-identical, from the cache, with no request', async () => {
  const { D, R } = fixtures()
  const run = async (fetchImpl) => buildLanes({ digestDir: D, rankDir: R, top: 6, outsideTop: 5, fetchImpl, sleep: async () => {}, config: testConfig(), ledgerDir: null, env: {} })
  await run(fakeAppView().fetchImpl)
  const first = read(D)
  const app = fakeAppView()
  const r = await run(app.fetchImpl)
  const second = read(D)
  for (const f of Object.keys(first).filter((x) => !x.startsWith('.cache'))) assert.equal(second[f], first[f], f)
  // Threads come from the cache; profiles are always read fresh.
  assert.ok(app.requested.every((u) => u.includes('getProfiles')), app.requested.join('\n'))
  assert.equal(r.lanes.trust.counts.budget, undefined)
  assert.equal(r.lanes.trust.counts.refused.budget, 0, 'with the default budget, every thread is fetched')
})

test('lanes: --dry-run says how many requests and writes nothing', async () => {
  const { D, R } = fixtures()
  const before = read(D)
  const app = fakeAppView()
  const r = await buildLanes({ digestDir: D, rankDir: R, top: 6, outsideTop: 5, dryRun: true, fetchImpl: app.fetchImpl, config: testConfig(), ledgerDir: null, env: {} })
  assert.equal(app.requested.length, 0)
  assert.deepEqual(read(D), before)
  assert.equal(r.threadsToFetch, 6, 'every thread not in the digest and not opted out')
  assert.equal(r.threadRequests, 6)
  assert.equal(r.digestProfileRequests, 1)
  assert.deepEqual(r.lanes.trust, { considered: 6, inDigest: 1, toFetch: 5, refusedBeforeFetching: 0 })
  assert.deepEqual(r.lanes.outside, { considered: 2, inDigest: 0, toFetch: 1, refusedBeforeFetching: 1 })

  const cli = spawnSync(process.execPath, [join(BIN, 'lanes.mjs'), '--digest', D, '--rank', R, '--dry-run'], { encoding: 'utf8' })
  assert.equal(cli.status, 0, cli.stderr)
  assert.match(cli.stdout, /dry run, nothing fetched or written/)
  assert.match(cli.stdout, /thread fetches/)
  assert.deepEqual(read(D), before)
  assert.equal(spawnSync(process.execPath, [join(BIN, 'lanes.mjs'), '--digest', D], { encoding: 'utf8' }).status, 2)
  assert.equal(spawnSync(process.execPath, [join(BIN, 'lanes.mjs'), '--digest', D, '--rank', join(D, 'nowhere'), '--dry-run'], { encoding: 'utf8' }).status, 1)
})

test('lanes: a rank folder without --members gives an empty outside lane that says why', async () => {
  const { D, R } = fixtures()
  for (const f of ['outside.tsv', 'outside-threads.tsv']) writeFileSync(join(R, f), '')
  const { rmSync } = await import('node:fs')
  for (const f of ['outside.tsv', 'outside-threads.tsv']) rmSync(join(R, f))
  await buildLanes({ digestDir: D, rankDir: R, top: 1, outsideTop: 5, fetchImpl: fakeAppView().fetchImpl, sleep: async () => {}, config: testConfig(), ledgerDir: null, env: {} })
  const outside = JSON.parse(readFileSync(join(D, 'lanes', 'outside.json'), 'utf8'))
  assert.equal(outside.entries.length, 0)
  assert.match(outside.note, /without --members/)
  assert.match(readFileSync(join(D, 'lanes', 'outside.md'), 'utf8'), /Nothing in this window/)
})

test('size: per lane and in total, current lanes against trust lanes, tokens labelled an estimate', async () => {
  const { D, R } = fixtures()
  await buildLanes({ digestDir: D, rankDir: R, top: 6, outsideTop: 5, fetchImpl: fakeAppView().fetchImpl, sleep: async () => {}, config: testConfig(), ledgerDir: null, env: {} })
  const r = sizeReport(D)
  assert.deepEqual(r.lanes.map((l) => [l.lane, l.group]), [['outside', 'trust'], ['talk', 'current'], ['trust', 'trust']])
  const talk = r.lanes.find((l) => l.lane === 'talk')
  const bytes = (...p) => p.reduce((n, f) => n + statSync(join(D, f)).size, 0)
  assert.equal(talk.entries, 2)
  assert.equal(talk.skeletons, 2)
  assert.equal(talk.mdBytes, bytes('lanes/talk.md'))
  assert.equal(talk.skeletonBytes, bytes('skeletons/s-digest0001.json', 'skeletons/s-other00002.json'))
  assert.equal(talk.tokensEstimate, tokensEstimate(talk.mdBytes + talk.skeletonBytes))
  const trust = r.lanes.find((l) => l.lane === 'trust')
  const tr = JSON.parse(readFileSync(join(D, 'lanes', 'trust.json'), 'utf8'))
  assert.equal(trust.skeletons, tr.skeletons.length)
  assert.equal(trust.skeletonBytes, bytes(...tr.entries.map((e) => e.file)))
  assert.equal(trust.missingSkeletons, 0)
  // The trust group counts the digest skeleton it shares with talk once.
  const t = r.totals
  assert.equal(t.trust.skeletons, new Set([...tr.skeletons, ...JSON.parse(readFileSync(join(D, 'lanes', 'outside.json'), 'utf8')).skeletons]).size)
  assert.equal(t.current.skeletonBytes, talk.skeletonBytes)
  assert.equal(t.skeletonsFolder.bytes, bytes(...readdirSync(join(D, 'skeletons')).map((f) => join('skeletons', f))))
  assert.ok(t.trustFolder.files >= 3)
  assert.match(r.note, /estimate: bytes \/ 4/)
  const text = renderSize(r)
  assert.match(text, /tokens \(estimate\)/)
  assert.match(text, /current lanes/)
  assert.match(text, /trust lanes/)

  const cli = spawnSync(process.execPath, [join(BIN, 'size.mjs'), '--digest', D, '--json'], { encoding: 'utf8' })
  assert.equal(cli.status, 0, cli.stderr)
  assert.deepEqual(JSON.parse(cli.stdout), JSON.parse(JSON.stringify(r)))
  assert.equal(spawnSync(process.execPath, [join(BIN, 'size.mjs')], { encoding: 'utf8' }).status, 2)
  assert.equal(spawnSync(process.execPath, [join(BIN, 'size.mjs'), '--digest', join(D, 'nope')], { encoding: 'utf8' }).status, 1)
  assert.ok(existsSync(join(D, 'trust', 'index.json')))
})

test('lanes: every footer gives each refusal reason with the numbers its JSON holds', async () => {
  const { D, R } = fixtures()
  await buildLanes({ digestDir: D, rankDir: R, top: 6, outsideTop: 5, maxRequests: 6, fetchImpl: fakeAppView().fetchImpl, sleep: async () => {}, config: testConfig(), ledgerDir: null, env: {} })
  for (const lane of ['trust', 'outside']) {
    const j = JSON.parse(readFileSync(join(D, 'lanes', `${lane}.json`), 'utf8'))
    const footer = readFileSync(join(D, 'lanes', `${lane}.md`), 'utf8').trim().split('\n').at(-1)
    const words = { excluded: 'excluded', consent: 'for consent', aboutShow: 'about the show', notFound: 'not found', budget: 'not fetched', sameStory: 'the same story' }
    for (const [k, v] of Object.entries(j.counts.refused)) assert.match(footer, new RegExp(`(?:: |, )${v} ${words[k]}`), `${lane} ${k}: ${footer}`)
  }
  // The bug this guards: the opted-out author counted as excluded in outside.json was printed as "1 for consent".
  const outside = JSON.parse(readFileSync(join(D, 'lanes', 'outside.json'), 'utf8'))
  assert.deepEqual([outside.counts.refused.excluded, outside.counts.refused.consent], [1, 0])
  const md = readFileSync(join(D, 'lanes', 'outside.md'), 'utf8')
  assert.match(md, /Not listed: 1 excluded \(/)
  assert.match(md, /, 0 for consent \(/)
})
