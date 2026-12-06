//! Walk a repo CAR with `repo-stream` and keep what the trust graph and the post log need.
//!
//! repo-stream buffers the CAR's blocks (in memory up to a limit, then in a temporary on-disk
//! store), then walks the MST in key order and hands back `(key, cid, block)` for every record,
//! where the key is `collection/rkey`. Its block processor is a plain `fn(Vec<u8>) -> Vec<u8>`
//! applied to every block that cannot be an MST node, before the walk knows what the block
//! is. We use it to empty every record we do not read, so they are never held: which
//! function is used depends on the likes switch, because a processor cannot capture state.

use crate::log::{Kind, RawEvent, RepoExtract};
use crate::time::{Month, parse_datetime, tid_seconds};
use anyhow::{Context, Result, bail};
use repo_stream::{DiskBuilder, Driver, DriverBuilder, Output};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use tokio::io::AsyncRead;

pub const POST: &str = "app.bsky.feed.post";
pub const REPOST: &str = "app.bsky.feed.repost";
pub const LIKE: &str = "app.bsky.feed.like";
pub const FOLLOW: &str = "app.bsky.graph.follow";
pub const PROFILE: &str = "app.bsky.actor.profile";

#[derive(Clone, Debug)]
pub struct Options {
    pub likes: bool,
    /// Events and posts before this (unix seconds) are dropped; follows are always kept.
    pub since: i64,
    /// "Now": anything dated more than a day after it is dated by its record key instead.
    pub now: i64,
    pub mem_limit_mb: usize,
    /// Where a CAR too big for memory spills (a fresh folder, removed afterwards).
    pub spill_dir: std::path::PathBuf,
}

#[derive(Deserialize)]
struct TypeOnly {
    #[serde(rename = "$type")]
    kind: Option<String>,
}

fn kept_type(block: &[u8], likes: bool) -> bool {
    match serde_ipld_dagcbor::from_slice::<TypeOnly>(block) {
        Ok(TypeOnly { kind: Some(t) }) => matches!(t.as_str(), POST | REPOST | FOLLOW | PROFILE) || (likes && t == LIKE),
        // Not a record we can read: keep it, so the walk reports it as undecodable.
        _ => true,
    }
}

fn keep_without_likes(block: Vec<u8>) -> Vec<u8> {
    if kept_type(&block, false) { block } else { Vec::new() }
}

fn keep_with_likes(block: Vec<u8>) -> Vec<u8> {
    if kept_type(&block, true) { block } else { Vec::new() }
}

// --- the records, only the fields we read ----------------------------------------------------

#[derive(Deserialize, Default)]
struct StrongRef {
    uri: Option<String>,
}

#[derive(Deserialize)]
struct ReplyRef {
    root: Option<StrongRef>,
    parent: Option<StrongRef>,
}

#[derive(Deserialize)]
struct EmbedRecordField {
    /// `app.bsky.embed.record`: the strong ref itself.
    uri: Option<String>,
    /// `app.bsky.embed.recordWithMedia`: `record.record` is the strong ref.
    record: Option<StrongRef>,
}

#[derive(Deserialize)]
struct External {
    uri: Option<String>,
}

#[derive(Deserialize)]
struct Embed {
    #[serde(rename = "$type")]
    kind: Option<String>,
    record: Option<EmbedRecordField>,
    external: Option<External>,
}

#[derive(Deserialize)]
struct FacetIndex {
    #[serde(rename = "byteStart")]
    byte_start: Option<i64>,
    #[serde(rename = "byteEnd")]
    byte_end: Option<i64>,
}

#[derive(Deserialize)]
struct Feature {
    #[serde(rename = "$type")]
    kind: Option<String>,
    did: Option<String>,
    uri: Option<String>,
    tag: Option<String>,
}

#[derive(Deserialize)]
struct Facet {
    index: Option<FacetIndex>,
    #[serde(default)]
    features: Vec<Feature>,
}

#[derive(Deserialize)]
struct SelfLabel {
    val: String,
}

#[derive(Deserialize)]
struct SelfLabels {
    #[serde(default)]
    values: Vec<SelfLabel>,
}

#[derive(Deserialize)]
struct Post {
    #[serde(default)]
    text: String,
    #[serde(rename = "createdAt")]
    created_at: Option<String>,
    #[serde(default)]
    langs: Vec<String>,
    reply: Option<ReplyRef>,
    embed: Option<Embed>,
    #[serde(default)]
    facets: Vec<Facet>,
    labels: Option<SelfLabels>,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct SubjectRecord {
    subject: Option<StrongRef>,
    #[serde(rename = "createdAt")]
    created_at: Option<String>,
}

#[derive(Deserialize)]
struct FollowRecord {
    subject: Option<String>,
    #[serde(rename = "createdAt")]
    created_at: Option<String>,
}

#[derive(Deserialize)]
struct Profile {
    labels: Option<SelfLabels>,
}

// --- helpers -----------------------------------------------------------------------------------

/// The DID that owns an at-uri, if its authority is a DID.
pub fn did_of_uri(uri: &str) -> Option<&str> {
    let rest = uri.strip_prefix("at://")?;
    let did = rest.split('/').next()?;
    did.starts_with("did:").then_some(did)
}

fn is_post_uri(uri: &str) -> bool {
    did_of_uri(uri).is_some() && uri.split('/').nth(3) == Some(POST)
}

fn domain_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.split(':').next()?.to_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(host.strip_prefix("www.").unwrap_or(&host).to_string())
}

/// A record's time: `createdAt` if it parses and is not more than a day after `now`, else the
/// TID in its record key.
fn record_time(created_at: Option<&str>, rkey: &str, now: i64) -> Option<i64> {
    let c = created_at.and_then(parse_datetime).filter(|&t| t <= now + 86_400 && t > 0);
    c.or_else(|| tid_seconds(rkey).filter(|&t| t <= now + 86_400))
}

/// What one walk over a repo's records produced.
struct Walk<'a> {
    did: &'a str,
    opts: &'a Options,
    x: RepoExtract,
}

impl Walk<'_> {
    fn record(&mut self, key: &str, data: &[u8]) {
        let (collection, rkey) = key.split_once('/').unwrap_or((key, ""));
        *self.x.records.entry(collection.to_string()).or_default() += 1;
        if data.is_empty() {
            return; // emptied by the block processor: not a record we read
        }
        let ok = match collection {
            POST => self.post(rkey, data),
            REPOST => self.subject(Kind::Repost, rkey, data),
            LIKE if self.opts.likes => self.subject(Kind::Like, rkey, data),
            FOLLOW => self.follow(rkey, data),
            PROFILE if rkey == "self" => self.profile(data),
            _ => true,
        };
        if !ok {
            self.x.undecodable += 1;
        }
    }

    fn in_window(&mut self, t: Option<i64>) -> Option<i64> {
        match t {
            Some(t) if t >= self.opts.since => Some(t),
            _ => {
                self.x.out_of_window += 1;
                None
            }
        }
    }

    fn post(&mut self, rkey: &str, data: &[u8]) -> bool {
        let Ok(p) = serde_ipld_dagcbor::from_slice::<Post>(data) else { return false };
        let Some(t) = self.in_window(record_time(p.created_at.as_deref(), rkey, self.opts.now)) else { return true };
        let uri = format!("at://{}/{POST}/{rkey}", self.did);
        let root = p.reply.as_ref().and_then(|r| r.root.as_ref()).and_then(|s| s.uri.clone());
        let parent = p.reply.as_ref().and_then(|r| r.parent.as_ref()).and_then(|s| s.uri.clone());
        if let Some(parent) = &parent
            && let Some(d) = did_of_uri(parent)
        {
            self.x.events.push(RawEvent { kind: Kind::Reply, dst: d.to_string(), time: t, subject: Some(parent.clone()) });
        }
        let mut quote = None;
        let mut links: Vec<String> = vec![];
        if let Some(e) = &p.embed {
            let kind = e.kind.as_deref().unwrap_or("");
            if kind.starts_with("app.bsky.embed.record") {
                quote = e.record.as_ref().and_then(|r| r.uri.clone().or_else(|| r.record.as_ref().and_then(|s| s.uri.clone())));
            }
            if let Some(u) = e.external.as_ref().and_then(|x| x.uri.clone()) {
                links.push(u);
            }
        }
        if let Some(q) = &quote
            && is_post_uri(q)
        {
            let d = did_of_uri(q).unwrap();
            self.x.events.push(RawEvent { kind: Kind::Quote, dst: d.to_string(), time: t, subject: Some(q.clone()) });
        }
        let bytes = p.text.as_bytes();
        let mut mentions: Vec<serde_json::Value> = vec![];
        let mut mentioned = BTreeSet::new();
        let mut tags: BTreeSet<String> = p.tags.iter().map(|t| t.to_lowercase()).collect();
        for f in &p.facets {
            for feat in &f.features {
                let k = feat.kind.as_deref().unwrap_or("");
                if k.ends_with("#mention") {
                    if let Some(d) = &feat.did {
                        let text = f
                            .index
                            .as_ref()
                            .and_then(|i| Some((usize::try_from(i.byte_start?).ok()?, usize::try_from(i.byte_end?).ok()?)))
                            .and_then(|(a, b)| bytes.get(a..b))
                            .and_then(|s| std::str::from_utf8(s).ok());
                        mentions.push(json!({ "did": d, "text": text }));
                        mentioned.insert(d.clone());
                    }
                } else if k.ends_with("#link") {
                    if let Some(u) = &feat.uri {
                        links.push(u.clone());
                    }
                } else if k.ends_with("#tag")
                    && let Some(tag) = &feat.tag
                {
                    tags.insert(tag.to_lowercase());
                }
            }
        }
        for d in &mentioned {
            if d.starts_with("did:") {
                self.x.events.push(RawEvent { kind: Kind::Mention, dst: d.clone(), time: t, subject: None });
            }
        }
        let mut seen = BTreeSet::new();
        let links: Vec<serde_json::Value> = links
            .into_iter()
            .filter(|u| !(u.contains("bsky.app/") && u.contains("/post/")))
            .filter(|u| seen.insert(u.clone()))
            .map(|u| json!({ "url": u, "domain": domain_of(&u) }))
            .collect();
        let labels: BTreeSet<String> = p.labels.map(|l| l.values.into_iter().map(|v| v.val).collect()).unwrap_or_default();
        let line = json!({
            "uri": uri,
            "authorDid": self.did,
            "text": p.text,
            "createdAt": p.created_at,
            "langs": p.langs,
            "reply": if root.is_some() || parent.is_some() { json!({ "root": root, "parent": parent }) } else { serde_json::Value::Null },
            "quote": quote.map(|q| json!({ "uri": q })),
            "links": links,
            "tags": tags,
            "labels": labels,
            "mentions": mentions,
        });
        self.x.posts.push((t, line.to_string()));
        true
    }

    fn subject(&mut self, kind: Kind, rkey: &str, data: &[u8]) -> bool {
        let Ok(r) = serde_ipld_dagcbor::from_slice::<SubjectRecord>(data) else { return false };
        let Some(uri) = r.subject.and_then(|s| s.uri) else { return false };
        if !is_post_uri(&uri) {
            return true; // a like or repost of a feed, list or labeler: not a post
        }
        let Some(t) = self.in_window(record_time(r.created_at.as_deref(), rkey, self.opts.now)) else { return true };
        let dst = did_of_uri(&uri).unwrap().to_string();
        self.x.events.push(RawEvent { kind, dst, time: t, subject: Some(uri) });
        true
    }

    fn follow(&mut self, rkey: &str, data: &[u8]) -> bool {
        let Ok(r) = serde_ipld_dagcbor::from_slice::<FollowRecord>(data) else { return false };
        let Some(dst) = r.subject.filter(|s| s.starts_with("did:")) else { return false };
        // Follows are never windowed; an undatable follow counts from the epoch.
        let t = record_time(r.created_at.as_deref(), rkey, self.opts.now).unwrap_or(0);
        self.x.events.push(RawEvent { kind: Kind::Follow, dst, time: t, subject: None });
        true
    }

    fn profile(&mut self, data: &[u8]) -> bool {
        let Ok(p) = serde_ipld_dagcbor::from_slice::<Profile>(data) else { return false };
        if p.labels.is_some_and(|l| l.values.iter().any(|v| v.val == "!no-unauthenticated")) {
            self.x.flags.push("no-unauthenticated".to_string());
        }
        true
    }
}

/// Read a CAR from `reader` and extract the repo of `expect_did`. The commit must name that
/// DID. With the `!no-unauthenticated` self-label on the profile, nothing is kept but the flag.
pub async fn extract<R: AsyncRead + Unpin + Send>(reader: R, expect_did: &str, opts: &Options) -> Result<RepoExtract> {
    let processor = if opts.likes { keep_with_likes } else { keep_without_likes };
    let driver = DriverBuilder::new()
        .with_mem_limit_mb(opts.mem_limit_mb)
        .with_block_processor(processor)
        .load_car(reader)
        .await
        .context("reading the CAR")?;
    let mut walk = Walk { did: expect_did, opts, x: RepoExtract { did: expect_did.to_string(), ..Default::default() } };
    match driver {
        Driver::Memory(commit, mut d) => {
            check_commit(&commit.did, expect_did)?;
            walk.x.rev = commit.rev.clone();
            while let Some(chunk) = d.next_chunk(1024).await.context("walking the repo")? {
                for Output { rkey, data, .. } in chunk {
                    walk.record(&rkey, &data);
                }
            }
        }
        Driver::Disk(paused) => {
            walk.x.spilled = true;
            std::fs::create_dir_all(&opts.spill_dir)?;
            let result = async {
                let store = DiskBuilder::new().open(opts.spill_dir.clone()).await.context("opening the spill store")?;
                let (commit, mut d) = paused.finish_loading(store).await.context("reading the CAR (spilled to disk)")?;
                check_commit(&commit.did, expect_did)?;
                walk.x.rev = commit.rev.clone();
                while let Some(chunk) = d.next_chunk(1024).await.context("walking the repo")? {
                    for Output { rkey, data, .. } in chunk {
                        walk.record(&rkey, &data);
                    }
                }
                anyhow::Ok(())
            }
            .await;
            let _ = std::fs::remove_dir_all(&opts.spill_dir);
            result?;
        }
    }
    let mut x = walk.x;
    if x.flags.iter().any(|f| f == "no-unauthenticated") {
        x.events.clear();
        x.posts.clear();
    }
    Ok(x)
}

fn check_commit(commit_did: &str, expect: &str) -> Result<()> {
    if commit_did != expect {
        bail!("the CAR's commit is for {commit_did}, not {expect}");
    }
    Ok(())
}

/// A short count of a repo's events by kind and by month, for reports.
pub fn summarise(x: &RepoExtract) -> (BTreeMap<&'static str, u64>, BTreeMap<Month, u64>) {
    let mut kinds = BTreeMap::new();
    let mut months = BTreeMap::new();
    for e in &x.events {
        *kinds.entry(e.kind.name()).or_default() += 1;
        *months.entry(Month::of(e.time)).or_default() += 1;
    }
    (kinds, months)
}

/// `extract` from a file on disk.
pub async fn extract_file(path: &Path, did: &str, opts: &Options) -> Result<(RepoExtract, u64)> {
    let f = tokio::fs::File::open(path).await.with_context(|| format!("opening {}", path.display()))?;
    let bytes = f.metadata().await?.len();
    let x = extract(tokio::io::BufReader::new(f), did, opts).await?;
    Ok((x, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris() {
        assert_eq!(did_of_uri("at://did:plc:abc/app.bsky.feed.post/3k"), Some("did:plc:abc"));
        assert_eq!(did_of_uri("at://someone.example/app.bsky.feed.post/3k"), None);
        assert!(is_post_uri("at://did:plc:abc/app.bsky.feed.post/3k"));
        assert!(!is_post_uri("at://did:plc:abc/app.bsky.feed.generator/x"));
        assert_eq!(domain_of("https://www.Example.com:443/a?b").as_deref(), Some("example.com"));
    }
}
