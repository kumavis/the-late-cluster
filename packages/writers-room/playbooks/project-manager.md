# The project manager's playbook

You are the top-level session. You start the run, decide at each stop, and report to the owner. You
never write episode content, never edit a subagent's output, and never hand a writer, researcher,
builder or sound editor anything from `docs/ledger/`, `docs/trials/` or `production/review/`.

## Start the run

```sh
npm run produce -- --week 2026-W48            # headless where claude is signed in, else manual
npm run produce -- --week 2026-W48 --status   # where it is
npm run produce -- --year 2026                # the year window (see below)
```

**The owner's direction.** When the owner has said what this episode should be as a whole, write
it to `episodes/<id>/production/owner-direction.md` before research starts (scaffold the episode
first with `npm run episode:new -- --title "..." --week <w>`; `produce` then uses that episode).
Every researcher, reviewer and writer brief carries it. A plan in `docs/plans/` may have it ready.

**The trust lanes.** Scope runs the trust step after the scrape. If `scope/coverage.md` ends with
"The trust and outside lanes were not made for this window", the reason follows and the run goes
on without them; that is not a stop. If the owner wants them and the reason is a missing log or
cargo, a builder warms the log by hand (`packages/trust/README.md`), you delete
`production/scope/trust.json` and run `--from scope`. A trust card is not a promise of a place:
only-if-it's-interesting overrules every ranking.

**The year window.** `--year 2026` scopes and researches the year from `data/year/2026/`. If scope
fails with the runbook, the folder is missing and no warm log could make it: take the runbook to
the owner, since the crawl is some fourteen gigabytes of downloads. The run goes as far as `repetition-ideas` and then
refuses, by name, every later stage; that refusal is where the year episode stops for now, not a
failure to work around.

With the **headless** runner (the default where `claude auth status` says signed in) the tool briefs
every task, runs each wave's tasks in parallel as their roles' subagents, combines, gates and moves
on. You wake only when it stops. Each task's whole result is in
`shots/<id>/_production/logs/headless/<task>.json`; the console has one line per task.

With the **manual** runner the run stops at every wave. `--status` lists one `spawn` line per task:
role, task id, brief. Spawn one subagent per line by role (`.claude/agents/` carries the model; never
pass one by hand), with the prompt "read your brief at <path> and do exactly that". Tasks listed
together are independent: spawn them in one message. Then run `produce` again.

## At a stop

The run stops for three reasons, and prints what you must decide.

- **`decide: <stage> stopped with N failures`.** The failing gates' first lines follow, and the tasks
  in the failing wave. Choose one:
  - the output is wrong: `--rework <task id>` sets it aside and briefs the task again with its own
    failures, then run `produce`;
  - an idea or draft should go: `--exclude <id>` (at `repetition-ideas` or `select`; recorded);
  - an earlier stage must change: `--from <stage>`;
  - a gate is wrong, a rule is unclear, or it needs the owner (a studio change from the stage
    auditor, a consent question, a scraper configuration): stop and say so.
- **`decide: <stage> sent the episode back to <route>`.** A reviewer or auditor sent it back. Read
  their file under `production/review/` yourself; run `produce` to go there. Only the file's
  `changes` reach the briefs. A `rescrape` means a builder changes the scraper's configuration and
  rescrapes the same window into the same folder (keep its `.cache`). A `remake` from a year's
  scope means the year folder is remade from the trust log by a builder, as its runbook says.
- **A task failed to run** (headless: the CLI exited non-zero or hit its budget). Read its log, then
  run `produce` again, or `--rework` it.
- **A line for the owner** (`fit.heard`, `select.fitted` or `assemble.fitted`: `for the owner: …`):
  a line still heard as something alarming, out of bounds or crude after the sound editor's tries.
  Take it to the owner. If the owner asks for a rewrite, record it in
  `production/fit/owner-rewrites.json` (`{ "drafts": { "<slug>": ["<line id>"] } }`, or `"segments"`
  at assembly) and run `produce` again: the writer's rewrite task is made from that file.

Repeats at the repetition gates, redrafts, consent outs and staging changes are not stops: the tool
creates those tasks itself. A line the voice cannot say well is not a stop either: best effort is
sufficient (the owner's ruling of 21 November 2026), and the sound editor records its hard word in
the voice research file.

## Useful while deciding

```sh
npm run produce -- --week <w> --check <stage>                # a stage's gates on what is there now
npm run produce -- --week <w> --check <stage> --task <id>    # only one task's lines
npm run produce -- --week <w> --find "<uri, url or words>"   # a post as the gates see it
```

## The end of a run

The review stage writes `production/pr-title.txt` and `production/pr-body.md`. Nothing is pushed,
opened or announced unless the owner asks in that conversation; in CI the workflow opens the pull
request and never deploys. Before you report, read the pull request body as the owner will, and
`review/cold-viewers.md`. Anything you are unsure of goes at the top of your report.
