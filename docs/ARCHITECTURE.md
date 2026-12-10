# Architecture

The Late Cluster started as one package in another monorepo that held exactly one episode.
This document describes the structure that turns it into a weekly show: a reusable studio,
one folder per episode, committed builds, and the supporting machinery around them.

It is the contract between the parts. If you change a path, a command or a file format named
here, change this document in the same commit.

## Goals

1. **A new episode is content, not plumbing.** Making episode N means adding one folder under
   `episodes/`. Nothing in the studio changes unless the episode needs a new prop or shot.
2. **Published episodes are frozen.** Each episode's build is committed. Deploying never
   rebuilds anything, and the studio can keep changing without breaking last month's show.
3. **One repo for the whole operation.** The studio, the episodes, the Bluesky scraper, the
   Bluesky bot and the weekly production pipeline live side by side and share conventions.
4. **A weekly cadence that a human can trust.** The pipeline does the labour. A person approves
   what airs, because the show jokes about real people.
5. **Taste is written down, and allowed to change.** The design bible in `docs/bible/` says what
   a good episode is, so that a writer who has never seen the show, human or model, can make
   one. It has a short constitution that only the owner changes, and DNA that each episode may
   amend.

## Layout

```
the-late-cluster/
  package.json               npm workspaces (packages/*), root commands
  show.config.json           show-wide settings: the public site URL, the show's Bluesky account
  .secrets                   local secrets, gitignored (.secrets.example is the template)
  terraform/                 Cloudflare DNS for the show's domain
  brand/                     the show's Bluesky avatar and banner (avatar.png, banner.png, from npm run avatar and npm run banner)
  CLAUDE.md                  working rules for agents in this repo
  .claude/agents/            the subagent roles: researcher, writer, reviewer, builder
  docs/
    ARCHITECTURE.md          this file
    WORKFLOW.md              how an episode is made, stage by stage, and who may read what
    voice-research.md        words the voices find hard (generated from packages/show/tools/data/voice-research.json)
    bible/                   the design bible
    ledger/                  what the show has done, by episode, and the featured tracker (reviewers only)
    plans/                   the owner's plan for an episode not yet made, and how to start it
  reports/                   research reports that informed decisions here
  research_notes/            the sourced notes behind each report
  packages/
    show/                    @late-cluster/show: the studio (runtime + offline tools)
    site/                    @late-cluster/site: the archive index page generator
    scraper/                 @late-cluster/scraper: weekly Bluesky digest
    trust/                   EigenTrust over public repos, from the seeds (Rust, a cargo workspace),
                             and the side-by-side with the scraper (Node)
    bot/                     @late-cluster/bot: the show's Bluesky account
    writers-room/            @late-cluster/writers-room: the weekly production pipeline
  episodes/
    001-pilot/               one folder per episode (source)
  dist/
    episodes/001-pilot/      one folder per published episode (committed build)
  data/                      scraper and trust output (gitignored)
  preview/, shots/, video/   draft preview builds, review frames, video exports (gitignored)
  scripts/                   repo-level commands, Node builtins only
  .github/workflows/         ci.yml, deploy.yml, weekly-episode.yml
```

## The studio: `packages/show`

Everything reusable across episodes: the CHIMERA engine and heads, the stage and set, shots,
costumes, the drawing kit and shared props, the `show` API, the transport bar, the title and
end cards, the vendored `chimera/` modules, the fonts, and the offline tools (`tools/render.ts`,
`check.ts`, `analyze.ts`, `fit.ts`, `sounds.ts`, `voice-research.mjs`, `voices.ts`, `shoot.mjs`, `video.mjs`), with the
data they cannot regenerate in `tools/data/` (the pronunciation dictionary, the heard-word lists, the
voice research file).

It also keeps the two reference segments, `demo` and `kit-tour`, as a small **reference
episode** at `packages/show/reference/`, addressed as `ref` wherever a command takes an
episode. It has the same shape as a real episode, its rendered audio is committed, and it is
never built into `dist/`. Its `episode.json` has `number: 0` and `status: "draft"`. It is the
fixture the tools are tested against and the place to try a new prop or shot.

The studio owns the **house cast** (`src/cast.js`, `src/looks.js`): Larry, Sibyl, Hy Oid and
the Formants, and Eppy. Anyone else, guests and bots alike, is defined by the episode that uses
them, in its own `cast.js` and `looks.js`. One resolver, `src/roster.js`, gives the page and every
tool the cast and looks for an episode id: the house, then any legacy entry keyed to that id, then
the episode's own files. `src/legacy/` holds the first episode's cast (its four guests and its
website bot) and the two pieces of its text the drawing code once hard-coded (the counter's label,
the key cap's letter; neutral by default in `src/stage/text.js`) keyed to `001-pilot`, only because that episode has no `cast.js` of its own and its
source is frozen; no other episode sees those ids.

The studio must not contain episode content: no rundown, no episode segments, no episode audio.

**The seam.** The page never reads episode files by path. A Vite plugin
(`packages/show/vite/episode.js`) generates the module `virtual:late-cluster/episode` for the
episode the dev server or build was started for: the `episode.json` fields, one lazy chunk per
segment, and the episode's optional cast and looks. Two import aliases complete it:

- `@late-cluster/show/<path>` is `packages/show/src/<path>`. Episodes import studio code this
  way, never by relative path.
- `@late-cluster/episode/<path>` is the current episode's folder.

Every command and tool resolves an episode's paths through one module,
`scripts/lib/episodes.mjs`. Rendered clips are cached in `packages/show/tools/.cache/`
(gitignored), shared by all episodes because the cache keys are content hashes.

The end-card credits list who appears in the episode: every character with a line, plus each
segment's `cast` and `guests`, then any sections the episode's `credits` adds. An episode with
`plainCards: true` has no title card (the page opens on its first segment's first frame, and
`title` in freeze mode, `shoot` and `thumbnail` mean that segment) and ends on the credits rolled
once over black with no studio, band or good-night heading; without it, the stock cards play
(`packages/show/README.md`, "Title, production and end cards"). The video's scenes are the
rundown, so it has no title card either way, and it ends on the end card (a scene `credits`, with
silence under it) only with `video.mjs --credits`.

## An episode: `episodes/<id>/`

The id is `NNN-slug`: a zero-padded number and a short slug, for example `001-pilot`.
Commands accept `1`, `001` or the full id.

```
episodes/001-pilot/
  episode.json               metadata and the running order
  segments/<seg>/script.js   written: dialogue, songs, sfx, named cues
  segments/<seg>/index.js    written: direction (shots, puppets, graphics)
  segments/<seg>/cues.json   generated by render; committed (the build bundles it)
  cast.js, looks.js          optional: guests and looks only this episode uses
  thumbnail.jpg              the card image for the archive page and link previews
  production/                the pipeline's working papers: briefs, cards, ideas, scores,
                             verdicts, drafts, plan.json, sources.json, scorecard.md,
                             state.json (see "The weekly pipeline")
  public/audio/<seg>.mp3     generated by render; gitignored
  public/tele/<seg>.bin      generated by render; gitignored
```

`episode.json`:

```json
{
  "id": "001-pilot",
  "number": 1,
  "slug": "pilot",
  "title": "Pilot",
  "description": "One or two sentences for the archive page and link previews.",
  "airDate": "2026-11-13",
  "week": "2026-W46",
  "status": "published",
  "rundown": ["cold-open", "monologue", "weather", "top-chicken", "built-or-bit", "panel", "song", "goodnight"]
}
```

Two optional fields change the cards: `"plainCards": true` (default off) and `"credits": [{
"head": "Quoted", "lines": ["…"] }]`, extra sections for the roll. `scripts/lib/episodes.mjs`
refuses either if malformed.

`status` is `draft` or `published`. A draft is in production: it does not need a build and is
not listed on the site. `week` is the ISO week the episode covers and may be omitted.

Segment authoring is unchanged from the original package: the script format, the module
shape and the `show` API are documented in `packages/show/README.md` and
`packages/show/tools/README.md`.

## Builds are committed: `dist/episodes/<id>/`

`npm run build -- <id>` produces a self-contained static site for one episode: the bundled
studio as it was at build time, the episode's segments, its audio and telemetry, the fonts,
`thumbnail.jpg`, and a manifest `episode.json`.

The manifest is the source `episode.json` plus a `build` object:

```json
{ "build": { "sourceHash": "sha256 of the episode's source inputs", "studioHash": "sha256 of the studio's source" } }
```

`sourceHash` covers `episode.json`, `cast.js`, `looks.js`, `thumbnail.jpg` and every file in
the rundown segments' folders, skipping names that start with a dot. It does not cover
`production/`. It lets `npm run verify` detect, with Node builtins only, a
build that no longer matches its source. `studioHash` records which studio the episode was
built with and is never compared: studio changes do not make a build stale. That is the
point. A published episode keeps the studio it was built with. The manifest carries no
timestamps, so the same inputs always produce the same build.

**The rendered audio and telemetry are committed once, in `dist/`.** They are about 12 MB per
ten-minute episode, and committing them in both source and build would double the repo's
growth. `episodes/<id>/public/` is therefore gitignored. The dev server serves audio and
telemetry from `episodes/<id>/public/` when a fresh render is there, and falls back to
`dist/episodes/<id>/` otherwise, so a clean checkout can play and edit any published episode
without re-rendering.

A build never deletes the audio it depends on: it is made in a temporary sibling folder,
the existing audio and telemetry are carried into it when there is no fresh render, and it is
swapped into place only when complete.

Only a `published` episode can be built into `dist/`, and it needs a `thumbnail.jpg`. A draft
is built with `npm run build -- <ep> --preview` into `preview/<id>/`, which is gitignored.

Before bundling, the build runs the sources check (`npm run aired`, `scripts/lib/aired.mjs`): it
reads every `.js` file in the rundown segments' folders, not what `production/sources.json` lists,
and finds anything from a real account that airs with no record there: a line tagged
`// verbatim`, `// interview` or `// catchphrase` (rule R3) whose post is not in `posts` or, when a
real account's puppet speaks it, which has no `lines` record; a post address written in a
segment; a post card (an object with `text` and counts) whose text is no recorded post's; a real
account whose puppet speaks or appears, or whose card is shown, that is not in `accounts`. It
reuses the writers' room's lexer, line locator and cast loader, and needs no digest. A published
build refuses on any finding; a preview prints each as a warning and carries on, because a draft
may be mid-production. It exists because episode 002's close-out found two performed posts
dropped from `sources.json` while their lines stayed, which the live check (`npm run sources`),
reading only what is listed, could not see. Episode 001 predates the sources format and has no
`sources.json`, so the check is not part of `npm run verify`. It is exempt by id
(`PREDATES_SOURCES` in `scripts/lib/aired.mjs`, a closed list nothing is added to): its build skips
the check with a one-line warning, and `npm run aired -- 001-pilot` still prints its findings under a
first line saying the build does not enforce them.

The build then runs the gates-on-record check (`npm run on-record`, `scripts/lib/onrecord.mjs`). It
reads what the pipeline recorded under `production/` and refuses a published build in three cases:
a rundown segment that was a draft has no script repetition verdicts from two reviewers in
`review/repetition-scripts.json`, or the verdict on record is a repeat; a line written or changed
at assembly (the open, the close, the joins, or every line of a segment that was never a draft)
has no two verdicts on its current words in `review/repetition-assembly.json`; or a real account
that airs in a segment (as the sources check computes it) is not in the source list a passing
consent refresh was run on. That list is `select/sources.json`, and its `selection` is named by a
`review/consent/r<n>.json` with `"verdict": "pass"`; for what assembly added, it is
`assemble/consent-sources-r<n>.json` with a passing `review/consent-assembly/r<n>.json`. Stage 10
briefs that round itself, so a run stops at assembly with a task to do, not at the build. A preview warns and carries on. The check
exists because two of episode 002's segments joined after select. They skipped the script
repetition gate, and the consent refresh for one segment's accounts was only done after it aired.
The owner decided on 27 November 2026 that segments the owner asks for go through the same gates.
Episodes 001 and 002 aired before the check and cannot pass, so both are exempt by id
(`PREDATES_GATE_RECORDS` in `scripts/lib/onrecord.mjs`, a closed list). Their builds skip the check
with a one-line warning, and `npm run on-record` still reports for them.

Absolute URLs in a build (the Open Graph image and page URL) come from `siteUrl` in
`show.config.json`, never from the environment, so a committed build does not depend on who
built it. While `siteUrl` is empty those tags are relative.

`siteUrl` is `https://kumavis.github.io/the-late-cluster/`, the address GitHub Pages gives the
repository, for now (the owner's ruling, 27 November 2026); a hostname under `simcluster.tv`
replaces it when one is chosen (`terraform/README.md`). Episodes 001 and 002 were built while it
was empty, so their tags are relative, and they are not rebuilt for it. The archive page takes its
address at deploy time, from the Pages configuration.

Consequences to keep in mind:

- After re-rendering a segment, rebuild before committing. Otherwise the committed
  `cues.json` and the committed audio disagree. `npm run verify` catches this through
  `sourceHash`.
- Rebuilding an old episode re-bundles it with today's studio. Do that only on purpose.

### Size budget

GitHub Pages sites are limited to about 1 GB and repositories are expected to stay near that.
At 12 MB an episode, a weekly show reaches the limit in roughly a year and a half. Options,
in the order we would reach for them: shorter weekly episodes (five minutes is a better
length for a weekly anyway), a lower mp3 bitrate, coarser telemetry, and moving finished
seasons to an archive repository with its own Pages site. This is not solved yet. See the
roadmap.

## Commands

All from the repo root. `<ep>` is an episode number or id, or `ref` for the studio's reference
episode. `<seg>` is a segment id.

| command | what it does |
|---|---|
| `npm run episode:new -- --title "..." [--week 2026-W47]` | scaffold the next episode as a draft, from templates |
| `npm run segment:new -- <ep> <seg>` | add a segment skeleton to an episode and its rundown |
| `npm run dev -- <ep>` | dev server for one episode |
| `npm run render -- <ep> <seg>...` | render audio, telemetry and cues (bun + ffmpeg) |
| `npm run render -- <ep> --draft <slug>` | render a draft (`production/drafts/<slug>/`, its `cast.js` over the episode's) into `packages/show/tools/.cache/drafts/` (gitignored), never into the episode; `check` and `analyze.ts whisper` take `--draft` too |
| `npm run check -- <ep> [<seg>...]` | verify rendered outputs against the contract |
| `npm run fit -- <ep> <seg> \| --draft <slug> [--json] [--apply] [--sounds]` | the fitting tool: render and transcribe every line several times, search respellings without changing words (a spelling the voice research file says works in that voice first; for a dictionary word only one whose phonemes, by the engine's G2P, keep the vowels and consonants of one of its readings, `packages/show/config/sounds.json`), report per line (`ok`, `weak`, `flagged`, `unsayable`: descriptions), the lines for the owner first and real people's lines heard differently last; `--json` writes `fit.json` beside the script, `--apply` writes only `as` fields; a script's own `as` that changes a dictionary word's sounds is listed, not blocked; `--sounds` runs only that check, with no rendering or Whisper, lists the words with two readings apart, and exits 0; exit 1 only if a line is heard as something alarming, out of bounds or crude |
| `npm run voice-research -- <ep> --draft <slug> \| --drafts \| <seg> [--add <word> --line <id> --status … --note "…" \| --pattern "…"] [--dry-run]`, `-- --page` | the voice research file (`packages/show/tools/data/voice-research.json`, committed): harvest working spellings from `fit.json`, list the lines still hard, record a hard word or a pattern by hand (never a name), and regenerate `docs/voice-research.md`; `-- --sounds` (bun) marks every working spelling whose sounds are not the word's as `misleads` (the transcription accepts it, a listener does not); exit 1 while a hard line is unrecorded (node, nothing installed) |
| `npm run voices -- <ep> [--drafts] [--rule <id>:<rule>] [--dry-run] [--json]` | give every guest (of the episode, and with `--drafts` of every draft together) a voice at least 1.5 from the house and each other, and write the cast entries |
| `npm run shoot -- <ep> <seg> <t>... [--caption-scale <n>]` | frozen frames to PNG for review (Playwright); `--caption-scale` draws the caption bar larger, as the phone cut does (`?capscale=` on the page; frames named `…@<t>-cs<n>.png`) |
| `npm run thumbnail -- <ep> [<seg> <t>]` | shoot a frame into `thumbnail.jpg`: the title card (with `plainCards`, the first segment at `--t`), or a moment of a segment |
| `npm run avatar [-- --variant a\|b\|c] [--out file] [--candidates]` | render `brand/avatar.png`, the show's Bluesky profile picture, from the host puppet (Playwright); `--candidates` writes all three to `preview/_avatar/` with a contact sheet |
| `npm run banner [-- --variant a\|b\|c] [--out file.png] [--candidates]` | render `brand/banner.png`, the account's banner: the title over the set's skyline, no host (Playwright); 3000×1000 PNG, or 1500×500 when the larger is over Bluesky's 1,000,000 bytes; refused if the title is under the profile picture or a phone button or under 140 points wide on a phone; `--candidates` writes all three to `brand/candidates/` with `banner-sheet.png` (each as a desktop and a phone profile) |
| `npm run build -- <ep> [--preview]` | build into `dist/episodes/<id>/`, or a draft into `preview/<id>/`; runs the sources check and the gates-on-record check first (refuses a published build on a finding, warns in a preview) |
| `npm run on-record -- <ep>` | the gates-on-record check alone: every rundown segment that was a draft has script repetition verdicts from two reviewers, every line written at assembly has two of its own, and every real account that airs was covered by a passing consent refresh; one line per finding; exit 1 on a finding (Node builtins only, no digest, no network) |
| `npm run aired -- <ep>` | the sources check alone: every tagged line, post address, post card and real account that airs in the rundown segments has a record in `production/sources.json`; one line per finding with segment, file, line and the post's address or handle; exit 1 on a finding (Node builtins only, no digest) |
| `npm run verify` | committed builds match their sources (Node builtins only) |
| `npm run site` | generate the archive index into `dist/` (ignored, never committed) |
| `npm run preview` | generate the index, then serve `dist/` locally |
| `npm run scrape -- [--week 2026-W47 \| --days 7 \| --since <date> [--until <date>]] [--out <dir>]` | write the Bluesky digest into `data/`; no window flag means since the previous aired episode |
| `npm run lookup -- --uri\|--url\|--text\|--author\|--story\|--thread <value> [--dir <digest>] [--fields a,b \| --full]` | print compact exact post records from the newest (or a given) digest |
| `npm run media -- --dir <digest> --uri <at://…>` | fetch a post's pictures, or a video's thumbnail, from Bluesky's public CDN into `<digest>/media/` and print paths and alt text |
| `npm run sources -- check <sources.json> [--dir <digest>] [--out <file.md>] [--json]` | the live source check: cited posts unchanged, accounts' bios, labels, pinned and recent posts; exit 1 when something needs a person, 0 with only notes |
| `npm run trust -- fetch --dids <list> --out data/trust/<label> [--since <date>] [--max-repos 20] [--max-bytes <n>]` | resolve each DID's PDS, download its repo (`com.atproto.sync.getRepo`), extract events and posts into the log while it streams, discard the CAR; resumable from `repos.tsv`; a host that fails at the connection level is skipped for the rest of the run and its repos recorded `unreachable` until `fetch.retryUnreachableAfterHours`; prints the pilot report (host names of dead PDSes only in `unreachable.tsv`) |
| `npm run trust -- extract --car <file> --did <did> --out data/trust/<label>` | the same extraction from a CAR on disk |
| `npm run trust -- solve --dir data/trust/<label> --seeds <list> [--month 2026-03 \| --all-months] [--per-seed] [--restart <a>]` | monthly local-trust matrices from the log, solved from the seeds; writes `trust/<month>.bin`, `.tsv` and `.per-seed.tsv`; prints the unfetched share. `--restart` (also on `frontier`, `crawl`, `rank`) tries another restart without editing the config (lower reaches further from the seeds); such vectors, and a crawl's `crawl-top.tsv`, go under `trust/restart-<a>/` with the override in their key, beside the default ones and never confused with them |
| `npm run trust -- frontier --dir data/trust/<label> --seeds <list> [--top 200] [--restart <a>]` | the highest-trust accounts not yet fetched (and not recently unreachable), one DID per line, for the next `fetch`; with the ranking's stability against the last crawl round when there is one |
| `npm run trust -- crawl --dir data/trust/<label> --seeds <list> [--max-repos 200] [--max-rounds 8] [--since <date>\|<n>d] [--restart <a>]` | fetch the seeds, then solve and fetch the frontier round after round, until the month's top `crawl.stableTop` holds still (overlap and Spearman against the previous round, kept in `crawl-top.tsv`, for `crawl.stableRounds` rounds), the budget is spent, the rounds run out, nothing is left, or the unfetched share is under `frontier.stopShare` when that is set (off by default); one line per round; fetch's politeness throughout |
| `npm run trust -- rank --dir data/trust/<label> --seeds <list> (--month 2026-03 \| --since <date> --until <date> \| --all-months) [--top 1000] [--per-month 300] [--max-per-author 0] [--followers <tsv>] [--members <membership.json>] [--featured-factor 0.5 \| --no-featured] [--as-of-episode <id>] [--skip-empty-episodes] [--featured-as-of window\|now] [--restart <a>]` | posts and threads acted on in the window, scored by the trust of who replied, quoted, reposted or liked (each account once, at its strongest action, never the author, never the show's own account), each action at its own month's trust; the show's posts and threads rooted on them left out and counted; at most `--max-per-author` threads per root author when set; solves a month whose vector is stale; writes `rank/<label>/` (`posts.tsv`, `threads.tsv`, `accounts.tsv`, `hydrate.txt`, `rank.json`), no post text. With `--members` (the scraper's `membership.json`, or DIDs one per line) also `outside.tsv` and `outside-threads.tsv`: posts and threads by accounts outside the cluster, scored by the cluster's actions alone, with the author's follow hops from the seeds and trust rank, under the `rank.outside.*` guards; `threads.tsv` gains `memberActors` and `authorHops`; counts only, never who acted. Authors the show featured recently are dampened (`rank.featured`, the owner's request of 6 December 2026): from `docs/ledger/featured.json`, with aired and the episodes' order read as the scraper's `ledger.js` reads them, an author last on in an aired episode k aired episodes ago has every post and thread they wrote scored times `1 − (1 − lastFactor) × recovery^(k−1)` (0.5, 0.75, 0.875, …), in both rankings, as authors only (their actions and the solve untouched); every list file carries `rawScore` and `featuredFactor` after `score`, and `rank.json`'s `featured` records the rule, the aired order used and counts by factor, never a DID; `--featured-factor` replaces `lastFactor`, `--no-featured` turns it off, `--as-of-episode` counts k as if that were the latest aired episode; the ledger is read as of `rank.featured.asOf` (`--featured-as-of` for one run): `window`, the default, as of the window's end, and with `--all-months` each month's own end (an episode that aired later dampens nobody in it; `rank.json`'s `featured.byMonth` gives each month's aired order and factors), or `now`, as it stands when the command runs (`TRUST_NOW` fixes the clock; recorded in `rank.json`), every aired episode counting in every month: the year look back's setting; `--as-of-episode` is refused beside `now`; `rank.featured.countEmptyEpisodes` (true) or `--skip-empty-episodes` (false for one run) decides whether an aired episode that featured nobody counts in k. The ledger is not in the trust key. With `--all-months` each month is ranked exactly as `--month` ranks it (the dampening, the author cap and the cut at `--per-month` within the month, the outside guards likewise), then the months go in one file ranked by score: `rank` is the place in the file, a last column `monthRank` the place in the month; `rank.json`'s counts are the sums and `byMonth` each month's own. `rank.json`'s `trustWindow` names the months whose trust window starts before the log does. With `--restart` the default label gains `-restart-<a>` |
| `npm run trust:compare -- --digest <scrape folder> --rank data/trust/<label>/rank/<label> [--top 30] [--out <dir>]` | the scraper's digest and `trust rank` for the same window, side by side: accounts, stories, what each alone found, concentration; `compare.json` and `compare.md` under `data/` (private, never committed, no post text); refuses windows more than a day apart (Node builtins only) |
| `node packages/trust/bin/seeds.mjs --from <scrape folder> [--out <file>]` | the seeds' DIDs, one per line, from the scraper's `membership.json` or `digest.json`, the opt-out list applied |
| `npm run trust:lanes -- --digest <scrape folder> --rank <rank folder> [--top 40] [--outside-top 40] [--max-requests <n>] [--out <folder>] [--dry-run]` | the trust and outside lanes for researchers: the top threads of `threads.tsv` and `outside-threads.tsv`, each pointing at the digest's skeleton when it holds one, else fetched (`getPostThread`, the scraper's client, cache, budget and politeness, profiles read fresh) and built into an `x-…` skeleton by the scraper's own analysis and consent code, as the tagged lane builds an outside-cluster target; writes `lanes/trust.*`, `lanes/outside.*` and `trust/` (its own skeletons, index and by-post map) and leaves every other file in the folder as it was; `--dry-run` counts the requests and writes nothing. Run by the weekly pipeline's trust step at stage 1, and readable by hand the same way |
| `npm run trust:lanes -- --rank <rank folder made with --all-months> --out data/year/<label> [--per-month 30] [--outside-per-month 15] [--max-requests 2000] [--force] [--membership <membership.json>] [--about-show <file>]... [--names-from <scrape folder>]... [--from YYYY-MM] [--to YYYY-MM] [--profile-max-age-hours 24] [--dry-run]` | the year look back, with no digest: per month the top threads of the rank's `threads.tsv` and `outside-threads.tsv`, each fetched once (the scraper's client, politeness and generic User-Agent, a cache under the out folder, a request budget with profile checks kept back, resumable) and built into an `x-…` skeleton by the scraper's own analysis and consent code, analysed month by month; a thread in two months listed where it ranked highest and noted in the other; a thread with an account whose profile could not be read is not listed (fail closed); refused threads counted by reason, never listed; writes `skeletons/` (with `index.json`, `by-post.json`), `lanes/<month>.trust.*`, `lanes/<month>.outside.*` and `lanes/year.md` (and `year.json`): per month entries, refusals by reason, bytes, estimated tokens and the window. `--dry-run` gives the budget (thread fetches, profile batches, total) and a real run over `--max-requests` refuses to start without `--force`. The research of the year window (`npm run produce -- --year <year>`), which runs it from a warm log when the folder is missing |
| `npm run trust:size -- --digest <scrape folder or data/year/<label>> [--json]` | per lane in `lanes/`: entries, distinct skeletons, bytes of the lane's `.md` and of the skeletons it points at, and a token estimate (bytes / 4, labelled an estimate); totals for the current lanes, the trust lanes and the whole `skeletons/` folder; for a year look back folder, per month and for the year. Reads files only |
| `npm run bot -- announce <ep> [--live]` | compose the announcement post; dry run unless `--live` |
| `npm run bot -- post <ep> --video <file.mp4> --text-file <file> [--alt-file <file>] [--captions <file.vtt>] [--lang en] [--aspect <w>:<h>] [--upload-only] [--live]` | post the episode's video (no mention, no link), uploaded as a stream to the video service; `--upload-only` uploads and keeps the blob for a later post; dry run unless `--live` |
| `npm run bot -- post --undo <post> [--live]` | delete one of the show's own posts (another account's is refused before any request); the dry run shows what goes with it; dry run unless `--live` |
| `npm run bot -- reply <post> --text-file <file> --episode <ep> [--live]` | reply under one of the show's own posts, tagging only accounts in `episodes/<ep>/production/sources.json`; dry run unless `--live` |
| `npm run bot -- profile [--only avatar\|banner\|description] [--avatar <file>] [--banner <file>] [--live] [--no-backup]` | set the account's profile picture (`avatar` in `bot.config.json`), banner (`banner` there, only if the file exists unless `--only banner`) and bio (`bluesky.profile.description` in `show.config.json`); the dry run compares the bio and the banner with the live ones; dry run unless `--live` |
| `npm run bot -- repost <post> [--live] [--undo]` | repost a post whose author is in `bluesky.repostAuthors`, or take the repost back; the dry run reads the post and prints the record; dry run unless `--live` |
| `npm run bot -- dm send <handle-or-did> --file <path> [--live]` | send interview questions by direct message; dry run unless `--live` |
| `npm run bot -- dm read <handle-or-did> [--limit 50] [--json]` | read that conversation; logs in, changes nothing |
| `npm run produce -- --week 2026-W47 [--status \| --check <stage> [--task <id> \| --segment <seg>] \| --find "…" \| --from <stage> \| --rework <task> \| --exclude <id>] [--runner headless\|manual\|fixture] [--preview-only] [--no-trust]` | drive one episode through the thirteen stages; headless (the default where `claude` is signed in) stops only at a failure or a send-back; `--check … --task` prints one task's lines; `--preview-only` never publishes; `--no-trust` makes this run without the trust and outside lanes and says so in scope |
| `npm run produce -- --year 2026 [--status \| --check <stage> [--task <id>] \| --find "…" \| --from <stage>] [--runner …]` | the year window: an episode `<n>-2026-year` whose scope audits `data/year/2026/` (made from a warm `data/trust/year/` log when missing, never crawled; else it stops with the runbook) and whose research is one researcher per month; it goes as far as the repetition gate on ideas and refuses every later stage, by name |
| `node packages/writers-room/bin/end-to-end.mjs` | all thirteen stages with the real tools and prepared subagent outputs, then remove every trace |
| `npm run terraform -- <args>` | run Terraform in `terraform/` with the token loaded from `.secrets` |
| `npm test` | every package's tests (Node builtins only: no install, no browser) |
| `cargo test` in `packages/trust` | the trust package's Rust tests (no network); not part of `npm test` (its Node tests are) |

Exit codes are the same everywhere: `0` done, `1` refused or failed (a missing render, a stale
build, a draft built into `dist/`), `2` bad arguments or an unknown episode or segment. Errors
print as `error: ...`. `build` prints one line,
`built <id> <dir> segments= public= carried= sourceHash=`, and `verify` prints `ok <id>` or
`FAIL <id>: ...` per episode and then a summary.

Two studio tools have no root command and are run directly: `bun packages/show/tools/analyze.ts`
(loudness, voices, the Whisper intelligibility pass) and `node packages/show/tools/video.mjs`
(video exports into `video/<id>/`; for the cut Bluesky serves to phones, `--soften box` filters
the posting cut in its own encode against Bluesky's unfiltered 3:1 downscale, `--caption-scale <n>`
scales the caption bar as a ceiling (never over a protected post card or credit, `draw.protect`; chyrons move clear of it), `--poster <s>` puts that frame first as the poster, `--credits` ends every whole-episode file on the episode's end card, and `--preview-360` and
`--preview-720`, also on an existing file, write the streams a phone and a desktop get;
`packages/show/tools/README.md`, "For phones"). Review frames from `shoot` go to `shots/<id>/<seg>/`.
The sound editor's tools are `fit`, `voice-research` and `voices` (`packages/show/tools/README.md`,
"Fitting a script", "The voice research file" and "Giving guests voices"). Fitting is best effort
(the owner's ruling of 21 November 2026: subtitles carry the line): what the voice cannot say is
recorded in the voice research file and the line stays as written; only something heard that is
alarming, out of bounds or crude is never accepted. `voices` prints each guest's stated pronouns and applies the
owner's soft pronoun steer (`packages/show/config/voices.json`): a preference after distinctness,
off under a hand `--rule`; nothing reads a voice back as a statement about a person. `fit` caches every render and every transcription in
`packages/show/tools/.cache/`, so a re-run of an unchanged script takes seconds; it writes nothing
outside the script's own folder (`fit.json`, and `as` fields with `--apply`), and for a published
episode keeps `fit.json` in the cache. A studio tool given the path of an episode folder
(`…/episodes/<id>`) in place of `<ep>` works on that copy, so an episode on another branch can be
fitted from an extracted copy.

## The site and deployment

The Pages site is the `dist/` directory:

```
/                          the archive: every published episode, newest first
/episodes/001-pilot/       an episode
```

`packages/site` generates the archive from the manifests in `dist/episodes/*/episode.json`:
`dist/index.html`, `dist/episodes.json`, `dist/latest/` (a redirect to the newest episode)
and `dist/site-assets/`. Those four paths are gitignored and are the only things it writes. `deploy.yml` runs on every
push to `main`: `npm run verify`, `npm run site`, upload `dist/`. No dependency install, no
episode build, no browser. `ci.yml` runs the same checks and the tests on pull requests.

The repository is public, and a push to `main` deploys, so a published build on `main` is on
the site. An episode therefore lives on its own branch, `episode/<id>`, until the owner has
watched it; publishing is merging that branch and pushing `main`. The steps, and how the video
is posted, are in `docs/WORKFLOW.md`, "After review: publishing and posting".

## The scraper: `packages/scraper`

Reads public Bluesky through the public AppView API and writes a digest of one window: what
the cluster talked about, what got built, what was popular, and who said it. No dependencies
and no credentials by default. `packages/scraper/README.md` has the detail.

- **Window.** By default, from the previous aired episode's air date (read from the ledger and
  the episode's `airDate`) to now; else the last complete ISO week. `--week`, `--days` and
  `--since`/`--until` choose another.
- **Who the cluster is.** Seeds, by DID: whoever the show's Bluesky account follows, read fresh
  every run, plus the bootstrap list in `config/cluster.json`, each with its reason. Accounts
  near the seeds qualify on signals that do not depend on the seeds alone: seed follows,
  interactions, a community's public roster (Top Chicken's), the community feed, lists. The
  show's history plays no part in who is a seed.
- **Consent.** Three stops are applied in the code path, and such accounts never reach an output
  file: the opt-out list (`config/optout.json`, prefer DIDs), the `!no-unauthenticated` label
  (the archive is open to logged-out viewers), and an explicit ask to the show (a post about the
  show, or addressed to its account, asking to be left out or not to be quoted). Nothing else
  excludes anyone (the owner's ruling, 27 November 2026; bible R2, R11). A bio line about
  quoting, screenshots or AI is addressed to everyone: bios are kept only in the run's private
  data (`private/`, for the auditor), and such a line marks the account `bioReview`, a note for
  the reviewer's repost test (R6).
- **Marks** are post by post: a keyword marks the post it is in (`sensitive`), and a consent
  matter that refuses the post (it is redacted, or replies to an excluded account) marks it
  `consent`. What a post says about being quoted ("don't quote me") is a note, `repostNotes`,
  that travels with it into the skeletons, lanes and `digest.md` and refuses nothing. A story is
  left out whole only for consent: an excluded account's thread, or a redacted lead post.
- **Output** in `data/weeks/<week>/` (gitignored) or `--out`: `posts.jsonl`; `digest.json`
  (ranked stories, sections, members, authors, the ledger it read, coverage); `membership.json`
  (the seeds and the members with their membership scores, as `--membership-only` writes it
  alone); `digest.md` for a
  writer with ten minutes; `coverage.md` for the scope review (worries against thresholds,
  how members qualified, concentration, new and gone, the cluster against the roster, the feed
  and the community's own checker, suggested seeds); `skeletons/`, a card skeleton per story
  with every post's exact text, author, counts, reply and quote, alt text, media addresses and
  marks; `lanes/`, the skeleton ids for each research lane (`made`, `talk`, `games`, `voices`,
  `interview`, `tagged`), ranked; `reviewers/`, what was said about the show, for reviewers only. The
  shapes are in the package README, "Skeletons and lanes".
- **The tagged lane** (package README, "The tagged lane"): a post by a member of the window's
  cluster that tags the show's account (a mention facet with its DID) and points at something that
  is not the show is a pointer, weighted by the tagger's membership score (normalised to 0..1, with
  a diminishing return per member; weights in `config/lanes.json` `tagged`). Tags from outside the
  cluster are counted, never listed; a tag only about the show stays with reviewers. Found in what
  was collected and by `searchPosts` with the `mentions` parameter on `api.bsky.app`; a pointed-at
  thread outside the digest is fetched (one request each, capped) and analysed apart, so a tag
  changes no story, score, rank or reach. Nothing replies to, likes or acknowledges a tag.
- **Pronouns** (package README, "Pronouns"): every account's stated pronouns, `{ text, forms,
  source }` from the profile's built-in field or an explicit bio statement, or `null` (none
  stated); a conflicting bio is none, marked for the auditor. Only the phrase crosses to other
  roles: authors, skeleton posts, lane entries, `npm run lookup`; `npm run sources` flags a change.
- **Reach** stands in for views: per post and story, the separate counts, participants, and
  a score with weights in `config/scoring.json`. The pipeline uses the same score.
- **Sections:** community games (Top Chicken standings with streaks, the record and history),
  built this week, about the show (moved to `reviewers/`), new voices (never featured), interview material
  (question-and-answer pairs, each answer a member's real reply), performable threads.
- **The ledger** (`docs/ledger/`) marks each author `featuredPrevious`, `featuredEarlier` and
  `timesFeatured`, by DID, counting aired episodes only. It never ranks anyone up.
- **Media:** `npm run media` fetches one digest post's pictures or video thumbnail from the
  public CDN for a researcher to look at; never a redacted, consent-marked or about-the-show post.
- **The live source check:** `npm run sources -- check` re-reads every post and account an
  episode's `sources.json` cites, over the network, and exits 1 when something needs a person:
  an opt-out, a post or account gone, a text or cut changed, pronouns changed, or any post about
  or addressed to the show. A bio line, a general remark, a changed handle or display name is a
  note: reported in its own "Notes" section (and `notes` in `--json`), exit 0.
- **Lookup:** `npm run lookup` prints compact exact records (by URI, URL, text, author, story or
  thread), so agents never read `digest.json` whole.
- What an episode actually used is recorded in `episodes/<id>/production/sources.json`.

## Trust: `packages/trust`

Ranks accounts by how much the seeds trust them, month by month over a year: a sparse
EigenTrust over a local-trust graph built from public repos; then ranks the posts of any window
through the seeds' eyes, and sets that beside what the scraper found for the same window.
`packages/trust/README.md` has the detail.

- **Rust, apart from the Node packages.** A cargo workspace of two crates: `eigentrust`, the
  solver (no I/O, rayon only), and `trust-cli`, the `trust` command. It is not an npm workspace;
  its tests are `cargo test` and are not part of `npm test` or `npm run verify`, which stay
  install-free. `npm run trust -- …` runs it with `cargo run --release`. Its build folder
  (`packages/trust/target/`) is gitignored; `Cargo.lock` is committed.
- **Seeds come from the scraper**: `--seeds` takes the `membership.json` that every scrape writes
  (`npm run scrape -- --membership-only` writes it alone), or any list of DIDs; `packages/trust/bin/seeds.mjs`
  writes them from a full scrape's folder. A `digest.json` is refused as a list (its `members`
  is the whole cluster). Nothing here chooses seeds.
- **The event log** in `data/trust/<label>/` (gitignored): accounts and post ids interned to
  dense ids, monthly zstd files of fixed 20-byte event records (reply, quote, repost, like,
  mention, follow), the fetched accounts' posts by month in the scraper's field names, and
  `repos.tsv`, the resume state. A repo is committed all or nothing.
- **The maths.** `t' = (1-a)(Cᵀt + d·p) + a·p` with the restart weight 0.15, dangling mass
  returned to the seeds, the transpose in CSR, rows computed in parallel over ranges of equal
  entry counts, bit-identical on any number of threads. Weights and the 90-day window with a
  30-day half-life are in `packages/trust/config/trust.json`.
- **Likes are read** (`likes.enabled: true`, the owner's ruling, 6 December 2026). With the
  switch false, like records are skipped while parsing and never written.
- **Consent.** The scraper's opt-out list is always applied, with any `--exclude`: an excluded
  account is never fetched and is removed as a row and a column before anything is solved. A
  repo whose profile carries `!no-unauthenticated` keeps nothing. Follow, like and interaction
  relationships are computed with and never committed.
- **Politeness** is the scraper's: the generic User-Agent, read-only and unauthenticated, two
  requests in flight per host, backoff that honours `retry-after`, a hard budget of repos per
  run (20 by default: the pilot) and a size ceiling per repo. A dead host fails fast: a 10 s
  connect timeout and one retry for a connection-level failure, then the host is skipped for
  the rest of the run and its repos are recorded `unreachable` (not settled) and asked for
  again a day later. The summaries count dead hosts and never name them (a self-hosted PDS can
  identify a person); the names are only in the gitignored `unreachable.tsv`.
- **The adaptive crawl:** fetch the seeds, solve, fetch the `frontier`, repeat until the top of
  the ranking holds still: the month's top 200 overlapping the previous round's by 95% with
  Spearman 0.98 on the overlap, two rounds running. `trust crawl` runs that loop as one command,
  with a budget of repos and of rounds. Not the unfetched share: on the first real crawl it fell
  about one point per hundred repos (44.5% at 20, 34.8% at 548) while the top barely moved, so a
  5% stop was out of reach; `frontier.stopShare` remains as an optional extra stop, off.
- **Ranking posts.** `trust rank` scores each post acted on in a window by Σ over the distinct
  accounts that replied to, quoted, reposted or liked it of trust in the action's month × the
  action's weight, each account once at its strongest action and never the post's author;
  threads sum the same way. A month's vector is reused only while its `.key` (the config, the
  log's table lengths, the seeds, the exclusions) still matches. An excluded account is neither
  an actor nor an author anywhere in the output. The show's own account (config `show`: the
  root `show.config.json` and the scraper's `show.json` and `cluster.json`, as the scraper reads
  them) is set aside the same way, to match the digest, which moves posts about the show to the
  reviewers: its posts and every thread rooted on one are left out, it never counts as an actor,
  and `rank.json` counts what was left out. Solving is unchanged: the show is not a seed, its
  follows are. `rank.maxPerAuthor` / `--max-per-author` (0, off, by default) caps the threads one
  root author may hold in `threads.tsv`. Same log, same bytes. Hydrating the posts it
  lists (`hydrate.txt`) from the AppView is the next step and is not built.
- **Outside the cluster.** Given the cluster (`--members`), `trust rank` also ranks the posts
  whose author is not a member, a seed, the show or excluded, by the cluster's actions alone, with
  a floor of distinct cluster actors (`rank.outside.minMemberActors`, 3), a per-author cap (2), an
  optional minimum of follow hops from the seeds, and the author's place in the window's trust
  list. Hops come from the follows in the log, so they say what the crawl knows: a true distance
  can be shorter, and no known path is not far away.
- **Trust lanes** (`npm run trust:lanes`, Node, in `npm test`): a short ranked list for
  researchers instead of every skeleton, so a long look back costs fewer model tokens; `npm run
  trust:size` shows the saving in bytes and estimated tokens. It composes the scraper's own code
  (its client, `PostStore`, `Consent`, `analyze`, `buildSkeletons`) and reimplements no rule. To
  leave the digest folder's files byte-identical it writes its skeletons, their index and the
  lane hints for digest skeletons to `trust/`, and only new files to `lanes/`. Since 7 December
  2026 the weekly pipeline makes them at stage 1 and researches them at stage 2 (see "The weekly
  pipeline").
- **The year look back** (`trust:lanes` without `--digest`): the same lanes month by month from
  `trust rank --all-months` alone, for a year-end episode, because scraping a year (about 40,000
  requests and 1.5M posts) is what it avoids. Every thread is fetched and analysed apart, month by
  month, by the same composed scraper code; its consent filter cannot learn names from a week's
  response cache, so it learns them from the fetched threads, the profiles, any weekly
  `about-show.json` on the machine and any scrape cache named with `--names-from`, and refuses a
  thread with an account it could not check. `trust rank --all-months` ranks each month as its
  own window (the author cap and the cut within the month); its featured dampening is as of each
  month's end by default, and the look back runs it with `--featured-as-of now`, so the show's
  guests are lowered in every month, not only after their episode. `year.md` names the months
  whose trust window is shortened. It is the research of the year window, `npm run produce --
  --year <year>`.
- **The comparison** (`npm run trust:compare`, Node builtins only, in `npm test`): the digest
  against the trust ranking for one window, refused when the windows differ by more than a day.
  It applies the scraper's own `Consent` and opt-out list, drops what the digest marks redacted,
  about the show or consent-marked, and on the trust side the show's own posts and threads
  rooted on them (counted apart), never prints post text, and writes under `data/` only. It lists
  the strongest trust accounts that are not members from trust's whole list, and the members
  trust ranks lowest (unlisted members first, marked); its concentration section names every
  author holding three or more of a side's top N, as a reading aid that changes no ranking.

## The bot: `packages/bot`

The command line for the show's Bluesky account. **It is a CLI, not an always-on bot**: a person
runs each command; nothing listens, schedules or replies by itself (the owner: "the scope of
"the bot" at present is just a cli, not an always on bot that responds"). Every command that
writes is a dry run by default and writes only with `--live` and credentials in the environment
(`BSKY_HANDLE`, `BSKY_APP_PASSWORD`). Handling opt-out requests sent to the account is on the
roadmap, as a command a person runs.

`announce` posts a published episode with a link card. `post` posts the episode's video: the
text carries no mention and no link; the file is checked (MP4 by its bytes, 300,000,000 bytes,
600 s and pixel size by `ffprobe` when it is on the PATH, else `--aspect`), streamed to the video
service (host and DID in `bot.config.json`) with service auth tokens from the PDS, and polled
until processed; nothing is posted unless every step before succeeded. The upload is the one
request that does not use `fetch`: Node's fetch has a fixed 300 s headers timeout that would
kill a slow upload mid-write, and changing it needs the `undici` package, which is not
installed. It goes by `node:https` with an explicit `Content-Length`, no overall time limit,
and a stall limit (`video.stallSeconds`, default 120 s without a byte written). The service's
upload answer is a job status at the top level; `getJobStatus` wraps it; both are read.
`post --undo` deletes one of the show's own posts with `deleteRecord`, logs it to
`data/bot/posts.jsonl`, and leaves the stored upload alone. A processed blob is kept
in the gitignored `data/bot/video-uploads/<sha256>.json`, so `--upload-only` and a later post, or
a run after a timeout, do not upload again. `reply` is the only command that mentions anyone, on
the owner's ruling of 21 November 2026 ("The bot tags only the accounts that appear in the
episode a post is about"): only under the show's own posts, only accounts in that episode's
`production/sources.json` with the DID on record there, each handle re-resolved at run time and
refused if it moved, nobody on the opt-out list, and no links. Posts and replies are logged to
`data/bot/posts.jsonl` and `data/bot/replies.jsonl`.

`profile` sets the account's avatar, banner and bio (`description`) and nothing else (`--only`
picks one; the banner is skipped, with one line saying so, while its file does not exist): it
keeps every other field of the profile record, writes with `swapRecord` so a
concurrent change is refused, and first saves what it replaces (the picture, or the whole
record when the bio changes) to `data/bot/` (gitignored). The bio is committed, in
`bluesky.profile` in `show.config.json`; it is held to the lexicon's 256 graphemes and 2560
bytes, and may name an account as `@handle` only if that handle is in
`bluesky.profile.credited`. Its dry run reads the live record, unauthenticated, to show
whether the bio would change. `repost` reposts only posts whose author's DID is in
`bluesky.repostAuthors` (the committed list is how the owner allows an account) and who is
not on the scraper's opt-out list; its dry run reads the post from the public AppView
without logging in, live it refuses to repost twice, `--undo` deletes the repost, and every
live change is logged to `data/bot/reposts.jsonl`. A repost has no text, so it mentions
nobody. `dm send` and `dm read` interview one
person by direct message through the chat service (`atproto-proxy: did:web:api.bsky.chat#bsky_chat`);
they need an app password with direct-message access, refuse anyone on the scraper's opt-out
list, and send plain text only, never a mention or link. Message text is private: it lives
only in the terminal and the gitignored `data/bot/dm/`, never in anything committed. `dm read`
never marks a conversation read and never creates one. Both live commands refuse unless the
session's DID is `bluesky.did` in `show.config.json`.

## The weekly pipeline: `packages/writers-room`

`docs/WORKFLOW.md` (v3) is the contract for how an episode is made; this package implements it.
Subagents in seven roles do the work; the tool is the deterministic backbone between them and
**never calls a model**: it writes one brief per task, has the runner do the tasks, combines what
several subagents wrote independently with recorded arithmetic, applies the caps, and runs the gates.

| # | stage | subagents (role), in waves | the tool |
|---|---|---|---|
| 1 | scope | 1 auditor | scrapes if there is no digest; coverage figures; the trust step (the trust and outside lanes, or why not) |
| 2 | research | 1 researcher per lane, from the scraper's skeletons and lane slices, the trust and outside lanes among them when stage 1 made them; then 1 auditor screens | exact posts from the skeletons (the trust lanes' `trust/` included); the longlist, one file per kept card, `research/terms.md`; each segment the owner asked for as a one-line pointer in every lane's brief |
| 3 | rank | 2 reviewers, interest only | reach and interest weighted; a pool of about fifteen, interview candidates ranked apart |
| 4 | brainstorm | 2 or 3 writers, on the pool only | merges the ideas |
| 5 | shortlist | 2 reviewers (best joke, synergy, variety); 1 reviewer proposes the experiment | the shortlist of four or five; the interview candidates in order |
| 6 | repetition (ideas) | 2 reviewers with the ledger; a writer per repeat | strictest verdict; people rules |
| 7 | draft | 1 writer per shortlisted card, per standing segment and per segment the owner asked for (`production/owner-requests.json`), each given its card and ideas, or the owner's words and exceptions | the previous aired genre as an `avoid` line; a requested segment's shape, free slug and screened cards |
| 8 | fit | sound editors (voices, then each draft with lines to settle, best effort, recording hard words with `npm run voice-research`); a writer only when the owner asks for a rewrite | `npm run fit` on every changed draft |
| 9 | select | 2 reviewers score (a later round for drafts that joined late); 2 judge repetition on the selection (verdicts may be on a pair); a writer per repeat; 1 auditor refreshes consent | the selection with the caps, a requested segment held in it on the owner's word (a cap it breaks stops the run for the owner); `plan.json` |
| 10 | assemble | 1 writer; 2 reviewers on the lines it added; 1 auditor refreshes consent for any account or post the additions bring in; 1 sound editor | copies drafts in, merges sources and casts (and, when a requested segment joins after assembly began, copies it in, merges its guests and briefs the writer again); lists what the select refresh did not cover; fits; renders |
| 11 | stage | 1 builder per segment; then 1 auditor, a verdict per segment and a route per change | re-shoots only changed segments |
| 12 | build | none | thumbnail, build (`--preview` for a trial; the sources and gates-on-record checks inside it), `verify`, every cited post checked live |
| 13 | review | a `viewer` per cold-viewer stretch; then 1 reviewer | title and credits frames; `review/cold-viewers.md`; the pull request text |

Everything a production writes is under `episodes/<id>/production/`, reviewers' and auditors'
files under `production/review/`, so a run can stop, be inspected and resume; `state.json` records
statuses and gate results, never timestamps and never a reviewer's prose. Briefs are
`production/briefs/<stage>/<task>.md`: the role, the one place to write, a scratch folder, the check
for that task alone (`--check <stage> --task <id>`), a short reading list (the constitution, the
chapters `config/pipeline.json` `reading` names for that kind of task, the files it works from), the
gate's rules, the card's terms of use and, on a later round, what the earlier round asked. A
send-back names the stage that can fix it; only its `changes` reach that stage's briefs. The
pipeline reaches the scraper and the studio through one module each (`src/scraper.mjs`,
`src/studio.mjs`).

**Runners.** `headless` (the default where `claude auth status` says signed in, and in CI): each
brief goes to `claude -p --agent <role>` with that role's permission rules, a wave in parallel, and
the run stops only at a failure or a send-back, printing what the project manager must decide.
`manual`: the run stops at each wave and `--status` lists the subagents to spawn
(`playbooks/project-manager.md`). `fixture`: prepared outputs, for tests and `bin/end-to-end.mjs`.
The runner is remembered per run.

**Roles.** `.claude/agents/`: `writer` and `reviewer` on the latest Fable; `researcher`, `auditor`,
`sound-editor` and `builder` on the latest Opus; `viewer` on the cheapest current model, given
frames and nothing else. A guard hook on every role (`packages/writers-room/bin/guard.mjs`, a
tripwire, not a wall) fences the ledger, `docs/trials/`, `production/review/`, earlier episodes
and the trust log (`data/trust/`) from writers, researchers, builders, sound editors and viewers,
a digest's `private/` and any response cache under `data/` (`.cache/`) from all but auditors and a
digest's `reviewers/` from all but reviewers and auditors, and keeps the auditor's network
to `npm run sources` and `npm run media`. The repetition gate catches what slips through.

**The trust step** (`src/trust.mjs`, the one module that knows the trust package's files and
commands; settings in `config/pipeline.json` `trust`). After the scrape, scope refreshes the warm
like graph in `data/trust/weekly/` (`trust.crawl`: a short refresh, never a crawl from nothing
unless `coldStart`), runs `trust rank` for the digest's exact window with
`--members <digest>/membership.json --max-per-author 2`, and runs `trust:lanes --digest`. It
writes `production/scope/trust.json` (reused while the digest and settings are unchanged, so a
resumed scope does not crawl again) and a "Trust lanes" section in `scope/coverage.md`: the
unfetched share, the crawl and its stability, how many threads each lane shares with the digest
and at what story ranks, and the refusals by reason. When it cannot make the lanes it records why
and the run goes on: the switch off (`trust.enabled`, or `--no-trust`), cargo missing or older
than `rustMin`, no log, a zero crawl budget, the network refusing. With `trust.enabled` false it
runs and writes nothing, and the run is the run without trust, file for file (tested). The
digest the gates read is then the scraper's plus the trust skeletons' posts, so a card, a lookup
and a media fetch take them like any other source. `weekly-episode.yml` passes `--no-trust`: a
runner keeps no like graph between runs.

**The year window** (`--year <year>`). A year episode (`episode.json` `year`, no `week`) whose
"digest" is `data/year/<year>/`, the trust package's year look back: its skeletons and the
opt-out list, the window from `lanes/year.json`. Scope verifies the folder, or makes it from a
warm `data/trust/year/` log (`trust rank --all-months`, then `trust:lanes`), or stops with the
runbook; the auditor judges `lanes/year.md` by month (coverage, refusals, shortened windows,
concentration). Research is one researcher per month, at most `trust.year.cardsPerMonth` cards
each (6). Every stage after `trust.year.lastStage` (the repetition gate on ideas) is refused by
name, before it starts: the standing segments, sources, plan and ledger are a week's, the consent
refresh reads posts since the digest's window, and the later gates have only run on weekly
episodes.

**Gates** do not depend on a model's judgement. Among them: cards built from the scraper's skeletons,
with every picture described and no marked post (a `tagged` card records who pointed and proposes
nothing; an empty lane gets no task); **stated pronouns** on every card, the terms file and every
brief that names people, and a pronoun gate on house lines and on-screen text (a warning at draft,
blocking at assembly; real people's verbatim lines exempt); every judgement from two reviewers; the
**repetition gate** on ideas, selected scripts (including pairs) and lines added at assembly; the
**caps**, applied by the tool as it selects (one interview, nobody in more than two segments, nobody
who spoke in the previous aired episode, the accounts on screen mostly new); every draft **fitted,
best effort** (`fit.json`: nothing heard alarming, out of bounds or crude, which is listed for the
owner; every hard line recorded in the voice research file), with sound editors never changing a
word; at render, a line under the intelligibility mark or a real name not heard is a warning for the
owner's watch, and an alarming or out-of-bounds word heard still fails; every
real line verbatim, in its own context; **consent** refreshed over the network for the selection and
every cited post checked live at the build; every post shown or performed **exact** on screen;
**unread text**; **credits**; studio imports only; the constitution unchanged; the scorecard complete
and the verdict following it; the ledger agreeing with who is on screen.

The review stage writes `production/pr-title.txt` and `production/pr-body.md`. The pipeline
never commits, pushes, deploys or announces. `weekly-episode.yml` runs it with the headless
runner, preview only by default, and opens the pull request with the episode, `docs/bible/`
and `docs/ledger/`. It is manual-dispatch only until a few runs have produced episodes worth
airing. Announcing is a separate, manually dispatched workflow.

Then a person watches the whole episode with sound. The show puts words in the mouths of
puppets that stand for real accounts. Nothing airs without a person having read it.

## Configuration and secrets

The two are kept apart.

**Configuration is committed.** Anything that is not secret lives in a file in git, so it is
reviewable and the same for everyone: `show.config.json` (the site URL; the show's Bluesky
handle and DID, the authors the bot may repost, and the account's bio with the handles it may
credit), each package's own `config/` folder (the scraper's cluster, scoring, safety
and opt-out lists; the bot's wording), and `terraform/terraform.tfvars` (the zone and its
records).

**Secrets come only from the environment** and are never written to a tracked file, a log
or a build. There are three: `CLOUDFLARE_API_TOKEN` (Terraform), `BSKY_APP_PASSWORD` (the
bot, live mode only) and the model credential the weekly pipeline's writer uses. Locally
they live in `.secrets` at the repo root, which is gitignored, and the root commands that
need one load that file themselves (`npm run terraform`, `npm run bot`, `npm run produce`).
In GitHub Actions the same names are repository secrets.

A value belongs in `.secrets` only if leaking it would let someone act as the show. A handle,
a domain, a zone id and a DID are all public facts and are configuration.

## Infrastructure: `terraform/`

The show's domain is `simcluster.tv`, with DNS on Cloudflare, managed by the Terraform
configuration in `terraform/` (see its README). It manages records in an existing zone: the
site's hostname, GitHub's domain verification record, one verification record per Bluesky
handle, redirects from a hostname to a URL, and any other record through a general variable. The zone's real values are committed
in `terraform/terraform.tfvars`.

- Run it with `npm run terraform -- plan` and `npm run terraform -- apply`, which load the
  token from `.secrets`.
- State is local for now (`terraform/terraform.tfstate`, gitignored). Moving it to Cloudflare
  R2 is the next step and is documented there.
- `terraform.yml` checks format, validity and the mocked-provider tests on pull requests that
  touch `terraform/`. It never plans or applies.
- The site's host is a seam in the configuration, so the site can move from GitHub Pages to
  Cloudflare Pages without rewriting the records. That is one way out of the size budget
  above for the published site, though not for the repository's own growth.

## How the show stays able to change

Projects lose flexibility after their first formation, and a bible written from one pilot
hardens into a recipe for remaking it. Three mechanisms push the other way.

- **Two layers.** The constitution is `docs/bible/00-constitution.md` and
  `docs/bible/09-real-people.md`: only include it if it's interesting; use people's words in
  their own context and never put words in their mouths; be honest on screen about what the
  show is; the show's own review signs off before publishing. Only the owner changes it, and
  the pipeline fails any run in which either file changed. Everything else in the bible is
  DNA.
- **Every episode runs one experiment.** A reviewer, who can see what the show has tried,
  proposes it at the rank stage in `production/experiment.md` with a measure someone else can
  check; the file says only what to try. The final review judges it, and when it works the
  same pull request edits the DNA chapters, so the change to the show is approved together
  with the episode. Git history is the lineage.
- **Writers start from the community, not from the show.** Writers, researchers and builders
  cannot read the ledger or earlier episodes; reviewers can, and block repeats. Anything
  carried forward is named by the select reviewers with a reason, and the pipeline copies
  exactly those files into `production/inherited/` as reference. Earlier source stays in the
  repo so builds remain verifiable; it is hidden from those roles, not deleted.

The studio follows the same idea: a prop, shot or helper enters `packages/show` only once a
second episode needs it. Until then it lives with the episode that made it. The pilot's
single-use props are a known exception. The house cast and the studio are kept for now by the
owner's choice, which is recorded in the DNA, not the constitution.

## Decisions

- **Episodes are folders of content, not packages.** One command surface for every episode
  beats a `package.json` and Vite config per episode.
- **A build freezes the studio.** Simpler and safer than a versioned shared runtime. The cost
  is about 2 MB of repeated engine per episode.
- **Rendered assets live only in `dist/`.** See the size budget.
- **Site, scraper, bot and verify use Node builtins only.** CI and deploy need no install,
  and the supporting packages cannot break each other through a shared lockfile.
- **Rust lives only in `packages/trust`.** Solving a graph of millions of edges and parsing
  whole repos is work Node builtins do badly. It is its own cargo workspace with its own
  `Cargo.lock`, tested by `cargo test`, and nothing in `npm test`, `npm run verify`, CI or deploy
  needs cargo. Its outputs are gitignored like the scraper's. What compares its output with the
  scraper's is Node (`packages/trust/bin/`, `lib/`), reads files only, and is tested in
  `npm test`; so is `trust:lanes`, which reads the network only through the scraper's client.
- **The site URL is committed configuration, not environment.** Otherwise two people
  building the same episode would commit different pages and `verify` could not tell.
- **Subagents make the episode; a person approves it.** See "The weekly pipeline".
- **The trust lanes join the workflow (the owner's ruling, 7 December 2026).** The trust and
  outside lanes are made at stage 1 for the digest's exact window and researched at stage 2, and
  the year look back is the research of a year window. Trust orders where to look and promises
  nobody a place; only-if-it's-interesting overrules every ranking. The step degrades rather than
  breaks, so a machine without cargo or a warm log, and CI, make the episode as before. The
  pipeline never starts a crawl from nothing, which is some fourteen gigabytes of downloads, unless the configuration
  says so.

## Roadmap

1. Reusable segment formats: lift the direction patterns of the pilot's monologue, desk piece
   and panel into parametrized directors so a routine segment needs little or no new code.
2. Size: decide episode length and encoding against the budget above.
3. Consent tooling: opt-out by replying to the bot, and a public page saying how the show
   sources material and how to be left out.
4. A feed (RSS or Atom) and per-episode video cuts for posting natively to Bluesky.
5. Turn on the weekly schedule.
