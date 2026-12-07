// lookup and media read the trust lanes' own skeletons (trust/ beside a digest) and a year look
// back folder (skeletons/ with lanes/year.json, no digest.json) as first-class sources, on
// synthetic data with invented accounts. No network.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtemp, rm, mkdir, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { media } from '../src/media.js'
import { lookup, isYearFolder, isLookupFolder, extraSkeletonFolders } from '../src/lookup.js'

const D = (n) => `did:plc:invented${String(n).padStart(17, '0')}`
const U = (n, r) => `at://${D(n)}/app.bsky.feed.post/${r}`
const pic = { kind: 'image', url: 'https://cdn.bsky.app/img/feed_fullsize/plain/x/9', thumb: 'https://cdn.bsky.app/img/feed_thumbnail/plain/x/9', alt: null, hasAlt: false }

const skPost = (n, r, o = {}) => ({
  uri: U(n, r), url: `https://bsky.app/profile/p${n}.example.test/post/${r}`, handle: `p${n}.example.test`, time: '2026-11-12T10:00:00.000Z',
  text: o.text ?? 'a thing I made', author: { did: D(n), followers: 40, member: o.member ?? false, small: true, pronouns: null },
  counts: { likes: 9, reposts: 1, replies: 0, quotes: 0 }, reach: { score: 1 }, replyTo: null, quoted: null, media: o.media ?? [], sensitive: o.sensitive ?? [], consent: o.consent ?? [], repostNotes: [], redacted: o.redacted ?? false,
})

async function writeSkeletons(dir, folder, skeletons) {
  await mkdir(join(dir, folder), { recursive: true })
  const byPost = {}
  const index = []
  for (const [id, sk] of Object.entries(skeletons)) {
    await writeFile(join(dir, folder, `${id}.json`), JSON.stringify({ id, headline: `story ${id}`, ...sk }))
    index.push({ id, file: `${folder}/${id}.json`, ...(sk.excluded ? { excluded: sk.excluded } : {}) })
    for (const p of sk.posts) byPost[p.uri] = id
  }
  await writeFile(join(dir, folder, 'index.json'), JSON.stringify({ skeletons: index }))
  await writeFile(join(dir, folder, 'by-post.json'), JSON.stringify(byPost))
}

async function weeklyDigest() {
  const dir = await mkdtemp(join(tmpdir(), 'trust-sk-'))
  await writeFile(join(dir, 'digest.json'), JSON.stringify({ format: 'late-cluster-digest/1', window: { label: 'W', start: '2026-11-09T00:00:00.000Z', end: '2026-11-16T00:00:00.000Z' }, stories: [], sections: {}, authors: {} }))
  await writeFile(join(dir, 'posts.jsonl'), JSON.stringify({ uri: U(1, 'a'), url: 'https://bsky.app/profile/p1.example.test/post/a', authorDid: D(1), handle: 'p1.example.test', text: 'in the digest', time: '2026-11-12T10:00:00.000Z', counts: {}, media: [] }) + '\n')
  await writeSkeletons(dir, 'skeletons', {})
  await writeSkeletons(dir, 'trust', {
    'x-far': { posts: [skPost(5, 'far', { text: 'a loom out of a bicycle wheel', media: [pic] })] },
    'x-hid': { posts: [skPost(6, 'hid', { media: [pic], redacted: true })] },
    'x-out': { posts: [skPost(7, 'out', { media: [pic] })], excluded: { rule: 'R11', reasons: ['x'] } },
  })
  return dir
}

async function yearFolder() {
  const dir = await mkdtemp(join(tmpdir(), 'trust-year-'))
  await mkdir(join(dir, 'lanes'), { recursive: true })
  await writeFile(join(dir, 'lanes', 'year.json'), JSON.stringify({ format: 'late-cluster-lane/1', months: [] }))
  await writeSkeletons(dir, 'skeletons', { 'x-2026-03-kiln': { posts: [skPost(8, 'kiln', { text: 'first firing of the backyard kiln', media: [pic] })] } })
  return dir
}

const capture = () => { const o = { out: '' }; o.write = (s) => { o.out += s }; return o }

test('lookup: a trust skeleton\'s post is found by address, text and story, like a digest post', async () => {
  const dir = await weeklyDigest()
  try {
    assert.deepEqual(extraSkeletonFolders(dir), ['trust'])
    assert.equal(isYearFolder(dir), false)
    let c = capture()
    assert.equal(lookup(['--dir', dir, '--uri', U(5, 'far'), '--fields', 'text,handle,skeleton'], { write: c.write }), 0)
    assert.deepEqual(JSON.parse(c.out), { text: 'a loom out of a bicycle wheel', handle: 'p5.example.test', skeleton: 'x-far' })
    c = capture()
    assert.equal(lookup(['--dir', dir, '--url', 'https://bsky.app/profile/p5.example.test/post/far', '--fields', 'uri'], { write: c.write }), 0)
    assert.equal(JSON.parse(c.out).uri, U(5, 'far'))
    c = capture()
    assert.equal(lookup(['--dir', dir, '--text', 'bicycle wheel', '--fields', 'uri'], { write: c.write }), 0)
    assert.equal(JSON.parse(c.out).uri, U(5, 'far'))
    c = capture()
    assert.equal(lookup(['--dir', dir, '--story', 'x-far'], { write: c.write }), 0)
    const lines = c.out.trim().split('\n').map((l) => JSON.parse(l))
    assert.equal(lines[0].story.id, 'x-far')
    assert.equal(lines[1].uri, U(5, 'far'))
    // the digest's own posts are still there
    c = capture()
    assert.equal(lookup(['--dir', dir, '--uri', U(1, 'a'), '--fields', 'text'], { write: c.write }), 0)
    assert.equal(JSON.parse(c.out).text, 'in the digest')
  } finally { await rm(dir, { recursive: true, force: true }) }
})

test('media: a trust skeleton\'s picture is fetched; a redacted post and an excluded story\'s post are refused, and lookup does not serve the excluded one', async () => {
  const dir = await weeklyDigest()
  const fetched = []
  const fetchImpl = async (url) => { fetched.push(url); return new Response(Buffer.from('JPEGDATA'), { status: 200, headers: { 'content-type': 'image/jpeg' } }) }
  try {
    let c = capture()
    assert.equal(await media(['--dir', dir, '--uri', U(5, 'far')], { fetchImpl, write: c.write, userAgent: 'generic-client/1' }), 0)
    assert.deepEqual(fetched, [pic.url])
    for (const [n, r, why] of [[6, 'hid', /redacted/], [7, 'out', /^refused: /]]) {
      c = capture()
      assert.equal(await media(['--dir', dir, '--uri', U(n, r)], { fetchImpl, write: c.write }), 1)
      assert.match(c.out, why)
    }
    assert.equal(fetched.length, 1, 'nothing refused was fetched')
    c = capture()
    assert.equal(lookup(['--dir', dir, '--uri', U(7, 'out')], { write: c.write }), 1)
  } finally { await rm(dir, { recursive: true, force: true }) }
})

test('a year look back folder is a folder lookup and media read, with no digest.json', async () => {
  const dir = await yearFolder()
  try {
    assert.equal(isYearFolder(dir), true)
    assert.equal(isLookupFolder(dir), true)
    let c = capture()
    assert.equal(lookup(['--dir', dir, '--text', 'kiln', '--fields', 'uri,skeleton'], { write: c.write }), 0)
    assert.deepEqual(JSON.parse(c.out), { uri: U(8, 'kiln'), skeleton: 'x-2026-03-kiln' })
    c = capture()
    assert.equal(lookup(['--dir', dir, '--story', 'x-2026-03-kiln'], { write: c.write }), 0)
    assert.match(c.out, /backyard kiln/)
    c = capture()
    const fetchImpl = async () => new Response(Buffer.from('JPEGDATA'), { status: 200, headers: { 'content-type': 'image/jpeg' } })
    assert.equal(await media(['--dir', dir, '--uri', U(8, 'kiln')], { fetchImpl, write: c.write, userAgent: 'generic-client/1' }), 0)
    // a folder that is neither is still refused
    const empty = await mkdtemp(join(tmpdir(), 'trust-none-'))
    c = capture()
    assert.equal(lookup(['--dir', empty, '--text', 'x'], { write: c.write }), 1)
    assert.match(c.out, /no digest found/)
    await rm(empty, { recursive: true, force: true })
  } finally { await rm(dir, { recursive: true, force: true }) }
})
