//! `packages/trust/config/trust.json`. `$comment` fields are ignored.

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
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rank {
    pub top: usize,
    pub per_month: usize,
    pub accounts: usize,
}

impl Default for Rank {
    fn default() -> Self {
        Rank { top: 1000, per_month: 300, accounts: 1000 }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Crawl {
    pub max_repos: usize,
    pub max_rounds: usize,
}

impl Default for Crawl {
    fn default() -> Self {
        Crawl { max_repos: 200, max_rounds: 8 }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct OptOut {
    pub path: String,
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
    /// FNV-1a 64 of the config file's bytes: part of every trust vector's freshness key.
    #[serde(skip)]
    pub hash: u64,
    /// The folder the config file is in; relative paths in it resolve from here.
    #[serde(skip)]
    pub dir: PathBuf,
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

    pub fn opt_out_path(&self) -> PathBuf {
        self.dir.join(&self.opt_out.path)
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
    }

    #[test]
    fn user_agent_naming_the_show_is_refused() {
        assert!(check_user_agent("the-late-cluster/1.0").is_err());
        assert!(check_user_agent("x (me@example.com)").is_err());
        assert!(check_user_agent("weekly-digest-scraper/0.1").is_ok());
    }
}
