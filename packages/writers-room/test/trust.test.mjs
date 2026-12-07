// The trust and outside lanes in the pipeline (the owner's ruling, 7 December 2026): stage 1's tool
// step and every way it degrades; the lanes research gets with trust on and off; trust skeletons as
// card sources with the same guarantees as the digest's; the guard's fences; the year window's
// stage plan, briefs and refusals; and that trust.enabled false leaves the weekly run as it was.
// Fake tools only: no cargo, no network.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'
import { activeLanes, researchCardProblems, researchLanes } from '../src/stage/early.mjs'
import { skeletonsFor } from '../src/scraper.mjs'
import { findPost } from '../src/digest.mjs'
import { parseVersion, prepareTrustLanes, trustMd, versionAtLeast } from '../src/trust.mjs'
import { produce } from '../src/pipeline.mjs'
import { findEpisodeForYear, PKG, walk } from '../src/repo.mjs'
import { parseArgs } from '../bin/produce.mjs'
import { check } from '../bin/guard.mjs'
import { permissions } from '../src/writers/claude.mjs'
import { STAGES } from '../src/state.mjs'
import { ID, WEEK, cleanup, ctxFor, digest, fakeRepo, fakeTools, makeEpisode, put, uri } from './helpers.mjs'

const DD = `data/weeks/${WEEK}`
const LOG = 'data/trust/weekly'
const ok = (out = '') => ({ code: 0, out, stdout: out })

const skPost = (o) => ({ uri: o.uri, url: o.url, handle: o.handle, time: o.time ?? '2026-11-15T10:00:00Z', text: o.text, author: { did: o.did, followers: o.followers ?? 500, member: o.member ?? true, small: false, pronouns: null }, counts: { likes: 9, reposts: 1, replies: 2, quotes: 0 }, reach: { score: 30 }, replyTo: null, quoted: null, media: o.media ?? [], ...(o.sensitive ? { sensitive: o.sensitive } : {}) })
const ZED = { uri: uri('zed', 'z1'), url: 'https://bsky.app/profile/zed.test/post/z1', handle: 'zed.test', did: 'did:plc:zed', text: 'a quilt made of every bot I ever blocked' }
const FAR = { uri: uri('far', 'f1'), url: 'https://bsky.app/profile/far.test/post/f1', handle: 'far.test', did: 'did:plc:far', text: 'the cluster keeps quoting my chart', member: false }
const FAR2 = { uri: uri('far', 'f2'), url: 'https://bsky.app/profile/far.test/post/f2', handle: 'far.test', did: 'did:plc:far', text: 'a post the scraper marked', member: false, sensitive: ['health'] }

/** a weekly digest folder with skeletons and two scraper lanes, a window, and a membership file */
function weeklyRepo() {
  const root = fakeRepo()
  const d = digest()
  d.window = { label: WEEK, kind: 'range', start: '2026-11-13T00:00:00Z', end: '2026-11-20T00:00:00Z' }
  put(root, `${DD}/digest.json`, d)
  put(root, `${DD}/membership.json`, { format: 'late-cluster-membership/1', seeds: [{ did: 'did:plc:ana', handle: 'ana.test' }], members: [{ did: 'did:plc:bo' }] })
  put(root, `${DD}/skeletons/index.json`, { skeletons: [{ id: 's-thread', lane: 'talk', file: 'skeletons/s-thread.json' }, { id: 's-built', lane: 'made', file: 'skeletons/s-built.json' }] })
  put(root, `${DD}/skeletons/s-thread.json`, { id: 's-thread', posts: d.stories[0].posts })
  put(root, `${DD}/skeletons/s-built.json`, { id: 's-built', posts: d.stories[1].posts })
  put(root, `${DD}/lanes/talk.json`, { lane: 'talk', skeletons: ['s-thread'] })
  put(root, `${DD}/lanes/made.json`, { lane: 'made', skeletons: ['s-built'] })
  makeEpisode(root)
  return root
}

/** what trust:lanes writes beside a digest: the two lanes and the trust/ skeleton folder */
function writeTrustLanes(root) {
  const refused = { excluded: 1, consent: 0, aboutShow: 1, notFound: 0, budget: 2, sameStory: 0 }
  put(root, `${DD}/lanes/trust.json`, { format: 'late-cluster-lane/1', lane: 'trust', window: WEEK, counts: { considered: 7, listed: 3, inDigest: 2, fetched: 1, refused }, entries: [{ rank: 1, id: 's-thread', inDigest: true, storyRank: 1 }, { rank: 2, id: 's-built', inDigest: true, storyRank: 2 }, { rank: 3, id: 'x-zed', inDigest: false, storyRank: null, file: 'trust/x-zed.json' }], skeletons: ['s-thread', 's-built', 'x-zed'] })
  put(root, `${DD}/lanes/trust.md`, '# Lane: trust\n\n1. `s-thread` …\n')
  put(root, `${DD}/lanes/outside.json`, { format: 'late-cluster-lane/1', lane: 'outside', window: WEEK, counts: { considered: 4, listed: 1, inDigest: 0, fetched: 1, refused: { excluded: 0, consent: 2, aboutShow: 0, notFound: 1, budget: 0, sameStory: 0 } }, entries: [{ rank: 1, id: 'x-far', inDigest: false, storyRank: null, file: 'trust/x-far.json' }], skeletons: ['x-far'] })
  put(root, `${DD}/lanes/outside.md`, '# Lane: outside\n')
  put(root, `${DD}/trust/index.json`, { format: 'late-cluster-skeletons/1', skeletons: [{ id: 'x-zed', rank: null, lanes: ['trust'], file: 'trust/x-zed.json' }, { id: 'x-far', rank: null, lanes: ['outside'], outsideCluster: true, file: 'trust/x-far.json' }] })
  put(root, `${DD}/trust/x-zed.json`, { id: 'x-zed', outsideDigest: true, context: [], posts: [skPost(ZED)] })
  put(root, `${DD}/trust/x-far.json`, { id: 'x-far', outsideDigest: true, outsideCluster: true, context: [], posts: [skPost(FAR), skPost(FAR2)] })
  put(root, `${DD}/trust/by-post.json`, { [ZED.uri]: 'x-zed', [FAR.uri]: 'x-far', [FAR2.uri]: 'x-far' })
}

/**
 * Fake tools for the trust step. `cargo` is what `cargo --version` prints (code `cargoCode`);
 * `crawl`, `rank` and `lanes` are exit codes; a crawl writes the log unless `crawlWritesLog` is false.
 */
function trustTools(root, { cargo = 'cargo 1.97.0 (c980f48 2026-06-30)', cargoCode = 0, crawl = 0, crawlWritesLog = true, rank = 0, lanes = 0 } = {}) {
  const base = fakeTools(root)
  return {
    ...base,
    exec: (label, cmd, args) => {
      if (label === 'trust-cargo') { base.calls.push([label, cmd, ...args]); return { code: cargoCode, out: cargo, stdout: cargo } }
      if (label === 'trust-seeds') { base.calls.push([label, cmd, ...args]); put(root, args[args.indexOf('--out') + 1], 'did:plc:ana\n'); return ok() }
      return base.exec(label, cmd, args)
    },
    npm: (script, args = []) => {
      if (script === 'trust') {
        base.calls.push([script, ...args])
        const dir = args[args.indexOf('--dir') + 1]
        if (args[0] === 'crawl') {
          if (crawlWritesLog) { put(root, `${dir}/repos.tsv`, 'did\tstatus\n'); put(root, `${dir}/crawl-top.tsv`, '# month=2026-11 round=3 stable=2\nrank\tdid\n') }
          return { code: crawl, out: crawl ? 'error: plc.directory: connection refused\n' : 'crawl: stopped: the ranking is stable\n' }
        }
        if (args[0] === 'rank') {
          if (rank) return { code: rank, out: 'error: the log is damaged\n' }
          const label = args.includes('--all-months') ? 'all-months' : args[args.indexOf('--label') + 1]
          put(root, `${dir}/rank/${label}/rank.json`, { format: 'late-cluster-trust-rank/1', label, window: { start: '2026-11-13T00:00:00Z', end: '2026-11-20T00:00:00Z' }, unfetchedShare: { '2026-11': 0.34 }, unfetchedShareMean: 0.34, reposFetched: 548, counts: { threadsOverAuthorCap: 3 } })
          return ok('rank: written\n')
        }
      }
      if (script === 'trust:lanes') {
        base.calls.push([script, ...args])
        if (lanes) return { code: lanes, out: 'error: getPostThread: fetch failed\n' }
        if (args.includes('--digest')) writeTrustLanes(root)
        else writeYear(root, args[args.indexOf('--out') + 1])
        return ok('trust:lanes: done\n')
      }
      return base.npm(script, args)
    },
  }
}

async function weeklyCtx(root, tools, trust = {}) {
  const ctx = await ctxFor(root, { tools })
  ctx.config.trust = { ...ctx.config.trust, ...trust, crawl: { ...ctx.config.trust.crawl, ...(trust.crawl ?? {}) } }
  return ctx
}
const callsOf = (tools, re) => tools.calls.filter((c) => re.test(c[0]))

// ---------------------------------------------------------------- stage 1: degrade, never break

test('trust step: trust.enabled false runs nothing and writes nothing', async () => {
  const root = weeklyRepo()
  try {
    const tools = trustTools(root)
    const ctx = await weeklyCtx(root, tools, { enabled: false })
    assert.equal(prepareTrustLanes(ctx), null)
    assert.equal(tools.calls.length, 0)
    assert.ok(!existsSync(join(root, 'episodes', ID, 'production/scope/trust.json')))
    assert.equal(ctx.trustLanes, false)
  } finally {
    cleanup(root)
  }
})

test('trust step: every reason it does not make the lanes is said plainly, and the run goes on', async () => {
  const cases = [
    ['--no-trust', {}, {}, (ctx) => { ctx.noTrust = true }, /switched off for this run \(--no-trust\)/],
    ['cargo missing', { cargoCode: 127, cargo: 'sh: cargo: not found' }, {}, null, /cargo is not installed here or did not run \(exit 127/],
    ['cargo too old', { cargo: 'cargo 1.85.1 (x 2025-03-18)' }, {}, null, /cargo is 1\.85\.1, older than the 1\.90 the trust command needs/],
    ['cargo unreadable', { cargo: '' }, {}, null, /cargo's version could not be read/],
    ['no log, no cold start', {}, {}, null, /no trust log at data\/trust\/weekly\/ and trust\.crawl\.coldStart is false/],
    ['no log, budget zero', {}, { crawl: { coldStart: true, maxRepos: 0 } }, null, /no trust log at data\/trust\/weekly\/ and the crawl budget \(trust\.crawl\.maxRepos\) is zero/],
    ['the network refuses', { crawl: 1, crawlWritesLog: false }, { crawl: { coldStart: true, maxRepos: 50 } }, null, /the crawl fetched nothing \(exit 1: error: plc\.directory: connection refused\): the network refused/],
    ['rank fails', { rank: 1 }, {}, (ctx, root) => put(root, `${LOG}/repos.tsv`, 'x\n'), /trust rank failed \(exit 1: error: the log is damaged\)/],
    ['lanes fail', { lanes: 1 }, {}, (ctx, root) => put(root, `${LOG}/repos.tsv`, 'x\n'), /trust:lanes failed \(exit 1: error: getPostThread: fetch failed\)/],
  ]
  for (const [name, toolOpts, trust, before, re] of cases) {
    const root = weeklyRepo()
    try {
      const ctx = await weeklyCtx(root, trustTools(root, toolOpts), trust)
      before?.(ctx, root)
      const rec = prepareTrustLanes(ctx)
      assert.equal(rec.made, false, name)
      assert.match(rec.reason, re, name)
      assert.match(trustMd(rec), /## Trust lanes\n\nThe trust and outside lanes were not made for this window: .*Research runs on the scraper's lanes alone\./, name)
      assert.equal(ctx.trustLanes, false, name)
      assert.deepEqual(researchLanes(ctx).map((l) => l.id), ['made', 'talk', 'games', 'voices', 'interview', 'tagged'], `${name}: the existing lanes only`)
    } finally {
      cleanup(root)
    }
  }
})

test('trust step: made from a warm log, with what the scope auditor judges it by; a resumed scope does not crawl again', async () => {
  const root = weeklyRepo()
  try {
    put(root, `${LOG}/repos.tsv`, 'did\tstatus\n')
    const tools = trustTools(root)
    const ctx = await weeklyCtx(root, tools)
    const rec = prepareTrustLanes(ctx)
    assert.equal(rec.made, true, rec.reason)
    // the commands, with the digest's exact window, the members and the reviewed author cap
    const rank = tools.calls.find((c) => c[0] === 'trust' && c[1] === 'rank')
    for (const [k, v] of [['--since', '2026-11-13T00:00:00Z'], ['--until', '2026-11-20T00:00:00Z'], ['--members', `${DD}/membership.json`], ['--max-per-author', '2'], ['--label', WEEK]]) assert.equal(rank[rank.indexOf(k) + 1], v, k)
    const crawl = tools.calls.find((c) => c[0] === 'trust' && c[1] === 'crawl')
    assert.equal(crawl[crawl.indexOf('--max-repos') + 1], '50')
    const lanes = tools.calls.find((c) => c[0] === 'trust:lanes')
    assert.deepEqual(lanes.slice(1, 5), ['--digest', DD, '--rank', `${LOG}/rank/${WEEK}`])
    const md = trustMd(rec)
    assert.match(md, /\*\*Unfetched share:\*\* 34% of the trust/)
    assert.match(md, /\*\*Stability:\*\* the last crawl round \(2026-11, round 3\) had 2 stable rounds running/)
    assert.match(md, /\*\*trust:\*\* 3 listed of 7 considered; 2 the digest already held \(at story ranks 1, 2\), 1 fetched apart from it\. Not listed, by reason: excluded 1, aboutShow 1, budget 2\./)
    assert.match(md, /\*\*outside:\*\* 1 listed of 4 considered; 0 the digest already held, 1 fetched apart from it\. Not listed, by reason: consent 2, notFound 1\./)
    assert.match(md, /\*\*Author cap:\*\* 3 threads/)
    assert.ok(ctx.trustLanes)
    const n = tools.calls.length
    assert.equal(prepareTrustLanes(ctx).made, true)
    assert.equal(tools.calls.length, n, 'the record for this digest and these settings is reused')
  } finally {
    cleanup(root)
  }
})

// ---------------------------------------------------------------- stage 2: lanes and card sources

async function madeCtx(root) {
  writeTrustLanes(root)
  put(root, `episodes/${ID}/production/scope/trust.json`, { made: true })
  return ctxFor(root, { tools: fakeTools(root) })
}

test('research lanes: the trust and outside lanes join only when stage 1 made them', async () => {
  const root = weeklyRepo()
  try {
    let ctx = await ctxFor(root)
    assert.deepEqual(researchLanes(ctx).map((l) => l.id), ['made', 'talk', 'games', 'voices', 'interview', 'tagged'])
    ctx = await madeCtx(root)
    assert.deepEqual(researchLanes(ctx).map((l) => l.id), ['made', 'talk', 'games', 'voices', 'interview', 'tagged', 'trust', 'outside'])
    const active = activeLanes(ctx).map((x) => [x.lane.id, x.ids]).filter(([, ids]) => ids.length)
    assert.deepEqual(active, [['made', ['s-built']], ['talk', ['s-thread']], ['trust', ['s-thread', 's-built', 'x-zed']], ['outside', ['x-far']]])
    // trust.enabled false: a record from an earlier run is not read
    ctx.config.trust.enabled = false
    assert.deepEqual(researchLanes(ctx).map((l) => l.id), ['made', 'talk', 'games', 'voices', 'interview', 'tagged'])
    // a rescrape replaces lanes/: the record alone does not bring the lanes back
    rmSync(join(root, DD, 'lanes/trust.json'))
    ctx = await ctxFor(root)
    assert.equal(ctx.trustLanes, false)
  } finally {
    cleanup(root)
  }
})

test('card sources: a trust skeleton is a source like the digest\'s; a retyped post, a marked post, a proposal and who reacted are refused', async () => {
  const root = weeklyRepo()
  try {
    const ctx = await madeCtx(root)
    const sk = skeletonsFor(ctx)
    assert.ok(sk.list.some((s) => s.id === 'x-zed'), 'the trust skeletons join the list')
    assert.equal(findPost(ctx.digest, ZED.uri)?.text, ZED.text, 'the gates find a trust post with its exact text')
    assert.equal(findPost(ctx.scrapeDigest, ZED.uri), null, 'the scraped digest (what coverage measures) is unchanged')
    const file = join(root, 'episodes', ID, 'production/research/cards/trust/trust-quilt.json')
    const card = { id: 'trust-quilt', lane: 'trust', title: 'A quilt', skeletons: ['x-zed'], summary: 'Someone made a quilt.', showable: 'none', unknown: 'none', sensitive: 'none' }
    assert.deepEqual(researchCardProblems(ctx, { file, card, lane: 'trust' }, sk), [])
    const retyped = researchCardProblems(ctx, { file, card: { ...card, posts: [{ uri: ZED.uri, text: 'a quilt made of every bot I have blocked' }] }, lane: 'trust' }, sk)
    assert.match(retyped.join('\n'), /"text" is not the post's exact text; leave text out, the tool copies it from the skeleton/)
    const marked = researchCardProblems(ctx, { file, card: { ...card, id: 'outside-chart', lane: 'outside', skeletons: ['x-far'] }, lane: 'outside' }, sk)
    assert.match(marked.join('\n'), /at:\/\/did:plc:far\/app\.bsky\.feed\.post\/f2 is marked sensitive by the scraper/)
    const extra = researchCardProblems(ctx, { file, card: { ...card, recommend: 'lead with it', likedBy: ['ana.test'] }, lane: 'trust' }, sk)
    assert.match(extra.join('\n'), /a trust card proposes nothing \("recommend"\)/)
    assert.match(extra.join('\n'), /a card never says who reacted \("likedBy"\)/)
    assert.match(researchCardProblems(ctx, { file, card: { ...card, skeletons: ['x-nope'] }, lane: 'trust' }, sk).join('\n'), /skeleton x-nope is not in the week's skeletons/)
  } finally {
    cleanup(root)
  }
})

// ---------------------------------------------------------------- briefs and the weekly run

const FX = join(PKG, 'test', 'fixtures', 'workflow')
function fixtureRun({ settings = {}, tools: makeTools = (root) => fakeTools(root, { whisper: true, fitHeard: { 'Relax. This show is not a bum.': 'Relax. This show is not a bomb.' } }) } = {}) {
  const root = fakeRepo({ fullScorecard: true, ledger: false })
  cpSync(join(FX, 'ledger'), join(root, 'docs/ledger'), { recursive: true })
  const fx = mkdtempSync(join(tmpdir(), 'wr-fx-'))
  cpSync(join(FX, 'tasks'), fx, { recursive: true })
  cpSync(join(fx, 'stage.talk-ask@2'), join(fx, 'stage.talk-ask'), { recursive: true })
  const s = { ...JSON.parse(readFileSync(join(FX, 'settings.json'), 'utf8')), ...settings }
  const sf = join(fx, '..', `${fx.split('/').pop()}-settings.json`)
  writeFileSync(sf, JSON.stringify(s))
  const digestDir = mkdtempSync(join(tmpdir(), 'wr-digest-'))
  cpSync(join(FX, 'digest'), digestDir, { recursive: true })
  const tools = makeTools(root)
  const lines = []
  const run = (o = {}) => produce({ root, week: '2099-W01', runner: 'fixture', fixture: fx, digest: digestDir, settings: sf, tools, ready: () => false, print: (l) => lines.push(l), ...o })
  const done = () => { cleanup(root); rmSync(fx, { recursive: true, force: true }); rmSync(sf, { force: true }); rmSync(digestDir, { recursive: true, force: true }) }
  return { root, fx, digestDir, tools, lines, run, done }
}

/** every file the run wrote under episodes/, with the temporary folders' names taken out */
function outputs(r) {
  const out = {}
  for (const f of walk(join(r.root, 'episodes'))) {
    if (/production\/(state\.json|pr-body\.md|fit\/hashes\.json)$/.test(f)) continue
    out[f] = readFileSync(join(r.root, 'episodes', f), 'utf8').split(r.root).join('ROOT').split(r.fx).join('FX').split(r.digestDir).join('DIGEST').split(basename(r.digestDir)).join('DIGEST')
  }
  return out
}

test('trust.enabled false: the weekly run is the run without any trust configuration, file for file, call for call', async () => {
  const off = fixtureRun({ settings: { trust: { enabled: false } } })
  const none = fixtureRun({ settings: { trust: null } })
  try {
    assert.equal(await off.run(), 0, off.lines.join('\n'))
    assert.equal(await none.run(), 0, none.lines.join('\n'))
    const a = outputs(off)
    const b = outputs(none)
    assert.deepEqual(Object.keys(a), Object.keys(b))
    for (const f of Object.keys(a)) assert.equal(a[f], b[f], f)
    const norm = (r) => r.tools.calls.map((c) => c.map((x) => String(x).split(r.root).join('ROOT').split(r.fx).join('FX').split(r.digestDir).join('DIGEST').split(basename(r.digestDir)).join('DIGEST')).join(' '))
    assert.deepEqual(norm(off), norm(none))
    const lin = (r) => r.lines.map((l) => l.split(r.root).join('ROOT').split(basename(r.digestDir)).join('DIGEST'))
    assert.deepEqual(lin(off), lin(none))
    assert.ok(!off.tools.calls.some((c) => /^trust/.test(c[0])), 'no trust command runs')
    const prod = join(off.root, 'episodes', readdirSync(join(off.root, 'episodes')).find((d) => d.startsWith('002-')), 'production')
    assert.ok(!existsSync(join(prod, 'scope/trust.json')))
    assert.ok(!/Trust lanes/.test(readFileSync(join(prod, 'scope/coverage.md'), 'utf8')))
  } finally {
    off.done()
    none.done()
  }
})

test('trust on and made: the scope auditor judges it; trust and outside researchers get their briefs; the run reaches the end', async () => {
  // the fixture digest plus trust lanes, made by fake tools from a warm log
  const r = fixtureRun({ tools: (root) => trustTools(root) })
  try {
    put(r.root, `${LOG}/repos.tsv`, 'did\tstatus\n')
    // the fixture's trust lane points at a digest skeleton and a trust one; the outside lane at one by an outsider
    const lanes = (root) => {
      put(r.digestDir, 'lanes/trust.json', { lane: 'trust', counts: { considered: 3, listed: 2, inDigest: 1, fetched: 1, refused: { budget: 1 } }, entries: [{ rank: 1, id: 's-ask', inDigest: true, storyRank: 1 }, { rank: 2, id: 'x-zed', inDigest: false, storyRank: null }], skeletons: ['s-ask', 'x-zed'] })
      put(r.digestDir, 'lanes/trust.md', '# Lane: trust\n')
      put(r.digestDir, 'lanes/outside.json', { lane: 'outside', counts: { considered: 1, listed: 1, inDigest: 0, fetched: 1, refused: {} }, entries: [{ rank: 1, id: 'x-far', inDigest: false }], skeletons: ['x-far'] })
      put(r.digestDir, 'lanes/outside.md', '# Lane: outside\n')
      put(r.digestDir, 'trust/index.json', { skeletons: [{ id: 'x-zed', file: 'trust/x-zed.json', lanes: ['trust'] }, { id: 'x-far', file: 'trust/x-far.json', lanes: ['outside'] }] })
      put(r.digestDir, 'trust/x-zed.json', { id: 'x-zed', posts: [skPost(ZED)] })
      put(r.digestDir, 'trust/x-far.json', { id: 'x-far', posts: [skPost(FAR)] })
      return ok()
    }
    const npm = r.tools.npm
    r.tools.npm = (script, args = []) => (script === 'trust:lanes' ? (r.tools.calls.push([script, ...args]), lanes()) : npm(script, args))
    assert.equal(await r.run({ runner: 'manual' }), 1)
    const prod = join(findEp(r.root), 'production')
    const cov = readFileSync(join(prod, 'scope/coverage.md'), 'utf8')
    assert.match(cov, /## Trust lanes\n\nThe trust and outside lanes were made for the digest's exact window/)
    const scopeBrief = readFileSync(join(prod, 'briefs/scope/scope.auditor.md'), 'utf8')
    assert.match(scopeBrief, /"## Trust lanes"/)
    for (const re of [/the unfetched share/, /whether the crawl's ranking was stable/, /how many lane threads the digest already held and at what story ranks/, /the refusal counts/]) assert.match(scopeBrief, re)
    // the auditor's file without the trust section fails; with it, research is briefed
    put(r.root, `${prod.slice(r.root.length + 1)}/review/scope.md`, readFileSync(join(FX, 'tasks/scope.auditor/production/review/scope.md'), 'utf8'))
    r.lines.length = 0
    assert.equal(await r.run({ runner: 'manual' }), 1)
    assert.match(r.lines.join('\n'), /review\/scope\.md has no "## Trust lanes" section/)
    put(r.root, `${prod.slice(r.root.length + 1)}/review/scope.md`, readFileSync(join(FX, 'tasks/scope.auditor/production/review/scope.md'), 'utf8').replace('## Notes to the owner', '## Trust lanes\n\nThe trust side is thin but stable.\n\n## Notes to the owner'))
    r.lines.length = 0
    assert.equal(await r.run({ runner: 'manual', from: 'scope' }), 1)
    assert.match(r.lines.join('\n'), /waiting at research for 5 subagents/)
    const trust = readFileSync(join(prod, 'briefs/research/research.trust.md'), 'utf8')
    const outside = readFileSync(join(prod, 'briefs/research/research.outside.md'), 'utf8')
    for (const b of [trust, outside]) {
      assert.match(b, /Trust orders where to look and promises nobody a place/)
      assert.match(b, /Who reacted is never known or written/)
      assert.match(b, /A card that also appears in another lane is written once/)
      assert.match(b, /one starting "x-" is in .*\/trust\/<id>\.json/)
    }
    assert.match(outside, /the authors are not members and did not ask to be looked at\. Treat each as the tagged lane treats a target outside the cluster/)
    assert.ok(!/did not ask to be looked at/.test(trust))
    assert.match(trust, /Also in another lane's slice, so carded there: s-ask \(talk\)/)
    assert.match(trust, /^- .*\/lanes\/trust\.md$/m)
    assert.ok(!/Trust orders/.test(readFileSync(join(prod, 'briefs/research/research.talk.md'), 'utf8')), 'the scraper\'s lanes are briefed as before')
  } finally {
    r.done()
  }
})

const findEp = (root) => join(root, 'episodes', readdirSync(join(root, 'episodes')).find((d) => d.startsWith('002-')))

test('trust on, not made: the fixture run degrades to the scraper\'s lanes and still reaches the end', async () => {
  const r = fixtureRun()
  try {
    assert.equal(await r.run(), 0, r.lines.join('\n'))
    const prod = join(findEp(r.root), 'production')
    assert.match(readFileSync(join(prod, 'scope/coverage.md'), 'utf8'), /The trust and outside lanes were not made for this window: cargo's version could not be read/)
    assert.match(r.lines.join('\n'), /warn the trust and outside lanes were not made this window/)
    assert.deepEqual(readdirSync(join(prod, 'research/cards')).sort(), ['interview', 'made', 'talk'])
  } finally {
    r.done()
  }
})

// ---------------------------------------------------------------- the guard

test('guard: the trust log is fenced like the ledger; a response cache like private/; the year folder is research\'s', () => {
  const c = (t, i, role) => check({ tool_name: t, tool_input: i }, { role, root: '/repo', current: ['002-two'] })
  for (const role of ['writer', 'researcher', 'builder', 'sound-editor']) {
    assert.match(c('Read', { file_path: '/repo/data/trust/weekly/repos.tsv' }, role), /trust log/)
    assert.match(c('Bash', { command: 'cat data/trust/year/seeds.txt' }, role), /trust log/)
  }
  for (const role of ['reviewer', 'auditor']) assert.equal(c('Read', { file_path: '/repo/data/trust/weekly/rank/x/rank.json' }, role), null)
  for (const role of ['writer', 'researcher', 'builder', 'sound-editor', 'reviewer']) assert.match(c('Read', { file_path: '/repo/data/year/2026/.cache/http/a.json' }, role), /for auditors only/)
  assert.equal(c('Read', { file_path: '/repo/data/year/2026/.cache/http/a.json' }, 'auditor'), null)
  for (const f of ['lanes/year.md', 'lanes/2026-03.trust.md', 'skeletons/x-a.json']) assert.equal(c('Read', { file_path: `/repo/data/year/2026/${f}` }, 'researcher'), null, f)
  assert.equal(c('Read', { file_path: `/repo/${DD}/trust/x-zed.json` }, 'researcher'), null, 'the trust lanes\' skeletons are research material')
  assert.equal(c('Bash', { command: 'npm run lookup -- --dir data/year/2026 --story x-a' }, 'researcher'), null)
  // the headless runner's permission rules say the same, and a year run's check command is allowed
  const p = permissions({ role: 'researcher', task: { writes: ['episodes/002-x/production/research/cards/2026-03/'] }, id: '002-x', week: '2026', run: '--year 2026' })
  assert.ok(p.deny.includes('Read(data/trust/**)') && p.deny.includes('Read(data/**/.cache/**)'))
  assert.ok(p.allow.includes('Bash(npm run produce -- --year 2026 --check *)'))
  assert.ok(!permissions({ role: 'auditor', task: { writes: [] }, id: '002-x', week: WEEK }).deny.includes('Read(data/trust/**)'))
  assert.ok(permissions({ role: 'reviewer', task: { writes: [] }, id: '002-x', week: WEEK }).allow.includes(`Bash(npm run produce -- --week ${WEEK} --check *)`))
})

// ---------------------------------------------------------------- the year window

const YEAR = '2026'
const YD = `data/year/${YEAR}`
const XA = { uri: uri('ana', 'y1'), url: 'https://bsky.app/profile/ana.test/post/y1', handle: 'ana.test', did: 'did:plc:ana', text: 'the year I learned to solder' }
const XB = { uri: uri('far', 'y2'), url: 'https://bsky.app/profile/far.test/post/y2', handle: 'far.test', did: 'did:plc:far', text: 'a chart the cluster loved', member: false }

/** what trust:lanes writes in year mode: two months, March with threads, April empty */
function writeYear(root, out = YD) {
  const month = (m, listedT, listedO) => ({ month: m, window: { start: `${YEAR}-${m.slice(5)}-01T00:00:00Z`, end: `${YEAR}-${m.slice(5)}-28T00:00:00Z` }, trustWindowDays: m === '2026-03' ? 60 : 90, trustWindowShortened: m === '2026-03', lanes: { trust: { considered: 30, listed: listedT }, outside: { considered: 15, listed: listedO } }, refused: { excluded: 1, consent: 0, aboutShow: 0, notFound: 2, budget: 0, unchecked: 1, sameStory: 0 }, elsewhere: 1, mdBytes: 100, skeletons: listedT + listedO, skeletonBytes: 400, tokensEstimate: 125 })
  put(root, `${out}/lanes/year.json`, { format: 'late-cluster-year/1', rank: { label: 'all-months', start: `${YEAR}-01-01T00:00:00Z`, end: `${YEAR}-12-31T00:00:00Z` }, trustWindow: { windowDays: 90, shortened: [{ month: '2026-03', days: 60 }] }, cluster: 'the members of the newest membership.json', months: [month('2026-03', 1, 1), month('2026-04', 0, 0)], totals: { listed: 2, skeletons: 2, refused: { excluded: 2, notFound: 4 } } })
  put(root, `${out}/lanes/year.md`, '# The year look back\n')
  put(root, `${out}/lanes/2026-03.trust.json`, { lane: 'trust', month: '2026-03', counts: { considered: 30, listed: 1 }, entries: [{ rank: 1, id: 'x-a', root: { did: 'did:plc:ana', handle: 'ana.test', member: true } }], skeletons: ['x-a'] })
  put(root, `${out}/lanes/2026-03.outside.json`, { lane: 'outside', month: '2026-03', counts: { considered: 15, listed: 1 }, entries: [{ rank: 1, id: 'x-b', root: { did: 'did:plc:far', handle: 'far.test', member: false } }], skeletons: ['x-b'] })
  for (const l of ['trust', 'outside']) {
    put(root, `${out}/lanes/2026-03.${l}.md`, `# Lane: ${l} (2026-03)\n`)
    put(root, `${out}/lanes/2026-04.${l}.json`, { lane: l, month: '2026-04', counts: { considered: 0, listed: 0 }, entries: [], skeletons: [] })
    put(root, `${out}/lanes/2026-04.${l}.md`, `# Lane: ${l} (2026-04)\n\nNothing listed this month.\n`)
  }
  put(root, `${out}/skeletons/index.json`, { skeletons: [{ id: 'x-a', month: '2026-03', lanes: ['trust'], file: 'skeletons/x-a.json' }, { id: 'x-b', month: '2026-03', lanes: ['outside'], file: 'skeletons/x-b.json' }] })
  put(root, `${out}/skeletons/x-a.json`, { id: 'x-a', posts: [skPost(XA)] })
  put(root, `${out}/skeletons/x-b.json`, { id: 'x-b', posts: [skPost(XB)] })
  put(root, `${out}/skeletons/by-post.json`, { [XA.uri]: 'x-a', [XB.uri]: 'x-b' })
}

function yearRun({ folder = true, tools: makeTools = (root) => trustTools(root) } = {}) {
  const root = fakeRepo()
  if (folder) writeYear(root)
  const tools = makeTools(root)
  const lines = []
  const run = (o = {}) => produce({ root, year: YEAR, runner: 'manual', tools, ready: () => false, print: (l) => lines.push(l), ...o })
  return { root, tools, lines, run }
}
const SCOPE_YEAR = ['Is this the community the show is about?', 'Is it wide enough that the episode will not be about the same few people?', 'Is anything obviously missing?', 'The year by month', 'Notes to the owner', 'Notes to research'].map((h) => `## ${h}\n\nFine.\n`).join('\n') + '\n## Verdict\n\nproceed\n'

test('the year window: scope audits the year\'s lanes, research is one researcher per month with the triage rule, and it stops at draft', async () => {
  const y = yearRun()
  try {
    assert.equal(await y.run(), 1)
    let o = y.lines.join('\n')
    assert.match(o, /scaffold 002-2026-year \(the year 2026; its window is data\/year\/2026\/\)/)
    const ep = findEpisodeForYear(y.root, YEAR)
    assert.equal(ep.meta.year, YEAR)
    assert.equal(ep.meta.week, undefined)
    assert.ok(!y.tools.calls.some((c) => c[0] === 'scrape'), 'no scrape for a year')
    const prod = join(ep.dir, 'production')
    assert.equal(JSON.parse(readFileSync(join(prod, 'state.json'), 'utf8')).mode, 'year')
    const cov = readFileSync(join(prod, 'scope/year-coverage.md'), 'utf8')
    assert.match(cov, /\| 2026-03 \| 1 of 30 \| 1 of 15 \| 1 \| excluded 1, notFound 2, unchecked 1 \| shortened, 60 days \| 125 \|/)
    assert.match(cov, /Months with nothing listed: 2026-04\./)
    assert.match(cov, /Shortened trust windows: 2026-03 \(60 days\)/)
    assert.match(cov, /\| share of entries by members of the cluster \| 50 % \|/)
    const scope = readFileSync(join(prod, 'briefs/scope/scope.auditor.md'), 'utf8')
    assert.match(scope, /`npm run produce -- --year 2026 --check scope --task scope\.auditor`/)
    assert.match(scope, /"## The year by month"/)
    assert.match(scope, /^- data\/year\/2026\/lanes\/year\.md$/m)
    assert.match(scope, /`remake: <one change/)
    // a weekly rescrape verdict is no verdict for a year
    put(y.root, `episodes/${ep.id}/production/review/scope.md`, SCOPE_YEAR.replace('proceed', 'rescrape: more seeds'))
    y.lines.length = 0
    assert.equal(await y.run(), 1)
    assert.match(y.lines.join('\n'), /must be `proceed` or `remake: <change>`/)
    put(y.root, `episodes/${ep.id}/production/review/scope.md`, SCOPE_YEAR)
    y.lines.length = 0
    assert.equal(await y.run(), 1)
    o = y.lines.join('\n')
    assert.match(o, /stage scope done/)
    assert.match(o, /waiting at research for 1 subagent/, 'April lists nothing, so it gets no task')
    const b = readFileSync(join(prod, 'briefs/research/research.2026-03.md'), 'utf8')
    assert.match(b, /^- data\/year\/2026\/lanes\/2026-03\.trust\.md$/m)
    assert.match(b, /^- data\/year\/2026\/lanes\/2026-03\.outside\.md$/m)
    assert.ok(!/^- data\/year\/2026\/skeletons/m.test(b), 'no skeleton is on the reading list')
    assert.match(b, /The triage rule: the lane page is the index\. Read both pages first\. Open a skeleton .* only to write a card from it, and write at most 6 cards for 2026-03/)
    for (const re of [/Trust orders where to look and promises nobody a place/, /Who reacted is never known or written/, /the authors are not members and did not ask to be looked at\. Treat each as the tagged lane treats a target outside the cluster/, /A card that also appears in another lane is written once/]) assert.match(b, re)
    assert.match(b, /`npm run produce -- --year 2026 --check research --task research\.2026-03`/)
    // the card gate: the year's skeletons are sources, the cap per month holds
    const card = (k) => ({ id: `2026-03-solder-${k}`, lane: '2026-03', title: 'Solder', skeletons: ['x-a'], summary: 'Someone learned to solder.', showable: 'none', unknown: 'none', sensitive: 'none' })
    for (let k = 1; k <= 7; k++) put(y.root, `episodes/${ep.id}/production/research/cards/2026-03/2026-03-solder-${k}.json`, card(k))
    y.lines.length = 0
    assert.equal(await y.run({ check: 'research' }), 1)
    o = y.lines.join('\n')
    assert.match(o, /research\/cards\/2026-03\/ holds 7 cards; a month gets at most 6/)
    assert.ok(!/not in the year's skeletons|not a post of the card's skeletons/.test(o), o)
    rmSync(join(prod, 'research/cards/2026-03/2026-03-solder-7.json'))
    y.lines.length = 0
    await y.run({ check: 'research' })
    assert.ok(!/research\.cards: /.test(y.lines.join('\n').split('gate research.screen')[0]) || /gate research\.cards ok/.test(y.lines.join('\n')), y.lines.join('\n'))
    // --find reads the year's skeletons
    y.lines.length = 0
    assert.equal(await y.run({ find: 'learned to solder' }), 0)
    assert.match(y.lines.join('\n'), /"text":"the year I learned to solder"/)
    // past the last stage a year run can do, it refuses with what is missing
    for (const o2 of [{ check: 'draft' }, { stage: 'select' }, { from: 'review' }]) {
      y.lines.length = 0
      assert.equal(await y.run(o2), 1)
      assert.match(y.lines.join('\n'), /refused: a year run \(--year 2026\) goes as far as repetition-ideas; (draft|select|review) is not built for a year yet\./)
    }
    const st = JSON.parse(readFileSync(join(prod, 'state.json'), 'utf8'))
    for (const s of STAGES.slice(0, STAGES.indexOf('draft'))) st.stages[s] = { status: 'done' }
    writeFileSync(join(prod, 'state.json'), JSON.stringify(st))
    y.lines.length = 0
    assert.equal(await y.run(), 1)
    o = y.lines.join('\n')
    assert.match(o, /refused: a year run \(--year 2026\) goes as far as repetition-ideas; draft is not built for a year yet\./)
    for (const re of [/standing segments/, /carry a "week"/, /posts since the digest's window ended/, /npm run on-record/]) assert.match(o, re)
    assert.ok(!/stage draft start/.test(o))
  } finally {
    cleanup(y.root)
  }
})

test('the year window: with no year folder and no trust log, scope stops with the runbook', async () => {
  const y = yearRun({ folder: false })
  try {
    assert.equal(await y.run(), 1)
    const o = y.lines.join('\n')
    assert.match(o, /stage scope FAIL: there are no year lanes at data\/year\/2026\/ and no trust log at data\/trust\/year\/ to make them from/)
    assert.match(o, /npm run trust -- rank --dir data\/trust\/year .*--all-months .*--max-per-author 2 --featured-as-of now/)
    assert.match(o, /npm run trust:lanes -- --rank data\/trust\/year\/rank\/all-months --out data\/year\/2026 .*--from 2026-01 --to 2026-12/)
    assert.ok(!y.tools.calls.some((c) => /^trust/.test(c[0])), 'nothing is crawled or ranked')
  } finally {
    cleanup(y.root)
  }
})

test('the year window: with a warm log it ranks every month and makes the year\'s lanes; without cargo it stops with the runbook', async () => {
  let y = yearRun({ folder: false })
  try {
    put(y.root, 'data/trust/year/repos.tsv', 'did\tstatus\n')
    put(y.root, 'data/weeks/2026-W49/membership.json', { format: 'late-cluster-membership/1', seeds: [] })
    assert.equal(await y.run(), 1)
    assert.match(y.lines.join('\n'), /waiting at scope for 1 subagent/)
    const rank = y.tools.calls.find((c) => c[0] === 'trust' && c[1] === 'rank')
    for (const a of ['--all-months', '--featured-as-of', 'now', '--max-per-author', '2', '--per-month', '50', '--members', 'data/weeks/2026-W49/membership.json']) assert.ok(rank.includes(a), a)
    const lanes = y.tools.calls.find((c) => c[0] === 'trust:lanes')
    assert.deepEqual(lanes.slice(1, 5), ['--rank', 'data/trust/year/rank/all-months', '--out', YD])
    for (const a of ['--from', '2026-01', '--to', '2026-12', '--max-requests', '2000']) assert.ok(lanes.includes(a), a)
    assert.ok(!y.tools.calls.some((c) => c[0] === 'trust' && c[1] === 'crawl'), 'a year is never crawled from the pipeline')
  } finally {
    cleanup(y.root)
  }
  y = yearRun({ folder: false, tools: (root) => trustTools(root, { cargoCode: 127, cargo: '' }) })
  try {
    put(y.root, 'data/trust/year/repos.tsv', 'did\tstatus\n')
    assert.equal(await y.run(), 1)
    assert.match(y.lines.join('\n'), /stage scope FAIL: there are no year lanes at data\/year\/2026\/, and the trust log cannot be ranked here: cargo is not installed/)
  } finally {
    cleanup(y.root)
  }
})

test('produce arguments: --year and --no-trust', () => {
  assert.deepEqual(parseArgs(['--year', '2026', '--status']), { year: '2026', status: true })
  assert.deepEqual(parseArgs(['--week', '2026-W49', '--no-trust']), { week: '2026-W49', noTrust: true })
  assert.throws(() => parseArgs(['--week', '2026-W49', '--year', '2026']), /not both/)
  assert.deepEqual([parseVersion('cargo 1.97.0 (c980f48 2026-06-30)'), parseVersion('nope')], [[1, 97, 0], null])
  assert.ok(versionAtLeast([1, 90, 0], '1.90') && !versionAtLeast([1, 89, 9], '1.90') && versionAtLeast([2, 0, 0], '1.90'))
})
