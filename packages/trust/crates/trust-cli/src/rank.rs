//! `trust rank`: posts scored by the trust of the accounts that acted on them.
//!
//! For a window, a post's score is the sum, over the distinct accounts that replied to,
//! quoted, reposted or liked it inside the window, of `trust_M[account] × weight(kind)`,
//! where M is the month of the action and the weights are `weights.*` from the config. Each
//! account counts once per post, at its strongest action (the largest such product); the
//! post's own author (the DID in its at-uri) never counts. No decay inside the window.
//!
//! Threads: a post's thread root is known when the log holds the post itself (a fetched
//! account's own reply names its root) or a reply to it (its parent sits in the same thread).
//! A thread's score sums its posts' actors, each actor counted once per thread at its strongest
//! action. A post whose root is unknown is its own thread.
//!
//! Exclusions: an excluded account is never an actor, its posts never appear, and a post in a
//! thread whose root it wrote is dropped too (the scraper leaves such a story out whole).
//!
//! The show's own account (config `show`) is treated the same way here, and counted apart: its
//! posts and every post in a thread rooted on one are left out, and it never counts as an
//! actor. The digest sets posts about the show aside for the reviewers; this is the trust
//! side's match. Trust itself is unchanged: the show is not a seed, its follows are.

use crate::config::Config;
use crate::ids::AccountList;
use crate::log::{Kind, Log};
use crate::solve::{self, MonthlyGraphs, Population};
use crate::time::{Month, iso};
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Window {
    Month(Month),
    /// Unix seconds, start inclusive, end exclusive.
    Range {
        since: i64,
        until: i64,
    },
    AllMonths,
}

pub struct RankArgs {
    pub seeds: AccountList,
    pub exclude: AccountList,
    pub window: Window,
    pub top: usize,
    pub per_month: usize,
    pub accounts: usize,
    /// At most this many threads by one root author in `threads.tsv`; 0 is no cap.
    pub max_per_author: usize,
    /// The show's own account(s): DIDs, and handles matched against fetched repos.
    pub show: AccountList,
    /// did -> followers, from `--followers`.
    pub followers: Option<BTreeMap<String, u64>>,
    pub label: Option<String>,
}

/// The kinds that act on a post, in column order.
pub const ACTIONS: [Kind; 4] = [Kind::Reply, Kind::Quote, Kind::Repost, Kind::Like];

fn bit(k: Kind) -> u8 {
    match k {
        Kind::Reply => 1,
        Kind::Quote => 2,
        Kind::Repost => 4,
        Kind::Like => 8,
        _ => 0,
    }
}

fn weight(cfg: &Config, k: Kind) -> f64 {
    let w = &cfg.weights;
    match k {
        Kind::Reply => w.reply,
        Kind::Quote => w.quote,
        Kind::Repost => w.repost,
        Kind::Like => w.like,
        _ => 0.0,
    }
}

/// The DID in an at-uri.
pub fn author_of(uri: &str) -> Option<&str> {
    uri.strip_prefix("at://")?.split('/').next().filter(|d| !d.is_empty())
}

#[derive(Clone, Debug)]
pub struct PostRow {
    pub uri: String,
    pub author: String,
    pub score: f64,
    /// The month of the post's first counted action in the window (with `--all-months`, the
    /// month it was ranked in).
    pub month: Month,
    pub actors: usize,
    /// Distinct actors who replied, quoted, reposted, liked (one account can be in several).
    pub kinds: [usize; 4],
    pub thread: Option<String>,
    pub text_known: bool,
}

#[derive(Clone, Debug)]
pub struct ThreadRow {
    /// The root's at-uri, or the lone post's when the root is unknown.
    pub root: String,
    pub root_known: bool,
    pub author: String,
    pub score: f64,
    pub month: Month,
    pub posts: usize,
    pub actors: usize,
}

/// What the log knows about posts: thread roots and which posts' text it holds.
#[derive(Default)]
pub struct PostIndex {
    pub root_of: HashMap<String, String>,
    pub known: HashSet<String>,
}

#[derive(Deserialize)]
struct PostLine {
    uri: String,
    #[serde(default)]
    reply: Option<ReplyRef>,
}

#[derive(Deserialize)]
struct ReplyRef {
    root: Option<String>,
    parent: Option<String>,
}

pub fn index_posts(log: &Log) -> Result<PostIndex> {
    let mut idx = PostIndex::default();
    let dir = log.dir.join("posts");
    let mut files: Vec<PathBuf> = match std::fs::read_dir(&dir) {
        Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.to_string_lossy().ends_with(".jsonl.zst")).collect(),
        Err(_) => vec![],
    };
    files.sort();
    for f in files {
        let mut text = String::new();
        zstd::stream::read::Decoder::new(std::fs::File::open(&f)?)?
            .read_to_string(&mut text)
            .with_context(|| format!("decompressing {}", f.display()))?;
        for line in text.lines().filter(|l| !l.is_empty()) {
            let Ok(p) = serde_json::from_str::<PostLine>(line) else { continue };
            if let Some(ReplyRef { root: Some(root), parent }) = p.reply {
                if let Some(parent) = parent {
                    idx.root_of.entry(parent).or_insert_with(|| root.clone());
                }
                idx.root_of.entry(root.clone()).or_insert_with(|| root.clone());
                idx.root_of.insert(p.uri.clone(), root);
            }
            idx.known.insert(p.uri);
        }
    }
    Ok(idx)
}

#[derive(Default, Debug, Clone)]
pub struct Counts {
    pub actions: u64,
    pub counted: u64,
    pub self_actions: u64,
    pub excluded_actor: u64,
    pub excluded_author: u64,
    pub excluded_thread: u64,
    pub likes_ignored: u64,
    pub show_actor: u64,
    pub show_author: u64,
    pub show_thread: u64,
    /// Distinct posts left out because the show wrote them or their thread's root.
    pub show_posts: u64,
}

/// What may be scored on a subject, decided once per subject.
#[derive(Clone, Copy, PartialEq)]
enum Subject {
    Ok,
    ExcludedAuthor,
    ExcludedThread,
    ShowAuthor,
    ShowThread,
}

/// The show's own account(s), by DID: the DIDs given, and any fetched repo whose DID document
/// named one of the handles.
pub fn show_dids(log: &Log, show: &AccountList) -> HashSet<String> {
    let mut s: HashSet<String> = show.dids.iter().cloned().collect();
    for r in log.repos.values() {
        if !r.handle.is_empty() && show.handles.contains(&r.handle.to_lowercase()) {
            s.insert(r.did.clone());
        }
    }
    s
}

/// One counted action: (subject, actor, contribution, kind bit, time).
type Act = (u32, u32, f64, u8, u32);

/// Score every post acted on in [since, until).
#[allow(clippy::too_many_arguments)]
pub fn score_window(
    cfg: &Config,
    log: &Log,
    pop: &Population,
    trust: &BTreeMap<Month, Vec<f64>>,
    idx: &PostIndex,
    show: &HashSet<String>,
    since: i64,
    until: i64,
    counts: &mut Counts,
) -> Result<(Vec<PostRow>, Vec<ThreadRow>)> {
    let mut acts: Vec<Act> = vec![];
    // Author and thread decisions per subject, so each is made once.
    let mut subject_ok: HashMap<u32, Subject> = HashMap::new();
    let mut m = Month::of(since);
    while m.start() < until {
        let t = trust.get(&m).with_context(|| format!("no trust vector for {m}"))?;
        for e in log.read_events(m)? {
            if !ACTIONS.contains(&e.kind) || e.subject == 0 {
                continue;
            }
            let time = e.time as i64;
            if time < since || time >= until {
                continue;
            }
            counts.actions += 1;
            if e.kind == Kind::Like && !cfg.likes.enabled {
                counts.likes_ignored += 1;
                continue;
            }
            if (e.src as usize) >= pop.n() {
                bail!("{m}: an event names account {} beyond accounts.tsv", e.src);
            }
            let uri = log.subjects.name(e.subject).with_context(|| format!("subject {} is not in subjects.tsv", e.subject))?;
            let Some(author) = author_of(uri) else { continue };
            if author == pop.dids[e.src as usize] {
                counts.self_actions += 1;
                continue;
            }
            if pop.excluded[e.src as usize] {
                counts.excluded_actor += 1;
                continue;
            }
            let mut first = false;
            let verdict = *subject_ok.entry(e.subject).or_insert_with(|| {
                first = true;
                let root_author = idx.root_of.get(uri).and_then(|r| author_of(r)).filter(|ra| *ra != author);
                if pop.is_excluded_did(log, author) {
                    Subject::ExcludedAuthor
                } else if root_author.is_some_and(|ra| pop.is_excluded_did(log, ra)) {
                    Subject::ExcludedThread
                } else if show.contains(author) {
                    Subject::ShowAuthor
                } else if root_author.is_some_and(|ra| show.contains(ra)) {
                    Subject::ShowThread
                } else {
                    Subject::Ok
                }
            });
            match verdict {
                Subject::Ok => {}
                Subject::ExcludedAuthor => counts.excluded_author += 1,
                Subject::ExcludedThread => counts.excluded_thread += 1,
                Subject::ShowAuthor => counts.show_author += 1,
                Subject::ShowThread => counts.show_thread += 1,
            }
            if first && matches!(verdict, Subject::ShowAuthor | Subject::ShowThread) {
                counts.show_posts += 1;
            }
            if verdict != Subject::Ok {
                continue;
            }
            if show.contains(pop.dids[e.src as usize].as_str()) {
                counts.show_actor += 1;
                continue;
            }
            counts.counted += 1;
            acts.push((e.subject, e.src, t[e.src as usize] * weight(cfg, e.kind), bit(e.kind), e.time));
        }
        m = m.next();
    }
    // A fixed order, so every sum below is taken the same way on every run.
    acts.par_sort_unstable_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(b.2.total_cmp(&a.2)).then(a.3.cmp(&b.3)).then(a.4.cmp(&b.4)));

    // Per (post, actor): the strongest contribution, every kind used, the first time.
    struct PerActor {
        src: u32,
        best: f64,
        mask: u8,
        first: u32,
    }
    let mut posts: Vec<(u32, Vec<PerActor>)> = vec![];
    for (subject, src, c, b, time) in acts {
        if posts.last().is_none_or(|(s, _)| *s != subject) {
            posts.push((subject, vec![]));
        }
        let actors = &mut posts.last_mut().unwrap().1;
        match actors.last_mut() {
            Some(a) if a.src == src => {
                if c > a.best {
                    a.best = c;
                }
                a.mask |= b;
                a.first = a.first.min(time);
            }
            _ => actors.push(PerActor { src, best: c, mask: b, first: time }),
        }
    }

    let mut rows = Vec::with_capacity(posts.len());
    let mut thread_ids: HashMap<String, usize> = HashMap::new();
    let mut threads: Vec<(String, bool, Month, usize)> = vec![]; // root, known, first month, posts
    let mut thread_acts: Vec<(usize, u32, f64)> = vec![];
    for (subject, actors) in &posts {
        let uri = log.subjects.name(*subject).unwrap().to_string();
        let author = author_of(&uri).unwrap().to_string();
        let score: f64 = actors.iter().map(|a| a.best).sum();
        let first = actors.iter().map(|a| a.first).min().unwrap();
        let month = Month::of(first as i64);
        let mut kinds = [0usize; 4];
        for a in actors {
            for (i, k) in ACTIONS.iter().enumerate() {
                if a.mask & bit(*k) != 0 {
                    kinds[i] += 1;
                }
            }
        }
        let root = idx.root_of.get(&uri).cloned();
        let key = root.clone().unwrap_or_else(|| uri.clone());
        let tid = *thread_ids.entry(key.clone()).or_insert_with(|| {
            threads.push((key.clone(), root.is_some(), month, 0));
            threads.len() - 1
        });
        let th = &mut threads[tid];
        th.3 += 1;
        if month < th.2 {
            th.2 = month;
        }
        thread_acts.extend(actors.iter().map(|a| (tid, a.src, a.best)));
        rows.push(PostRow { text_known: idx.known.contains(&uri), uri, author, score, month, actors: actors.len(), kinds, thread: root });
    }

    thread_acts.par_sort_unstable_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(b.2.total_cmp(&a.2)));
    let mut tscore = vec![0.0f64; threads.len()];
    let mut tactors = vec![0usize; threads.len()];
    let mut i = 0;
    while i < thread_acts.len() {
        // Sorted best first within (thread, actor): the first is the strongest.
        let (tid, src, best) = thread_acts[i];
        tscore[tid] += best;
        tactors[tid] += 1;
        while i < thread_acts.len() && thread_acts[i].0 == tid && thread_acts[i].1 == src {
            i += 1;
        }
    }
    let mut trows: Vec<ThreadRow> = threads
        .into_iter()
        .enumerate()
        .map(|(i, (root, known, month, n))| ThreadRow {
            author: author_of(&root).unwrap_or("-").to_string(),
            root,
            root_known: known,
            score: tscore[i],
            month,
            posts: n,
            actors: tactors[i],
        })
        .collect();
    rows.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.uri.cmp(&b.uri)));
    trows.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.root.cmp(&b.root)));
    Ok((rows, trows))
}

/// Keep at most `cap` threads per root author, best first (the list is already ranked); 0 keeps
/// everything. Returns how many were skipped.
pub fn cap_per_author(threads: &mut Vec<ThreadRow>, cap: usize) -> usize {
    if cap == 0 {
        return 0;
    }
    let before = threads.len();
    let mut held: HashMap<String, usize> = HashMap::new();
    threads.retain(|t| {
        let n = held.entry(t.author.clone()).or_default();
        *n += 1;
        *n <= cap
    });
    before - threads.len()
}

/// Trust vectors by month, and per month whether it was solved in this run (else reused).
pub type MonthlyTrust = (BTreeMap<Month, Vec<f64>>, Vec<(Month, bool)>);

/// Trust vectors for `months` (ascending): reused when fresh, solved and written otherwise.
pub fn trust_for(cfg: &Config, log: &Log, pop: &Population, months: &[Month]) -> Result<MonthlyTrust> {
    let key = solve::freshness_key(cfg, log, pop);
    let dir = solve::trust_dir(log);
    std::fs::create_dir_all(&dir)?;
    let mut graphs = MonthlyGraphs::new(cfg, log, pop)?;
    let p = solve::pre_trust_checked(pop)?;
    let opts = solve::options(cfg);
    let mut out = BTreeMap::new();
    let mut how = vec![];
    let mut warm: Option<Vec<f64>> = None;
    for &m in months {
        if let Some(t) = solve::fresh_vector(log, m, &key, pop.n()) {
            warm = Some(t.clone());
            out.insert(m, t);
            how.push((m, false));
            continue;
        }
        let g = graphs.month(m)?;
        let s = eigentrust::solve(&g.matrix, &p, &opts, warm.as_deref()).map_err(|e| anyhow::anyhow!("{e}"))?;
        if !s.converged {
            eprintln!("rank: {m} did NOT converge in {} iterations (residual {:.1e})", s.iterations, s.residual);
        }
        solve::write_bin(&dir.join(format!("{m}.bin")), &s.t)?;
        solve::write_top(&dir.join(format!("{m}.tsv")), log, pop, &s.t, cfg.solve.top)?;
        solve::write_key(log, m, &key)?;
        warm = Some(s.t.clone());
        out.insert(m, s.t);
        how.push((m, true));
    }
    Ok((out, how))
}

/// `2026-11-13T0000Z`, the scraper's compact form.
fn compact(t: i64) -> String {
    let s = iso(t);
    format!("{}{}Z", &s[..13], &s[14..16])
}

pub fn default_label(w: &Window) -> String {
    match w {
        Window::Month(m) => m.to_string(),
        Window::Range { since, until } => format!("{}_{}", compact(*since), compact(*until)),
        Window::AllMonths => "all-months".into(),
    }
}

fn months_between(since: i64, until: i64) -> Vec<Month> {
    let mut v = vec![];
    let mut m = Month::of(since);
    while m.start() < until {
        v.push(m);
        m = m.next();
    }
    v
}

/// Read `--followers`: `did<TAB>followers` per line; a header or a bad line is skipped.
pub fn read_followers(path: &Path) -> Result<BTreeMap<String, u64>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let mut m = BTreeMap::new();
    for line in text.lines() {
        let mut f = line.split('\t');
        let (Some(did), Some(n)) = (f.next(), f.next()) else { continue };
        if let (true, Ok(n)) = (did.starts_with("did:"), n.trim().parse::<u64>()) {
            m.insert(did.trim().to_string(), n);
        }
    }
    Ok(m)
}

fn e(x: f64) -> String {
    format!("{x:.6e}")
}

pub struct RankOutcome {
    pub out: PathBuf,
    pub posts: usize,
    pub threads: usize,
    pub solved: Vec<Month>,
    pub reused: Vec<Month>,
}

pub fn run(cfg: &Config, log: &Log, args: &RankArgs) -> Result<RankOutcome> {
    let pop = Population::new(log, &args.seeds, &args.exclude)?;
    for n in &pop.notes {
        eprintln!("rank: {n}");
    }
    let log_months = log.months()?;
    let Some(&last) = log_months.last() else { bail!("{}: the log has no events", log.dir.display()) };
    // The first month with anything but follows (undatable follows sit in 1970-01).
    let mut first_action = None;
    for &m in &log_months {
        if log.read_events(m)?.iter().any(|e| e.kind != Kind::Follow) {
            first_action = Some(m);
            break;
        }
    }
    let first_action = first_action.unwrap_or(last);
    let (since, until) = match args.window {
        Window::Month(m) => (m.start(), m.end()),
        Window::Range { since, until } => {
            if until <= since {
                bail!("--until must be after --since");
            }
            (since, until)
        }
        Window::AllMonths => (first_action.start(), last.end()),
    };
    let months = months_between(since, until);
    let mut warnings = vec![];
    let history_from = Month::of(since - (cfg.time.window_days * 86_400.0) as i64);
    if first_action > history_from {
        warnings.push(format!(
            "the log's first action is in {first_action}, but trust for {} looks back to {history_from}: fetch with an earlier --since for a full trust window",
            months[0]
        ));
    }
    if Month::of(until - 1) > last {
        warnings.push(format!("the window runs past the log's last month ({last})"));
    }
    let (trust, how) = trust_for(cfg, log, &pop, &months)?;
    let idx = index_posts(log)?;
    let show = show_dids(log, &args.show);
    let mut counts = Counts::default();

    let (mut posts, mut threads) = match args.window {
        Window::AllMonths => {
            let (mut p, mut t) = (vec![], vec![]);
            for &m in &months {
                let (mut pm, mut tm) = score_window(cfg, log, &pop, &trust, &idx, &show, m.start(), m.end(), &mut counts)?;
                pm.truncate(args.per_month);
                tm.truncate(args.per_month);
                for r in &mut pm {
                    r.month = m;
                }
                for r in &mut tm {
                    r.month = m;
                }
                p.extend(pm);
                t.extend(tm);
            }
            p.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.month.cmp(&b.month)).then_with(|| a.uri.cmp(&b.uri)));
            t.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.month.cmp(&b.month)).then_with(|| a.root.cmp(&b.root)));
            (p, t)
        }
        _ => score_window(cfg, log, &pop, &trust, &idx, &show, since, until, &mut counts)?,
    };
    let scored_posts = posts.len();
    let scored_threads = threads.len();
    let over_cap = cap_per_author(&mut threads, args.max_per_author);
    if !matches!(args.window, Window::AllMonths) {
        posts.truncate(args.top);
        threads.truncate(args.top);
    }

    let label = args.label.clone().unwrap_or_else(|| default_label(&args.window));
    if label.is_empty() || label.contains('/') || label.starts_with('.') {
        bail!("--label: {label:?} is not a folder name");
    }
    let out = log.dir.join("rank").join(&label);
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;

    // posts.tsv, with the size-adjusted rank when follower counts were given.
    let adjusted: Vec<Option<f64>> =
        posts.iter().map(|r| args.followers.as_ref().and_then(|f| f.get(&r.author)).map(|&n| r.score / (10.0 + n as f64).ln())).collect();
    let mut adj_rank = vec![0usize; posts.len()];
    {
        let mut order: Vec<usize> = (0..posts.len()).filter(|&i| adjusted[i].is_some()).collect();
        order.sort_by(|&a, &b| {
            adjusted[b]
                .unwrap()
                .total_cmp(&adjusted[a].unwrap())
                .then(posts[a].month.cmp(&posts[b].month))
                .then_with(|| posts[a].uri.cmp(&posts[b].uri))
        });
        for (r, i) in order.into_iter().enumerate() {
            adj_rank[i] = r + 1;
        }
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(out.join("posts.tsv"))?);
    write!(f, "rank\tscore\turi\tauthor\tmonth\tactors\treplies\tquotes\treposts\tlikes\tthread_root\ttext_known")?;
    if args.followers.is_some() {
        write!(f, "\tfollowers\tadjusted\tadjusted_rank")?;
    }
    writeln!(f)?;
    for (i, r) in posts.iter().enumerate() {
        write!(
            f,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            i + 1,
            e(r.score),
            r.uri,
            r.author,
            r.month,
            r.actors,
            r.kinds[0],
            r.kinds[1],
            r.kinds[2],
            r.kinds[3],
            r.thread.as_deref().unwrap_or("-"),
            u8::from(r.text_known)
        )?;
        if let Some(fl) = &args.followers {
            match (fl.get(&r.author), adjusted[i]) {
                (Some(n), Some(a)) => write!(f, "\t{n}\t{}\t{}", e(a), adj_rank[i])?,
                _ => write!(f, "\t-\t-\t-")?,
            }
        }
        writeln!(f)?;
    }
    f.flush()?;

    let mut f = std::io::BufWriter::new(std::fs::File::create(out.join("threads.tsv"))?);
    writeln!(f, "rank\tscore\troot\tauthor\tmonth\tposts\tactors\troot_known")?;
    for (i, t) in threads.iter().enumerate() {
        writeln!(
            f,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            i + 1,
            e(t.score),
            t.root,
            t.author,
            t.month,
            t.posts,
            t.actors,
            u8::from(t.root_known)
        )?;
    }
    f.flush()?;

    // accounts.tsv: the mean of the window's monthly vectors.
    let mut mean = vec![0.0f64; pop.n()];
    for t in trust.values() {
        for (m, x) in mean.iter_mut().zip(t) {
            *m += x;
        }
    }
    for m in &mut mean {
        *m /= trust.len() as f64;
    }
    let top_accounts = solve::ranked(&pop, &mean, args.accounts, |_| true);
    let mut f = std::io::BufWriter::new(std::fs::File::create(out.join("accounts.tsv"))?);
    writeln!(f, "rank\tdid\thandle\ttrust\tfetched\tseed")?;
    for (r, &i) in top_accounts.iter().enumerate() {
        let handle = log.repos.get(&pop.dids[i]).map(|x| x.handle.as_str()).filter(|h| !h.is_empty()).unwrap_or("-");
        writeln!(
            f,
            "{}\t{}\t{handle}\t{}\t{}\t{}",
            r + 1,
            pop.dids[i],
            e(mean[i]),
            if pop.fetched[i] { "yes" } else { "no" },
            if pop.seeds.contains(&(i as u32)) { "yes" } else { "-" }
        )?;
    }
    f.flush()?;

    // hydrate.txt: the listed posts whose text the log does not hold, in rank order.
    let mut seen = HashSet::new();
    let hydrate: Vec<&str> = posts.iter().filter(|r| !r.text_known && seen.insert(r.uri.as_str())).map(|r| r.uri.as_str()).collect();
    std::fs::write(out.join("hydrate.txt"), hydrate.iter().map(|u| format!("{u}\n")).collect::<String>())?;

    let unfetched: BTreeMap<String, f64> = trust.iter().map(|(m, t)| (m.to_string(), pop.unfetched_share(t))).collect();
    let mean_unfetched = unfetched.values().sum::<f64>() / unfetched.len().max(1) as f64;
    let followers = args.followers.as_ref().map(|fl| {
        json!({
            "accounts": fl.len(),
            "postsAdjusted": adjusted.iter().filter(|a| a.is_some()).count(),
            "postsWithoutFollowers": adjusted.iter().filter(|a| a.is_none()).count(),
            "formula": "adjusted = score / ln(10 + author followers); trust is unchanged",
        })
    });
    let mut show_list: Vec<&String> = show.iter().collect();
    show_list.sort();
    let meta = json!({
        "format": "late-cluster-trust-rank/1",
        "label": label,
        "window": {
            "kind": match args.window { Window::Month(_) => "month", Window::Range { .. } => "range", Window::AllMonths => "all-months" },
            "start": iso(since),
            "end": iso(until),
            "months": months.iter().map(Month::to_string).collect::<Vec<_>>(),
        },
        "likes": cfg.likes.enabled,
        "weights": { "reply": cfg.weights.reply, "quote": cfg.weights.quote, "repost": cfg.weights.repost, "like": cfg.weights.like },
        "configHash": format!("{:016x}", cfg.hash),
        "trustKey": solve::freshness_key(cfg, log, &pop),
        "seeds": pop.seeds.iter().map(|&s| pop.dids[s as usize].clone()).collect::<Vec<_>>(),
        "accountsInLog": log.accounts.len(),
        "reposFetched": pop.fetched.iter().filter(|x| **x).count(),
        "excludedAccounts": pop.excluded.iter().filter(|x| **x).count(),
        "unfetchedShare": unfetched,
        "unfetchedShareMean": mean_unfetched,
        "limits": { "top": args.top, "perMonth": args.per_month, "accounts": args.accounts, "maxPerAuthor": args.max_per_author },
        "show": { "dids": show_list, "handles": args.show.handles },
        "counts": {
            "actionsInWindow": counts.actions,
            "actionsCounted": counts.counted,
            "selfActionsIgnored": counts.self_actions,
            "excludedActorActions": counts.excluded_actor,
            "excludedAuthorActions": counts.excluded_author,
            "excludedThreadActions": counts.excluded_thread,
            "likesIgnored": counts.likes_ignored,
            "postsScored": scored_posts,
            "postsWritten": posts.len(),
            "postsTextKnown": posts.iter().filter(|r| r.text_known).count(),
            "showActorActions": counts.show_actor,
            "showAuthorActions": counts.show_author,
            "showThreadActions": counts.show_thread,
            "showPostsLeftOut": counts.show_posts,
            "threadsScored": scored_threads,
            "threadsOverAuthorCap": over_cap,
            "threadsWritten": threads.len(),
            "accountsWritten": top_accounts.len(),
            "hydrate": hydrate.len(),
        },
        "followers": followers,
        "warnings": warnings,
    });
    std::fs::write(out.join("rank.json"), serde_json::to_string_pretty(&meta)? + "\n")?;

    for w in &warnings {
        eprintln!("rank: {w}");
    }
    let solved: Vec<Month> = how.iter().filter(|x| x.1).map(|x| x.0).collect();
    let reused: Vec<Month> = how.iter().filter(|x| !x.1).map(|x| x.0).collect();
    Ok(RankOutcome { out, posts: posts.len(), threads: threads.len(), solved, reused })
}
