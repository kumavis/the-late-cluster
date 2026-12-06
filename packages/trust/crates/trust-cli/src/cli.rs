//! Argument parsing and the subcommands. Exit codes follow the repo: 0 done, 1 refused or
//! failed, 2 bad arguments. Errors print as `error: ...`.

use crate::config::{Config, default_path};
use crate::extract::{self, Options as ExtractOptions};
use crate::fetch::{self, FetchArgs, Http};
use crate::ids::{AccountList, read_list};
use crate::log::{Log, RepoRow};
use crate::rank::{self, RankArgs, Window};
use crate::solve::{self, FrontierArgs, Months, SolveArgs};
use crate::time::{Month, days_from_civil, now, parse_datetime};
use anyhow::{Context, Result, anyhow, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const USAGE: &str = "\
trust: rank accounts by EigenTrust from the show's seed accounts (packages/trust/README.md)

  trust fetch    --dids <file> --out data/trust/<label> [--since <date>] [--max-repos 20] [--max-bytes <n>]
  trust extract  --car <file> --did <did> --out data/trust/<label> [--since <date>]
  trust solve    --dir data/trust/<label> --seeds <file> [--month 2026-03 | --all-months] [--per-seed] [--top <n>]
  trust frontier --dir data/trust/<label> --seeds <file> [--top 200] [--month 2026-03] [--out <file>]
  trust crawl    --dir data/trust/<label> --seeds <file> [--max-repos 200] [--max-rounds 8] [--since <date>]
                 [--top 200] [--month 2026-03] [--max-bytes <n>]
  trust rank     --dir data/trust/<label> --seeds <file> (--month 2026-03 | --since <date> --until <date> | --all-months)
                 [--top 1000] [--per-month 300] [--accounts 1000] [--max-per-author 0] [--followers <tsv>] [--label <name>]

  every command: [--exclude <file>]... [--config <trust.json>]
  lists (--dids, --seeds, --exclude): a text file of DIDs, a JSON list, the scraper's
  membership.json (its seeds) or optout.json, or a comma-separated list
  --since for fetch, extract and crawl: YYYY, YYYY-MM-DD, a date-time, or <n>d (n days before
  now); default config fetch.lookbackDays before now
";

/// Bad arguments: exit 2.
#[derive(Debug)]
pub struct Usage(pub String);
impl std::fmt::Display for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Usage {}

fn usage(msg: impl Into<String>) -> anyhow::Error {
    anyhow!(Usage(msg.into()))
}

struct Args {
    values: BTreeMap<String, Vec<String>>,
    flags: BTreeSet<String>,
}

const FLAGS: &[&str] = &["all-months", "per-seed", "help"];

impl Args {
    fn parse(raw: &[String], allowed: &[&str]) -> Result<Args> {
        let mut values: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut flags = BTreeSet::new();
        let mut it = raw.iter();
        while let Some(a) = it.next() {
            let Some(name) = a.strip_prefix("--") else { return Err(usage(format!("unexpected argument {a}"))) };
            let (name, inline) = match name.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (name, None),
            };
            if !allowed.contains(&name) && !["exclude", "config", "help"].contains(&name) {
                return Err(usage(format!("unknown option --{name}")));
            }
            if FLAGS.contains(&name) {
                flags.insert(name.to_string());
                continue;
            }
            let v = match inline {
                Some(v) => v,
                None => it.next().cloned().ok_or_else(|| usage(format!("--{name} needs a value")))?,
            };
            values.entry(name.to_string()).or_default().push(v);
        }
        Ok(Args { values, flags })
    }
    fn one(&self, k: &str) -> Option<&str> {
        self.values.get(k).and_then(|v| v.last()).map(String::as_str)
    }
    fn need(&self, k: &str) -> Result<&str> {
        self.one(k).ok_or_else(|| usage(format!("--{k} is required")))
    }
    fn num<T: std::str::FromStr>(&self, k: &str) -> Result<Option<T>> {
        self.one(k).map(|v| v.replace('_', "").parse::<T>().map_err(|_| usage(format!("--{k}: not a number: {v}")))).transpose()
    }
    fn flag(&self, k: &str) -> bool {
        self.flags.contains(k)
    }
}

fn load_config(a: &Args) -> Result<Config> {
    let p = a.one("config").map(PathBuf::from).unwrap_or_else(default_path);
    Config::load(&p)
}

/// The opt-out list (always) and every `--exclude`.
fn exclusions(cfg: &Config, a: &Args) -> Result<AccountList> {
    let p = cfg.opt_out_path();
    let mut l = read_list(p.to_str().unwrap_or_default()).with_context(|| format!("the opt-out list {}", p.display()))?;
    for e in a.values.get("exclude").into_iter().flatten() {
        l.extend(read_list(e)?);
    }
    Ok(l)
}

fn since(cfg: &Config, a: &Args) -> Result<i64> {
    let v = a.one("since").or(a.one("since-year"));
    match v {
        None => Ok(now() - cfg.fetch.lookback_days * 86_400),
        Some(y) if y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit()) => Ok(days_from_civil(y.parse().unwrap(), 1, 1) * 86_400),
        Some(d) if d.len() > 1 && d.ends_with('d') && d[..d.len() - 1].bytes().all(|b| b.is_ascii_digit()) => {
            let n: i64 = d[..d.len() - 1].parse().map_err(|_| usage(format!("--since: not a number of days: {d}")))?;
            Ok(now() - n * 86_400)
        }
        Some(d) => parse_datetime(d).ok_or_else(|| usage(format!("--since: not a date: {d}"))),
    }
}

fn label_dir(a: &Args, key: &str) -> Result<PathBuf> {
    Ok(PathBuf::from(a.need(key)?))
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_multi_thread().enable_all().build()?)
}

fn cmd_fetch(raw: &[String]) -> Result<i32> {
    let a = Args::parse(raw, &["dids", "out", "since", "since-year", "max-repos", "max-bytes"])?;
    let cfg = load_config(&a)?;
    let dids = read_list(a.need("dids")?)?;
    if !dids.handles.is_empty() {
        eprintln!("fetch: {} entries are not DIDs and were skipped", dids.handles.len());
    }
    let ex = exclusions(&cfg, &a)?;
    let mut log = Log::open(&label_dir(&a, "out")?)?;
    let args = FetchArgs {
        dids: dids.dids,
        max_repos: a.num("max-repos")?.unwrap_or(cfg.fetch.max_repos),
        max_bytes: a.num("max-bytes")?.unwrap_or(cfg.fetch.max_repo_bytes),
        since: since(&cfg, &a)?,
        excluded: ex.did_set(),
        excluded_handles: ex.handles.iter().cloned().collect(),
    };
    let summary = runtime()?.block_on(fetch::run(&cfg, &mut log, args))?;
    if summary.failed > 0 {
        eprintln!("fetch: {} repos failed and were not recorded; run again to retry them", summary.failed);
        return Ok(1);
    }
    Ok(0)
}

/// Fetch the seeds, then solve, fetch the frontier and solve again, round after round, until
/// the unfetched share is under `frontier.stopShare`, the repo budget is spent, the rounds run
/// out or nothing is left to fetch.
fn cmd_crawl(raw: &[String]) -> Result<i32> {
    let a = Args::parse(raw, &["dir", "seeds", "since", "max-repos", "max-rounds", "max-bytes", "top", "month"])?;
    let cfg = load_config(&a)?;
    let seed_list = seeds(&a)?;
    let ex = exclusions(&cfg, &a)?;
    let month = a.one("month").map(|m| Month::parse(m).ok_or_else(|| usage(format!("--month: expected YYYY-MM, got {m}")))).transpose()?;
    let budget: usize = a.num("max-repos")?.unwrap_or(cfg.crawl.max_repos);
    let rounds: usize = a.num("max-rounds")?.unwrap_or(cfg.crawl.max_rounds);
    let top: usize = a.num("top")?.unwrap_or(cfg.frontier.top);
    let max_bytes: u64 = a.num("max-bytes")?.unwrap_or(cfg.fetch.max_repo_bytes);
    let since = since(&cfg, &a)?;
    if rounds == 0 {
        return Err(usage("--max-rounds must be at least 1"));
    }
    let mut log = Log::open(&label_dir(&a, "dir")?)?;
    let rt = runtime()?;
    let http = Arc::new(Http::new(&cfg)?);
    let stop = cfg.frontier.stop_share;
    let mut spent = 0usize;
    let mut failed = 0usize;
    let mut next: Vec<String> = seed_list.dids.clone();
    let mut why = format!("the {rounds} rounds ran out");
    eprintln!(
        "crawl: from {} seeds, a budget of {budget} repos over at most {rounds} rounds; stop under {:.1}% unfetched",
        seed_list.dids.len(),
        100.0 * stop
    );
    for round in 1..=rounds {
        let left = budget.saturating_sub(spent);
        let args = FetchArgs {
            dids: next.clone(),
            max_repos: left,
            max_bytes,
            since,
            excluded: ex.did_set(),
            excluded_handles: ex.handles.iter().cloned().collect(),
        };
        let summary = rt.block_on(fetch::run_with(&http, &cfg, &mut log, args))?;
        spent += summary.attempted;
        failed += summary.failed;
        let fa = FrontierArgs { seeds: seed_list.clone(), exclude: ex.clone(), month, top };
        let (frontier, share, m) = solve::frontier(&cfg, &log, &fa)?;
        let statuses = summary.by_status.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
        let fetched = log.repos.values().filter(|r| r.fetched()).count();
        println!(
            "round {round}: fetched {} repos{}; {fetched} repos in the log; {m} unfetched share {:.1}%; frontier {}; budget left {}",
            summary.attempted,
            if statuses.is_empty() { String::new() } else { format!(" ({statuses})") },
            100.0 * share,
            frontier.len(),
            budget.saturating_sub(spent)
        );
        if share < stop {
            why = format!("the unfetched share is under {:.1}%", 100.0 * stop);
            break;
        }
        if spent >= budget {
            why = format!("the budget of {budget} repos is spent");
            break;
        }
        if frontier.is_empty() {
            why = "nothing left that can be fetched".into();
            break;
        }
        next = frontier;
    }
    println!(
        "crawl: stopped: {why}; {spent} repos attempted, {failed} failed and will be asked for again; {} requests",
        http.requests.load(std::sync::atomic::Ordering::Relaxed)
    );
    Ok(if failed > 0 { 1 } else { 0 })
}

fn cmd_rank(raw: &[String]) -> Result<i32> {
    let a = Args::parse(
        raw,
        &["dir", "seeds", "month", "since", "until", "all-months", "top", "per-month", "accounts", "max-per-author", "followers", "label"],
    )?;
    let cfg = load_config(&a)?;
    let log = Log::open_existing(&label_dir(&a, "dir")?)?;
    let date = |k: &str| -> Result<Option<i64>> {
        a.one(k).map(|v| parse_datetime(v).ok_or_else(|| usage(format!("--{k}: not a date: {v}")))).transpose()
    };
    let window = match (a.one("month"), date("since")?, date("until")?, a.flag("all-months")) {
        (Some(m), None, None, false) => Window::Month(Month::parse(m).ok_or_else(|| usage(format!("--month: expected YYYY-MM, got {m}")))?),
        (None, Some(since), Some(until), false) => {
            if until <= since {
                return Err(usage("--until must be after --since"));
            }
            Window::Range { since, until }
        }
        (None, None, None, true) => Window::AllMonths,
        (None, Some(_), None, false) | (None, None, Some(_), false) => return Err(usage("--since and --until go together")),
        _ => return Err(usage("give one window: --month, --since with --until, or --all-months")),
    };
    let followers = a.one("followers").map(|p| rank::read_followers(Path::new(p))).transpose()?;
    let args = RankArgs {
        seeds: seeds(&a)?,
        exclude: exclusions(&cfg, &a)?,
        window,
        top: a.num("top")?.unwrap_or(cfg.rank.top),
        per_month: a.num("per-month")?.unwrap_or(cfg.rank.per_month),
        accounts: a.num("accounts")?.unwrap_or(cfg.rank.accounts),
        max_per_author: a.num("max-per-author")?.unwrap_or(cfg.rank.max_per_author),
        show: cfg.show_accounts()?,
        followers,
        label: a.one("label").map(String::from),
    };
    let started = std::time::Instant::now();
    let o = rank::run(&cfg, &log, &args)?;
    let list = |v: &[Month]| if v.is_empty() { "none".to_string() } else { v.iter().map(Month::to_string).collect::<Vec<_>>().join(" ") };
    println!(
        "rank: trust solved for {}, reused for {}; {} posts and {} threads written in {:.2}s -> {}",
        list(&o.solved),
        list(&o.reused),
        o.posts,
        o.threads,
        started.elapsed().as_secs_f64(),
        o.out.display()
    );
    Ok(0)
}

fn cmd_extract(raw: &[String]) -> Result<i32> {
    let a = Args::parse(raw, &["car", "did", "out", "since", "since-year"])?;
    let cfg = load_config(&a)?;
    let did = a.need("did")?.to_string();
    let car = PathBuf::from(a.need("car")?);
    let ex = exclusions(&cfg, &a)?;
    if ex.did_set().contains(&did) {
        bail!("{did} is excluded (opt-out or --exclude); nothing extracted");
    }
    let mut log = Log::open(&label_dir(&a, "out")?)?;
    if log.repos.get(&did).is_some_and(RepoRow::settled) {
        println!("extract: {did} is already in repos.tsv; nothing to do");
        return Ok(0);
    }
    let opts = ExtractOptions {
        likes: cfg.likes.enabled,
        since: since(&cfg, &a)?,
        now: now(),
        mem_limit_mb: cfg.fetch.mem_limit_mb,
        spill_dir: log.dir.join(".tmp").join(format!("{}", std::process::id())),
    };
    let started = std::time::Instant::now();
    let (x, bytes) = runtime()?.block_on(extract::extract_file(&car, &did, &opts))?;
    let excluded_label = x.flags.iter().any(|f| f == "no-unauthenticated");
    let row = RepoRow {
        did: did.clone(),
        pds: format!("file:{}", car.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()),
        rev: x.rev.clone(),
        fetched_at: now(),
        bytes,
        status: if excluded_label { "excluded-label".into() } else { "ok".into() },
        handle: String::new(),
        flags: x.flags.iter().cloned().chain(x.spilled.then(|| "spilled".to_string())).collect(),
        records: x.records.clone(),
        events: 0,
        posts: 0,
    };
    let (kinds, months) = extract::summarise(&x);
    let stats = log.commit(&x, row)?;
    let kinds = kinds.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
    let records = x.records.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
    println!(
        "extract: {did} rev {} ({bytes} bytes, {:.2}s): {} events ({kinds}) over {} months, {} posts; {} out of window, {} undecodable{}",
        x.rev,
        started.elapsed().as_secs_f64(),
        stats.events,
        months.len(),
        stats.posts,
        x.out_of_window,
        x.undecodable,
        if excluded_label { "; the profile carries !no-unauthenticated: nothing kept" } else { "" }
    );
    println!("records seen: {records}");
    Ok(0)
}

fn seeds(a: &Args) -> Result<AccountList> {
    read_list(a.need("seeds")?)
}

fn cmd_solve(raw: &[String]) -> Result<i32> {
    let a = Args::parse(raw, &["dir", "seeds", "month", "all-months", "per-seed", "top"])?;
    let cfg = load_config(&a)?;
    let log = Log::open_existing(&label_dir(&a, "dir")?)?;
    let months = match (a.one("month"), a.flag("all-months")) {
        (Some(_), true) => return Err(usage("--month and --all-months are exclusive")),
        (Some(m), false) => Months::One(Month::parse(m).ok_or_else(|| usage(format!("--month: expected YYYY-MM, got {m}")))?),
        (None, true) => Months::All,
        (None, false) => Months::Latest,
    };
    let args = SolveArgs {
        seeds: seeds(&a)?,
        exclude: exclusions(&cfg, &a)?,
        months,
        per_seed: a.flag("per-seed"),
        top: a.num("top")?.unwrap_or(cfg.solve.top),
    };
    solve::run(&cfg, &log, &args)?;
    Ok(0)
}

fn cmd_frontier(raw: &[String]) -> Result<i32> {
    let a = Args::parse(raw, &["dir", "seeds", "top", "month", "out"])?;
    let cfg = load_config(&a)?;
    let log = Log::open_existing(&label_dir(&a, "dir")?)?;
    let month = a.one("month").map(|m| Month::parse(m).ok_or_else(|| usage(format!("--month: expected YYYY-MM, got {m}")))).transpose()?;
    let args = FrontierArgs { seeds: seeds(&a)?, exclude: exclusions(&cfg, &a)?, month, top: a.num("top")?.unwrap_or(cfg.frontier.top) };
    let (dids, share, m) = solve::frontier(&cfg, &log, &args)?;
    let text: String = dids.iter().map(|d| format!("{d}\n")).collect();
    match a.one("out") {
        Some(p) => std::fs::write(Path::new(p), &text).with_context(|| format!("writing {p}"))?,
        None => print!("{text}"),
    }
    let stop = cfg.frontier.stop_share;
    eprintln!(
        "frontier {m}: {} unfetched accounts listed; unfetched share {:.1}% ({})",
        dids.len(),
        100.0 * share,
        if share < stop {
            format!("under {:.0}%: the crawl can stop", 100.0 * stop)
        } else {
            format!("fetch these, then solve again; stop under {:.0}%", 100.0 * stop)
        }
    );
    Ok(0)
}

pub fn main(raw: &[String]) -> i32 {
    let Some(cmd) = raw.first() else {
        eprint!("{USAGE}");
        return 2;
    };
    let rest = &raw[1..];
    if rest.iter().any(|a| a == "--help") || cmd == "help" || cmd == "--help" {
        print!("{USAGE}");
        return 0;
    }
    let r = match cmd.as_str() {
        "fetch" => cmd_fetch(rest),
        "extract" => cmd_extract(rest),
        "solve" => cmd_solve(rest),
        "frontier" => cmd_frontier(rest),
        "rank" => cmd_rank(rest),
        "crawl" => cmd_crawl(rest),
        other => Err(usage(format!("unknown command {other}"))),
    };
    match r {
        Ok(code) => code,
        Err(e) if e.downcast_ref::<Usage>().is_some() => {
            eprintln!("error: {e}\n\n{USAGE}");
            2
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            1
        }
    }
}
