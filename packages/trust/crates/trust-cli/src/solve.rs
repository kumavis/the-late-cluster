//! `trust solve` and `trust frontier`: monthly local-trust matrices from the event log,
//! solved with EigenTrust from the seeds.

use crate::config::Config;
use crate::ids::AccountList;
use crate::log::{Event, Kind, Log};
use crate::time::Month;
use anyhow::{Context, Result, bail};
use eigentrust::{Edge, MultiSolution, Options, Transposed, per_seed, solve, solve_multi};
use rayon::prelude::*;
use std::collections::{BTreeSet, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

/// Who is in, who is out, and who the seeds are, as dense ids.
pub struct Population {
    /// DIDs by id: the log's accounts, then seeds the log has not seen.
    pub dids: Vec<String>,
    pub excluded: Vec<bool>,
    pub fetched: Vec<bool>,
    /// Can still be fetched: no settled row in repos.tsv.
    pub fetchable: Vec<bool>,
    pub seeds: Vec<u32>,
    pub notes: Vec<String>,
    /// Excluded DIDs from the lists, for accounts the log has never seen.
    pub excluded_dids: BTreeSet<String>,
}

impl Population {
    pub fn new(log: &Log, seeds: &AccountList, exclude: &AccountList) -> Result<Population> {
        let mut dids: Vec<String> = (0..log.accounts.end()).map(|i| log.accounts.name(i).unwrap().to_string()).collect();
        let mut notes = vec![];
        let ex_dids = exclude.did_set();
        let ex_handles: BTreeSet<&str> = exclude.handles.iter().map(String::as_str).collect();
        let excluded_did = |d: &str| {
            ex_dids.contains(d)
                || log.repos.get(d).is_some_and(|r| {
                    matches!(r.status.as_str(), "excluded-label" | "excluded")
                        || (!r.handle.is_empty() && ex_handles.contains(r.handle.as_str()))
                })
        };
        let unmatched_handles = exclude.handles.iter().filter(|h| !log.repos.values().any(|r| &r.handle == *h)).count();
        if unmatched_handles > 0 {
            notes.push(format!(
                "{unmatched_handles} excluded handle(s) match no fetched account; only DIDs are matched elsewhere (prefer DIDs)"
            ));
        }
        let mut seed_ids = vec![];
        let mut seeds_excluded = 0;
        for s in &seeds.dids {
            if excluded_did(s) {
                seeds_excluded += 1;
                continue;
            }
            let id = match log.accounts.get(s) {
                Some(id) => id,
                None => {
                    notes.push(format!("seed {s} is not in the log yet (no data: all its mass returns to the seeds)"));
                    dids.push(s.clone());
                    (dids.len() - 1) as u32
                }
            };
            if !seed_ids.contains(&id) {
                seed_ids.push(id);
            }
        }
        if seeds_excluded > 0 {
            notes.push(format!("{seeds_excluded} seed(s) dropped: excluded"));
        }
        if !seeds.handles.is_empty() {
            notes.push(format!("{} seed handle(s) ignored: seeds are by DID", seeds.handles.len()));
        }
        if seed_ids.is_empty() {
            bail!("no seeds left (give --seeds a file of DIDs)");
        }
        let excluded: Vec<bool> = dids.par_iter().map(|d| excluded_did(d)).collect();
        let fetched: Vec<bool> = dids.iter().map(|d| log.repos.get(d).is_some_and(|r| r.fetched())).collect();
        let fetchable: Vec<bool> = dids.iter().map(|d| !log.repos.get(d).is_some_and(|r| r.settled())).collect();
        Ok(Population { dids, excluded, fetched, fetchable, seeds: seed_ids, notes, excluded_dids: ex_dids })
    }

    /// Is this DID excluded: by id when the log knows it, else by the lists.
    pub fn is_excluded_did(&self, log: &Log, did: &str) -> bool {
        match log.accounts.get(did) {
            Some(id) if (id as usize) < self.excluded.len() => self.excluded[id as usize],
            _ => self.excluded_dids.contains(did),
        }
    }

    pub fn n(&self) -> usize {
        self.dids.len()
    }

    pub fn pre_trust(&self) -> Vec<f64> {
        let mut p = vec![0.0; self.n()];
        for &s in &self.seeds {
            p[s as usize] = 1.0;
        }
        p
    }

    /// Σ trust on accounts whose own repo is not in the log.
    pub fn unfetched_share(&self, t: &[f64]) -> f64 {
        // `+ 0.0`: an empty float sum is -0.0, which prints as "-0.0%".
        t.iter().zip(&self.fetched).filter(|(_, f)| !**f).map(|(x, _)| x).sum::<f64>() + 0.0
    }
}

fn kind_weight(cfg: &Config, k: Kind) -> f64 {
    let w = &cfg.weights;
    match k {
        Kind::Reply => w.reply,
        Kind::Quote => w.quote,
        Kind::Repost => w.repost,
        Kind::Like => w.like,
        Kind::Mention => w.mention,
        Kind::Follow => w.follow,
    }
}

/// Walks the log's months in order and yields each month's matrix.
pub struct MonthlyGraphs<'a> {
    cfg: &'a Config,
    log: &'a Log,
    pop: &'a Population,
    months: Vec<Month>,
    /// Index into `months` of the next month to load.
    next: usize,
    /// (src << 32 | dst) of every follow so far, sorted and unique.
    follows: Vec<u64>,
    recent: VecDeque<(Month, Vec<Event>)>,
    pub likes_ignored: u64,
}

pub struct MonthGraph {
    pub month: Month,
    pub matrix: Transposed,
    pub follow_edges: usize,
    pub interaction_pairs: usize,
    pub events_in_window: usize,
}

impl<'a> MonthlyGraphs<'a> {
    pub fn new(cfg: &'a Config, log: &'a Log, pop: &'a Population) -> Result<Self> {
        Ok(MonthlyGraphs { cfg, log, pop, months: log.months()?, next: 0, follows: vec![], recent: VecDeque::new(), likes_ignored: 0 })
    }

    pub fn log_months(&self) -> &[Month] {
        &self.months
    }

    fn keep(&self, e: &Event) -> bool {
        e.src != e.dst && !self.pop.excluded[e.src as usize] && !self.pop.excluded[e.dst as usize]
    }

    /// Load every log month up to and including `m`.
    fn advance_to(&mut self, m: Month) -> Result<()> {
        while self.next < self.months.len() && self.months[self.next] <= m {
            let month = self.months[self.next];
            self.next += 1;
            let events = self.log.read_events(month).with_context(|| format!("reading events for {month}"))?;
            let mut rest = Vec::with_capacity(events.len());
            let mut added = false;
            for e in events {
                if (e.src as usize) >= self.pop.n() || (e.dst as usize) >= self.pop.n() {
                    bail!("{month}: an event names account {} beyond accounts.tsv", e.src.max(e.dst));
                }
                match e.kind {
                    Kind::Follow => {
                        if self.keep(&e) {
                            self.follows.push((e.src as u64) << 32 | e.dst as u64);
                            added = true;
                        }
                    }
                    Kind::Like if !self.cfg.likes.enabled => self.likes_ignored += 1,
                    _ => {
                        if self.keep(&e) {
                            rest.push(e)
                        }
                    }
                }
            }
            if added {
                self.follows.par_sort_unstable();
                self.follows.dedup();
            }
            self.recent.push_back((month, rest));
        }
        Ok(())
    }

    /// The matrix for month `m`. Months must be asked for in ascending order.
    pub fn month(&mut self, m: Month) -> Result<MonthGraph> {
        self.advance_to(m)?;
        let end = m.end();
        let window = (self.cfg.time.window_days * 86_400.0) as i64;
        let start = end - window;
        while self.recent.front().is_some_and(|(mm, _)| mm.end() <= start) {
            self.recent.pop_front();
        }
        let half_life = self.cfg.time.half_life_days * 86_400.0;
        let mut decayed: Vec<(u64, f64)> = self
            .recent
            .iter()
            .flat_map(|(_, v)| v.iter())
            .filter(|e| (e.time as i64) >= start && (e.time as i64) < end)
            .map(|e| {
                ((e.src as u64) << 32 | e.dst as u64, kind_weight(self.cfg, e.kind) * (-((end - e.time as i64) as f64) / half_life).exp2())
            })
            .collect();
        let events_in_window = decayed.len();
        // The weight is part of the key so sums are taken in one fixed order.
        decayed.par_sort_unstable_by_key(|&(k, w)| (k, w.to_bits()));
        let mut pairs: Vec<(u64, f64)> = Vec::new();
        for (k, w) in decayed {
            match pairs.last_mut() {
                Some((pk, s)) if *pk == k => *s += w,
                _ => pairs.push((k, w)),
            }
        }
        let wf = self.cfg.weights.follow;
        let follows_before_end = &self.follows; // every loaded follow is dated before `end`
        let mut edges: Vec<Edge> = Vec::with_capacity(pairs.len() + follows_before_end.len());
        edges.extend(pairs.iter().map(|&(k, s)| Edge::new((k >> 32) as u32, k as u32, (1.0 + s).ln())));
        if wf > 0.0 {
            edges.extend(follows_before_end.iter().map(|&k| Edge::new((k >> 32) as u32, k as u32, wf)));
        }
        let matrix = Transposed::from_edges(self.pop.n(), edges).map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(MonthGraph { month: m, matrix, follow_edges: follows_before_end.len(), interaction_pairs: pairs.len(), events_in_window })
    }
}

pub fn options(cfg: &Config) -> Options {
    Options { restart: cfg.solve.restart, tolerance: cfg.solve.tolerance, max_iterations: cfg.solve.max_iterations }
}

pub enum Months {
    One(Month),
    All,
    Latest,
}

pub struct SolveArgs {
    pub seeds: AccountList,
    pub exclude: AccountList,
    pub months: Months,
    pub per_seed: bool,
    pub top: usize,
}

/// Where a month's vectors are kept: `trust/`, or `trust/restart-<a>/` for vectors solved with a
/// `--restart` other than the config's, so that both sets stay side by side.
pub fn trust_dir(cfg: &Config, log: &Log) -> PathBuf {
    match cfg.restart_override {
        None => log.dir.join("trust"),
        Some(a) => log.dir.join("trust").join(restart_label(a)),
    }
}

/// `restart-0.05`: the folder and label suffix for a `--restart` override.
pub fn restart_label(a: f64) -> String {
    format!("restart-{a}")
}

/// What a month's trust vector depends on besides the month itself: the config file, the log
/// (its three append-only tables grow with every committed repo, so their lengths change
/// whenever the log does), the seeds, the exclusions and a `--restart` override. The show's
/// ledger is not part of it: dampening featured authors happens after the solve. Written next to each `.bin` as
/// `<month>.key`; a `.bin` whose key differs is stale.
pub fn freshness_key(cfg: &Config, log: &Log, pop: &Population) -> String {
    let mut bytes: Vec<u8> = vec![];
    bytes.extend_from_slice(&cfg.hash.to_le_bytes());
    for f in ["accounts.tsv", "subjects.tsv", "repos.tsv"] {
        let len = std::fs::metadata(log.dir.join(f)).map(|m| m.len()).unwrap_or(0);
        bytes.extend_from_slice(&len.to_le_bytes());
    }
    bytes.extend_from_slice(&(pop.n() as u64).to_le_bytes());
    let mut seeds: Vec<&str> = pop.seeds.iter().map(|&s| pop.dids[s as usize].as_str()).collect();
    seeds.sort_unstable();
    for s in seeds {
        bytes.extend_from_slice(s.as_bytes());
        bytes.push(0);
    }
    bytes.push(1);
    for (i, x) in pop.excluded.iter().enumerate() {
        if *x {
            bytes.extend_from_slice(&(i as u64).to_le_bytes());
        }
    }
    // Only an override is added, so the default vectors' keys are what they were.
    if let Some(a) = cfg.restart_override {
        bytes.extend_from_slice(b"restart");
        bytes.extend_from_slice(&a.to_le_bytes());
    }
    format!("{:016x}", crate::config::fnv1a(&bytes))
}

pub fn write_key(cfg: &Config, log: &Log, m: Month, key: &str) -> Result<()> {
    let p = trust_dir(cfg, log).join(format!("{m}.key"));
    std::fs::write(&p, format!("{key}\n")).with_context(|| format!("writing {}", p.display()))
}

/// The stored vector for `m`, if its key matches and its length fits the population.
pub fn fresh_vector(cfg: &Config, log: &Log, m: Month, key: &str, n: usize) -> Option<Vec<f64>> {
    let dir = trust_dir(cfg, log);
    let k = std::fs::read_to_string(dir.join(format!("{m}.key"))).ok()?;
    if k.trim() != key {
        return None;
    }
    read_bin(&dir.join(format!("{m}.bin"))).filter(|t| t.len() == n)
}

pub fn write_bin(path: &PathBuf, t: &[f64]) -> Result<()> {
    let mut bytes = Vec::with_capacity(t.len() * 8);
    for x in t {
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    std::fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))
}

pub fn read_bin(path: &PathBuf) -> Option<Vec<f64>> {
    let b = std::fs::read(path).ok()?;
    if b.len() % 8 != 0 {
        return None;
    }
    Some(b.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect())
}

/// The highest-trust accounts that are not excluded, best first.
pub fn ranked(pop: &Population, t: &[f64], top: usize, filter: impl Fn(usize) -> bool + Sync) -> Vec<usize> {
    let mut ids: Vec<usize> = (0..pop.n()).into_par_iter().filter(|&i| !pop.excluded[i] && t[i] > 0.0 && filter(i)).collect();
    ids.par_sort_unstable_by(|&a, &b| t[b].total_cmp(&t[a]).then(pop.dids[a].cmp(&pop.dids[b])));
    ids.truncate(top);
    ids
}

pub fn write_top(path: &PathBuf, log: &Log, pop: &Population, t: &[f64], top: usize) -> Result<()> {
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    writeln!(out, "rank\tdid\thandle\ttrust\tfetched\tseed")?;
    for (r, i) in ranked(pop, t, top, |_| true).into_iter().enumerate() {
        let handle = log.repos.get(&pop.dids[i]).map(|x| x.handle.as_str()).filter(|h| !h.is_empty()).unwrap_or("-");
        let seed = pop.seeds.contains(&(i as u32));
        writeln!(
            out,
            "{}\t{}\t{handle}\t{:.6e}\t{}\t{}",
            r + 1,
            pop.dids[i],
            t[i],
            if pop.fetched[i] { "yes" } else { "no" },
            if seed { "yes" } else { "-" }
        )?;
    }
    Ok(())
}

fn write_per_seed(path: &PathBuf, pop: &Population, t: &[f64], parts: &[f64], top: usize) -> Result<()> {
    let k = pop.seeds.len();
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    write!(out, "did\ttrust")?;
    for &s in &pop.seeds {
        write!(out, "\t{}", pop.dids[s as usize])?;
    }
    writeln!(out)?;
    for i in ranked(pop, t, top, |_| true) {
        write!(out, "{}\t{:.6e}", pop.dids[i], t[i])?;
        let row = &parts[i * k..(i + 1) * k];
        let total: f64 = row.iter().sum();
        for x in row {
            write!(out, "\t{:.4}", if total > 0.0 { x / total } else { 0.0 })?;
        }
        writeln!(out)?;
    }
    Ok(())
}

/// Solve the chosen months, write their outputs, and print a line per month.
pub fn run(cfg: &Config, log: &Log, args: &SolveArgs) -> Result<()> {
    let pop = Population::new(log, &args.seeds, &args.exclude)?;
    for n in &pop.notes {
        eprintln!("solve: {n}");
    }
    let mut graphs = MonthlyGraphs::new(cfg, log, &pop)?;
    let log_months = graphs.log_months().to_vec();
    let (Some(&first), Some(&last)) = (log_months.first(), log_months.last()) else {
        bail!("{}: the log has no events", log.dir.display())
    };
    let targets: Vec<Month> = match args.months {
        Months::One(m) => vec![m],
        Months::Latest => vec![last],
        Months::All => {
            // From the first month with an interaction: undatable follows sit in 1970-01.
            let mut m = first;
            for &lm in &log_months {
                if log.read_events(lm)?.iter().any(|e| e.kind != Kind::Follow) {
                    m = lm;
                    break;
                }
            }
            let mut v = vec![];
            while m <= last {
                v.push(m);
                m = m.next();
            }
            v
        }
    };
    let dir = trust_dir(cfg, log);
    std::fs::create_dir_all(&dir)?;
    let opts = options(cfg);
    let p = pre_trust_checked(&pop)?;
    let mut warm: Option<Vec<f64>> = match args.months {
        Months::All => None,
        _ => read_bin(&dir.join(format!("{}.bin", targets[0].prev()))).filter(|w| w.len() <= pop.n() && w.iter().sum::<f64>() > 0.0).map(
            |mut w| {
                w.resize(pop.n(), 0.0);
                w
            },
        ),
    };
    let mut warm_multi: Option<Vec<f64>> = None;
    let key = freshness_key(cfg, log, &pop);
    for m in targets {
        let started = Instant::now();
        let g = graphs.month(m)?;
        let s = solve(&g.matrix, &p, &opts, warm.as_deref()).map_err(|e| anyhow::anyhow!("{e}"))?;
        let unfetched = pop.unfetched_share(&s.t);
        write_bin(&dir.join(format!("{m}.bin")), &s.t)?;
        write_top(&dir.join(format!("{m}.tsv")), log, &pop, &s.t, args.top)?;
        write_key(cfg, log, m, &key)?;
        let mut extra = String::new();
        if args.per_seed {
            let k = pop.seeds.len();
            let mut ps = vec![0.0; pop.n() * k];
            for (c, &seed) in pop.seeds.iter().enumerate() {
                ps[seed as usize * k + c] = 1.0;
            }
            let multi: MultiSolution = solve_multi(&g.matrix, &ps, k, &opts, warm_multi.as_deref()).map_err(|e| anyhow::anyhow!("{e}"))?;
            let parts = per_seed(&g.matrix, &multi, opts.restart);
            write_per_seed(&dir.join(format!("{m}.per-seed.tsv")), &pop, &s.t, &parts, args.top)?;
            extra = format!(", per seed {} iterations", multi.iterations);
            warm_multi = Some(multi.t);
        }
        println!(
            "{m}: {} accounts, {} edges ({} follows, {} interaction pairs from {} events), {} iterations{} (residual {:.1e}){extra}, unfetched share {:.1}%, {:.2}s",
            pop.n(),
            g.matrix.nnz(),
            g.follow_edges,
            g.interaction_pairs,
            g.events_in_window,
            s.iterations,
            if s.converged { "" } else { ", NOT converged" },
            s.residual,
            100.0 * unfetched,
            started.elapsed().as_secs_f64()
        );
        warm = Some(s.t);
    }
    if graphs.likes_ignored > 0 {
        eprintln!("solve: {} like events in the log were ignored (likes.enabled is false)", graphs.likes_ignored);
    }
    println!("-> {}", dir.display());
    Ok(())
}

pub fn pre_trust_checked(pop: &Population) -> Result<Vec<f64>> {
    let p = pop.pre_trust();
    if p.iter().sum::<f64>() <= 0.0 {
        bail!("no seeds");
    }
    Ok(p)
}

pub struct FrontierArgs {
    pub seeds: AccountList,
    pub exclude: AccountList,
    pub month: Option<Month>,
    pub top: usize,
    /// The time to judge `unreachable` rows by: one recorded less than
    /// `fetch.retryUnreachableAfterHours` before it is not offered.
    pub now: i64,
    /// Never offered (the crawl passes the repos found unreachable during it).
    pub skip: BTreeSet<String>,
    /// How many of the month's top accounts to return for the stability check.
    pub stable_top: usize,
}

pub struct FrontierOut {
    /// The highest-trust accounts that can still be fetched, best first.
    pub dids: Vec<String>,
    pub share: f64,
    pub month: Month,
    /// The month's top `stable_top` accounts, fetched or not, best first.
    pub top: Vec<String>,
}

/// The highest-trust accounts whose repos are not in the log yet, and the month's top list.
pub fn frontier(cfg: &Config, log: &Log, args: &FrontierArgs) -> Result<FrontierOut> {
    let pop = Population::new(log, &args.seeds, &args.exclude)?;
    for n in &pop.notes {
        eprintln!("frontier: {n}");
    }
    let mut graphs = MonthlyGraphs::new(cfg, log, &pop)?;
    let Some(&last) = graphs.log_months().last() else { bail!("{}: the log has no events", log.dir.display()) };
    let m = args.month.unwrap_or(last);
    let g = graphs.month(m)?;
    let s = solve(&g.matrix, &pre_trust_checked(&pop)?, &options(cfg), None).map_err(|e| anyhow::anyhow!("{e}"))?;
    let share = pop.unfetched_share(&s.t);
    let retry = cfg.fetch.retry_unreachable_secs();
    let offer = |i: usize| {
        let d = &pop.dids[i];
        pop.fetchable[i] && !args.skip.contains(d) && !log.repos.get(d).is_some_and(|r| r.waiting(args.now, retry))
    };
    let ids = ranked(&pop, &s.t, args.top, offer);
    let top = ranked(&pop, &s.t, args.stable_top, |_| true).into_iter().map(|i| pop.dids[i].clone()).collect();
    Ok(FrontierOut { dids: ids.into_iter().map(|i| pop.dids[i].clone()).collect(), share, month: m, top })
}

/// How much one round's top list agrees with the previous round's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stability {
    /// Accounts in both lists.
    pub common: usize,
    /// `common` over the longer list's length (the configured N once the log is big enough).
    pub overlap: f64,
    /// Spearman's rho between the two orders of the accounts in both, each re-ranked 1..k
    /// among them; 1 when k is 1, and NaN when k is 0.
    pub spearman: f64,
}

impl Stability {
    pub fn holds(&self, min_overlap: f64, min_spearman: f64) -> bool {
        self.common > 0 && self.overlap >= min_overlap && self.spearman >= min_spearman
    }
}

/// Compare two top lists (best first), each cut to `n`.
pub fn stability(prev: &[String], cur: &[String], n: usize) -> Stability {
    let (prev, cur) = (&prev[..prev.len().min(n)], &cur[..cur.len().min(n)]);
    let pos: std::collections::HashMap<&str, usize> = prev.iter().enumerate().map(|(i, d)| (d.as_str(), i)).collect();
    // The common accounts in the current order, with their previous positions.
    let in_prev: Vec<usize> = cur.iter().filter_map(|d| pos.get(d.as_str()).copied()).collect();
    let k = in_prev.len();
    let longest = prev.len().max(cur.len());
    let overlap = if longest == 0 { 0.0 } else { k as f64 / longest as f64 };
    let spearman = match k {
        0 => f64::NAN,
        1 => 1.0,
        _ => {
            // Re-rank the previous positions 1..k; the current ranks are 1..k in order.
            let mut order: Vec<usize> = (0..k).collect();
            order.sort_by_key(|&i| in_prev[i]);
            let mut prev_rank = vec![0usize; k];
            for (r, &i) in order.iter().enumerate() {
                prev_rank[i] = r;
            }
            let d2: f64 = (0..k).map(|i| (i as f64 - prev_rank[i] as f64).powi(2)).sum();
            let k = k as f64;
            1.0 - 6.0 * d2 / (k * (k * k - 1.0))
        }
    };
    Stability { common: k, overlap, spearman }
}

/// The last crawl round's top list, kept in `<dir>/crawl-top.tsv` so the next round, or a
/// resumed crawl, can compare against it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TopList {
    pub month: String,
    pub round: usize,
    /// Stable rounds running when it was written.
    pub stable: usize,
    pub dids: Vec<String>,
}

/// `<dir>/crawl-top.tsv`, or beside the vectors under `trust/restart-<a>/` for a `--restart`
/// override, so a crawl at another restart is not compared with the default's rounds.
pub fn top_list_path(cfg: &Config, log: &Log) -> PathBuf {
    match cfg.restart_override {
        None => log.dir.join("crawl-top.tsv"),
        Some(_) => trust_dir(cfg, log).join("crawl-top.tsv"),
    }
}

impl TopList {
    pub fn read(cfg: &Config, log: &Log) -> Option<TopList> {
        let text = std::fs::read_to_string(top_list_path(cfg, log)).ok()?;
        let mut t = TopList::default();
        for line in text.lines() {
            if let Some(meta) = line.strip_prefix("# ") {
                for kv in meta.split_whitespace() {
                    match kv.split_once('=') {
                        Some(("month", v)) => t.month = v.to_string(),
                        Some(("round", v)) => t.round = v.parse().unwrap_or(0),
                        Some(("stable", v)) => t.stable = v.parse().unwrap_or(0),
                        _ => {}
                    }
                }
            } else if let Some(did) = line.split('\t').nth(1).filter(|d| d.starts_with("did:")) {
                t.dids.push(did.to_string());
            }
        }
        Some(t)
    }

    pub fn write(&self, cfg: &Config, log: &Log) -> Result<()> {
        let mut text = format!("# month={} round={} stable={}\nrank\tdid\n", self.month, self.round, self.stable);
        for (i, d) in self.dids.iter().enumerate() {
            text.push_str(&format!("{}\t{d}\n", i + 1));
        }
        let p = top_list_path(cfg, log);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).with_context(|| format!("creating {}", d.display()))?;
        }
        let tmp = p.with_extension("tsv.tmp");
        std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, &p).with_context(|| format!("writing {}", p.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn stability_of_two_top_lists() {
        let a = l(&["a", "b", "c", "d"]);
        let s = stability(&a, &a, 10);
        assert_eq!((s.common, s.overlap, s.spearman), (4, 1.0, 1.0));
        // Reversed: rho is -1.
        let r = l(&["d", "c", "b", "a"]);
        assert_eq!(stability(&a, &r, 10).spearman, -1.0);
        // One swapped pair of four: d² = 2, rho = 1 - 12/60 = 0.8.
        let sw = l(&["a", "c", "b", "d"]);
        assert!((stability(&a, &sw, 10).spearman - 0.8).abs() < 1e-12);
        // One replaced: 3 of 4 in common, ranked alike on the overlap.
        let rep = l(&["a", "b", "x", "d"]);
        let s = stability(&a, &rep, 10);
        assert_eq!((s.common, s.overlap, s.spearman), (3, 0.75, 1.0));
        assert!(!s.holds(0.95, 0.98) && s.holds(0.75, 0.98));
        // Cut to n before comparing.
        let s = stability(&l(&["a", "b", "x"]), &l(&["a", "b", "y"]), 2);
        assert_eq!((s.common, s.overlap), (2, 1.0));
        let s = stability(&[], &a, 10);
        assert!(s.spearman.is_nan() && !s.holds(0.0, -1.0));
    }
}
