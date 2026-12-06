// The seeds' DIDs from the scraper's output, one per line, for `trust --seeds`.
//
// membership.json (npm run scrape -- --membership-only) holds them as `seeds`; digest.json (a
// full scrape) as `stats.cluster.seedList` and as members marked `seed`. Its top-level
// `members` is everyone in the cluster, which is why `trust` refuses a digest as --seeds and
// this helper exists. The scraper's opt-out list is applied again on the way out.

import { readFileSync, existsSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { Consent } from '../../scraper/src/consent.js'
import { CompareError } from './compare.mjs'

/** Find the file: a membership.json or digest.json, or a folder holding one (membership first). */
export function seedSource(path) {
  if (!existsSync(path)) throw new CompareError(`${path}: not found`)
  if (!statSync(path).isDirectory()) return path
  for (const f of ['membership.json', 'digest.json']) if (existsSync(join(path, f))) return join(path, f)
  throw new CompareError(`${path}: no membership.json or digest.json (run npm run scrape first)`)
}

/** { dids, label, from, excluded } */
export function seedsFrom(file, optOut = { accounts: [] }) {
  const j = JSON.parse(readFileSync(file, 'utf8'))
  const format = String(j.format ?? '')
  let rows
  if (format.startsWith('late-cluster-membership/')) rows = j.seeds ?? []
  else if (format.startsWith('late-cluster-digest/')) rows = [...(j.stats?.cluster?.seedList ?? []), ...(j.members ?? []).filter((m) => m.seed)]
  else throw new CompareError(`${file}: neither membership.json nor digest.json (format ${JSON.stringify(j.format)})`)
  const consent = new Consent({ optOut: optOut.accounts ?? [] })
  for (const r of rows) consent.see(r.did, r.handle)
  const dids = []
  let excluded = 0
  for (const r of rows) {
    if (!r?.did || !String(r.did).startsWith('did:') || dids.includes(r.did)) continue
    if (consent.excludedDid(r.did) || (r.handle && consent.excludedHandle(r.handle))) { excluded++; continue }
    dids.push(r.did)
  }
  return { dids, label: j.window?.label ?? null, from: file, excluded }
}

export function seedsText({ dids, label, from, excluded }) {
  const head = `# seeds from ${from}${label ? ` (window ${label})` : ''}: ${dids.length}${excluded ? `, ${excluded} excluded` : ''}\n`
  return head + dids.map((d) => `${d}\n`).join('')
}
