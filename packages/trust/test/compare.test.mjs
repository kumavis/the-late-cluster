// The comparison and the seeds helper, on fixtures in the shapes the scraper and `trust rank`
// write. Node builtins only; nothing here runs cargo or touches the network.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { compare, loadDigest, loadRank, loadShow, spearman, authorOf, CompareError, REPO } from '../lib/compare.mjs'
import { seedSource, seedsFrom, seedsText } from '../lib/seeds.mjs'

const BIN = fileURLToPath(new URL('../bin/', import.meta.url))
const did = (k) => `did:plc:${k.repeat(24).slice(0, 24)}`
const S = did('s'); const M1 = did('a'); const M2 = did('b'); const M3 = did('c')
const N1 = did('n'); const OPT = did('o'); const R = did('r'); const Q = did('q')
const uri = (d, k) => `at://${d}/app.bsky.feed.post/${k}`
const SECRET = 'SECRET-TEXT-NEVER-PRINTED'
const START = '2026-11-27T00:00:00.000Z'
const END = '2026-12-04T00:00:00.000Z'

const post = (d, k, extra = {}) => ({ uri: uri(d, k), url: `https://bsky.app/x/${k}`, authorDid: d, handle: `${d.slice(8, 9)}.example`, text: SECRET, ...extra })

function digest() {
  return {
    format: 'late-cluster-digest/1',
    window: { label: '2026-11-27T0000Z_2026-12-04T0000Z', kind: 'range', start: START, end: END, source: 'since 003 aired (2026-11-27)', previousEpisode: { id: '003-x', aired: '2026-11-27' } },
    run: { generatedAt: '2026-12-04T01:00:00.000Z' },
    stats: { cluster: { seedList: [{ did: S, handle: 's.example', reason: 'followed by the show' }] }, posts: { window: 40 } },
    members: [
      { did: S, handle: 's.example', seed: true, rule: 'seed', followers: 100 },
      { did: M1, handle: 'a.example', seed: false, rule: 'r1', followers: 50 },
      { did: M2, handle: 'b.example', seed: false, rule: 'r1', followers: 50 },
      { did: M3, handle: 'c.example', seed: false, rule: 'r2', followers: 50 },
    ],
    authors: {
      [S]: { handle: 's.example', member: true },
      [M1]: { handle: 'a.example', member: true, featuredPrevious: 'spoke', timesFeatured: 1 },
      [M2]: { handle: 'b.example', member: true, featuredPrevious: null, featuredEarlier: null, timesFeatured: 0 },
      [M3]: { handle: 'c.example', member: true, timesFeatured: 0 },
      [R]: { handle: 'r.example', member: false, timesFeatured: 0 },
    },
    stories: [
      { id: 's-1111111111', rank: 1, kind: 'thread', headline: SECRET, anchor: { kind: 'thread', value: uri(M1, 'a') }, outOfBounds: null, stats: { posts: 2, members: 2 }, context: [], posts: [post(M1, 'a'), post(M2, 'b', { reply: { root: uri(M1, 'a'), parent: uri(M1, 'a') } })] },
      { id: 's-2222222222', rank: 2, aboutShow: true, movedTo: 'reviewers/about-show.json' },
      { id: 's-3333333333', rank: 3, kind: 'thread', headline: SECRET, anchor: { kind: 'thread', value: uri(M3, 'c') }, outOfBounds: { rule: 'R11', reasons: ['the lead post: redacted'] }, stats: { posts: 1, members: 1 }, context: [], posts: [post(M3, 'c')] },
      { id: 's-4444444444', rank: 4, kind: 'link', headline: SECRET, anchor: { kind: 'link', value: 'https://x.example/' }, outOfBounds: null, stats: { posts: 2, members: 1 }, context: [], posts: [post(R, 'r', { redacted: true }), post(M2, 'd')] },
      { id: 's-5555555555', rank: 5, kind: 'thread', headline: SECRET, anchor: { kind: 'thread', value: uri(M3, 'e') }, outOfBounds: null, stats: { posts: 1, members: 1 }, context: [], posts: [post(M3, 'e')] },
    ],
  }
}

const tsv = (head, rows) => [head.join('\t'), ...rows.map((r) => r.join('\t'))].join('\n') + '\n'
/** trust rank's columns since the featured rule: rawScore and featuredFactor after score. */
const featuredCols = (head, rows, factor = () => '1') => {
  const i = head.indexOf('score') + 1
  return [[...head.slice(0, i), 'rawScore', 'featuredFactor', ...head.slice(i)], rows.map((r) => [...r.slice(0, i), r[i - 1], factor(r), ...r.slice(i)])]
}
const FEATURED = { enabled: true, rule: 'x', lastFactor: 0.5, recovery: 0.5, roles: null, asOf: { time: '2026-12-04T00:00:00Z' }, airedEpisodes: ['e1', 'e2'], accountsDampened: 2, byFactor: [{ k: 1, factor: 0.5, accounts: 1 }, { k: 2, factor: 0.75, accounts: 1 }], ledgerHash: 'abc' }

function rankDir(root, { start = START, end = END, featured = FEATURED } = {}) {
  const dir = join(root, 'rank')
  mkdirSync(dir, { recursive: true })
  writeFileSync(join(dir, 'rank.json'), JSON.stringify({
    format: 'late-cluster-trust-rank/1', label: 'w', window: { kind: 'range', start: start.replace('.000', ''), end: end.replace('.000', ''), months: ['2026-11', '2026-12'] },
    likes: true, configHash: 'abc', seeds: [S], unfetchedShareMean: 0.12, counts: { postsScored: 9, threadsScored: 8, actionsCounted: 50 }, warnings: [],
    ...(featured ? { featured } : {}),
  }))
  writeFileSync(join(dir, 'accounts.tsv'), tsv(['rank', 'did', 'handle', 'trust', 'fetched', 'seed'], [
    ['1', N1, 'n1.example', '3.0e-1', 'no', '-'],
    ['2', S, 's.example', '2.0e-1', 'yes', 'yes'],
    ['3', OPT, 'gone.example', '1.5e-1', 'yes', '-'],
    ['4', M1, 'a.example', '1.0e-1', 'yes', '-'],
    ['5', M2, 'b.example', '5.0e-2', 'yes', '-'],
  ]))
  const th = ['rank', 'score', 'root', 'author', 'month', 'posts', 'actors', 'root_known']
  writeFileSync(join(dir, 'threads.tsv'), tsv(...featuredCols(th, [
    ['1', '9e-1', uri(N1, 'x'), N1, '2026-11', '1', '4', '0'],
    ['2', '8e-1', uri(M1, 'a'), M1, '2026-11', '2', '3', '1'],
    ['3', '7e-1', uri(OPT, 'o'), OPT, '2026-11', '1', '2', '0'],
    ['4', '6e-1', uri(M3, 'c'), M3, '2026-11', '1', '2', '0'],
    ['5', '5e-1', uri(R, 'r'), R, '2026-11', '1', '2', '0'],
    ['6', '4e-1', uri(M2, 'd'), M2, '2026-12', '1', '1', '0'],
    ['7', '3e-1', uri(Q, 'q'), Q, '2026-12', '1', '1', '0'],
  ], (r) => (r[3] === M1 ? '0.5' : '1'))))
  const ph = ['rank', 'score', 'uri', 'author', 'month', 'actors', 'replies', 'quotes', 'reposts', 'likes', 'thread_root', 'text_known']
  writeFileSync(join(dir, 'posts.tsv'), tsv(...featuredCols(ph, [
    ['1', '9e-1', uri(N1, 'x'), N1, '2026-11', '4', '1', '0', '1', '2', '-', '0'],
    ['2', '8e-1', uri(M2, 'b'), M2, '2026-11', '3', '0', '0', '1', '2', uri(M1, 'a'), '1'],
    ['3', '7e-1', uri(OPT, 'o'), OPT, '2026-11', '2', '0', '0', '0', '2', '-', '1'],
    ['4', '6e-1', uri(M3, 'c'), M3, '2026-11', '2', '0', '0', '0', '2', '-', '1'],
    ['5', '5e-1', uri(R, 'r'), R, '2026-11', '2', '0', '0', '0', '2', '-', '1'],
    ['6', '4e-1', uri(M2, 'd'), M2, '2026-12', '1', '0', '0', '0', '1', '-', '1'],
    ['7', '3e-1', uri(Q, 'q2'), Q, '2026-12', '1', '0', '0', '0', '1', uri(OPT, 'o'), '0'],
  ])))
  return dir
}

function world({ membership = null, rankWindow, byPost = null } = {}) {
  const root = mkdtempSync(join(tmpdir(), 'trust-compare-'))
  const d = join(root, 'weeks', 'w')
  mkdirSync(d, { recursive: true })
  writeFileSync(join(d, 'digest.json'), JSON.stringify(digest()))
  writeFileSync(join(d, 'posts.jsonl'), [post(M1, 'a'), post(Q, 'q', { aboutShow: true }), post(M2, 'z', { consent: ['replies to an excluded account'] })].map((p) => JSON.stringify(p)).join('\n') + '\n')
  if (membership) writeFileSync(join(d, 'membership.json'), JSON.stringify(membership))
  if (byPost) {
    mkdirSync(join(d, 'skeletons'))
    writeFileSync(join(d, 'skeletons', 'by-post.json'), JSON.stringify(byPost))
  }
  const optout = join(root, 'optout.json')
  writeFileSync(optout, JSON.stringify({ accounts: ['gone.example'] }))
  return { root, digestDir: d, rankDir: rankDir(root, rankWindow), optout }
}

const run = (w, extra = {}) => compare({ digest: loadDigest(w.digestDir), rank: loadRank(w.rankDir), optOut: JSON.parse(readFileSync(w.optout, 'utf8')), top: 3, ...extra })

test('spearman and at-uri authors', () => {
  assert.equal(spearman([[1, 1], [2, 2], [3, 3]]), 1)
  assert.equal(spearman([[1, 3], [2, 2], [3, 1]]), -1)
  assert.equal(spearman([[1, 10]]), null)
  assert.equal(spearman([[5, 2], [9, 7]]), 1, 'ranks are taken within the overlap')
  assert.equal(authorOf(uri(S, 'k')), S)
  assert.equal(authorOf('https://x'), null)
})

test('accounts: overlap, correlation, the strongest outsiders and the least trusted members', () => {
  const { json } = run(world())
  const a = json.accounts
  assert.equal(a.members, 4)
  assert.equal(a.overlap, 2, 'S and M1 in trust top 3 once the opted-out account is gone')
  assert.equal(a.overlapShare, 0.667)
  assert.equal(a.spearman, 1)
  assert.match(a.membershipScore, /not in the digest/)
  assert.deepEqual(a.strongestNotMembers.map((r) => r.did), [N1])
  assert.equal(a.strongestNotMembers[0].label, N1, 'known only by DID: printed as the DID')
  assert.equal(a.leastTrustedMembers[0].did, M3, 'not in the trust list at all comes first')
  assert.equal(a.leastTrustedMembers[0].trustRank, null)
  assert.equal(a.leastTrustedMembers[0].listed, false)
  assert.equal(a.membersNotInTrustList, 1)
  assert.deepEqual(a.leastTrustedMembers.slice(1).map((r) => [r.did, r.trustRank, r.listed]), [[M2, 4, true], [M1, 3, true], [S, 2, true]], 'then the lowest trust ranks')
  assert.equal(a.overlapAccounts.find((r) => r.did === S).seed, 'scraper+trust')
  assert.equal(json.withheld.accounts, 1)
})

// The first real run (6 December 2026): trust's top 30 were all members, every member had a
// trust rank, and the outsiders table said "(none)" under a heading promising members with no
// trust rank.
test('accounts: outsiders come from the whole trust list, and the least-trusted heading says what the rows are', () => {
  const w = world()
  writeFileSync(join(w.rankDir, 'accounts.tsv'), tsv(['rank', 'did', 'handle', 'trust', 'fetched', 'seed'], [
    ['1', S, 's.example', '5e-1', 'yes', 'yes'],
    ['2', M1, 'a.example', '4e-1', 'yes', '-'],
    ['3', M2, 'b.example', '3e-1', 'yes', '-'],
    ['4', OPT, 'gone.example', '2.5e-1', 'yes', '-'],
    ['5', M3, 'c.example', '2e-1', 'yes', '-'],
    ['6', N1, 'n1.example', '1e-1', 'no', '-'],
    ['7', Q, '-', '5e-2', 'no', '-'],
  ]))
  const { json, md } = run(w)
  const a = json.accounts
  assert.equal(a.overlap, 3, "trust's top 3 are all members")
  assert.deepEqual(a.strongestNotMembers.map((r) => [r.did, r.trustRank]), [[N1, 5], [Q, 6]], 'below the top N, ranked after the opt-out is removed')
  assert.equal(a.notMembersListed, 2)
  assert.equal(a.membersNotInTrustList, 0)
  assert.ok(a.leastTrustedMembers.every((r) => r.listed && r.trustRank != null))
  assert.deepEqual(a.leastTrustedMembers.map((r) => r.did), [M3, M2, M1, S])
  const section1 = md.slice(md.indexOf('## 1. Accounts'), md.indexOf('## 2. Stories'))
  assert.ok(!section1.includes('(none)'), section1)
  assert.ok(!/no trust rank/.test(md), 'the heading no longer promises rows without a trust rank')
  assert.match(md, /The members trust ranks lowest \(every member is in trust's 6 listed accounts/)
  assert.match(md, new RegExp(`\\| ${N1} \\| 5 \\| - \\| no \\|`))

  const { md: md2 } = run(world())
  assert.match(md2, /1 of 4 members are not in trust's 4 listed accounts: they come first, marked "not listed"/)
  assert.match(md2, /\| @c\.example \| not listed \| 4 \|/)
})

test('the show\'s own posts and the threads rooted on them are withheld on the trust side, and counted', () => {
  for (const show of [{ dids: [M1] }, { handles: ['A.example'] }]) {
    const { json, md } = run(world(), { show })
    assert.deepEqual(json.show.dids, [M1], JSON.stringify(show))
    assert.equal(json.withheld.showTrustThreads, 1, "M1's thread")
    assert.equal(json.withheld.showTrustPosts, 1, "M2's reply in M1's thread")
    assert.equal(json.withheld.trustThreads, 4, 'consent counts unchanged')
    assert.ok(!json.stories.trustThreads.some((r) => r.root === uri(M1, 'a')))
    assert.ok(!json.stories.trustPosts.some((r) => r.uri === uri(M2, 'b')))
    assert.equal(json.stories.scraperTop[0].trustThreadRank, null, 'the story no longer finds the show\'s thread')
    assert.match(md, /the show's own posts and threads rooted on them, 1 trust posts and 1 trust threads/)
  }
  const { json } = run(world(), { show: { dids: [N1] } })
  assert.ok(!json.accounts.strongestNotMembers.some((r) => r.did === N1), 'the show is not an outsider to look at')
})

test('loadShow: the show\'s DID from show.config.json, the way the scraper resolves it', () => {
  const root = JSON.parse(readFileSync(join(REPO, 'show.config.json'), 'utf8'))
  const show = loadShow()
  assert.ok(show.dids.includes(root.bluesky.did))
  assert.ok(show.handles.includes(root.bluesky.handle))
})

test('membership.json supplies the membership score and order when it is there', () => {
  const membership = { format: 'late-cluster-membership/1', seeds: [{ did: S }], members: [{ did: S, score: 1 }, { did: M1, score: 2 }, { did: M2, score: 9 }, { did: M3, score: 5 }] }
  const { json } = run(world({ membership }))
  assert.equal(json.accounts.membershipScore, 'membership.json')
  // seeds first, then by score: S, M2, M3, M1
  assert.equal(json.accounts.overlapAccounts.find((r) => r.did === M1).memberRank, 4)
  assert.equal(json.accounts.overlapAccounts.find((r) => r.did === M1).membershipScore, 2)
})

test('stories: matching by shared post or thread root, both directions, and what each alone found', () => {
  const { json } = run(world())
  const top = json.stories.scraperTop
  assert.deepEqual(top.map((r) => r.id), ['s-1111111111', 's-4444444444', 's-5555555555'], 'withheld stories are left out before the top is taken')
  assert.equal(top[0].trustThreadRank, 2)
  assert.equal(top[0].trustPostRank, 2, "M2's reply, by the thread root")
  assert.equal(top[1].trustThreadRank, 3)
  assert.equal(top[1].lead, uri(M2, 'd'), 'the redacted post is never the printed lead')
  assert.equal(top[2].trustThreadRank, null)
  const th = json.stories.trustThreads
  assert.deepEqual(th.map((r) => r.root), [uri(N1, 'x'), uri(M1, 'a'), uri(M2, 'd')])
  assert.equal(th[0].story, null)
  assert.deepEqual(th[1].story, { id: 's-1111111111', rank: 1 })
  assert.deepEqual(th[2].story, { id: 's-4444444444', rank: 4 })
  assert.deepEqual(json.onlyScraper.map((r) => r.id), ['s-5555555555'])
  assert.deepEqual(json.onlyTrust.map((r) => r.root), [uri(N1, 'x')])
  const [at10] = json.stories.overlapAt
  assert.equal(at10.storiesWithTrustTopK, 2)
  assert.equal(at10.trustThreadsInStoryTopK, 2)
  assert.equal(json.withheld.digestStories, 2)
  assert.equal(json.withheld.trustThreads, 4, "the opted-out author's, the withheld story's, the redacted post's and the one about the show")
  assert.equal(json.withheld.trustPosts, 4, '…and a post in the opted-out account\'s thread')
})

test('skeletons/by-post.json matches posts a story holds beyond the ones digest.json carries', () => {
  const { json } = run(world({ byPost: { [uri(N1, 'x')]: 's-5555555555', [uri(Q, 'q2')]: 's-3333333333' } }))
  const st5 = json.stories.scraperTop.find((r) => r.id === 's-5555555555')
  assert.equal(st5.trustThreadRank, 1)
  assert.deepEqual(json.stories.trustThreads[0].story, { id: 's-5555555555', rank: 5 })
  assert.deepEqual(json.onlyTrust, [])
})

test('concentration: top authors and the featured share, where the digest marks it', () => {
  const { json } = run(world())
  const c = json.concentration
  assert.equal(c.scraper.items, 3)
  assert.equal(c.scraper.top10, 1)
  assert.equal(c.scraper.featured, 1, 'M1 spoke in the previous episode')
  assert.equal(c.trust.featuredUnknown, 1, 'N1 is not in the digest')
  assert.deepEqual(c.scraper.repeated, [])
})

test('concentration: the featured rule trust ranked with is printed when rank.json has one', () => {
  const w = world()
  const { json, md } = run(w)
  assert.equal(json.trust.featured.lastFactor, 0.5)
  assert.deepEqual(json.trust.featured.airedEpisodes, ['e1', 'e2'])
  assert.equal(json.stories.trustThreads.find((t) => t.author === M1).featuredFactor, 0.5, 'the columns are read by name')
  assert.match(md, /Trust's ranking dampens the authors the show featured: .*1 - \(1 - 0\.5\) × 0\.5\^\(k-1\).*aired: e1, e2; as of 2026-12-04\).*Accounts dampened: 1 at 0\.5 \(k = 1\), 1 at 0\.75 \(k = 2\)/)
  const meta = JSON.parse(readFileSync(join(w.rankDir, 'rank.json'), 'utf8'))
  writeFileSync(join(w.rankDir, 'rank.json'), JSON.stringify({ ...meta, featured: { enabled: false, why: '--no-featured' } }))
  assert.match(run(w).md, /does not dampen featured authors in this run \(--no-featured\)/)
  delete meta.featured
  writeFileSync(join(w.rankDir, 'rank.json'), JSON.stringify(meta))
  const old = run(w)
  assert.equal(old.json.trust.featured, null)
  assert.ok(!/dampen/.test(old.md), 'a rank from before the rule says nothing of it')
})

test('concentration: authors with three or more of a side\'s top N are listed with their counts', () => {
  const w = world()
  const th = ['rank', 'score', 'root', 'author', 'month', 'posts', 'actors', 'root_known']
  writeFileSync(join(w.rankDir, 'threads.tsv'), tsv(th, [
    ['1', '9e-1', uri(Q, 'q1'), Q, '2026-11', '1', '4', '0'],
    ['2', '8e-1', uri(M1, 'a'), M1, '2026-11', '2', '3', '1'],
    ['3', '7e-1', uri(Q, 'q3'), Q, '2026-11', '1', '2', '0'],
    ['4', '6e-1', uri(Q, 'q4'), Q, '2026-11', '1', '2', '0'],
    ['5', '5e-1', uri(M2, 'd'), M2, '2026-12', '1', '1', '0'],
  ]))
  const { json, md } = run(w, { top: 5 })
  assert.deepEqual(json.concentration.trust.repeated, [{ did: Q, label: Q, items: 3 }])
  assert.deepEqual(json.concentration.scraper.repeated, [])
  assert.match(md, new RegExp(`- Trust: ${Q} 3`))
  assert.match(md, /- The digest: \(none\)/)
  assert.equal(json.stories.trustThreads.length, 5, 'a reading aid: the ranking itself is not capped')
})

test('consent: no post text, no opted-out account, no marked post, handles only for accounts the digest lists', () => {
  const { json, md } = run(world())
  for (const out of [JSON.stringify(json), md]) {
    assert.ok(!out.includes(SECRET), 'no post text or headline')
    assert.ok(!out.includes(OPT) && !out.includes('gone.example'), 'the opted-out account, matched by its handle')
    assert.ok(!out.includes(uri(R, 'r')), 'the redacted post')
    assert.ok(!out.includes(uri(M3, 'c')), 'a post in a story left out for consent')
    assert.ok(!out.includes(uri(Q, 'q')), 'a post about the show')
    assert.ok(!out.includes('n1.example'), "a handle the digest does not list (from trust's accounts.tsv)")
    assert.ok(!out.includes('s-2222222222') && !out.includes('s-3333333333'), 'withheld stories are counted, not named')
  }
  assert.match(md, /Private working data/)
  assert.match(md, /never committed/)
  assert.match(md, /@a\.example/)
  assert.match(md, /## How to read this/)
  for (const h of ['## 1. Accounts', '## 2. Stories', '## 3. What each alone found', '## 4. Concentration', '## 5. The two runs']) assert.ok(md.includes(h), h)
})

test('windows that differ by more than a day are refused unless allowed', () => {
  const w = world({ rankWindow: { start: '2026-11-20T00:00:00.000Z', end: END } })
  assert.throws(() => run(w), (e) => e instanceof CompareError && /differ by 168 hours/.test(e.message) && e.message.includes(`--since ${START}`))
  const { json, md } = run(w, { allowWindowMismatch: true })
  assert.equal(json.windows.mismatchAllowed, true)
  assert.match(md, /they differ by 168 hours/)
  const near = world({ rankWindow: { start: '2026-11-27T12:00:00.000Z', end: END } })
  assert.equal(run(near).json.windows.offByHours, 12)
})

test('the command writes compare.json and compare.md, and refuses clearly', () => {
  const w = world()
  const out = join(w.root, 'out')
  const node = (args) => spawnSync(process.execPath, [join(BIN, 'compare.mjs'), ...args], { encoding: 'utf8' })
  let r = node(['--digest', w.digestDir, '--rank', w.rankDir, '--top', '3', '--out', out, '--optout', w.optout])
  assert.equal(r.status, 0, r.stderr)
  assert.match(r.stdout, /accounts overlap 2\/3/)
  assert.ok(existsSync(join(out, 'compare.json')) && existsSync(join(out, 'compare.md')))
  assert.ok(!readFileSync(join(out, 'compare.md'), 'utf8').includes(SECRET))
  assert.equal(node(['--digest', w.digestDir]).status, 2)
  assert.equal(node(['--digest', w.digestDir, '--rank', w.rankDir, '--top', 'x']).status, 2)
  r = node(['--digest', join(w.root, 'nope'), '--rank', w.rankDir, '--out', out])
  assert.equal(r.status, 1)
  assert.match(r.stderr, /npm run scrape/)
  const bad = world({ rankWindow: { start: '2026-11-01T00:00:00.000Z', end: '2026-11-08T00:00:00.000Z' } })
  r = node(['--digest', bad.digestDir, '--rank', bad.rankDir, '--out', out, '--optout', bad.optout])
  assert.equal(r.status, 1)
  assert.match(r.stderr, /--allow-window-mismatch/)
})

test('seeds: from membership.json, from digest.json, opt-outs dropped, the folder resolved', () => {
  const root = mkdtempSync(join(tmpdir(), 'trust-seeds-'))
  const m = join(root, 'membership.json')
  writeFileSync(m, JSON.stringify({ format: 'late-cluster-membership/1', window: { label: 'L' }, seeds: [{ did: S, handle: 's.example' }, { did: OPT, handle: 'gone.example' }, { handle: 'nodid.example' }], members: [{ did: M1 }] }))
  const s = seedsFrom(m, { accounts: ['gone.example'] })
  assert.deepEqual(s.dids, [S])
  assert.equal(s.excluded, 1)
  assert.equal(seedsText(s), `# seeds from ${m} (window L): 1, 1 excluded\n${S}\n`)
  const d = join(root, 'd')
  mkdirSync(d)
  writeFileSync(join(d, 'digest.json'), JSON.stringify(digest()))
  assert.equal(seedSource(d), join(d, 'digest.json'))
  assert.deepEqual(seedsFrom(join(d, 'digest.json')).dids, [S], 'the seed list, not every member')
  assert.equal(seedSource(root), m, 'membership.json is preferred')
  writeFileSync(join(root, 'other.json'), '{"accounts": []}')
  assert.throws(() => seedsFrom(join(root, 'other.json')), CompareError)

  const out = join(root, 'seeds.txt')
  const r = spawnSync(process.execPath, [join(BIN, 'seeds.mjs'), '--from', d, '--out', out], { encoding: 'utf8' })
  assert.equal(r.status, 0, r.stderr)
  assert.equal(readFileSync(out, 'utf8').split('\n').filter((l) => l && !l.startsWith('#')).join(), S)
  assert.equal(spawnSync(process.execPath, [join(BIN, 'seeds.mjs')], { encoding: 'utf8' }).status, 2)
})
