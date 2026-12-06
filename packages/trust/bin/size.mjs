#!/usr/bin/env node
// npm run trust:size -- --digest <scrape folder, or a year look back folder> [--json]
//
// For each lane in <digest>/lanes/: entries, distinct skeletons, bytes of the lane's .md and of
// the skeletons it points at, and a token estimate (bytes / 4); totals for the current lanes, the
// trust lanes and the whole skeletons/ folder (packages/trust/README.md, "The size report"). For a
// year look back folder (lanes/year.json, trust:lanes without --digest): per month and in total.
// Reads files only. Exit 0 done, 1 failed, 2 bad arguments.
import { parseArgs } from 'node:util'
import { sizeReport, renderSize } from '../lib/size.mjs'

const USAGE = 'usage: npm run trust:size -- --digest <scrape folder or data/year/<label>> [--json]\n'
let args
try {
  args = parseArgs({ options: { digest: { type: 'string' }, json: { type: 'boolean' }, help: { type: 'boolean' } } }).values
} catch (e) {
  process.stderr.write(`error: ${e.message}\n${USAGE}`)
  process.exit(2)
}
if (args.help) { process.stdout.write(USAGE); process.exit(0) }
if (!args.digest) { process.stderr.write(`error: --digest is required\n${USAGE}`); process.exit(2) }
try {
  const r = sizeReport(args.digest)
  process.stdout.write(args.json ? JSON.stringify(r, null, 2) + '\n' : renderSize(r))
} catch (e) {
  process.stderr.write(`error: ${e.message}\n`)
  process.exit(1)
}
