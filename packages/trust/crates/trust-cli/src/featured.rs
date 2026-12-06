//! Dampening the authors the show featured recently (`rank.featured`).
//!
//! The ledger's tracker (`docs/ledger/featured.json`, keyed by DID, each with `appearances: [{
//! episode, date, role, aired? }]`) says who appeared where; the ledger's `<episode-id>.json`
//! files say which episodes aired and in what order, read exactly as the scraper's
//! `packages/scraper/src/ledger.js` reads them:
//!
//! - an episode aired unless its file says `"aired": false` or `"status": "draft"`;
//! - its date is the file's `date`, else `airDate`, else `aired` when that is a string, else
//!   `airDate` in `episodes/<id>/episode.json` (`rank.featured.episodesPath`);
//! - aired episodes are ordered by that date, undated ones last, ties by id;
//! - an episode dated after the ranking's "as of" time has not aired yet;
//! - a tracker appearance in an episode the ledger lists but did not air is not counted; one in
//!   an episode the ledger does not list counts unless its own date is after "as of" (such an
//!   episode is placed in the order by that date).
//!
//! An appearance marked `"aired": false` in the tracker is not counted either (the scraper drops
//! that field and relies on the episode's file; on the committed ledger the two agree).
//!
//! With `countEmptyEpisodes` false (`--skip-empty-episodes`), an aired episode in which nobody
//! has a counted appearance (one not marked `"aired": false`, in a role that counts) is left out
//! of the order, so it does not add to k.
//!
//! For an author whose most recent counted appearance is in the k-th aired episode from the
//! latest (k = 1 for the latest), the factor is `1 - (1 - lastFactor) * recovery^(k-1)`. It
//! multiplies the score of every post they wrote and every thread they rooted; their actions on
//! other posts, and trust itself, are untouched.

use crate::config::{AsOfMode, Config, fnv1a};
use crate::time::{iso, parse_datetime};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// What the command line asks for.
#[derive(Clone, Debug, Default)]
pub struct FeaturedArgs {
    /// `--no-featured`.
    pub off: bool,
    /// `--featured-factor`: replaces `rank.featured.lastFactor`.
    pub last_factor: Option<f64>,
    /// `--as-of-episode`: compute k as if this were the latest aired episode.
    pub as_of_episode: Option<String>,
    /// `--skip-empty-episodes`: `rank.featured.countEmptyEpisodes` false for this run.
    pub skip_empty_episodes: bool,
    /// `--featured-as-of window|now`: replaces `rank.featured.asOf` for this run.
    pub as_of: Option<AsOfMode>,
}

/// The as-of mode in force: `--featured-as-of`, else `rank.featured.asOf`.
pub fn as_of_mode(cfg: &Config, args: &FeaturedArgs) -> AsOfMode {
    args.as_of.unwrap_or(cfg.rank.featured.as_of)
}

/// The factors in force for one ranking.
#[derive(Clone, Debug, Default)]
pub struct Featured {
    pub enabled: bool,
    /// did -> factor, only for authors dampened (factor under 1).
    pub factor: HashMap<String, f64>,
    /// What rank.json records: the rule, the order used, counts by factor. No DIDs.
    pub meta: Value,
    pub problems: Vec<String>,
}

pub const RULE: &str = "an author whose most recent aired appearance in the ledger was k aired episodes ago (k = 1: the latest aired episode) has the score of every post they wrote and every thread they rooted multiplied by 1 - (1 - lastFactor) * recovery^(k-1); their own actions on other posts count at full trust and the trust solve is unchanged";

/// `1 - (1 - last) * recovery^(k-1)`, k from 1.
pub fn factor(last: f64, recovery: f64, k: usize) -> f64 {
    1.0 - (1.0 - last) * recovery.powi(k.saturating_sub(1) as i32)
}

impl Featured {
    pub fn off(why: &str) -> Featured {
        Featured { enabled: false, factor: HashMap::new(), meta: json!({ "enabled": false, "why": why }), problems: vec![] }
    }

    /// The factor for an author: 1 when not dampened.
    pub fn of(&self, did: &str) -> f64 {
        self.factor.get(did).copied().unwrap_or(1.0)
    }

    /// Read the ledger and work out every author's factor, as of `as_of` (unix seconds: the end
    /// of the ranking's window or month with `asOf` "window", the command's clock with "now") or
    /// of `args.as_of_episode`.
    pub fn load(cfg: &Config, args: &FeaturedArgs, as_of: i64) -> Result<Featured> {
        let fc = &cfg.rank.featured;
        if args.off {
            return Ok(Featured::off("--no-featured"));
        }
        if !fc.enabled {
            return Ok(Featured::off("rank.featured.enabled is false"));
        }
        let mode = as_of_mode(cfg, args);
        if mode == AsOfMode::Now && args.as_of_episode.is_some() {
            bail!(
                "--as-of-episode fixes the as-of point at an episode; it cannot go with the featured as-of \"now\" (pass --featured-as-of window)"
            );
        }
        let last = args.last_factor.unwrap_or(fc.last_factor);
        if !(0.0..=1.0).contains(&last) {
            bail!("--featured-factor must be between 0 and 1, got {last}");
        }
        let path = cfg.featured_path();
        let bytes = std::fs::read(&path).with_context(|| {
            format!("rank.featured: reading the ledger's tracker {} (pass --no-featured to rank without it)", path.display())
        })?;
        let tracker: Value = serde_json::from_slice(&bytes).with_context(|| format!("rank.featured: parsing {}", path.display()))?;
        // Every file read goes into the hash, by name and bytes.
        let mut hashed: Vec<u8> = vec![];
        let mut hash_in = |name: &str, b: &[u8]| {
            hashed.extend_from_slice(name.as_bytes());
            hashed.push(0);
            hashed.extend_from_slice(&(b.len() as u64).to_le_bytes());
            hashed.extend_from_slice(b);
        };
        hash_in("featured.json", &bytes);
        let mut problems = vec![];
        let ledger_dir = path.parent().unwrap_or(Path::new("."));
        let episodes = read_episodes(
            ledger_dir,
            path.file_name().and_then(|f| f.to_str()).unwrap_or("featured.json"),
            cfg,
            &mut hash_in,
            &mut problems,
        )?;
        let ledger_hash = format!("{:016x}", fnv1a(&hashed));
        let rows = tracker_rows(&tracker);

        let roles = fc.roles.clone();
        let role_counts = |r: &str| roles.as_ref().is_none_or(|v| v.iter().any(|x| x == r));
        let known: HashMap<&str, &Episode> = episodes.iter().map(|e| (e.id.as_str(), e)).collect();

        // The aired episodes, with those the tracker alone names (dated by their appearances).
        let mut order: Vec<(Option<i64>, String)> = episodes.iter().filter(|e| e.aired).map(|e| (e.ms, e.id.clone())).collect();
        let mut extra: BTreeMap<String, Option<i64>> = BTreeMap::new();
        for (_, apps) in &rows {
            for a in apps {
                if known.contains_key(a.episode.as_str()) || a.aired_false {
                    continue;
                }
                let ms = a.date.as_deref().and_then(parse_datetime);
                let slot = extra.entry(a.episode.clone()).or_insert(ms);
                if let Some(new) = ms {
                    *slot = Some(slot.map_or(new, |old| old.min(new)));
                }
            }
        }
        order.extend(extra.iter().map(|(id, ms)| (*ms, id.clone())));
        order.sort_by(|a, b| a.0.unwrap_or(i64::MAX).cmp(&b.0.unwrap_or(i64::MAX)).then_with(|| a.1.cmp(&b.1)));
        let order: Vec<String> = match &args.as_of_episode {
            Some(id) => {
                let Some(i) = order.iter().position(|(_, e)| e == id) else {
                    let what = if known.contains_key(id.as_str()) { "did not air" } else { "is not in the ledger" };
                    bail!("--as-of-episode: {id} {what}; aired: {}", order.iter().map(|x| x.1.as_str()).collect::<Vec<_>>().join(", "));
                };
                order[..=i].iter().map(|x| x.1.clone()).collect()
            }
            None => order.into_iter().filter(|(ms, _)| ms.is_none_or(|m| m <= as_of)).map(|x| x.1).collect(),
        };
        // Episodes that featured nobody: kept in k unless countEmptyEpisodes is false.
        let count_empty = fc.count_empty_episodes && !args.skip_empty_episodes;
        let featured_in: std::collections::HashSet<&str> = rows
            .iter()
            .flat_map(|(_, apps)| apps.iter())
            .filter(|a| !a.aired_false && role_counts(&a.role))
            .map(|a| a.episode.as_str())
            .collect();
        let (order, empty): (Vec<String>, Vec<String>) = order.into_iter().partition(|e| count_empty || featured_in.contains(e.as_str()));
        let pos: HashMap<&str, usize> = order.iter().enumerate().map(|(i, e)| (e.as_str(), i)).collect();

        let recovery = fc.recovery;
        let mut factors = HashMap::new();
        let mut by_k: BTreeMap<usize, usize> = BTreeMap::new();
        for (did, apps) in &rows {
            let latest =
                apps.iter().filter(|a| !a.aired_false && role_counts(&a.role)).filter_map(|a| pos.get(a.episode.as_str()).copied()).max();
            let Some(i) = latest else { continue };
            let k = order.len() - i;
            let f = factor(last, recovery, k);
            if f < 1.0 {
                factors.insert(did.clone(), f);
                *by_k.entry(k).or_default() += 1;
            }
        }
        let meta = json!({
            "enabled": true,
            "rule": RULE,
            "lastFactor": last,
            "lastFactorFrom": if args.last_factor.is_some() { "--featured-factor" } else { "rank.featured.lastFactor" },
            "recovery": recovery,
            "roles": roles,
            "ledgerHash": ledger_hash,
            "asOf": match &args.as_of_episode {
                Some(id) => json!({ "episode": id }),
                None => json!({ "time": iso(as_of) }),
            },
            "asOfMode": if args.as_of_episode.is_some() { "episode" } else { mode.as_str() },
            "asOfModeFrom": if args.as_of.is_some() { "--featured-as-of" } else { "rank.featured.asOf" },
            "airedEpisodes": order,
            "countEmptyEpisodes": count_empty,
            "countEmptyEpisodesFrom": if args.skip_empty_episodes { "--skip-empty-episodes" } else { "rank.featured.countEmptyEpisodes" },
            "emptyEpisodesSkipped": empty,
            "accountsDampened": factors.len(),
            "byFactor": by_k.iter().map(|(k, n)| json!({ "k": k, "factor": factor(last, recovery, *k), "accounts": n })).collect::<Vec<_>>(),
            "problems": problems,
        });
        Ok(Featured { enabled: true, factor: factors, meta, problems })
    }
}

struct Episode {
    id: String,
    aired: bool,
    ms: Option<i64>,
}

struct Appearance {
    episode: String,
    date: Option<String>,
    role: String,
    aired_false: bool,
}

/// The ledger's `<episode-id>.json` files, as the scraper reads them.
fn read_episodes(
    dir: &Path,
    tracker_name: &str,
    cfg: &Config,
    hash_in: &mut impl FnMut(&str, &[u8]),
    problems: &mut Vec<String>,
) -> Result<Vec<Episode>> {
    let mut names: Vec<String> = match std::fs::read_dir(dir) {
        Ok(rd) => rd.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|f| f.ends_with(".json")).collect(),
        Err(_) => vec![],
    };
    names.sort();
    let mut out = vec![];
    for f in names {
        if f == tracker_name || f == "featured.json" {
            continue;
        }
        let bytes = std::fs::read(dir.join(&f)).with_context(|| format!("reading {}", dir.join(&f).display()))?;
        hash_in(&f, &bytes);
        let e: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(err) => {
                problems.push(format!("{f}: not JSON ({err})"));
                continue;
            }
        };
        let id = e.get("id").and_then(Value::as_str).map(String::from).unwrap_or_else(|| f.trim_end_matches(".json").to_string());
        let aired = e.get("aired") != Some(&Value::Bool(false)) && e.get("status").and_then(Value::as_str) != Some("draft");
        // `date ?? airDate ?? (typeof aired === 'string' ? aired : null)`: the first present wins.
        let present = |k: &str| e.get(k).filter(|v| !v.is_null());
        let mut date: Option<Value> = present("date").or_else(|| present("airDate")).cloned();
        if date.is_none()
            && let Some(Value::String(s)) = e.get("aired")
        {
            date = Some(Value::String(s.clone()));
        }
        if date.is_none()
            && let Some(ep) = cfg.episodes_path()
        {
            let p = ep.join(&id).join("episode.json");
            if let Ok(b) = std::fs::read(&p) {
                hash_in(&format!("episodes/{id}/episode.json"), &b);
                if let Ok(v) = serde_json::from_slice::<Value>(&b) {
                    date = v.get("airDate").filter(|x| !x.is_null()).cloned();
                }
            }
        }
        let ms = date.as_ref().and_then(Value::as_str).and_then(parse_datetime);
        if aired && ms.is_none() {
            problems.push(format!("{f}: aired but no date found; it is ordered after every dated episode"));
        }
        out.push(Episode { id, aired, ms });
    }
    Ok(out)
}

/// The tracker's rows by DID: an object keyed by DID, `{ accounts: ... }`, or a list of rows with
/// a `did`. Rows without a DID cannot match an author and are skipped.
fn tracker_rows(t: &Value) -> Vec<(String, Vec<Appearance>)> {
    let rows: Vec<(String, &Value)> = match t {
        Value::Array(a) => a.iter().filter_map(|r| Some((r.get("did")?.as_str()?.to_string(), r))).collect(),
        Value::Object(o) => match o.get("accounts") {
            Some(inner @ (Value::Array(_) | Value::Object(_))) => return tracker_rows(inner),
            _ => o.iter().filter(|(k, _)| k.starts_with("did:")).map(|(k, v)| (k.clone(), v)).collect(),
        },
        _ => vec![],
    };
    let mut out: Vec<(String, Vec<Appearance>)> = rows
        .into_iter()
        .map(|(did, r)| {
            let apps = r
                .get("appearances")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|a| {
                    Some(Appearance {
                        episode: a.get("episode")?.as_str()?.to_string(),
                        date: a.get("date").and_then(Value::as_str).map(String::from),
                        role: if a.get("role").and_then(Value::as_str) == Some("spoke") { "spoke".into() } else { "shown".into() },
                        aired_false: a.get("aired") == Some(&Value::Bool(false)),
                    })
                })
                .collect();
            (did, apps)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_factor_by_episodes_since() {
        let f: Vec<f64> = (1..=4).map(|k| factor(0.5, 0.5, k)).collect();
        assert_eq!(f, vec![0.5, 0.75, 0.875, 0.9375]);
        assert!((factor(0.2, 0.5, 1) - 0.2).abs() < 1e-12);
        assert!((factor(0.2, 0.5, 2) - 0.6).abs() < 1e-12);
        assert_eq!(factor(0.5, 0.0, 2), 1.0, "recovery 0: only the latest episode counts");
        assert_eq!(factor(0.5, 1.0, 9), 0.5, "recovery 1: never recovers");
    }
}
