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
//!
//! Outside the cluster (`--members`): the posts whose author is not a member, not a seed, not
//! the show and not excluded, scored only by the cluster's own actions on them (members and
//! seeds, each once at its strongest action, weighted by trust exactly as above), with the
//! author's follow distance from the seeds and rank in the window's trust list. Who acted is
//! never written, only how many.
//!
//! Featured authors (`rank.featured`, see `featured.rs`): the score of every post written, and
//! every thread rooted, by an account the show featured recently is multiplied by a factor that
//! recovers with each aired episode since, in both rankings, before anything is cut or capped.
//! The rows keep the undamped `rawScore` and the `featuredFactor` beside `score`. The ledger is
//! read as of `rank.featured.asOf` (`--featured-as-of`): "window", the window's end (with
//! `--all-months` each month's own end, so an episode that aired after a month dampens nobody in
//! it), or "now", the command's clock (`TRUST_NOW`), the same ledger in every month.
//!
//! `--all-months`: each month is ranked exactly as `--month M` ranks it (scored, dampened, the
//! author cap, the cut at `--per-month`; the outside ranking with its own guards), and only then
//! are the months put in one file, ranked by score, with `monthRank`, the row's place in its month.
//! `rank.json` sums the counts over the months and gives each month's own in `byMonth`.

use crate::config::{AsOfMode, Config, RankOutside};
use crate::featured::{self, Featured, FeaturedArgs};
use crate::ids::AccountList;
use crate::log::{Kind, Log};
use crate::solve::{self, MonthlyGraphs, Population};
use crate::time::{Month, iso};
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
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
    /// The cluster (`--members`: the scraper's members and seeds). When given, `outside.tsv`
    /// and `outside-threads.tsv` are written too.
    pub members: Option<AccountList>,
    /// `--no-featured`, `--featured-factor`, `--as-of-episode`.
    pub featured: FeaturedArgs,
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
    /// The score ranked by: `raw_score * featured_factor`.
    pub score: f64,
    /// The sum over actors, before dampening.
    pub raw_score: f64,
    /// The author's featured factor; 1 when none.
    pub featured_factor: f64,
    /// The month of the post's first counted action in the window (with `--all-months`, the
    /// month it was ranked in).
    pub month: Month,
    pub actors: usize,
    /// Distinct actors who replied, quoted, reposted, liked (one account can be in several).
    pub kinds: [usize; 4],
    pub thread: Option<String>,
    pub text_known: bool,
    /// With `--all-months`: the row's place in its own month (1 = the month's best); else 0.
    pub month_rank: usize,
}

#[derive(Clone, Debug)]
pub struct ThreadRow {
    /// The root's at-uri, or the lone post's when the root is unknown.
    pub root: String,
    pub root_known: bool,
    pub author: String,
    /// The score ranked by: `raw_score * featured_factor`.
    pub score: f64,
    pub raw_score: f64,
    /// The root author's featured factor; 1 when none.
    pub featured_factor: f64,
    pub month: Month,
    pub posts: usize,
    pub actors: usize,
    /// With `--members`: how many of `actors` are in the cluster (members and seeds).
    pub member_actors: Option<usize>,
    /// With `--all-months`: the row's place in its own month (1 = the month's best); else 0.
    pub month_rank: usize,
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

impl Counts {
    /// Add another window's counts (a month's, with `--all-months`).
    pub fn add(&mut self, o: &Counts) {
        self.actions += o.actions;
        self.counted += o.counted;
        self.self_actions += o.self_actions;
        self.excluded_actor += o.excluded_actor;
        self.excluded_author += o.excluded_author;
        self.excluded_thread += o.excluded_thread;
        self.likes_ignored += o.likes_ignored;
        self.show_actor += o.show_actor;
        self.show_author += o.show_author;
        self.show_thread += o.show_thread;
        self.show_posts += o.show_posts;
    }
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
pub type Act = (u32, u32, f64, u8, u32);

/// Every counted action on a post in [since, until): what `score_window` sums.
#[allow(clippy::too_many_arguments)]
pub fn collect_acts(
    cfg: &Config,
    log: &Log,
    pop: &Population,
    trust: &BTreeMap<Month, Vec<f64>>,
    idx: &PostIndex,
    show: &HashSet<String>,
    since: i64,
    until: i64,
    counts: &mut Counts,
) -> Result<Vec<Act>> {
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
    Ok(acts)
}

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
    let acts = collect_acts(cfg, log, pop, trust, idx, show, since, until, counts)?;
    Ok(aggregate(log, idx, acts, None))
}

/// Posts and threads from counted actions, each actor once per post (and per thread) at its
/// strongest action; both lists ranked by score, ties by address. Given `member` (by account id:
/// in the cluster), each thread also counts its distinct actors in the cluster.
pub fn aggregate(log: &Log, idx: &PostIndex, mut acts: Vec<Act>, member: Option<&[bool]>) -> (Vec<PostRow>, Vec<ThreadRow>) {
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
        rows.push(PostRow {
            text_known: idx.known.contains(&uri),
            uri,
            author,
            score,
            raw_score: score,
            featured_factor: 1.0,
            month,
            actors: actors.len(),
            kinds,
            thread: root,
            month_rank: 0,
        });
    }

    thread_acts.par_sort_unstable_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(b.2.total_cmp(&a.2)));
    let mut tscore = vec![0.0f64; threads.len()];
    let mut tactors = vec![0usize; threads.len()];
    let mut tmembers = vec![0usize; threads.len()];
    let mut i = 0;
    while i < thread_acts.len() {
        // Sorted best first within (thread, actor): the first is the strongest.
        let (tid, src, best) = thread_acts[i];
        tscore[tid] += best;
        tactors[tid] += 1;
        if member.is_some_and(|m| m[src as usize]) {
            tmembers[tid] += 1;
        }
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
            raw_score: tscore[i],
            featured_factor: 1.0,
            month,
            posts: n,
            actors: tactors[i],
            member_actors: member.map(|_| tmembers[i]),
            month_rank: 0,
        })
        .collect();
    rows.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.uri.cmp(&b.uri)));
    trows.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.root.cmp(&b.root)));
    (rows, trows)
}

/// Multiply each post's and thread's score by its author's featured factor and rank again, as
/// `aggregate` ranks (score, then address). Nothing changes when nobody is dampened.
pub fn dampen(posts: &mut [PostRow], threads: &mut [ThreadRow], featured: &Featured) {
    if featured.factor.is_empty() {
        return;
    }
    for r in posts.iter_mut() {
        r.featured_factor = featured.of(&r.author);
        r.score = r.raw_score * r.featured_factor;
    }
    for t in threads.iter_mut() {
        t.featured_factor = featured.of(&t.author);
        t.score = t.raw_score * t.featured_factor;
    }
    posts.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.uri.cmp(&b.uri)));
    threads.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.root.cmp(&b.root)));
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

/// The cluster for the outside ranking: `--members`, the scraper's `membership.json` (its
/// `members` and its `seeds`, both), any JSON object holding such arrays, or a text file of
/// DIDs, one per line. Entries that are not DIDs are kept as handles and ignored: the cluster is
/// matched by DID.
pub fn read_members(arg: &str) -> Result<AccountList> {
    let text = std::fs::read_to_string(arg).with_context(|| format!("--members: reading {arg}"))?;
    if !text.trim_start().starts_with('{') {
        return crate::ids::parse_list(&text).with_context(|| format!("--members: reading {arg}"));
    }
    let v: serde_json::Value = serde_json::from_str(&text).with_context(|| format!("--members: parsing {arg}"))?;
    let mut l = AccountList::default();
    let mut any = false;
    for k in ["members", "seeds"] {
        let Some(arr) = v.get(k).and_then(|x| x.as_array()) else { continue };
        any = true;
        for item in arr {
            match item {
                serde_json::Value::String(s) => l.add(s),
                serde_json::Value::Object(o) => {
                    if let Some(d) = o.get("did").and_then(|x| x.as_str()) {
                        l.add(d)
                    }
                }
                _ => {}
            }
        }
    }
    if !any {
        bail!("--members: {arg} holds no members or seeds array (give the scraper's membership.json or a file of DIDs)");
    }
    Ok(l)
}

/// Who is in the cluster, by DID and by dense id: the members given, and every seed.
pub struct Cluster {
    pub dids: HashSet<String>,
    pub in_cluster: Vec<bool>,
    /// DIDs given with `--members` (members and seeds there).
    pub given: usize,
    /// Entries in `--members` that were not DIDs.
    pub handles_ignored: usize,
}

impl Cluster {
    pub fn new(pop: &Population, members: &AccountList, seeds: &AccountList) -> Cluster {
        let mut dids: HashSet<String> = members.dids.iter().cloned().collect();
        dids.extend(seeds.dids.iter().cloned());
        dids.extend(pop.seeds.iter().map(|&s| pop.dids[s as usize].clone()));
        let in_cluster = pop.dids.iter().map(|d| dids.contains(d)).collect();
        Cluster { dids, in_cluster, given: members.dids.len(), handles_ignored: members.handles.len() }
    }
}

/// Follow hops from the seeds: breadth-first over the follow edges in the log (a seed is 0, an
/// account a seed follows is 1, ...). Only fetched accounts have outgoing follows, so `None` means
/// no known path, and a known distance can only overstate the true one. Excluded accounts are
/// neither reached nor passed through.
pub fn follow_hops(log: &Log, pop: &Population) -> Result<Vec<Option<u32>>> {
    let n = pop.n();
    let mut adj: Vec<Vec<u32>> = vec![vec![]; n];
    for m in log.months()? {
        for e in log.read_events(m)? {
            let (s, d) = (e.src as usize, e.dst as usize);
            if e.kind != Kind::Follow || s >= n || d >= n || s == d || pop.excluded[s] || pop.excluded[d] {
                continue;
            }
            adj[s].push(e.dst);
        }
    }
    let mut dist = vec![None; n];
    let mut queue = VecDeque::new();
    for &s in &pop.seeds {
        if dist[s as usize].is_none() && !pop.excluded[s as usize] {
            dist[s as usize] = Some(0u32);
            queue.push_back(s);
        }
    }
    while let Some(u) = queue.pop_front() {
        let du = dist[u as usize].unwrap();
        for &v in &adj[u as usize] {
            if dist[v as usize].is_none() {
                dist[v as usize] = Some(du + 1);
                queue.push_back(v);
            }
        }
    }
    Ok(dist)
}

/// What the outside ranking counted and left out in one window (with `--all-months`, one month;
/// `rank.json` sums them and gives each month's in `byMonth`). Counts only: never who.
#[derive(Default, Debug, Clone)]
pub struct OutsideCounts {
    /// Cluster accounts' counted actions on posts by accounts outside the cluster.
    pub actions: u64,
    pub posts_scored: usize,
    pub posts_below_floor: usize,
    pub posts_nearer: usize,
    pub posts_over_cap: usize,
    pub threads_scored: usize,
    pub threads_rooted_in_cluster: usize,
    pub threads_below_floor: usize,
    pub threads_nearer: usize,
    pub threads_over_cap: usize,
}

impl OutsideCounts {
    /// Add another window's counts (a month's, with `--all-months`).
    pub fn add(&mut self, o: &OutsideCounts) {
        self.actions += o.actions;
        self.posts_scored += o.posts_scored;
        self.posts_below_floor += o.posts_below_floor;
        self.posts_nearer += o.posts_nearer;
        self.posts_over_cap += o.posts_over_cap;
        self.threads_scored += o.threads_scored;
        self.threads_rooted_in_cluster += o.threads_rooted_in_cluster;
        self.threads_below_floor += o.threads_below_floor;
        self.threads_nearer += o.threads_nearer;
        self.threads_over_cap += o.threads_over_cap;
    }
}

/// The guards, in order: the floor of distinct cluster actors, `minHops`, one author's share,
/// `top`. The list is already ranked. Returns (below floor, nearer than minHops, over the cap).
fn guard<T>(
    rows: &mut Vec<T>,
    o: &RankOutside,
    actors: impl Fn(&T) -> usize,
    author: impl Fn(&T) -> &str,
    hops: &dyn Fn(&str) -> Option<u32>,
) -> (usize, usize, usize) {
    let before = rows.len();
    rows.retain(|r| actors(r) >= o.min_member_actors);
    let below = before - rows.len();
    let before = rows.len();
    if o.min_hops > 0 {
        rows.retain(|r| hops(author(r)).is_none_or(|h| h >= o.min_hops));
    }
    let nearer = before - rows.len();
    let before = rows.len();
    if o.max_per_author > 0 {
        let mut held: HashMap<String, usize> = HashMap::new();
        rows.retain(|r| {
            let n = held.entry(author(r).to_string()).or_default();
            *n += 1;
            *n <= o.max_per_author
        });
    }
    let over = before - rows.len();
    rows.truncate(o.top);
    (below, nearer, over)
}

/// The outside ranking for one window: posts by accounts outside the cluster, scored by the
/// cluster's actions alone, and the threads rooted on such posts.
#[allow(clippy::too_many_arguments)]
pub fn outside_window(
    log: &Log,
    idx: &PostIndex,
    acts: &[Act],
    cluster: &Cluster,
    hops: &dyn Fn(&str) -> Option<u32>,
    o: &RankOutside,
    featured: &Featured,
    counts: &mut OutsideCounts,
) -> (Vec<PostRow>, Vec<ThreadRow>) {
    let mut outside_author: HashMap<u32, bool> = HashMap::new();
    let kept: Vec<Act> = acts
        .iter()
        .filter(|a| {
            cluster.in_cluster[a.1 as usize]
                && *outside_author
                    .entry(a.0)
                    .or_insert_with(|| log.subjects.name(a.0).and_then(author_of).is_some_and(|d| !cluster.dids.contains(d)))
        })
        .copied()
        .collect();
    counts.actions += kept.len() as u64;
    let (mut posts, mut threads) = aggregate(log, idx, kept, None);
    dampen(&mut posts, &mut threads, featured);
    counts.posts_scored += posts.len();
    let (mut threads, rooted_in): (Vec<ThreadRow>, Vec<ThreadRow>) = threads.into_iter().partition(|t| !cluster.dids.contains(&t.author));
    counts.threads_rooted_in_cluster += rooted_in.len();
    counts.threads_scored += threads.len();
    let (b, n, c) = guard(&mut posts, o, |r| r.actors, |r| r.author.as_str(), hops);
    counts.posts_below_floor += b;
    counts.posts_nearer += n;
    counts.posts_over_cap += c;
    let (b, n, c) = guard(&mut threads, o, |t| t.actors, |t| t.author.as_str(), hops);
    counts.threads_below_floor += b;
    counts.threads_nearer += n;
    counts.threads_over_cap += c;
    (posts, threads)
}

/// Trust vectors by month, and per month whether it was solved in this run (else reused).
pub type MonthlyTrust = (BTreeMap<Month, Vec<f64>>, Vec<(Month, bool)>);

/// Trust vectors for `months` (ascending): reused when fresh, solved and written otherwise.
pub fn trust_for(cfg: &Config, log: &Log, pop: &Population, months: &[Month]) -> Result<MonthlyTrust> {
    let key = solve::freshness_key(cfg, log, pop);
    let dir = solve::trust_dir(cfg, log);
    std::fs::create_dir_all(&dir)?;
    let mut graphs = MonthlyGraphs::new(cfg, log, pop)?;
    let p = solve::pre_trust_checked(pop)?;
    let opts = solve::options(cfg);
    let mut out = BTreeMap::new();
    let mut how = vec![];
    let mut warm: Option<Vec<f64>> = None;
    for &m in months {
        if let Some(t) = solve::fresh_vector(cfg, log, m, &key, pop.n()) {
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
        solve::write_key(cfg, log, m, &key)?;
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
    /// Outside posts and threads written, with `--members`.
    pub outside: Option<(usize, usize)>,
}

/// One window ranked, as `--month` (or `--since`/`--until`) writes it: the lists after every
/// guard and the cut, and what was counted on the way.
struct Ranked {
    posts: Vec<PostRow>,
    threads: Vec<ThreadRow>,
    outside: Option<(Vec<PostRow>, Vec<ThreadRow>)>,
    counts: Counts,
    ocounts: OutsideCounts,
    posts_scored: usize,
    threads_scored: usize,
    over_cap: usize,
}

fn distinct_authors<'a>(it: impl Iterator<Item = &'a str>) -> usize {
    it.collect::<HashSet<_>>().len()
}

/// The outside ranking's counts as `rank.json` writes them.
fn outside_counts_json(oc: &OutsideCounts, posts_written: usize, threads_written: usize) -> serde_json::Value {
    json!({
        "actionsCounted": oc.actions,
        "postsScored": oc.posts_scored,
        "postsBelowFloor": oc.posts_below_floor,
        "postsNearerThanMinHops": oc.posts_nearer,
        "postsOverAuthorCap": oc.posts_over_cap,
        "postsWritten": posts_written,
        "threadsScored": oc.threads_scored,
        "threadsRootedInCluster": oc.threads_rooted_in_cluster,
        "threadsBelowFloor": oc.threads_below_floor,
        "threadsNearerThanMinHops": oc.threads_nearer,
        "threadsOverAuthorCap": oc.threads_over_cap,
        "threadsWritten": threads_written,
    })
}

pub fn run(cfg: &Config, log: &Log, args: &RankArgs) -> Result<RankOutcome> {
    let pop = Population::new(log, &args.seeds, &args.exclude)?;
    for n in &pop.notes {
        eprintln!("rank: {n}");
    }
    let log_months = log.months()?;
    let Some(&last) = log_months.last() else { bail!("{}: the log has no events", log.dir.display()) };
    // The first month with anything but follows (undatable follows sit in 1970-01), and the
    // earliest such event: where every month's trust window is cut short.
    let mut first_action = None;
    let mut earliest: Option<i64> = None;
    for &m in &log_months {
        if let Some(t) = log.read_events(m)?.iter().filter(|e| e.kind != Kind::Follow).map(|e| e.time as i64).min() {
            first_action = Some(m);
            earliest = Some(t);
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
    let all_months = matches!(args.window, Window::AllMonths);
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
    // How many days of interactions each month's trust rests on: windowDays, or fewer when the
    // log starts later than the month's trust window does.
    let window_secs = (cfg.time.window_days * 86_400.0) as i64;
    let trust_days = |m: Month| -> f64 {
        let from = m.end() - window_secs;
        let start = earliest.map_or(from, |e| e.max(from)).min(m.end());
        ((m.end() - start) as f64 / 86_400.0 * 10.0).round() / 10.0
    };
    let shortened: Vec<Month> = months.iter().copied().filter(|&m| earliest.is_some_and(|e| e > m.end() - window_secs)).collect();
    let (trust, how) = trust_for(cfg, log, &pop, &months)?;

    // The featured rule. As of the window's end ("window"), and with --all-months as of each
    // month's end, so an episode that aired later dampens nobody in an earlier month; or as of
    // the command's clock ("now"), one ledger for every month: every aired episode counts.
    let as_of_mode = featured::as_of_mode(cfg, &args.featured);
    let as_of = match as_of_mode {
        AsOfMode::Window => until,
        AsOfMode::Now => crate::time::now(),
    };
    let featured = Featured::load(cfg, &args.featured, as_of)?;
    for p in &featured.problems {
        eprintln!("rank: ledger: {p}");
    }
    let monthly_featured: BTreeMap<Month, Featured> = if all_months && as_of_mode == AsOfMode::Window {
        months.iter().map(|&m| Featured::load(cfg, &args.featured, m.end()).map(|f| (m, f))).collect::<Result<_>>()?
    } else {
        BTreeMap::new()
    };
    let idx = index_posts(log)?;
    let show = show_dids(log, &args.show);

    // The outside ranking (`--members`): who the cluster is, and each account's follow hops.
    let cluster = args.members.as_ref().map(|m| Cluster::new(&pop, m, &args.seeds));
    let hops_by_id = if cluster.is_some() { follow_hops(log, &pop)? } else { vec![] };
    let hop_of = |did: &str| -> Option<u32> { log.accounts.get(did).and_then(|id| hops_by_id.get(id as usize).copied().flatten()) };

    // One window, ranked exactly as a single run ranks it: scored, dampened, the author cap, then
    // the cut (`limit`); the outside ranking with its own guards, in the same window.
    let rank_window = |s: i64, u: i64, featured: &Featured, limit: usize| -> Result<Ranked> {
        let mut counts = Counts::default();
        let mut ocounts = OutsideCounts::default();
        let acts = collect_acts(cfg, log, &pop, &trust, &idx, &show, s, u, &mut counts)?;
        let outside = cluster.as_ref().map(|c| outside_window(log, &idx, &acts, c, &hop_of, &cfg.rank.outside, featured, &mut ocounts));
        // With the cluster known, each thread also says how many of its actors are the cluster's.
        let (mut posts, mut threads) = aggregate(log, &idx, acts, cluster.as_ref().map(|c| c.in_cluster.as_slice()));
        dampen(&mut posts, &mut threads, featured);
        let (posts_scored, threads_scored) = (posts.len(), threads.len());
        let over_cap = cap_per_author(&mut threads, args.max_per_author);
        posts.truncate(limit);
        threads.truncate(limit);
        Ok(Ranked { posts, threads, outside, counts, ocounts, posts_scored, threads_scored, over_cap })
    };

    let mut counts = Counts::default();
    let mut ocounts = OutsideCounts::default();
    let (mut scored_posts, mut scored_threads, mut over_cap) = (0usize, 0usize, 0usize);
    let mut by_month: Vec<serde_json::Value> = vec![];
    let (posts, threads, outside) = if all_months {
        // Every month is its own window, guarded and cut within the month, then the months are
        // put in one file ranked by score; `monthRank` keeps each row's place in its month.
        let by_post = |a: &PostRow, b: &PostRow| b.score.total_cmp(&a.score).then(a.month.cmp(&b.month)).then_with(|| a.uri.cmp(&b.uri));
        let by_thread =
            |a: &ThreadRow, b: &ThreadRow| b.score.total_cmp(&a.score).then(a.month.cmp(&b.month)).then_with(|| a.root.cmp(&b.root));
        let (mut p, mut t) = (vec![], vec![]);
        let mut out: Option<(Vec<PostRow>, Vec<ThreadRow>)> = cluster.as_ref().map(|_| (vec![], vec![]));
        for &m in &months {
            let mut r = rank_window(m.start(), m.end(), monthly_featured.get(&m).unwrap_or(&featured), args.per_month)?;
            let place_p = |rows: &mut Vec<PostRow>| rows.iter_mut().enumerate().for_each(|(i, x)| (x.month, x.month_rank) = (m, i + 1));
            let place_t = |rows: &mut Vec<ThreadRow>| rows.iter_mut().enumerate().for_each(|(i, x)| (x.month, x.month_rank) = (m, i + 1));
            place_p(&mut r.posts);
            place_t(&mut r.threads);
            let mut row = json!({
                "month": m.to_string(),
                "trustWindowDays": trust_days(m),
                "trustWindowShortened": shortened.contains(&m),
                "actionsInWindow": r.counts.actions,
                "actionsCounted": r.counts.counted,
                "postsScored": r.posts_scored,
                "postsWritten": r.posts.len(),
                "threadsScored": r.threads_scored,
                "threadsOverAuthorCap": r.over_cap,
                "threadsWritten": r.threads.len(),
                "threadAuthorsWritten": distinct_authors(r.threads.iter().map(|x| x.author.as_str())),
            });
            if let (Some((op, ot)), Some((mut opm, mut otm))) = (out.as_mut(), r.outside.take()) {
                place_p(&mut opm);
                place_t(&mut otm);
                row["outside"] = outside_counts_json(&r.ocounts, opm.len(), otm.len());
                row["outside"]["authorsWritten"] =
                    json!(distinct_authors(opm.iter().map(|x| x.author.as_str()).chain(otm.iter().map(|x| x.author.as_str()))));
                op.extend(opm);
                ot.extend(otm);
            }
            by_month.push(row);
            counts.add(&r.counts);
            ocounts.add(&r.ocounts);
            scored_posts += r.posts_scored;
            scored_threads += r.threads_scored;
            over_cap += r.over_cap;
            p.extend(r.posts);
            t.extend(r.threads);
        }
        p.sort_by(by_post);
        t.sort_by(by_thread);
        if let Some((op, ot)) = out.as_mut() {
            op.sort_by(by_post);
            ot.sort_by(by_thread);
        }
        (p, t, out)
    } else {
        let r = rank_window(since, until, &featured, args.top)?;
        counts = r.counts;
        ocounts = r.ocounts;
        (scored_posts, scored_threads, over_cap) = (r.posts_scored, r.threads_scored, r.over_cap);
        (r.posts, r.threads, r.outside)
    };

    let label = args.label.clone().unwrap_or_else(|| match cfg.restart_override {
        None => default_label(&args.window),
        Some(a) => format!("{}-{}", default_label(&args.window), solve::restart_label(a)),
    });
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
    write!(
        f,
        "rank\tscore\trawScore\tfeaturedFactor\turi\tauthor\tmonth\tactors\treplies\tquotes\treposts\tlikes\tthread_root\ttext_known"
    )?;
    if args.followers.is_some() {
        write!(f, "\tfollowers\tadjusted\tadjusted_rank")?;
    }
    if all_months {
        write!(f, "\tmonthRank")?;
    }
    writeln!(f)?;
    for (i, r) in posts.iter().enumerate() {
        write!(
            f,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            i + 1,
            e(r.score),
            e(r.raw_score),
            r.featured_factor,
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
        if all_months {
            write!(f, "\t{}", r.month_rank)?;
        }
        writeln!(f)?;
    }
    f.flush()?;

    let mut f = std::io::BufWriter::new(std::fs::File::create(out.join("threads.tsv"))?);
    write!(f, "rank\tscore\trawScore\tfeaturedFactor\troot\tauthor\tmonth\tposts\tactors\troot_known")?;
    if cluster.is_some() {
        write!(f, "\tmemberActors\tauthorHops")?;
    }
    if all_months {
        write!(f, "\tmonthRank")?;
    }
    writeln!(f)?;
    for (i, t) in threads.iter().enumerate() {
        write!(
            f,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            i + 1,
            e(t.score),
            e(t.raw_score),
            t.featured_factor,
            t.root,
            t.author,
            t.month,
            t.posts,
            t.actors,
            u8::from(t.root_known)
        )?;
        if cluster.is_some() {
            write!(f, "\t{}\t{}", t.member_actors.unwrap_or(0), hop_of(&t.author).map_or("-".to_string(), |h| h.to_string()))?;
        }
        if all_months {
            write!(f, "\t{}", t.month_rank)?;
        }
        writeln!(f)?;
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

    // outside.tsv and outside-threads.tsv: the outside ranking, counts only, never who acted.
    let mut outside_meta = None;
    if let (Some(c), Some((op, ot))) = (&cluster, &outside) {
        // The rank in the window's trust list: accounts.tsv's order, past its cut too. With
        // --all-months, the rank in the row's own month's list, as a --month run gives it.
        let rank_list = |t: &[f64]| -> Vec<usize> {
            let mut r = vec![0usize; pop.n()];
            for (k, i) in solve::ranked(&pop, t, pop.n(), |_| true).into_iter().enumerate() {
                r[i] = k + 1;
            }
            r
        };
        let mean_rank = if all_months { vec![] } else { rank_list(&mean) };
        let month_rank: BTreeMap<Month, Vec<usize>> = if all_months {
            let wanted: BTreeSet<Month> = op.iter().map(|r| r.month).chain(ot.iter().map(|t| t.month)).collect();
            wanted.into_iter().map(|m| (m, rank_list(&trust[&m]))).collect()
        } else {
            BTreeMap::new()
        };
        let rank_of = |did: &str, m: Month| -> String {
            let list = month_rank.get(&m).unwrap_or(&mean_rank);
            log.accounts
                .get(did)
                .map(|id| list.get(id as usize).copied().unwrap_or(0))
                .filter(|&r| r > 0)
                .map_or("-".into(), |r| r.to_string())
        };
        let hops_s = |did: &str| hop_of(did).map_or("-".to_string(), |h| h.to_string());
        let month_col = if all_months { "\tmonthRank" } else { "" };
        let mut f = std::io::BufWriter::new(std::fs::File::create(out.join("outside.tsv"))?);
        writeln!(
            f,
            "rank\tscore\trawScore\tfeaturedFactor\turi\tauthor\tmonth\tmemberActors\treplies\tquotes\treposts\tlikes\tthread_root\tauthorHops\tauthorTrustRank\ttext_known{month_col}"
        )?;
        for (i, r) in op.iter().enumerate() {
            write!(
                f,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                i + 1,
                e(r.score),
                e(r.raw_score),
                r.featured_factor,
                r.uri,
                r.author,
                r.month,
                r.actors,
                r.kinds[0],
                r.kinds[1],
                r.kinds[2],
                r.kinds[3],
                r.thread.as_deref().unwrap_or("-"),
                hops_s(&r.author),
                rank_of(&r.author, r.month),
                u8::from(r.text_known)
            )?;
            if all_months {
                write!(f, "\t{}", r.month_rank)?;
            }
            writeln!(f)?;
        }
        f.flush()?;
        let mut f = std::io::BufWriter::new(std::fs::File::create(out.join("outside-threads.tsv"))?);
        writeln!(
            f,
            "rank\tscore\trawScore\tfeaturedFactor\troot\tauthor\tmonth\tposts\tmemberActors\tauthorHops\tauthorTrustRank\troot_known{month_col}"
        )?;
        for (i, t) in ot.iter().enumerate() {
            write!(
                f,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                i + 1,
                e(t.score),
                e(t.raw_score),
                t.featured_factor,
                t.root,
                t.author,
                t.month,
                t.posts,
                t.actors,
                hops_s(&t.author),
                rank_of(&t.author, t.month),
                u8::from(t.root_known)
            )?;
            if all_months {
                write!(f, "\t{}", t.month_rank)?;
            }
            writeln!(f)?;
        }
        f.flush()?;
        let o = &cfg.rank.outside;
        let mut authors: Vec<&str> = op.iter().map(|r| r.author.as_str()).chain(ot.iter().map(|t| t.author.as_str())).collect();
        authors.sort_unstable();
        authors.dedup();
        let in_log = pop.dids.iter().enumerate().filter(|(i, _)| c.in_cluster[*i]).count();
        let fetched = pop.dids.iter().enumerate().filter(|(i, _)| c.in_cluster[*i] && pop.fetched[*i]).count();
        let mut oc = outside_counts_json(&ocounts, op.len(), ot.len());
        oc["authorsWritten"] = json!(authors.len());
        oc["authorsWithoutKnownHops"] = json!(authors.iter().filter(|a| hop_of(a).is_none()).count());
        outside_meta = Some(json!({
            "rule": "posts by accounts outside the cluster (not a member, not a seed, not the show, not excluded), scored only by the cluster's own actions (members and seeds, each once at its strongest action, weighted by trust); threads rooted on such posts; counts only, never who acted",
            "limits": { "minMemberActors": o.min_member_actors, "maxPerAuthor": o.max_per_author, "minHops": o.min_hops, "top": o.top },
            "cluster": { "given": c.given, "handlesIgnored": c.handles_ignored, "accounts": c.dids.len(), "inLog": in_log, "fetched": fetched },
            "hops": "breadth-first from the seeds over the follows in the log; - is no known path; a known distance can overstate the true one, never understate it",
            "counts": oc,
        }));
    }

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
        "restart": { "value": cfg.solve.restart, "override": cfg.restart_override.is_some(), "vectors": solve::trust_dir(cfg, log).strip_prefix(&log.dir).map(|p| p.display().to_string()).unwrap_or_default() },
        "trustKey": solve::freshness_key(cfg, log, &pop),
        "seeds": pop.seeds.iter().map(|&s| pop.dids[s as usize].clone()).collect::<Vec<_>>(),
        "accountsInLog": log.accounts.len(),
        "reposFetched": pop.fetched.iter().filter(|x| **x).count(),
        "excludedAccounts": pop.excluded.iter().filter(|x| **x).count(),
        "unfetchedShare": unfetched,
        "unfetchedShareMean": mean_unfetched,
        "trustWindow": {
            "windowDays": cfg.time.window_days,
            "logStarts": earliest.map(iso),
            "rule": "a month's trust counts the interactions in the windowDays before the month's end; where the log starts later than that (the fetch's --since), the month's trust rests on fewer days and is thinner",
            "shortened": shortened.iter().map(|&m| json!({ "month": m.to_string(), "days": trust_days(m) })).collect::<Vec<_>>(),
        },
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
            "threadAuthorsWritten": distinct_authors(threads.iter().map(|t| t.author.as_str())),
            "accountsWritten": top_accounts.len(),
            "hydrate": hydrate.len(),
        },
        "followers": followers,
        "warnings": warnings,
    });
    let mut meta = meta;
    if all_months {
        meta["counts"]["note"] = json!(
            "with --all-months each month is ranked as its own window and the counts are summed over the months: a post or thread acted on in two months is scored, and can be written, in each; byMonth has every month's own"
        );
        meta["byMonth"] = json!(by_month);
    }
    let mut fm = featured.meta.clone();
    if featured.enabled {
        let pd = posts.iter().filter(|r| r.featured_factor < 1.0).count();
        let td = threads.iter().filter(|t| t.featured_factor < 1.0).count();
        fm["written"] = json!({ "postsDampened": pd, "threadsDampened": td });
        if let Some((op, ot)) = &outside {
            fm["written"]["outsidePostsDampened"] = json!(op.iter().filter(|r| r.featured_factor < 1.0).count());
            fm["written"]["outsideThreadsDampened"] = json!(ot.iter().filter(|t| t.featured_factor < 1.0).count());
        }
        if all_months {
            fm["perMonth"] = json!(!monthly_featured.is_empty());
        }
    }
    if featured.enabled && !monthly_featured.is_empty() {
        // Each month's own as-of: which episodes had aired by its end and the factors in force.
        let keep = ["asOf", "airedEpisodes", "emptyEpisodesSkipped", "accountsDampened", "byFactor"];
        fm["byMonth"] = monthly_featured
            .iter()
            .map(|(m, f)| {
                (m.to_string(), keep.iter().map(|k| (k.to_string(), f.meta[*k].clone())).collect::<serde_json::Map<_, _>>().into())
            })
            .collect::<serde_json::Map<_, _>>()
            .into();
    }
    meta["featured"] = fm;
    if let Some(o) = outside_meta {
        meta["outside"] = o;
    }
    std::fs::write(out.join("rank.json"), serde_json::to_string_pretty(&meta)? + "\n")?;

    for w in &warnings {
        eprintln!("rank: {w}");
    }
    let solved: Vec<Month> = how.iter().filter(|x| x.1).map(|x| x.0).collect();
    let reused: Vec<Month> = how.iter().filter(|x| !x.1).map(|x| x.0).collect();
    let outside = outside.as_ref().map(|(p, t)| (p.len(), t.len()));
    Ok(RankOutcome { out, posts: posts.len(), threads: threads.len(), solved, reused, outside })
}
