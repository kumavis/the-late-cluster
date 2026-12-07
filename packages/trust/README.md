# packages/trust

Ranks Bluesky accounts by how much the show's seed accounts trust them, month by month, over a
year: a sparse EigenTrust (personalised PageRank) over a local-trust graph built from public
repos. Then ranks posts and threads "through the eyes of" the seeds, for any window, by the
trust of the accounts that replied to, quoted, reposted or liked them; and compares that, side
by side, with what the scraper's digest found for the same window. With the cluster given, it
also ranks what accounts outside the cluster posted that the cluster appreciated; and it hands
researchers a short ranked list of both, as lanes, in place of every skeleton.

- Rust, a cargo workspace of two crates. Not an npm workspace; the Rust is not part of
  `npm test` or `npm run verify`: its tests are `cargo test` (`docs/ARCHITECTURE.md`,
  "Decisions").
- `eigentrust`: the solver. A library with no I/O whose only dependency is rayon.
- `trust-cli`: the `trust` command. Fetches repos into an event log, solves it, crawls outward
  from the seeds, and ranks posts.
- Node, builtins only: `bin/compare.mjs` (`npm run trust:compare`), the side-by-side;
  `bin/seeds.mjs`, the seeds' DIDs from the scraper's output; `bin/lanes.mjs` (`npm run
  trust:lanes`), the trust and outside lanes for researchers, for a window beside its digest or,
  with no digest, month by month over a year (`lib/year.mjs`); `bin/size.mjs` (`npm run
  trust:size`), what each lane costs to read. Their tests (`test/*.test.mjs`) run in the root
  `npm test` with nothing installed and never call cargo or the network.
- Read-only and unauthenticated: a GET for each DID document and each repo, nothing else; and,
  for `trust:lanes` only, the scraper's own AppView reads (`getPostThread`, `getProfiles`)
  through the scraper's client.
- Deterministic: the same log, seeds and config give bit-identical trust on any number of
  threads.
- Everything it writes goes to `data/trust/<label>/` (and the year look back to the `--out` it is
  given, `data/year/<label>/`), under the gitignored `/data/`. Follow,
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
npm run trust -- rank --dir data/trust/pilot --seeds seeds.txt --since 2026-11-27 --until 2026-12-04 \
  --members data/ranges/<label>/membership.json                    # + outside.tsv, outside-threads.tsv
npm run trust:lanes -- --digest data/ranges/<label> --rank data/trust/pilot/rank/<label> --dry-run
npm run trust:lanes -- --digest data/ranges/<label> --rank data/trust/pilot/rank/<label>
npm run trust:size -- --digest data/ranges/<label>                 # what each lane costs to read
npm run trust:lanes -- --rank data/trust/year/rank/all-months --out data/year/2026 --dry-run   # the year look back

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

**The adaptive crawl.** Fetch the seeds, solve, fetch the frontier, solve again, until the top
of the ranking stops moving (`crawl.stable*`: the top 200 of the month, round against round,
95% the same accounts in nearly the same order, two rounds running); `trust crawl` does exactly
that. An account whose repo was never fetched has no outgoing edges, so its trust returns to the
seeds: the unfetched share is how much of the answer rests on accounts the crawl has not read.
It is printed every round, but it is not the stopping rule: on a real crawl it fell about one
point per hundred repos (44.5% at 20 repos, 34.8% at 548; see "Measured") while the top of the
ranking barely changed. The fall was slowing, not speeding up (3.5 points per hundred repos
early on, one by the end), so 5% is out of reach of any budget the show would spend, and it
would buy nothing at the top. `frontier.stopShare` remains as an optional extra stop, off (0) by
default.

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

# 2 and 3. Fetch the seeds, then solve, fetch the frontier, and again, until the top 200
#    holds still for two rounds or the budget runs out (500 repos: about 11 GB downloaded and
#    229 MB kept, on the first real run). --since bounds what is kept:
#    the window plus the 90-day trust window (time.windowDays) before it; five weeks needs
#    about 125 days (35 + 90). A bigger budget is a longer, politer crawl, not a faster one.
npm run trust -- crawl --dir data/trust/ep4 --seeds data/trust/ep4/seeds.txt --since 125d \
  --max-repos 500 --max-rounds 10

# 4. Rank the digest's exact window: its window.start and window.end, from $W/digest.json.
npm run trust -- rank --dir data/trust/ep4 --seeds data/trust/ep4/seeds.txt \
  --since <window.start> --until <window.end>
#    -> data/trust/ep4/rank/<label>/, the label in the scraper's form
#    Authors the show featured recently are dampened (rank.featured, from docs/ledger/): the
#    latest aired episode's at 0.5, the one before at 0.75, and so on. To see the window
#    without it: add --no-featured --label <label>-unfeatured. To re-run a past window as it
#    stood then: --as-of-episode <id>, counting k as if <id> were the latest aired episode.
#    To try another restart without editing the config (lower reaches further from the seeds):
#    add --restart 0.05; its vectors go to trust/restart-0.05/ beside the default ones, and the
#    default label gains -restart-0.05, so the two rankings sit side by side for step 5.

# 5. Side by side: compare.json and compare.md in data/compare/<digest label>__<rank label>/.
npm run trust:compare -- --digest $W --rank data/trust/ep4/rank/<label>
```

### A short list for researchers (trust lanes)

The owner's two goals, December 2026: spend fewer model tokens on finding posts, above all for a
look back over a year, by handing researchers a short ranked list instead of thousands of
skeletons; and find posts by accounts outside the cluster that the cluster appreciated. On a
machine that can reach Bluesky, with a scrape folder `$W` and a crawled log (steps 1 to 3 above):

```sh
# 6. Rank with the cluster known: the scrape's membership.json (its members and its seeds).
#    Adds outside.tsv and outside-threads.tsv, and memberActors and authorHops to threads.tsv.
#    For a year, rank --since <a year ago> --until <now> on a log fetched with --since 455d.
npm run trust -- rank --dir data/trust/ep4 --seeds data/trust/ep4/seeds.txt \
  --since <window.start> --until <window.end> --members $W/membership.json

# 7. How many requests the lanes would make (nothing is fetched or written), then make them.
#    Threads the digest holds cost nothing; the rest are one getPostThread each, plus one
#    getProfiles per 25 accounts in them. --max-requests caps it (config/client.json's 900).
npm run trust:lanes -- --digest $W --rank data/trust/ep4/rank/<label> --dry-run
npm run trust:lanes -- --digest $W --rank data/trust/ep4/rank/<label> [--top 40] [--outside-top 40]

# 8. The saving, as a number: bytes and estimated tokens per lane, current lanes against trust lanes.
npm run trust:size -- --digest $W          # or --json
```

The lanes are written beside the scraper's. Since the owner's ruling of 7 December 2026 they are
part of the weekly pipeline. Stage 1's trust step (`packages/writers-room/src/trust.mjs`,
settings in the `trust` block of `packages/writers-room/config/pipeline.json`) runs step 1, a
short refresh of steps 2 and 3 (`trust.crawl`: 50 repos, two rounds), then steps 6 and 7 for the
digest's exact window, against a warm log in `data/trust/weekly/`, with
`--members <digest>/membership.json --max-per-author 2`. The trust and outside lanes then get a
researcher each at stage 2. The step does not start a crawl from nothing unless
`trust.crawl.coldStart` is true; run steps 1 to 3 by hand once, with `--dir data/trust/weekly`,
to warm the log. When it cannot
make the lanes (the switch off, cargo missing or older than 1.90, no log, the network refusing) it
records why in the episode's `production/scope/trust.json` and the run goes on without them.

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

## Trust lanes

**`trust:lanes`** (`bin/lanes.mjs`, `lib/lanes.mjs`, Node builtins only)
`--digest <scrape folder> --rank <rank folder> [--top 40] [--outside-top 40] [--max-requests <n>]
[--out <folder>] [--dry-run]`. Two lanes for researchers in the scraper's lane shape
(`late-cluster-lane/1`, `packages/scraper/README.md`, "Skeletons and lanes"):

- `lanes/trust.json` and `.md`: the first `--top` rows of `threads.tsv`, taken as given (a rank
  run with `--max-per-author` gives the capped list).
- `lanes/outside.json` and `.md`: the first `--outside-top` rows of `outside-threads.tsv` (with
  none, when `trust rank` ran without `--members`, the lane is empty and says why).

For each thread: when a digest skeleton already holds its root or any post of it `posts.tsv` or
`outside.tsv` lists (`skeletons/by-post.json`), the entry points at that skeleton. Otherwise the
thread is fetched (one `getPostThread` of the root, `lanes.json` `tagged.threadDepth`, 6) and built
into a skeleton **exactly as the scraper builds a tagged target outside the cluster** (`src/run.js`,
"The tagged lane", "Outside the cluster"): the scraper's `XrpcClient` (its host, User-Agent,
pacing, retries and `--max-requests` budget, default `config/client.json`'s 900), with the response
cache in the digest folder's `.cache/http`; its `PostStore`; the profiles of every author and
mentioned account in the fetched threads, and of the root authors already in the digest, read
**fresh** (`getProfiles` with `fresh`, never from the cache), each through `Consent.checkProfile`;
every fetched post analysed apart from the digest by `analyze()` with the scraper's config, so it
changes no story, score or rank of the digest; and `buildSkeletons(..., outside: true)`, ids
`x-…`, `rank: null`. So every sensitivity mark, consent mark, opt-out, `!no-unauthenticated`
label, request to the show, content label, small-account flag, bio note and the about-show rule is
applied by the scraper's own code. `outsideCluster` is true when the thread's author is not a
member or seed; `outsideDigest: true` on every skeleton made here. Both lanes take turns, best
first, so a tight budget cuts the bottom of each; requests are kept back for the profile checks
(one per 25 accounts, guessing four new accounts a thread).

Each `.md` ends with a footer that gives every reason in `counts.refused` with the JSON's own
number (an earlier version folded `excluded` into "for consent"). When `trust rank` ran with the
featured dampening, the rule says the factors actually in force, from `rank.json`'s `byFactor`
("times 0.5 for the guests of the latest aired episode (2 accounts), times 0.75 for those of the
episode before (1 account)"), never a default.

**Not listed, only counted** (`counts.refused`): `excluded` (the author is on the opt-out list,
asked the show to be left out in this digest's window, or carries `!no-unauthenticated`, read
fresh), `consent` (the root post is withheld or dropped by the consent or label rules, or its
story is left out for consent, in the digest or here), `aboutShow` (the show's own thread, a post
about the show, or one addressed to it), `notFound`, `budget` (not fetched, or its author's
profile not read, within the budget), `sameStory` (a second thread in a story already listed).

An entry: `{ rank, id, line, score, file, trustScore, threadRank, actors, memberActors,
authorHops, inDigest, storyRank, outsideCluster, root: { uri, url, did, handle, member, small,
followers }, marks: { postsMarked, leadMarked, consentMarked, repostNoted } }`. `actors` and
`memberActors` are counts from the rank files (for an outside thread both are the cluster's
count); `storyRank` is the digest story's rank, null for a skeleton made here or an `x-` one in
the digest; `file` is the skeleton's path from the output folder. The lane adds `rankWindow` and
`counts`. Who replied, quoted, reposted or liked is never written anywhere: the rank files hold
only counts. Each `.md` opens with the rule in plain words: what trust is, and for `outside` that
the authors are not members and did not ask to be looked at, so they get the care the tagged lane
gives a target outside the cluster.

**Where it writes.** Every file the digest folder already had stays byte-identical (tested). The
new skeletons go to `<out>/trust/` with an index of their own: `trust/index.json`
(`late-cluster-skeletons/1`, rows with `file: "trust/<id>.json"`, plus `laneHints`, the digest
skeletons the lanes point at and which lanes, recorded here instead of in the digest's files),
`trust/by-post.json` and `trust/<id>.json`. The lanes are new files in `<out>/lanes/`. Changing
`skeletons/index.json` would have changed what the writers' room reads, which is the owner's call;
a re-scrape replaces `lanes/` and leaves `trust/` (run `trust:lanes` again). `--out` defaults to the
digest folder. `--dry-run` fetches and writes nothing: it prints, per lane, what is already in the
digest, what would be fetched and what is refused before any request, and the requests (thread
fetches not already cached, profile requests), with the profiles of accounts in fetched threads
known only once they are read.

What the consent filter knows: the opt-out list, the handles `reviewers/about-show.json` lists as
having asked the show, and every DID, handle and display name in the digest's response cache
(`.cache/http`, the scrape's private input), so an excluded account is matched by every name the
scrape saw, as in the scrape itself. A pruned cache leaves only the names in the fetched threads.

## The size report

**`trust:size`** (`bin/size.mjs`, `lib/size.mjs`) `--digest <scrape folder> [--json]`. Reads files
only. For each `lanes/*.json`: entries, distinct skeletons referenced (the lane's `skeletons`),
bytes of the lane's `.md`, total bytes of the skeleton files those ids name (an entry's `file`,
else `skeletons/<id>.json`, else `trust/<id>.json`), and **an estimate** of tokens, bytes / 4, for
the `.md` plus the skeletons. Then totals for the current lanes and the trust lanes (`trust`,
`outside`), each skeleton counted once per group, and the whole `skeletons/` folder (and `trust/`).
That is how the saving shows as a number: what a researcher of the trust lanes reads, against the
current lanes and against every skeleton. Given a year look back folder (one with
`lanes/year.json`), it reports per month (both lanes' `.md` files and the skeletons they point at)
and for the year (each skeleton once, plus `year.md`), from the files on disk.

## The year look back

The owner's real target (December 2026): a look back over a whole year for a year-end episode.
No digest exists for a year, and scraping one (about 40,000 requests, 1.5M posts) is exactly what
this avoids. `trust rank --all-months` already ranks every month from the trust log alone; the
year mode of `trust:lanes` turns that into a short list per month, fetching only the threads it
lists. Since the owner's ruling of 7 December 2026 these lanes are the research of the year-end
episode: `npm run produce -- --year 2026` checks `data/year/2026/` (or makes it with steps 4 and 5
from a warm `data/trust/year/` log; it never crawls) and gives each month to one researcher. The
steps below are the runbook it prints when it cannot.

On a machine that can reach Bluesky, from the repo root, in order:

```sh
# 1. Seeds and the cluster, from a recent scrape (or npm run scrape -- --membership-only).
node packages/trust/bin/seeds.mjs --from data/weeks/<week> --out data/trust/year/seeds.txt

# 2. Fetch and crawl with a long --since: the year plus the 90-day trust window before it
#    (time.windowDays). 455d is fetch.lookbackDays, the default. Resumable: run it again.
npm run trust -- crawl --dir data/trust/year --seeds data/trust/year/seeds.txt --since 455d \
  --max-repos 500 --max-rounds 10

# 3. Solve every month (rank solves stale months itself; this shows each month's line first).
npm run trust -- solve --dir data/trust/year --seeds data/trust/year/seeds.txt --all-months

# 4. Rank every month as its own window, with the cluster known, 50 threads a month, at most two
#    per author in each month. --featured-as-of now reads the ledger as it stands today, in every
#    month: a look back made now should lean away from the show's guests in January as much as in
#    November. (The default, as of each month's end, dampens nobody before the first episode
#    aired, so today's guests would come back at full score in every earlier month.)
npm run trust -- rank --dir data/trust/year --seeds data/trust/year/seeds.txt --all-months \
  --members data/weeks/<week>/membership.json --per-month 50 --max-per-author 2 --featured-as-of now
#    -> data/trust/year/rank/all-months/ (rank.json's byMonth: each month's own counts;
#       trustWindow: the first months, whose 90-day trust window reaches back before --since)

# 5. The budget, nothing fetched or written; then the real run (resumable: run it again).
npm run trust:lanes -- --rank data/trust/year/rank/all-months --out data/year/2026 \
  --membership data/weeks/<week>/membership.json --from 2026-01 --to 2026-12 --dry-run
npm run trust:lanes -- --rank data/trust/year/rank/all-months --out data/year/2026 \
  --membership data/weeks/<week>/membership.json --from 2026-01 --to 2026-12

# 6. What it costs to read, per month and for the year.
npm run trust:size -- --digest data/year/2026
```

**What it does.** `--rank` must be a `trust rank --all-months` folder (one window is refused).
For each month (every month the rank holds, within `--from` and `--to`), the first
`--per-month` (30) rows of that month in `threads.tsv` make the trust lane and the first
`--outside-per-month` (15) of `outside-threads.tsv` the outside lane; within a month the file's
order is the month's own order (`monthRank`, from the rank's `monthRank` column when it has one,
else counted from the file's order, which agrees; `threadRank` is the row's place in the whole file).
A thread that ranks in two months (a long thread) is listed in the month where it ranked highest
(the better `monthRank`, then the trust lane before the outside lane, then the higher score, then
the earlier month) and noted in the others under `elsewhere` (its id and where it is listed),
counted as `counts.elsewhere`, and taking no place there. Each thread is then fetched once,
exactly as the weekly mode fetches a thread the digest does not hold: one `getPostThread` of the
root through the scraper's `XrpcClient` (its host, generic User-Agent, pacing, retries), the
response cache in `<out>/.cache/http`, best first across months (every month's first thread, then
every month's second, ...), with requests kept back for the profile checks. Every account in a
fetched thread (authors, quoted authors, mentions) is read through `Consent.checkProfile`; then
each month's threads are analysed together, apart from every other month, by the same composed
code (`analyseApart` in `lib/lanes.mjs`: `findTags`, `analyze()`, `buildPrivate`,
`buildSkeletons(..., outside: true)`) with that month as the window and the ledger's featured
lookup as the rank read it: as of the month's end, or, for a rank made with `--featured-as-of
now`, as of the instant the rank recorded. So every sensitivity mark, consent mark, opt-out,
`!no-unauthenticated` label, request to the show, content label, small-account flag, bio note and
the about-show rule is the scraper's own.

**Not listed, only counted**, by reason: `excluded`, `consent`, `aboutShow`, `notFound` (including
a thread deleted since), `budget`, `unchecked` (an account in the thread whose profile could not be
read: the AppView did not return it, or its batch failed), `sameStory` (a second thread of a story
already listed that month).

**What it writes**, under `--out` (put it under `data/`, gitignored):

| file | what |
|---|---|
| `skeletons/x-….json` | one per listed story, the scraper's skeleton format, `rank: null`, `month`, `outsideDigest: true`, lane hints; an id two months share is suffixed `-<month>` |
| `skeletons/index.json`, `by-post.json` | the scraper's index (`late-cluster-skeletons/1`, rows with `month`) and post-to-skeleton map |
| `lanes/<month>.trust.json`, `.md` | the month's trust lane (`late-cluster-lane/1`, with `month`, `elsewhere` and `counts`) |
| `lanes/<month>.outside.json`, `.md` | the month's outside lane |
| `lanes/year.md`, `year.json` | the table of contents: per month the window, entries listed of considered in each lane, threads ranked higher elsewhere, refusals by reason, bytes and estimated tokens (bytes / 4, labelled an estimate) of its two `.md` files and the skeletons they point at; and the year's totals |
| `.cache/http/`, `.cache/profile-checks.json` | the response cache and when each profile was last read (private working state, never output) |

Each month's `.md` opens with the weekly rule adjusted: that it is that month, that the scores come
from the cluster as it was that month, that engagement counts are as of the fetch and not of the
month, that a thread deleted since is gone, and the featured factors actually in force that month
with their as-of point: as of today for a rank made with `--featured-as-of now` (the look-back
setting, said so), or as of the month's end, with a note that a look back made today is ranked
with `--featured-as-of now`. `year.md` (and `year.json`'s `trustWindow` and each month's
`trustWindowDays`) says which months' trust rests on a shortened window, from `rank.json`'s
`trustWindow`, so a reader knows the first month or two are thinner.
An entry is the weekly entry without `inDigest` and `storyRank`, with `month` and `monthRank`.

**The budget.** `--max-requests` defaults to 2000 here. The dry run prints the thread fetches not
yet cached, the profile batches (one per 25 accounts: exact for threads already cached, five
accounts guessed for each thread not yet fetched; a profile read in the last
`--profile-max-age-hours`, 24, is not read again) and the total; a real run whose plan is over the
budget refuses to start (exit 1) unless `--force`, which fetches the best of every month within
it and counts the rest as `budget`. **Resumable**: a re-run makes no request for a cached thread or
for a profile read within the hours (nor for an account found gone within them, which stays
`unchecked`), so an interrupted or budget-cut run is finished by running it again; its output is
then byte-identical.

**Consent: how the year mode is weaker than the weekly one, and where it fails closed.** The
consent filter matches an excluded account by DID and by every handle and display name it has
seen for that DID (`Consent.see`). The weekly mode teaches it from the digest's response cache: a
week of every author view the scrape read, so an account on the opt-out list is matched by every
name it used that week, and a handle on the list is tied to its DID. The year mode has no such
cache. It learns from: the opt-out list; the fetched threads (every author, quoted author and
mention); the fresh profiles; its own cache from an earlier run; every `reviewers/about-show.json`
under `data/weeks/` and `data/ranges/` on the machine and any `--about-show` file (requests to the
show the weekly scrapes caught); and the response cache of any scrape folder given with
`--names-from` (repeatable). It never asks the AppView about an excluded account (that is the
opt-out rule), so:

- An opted-out account that appears nowhere in the fetched threads is known only by its DID: a
  post in a listed thread that names it by a plain-text handle or display name, without a mention
  facet, is not redacted, where a weekly run that had seen the account would redact it. A mention
  facet, a link to its profile or its DID in text is still caught (they carry the DID).
- A handle on the opt-out list is tied to a DID only if that handle is seen in a fetched thread
  or a cache read; an account that changed its handle since being listed is missed (prefer DIDs on
  the list, as the scraper says).
- A request to the show made during the year is known only if a weekly scrape on this machine
  caught it (the reviewers then add it to `optout.json`, which always applies) or it is inside a
  fetched thread.
- **Fail closed**: a thread with any account whose profile could not be read (not returned, or its
  batch failed) is not listed (`unchecked`; `budget` when the budget cut the batch). A profile up to
  `--profile-max-age-hours` old counts as fresh (0 reads every profile again on every run); the
  weekly mode reads them fresh every run.

**Measured** (the year crawl, December 2026; see "Measured"): 732 repos read with 1,603
requests, 14.3 GB downloaded in about 24 minutes at the configured politeness with no 429, 826 MB
kept; 15.0M events, of which 11.9M likes and 2.1M posts, over 392k accounts, 0.55M to 1.04M edges
a month; the solve of fifteen months in 5.4 s; the unfetched share about 33%; the top 200 stable
at 100% overlap after the third round; 703 of the 750 top threads (50 a month) with the root's
text already in the log. `rank --all-months` over those fifteen months took 21.5 s (fifteen
single-month runs, 118 s) and scored 300k to 400k threads a month; that run also showed the two
faults fixed since (the author cap and the counts pooled over the months, and the featured
dampening as of each month's end in a look back), so its lists are not the ones the steps above
give now. On a real nine-day window the two trust lanes (75 entries, 65 skeletons) cost about
0.53M estimated tokens to read in full against 2.23M for the five current lanes. **Not yet
measured**: the corrected `rank --all-months`'s time; how many requests a real year plan needs
(the guess of five accounts a thread) and how many threads are refused or deleted; what the
year's lanes cost in tokens.

**Limits.** The cluster for member flags is `--membership`; without it only
the rank's seeds count as the cluster, and `year.md` says so. Engagement counts and profiles are
today's, not the month's. A month's threads are analysed together, so two of them joined by a quote
are one story; threads in different months never are.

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
  `excluded-label` are settled and never asked for again. A 5xx or 429 after the retries, a
  failure mid-download, or a 401/403 writes nothing, so the next run tries again. Only 404, 410
  and a 400 with an XRPC `Repo…` error (`RepoNotFound`, `RepoTakendown`, `RepoDeactivated`,
  `RepoSuspended`) settle as `not-found`.
- **Dead hosts fail fast.** A connection-level failure (DNS, refused, reset, TLS, the connect
  timeout `fetch.connectTimeoutMs`, 10 s, or connected but no answer at all within
  `fetch.timeoutMs`) is retried only `fetch.connectRetries` times (1), not the `maxRetries` (5)
  that 429 and 5xx get. Then the host is down for the rest of the run (every round of a
  `crawl`): every other repo on it is skipped without a request. Each such repo is recorded in
  `repos.tsv` as `unreachable` (not settled), with the time and why in `flags` (`dns`,
  `refused`, `reset`, `tls`, `connect-timeout`, `no-answer`, `connect`, or `host-down` for one
  skipped), and is not asked for again, by `fetch` or offered by `frontier`, until
  `fetch.retryUnreachableAfterHours` (24) have passed. The PLC directory is never marked down:
  its failure is the network's, not an account's. The first real crawl had four self-hosted
  PDSes fail every round at about 750 s each (a DNS failure, timeouts after five retries, a
  reset); now one costs at most a connect and a retry, once per run.
- The report counts `unreachable` repos and hosts but never names a host in its summary line (a
  self-hosted PDS's name can identify a person): the hosts, with how many repos, why, when last
  tried and when they will be tried again, are in `<out>/unreachable.tsv`, rewritten from
  `repos.tsv` after every fetch. Unreachable is not a failure: it does not set exit 1.
- An account whose handle (from its DID document) is on an exclusion list is dropped before its
  repo is requested and leaves no row.

### `trust extract --car <file> --did <did> --out <dir> [--since <date>]`

The same extraction from a CAR on disk: what the tests drive, and how a person can run the
pilot by hand on a repo downloaded some other way. The CAR's commit must name `--did`. An
excluded DID is refused (exit 1). A DID already settled is a no-op.

### `trust solve --dir <dir> --seeds <list> [--month 2026-03 | --all-months] [--per-seed] [--top 1000] [--restart <a>]`

Builds each month's local-trust matrix from the log (see "Weights and time"), solves it, and
writes `trust/<month>.bin`, `trust/<month>.tsv` and, with `--per-seed`,
`trust/<month>.per-seed.tsv`. With no month, the latest month in the log. `--all-months` runs
from the first month that has an interaction (follows with no usable date sit in 1970-01) to
the last, each month warm-started from the one before; a single `--month` warm-starts from the
previous month's `.bin` when there is one. One line per month: accounts, edges, iterations,
residual, the unfetched share and the time.

**`--restart <a>`** (also on `frontier`, `crawl` and `rank`) solves with restart `a` instead of
`solve.restart`, without editing the config. The restart is the share of trust sent back to the
seeds at every step, so **a lower restart reaches further from the seeds** (more trust flows
along longer paths) and a higher one keeps trust near them. Vectors solved with an override are
written under `trust/restart-<a>/` (`.bin`, `.tsv`, `.key`, and a crawl's `crawl-top.tsv`) and
the override is part of their key, so they never overwrite, and are never mistaken for, the
default ones in `trust/`, and switching back and forth re-solves neither set. The config's own
value given as `--restart` is no override.

### `trust frontier --dir <dir> --seeds <list> [--top 200] [--month …] [--out <file>] [--restart <a>]`

Solves the latest month (or `--month`) and prints the highest-trust accounts whose repos are not
in the log and can still be fetched, one DID per line (to stdout, or `--out`), ready for the
next `fetch --dids`. An account recorded `unreachable` less than
`fetch.retryUnreachableAfterHours` ago is not listed. To stderr: the unfetched share (and
`frontier.stopShare` when it is set) and, when a crawl has left `crawl-top.tsv`, the top
`crawl.stableTop`'s overlap and Spearman against that last crawl round, and whether that counts
as stable. It never changes `crawl-top.tsv`.

### `trust crawl --dir <dir> --seeds <list> [--max-repos 200] [--max-rounds 8] [--since <date>] [--top 200] [--month …] [--max-bytes <n>] [--restart <a>]`

The adaptive crawl as one command, built from `fetch` and `frontier`. Round 1 fetches the
seeds; every round then solves the latest month (or `--month`) and fetches the next `--top`
(`frontier.top`) frontier accounts.

**The stopping rule is ranking stability.** After each round's solve, the month's top
`crawl.stableTop` (200) accounts, fetched or not, are compared with the previous round's: the
overlap (accounts in both, over N) and Spearman's rho between the two orders of the accounts in
both. A round is stable when the overlap is at least `crawl.stableOverlap` (0.95) and rho at
least `crawl.stableSpearman` (0.98); the crawl stops after `crawl.stableRounds` (2) stable
rounds running. An unstable round resets the count; a round that fetched no new repo (the
matrix is unchanged) is shown but neither counts nor resets. The list is kept in
`<dir>/crawl-top.tsv` with the month, the round and the count, so a resumed crawl compares its
first new round with the last crawl's last round and carries the count on; when the latest month
has changed since, the count starts again.

It also stops at the first of: the unfetched share under `frontier.stopShare` when that is set
(0, off, by default); the budget spent (`--max-repos`, config `crawl.maxRepos`, 200: repos
attempted over the whole crawl, already-settled repos not counted, a repo skipped on a dead host
counted); `--max-rounds` (config `crawl.maxRounds`, 8); nothing left that can be fetched. One HTTP
client serves every round, so the politeness is `fetch`'s throughout (per-host pacing, retries,
the ceiling) and a host found dead in one round is skipped in every later one; a repo found
unreachable is never offered again in the same crawl, whatever `retryUnreachableAfterHours` says.
Each round prints `fetch`'s report and then one line: repos fetched by status (and hosts newly
down), megabytes and seconds, the unfetched share, and the top-N overlap and Spearman against
the previous round; the last line says which rule stopped it:

```
round 4: fetched 200 repos (ok=196 not-found=1 unreachable=3; 1 host down), 4312.0 MB in 1903 s; 548 repos in the log; 2026-11 unfetched share 34.8%; top 200: overlap 96.5%, Spearman 0.991 vs round 3; stable 1 of 2; frontier 200; budget left 300
crawl: stopped: the ranking is stable: the top 200 held for 2 rounds running (overlap at least 95%, Spearman at least 0.98); 700 repos attempted, 0 failed and will be asked for again, 3 unreachable on 1 host (asked for again after 24 hours; hosts in unreachable.tsv); 1534 requests
```

(A made-up example of the format, not a measurement.) Exit 1 when any repo failed
(it is not recorded, so a second `crawl` asks again); `unreachable` is recorded and is not a
failure. Resuming a crawl on the same `--dir` skips everything settled.

### `trust rank --dir <dir> --seeds <list> (--month 2026-03 | --since <date> --until <date> | --all-months) [--top 1000] [--per-month 300] [--accounts 1000] [--max-per-author 0] [--followers <tsv>] [--label <name>] [--members <file>] [--featured-factor 0.5 \| --no-featured] [--as-of-episode <id>] [--skip-empty-episodes] [--featured-as-of window\|now] [--restart <a>]`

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
- **Featured authors** (config `rank.featured`, on by default; the owner asked, 6 December
  2026, that the ranking stop handing back the same guests). The ledger's tracker,
  `docs/ledger/featured.json` (keyed by DID: `{ handle, appearances: [{ episode, date, role,
  aired? }] }`), says who appeared where. An author whose most recent **aired** appearance was
  k aired episodes ago (k = 1 for the latest aired episode) has the score of every post they
  wrote and every thread they rooted multiplied by

  ```
  featuredFactor = 1 − (1 − lastFactor) × recovery^(k−1)      0.5, 0.75, 0.875, … (defaults 0.5, 0.5)
  ```

  in the main ranking and the outside ranking alike, before anything is cut, capped or ranked
  (so `--max-per-author`, `--top` and the outside guards act on the dampened lists, and
  `adjusted` with `--followers` is the dampened score over the log of followers). It applies to
  them as **authors only**: their own replies, quotes, reposts and likes on other posts count at
  full trust, and the solve never reads the ledger. *Aired* and the episodes' order are read
  exactly as the scraper's `src/ledger.js` reads them: the ledger's `<episode-id>.json` files
  (the tracker's folder) say an episode aired unless `"aired": false` or `"status": "draft"`;
  its date is the file's `date`, else `airDate`, else `aired` when that is a string, else
  `airDate` in `episodes/<id>/episode.json` (`rank.featured.episodesPath`); aired episodes are
  ordered by that date, undated ones last, ties by id; one dated after the window's end has not
  aired yet. An appearance does not count when it is marked `"aired": false`, when its episode
  did not air, or (an episode the ledger does not list) when its own date is after the window's
  end; such an unlisted episode is placed in the order by its appearances' date.
  `rank.featured.roles` can restrict the count to some roles (`["spoke"]`); null counts all.
  `--featured-factor <x>` replaces `lastFactor` for one run, `--no-featured` turns it off, and
  `--as-of-episode <id>` counts k as if that aired episode were the latest (later episodes and
  appearances in them are ignored, whatever the window), for re-running a past window as it
  stood. **As of when** (config `rank.featured.asOf`, `--featured-as-of window|now` for one run):
  - `"window"`, the default: as of the window's end, and **with `--all-months` as of each month's
    own end**: an episode dated after the month's end has not aired as far as that month goes,
    so an account featured in November is not dampened in March, and one featured in March
    counts k from March's own latest episode (`--as-of-episode`, when given, is one fixed point
    for every month). Right for re-running a past window as it would have been ranked then.
    `rank.json`'s `featured` keeps the window's end at its top level, as before, and adds
    `perMonth: true` and `byMonth`: for each month its `asOf`, `airedEpisodes`,
    `emptyEpisodesSkipped`, `accountsDampened` and `byFactor` (counts only).
  - `"now"`: the ledger as it stands when the command runs, one as-of point for every month and
    every aired episode counting in each. **This is the look back's setting** ("The year look
    back"): no episode had aired before November 2026, so as of each month's end nobody is
    dampened in January to October and today's guests come back at full score in every month
    before their episode; as of now they are lowered everywhere. "Now" is the command's clock,
    which `TRUST_NOW` (unix seconds or a date-time) overrides, so a run can be repeated exactly;
    `rank.json`'s `featured` records `asOf: { time }` (that instant), `perMonth: false` and no
    `byMonth`. `--as-of-episode` fixes the point at an episode and is refused beside `now`
    (exit 2; with `asOf: "now"` in the config, pass `--featured-as-of window` with it).

  `rank.json`'s `featured` records `asOfMode` (`window`, `now`, or `episode` with
  `--as-of-episode`) and `asOfModeFrom` (`--featured-as-of` or `rank.featured.asOf`). (The
  committed config gained the `asOf` key, so its hash, and every trust vector's key, changed
  once: the first `rank` or `solve` after it solves each month again; the vectors are the same.) **Empty episodes**: `rank.featured.countEmptyEpisodes` (true, the rule
  as it was) counts every aired episode in k; false, or `--skip-empty-episodes` for one run, leaves
  out an aired episode in which nobody has a counted appearance (not marked `aired: false`, in a
  role `roles` counts), so a guest is not let off sooner because an episode had no guests.
  `rank.json` records `countEmptyEpisodes`, where it came from and `emptyEpisodesSkipped` (episode
  ids). A missing tracker is an error while it is on (`--no-featured` ranks without it).
  `posts.tsv`, `threads.tsv`, `outside.tsv` and `outside-threads.tsv` carry `rawScore` (the sum
  above) and `featuredFactor` (1 when none) right after `score`, which is the dampened value the
  lists are ranked by. `rank.json`'s `featured` records the rule, `lastFactor` (and whether it
  came from the flag), `recovery`, `roles`, what "as of" was, `airedEpisodes` (the order used,
  oldest first), `accountsDampened` and `byFactor` (`k`, `factor`, how many accounts), the
  dampened rows written (`written`), the ledger's problems and `ledgerHash` (FNV-1a of every
  ledger file read); counts only, never a DID. Off, it is `{ "enabled": false, "why": … }`.
  **Off, the files are what they were** apart from the two new columns (`score` equals
  `rawScore`, the factor is 1) and `rank.json`'s new `featured` and `restart` keys (and its
  `configHash` and `trustKey`, which change once because the config file gained this section).
  The ledger is not part of the trust key: editing it changes `ledgerHash` and the ranking, and
  re-solves nothing.
- **One author's share** (`--max-per-author N`, config `rank.maxPerAuthor`, 0 = off, the
  default): at most N threads by one root author in `threads.tsv`, that author's best first;
  later ones are skipped (the ranks close up) and counted as `threadsOverAuthorCap` in
  `rank.json` (over every thread scored, so it can count ones below `--top`). `posts.tsv` and
  every score are unchanged. With the cap off the list is exactly what it was. With
  `--all-months` the cap is **per month**: an author may hold N threads in every month.
- **Trust vectors** are reused or solved: each `solve` and `rank` writes `trust/<month>.key`
  beside `trust/<month>.bin`, a fingerprint (FNV-1a 64) of the config file's bytes, the lengths
  of `accounts.tsv`, `subjects.tsv` and `repos.tsv` (append-only: they grow with every repo
  committed, so any change to the log changes them), the seeds and the excluded accounts. A
  `.bin` with no `.key`, a different key or the wrong length is stale, and `rank` solves that
  month again (warm-started from the month before) and writes `.bin`, `.tsv` and `.key`. So
  fetching one more repo, changing a weight, the likes switch, the seeds or the exclusions
  re-solves; re-running the same rank reuses. `--restart <a>` keeps its own vectors under
  `trust/restart-<a>/`, with the override in their key (see `trust solve`); the default label
  then gains `-restart-<a>` (`2026-03-restart-0.05`), and `rank.json`'s `restart` gives the
  value, whether it was an override and the vectors' folder.
- `--all-months`: every month from the first with an interaction to the last, **each ranked
  exactly as `--month M` ranks it**: scored with that month's actions, dampened (as of the month's
  end, or now), then the guards in the same order inside the month (the author cap, then the cut
  at `--per-month`, `rank.perMonth`, 300, where a single window cuts at `--top`, `rank.top`,
  1000), for posts and threads alike; the outside ranking likewise, its floor, `minHops`, author
  cap and `top` all within the month. Only then are the months put in one file, ranked by score
  (ties by month, then address), so a post or thread can appear once per month it was acted on.
  **Rank numbering**: `rank` is the row's place in the whole file; every file gains a last column
  `monthRank`, the row's place in its own month, which is exactly the `rank` a `--month` run gives
  it (tested row for row: every column but `rank`, and `monthRank` against the single run's
  `rank`). The file order within a month is that month's order, so `monthRank` also follows from
  the order alone (`lib/year.mjs` uses the column when present). In the outside files
  `authorTrustRank` is the place in that month's own trust list (what a `--month` run gives);
  `accounts.tsv` stays the mean over the window. `rank.json`'s `counts` are the year's sums over
  the months (a post scored in two months is counted in each; `counts.note` says so) and
  **`byMonth`** gives each month's own: `actionsInWindow`, `actionsCounted`, `postsScored`,
  `postsWritten`, `threadsScored`, `threadsOverAuthorCap`, `threadsWritten`,
  `threadAuthorsWritten` (distinct root authors in the written threads), `trustWindowDays`,
  `trustWindowShortened` and, with `--members`, `outside` (the same counts as `outside.counts`,
  for that month). Each month's actions are read once and every shared step (the population,
  the post index, the trust vectors, the hops, the ledger with `now`) is done once for the run,
  not per month; a thread's `memberActors` comes from the same pass as its score.
- **Size.** Follower counts are not in the log (they come from the AppView), so nothing
  size-adjusted is computed offline. Given `--followers` (a TSV of `did<TAB>followers`, header
  allowed), `posts.tsv` gains `followers`, `adjusted = score / ln(10 + author followers)` and
  `adjusted_rank` (by `adjusted`, among posts whose author has a count; others show `-`). Trust
  and `score` are unchanged.
- Deterministic: every sum is taken in a fixed order (by post, then account id), ties are broken
  by address, and `rank.json` holds no clock time (except, with `--featured-as-of now`, the
  instant the ledger was read as of, which `TRUST_NOW` fixes), so the same log, seeds, exclusions
  and config give byte-identical files (tested, including after the vectors are deleted and
  solved again).

- **Outside the cluster** (`--members <file>`): the scraper's `membership.json` (its `members`
  and its `seeds`, both; any JSON object with those arrays), or DIDs one per line. The cluster
  is those accounts plus every seed. An **outside post** is one whose author is not in the
  cluster, not the show and not excluded. Its score is the formula above summed over the cluster's
  accounts only: each member or seed that replied to, quoted, reposted or liked it, once at its
  strongest action, times its trust in the action's month. The post's own author never counts;
  anyone outside the cluster who acted counts for nothing here. **Outside threads** group outside
  posts by thread root, as above, and are kept only when the root's author is outside too (a
  thread rooted on a member is the cluster's own conversation; its outside replies are still in
  `outside.tsv`, and counted as `threadsRootedInCluster`). Guards, in order, from
  `rank.outside.*`: at least `minMemberActors` (3) distinct cluster accounts acted (one fan
  cannot carry a post); `minHops` (0, off), when set, leaves out authors known to be fewer hops
  from the seeds (an author with no known path is kept); at most `maxPerAuthor` (2) posts, and
  threads, by one author, their best first; the first `top` (300) written. With `--all-months`
  each month is its own window, as for the main lists. Who acted is never written, only how many.
- **Hops** (`authorHops`): breadth-first from the seeds over the follows in the log (a seed is
  0, an account a seed follows is 1, ...), excluded accounts neither reached nor passed through.
  Only fetched accounts have outgoing follows, so **hops are a lower bound on knowledge, not on
  distance**: the true distance can be shorter, through follows of accounts the crawl has not
  read, and `-` means no known path, not far away. `authorTrustRank` is the author's place in the
  window's trust list, the order of `accounts.tsv` continued past its cut; `-` when it has no
  trust.
- With `--members`, `threads.tsv` gains two columns at the end, `memberActors` (how many of
  `actors` are the cluster's) and `authorHops` (the root author's), and `rank.json` gains
  `outside`: the rule, the limits, the cluster's size (given, in the log, fetched; counts only),
  and counts (`actionsCounted`, `postsScored`, `postsBelowFloor`, `postsNearerThanMinHops`,
  `postsOverAuthorCap`, `postsWritten`, the same for threads with `threadsRootedInCluster`,
  `authorsWritten` and `authorsWithoutKnownHops`). Without `--members` every file is as before.

It warns when the log's first action is later than the start of the first month's trust window
(`time.windowDays` before the window): fetch with an earlier `--since`. **`rank.json`'s
`trustWindow` says which months that touches**: `windowDays`, `logStarts` (the log's earliest
kept interaction, follows aside, which keep no age limit) and `shortened`, each month of the
window whose trust window starts before the log does, with the days of interactions its trust
actually rests on (a month's trust counts the `windowDays` before its end). With a year fetched
from `--since 455d`, the first month or two are thinner; `year.md` repeats it.

Output in `<dir>/rank/<label>/` (the label defaults to the month, `all-months`, or the window's
ends in the scraper's form, `2026-11-27T0000Z_2026-12-04T0000Z`):

| file | what |
|---|---|
| `posts.tsv` | `rank score rawScore featuredFactor uri author month actors replies quotes reposts likes thread_root text_known` (+ `followers adjusted adjusted_rank`; + `monthRank` with `--all-months`, last, as in every list file); `month` is the month of the post's first counted action (with `--all-months`, the month it was ranked in); the kind columns count distinct accounts, so one account can be in two; `thread_root` is `-` when unknown; `text_known` is 1 when the log holds the post itself (by a fetched account). No post text. |
| `threads.tsv` | `rank score rawScore featuredFactor root author month posts actors root_known`; `root` is the lone post's address when `root_known` is 0 |
| `accounts.tsv` | `rank did handle trust fetched seed`: the mean of the window's monthly vectors, top `--accounts` (`rank.accounts`, 1000) |
| `hydrate.txt` | the addresses in `posts.tsv` with `text_known` 0, in rank order: the posts a later AppView `getPosts` step must hydrate (not built here) |
| `outside.tsv` | with `--members`: `rank score rawScore featuredFactor uri author month memberActors replies quotes reposts likes thread_root authorHops authorTrustRank text_known`; the kind columns count distinct cluster accounts |
| `outside-threads.tsv` | with `--members`: `rank score rawScore featuredFactor root author month posts memberActors authorHops authorTrustRank root_known`; `posts` counts the thread's outside posts that were acted on |
| `rank.json` | `format: late-cluster-trust-rank/1`: the window (`start`, `end`, `months`), likes on or off, the action weights, `configHash`, `trustKey`, the seeds, accounts and fetched repos, the unfetched share per month and its mean, `trustWindow` (the months with a shortened trust window), the limits (with `maxPerAuthor`), `show` (the show's DIDs and handles), `restart` (the value, whether `--restart` overrode it, the vectors' folder), `featured` (see "Featured authors"), counts (actions in the window, counted, self-actions, excluded actors, authors and threads, the show's as actor, author and thread root and its posts left out, likes ignored, posts and threads scored and written, threads over the author cap, distinct root authors written, hydrate; with `--all-months` the sums over the months) and warnings; with `--all-months`, `byMonth`: each month's own counts |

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
| `repos.tsv` | the resume state, with a header: `did pds rev fetchedAt bytes status handle flags records events posts`; `records` is `collection=count,…`; `flags` holds `no-unauthenticated`, `spilled` (the CAR did not fit in memory), why a repo was not found, or why its host was unreachable; `status` is `ok`, `too-big`, `not-found`, `excluded-label` (settled) or `unreachable` (not settled; `fetchedAt` is when it failed). A DID can have more than one row (an `unreachable` row, then a later attempt's); the last wins. The format is unchanged from the first version, so an older log needs no migration |
| `unreachable.tsv` | `host repos why lastTried retryAfter`: the hosts whose repos are recorded `unreachable` now, rewritten from `repos.tsv` after every fetch; the only place host names of dead PDSes are written |
| `crawl-top.tsv` | the last crawl round's top `crawl.stableTop` accounts (`rank did`), under a `# month=… round=… stable=…` line: what the next round, a resumed crawl or `frontier` compares with |
| `events/<yyyy-mm>.bin.zst` | fixed 20-byte little-endian records `src:u32 dst:u32 time:u32 subject:u32 kind:u8 pad[3]`, zstd, one frame per repo; kinds 1 reply, 2 quote, 3 repost, 4 like, 5 mention, 6 follow; the month is the event's own (UTC) |
| `posts/<yyyy-mm>.jsonl.zst` | the fetched accounts' own posts, one JSON object per line, one frame per repo |
| `trust/<yyyy-mm>.bin` | the trust vector: `f64` little-endian, indexed by account id (unseen seeds after the log's accounts) |
| `trust/<yyyy-mm>.tsv` | the top N: `rank did handle trust fetched seed` |
| `trust/<yyyy-mm>.per-seed.tsv` | the top N with each seed's share of their trust |
| `trust/<yyyy-mm>.key` | the freshness key of the `.bin` beside it (see `trust rank`) |
| `trust/restart-<a>/` | the same files (and the crawl's `crawl-top.tsv`) for vectors solved with `--restart <a>` |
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
- `outside.tsv` and `outside-threads.tsv` name authors outside the cluster. They did not ask to
  be looked at; being appreciated by the cluster is a reason to look and nothing more. The files
  are private working data like the rest, and say who acted on nothing, only how many.
- `trust:lanes` decides no consent rule of its own: every post it lists went through the
  scraper's `Consent`, `analyze()` and `buildSkeletons()` (see "Trust lanes"), with profiles read
  fresh. The lanes, like the digest, are private working data under `/data/`.

## Politeness

Copied from the scraper (`config/client.json`): the generic User-Agent
`weekly-digest-scraper/0.1` (never a project, show or person name; `SCRAPER_USER_AGENT`
overrides it, and a User-Agent naming the show or carrying an address is refused); read-only,
unauthenticated GETs; at most `perHostConcurrency` (2) requests in flight per host and
`minIntervalMs` (150) between request starts on a host, with `concurrency` (4) repos at a time
overall; retries on 429 and 5xx (up to 5, exponential from 1 s), honouring
`retry-after` and `ratelimit-reset`, and pausing a host early when `ratelimit-remaining` is
nearly zero; a connection-level failure retried once after a 10 s connect timeout, and its host
left alone for the rest of the run and for a day after (see `trust fetch`, "Dead hosts fail
fast"); the hard repo budget and the per-repo ceiling above. `HTTPS_PROXY` and `NO_PROXY`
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
| `frontier.top`, `stopShare` | 200, 0 | how many to list; an optional extra stop for the crawl, under this unfetched share (0: off) |
| `rank.top`, `perMonth`, `accounts`, `maxPerAuthor` | 1000, 300, 1000, 0 | posts and threads for one window, per month with `--all-months`, rows in the window's `accounts.tsv`, threads one root author may hold in `threads.tsv` (0: no cap) |
| `rank.featured.path`, `episodesPath` | the ledger's `featured.json`, `episodes/` | the tracker (its folder is the ledger, whose episode files give aired and order) and where `<id>/episode.json` gives an air date; relative to the config's folder; `episodesPath` null to skip |
| `rank.featured.enabled`, `lastFactor`, `recovery`, `roles` | true, 0.5, 0.5, null | dampening featured authors (see `trust rank`): on or off, the factor for the latest aired episode, how much of the dampening stays per aired episode since, the roles that count (null: all) |
| `rank.featured.countEmptyEpisodes` | true | whether an aired episode that featured nobody counts in k; `--skip-empty-episodes` sets it false for one run |
| `rank.featured.asOf` | `"window"` | the ledger as of each window's (and with `--all-months` each month's) end, or `"now"`, as it stands when the command runs (`TRUST_NOW` overrides the clock), in every month: the look back's setting; `--featured-as-of` overrides it for one run |
| `rank.outside.minMemberActors`, `maxPerAuthor`, `minHops`, `top` | 3, 2, 0, 300 | `--members`: distinct cluster accounts an outside post or thread needs, posts and threads one author may hold (0: no cap), the fewest follow hops from the seeds an author may be (0: off; no known path always passes), rows written |
| `crawl.maxRepos`, `maxRounds` | 200, 8 | `trust crawl`'s budget of repos over the whole crawl, and its rounds |
| `crawl.stableTop`, `stableOverlap`, `stableSpearman`, `stableRounds` | 200, 0.95, 0.98, 2 | the stopping rule: the top N round against round, the overlap and Spearman a stable round needs, and how many stable rounds running stop the crawl |
| `fetch.connectTimeoutMs`, `connectRetries`, `retryUnreachableAfterHours` | 10000, 1, 24 | dead hosts: the connect timeout (apart from `timeoutMs`, the wait for each read), retries after a connection-level failure, and when an `unreachable` repo is asked for again |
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

**The first real crawl** (December 2026, from the seeds of a real scrape, on a machine that
could reach Bluesky):

| | |
|---|---|
| the 20-repo pilot | 527 MB downloaded in 74 s, 19 MB kept; unfetched share 44.5% |
| 500 repos fetched `ok` (548 in the log) | about 11 GB downloaded, 229 MB kept; unfetched share 34.8% |
| repo sizes | median 3 to 15 MB; the largest 225 MB (under the 256 MiB ceiling) |
| rate limits | no 429 at the configured politeness |
| solve | 0.12 to 0.19 s a month at 19k accounts; 1.9 s for five months at 100k accounts and about 290k edges |
| rank | 1.3 s for a 9-day window over 250k actions |
| dead hosts | four self-hosted PDSes failed every round (a DNS failure, connect timeouts of about 750 s after five retries, a connection reset): the reason for "Dead hosts fail fast" |

The unfetched share, as the crawl widened: 44.5% at 20 repos, 40.0% at 148, 36.8% at 348, 34.8%
at 548. **It falls about one point per hundred repos**, and more slowly as it goes, while the top
of the ranking barely changed between those rounds. That is why ranking stability, not the
share, is the stopping rule: a crawl's size is set by when the top stops moving, or by the
budget, never by driving the share down. How many rounds and repos the stability rule takes on
real data is not measured yet: it was added after this crawl, and the next one is the first to
run it.

**The year crawl** (December 2026, `--since 455d`, for "The year look back"):

| | |
|---|---|
| repos | 732 read with 1,603 requests; 14.3 GB downloaded in about 24 minutes; no 429 at the configured politeness |
| kept | 826 MB; 15.0M events (11.9M likes, 2.1M posts) over 392k accounts |
| solve | fifteen months in 5.4 s, 0.55M to 1.04M edges a month |
| stability | the top 200 at 100% overlap after the third round; unfetched share about 33% |
| rank `--all-months` | 21.5 s for fifteen months, 300k to 400k threads scored a month (fifteen single-month runs: 118 s); before the per-month fix |
| roots in the log | 703 of the 750 top threads (50 a month) had the root's text already in the log |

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
- Featured authors (`tests/rank.rs`, a ledger written in the test): the factor by k with the
  defaults (0.5, 0.75, 0.875), with `--featured-factor 0.2` (0.2, 0.6, 0.8) and with roles
  limited to `spoke`; an appearance marked `aired: false` and one in a draft episode ignored; an
  author in two episodes taking the most recent; a featured seed's like and repost still counting
  in full in the raw score, and the same trust vectors reused with it on or off; `--as-of-episode`
  (and a draft or unknown id refused), an episode dated after the window's end not yet aired;
  `--no-featured` giving `score` = `rawScore` and factor 1 everywhere, and files identical to a
  ledger that names nobody; the outside ranking dampened too; a missing tracker refused unless
  off. `featured.rs`: the factor formula. `--restart` (`tests/rank.rs`): vectors under
  `trust/restart-<a>/` with their own key, the default `.bin` and `.key` untouched, both sets
  reused afterwards, the config's own value no override, the default label, `solve` and
  `frontier` taking it, and a bad value refused by all four commands.
- `trust crawl` (`tests/fetch.rs`, the same stand-in server): three rounds widening from the
  seed to the frontier and stopping under `frontier.stopShare` when it is set, the budget
  stopping it, and a resumed crawl asking for nothing; the stability stop after two stable
  rounds on a world where, once the seed's two friends are fetched, each round adds only an
  account further down a chain (the rounds while the top three still reorder are not stable,
  and the crawl stops with accounts left to fetch); a resumed crawl comparing with the
  `crawl-top.tsv` the last crawl left, its first round (nothing new) not counted.
- Dead hosts (`tests/fetch.rs`): a PDS on a closed port (refused) and one that accepts and
  never answers (a short read timeout): each tried once and retried once (connections counted),
  the second repo on each host skipped without a request, all four recorded `unreachable` with
  why, the summary line counting hosts without naming them, `unreachable.tsv` naming them; a run
  an hour later (`TRUST_NOW`) asking for none of them, one 25 hours later asking again; in a
  crawl, an unreachable account and another on its host never offered again, and `frontier`
  listing them only after the hours. `log.rs`: a `repos.tsv` in the first version's format, with
  an `unreachable` row overtaken by a later `ok`, loads unchanged. `solve.rs`: overlap and
  Spearman on hand-worked lists.

- `trust rank --members` (`tests/rank.rs`): on a world of a seed, three members, a fetched
  non-member and outside authors at one hop, two hops and none: the outside scores by hand from
  the members' and the seed's actions only (a non-member's like adds nothing), the floor of three
  cluster actors, the cap of two per author (posts and threads), hops including no known path,
  `minHops` leaving out a near author and keeping an unknown one, a member's, an excluded and the
  show's posts never outside, an outside reply in a member's thread listed as a post and not as a
  thread, `threads.tsv`'s `memberActors` and `authorHops`, no actor's DID in either file or in
  `rank.json`'s outside section, byte-identical re-runs, a DID-per-line members file, `--all-months`,
  every file unchanged without `--members`, a members file with neither array refused.

`test/lanes.test.mjs` (Node, in `npm test`; the scraper's own client with a mocked fetch):
a thread already in the digest; one fetched and built into an `x-` skeleton with its exact text
and lane hint; one whose author's fresh profile carries `!no-unauthenticated`; one about the show;
one with an adult label; an opted-out author never asked about; the budget cutting the last thread;
every existing file in the digest folder byte-identical; no actor's identity (one in `rank.json`'s
seeds and the members file) and no refused author in any file written; a second run
byte-identical from the cache (threads cached, profiles asked again); `--dry-run` writing and
fetching nothing; a rank without `--members`. The size report against byte counts of the
fixtures, the group totals, the CLI and its exit codes.

Per-month as-of and empty episodes (`tests/rank.rs`): with `--all-months`, an account featured
in an episode aired on 15 March is not dampened in February (factor 1) and is in March (0.5),
another one episode further back is 0.75 in March, `byMonth` gives each month's aired order and
factors, the output is byte-identical on a re-run, and a single window keeps one as-of point; an
aired episode that featured nobody counting in k by default (0.875) and skipped with
`--skip-empty-episodes` or `countEmptyEpisodes: false` (0.75, the two runs byte-identical),
recorded in `rank.json`, and refused beside `--no-featured`.

`--all-months` month by month (`tests/rank.rs`): on a world where one author roots a thread in
February and two in March, and the outside ranking spans both months, with `--max-per-author 1`:
every list file's rows for a month equal, row for row, the `--month` run's for that month (every
column but `rank`; `monthRank` equal to that run's `rank`), with `--per-month` and `--top` alike
at 50 and at 1; the author holding one thread in each month; `byMonth` equal to each single run's
counts (main and outside) and the year's counts their sums. `--featured-as-of now`: an account
featured in a November episode dampened in February and March with `now` (`TRUST_NOW` fixing the
clock, recorded in `rank.json`, byte-identical on a re-run) and not with `window`; the same from
`rank.featured.asOf`; `--as-of-episode` refused beside `now` (by flag or by config) and allowed
with `--featured-as-of window`; `--no-featured` with it and a bad value refused;
`--skip-empty-episodes` with `now`. The trust window: `rank.json`'s `trustWindow` naming February
(14 days) and March (45 days) when the log starts on 15 February, March whole with a 20-day
window, and `byMonth`'s `trustWindowDays`.

`test/year.test.mjs` (Node, in `npm test`; the scraper's client with a mocked fetch): two months
with threads of their own and one long thread in both (listed in February, where it ranked first,
noted in January) and an outside thread in both (listed in January); a refusal for each reason
(an opted-out author never asked about, `!no-unauthenticated` from the fresh profile, about the
show, an adult label, a deleted thread, a replier whose profile the AppView does not return, a quote
of a listed thread as the same story, and the budget); the rule text with the month, the as-of-fetch
counts and the factors in force that month; `year.md` and its byte counts; the index and by-post map;
no actor and no refused author in any file; a second run with no request and byte-identical, and
profiles read again a day later; the dry run's plan, a real run over the budget refused before any
request and run with `--force`; every profile batch failing leaving nothing listed; two folders
byte-identical; `trust:size` on the year folder; the command line; the same lanes with and without
the rank's `monthRank` column; `year.md` naming the month with a shortened trust window (and the
full window when `--from` skips it); the rule text as of each month's end pointing at
`--featured-as-of now`, and a rank made with `now` saying so in every month. `test/lanes.test.mjs` also checks
that each lane's footer gives every refusal reason with the JSON's numbers.

`test/compare.test.mjs` (Node, in the root `npm test`): fixtures in the digest's and `rank`'s
shapes; the accounts overlap, Spearman, outsiders and least-trusted members; membership.json
scores; story matching both ways (with `by-post.json`) and overlap at 10; what each alone found;
concentration and the featured share, and the featured rule printed when `rank.json` has one (and not for an older rank); no post text, no opted-out account (matched by handle), no marked post, no
withheld story, no handle the digest does not list; the window check and its override; the
command's files and exit codes; `seeds.mjs` from membership.json, digest.json and a folder.

## Limits

- A repo is a snapshot. A deleted post, like, repost or follow is gone from it, so past months
  are reconstructed from what still stands: an unfollow erases the follow from every month, and
  someone who cleans out old posts looks quieter in the past than they were.
- Commit signatures are not verified; the PDS named in the DID document is trusted.
- An unfetched account is dangling by construction, so the ranking leans on the fetched
  neighbourhood. The share stays large (a third at 548 repos); the stability rule says the top
  has stopped moving as the crawl widens, not that the unfetched accounts could not change it.
- A host found dead stays down for the whole run, so a PDS that was briefly unreachable loses
  its repos for that run and for the next `retryUnreachableAfterHours`. A connection failure to
  the PLC directory is never recorded against an account, so a machine that is wholly offline
  marks no `did:plc` account unreachable; but a network that reaches the directory and not a PDS records
  that PDS for a day.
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
- Hops use only the follows in the log, a snapshot of what fetched accounts follow now; an
  unfollow erases the path from every month. `minHops` can only leave out an author the crawl
  knows to be near.
- An outside thread is kept only when its root's author is outside; an outside reply in a
  member's thread is in `outside.tsv` and not in the outside lane.
- `trust:lanes` takes the top N rows as given and does not fill in for refused ones, so a lane can
  hold fewer than N. A thread counts as in the digest when its root, or a post of it that the rank
  files list, is in `by-post.json`; a digest story's context root is not in that map, so a thread
  known to the digest only that way is fetched and made apart. It analyses all the threads it fetches together, as the tagged lane
  does, so two fetched threads joined by a quote or a link become one story (`sameStory`).
- The token figures are bytes / 4, an estimate; a model's own tokenizer will differ.
- The comparison matches stories and threads by address only. A story the digest grouped by a
  link, a domain or a phrase matches trust only through the posts it holds. digest.json keeps its
  top 60 stories (`storiesInJson`), so "not in the digest" includes "ranked below 60".

## Next

- Hydrate `hydrate.txt` from the AppView (`app.bsky.feed.getPosts`, read-only, in Node with the
  scraper's client) so the trust side can be read as well as counted, with the scraper's
  consent filtering on every post it fetches. Follower counts for `--followers` can come from
  the same pass (`getProfiles`).
