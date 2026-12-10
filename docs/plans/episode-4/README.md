# Episode 4: the plan, and how to start it

The owner asked for this on 10 December 2026: the plan and every instruction for episode 4 on
`main`, so that a fresh agent can start the run. Nothing here has been run yet.

**For the agent that starts it:** you are the project manager (`CLAUDE.md`, "Roles and models").
Read `CLAUDE.md`, `docs/WORKFLOW.md` and `packages/writers-room/playbooks/project-manager.md`, then
this file, and do the steps under "Start the run" in order. Do not write episode content.

## What the owner asked for

Their words of 10 December 2026, verbatim:

> ok so for episode four i we can pull stories / threads from since episode two until now. the most
> important thing for the stories we choose is not coverage of the most popular topics but
> showcasing whats happening in the community, celebrating its creations, weaving some coherent
> meta-stories/themes so that the show feels deeper and meaningful that just a bunch of loose clips
> and highlights.

Then a story lead, and a way to use it:

> this might be an interesting one to pull from https://bsky.app/profile/iame.li/post/3n4bgk4hfbk2b
> and its so fresh that it might be delightfully freaky to call out some of the thread participants

> but not in a way thats "boring for the rest of the audience" whatever that means

## What that means for the run

- **A regular episode, on the usual workflow.** All thirteen stages, standing segments included.
  It is not the year-end episode: the year's trust lanes in `data/year/2026/` are for that one and
  are not used here.
- **The window: 20 November 2026 00:00 UTC to when the scrape runs.** Episode 2's window was 13 to
  19 November (its news segment used a few posts of the 20th; the repetition gate catches any
  repeat). Episode 3 was the holiday special and used no window, so nothing after 19 November has
  been on the show. This replaces the 6 December ruling that the window starts at 28 November
  (`docs/ledger/register.md`).
- **One fresh scrape of the whole window.** The scrape on the owner's Mac,
  `data/ranges/2026-11-28T0000Z_2026-12-06T0353Z/`, covers only 28 November to 6 December. Two
  digests cannot be stitched together, and a story that runs across the weeks has to be grouped as
  one story for the themes to show. So: one scrape, `--since 2026-11-20`. The scraper allows
  ranges of up to 60 days. That 8-day scrape used 835 of its 900 requests with no baseline pages,
  so this one gets a budget of 3,000.
- **Selection by the owner's direction, not by popularity.** `owner-direction.md` in this folder
  becomes the episode's `production/owner-direction.md`. The tool puts it into every researcher's,
  reviewer's and writer's brief (`docs/WORKFLOW.md`, "The owner's direction"). It says where to
  look and what to prefer. It overrides no gate, and only-if-it's-interesting still overrides it.
- **The trust lanes.** The warm weekly trust log on the Mac is `data/trust/ep4/` (543 repos), not
  the default `data/trust/weekly/`, so the run takes `--settings docs/plans/episode-4/settings.json`,
  which only points the trust step at it. The step refreshes at most 50 repos. If it cannot make
  the lanes, the run carries on without them (that is not a stop).
- **The owner's thread.** The post above was made on about 9 December, so it falls inside the
  window. It reaches researchers through the direction as a pointer. Nobody here has read it yet:
  this plan was written where Bluesky cannot be reached.
- **The eight from episode 2.** The 6 December ruling stands: the holiday special counts as their
  rest, so they are not barred. Prefer other people when the material is equally strong.

## Start the run

On the owner's Mac (the data, cargo and a signed-in `claude` are there), from the repository root:

```sh
# 0. Up to date, on the episode's own branch (an episode is made on its own branch, CLAUDE.md).
git checkout main && git pull
W=$(date -u +%G-W%V)                                   # the ISO week the run starts in, e.g. 2026-W50
git checkout -b "episode/004-$(echo "$W" | tr A-Z a-z)"

# 1. The scrape: one digest for the whole window. Resumable: if it stops, run it again.
npm run scrape -- --since 2026-11-20 --out data/ranges/ep4 --max-requests 3000

# 2. The episode, scaffolded first so the direction is in place before any brief is written.
npm run episode:new -- --title "Week $W" --week "$W" --slug "$(echo "$W" | tr A-Z a-z)"
EP=$(ls -d episodes/004-* | head -1)                    # e.g. episodes/004-2026-w50
mkdir -p "$EP/production"
cp docs/plans/episode-4/owner-direction.md "$EP/production/owner-direction.md"

# 3. The run.
npm run produce -- --week "$W" --digest data/ranges/ep4 --settings docs/plans/episode-4/settings.json
```

Then follow the playbook at every stop. `--status` says where it is.

**After scope, check the owner's thread is in the digest:**

```sh
npm run produce -- --week "$W" --find "https://bsky.app/profile/iame.li/post/3n4bgk4hfbk2b"
```

If it isn't, the scrape did not reach it (its author may be outside the cluster). Tell the owner and
carry on. Don't fetch it some other way: a post that isn't in the digest can't pass the gates. If
the owner wants it in, the way that keeps every rule is the audience lane: the owner, as a member,
posts a quote of it that tags the show's account. Then a builder rescrapes the same window into the
same folder (its `.cache` keeps that cheap) and the run goes `--from scope`.

**Things for the scope auditor to weigh.** The 8-day scrape's coverage report raised three worries,
and a three-week window will probably raise them again:

- 70% of builds came from accounts the show has already featured. With this direction that matters
  more than usual. If the made lane is mostly earlier guests, a rescrape with a wider member cap
  (`expansion.maxMembers` in `packages/scraper/config/cluster.json`, 250 now) is a fair ask, within
  the request budget.
- Only 15% of members were in the community feed.
- The cap cut 76% of qualified accounts.

These are the auditor's to judge. This file only says that the owner's direction makes the made
lane the one to protect.

## What the 8-day scrape suggests (for the project manager only)

These are the project manager's impressions from the 28 November to 6 December digest, read on
7 December. They are not for any brief. They are here so that you can tell whether the run found
what was plainly there. They promise nobody a place, and the cards will say what is really there.

- **Things that got made:** a run of requests to a member's build bot answered within minutes (a
  dislike button for Bluesky, a "slopmeter", a year-in-review page); members racing to run a newly
  released open-weights model on their own laptops, with their own engines and compressions; a
  self-roast page; a community "wrapped" for the year.
- **Possible through-lines:** what "vibe coding" means at the end of 2026 (asked outright, and
  answered with things people built); taking stock of the year ("there are 29 days left in 2026,
  what have you accomplished this year?", 253 quotes); the community meeting a week of
  cryptography scares with jokes and one member cracking a leaked hash.
- **Weaker for this episode:** big outside news the community only reacted to, unless the
  reaction is the story.
- **Not seen yet:** 20 to 27 November and everything after 6 December.

## When the run ends

The review stage writes the pull request text. The project manager reports to the owner with what
they are unsure of at the top, and also says in a line or two which through-lines the episode
settled on and how the owner's thread was used, or why it wasn't. Nothing is pushed, opened or
aired without the owner's word (`CLAUDE.md`, "Outward-facing actions").
