// What a researcher would read, lane by lane, in bytes and estimated tokens (packages/trust/README.md,
// "The size report"): how the owner sees the saving of handing researchers a short ranked list.
// Node builtins only; reads files, writes nothing.

import { readFileSync, existsSync, readdirSync, statSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { laneSkeletonIds } from '../../scraper/src/skeletons.js'
import { TRUST_LANES } from './lanes.mjs'

/** A rough token estimate: bytes / 4. It is an estimate, and is labelled one wherever shown. */
export const tokensEstimate = (bytes) => Math.ceil(bytes / 4)

const size = (p) => (existsSync(p) ? statSync(p).size : 0)

/** Every file in a folder, recursively, with its size. */
function folderBytes(dir) {
  if (!existsSync(dir)) return { files: 0, bytes: 0 }
  let files = 0
  let bytes = 0
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, e.name)
    if (e.isDirectory()) { const r = folderBytes(p); files += r.files; bytes += r.bytes } else { files++; bytes += statSync(p).size }
  }
  return { files, bytes }
}

/** Where a lane's skeleton lives: the entry's own `file`, else the digest's skeletons/, else trust/. */
function fileOf(digestDir, id, files) {
  if (files.has(id)) return files.get(id)
  for (const p of [join(digestDir, 'skeletons', `${id}.json`), join(digestDir, 'trust', `${id}.json`)]) if (existsSync(p)) return p
  return null
}

export function sizeReport(digestDir) {
  digestDir = resolve(digestDir)
  const lanesDir = join(digestDir, 'lanes')
  if (!existsSync(lanesDir)) throw new Error(`${lanesDir}: not found (a scrape folder with lanes/)`)
  if (existsSync(join(lanesDir, 'year.json'))) return yearSizeReport(digestDir)
  const names = readdirSync(lanesDir).filter((f) => f.endsWith('.json')).map((f) => f.slice(0, -5)).sort()
  const lanes = []
  for (const lane of names) {
    const slice = JSON.parse(readFileSync(join(lanesDir, `${lane}.json`), 'utf8'))
    const ids = Array.isArray(slice.skeletons) ? slice.skeletons : laneSkeletonIds(slice)
    const files = new Map((slice.entries ?? []).filter((e) => e.id && e.file).map((e) => [e.id, resolve(digestDir, e.file)]))
    const paths = new Map()
    let missing = 0
    for (const id of new Set(ids)) { const p = fileOf(digestDir, id, files); if (p) paths.set(id, p); else missing++ }
    const mdBytes = size(join(lanesDir, `${lane}.md`))
    const skeletonBytes = [...paths.values()].reduce((n, p) => n + size(p), 0)
    lanes.push({
      lane, group: TRUST_LANES.includes(lane) ? 'trust' : 'current',
      entries: (slice.entries ?? []).length, skeletons: paths.size, missingSkeletons: missing,
      mdBytes, jsonBytes: size(join(lanesDir, `${lane}.json`)), skeletonBytes,
      tokensEstimate: tokensEstimate(mdBytes + skeletonBytes),
      _paths: paths,
    })
  }
  const total = (group) => {
    const ls = lanes.filter((l) => l.group === group)
    const union = new Map()
    for (const l of ls) for (const [id, p] of l._paths) union.set(id, p)
    const mdBytes = ls.reduce((n, l) => n + l.mdBytes, 0)
    const skeletonBytes = [...union.values()].reduce((n, p) => n + size(p), 0)
    return { lanes: ls.map((l) => l.lane), entries: ls.reduce((n, l) => n + l.entries, 0), skeletons: union.size, mdBytes, skeletonBytes, tokensEstimate: tokensEstimate(mdBytes + skeletonBytes) }
  }
  const all = folderBytes(join(digestDir, 'skeletons'))
  const trustFolder = folderBytes(join(digestDir, 'trust'))
  return {
    format: 'late-cluster-lane-sizes/1',
    digest: digestDir,
    note: 'tokens are an estimate: bytes / 4. A lane is read as its .md plus each skeleton it points at; skeletons two lanes share are counted once in a group total.',
    lanes: lanes.map(({ _paths, ...l }) => l),
    totals: {
      current: total('current'),
      trust: total('trust'),
      skeletonsFolder: { files: all.files, bytes: all.bytes, tokensEstimate: tokensEstimate(all.bytes) },
      trustFolder: { files: trustFolder.files, bytes: trustFolder.bytes, tokensEstimate: tokensEstimate(trustFolder.bytes) },
    },
  }
}

const kb = (b) => (b >= 10_240 ? `${(b / 1024).toFixed(0)} KB` : `${b} B`)
const n = (x) => x.toLocaleString('en-GB')

export function renderSize(r) {
  if (r.format === 'late-cluster-lane-sizes-year/1') return renderYearSize(r)
  const rows = [['lane', 'entries', 'skeletons', 'lane .md', 'skeleton files', 'tokens (estimate)']]
  for (const l of r.lanes) rows.push([`${l.lane}${l.group === 'trust' ? ' *' : ''}`, n(l.entries), n(l.skeletons) + (l.missingSkeletons ? ` (${l.missingSkeletons} missing)` : ''), kb(l.mdBytes), kb(l.skeletonBytes), `~${n(l.tokensEstimate)}`])
  const t = r.totals
  rows.push(['current lanes', n(t.current.entries), n(t.current.skeletons), kb(t.current.mdBytes), kb(t.current.skeletonBytes), `~${n(t.current.tokensEstimate)}`])
  rows.push(['trust lanes', n(t.trust.entries), n(t.trust.skeletons), kb(t.trust.mdBytes), kb(t.trust.skeletonBytes), `~${n(t.trust.tokensEstimate)}`])
  rows.push(['skeletons/ (all)', '', n(t.skeletonsFolder.files), '', kb(t.skeletonsFolder.bytes), `~${n(t.skeletonsFolder.tokensEstimate)}`])
  if (t.trustFolder.files) rows.push(['trust/ (all)', '', n(t.trustFolder.files), '', kb(t.trustFolder.bytes), `~${n(t.trustFolder.tokensEstimate)}`])
  const w = rows[0].map((_, i) => Math.max(...rows.map((row) => String(row[i]).length)))
  const fmt = (row) => row.map((c, i) => (i === 0 ? String(c).padEnd(w[i]) : String(c).padStart(w[i]))).join('  ')
  return [`Lane sizes for ${r.digest}`, '', fmt(rows[0]), ...rows.slice(1).map(fmt), '', `* a trust lane. ${r.note}`, ''].join('\n')
}

/**
 * The year look back's folder (trust:lanes without a digest): per month, the trust and outside
 * lanes' .md files and the skeletons they point at, then the whole year with each skeleton counted
 * once. Read from the files on disk, not from year.json's own figures.
 */
export function yearSizeReport(dir) {
  dir = resolve(dir)
  const lanesDir = join(dir, 'lanes')
  const year = JSON.parse(readFileSync(join(lanesDir, 'year.json'), 'utf8'))
  const months = []
  const union = new Map()
  let mdTotal = 0
  for (const { month } of year.months ?? []) {
    const row = { month, lanes: {}, entries: 0, mdBytes: 0, skeletons: 0, missingSkeletons: 0, skeletonBytes: 0 }
    const paths = new Map()
    for (const lane of TRUST_LANES) {
      const f = join(lanesDir, `${month}.${lane}.json`)
      if (!existsSync(f)) continue
      const slice = JSON.parse(readFileSync(f, 'utf8'))
      const ids = Array.isArray(slice.skeletons) ? slice.skeletons : laneSkeletonIds(slice)
      const files = new Map((slice.entries ?? []).filter((e) => e.id && e.file).map((e) => [e.id, resolve(dir, e.file)]))
      for (const id of ids) {
        const p = files.get(id) ?? join(dir, 'skeletons', `${id}.json`)
        if (existsSync(p)) paths.set(id, p)
        else row.missingSkeletons++
      }
      const md = size(join(lanesDir, `${month}.${lane}.md`))
      row.lanes[lane] = { entries: (slice.entries ?? []).length, elsewhere: (slice.elsewhere ?? []).length, mdBytes: md }
      row.entries += (slice.entries ?? []).length
      row.mdBytes += md
    }
    row.skeletons = paths.size
    row.skeletonBytes = [...paths.values()].reduce((n, p) => n + size(p), 0)
    row.tokensEstimate = tokensEstimate(row.mdBytes + row.skeletonBytes)
    for (const [id, p] of paths) union.set(id, p)
    mdTotal += row.mdBytes
    months.push(row)
  }
  const skeletonBytes = [...union.values()].reduce((n, p) => n + size(p), 0)
  const tocBytes = size(join(lanesDir, 'year.md'))
  const all = folderBytes(join(dir, 'skeletons'))
  return {
    format: 'late-cluster-lane-sizes-year/1',
    digest: dir,
    note: 'tokens are an estimate: bytes / 4. A month is read as its two lane .md files plus each skeleton they point at; the year total counts each skeleton once and adds year.md.',
    months,
    totals: {
      entries: months.reduce((n, r) => n + r.entries, 0), skeletons: union.size, mdBytes: mdTotal + tocBytes, tocBytes, skeletonBytes,
      tokensEstimate: tokensEstimate(mdTotal + tocBytes + skeletonBytes),
      skeletonsFolder: { files: all.files, bytes: all.bytes, tokensEstimate: tokensEstimate(all.bytes) },
    },
  }
}

export function renderYearSize(r) {
  const rows = [['month', 'entries', 'skeletons', 'lane .md', 'skeleton files', 'tokens (estimate)']]
  for (const m of r.months) rows.push([m.month, n(m.entries), n(m.skeletons) + (m.missingSkeletons ? ` (${m.missingSkeletons} missing)` : ''), kb(m.mdBytes), kb(m.skeletonBytes), `~${n(m.tokensEstimate)}`])
  const t = r.totals
  rows.push(['year (+ year.md)', n(t.entries), n(t.skeletons), kb(t.mdBytes), kb(t.skeletonBytes), `~${n(t.tokensEstimate)}`])
  rows.push(['skeletons/ (all)', '', n(t.skeletonsFolder.files), '', kb(t.skeletonsFolder.bytes), `~${n(t.skeletonsFolder.tokensEstimate)}`])
  const w = rows[0].map((_, i) => Math.max(...rows.map((row) => String(row[i]).length)))
  const fmt = (row) => row.map((c, i) => (i === 0 ? String(c).padEnd(w[i]) : String(c).padStart(w[i]))).join('  ')
  return [`Lane sizes for the year look back in ${r.digest}`, '', fmt(rows[0]), ...rows.slice(1).map(fmt), '', r.note, ''].join('\n')
}
