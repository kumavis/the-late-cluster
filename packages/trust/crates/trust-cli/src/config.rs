//! `packages/trust/config/trust.json`. `$comment` fields are ignored.

use crate::ids::AccountList;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Weights {
    pub reply: f64,
    pub quote: f64,
    pub repost: f64,
    pub like: f64,
    pub mention: f64,
    pub follow: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Time {
    pub window_days: f64,
    pub half_life_days: f64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Likes {
    pub enabled: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Solve {
    pub restart: f64,
    pub tolerance: f64,
    pub max_iterations: usize,
    pub top: usize,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frontier {
    pub top: usize,
    /// An optional extra stop for the crawl: the unfetched share under this. 0 is off.
    #[serde(default)]
    pub stop_share: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetch {
    pub user_agent: String,
    pub plc_directory: String,
    pub concurrency: usize,
    pub per_host_concurrency: usize,
    pub min_interval_ms: u64,
    pub max_retries: u32,
    pub backoff_base_ms: u64,
    pub timeout_ms: u64,
    pub max_repos: usize,
    pub max_repo_bytes: u64,
    pub mem_limit_mb: usize,
    pub lookback_days: i64,
    /// The connect timeout (DNS, TCP and TLS), apart from `timeout_ms`, which is the wait
    /// for each read once connected.
    #[serde(default = "default_connect_timeout_ms")]
    pub connect_timeout_ms: u64,
    /// Retries after a connection-level failure (DNS, refused, reset, TLS, timeout before
    /// any answer); `max_retries` is for 429 and 5xx.
    #[serde(default = "default_connect_retries")]
    pub connect_retries: u32,
    /// A repo recorded `unreachable` is asked for again only this many hours later.
    #[serde(default = "default_retry_unreachable_after_hours")]
    pub retry_unreachable_after_hours: f64,
}

fn default_connect_timeout_ms() -> u64 {
    10_000
}
fn default_connect_retries() -> u32 {
    1
}
fn default_retry_unreachable_after_hours() -> f64 {
    24.0
}

impl Fetch {
    /// `retry_unreachable_after_hours` in seconds.
    pub fn retry_unreachable_secs(&self) -> i64 {
        (self.retry_unreachable_after_hours * 3600.0).round() as i64
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rank {
    pub top: usize,
    pub per_month: usize,
    pub accounts: usize,
    /// At most this many threads by one root author in `threads.tsv`; 0 is no cap.
    #[serde(default)]
    pub max_per_author: usize,
    /// The outside ranking (`trust rank --members`).
    #[serde(default)]
    pub outside: RankOutside,
    /// Dampening the authors the show featured recently (`docs/ledger/featured.json`).
    #[serde(default)]
    pub featured: RankFeatured,
}

impl Default for Rank {
    fn default() -> Self {
        Rank {
            top: 1000,
            per_month: 300,
            accounts: 1000,
            max_per_author: 0,
            outside: RankOutside::default(),
            featured: RankFeatured::default(),
        }
    }
}

/// `rank.featured`: an author whose most recent aired appearance was k aired episodes ago has
/// the score of every post and thread they wrote multiplied by
/// `1 - (1 - last_factor) * recovery^(k-1)`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct RankFeatured {
    /// The tracker, relative to the config file's folder. Its folder is the ledger, whose
    /// `<episode-id>.json` files say which episodes aired and in what order.
    pub path: String,
    /// Where `<id>/episode.json` gives an episode's `airDate` when its ledger file has no date,
    /// as the scraper reads it; null to skip.
    pub episodes_path: Option<String>,
    pub enabled: bool,
    /// The factor for an author in the latest aired episode (k = 1).
    pub last_factor: f64,
    /// How much of the remaining dampening is kept per aired episode since.
    pub recovery: f64,
    /// Only appearances in these roles count ("spoke", "shown"); null counts every role.
    pub roles: Option<Vec<String>>,
    /// Whether an aired episode that featured nobody (no counted appearance in the tracker)
    /// counts when k, the aired episodes since an appearance, is worked out. True keeps the
    /// rule as it was; `trust rank --skip-empty-episodes` sets it false for one run.
    pub count_empty_episodes: bool,
    /// The point the ledger is read as of: `window` (the window's end; with `--all-months`, each
    /// month's end) or `now` (the ledger as it stands when the command runs, in every month).
    /// `trust rank --featured-as-of` overrides it for one run.
    pub as_of: AsOfMode,
}

/// `rank.featured.asOf`: as of each window's (or month's) end, or as of now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AsOfMode {
    #[default]
    Window,
    Now,
}

impl AsOfMode {
    pub fn parse(s: &str) -> Option<AsOfMode> {
        match s {
            "window" => Some(AsOfMode::Window),
            "now" => Some(AsOfMode::Now),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            AsOfMode::Window => "window",
            AsOfMode::Now => "now",
        }
    }
}

impl Default for RankFeatured {
    fn default() -> Self {
        RankFeatured {
            path: "../../../docs/ledger/featured.json".into(),
            episodes_path: Some("../../../episodes".into()),
            enabled: true,
            last_factor: 0.5,
            recovery: 0.5,
            roles: None,
            count_empty_episodes: true,
            as_of: AsOfMode::Window,
        }
    }
}

/// `rank.outside`: the guards on the posts and threads by accounts outside the cluster.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct RankOutside {
    /// At least this many distinct accounts of the cluster acted on a post (or thread).
    pub min_member_actors: usize,
    /// At most this many posts (and threads) by one author; 0 is no cap.
    pub max_per_author: usize,
    /// Leave out authors known to be nearer than this many follow hops from the seeds; 0 is off.
    pub min_hops: u32,
    /// Posts and threads written.
    pub top: usize,
}

impl Default for RankOutside {
    fn default() -> Self {
        RankOutside { min_member_actors: 3, max_per_author: 2, min_hops: 0, top: 300 }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct Crawl {
    pub max_repos: usize,
    pub max_rounds: usize,
    /// The ranking-stability stop: the top `stable_top` accounts of the month, round against
    /// round, overlapping by at least `stable_overlap` with Spearman's rho on the overlap at
    /// least `stable_spearman`, for `stable_rounds` rounds running.
    pub stable_top: usize,
    pub stable_overlap: f64,
    pub stable_spearman: f64,
    pub stable_rounds: usize,
}

impl Default for Crawl {
    fn default() -> Self {
        Crawl { max_repos: 200, max_rounds: 8, stable_top: 200, stable_overlap: 0.95, stable_spearman: 0.98, stable_rounds: 2 }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct OptOut {
    pub path: String,
}

/// Where the show's own account is named, as the scraper reads it: the repo's
/// `show.config.json` (`bluesky.did`), the scraper's `config/show.json` (`handles`: DIDs and
/// handles) and its `config/cluster.json` (`showAccount.did`, an override). Each is optional.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Show {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub handles_path: Option<String>,
    #[serde(default)]
    pub cluster_path: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub weights: Weights,
    pub time: Time,
    pub likes: Likes,
    pub solve: Solve,
    pub frontier: Frontier,
    pub fetch: Fetch,
    #[serde(default)]
    pub rank: Rank,
    #[serde(default)]
    pub crawl: Crawl,
    pub opt_out: OptOut,
    #[serde(default)]
    pub show: Show,
    /// FNV-1a 64 of the config file's bytes: part of every trust vector's freshness key.
    #[serde(skip)]
    pub hash: u64,
    /// The folder the config file is in; relative paths in it resolve from here.
    #[serde(skip)]
    pub dir: PathBuf,
    /// `--restart`, when it differs from `solve.restart` (which it then replaces): such vectors
    /// are kept under `trust/restart-<a>/`, and the override is part of their key.
    #[serde(skip)]
    pub restart_override: Option<f64>,
}

/// The committed config, found from this crate's source folder.
pub fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/trust.json")
}

impl Config {
    pub fn load(path: &Path) -> Result<Config> {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut c: Config = serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        c.dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        c.hash = fnv1a(text.as_bytes());
        c.validate()?;
        Ok(c)
    }

    /// Solve with restart `a` instead of `solve.restart`. The same value as the config's is no
    /// override: the default vectors serve it.
    pub fn set_restart(&mut self, a: f64) -> Result<()> {
        if !(a > 0.0 && a < 1.0) {
            bail!("--restart must be between 0 and 1, got {a}");
        }
        if a != self.solve.restart {
            self.solve.restart = a;
            self.restart_override = Some(a);
        }
        Ok(())
    }

    pub fn featured_path(&self) -> PathBuf {
        self.dir.join(&self.rank.featured.path)
    }

    pub fn episodes_path(&self) -> Option<PathBuf> {
        self.rank.featured.episodes_path.as_ref().map(|p| self.dir.join(p))
    }

    pub fn opt_out_path(&self) -> PathBuf {
        self.dir.join(&self.opt_out.path)
    }

    /// The show's own account(s): DIDs, and handles matched where a fetched repo names one.
    /// A configured file that cannot be read is an error, as the opt-out list's is.
    pub fn show_accounts(&self) -> Result<AccountList> {
        let mut l = AccountList::default();
        let read = |rel: &str| -> Result<serde_json::Value> {
            let p = self.dir.join(rel);
            let text = std::fs::read_to_string(&p).with_context(|| format!("show: reading {}", p.display()))?;
            serde_json::from_str(&text).with_context(|| format!("show: parsing {}", p.display()))
        };
        if let Some(p) = &self.show.path {
            let v = read(p)?;
            if let Some(d) = v.pointer("/bluesky/did").and_then(|x| x.as_str()) {
                l.add(d);
            }
            if let Some(h) = v.pointer("/bluesky/handle").and_then(|x| x.as_str()) {
                l.add(h);
            }
        }
        if let Some(p) = &self.show.handles_path {
            for h in read(p)?.get("handles").and_then(|x| x.as_array()).into_iter().flatten() {
                if let Some(h) = h.as_str() {
                    l.add(h);
                }
            }
        }
        if let Some(p) = &self.show.cluster_path
            && let Some(d) = read(p)?.pointer("/showAccount/did").and_then(|x| x.as_str())
        {
            l.add(d);
        }
        Ok(l)
    }

    fn validate(&self) -> Result<()> {
        if !(self.solve.restart > 0.0 && self.solve.restart < 1.0) {
            bail!("solve.restart must be between 0 and 1");
        }
        if self.time.window_days <= 0.0 || self.time.half_life_days <= 0.0 {
            bail!("time.windowDays and time.halfLifeDays must be positive");
        }
        if self.rank.top == 0 || self.rank.per_month == 0 {
            bail!("rank.top and rank.perMonth must be at least 1");
        }
        if self.rank.outside.top == 0 || self.rank.outside.min_member_actors == 0 {
            bail!("rank.outside.top and rank.outside.minMemberActors must be at least 1");
        }
        let f = &self.rank.featured;
        if !(0.0..=1.0).contains(&f.last_factor) || !(0.0..=1.0).contains(&f.recovery) {
            bail!("rank.featured.lastFactor and rank.featured.recovery must be between 0 and 1");
        }
        if let Some(r) = &f.roles
            && let Some(bad) = r.iter().find(|x| *x != "spoke" && *x != "shown")
        {
            bail!("rank.featured.roles: {bad:?} is not a role (\"spoke\" or \"shown\")");
        }
        if self.crawl.stable_top == 0 || self.crawl.stable_rounds == 0 {
            bail!("crawl.stableTop and crawl.stableRounds must be at least 1");
        }
        if !(0.0..=1.0).contains(&self.crawl.stable_overlap) || !(-1.0..=1.0).contains(&self.crawl.stable_spearman) {
            bail!("crawl.stableOverlap must be between 0 and 1, crawl.stableSpearman between -1 and 1");
        }
        if !(0.0..1.0).contains(&self.frontier.stop_share) {
            bail!("frontier.stopShare must be at least 0 (0 is off) and under 1");
        }
        if self.fetch.retry_unreachable_after_hours < 0.0 {
            bail!("fetch.retryUnreachableAfterHours must not be negative");
        }
        check_user_agent(&self.fetch.user_agent)?;
        Ok(())
    }
}

/// FNV-1a, 64-bit: a stable fingerprint (not a security hash) for freshness keys.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The User-Agent must stay generic: refuse one that names the show.
pub fn check_user_agent(ua: &str) -> Result<()> {
    let l = ua.to_lowercase();
    for bad in ["late cluster", "late-cluster", "latecluster", "simcluster", "late_cluster"] {
        if l.contains(bad) {
            bail!("the User-Agent must stay generic; it names the show ({bad})");
        }
    }
    if l.contains('@') {
        bail!("the User-Agent must stay generic; it carries contact details");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_config_loads() {
        let c = Config::load(&default_path()).unwrap();
        assert!(c.likes.enabled, "likes are on by the owner's ruling of 6 December 2026");
        assert_eq!(c.fetch.user_agent, "weekly-digest-scraper/0.1");
        assert_eq!(c.fetch.max_repos, 20);
        assert!(c.opt_out_path().ends_with("scraper/config/optout.json"));
        assert!(c.opt_out_path().exists());
        assert_eq!(c.rank.per_month, 300);
        assert_ne!(c.hash, 0);
        assert_eq!(c.rank.max_per_author, 0, "the author cap is off by default");
        let f = &c.rank.featured;
        assert!(f.enabled, "dampening featured authors is on by the owner's request");
        assert_eq!((f.last_factor, f.recovery, f.roles.clone()), (0.5, 0.5, None));
        assert!(f.count_empty_episodes, "an episode that featured nobody still counts, by default");
        assert_eq!(f.as_of, AsOfMode::Window, "each window as of its own end unless asked; a look back passes --featured-as-of now");
        assert!(c.featured_path().ends_with("docs/ledger/featured.json") && c.featured_path().exists());
        assert!(c.episodes_path().unwrap().ends_with("episodes"));
        assert_eq!(c.restart_override, None);
        let o = &c.rank.outside;
        assert_eq!((o.min_member_actors, o.max_per_author, o.min_hops, o.top), (3, 2, 0, 300));
        assert_eq!(c.frontier.stop_share, 0.0, "the share stop is off; ranking stability stops the crawl");
        assert_eq!((c.crawl.stable_top, c.crawl.stable_rounds), (200, 2));
        assert_eq!((c.crawl.stable_overlap, c.crawl.stable_spearman), (0.95, 0.98));
        assert_eq!((c.fetch.connect_timeout_ms, c.fetch.connect_retries), (10_000, 1));
        assert_eq!(c.fetch.retry_unreachable_secs(), 24 * 3600);
        let show = c.show_accounts().unwrap();
        let root: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(c.dir.join("../../../show.config.json")).unwrap()).unwrap();
        let did = root["bluesky"]["did"].as_str().unwrap().to_string();
        assert!(show.dids.contains(&did), "the show's DID from show.config.json: {show:?}");
        assert!(show.handles.contains(&"latecluster.simcluster.tv".to_string()), "{show:?}");
    }

    #[test]
    fn user_agent_naming_the_show_is_refused() {
        assert!(check_user_agent("the-late-cluster/1.0").is_err());
        assert!(check_user_agent("x (me@example.com)").is_err());
        assert!(check_user_agent("weekly-digest-scraper/0.1").is_ok());
    }
}
