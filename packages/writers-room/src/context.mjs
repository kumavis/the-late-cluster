// Everything a gate reads, loaded once per gate run: the episode, its plan and sources, the
// week's digest, the cast (studio roster merged with the episode's own cast.js) and the history of
// earlier published episodes' plans.
import { existsSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { addSkeletonPosts, emptyDigest, loadDigest, loadYearDigest, normHandle } from './digest.mjs'
import { TRUST_INDEX, trustLanesMade } from './trust.mjs'
import { episodePaths, listEpisodes, readJson } from './repo.mjs'
import { isExampleHost as exampleHost } from './scan.mjs'
import { loadLedger } from './ledger.mjs'

/** import a plain data module freshly (its mtime busts Node's module cache) */
export async function importFresh(file) {
  const v = statSync(file).mtimeMs
  return import(`${pathToFileURL(file).href}?v=${v}`)
}

export async function loadCast(root, paths) {
  const cast = {}
  const studio = join(root, 'packages', 'show', 'src', 'cast.js')
  if (existsSync(studio)) Object.assign(cast, structuredClone((await importFresh(studio)).CAST ?? {}))
  const houseIds = new Set(Object.entries(cast).filter(([, c]) => !c.guest).map(([id]) => id))
  let episodeCast = {}
  if (paths && existsSync(paths.castJs)) episodeCast = (await importFresh(paths.castJs)).CAST ?? {}
  Object.assign(cast, structuredClone(episodeCast))
  const guests = new Set(Object.entries(cast).filter(([, c]) => c?.guest).map(([id]) => id))
  return { cast, guests, house: houseIds, episodeCast }
}

export const castHandle = (entry) => normHandle(entry?.handle ?? '')
/** a cast entry that stands for nobody real: no handle, or a handle on .example */
export const isInvented = (entry) => !entry?.handle || exampleHost(castHandle(entry))

/**
 * ctx for the gates. `digestDir` defaults to data/weeks/<week>/. The digest is loaded lazily and
 * cached on the returned object.
 */
export async function loadContext({ root, id, week, year = null, digestDir, config, limits, tools, network = false, bibleDir, bibleSnapshot = null, ledgerDir, onlySegment = null, noTrust = false }) {
  const paths = episodePaths(root, id)
  const meta = readJson(paths.episodeJson)
  const ctx = {
    root,
    id,
    // a year run (npm run produce -- --year 2026) is named by its year; `week` is then the year's
    // label, so a brief's "window" and a log line read the same either way
    week: year ?? week,
    mode: year ? 'year' : 'week',
    year,
    runArg: year ? `--year ${year}` : `--week ${week}`,
    noTrust,
    paths,
    meta,
    config,
    limits: limits ?? config.limits,
    tools,
    network,
    bibleDir: bibleDir ?? join(root, 'docs', 'bible'),
    bibleSnapshot,
    ledgerDir: ledgerDir ?? join(root, config.ledger?.dir ?? 'docs/ledger'),
    onlySegment,
    digestDir: digestDir ?? join(root, 'data', 'weeks', week),
    optOutFile: join(root, 'packages', 'scraper', 'config', 'optout.json'),
  }
  // the scraper's digest as it was scraped (what the coverage figures are measured over), and the
  // digest the gates read: the same, plus the trust lanes' own skeletons when this run made them,
  // or, for a year run, the year's skeletons (no digest exists for a year)
  let scraped = null
  let digest = null
  Object.defineProperty(ctx, 'scrapeDigest', {
    get() {
      if (!scraped) scraped = existsSync(join(ctx.digestDir, 'digest.json')) ? loadDigest(ctx.digestDir, { optOutFile: ctx.optOutFile }) : Object.assign(emptyDigest(), { missing: true })
      return scraped
    },
  })
  Object.defineProperty(ctx, 'trustLanes', { get: () => trustLanesMade(ctx) })
  Object.defineProperty(ctx, 'digest', {
    get() {
      if (digest) return digest
      if (ctx.mode === 'year') digest = loadYearDigest(ctx.digestDir, { optOutFile: ctx.optOutFile })
      else if (ctx.trustLanes) {
        digest = existsSync(join(ctx.digestDir, 'digest.json')) ? loadDigest(ctx.digestDir, { optOutFile: ctx.optOutFile }) : Object.assign(emptyDigest(), { missing: true })
        addSkeletonPosts(digest, ctx.digestDir, TRUST_INDEX)
      } else digest = ctx.scrapeDigest
      return digest
    },
  })
  ctx.plan = existsSync(paths.plan) ? readJson(paths.plan) : null
  ctx.sources = existsSync(paths.sources) ? readJson(paths.sources) : null
  ctx.castInfo = await loadCast(root, paths)
  ctx.ledger = loadLedger(ctx.ledgerDir)
  ctx.prod = paths.production
  return ctx
}

function safeJson(f) {
  try {
    return JSON.parse(readFileSync(f, 'utf8'))
  } catch {
    return null
  }
}

