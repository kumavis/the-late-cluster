# packages/trust

Ranks Bluesky accounts by how much the show's seed accounts trust them, month by month, over a
year: a sparse EigenTrust (personalised PageRank) over a local-trust graph built from public
repos. Then ranks posts and threads "through the eyes of" the seeds, for any window, by the
trust of the accounts that replied to, quoted, reposted or liked them; and compares that, side
by side, with what the scraper's digest found for the same window.

- Rust, a cargo workspace of two crates. Not an npm workspace; the Rust is not part of
  `npm test` or `npm run verify`: its tests are `cargo test` (`docs/ARCHITECTURE.md`,
  "Decisions").
- `eigentrust`: the solver. A library with no I/O whose only dependency is rayon.
- `trust-cli`: the `trust` command. Fetches repos into an event log, solves it, crawls outward
  from the seeds, and ranks posts.
- Node, builtins only: `bin/compare.mjs` (`npm run trust:compare`), the side-by-side, and
  `bin/seeds.mjs`, the seeds' DIDs from the scraper's output. Their tests
  (`test/*.test.mjs`) run in the root `npm test` with nothing installed and never call cargo.
- Read-only and unauthenticated: a GET for each DID document and each repo, nothing else.
- Deterministic: the same log, seeds and config give bit-identical trust on any number of
  threads.
- Everything it writes goes to `data/trust/<label>/`, under the gitignored `/data/`. Follow,
  like and interaction relationships are computed with and never committed.

## Run it

Needs Rust 1.90 or newer (`rust-version` in `Cargo.toml`): the store that `repo-stream` spills large
repos to requires it. With rustup, `rustup toolchain install 1.97.0` adds one without changing the
default, and `RUSTUP_TOOLCHAIN=1.97.0` in front of a command uses it.

From the repo root (`npm run trust -- …` is `cargo run --release` on the `trust` binary):

```sh
npm run trust -- fetch --dids seeds.txt --out data/trust/pilot     # the pilot: at most 20 repos
npm run trust -- extract --car repo.car --did did:plc:… --out data/trust/pilot   # a CAR on disk
npm run trust -- solve --dir data/trust/pilot --seeds seeds.txt --all-months --per-seed
npm run trust -- frontier --dir data/trust/pilot --seeds seeds.txt --top 200 > next.txt
npm run trust -- fetch --dids next.txt --out data/trust/pilot      # and around again
npm run trust -- crawl --dir data/trust/pilot --seeds seeds.txt --max-repos 200 --max-rounds 8   # all of that, in one
npm run trust -- rank --dir data/trust/pilot --seeds seeds.txt --since 2026-11-27 --until 2026-12-04
npm run trust:compare -- --digest data/ranges/<label> --rank data/trust/pilot/rank/<label>
node packages/trust/bin/seeds.mjs --from data/weeks/2026-W49 --out seeds.txt   # seeds from a scrape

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
Every `npm run scrape` writes `membership.json` beside its digest, and
`npm run scrape -- --membership-only` writes it alone, quickly (in `data/weeks/<week>/`, or
`--out`); its `seeds` are the bootstrap list plus whoever the show's account follows, minus
opt-outs and self-labelled bots:

```sh
npm run scrape -- --membership-only --out data/weeks/2026-W49
npm run trust -- fetch --dids data/weeks/2026-W49/membership.json --out data/trust/pilot
npm run trust -- solve --dir data/trust/pilot --seeds data/weeks/2026-W49/membership.json --all-months
```

Given to `--dids`, `membership.json` also yields its `seeds` (not its `members`): the crawl
starts at the seeds and widens through `frontier`. A full scrape's `digest.json` is refused as a
list: its top-level `members` is the whole cluster, not the seeds. `bin/seeds.mjs` reads either
file (or the folder holding them, `membership.json` first) and writes the seeds' DIDs one per
line, the opt-out list applied again; see "Running a window both ways".

**The adaptive crawl.** Fetch the seeds, solve, fetch the frontier, solve again, until the
unfetched share is under 5% (`frontier.stopShare`); `trust crawl` does exactly that. An account
whose repo was never fetched has no outgoing edges, so its trust returns to the seeds: the
unfetched share is how much of the answer rests on accounts the crawl has not read.

## Running a window both ways

The owner's question for episode four: what does the current approach (the scraper) find for a
window, and what does the EigenTrust approach find for the same window? On a machine that can
reach Bluesky, from the repo root:

```sh
# 1. The scraper's digest for the window. With no window given it runs from the previous aired
#    episode's date (the ledger, docs/ledger/) to now, and writes data/ranges/<label>/; the
#    first lines it prints are the window and the folder. For episode four, that is the window.
npm run scrape
W=data/ranges/<label>                       # the folder it printed
#    The seeds it used, one DID per line (the opt-out list applied again):
node packages/trust/bin/seeds.mjs --from $W --out data/trust/ep4/seeds.txt
#    The scrape also wrote $W/membership.json: the seeds and every member's membership score,
#    which step 5 uses to order the members. (To start the crawl before the full scrape
#    finishes: npm run scrape -- --membership-only --out $W writes it first; the full scrape
#    then writes it again, for the same window, with exactly the digest's members. `trust`
#    takes membership.json as --seeds directly. Never digest.json: its top-level `members` is
#    the whole cluster, and `trust` refuses it.)

# 2 and 3. Fetch the seeds, then solve, fetch the frontier, and again, until under 5% of the
#    trust sits on unfetched accounts or the budget runs out. --since bounds what is kept:
#    the window plus the 90-day trust window (time.windowDays) before it; five weeks needs
#    about 125 days (35 + 90). A bigger budget is a longer, politer crawl, not a faster one.
npm run trust -- crawl --dir data/trust/ep4 --seeds data/trust/ep4/seeds.txt --since 125d \
  --max-repos 500 --max-rounds 10

# 4. Rank the digest's exact window: its window.start and window.end, from $W/digest.json.
npm run trust -- rank --dir data/trust/ep4 --seeds data/trust/ep4/seeds.txt \
  --since <window.start> --until <window.end>
#    -> data/trust/ep4/rank/<label>/, the label in the scraper's form

# 5. Side by side: compare.json and compare.md in data/compare/<digest label>__<rank label>/.
npm run trust:compare -- --digest $W --rank data/trust/ep4/rank/<label>
```

Where the seeds are, exactly: `membership.json` `seeds[].did` (with `handle` and `reason`);
`digest.json` `stats.cluster.seedList[].did`, and the members marked `seed: true`. In the default
`show-follows` mode they are the bootstrap list plus whoever the show's account follows, read
fresh each run, minus opt-outs and self-labelled bots, so step 1's seeds are the ones that
window was scraped with.

**`trust:compare`** (`bin/compare.mjs`, Node builtins only)
`--digest <scrape folder or digest.json> --rank <rank folder> [--top 30] [--out <dir>]
[--optout <file>] [--allow-window-mismatch]`. It refuses (exit 1) when the two windows' starts or
ends differ by more than a day, naming the `--since`/`--until` to rank with, unless
`--allow-window-mismatch`. It writes:

1. **Accounts**: the scraper's members (ranked by the membership score from the
   `membership.json` every scrape writes beside its digest; a scrape folder from before 6
   December 2026 has none, and then the members are taken in the digest's own order, seeds
   first, which is not the membership score, and the file says so) against trust's top N: the
   overlap and its share, Spearman's rho on the overlap (and over every member trust lists);
   the strongest trust accounts that are not members, the first 15 from trust's whole list
   (not only its top N, which can be all members), with their trust rank and the show's own
   account left out; the members trust ranks lowest, ten of them: members trust does not list
   at all come first, marked "not listed", then the lowest trust ranks, and the heading says
   how many are unlisted; seeds marked `scraper`, `trust` or both.
2. **Stories**: for the digest's top N stories, the trust rank of the best thread and post that
   share an address with it (any post or context address in the story, a reply's root, the
   thread anchor, a trust post's thread root, and every post `skeletons/by-post.json` assigns to
   the story: digest.json carries at most 40 posts a story), or "not found by trust"; for trust's top N
   threads, the story holding them, or "not in the digest". Overlap at 10 and 30, both ways.
3. **What each alone found**: the top items unique to each side, as addresses and counts.
4. **Concentration**: the share of each side's top N from its ten most frequent authors (a
   story by its lead post's author, a thread by its root's), the share by authors the show
   has featured before, where the digest's `authors` marks it, and every author holding three
   or more of a side's top N, with the count: a diversity guard for the reader, which changes
   neither ranking (`trust rank --max-per-author` is the one that does).
5. How to read it, and both runs' metadata.

Consent in the comparison: it never reads or prints post text (not even the digest's headlines).
The scraper's own `Consent` class and `config/optout.json` are applied to every account,
matched by DID and by every handle either side has seen; posts the digest marks `redacted`,
about the show (`aboutShow`) or consent-marked (`consent`), and stories it leaves out
(`outOfBounds`) or moves to the reviewers (`aboutShow`), are removed from both sides before the
top N is taken, and only counted. On the trust side the show's own posts, and every post and
thread rooted on one, are withheld too and counted apart: the show's account as the scraper
resolves it (`showDids` in its `src/tagged.js`: `show.config.json`'s `bluesky.did`, or
`config/cluster.json`'s `showAccount.did` when set, and any DID in `config/show.json`'s
`handles`), plus any account either side has seen under one of the show's handles. Handles are printed for accounts the digest lists (its
`authors` and `members`); any other account appears as its DID. The output goes under `/data/`
(gitignored) by default and says in its first lines that it is private and never committed; an
`--out` inside the repository but outside `data/` gets a warning.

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
- `--since` (a year `2025`, a date, a date-time, or `<n>d` for n days before now; default
  `fetch.lookbackDays`, 455, before now) drops older events and posts. Follows are kept whatever
  their age. `extract` and `crawl` take the same `--since`.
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

### `trust crawl --dir <dir> --seeds <list> [--max-repos 200] [--max-rounds 8] [--since <date>] [--top 200] [--month …] [--max-bytes <n>]`

The adaptive crawl as one command, built from `fetch` and `frontier`. Round 1 fetches the
seeds; every round then solves the latest month (or `--month`) and fetches the next `--top`
(`frontier.top`) frontier accounts. It stops at the first of: the unfetched share under
`frontier.stopShare`; the budget spent (`--max-repos`, config `crawl.maxRepos`, 200: repos
attempted over the whole crawl, already-settled repos not counted); `--max-rounds` (config
`crawl.maxRounds`, 8); nothing left that can be fetched. One HTTP client serves every round, so
the politeness is `fetch`'s throughout (per-host pacing, retries, the ceiling). Each round
prints `fetch`'s report and then one line:

```
round 2: fetched 2 repos (ok=2); 3 repos in the log; 2026-11 unfetched share 31.2%; frontier 1; budget left 7
crawl: stopped: the unfetched share is under 5.0%; 4 repos attempted, 0 failed and will be asked for again; 9 requests
```

Exit 1 when any repo failed (it is not recorded, so a second `crawl` asks again); resuming a
crawl on the same `--dir` skips everything settled.

### `trust rank --dir <dir> --seeds <list> (--month 2026-03 | --since <date> --until <date> | --all-months) [--top 1000] [--per-month 300] [--accounts 1000] [--max-per-author 0] [--followers <tsv>] [--label <name>]`

Ranks the posts acted on inside the window, and their threads, by the trust of who acted.

```
score(post) = Σ over distinct accounts u that replied to, quoted, reposted or liked the post
              in the window:  max over u's actions on it of  trust_M(u) × weight(kind)
```

- `M` is the month of the action, and `trust_M` that month's solved vector: an action on
  31 March uses March's trust, one on 1 April April's. The weights are `weights.reply`,
  `quote`, `repost`, `like` (3, 3, 2, 1). No decay inside the window.
- Each account counts once per post, at its strongest action; one that liked and reposted counts
  at the repost. The post's own author (the DID in its at-uri) never counts. Mentions and
  follows have no post and do not count. Likes count: `likes.enabled` is on by the owner's
  ruling of 6 December 2026. With the switch false they count for nothing, here and in the
  trust behind it, and `rank.json` says `"likes": false`.
- **Threads.** A post's thread root is known when the log holds the post (a fetched account's
  own reply names its root) or a reply to it (a fetched account replied to it, so it sits in
  that reply's thread). Otherwise the post is its own thread. A thread's score is the same sum
  over its posts, each account counted once per thread at its strongest action anywhere in it.
- **Exclusions** (the opt-out list, `--exclude`, `excluded-label` repos, handles matched as in
  `solve`) remove an account as an actor and as an author: an excluded author's posts are never
  scored or listed, not even as an address, and nor is a post in a thread whose root an
  excluded account wrote (the scraper leaves such a story out whole).
- **The show's own account** is set aside the same way, because the digest moves posts about
  the show to the reviewers and the two sides should be ranking the same kind of thing: a post
  the show wrote, and every post in a thread rooted on one, is left out, and the show never
  counts as an actor. `rank.json` gives `show` (the DIDs and handles used) and counts
  `showAuthorActions`, `showThreadActions`, `showActorActions` and `showPostsLeftOut`. The
  show's account comes from config `show`: `path` (the root `show.config.json`, `bluesky.did`
  and `handle`), `handlesPath` (the scraper's `config/show.json`, `handles`: DIDs, and handles
  matched against fetched repos) and `clusterPath` (the scraper's `config/cluster.json`,
  `showAccount.did`), each relative to the config file. **Solve is unchanged**: the show's
  account stays in the trust matrix like any account. It is not a seed (its follows are), so
  its trust is only what the seeds give it, and leaving it in keeps the trust the seeds pass
  through it to the accounts it follows and interacts with; `accounts.tsv` can list it.
- **One author's share** (`--max-per-author N`, config `rank.maxPerAuthor`, 0 = off, the
  default): at most N threads by one root author in `threads.tsv`, that author's best first;
  later ones are skipped (the ranks close up) and counted as `threadsOverAuthorCap` in
  `rank.json` (over every thread scored, so it can count ones below `--top`). `posts.tsv` and
  every score are unchanged. With the cap off the list is exactly what it was.
- **Trust vectors** are reused or solved: each `solve` and `rank` writes `trust/<month>.key`
  beside `trust/<month>.bin`, a fingerprint (FNV-1a 64) of the config file's bytes, the lengths
  of `accounts.tsv`, `subjects.tsv` and `repos.tsv` (append-only: they grow with every repo
  committed, so any change to the log changes them), the seeds and the excluded accounts. A
  `.bin` with no `.key`, a different key or the wrong length is stale, and `rank` solves that
  month again (warm-started from the month before) and writes `.bin`, `.tsv` and `.key`. So
  fetching one more repo, changing a weight, the likes switch, the seeds or the exclusions
  re-solves; re-running the same rank reuses.
- `--all-months`: every month from the first with an interaction to the last, each ranked as its
  own window; the best `--per-month` (`rank.perMonth`, 300) posts and threads of each month are
  kept, so a post can appear once per month it was acted on. `--top` (`rank.top`, 1000) caps a
  single window's posts and threads.
- **Size.** Follower counts are not in the log (they come from the AppView), so nothing
  size-adjusted is computed offline. Given `--followers` (a TSV of `did<TAB>followers`, header
  allowed), `posts.tsv` gains `followers`, `adjusted = score / ln(10 + author followers)` and
  `adjusted_rank` (by `adjusted`, among posts whose author has a count; others show `-`). Trust
  and `score` are unchanged.
- Deterministic: every sum is taken in a fixed order (by post, then account id), ties are broken
  by address, and `rank.json` holds no clock time, so the same log, seeds, exclusions and config
  give byte-identical files (tested, including after the vectors are deleted and solved again).

It warns when the log's first action is later than the start of the first month's trust window
(`time.windowDays` before the window): fetch with an earlier `--since`.

Output in `<dir>/rank/<label>/` (the label defaults to the month, `all-months`, or the window's
ends in the scraper's form, `2026-11-27T0000Z_2026-12-04T0000Z`):

| file | what |
|---|---|
| `posts.tsv` | `rank score uri author month actors replies quotes reposts likes thread_root text_known` (+ `followers adjusted adjusted_rank`); `month` is the month of the post's first counted action (with `--all-months`, the month it was ranked in); the kind columns count distinct accounts, so one account can be in two; `thread_root` is `-` when unknown; `text_known` is 1 when the log holds the post itself (by a fetched account). No post text. |
| `threads.tsv` | `rank score root author month posts actors root_known`; `root` is the lone post's address when `root_known` is 0 |
| `accounts.tsv` | `rank did handle trust fetched seed`: the mean of the window's monthly vectors, top `--accounts` (`rank.accounts`, 1000) |
| `hydrate.txt` | the addresses in `posts.tsv` with `text_known` 0, in rank order: the posts a later AppView `getPosts` step must hydrate (not built here) |
| `rank.json` | `format: late-cluster-trust-rank/1`: the window (`start`, `end`, `months`), likes on or off, the action weights, `configHash`, `trustKey`, the seeds, accounts and fetched repos, the unfetched share per month and its mean, the limits (with `maxPerAuthor`), `show` (the show's DIDs and handles), counts (actions in the window, counted, self-actions, excluded actors, authors and threads, the show's as actor, author and thread root and its posts left out, likes ignored, posts and threads scored and written, threads over the author cap, hydrate) and warnings |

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
| `trust/<yyyy-mm>.key` | the freshness key of the `.bin` beside it (see `trust rank`) |
| `rank/<label>/` | `trust rank`'s output (see above) |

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
  never committed, printed in a report or quoted. So are `rank`'s outputs and the comparison:
  rankings of who attends to whom. `rank` writes no post text (`text_known` only says whether
  the log holds it), and an excluded account's posts never appear, not even as an address.
- The show's own posts, and threads rooted on them, are left out of `rank` and of the
  comparison's trust side and counted, as the digest moves posts about the show to the
  reviewers. This is a matter of like for like, not consent; the show stays in the trust matrix.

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
| `rank.top`, `perMonth`, `accounts`, `maxPerAuthor` | 1000, 300, 1000, 0 | posts and threads for one window, per month with `--all-months`, rows in the window's `accounts.tsv`, threads one root author may hold in `threads.tsv` (0: no cap) |
| `crawl.maxRepos`, `maxRounds` | 200, 8 | `trust crawl`'s budget of repos over the whole crawl, and its rounds |
| `fetch.*` | see the file | politeness, budget, ceiling, memory limit before spilling to disk, lookback |
| `optOut.path` | the scraper's `optout.json` | relative to the config's folder |
| `show.path`, `handlesPath`, `clusterPath` | the root `show.config.json`, the scraper's `show.json` and `cluster.json` | the show's own account, set aside by `trust rank` (see there); each optional, relative to the config's folder |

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
PDS rate limits and the time a pilot takes are what the first pilot run is for. `crawl`,
`rank` and `trust:compare` have likewise run only on fixtures (6 December 2026): how many rounds
and repos a crawl needs to get under 5%, how long a window's rank takes, and what the comparison
shows are unknown until a real window is run both ways.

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
  end to end through the binary; fetch against the stand-in server; bad arguments; `--since`
  as `<n>d`; a digest.json refused as a list.
- `trust rank` (`tests/rank.rs`): scores worked out by hand from the formula and the solved
  vectors on a six-account world: one account once at its strongest action, the author's own
  like ignored, an excluded account as actor (its like drops out, and comes back without the
  exclusion) and as author (its posts, and a post in its thread, appear nowhere in any output),
  each action weighted by its own month's vector, a `--month` window, thread aggregation and
  roots learned from replies, `hydrate.txt`, `accounts.tsv`, byte-identical output on a re-run
  and after the vectors are deleted, stale vectors re-solved after a new repo and a new seed
  list, likes off, `--followers`, `--all-months` with `--per-month`, bad windows.
- `trust crawl` (`tests/fetch.rs`, the same stand-in server): three rounds widening from the
  seed to the frontier and stopping under the share, the budget stopping it, and a resumed crawl
  asking for nothing.

`test/compare.test.mjs` (Node, in the root `npm test`): fixtures in the digest's and `rank`'s
shapes; the accounts overlap, Spearman, outsiders and least-trusted members; membership.json
scores; story matching both ways (with `by-post.json`) and overlap at 10; what each alone found;
concentration and the featured share; no post text, no opted-out account (matched by handle), no marked post, no
withheld story, no handle the digest does not list; the window check and its override; the
command's files and exit codes; `seeds.mjs` from membership.json, digest.json and a folder.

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
- `rank` sees only actions by fetched accounts: a post is scored by the part of its audience
  the crawl has read, so a post whose audience is mostly unfetched scores low however popular it
  is. The unfetched share in `rank.json` says how much that matters.
- A thread root is known only through the log's own posts; a reply between two unfetched
  accounts leaves its post as its own thread.
- `--all-months` and long windows hold every counted action of a month in memory at once.
- The comparison matches stories and threads by address only. A story the digest grouped by a
  link, a domain or a phrase matches trust only through the posts it holds. digest.json keeps its
  top 60 stories (`storiesInJson`), so "not in the digest" includes "ranked below 60".

## Next

- Hydrate `hydrate.txt` from the AppView (`app.bsky.feed.getPosts`, read-only, in Node with the
  scraper's client) so the trust side can be read as well as counted, with the scraper's
  consent filtering on every post it fetches. Follower counts for `--followers` can come from
  the same pass (`getProfiles`).
