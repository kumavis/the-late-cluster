# packages/trust

Ranks Bluesky accounts by how much the show's seed accounts trust them, month by month, over a
year: a sparse EigenTrust (personalised PageRank) over a local-trust graph built from public
repos. It is the first half of ranking a year of content "through the eyes of" the seeds; the
second half, ranking posts, is not built yet (see "Next").

- Rust, a cargo workspace of two crates. Not an npm workspace and not part of `npm test` or
  `npm run verify`: its tests are `cargo test` (`docs/ARCHITECTURE.md`, "Decisions").
- `eigentrust`: the solver. A library with no I/O whose only dependency is rayon.
- `trust-cli`: the `trust` command. Fetches repos into an event log, then solves it.
- Read-only and unauthenticated: a GET for each DID document and each repo, nothing else.
- Deterministic: the same log, seeds and config give bit-identical trust on any number of
  threads.
- Everything it writes goes to `data/trust/<label>/`, under the gitignored `/data/`. Follow,
  like and interaction relationships are computed with and never committed.

## Run it

From the repo root (`npm run trust -- …` is `cargo run --release` on the `trust` binary):

```sh
npm run trust -- fetch --dids seeds.txt --out data/trust/pilot     # the pilot: at most 20 repos
npm run trust -- extract --car repo.car --did did:plc:… --out data/trust/pilot   # a CAR on disk
npm run trust -- solve --dir data/trust/pilot --seeds seeds.txt --all-months --per-seed
npm run trust -- frontier --dir data/trust/pilot --seeds seeds.txt --top 200 > next.txt
npm run trust -- fetch --dids next.txt --out data/trust/pilot      # and around again

cd packages/trust && cargo test                                    # every test, no network
cargo run --release -p eigentrust --example bench                  # the solver benchmark
```

Every command also takes `--exclude <file>` (repeatable) and `--config <trust.json>`. Exit
codes are the repo's: 0 done, 1 refused or failed (for `fetch`: a repo failed and will be
retried), 2 bad arguments. Errors print as `error: …`.

**Lists.** `--dids`, `--seeds` and `--exclude` take a text file with one DID per line (`#`
comments, extra columns ignored), a JSON array of DIDs or `{ "did": … }` objects, an object
holding such an array under `seeds`, `accounts`, `dids` or `members` (in that order of
preference), or a comma-separated list on the command line. So the scraper's
`config/optout.json` works as `--exclude` as it is, and so does its `membership.json` as
`--seeds`.

**Seeds.** The scraper decides who the seeds are; this package does not reimplement it.
`npm run scrape -- --membership-only` writes `membership.json` (in `data/weeks/<week>/`, or
`--out`), whose `seeds` are the bootstrap list plus whoever the show's account follows, minus
opt-outs and self-labelled bots:

```sh
npm run scrape -- --membership-only --out data/weeks/2026-W49
npm run trust -- fetch --dids data/weeks/2026-W49/membership.json --out data/trust/pilot
npm run trust -- solve --dir data/trust/pilot --seeds data/weeks/2026-W49/membership.json --all-months
```

Given to `--dids`, `membership.json` also yields its `seeds` (not its `members`): the crawl
starts at the seeds and widens through `frontier`.

**The adaptive crawl.** Fetch the seeds, solve, fetch the frontier, solve again, until the
unfetched share is under 5% (`frontier.stopShare`). An account whose repo was never fetched has
no outgoing edges, so its trust returns to the seeds: the unfetched share is how much of the
answer rests on accounts the crawl has not read.

## Commands

### `trust fetch --dids <list> --out <dir> [--since <date>] [--max-repos 20] [--max-bytes <n>]`

For each DID, in the order given: skip it if it is excluded or already settled in
`repos.tsv`; resolve its DID document (`plc.directory/<did>`, or
`https://<host>/.well-known/did.json` for `did:web`) for the PDS and handle; GET
`com.atproto.sync.getRepo?did=…` from that PDS; parse the CAR while it streams in; write events
and posts to the log; discard the CAR. Prints the pilot report: per repo the DID, host, bytes,
seconds, status, events and posts kept, and record counts by collection; then totals and the
request count.

- `--max-repos` (config `fetch.maxRepos`, 20) is a hard budget of repos attempted in one run.
- `--max-bytes` (config `fetch.maxRepoBytes`, 256 MiB) is the per-repo ceiling. A repo over it
  is abandoned mid-download (or before, when the server sends a length) and recorded as
  `too-big`.
- `--since` (a year `2025`, a date or a date-time; default `fetch.lookbackDays`, 455, before
  now) drops older events and posts. Follows are kept whatever their age.
- A repo is resumable: rows in `repos.tsv` with status `ok`, `too-big`, `not-found` or
  `excluded-label` are settled and never asked for again. A network error, a 5xx after the
  retries, or a 401/403 writes nothing, so the next run tries again. Only 404, 410 and a 400
  with an XRPC `Repo…` error (`RepoNotFound`, `RepoTakendown`, `RepoDeactivated`,
  `RepoSuspended`) settle as `not-found`.
- An account whose handle (from its DID document) is on an exclusion list is dropped before its
  repo is requested and leaves no row.

### `trust extract --car <file> --did <did> --out <dir> [--since <date>]`

The same extraction from a CAR on disk: what the tests drive, and how a person can run the
pilot by hand on a repo downloaded some other way. The CAR's commit must name `--did`. An
excluded DID is refused (exit 1). A DID already settled is a no-op.

### `trust solve --dir <dir> --seeds <list> [--month 2026-03 | --all-months] [--per-seed] [--top 1000]`

Builds each month's local-trust matrix from the log (see "Weights and time"), solves it, and
writes `trust/<month>.bin`, `trust/<month>.tsv` and, with `--per-seed`,
`trust/<month>.per-seed.tsv`. With no month, the latest month in the log. `--all-months` runs
from the first month that has an interaction (follows with no usable date sit in 1970-01) to
the last, each month warm-started from the one before; a single `--month` warm-starts from the
previous month's `.bin` when there is one. One line per month: accounts, edges, iterations,
residual, the unfetched share and the time.

### `trust frontier --dir <dir> --seeds <list> [--top 200] [--month …] [--out <file>]`

Solves the latest month (or `--month`) and prints the highest-trust accounts whose repos are not
in the log and can still be fetched, one DID per line (to stdout, or `--out`), ready for the
next `fetch --dids`. The unfetched share goes to stderr with the stopping rule.

## The maths

```
t' = (1 - a) · (Cᵀ t + d · p) + a · p          d = Σ t_i over dangling i
```

`C` is the row-normalised local trust (`c_ij` is i's share of its outgoing weight that goes to
j), `p` the pre-trust, uniform over the seeds, and `a` the restart weight (0.15). A dangling
account (no outgoing weight: every unfetched account, and any fetched one that interacted with
nobody in the window) gives its trust back to `p`. `t'` is renormalised every step; the loop
stops when the L1 change is under 1e-9, or after 200 iterations (the month's line says
`NOT converged` then).

**Storage.** The transpose in CSR: `row_ptr: Vec<u64>`, `col: Vec<u32>` (the sources),
`val: Vec<f32>` (the normalised `c_ij`). Each output entry is an independent dot product, so
rows are cut into contiguous ranges of equal *entry* counts (bisecting `row_ptr`) and computed
in parallel. Building from `(src, dst, w)` triples is parallel too: sort by `(src, dst)`, merge
duplicates, drop self-edges, normalise each source's row, sort by `(dst, src)`, prefix-sum.

**Determinism.** Each row is summed in stored order with an `f64` accumulator; the dangling
mass, the norm and the L1 change are reduced in fixed chunks of 16,384 combined in order; and
duplicate edges are summed in a fixed order (the weight is part of the sort key). Trust is
bit-identical on 1, 2 and 8 threads (tested).

**Per seed.** `--per-seed` solves one one-hot pre-trust vector per seed, all at once, with
the vectors interleaved so each matrix entry is read once for all of them. Trust is linear in
`p` only up to normalisation: the fixed point is `y / |y|₁` with `y = a (I - (1-a) Cᵀ)⁻¹ p`
(Gleich, "PageRank beyond the web", 2015). So the uniform answer is not the plain average of the
one-hot answers but a weighted one, each weighted by `|y_s| = a / (a + (1-a) d_s)`, recovered
from its own dangling mass `d_s`. `per-seed.tsv` gives, for each top account, the share of its
trust that arrives from each seed; the shares sum to 1. The identity is exact in real arithmetic
and holds to about 1e-8 with `c_ij` stored as `f32` (tested).

## Weights and time

`config/trust.json`. For month M, with its end E (the first second of the next month):

```
w(i→j) = follow · [i follows j, follow created before E]
       + ln(1 + Σ kind · 2^(-(E - t) / halfLife))     over i's events towards j with E - window ≤ t < E
```

Starting weights: reply 3, quote 3, repost 2, like 1, mention 1, follow 2; `windowDays` 90,
`halfLifeDays` 30. The log keeps raw events, so changing a weight needs no new fetch, only a new
solve. Exclusions are removed as rows and columns before anything is computed.

**The likes switch.** `likes.enabled` is **true** (the owner's ruling, 6 December 2026): likes
are public records in each account's repo, and the show reads them to decide where it looks. Who
liked what is computed with and never committed, quoted or shown. With the switch false, `fetch`
and `extract` skip like records while parsing (repo-stream's block processor empties them before
they are held, and no like event is written), and `solve` ignores any like event already in a
log (it says how many); only the number of like records in each repo is counted, from the repo's
keys. A log fetched with the switch off has no likes in it, so turning it on means a new fetch.

## What it records

`data/trust/<label>/` (gitignored):

| file | what |
|---|---|
| `accounts.tsv` | `id<TAB>did`; ids from 0 in order of first sight, so line n is id n-1 |
| `subjects.tsv` | `id<TAB>at-uri` for posts that received an event; ids from 1 (0 means none), line n is id n |
| `repos.tsv` | the resume state, with a header: `did pds rev fetchedAt bytes status handle flags records events posts`; `records` is `collection=count,…`; `flags` holds `no-unauthenticated`, `spilled` (the CAR did not fit in memory) or why a repo was not found |
| `events/<yyyy-mm>.bin.zst` | fixed 20-byte little-endian records `src:u32 dst:u32 time:u32 subject:u32 kind:u8 pad[3]`, zstd, one frame per repo; kinds 1 reply, 2 quote, 3 repost, 4 like, 5 mention, 6 follow; the month is the event's own (UTC) |
| `posts/<yyyy-mm>.jsonl.zst` | the fetched accounts' own posts, one JSON object per line, one frame per repo |
| `trust/<yyyy-mm>.bin` | the trust vector: `f64` little-endian, indexed by account id (unseen seeds after the log's accounts) |
| `trust/<yyyy-mm>.tsv` | the top N: `rank did handle trust fetched seed` |
| `trust/<yyyy-mm>.per-seed.tsv` | the top N with each seed's share of their trust |

**Events.** From each fetched account's own records: a reply (to the parent's author, subject the
parent post), a quote (`app.bsky.embed.record` or `recordWithMedia`, to the quoted author,
subject the quoted post), a repost and a like (to the post's author, subject the post; a like or
repost of a feed or list is not a post and is skipped), a mention (each mention facet's DID once
per post, no subject) and a follow (no subject). A record's time is its `createdAt`, or the time
in its TID record key when `createdAt` is missing, unparseable or more than a day in the future.
Self-events stay in the log (a self-reply is a thread) and are dropped when a matrix is built.

**Posts** use the scraper's `posts.jsonl` field names where the repo record has them: `uri`,
`authorDid`, `text`, `createdAt`, `langs`, `reply` (`root`, `parent`), `quote` (`uri`), `links`
(`url`, `domain`; from link facets and an external embed, `bsky.app` post links left out),
`tags` (facet and record tags, lowercased), `labels` (self-labels) and `mentions` (`did`, and the
facet's `text`). No hydrated counts, handles or display names: those come later from the
AppView.

**All or nothing.** A repo is committed at once. The lengths of every file about to grow are
written to `.pending` first, then the appends, then the row in `repos.tsv`, then `.pending` is
removed. If a run dies in between, the next open truncates every file back, so resuming never
duplicates events.

## Consent

The scraper's rules apply (`packages/scraper/README.md`, "Consent and safety"):

- **The opt-out list** (`packages/scraper/config/optout.json`, path in `optOut.path`) is always
  read, with every `--exclude`. An excluded DID is never requested or extracted and leaves no
  row; in `solve` and `frontier` it is removed as a row and a column and never listed. A handle
  on the list matches an account whose DID document named it when fetched; `solve` says how many
  handles matched nobody. Prefer DIDs.
- **`!no-unauthenticated`**: a repo whose profile carries this self-label keeps nothing but the
  label (status `excluded-label`) and is excluded like an opt-out, as the scraper treats it.
- Nothing here decides who appears on the show. Trust only orders where to look; every consent,
  topic and tone rule still applies downstream.
- The log is private working data under `/data/`. Follow, like and interaction relationships are
  never committed, printed in a report or quoted.

## Politeness

Copied from the scraper (`config/client.json`): the generic User-Agent
`weekly-digest-scraper/0.1` (never a project, show or person name; `SCRAPER_USER_AGENT`
overrides it, and a User-Agent naming the show or carrying an address is refused); read-only,
unauthenticated GETs; at most `perHostConcurrency` (2) requests in flight per host and
`minIntervalMs` (150) between request starts on a host, with `concurrency` (4) repos at a time
overall; retries on 429, 5xx and network errors (up to 5, exponential from 1 s), honouring
`retry-after` and `ratelimit-reset`, and pausing a host early when `ratelimit-remaining` is
nearly zero; the hard repo budget and the per-repo ceiling above. `HTTPS_PROXY` and `NO_PROXY`
are honoured, and certificates come from the system store plus `SSL_CERT_FILE` /
`SSL_CERT_DIR` (rustls with the platform verifier), so a custom CA bundle works.

## Config

`config/trust.json`, with `$comment` fields:

| key | default | what |
|---|---|---|
| `weights.*` | 3, 3, 2, 1, 1, 2 | reply, quote, repost, like, mention, follow |
| `time.windowDays`, `time.halfLifeDays` | 90, 30 | the trailing window and the decay |
| `likes.enabled` | true | see "The likes switch" |
| `solve.restart`, `tolerance`, `maxIterations`, `top` | 0.15, 1e-9, 200, 1000 | the solver, and rows written per month |
| `frontier.top`, `stopShare` | 200, 0.05 | how many to list, and when the crawl can stop |
| `fetch.*` | see the file | politeness, budget, ceiling, memory limit before spilling to disk, lookback |
| `optOut.path` | the scraper's `optout.json` | relative to the config's folder |

## Measured

The solver (`cargo run --release -p eigentrust --example bench`): a synthetic power-law graph,
1,000,000 accounts and 20,000,000 raw edges (19,947,378 after merging), skewed out- and
in-degrees, on this container's 4 cores, 6 December 2026 (a second run was within 15%):

| | 1 thread | 4 threads |
|---|---|---|
| build (sort, merge, normalise, transpose) | 3.14 s | 1.16 s |
| one iteration | 102 ms | 25 ms |
| solve to 1e-9 (17 iterations) | 1.74 s | 0.43 s |
| warm restart from the answer | 0.12 s | 0.04 s |
| 8 seeds at once, one iteration | 383 ms | 93 ms |

A random graph mixes fast; a real graph needs more iterations (30 to 59 per month on the two
sample repos below, 68 to 85 for the per-seed solve), so budget per iteration, not per solve.

Extraction: repo-stream's own sample CARs (real repos shipped with the crate, read once by hand
and not kept) parse with no undecodable record; the 5.2 MB one (3,021 posts, 7,192 likes
skipped, 3,984 events kept) takes 0.16 s in a release build.

**Not measured.** Nothing has been fetched from Bluesky: plc.directory, the PDS hosts and the
AppView were unreachable from the container this was built in. The fetch path is tested against
a local stand-in server (DID documents, getRepo, a 429 with `retry-after`, a missing repo, a
streamed repo over the ceiling, the budget, resume, the User-Agent), and TLS through the
container's proxy with its CA bundle was checked against another HTTPS host. Real repo sizes,
PDS rate limits and the time a pilot takes are what the first pilot run is for.

## Tests

`cargo test` in `packages/trust`: no network, nothing outside a temporary folder.

- `eigentrust`: a dense reference on 20 random graphs; hand-worked 3- and 4-node graphs; the
  builder (duplicates, self-edges, bad weights, input order); sums to 1; an empty row; an
  isolated seed; bit-identity on 1, 2 and 8 threads (build, single and multi solves); multi
  columns against single solves; the per-seed parts summing to the uniform answer; warm starts;
  balanced row ranges; bad inputs.
- `trust-cli`: repo CARs built in the tests (`tests/support`: a DAG-CBOR encoder, an atproto MST
  writer and a CARv1 writer; repo-stream checks key order and MST depth when it walks them).
  Extracted events and posts field by field; no like event with the switch off and one with it
  on; `!no-unauthenticated`; a commit for the wrong DID; a 600-key MST several levels deep and a
  TID date fallback; a CAR over the memory limit spilling to disk; month partitioning and the
  20-byte record round trip; resume state and a crash rolled back mid-commit; exclusions
  removing rows and columns; the month weights against the formula; extract, solve and frontier
  end to end through the binary; fetch against the stand-in server; bad arguments.

## Limits

- A repo is a snapshot. A deleted post, like, repost or follow is gone from it, so past months
  are reconstructed from what still stands: an unfollow erases the follow from every month, and
  someone who cleans out old posts looks quieter in the past than they were.
- Commit signatures are not verified; the PDS named in the DID document is trusted.
- An unfetched account is dangling by construction, so the ranking leans on the fetched
  neighbourhood until the unfetched share is small.
- `solve` holds the window's events and every follow in memory. That is fine for the pilot and
  the first rounds of the frontier; a full-network log would need the months streamed.
- `subjects.tsv` and `accounts.tsv` are loaded whole on every open.
- Handles on an exclusion list match only accounts whose DID documents were read by `fetch`.
- `did:web` with a path is not supported.

## Next

- `trust rank` (not built): rank a year of posts by the trust of who replied to, quoted and
  reposted them (the `subject` of each event), then hydrate the counts from the AppView.
