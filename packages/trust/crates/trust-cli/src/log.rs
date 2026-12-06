//! The event log under `data/trust/<label>/`.
//!
//! - `accounts.tsv`: `id<TAB>did`, ids from 0 in order of first sight; line n (from 1) is id n-1.
//! - `subjects.tsv`: `id<TAB>at-uri` for posts that received an event, ids from 1 (0 = none);
//!   line n is id n.
//! - `repos.tsv`: one row per repo done (the resume state), with a header line. A DID can have
//!   more than one row (an `unreachable` row, then the row of a later attempt); the last wins.
//! - `events/<yyyy-mm>.bin.zst`: fixed 20-byte little-endian records
//!   `src:u32 dst:u32 time:u32 subject:u32 kind:u8 pad[3]`, zstd-compressed, one frame
//!   appended per repo.
//! - `posts/<yyyy-mm>.jsonl.zst`: the fetched accounts' own posts, one frame per repo.
//!
//! A repo is committed all at once: the lengths of every file about to grow are written to
//! `.pending` first, and the row in `repos.tsv` goes last. If a run dies in between, the next
//! open truncates every file back to those lengths, so a repo is either wholly in the log or
//! not at all, and resuming never duplicates events.

use crate::time::Month;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

pub const RECORD_BYTES: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Kind {
    Reply = 1,
    Quote = 2,
    Repost = 3,
    Like = 4,
    Mention = 5,
    Follow = 6,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Reply, Kind::Quote, Kind::Repost, Kind::Like, Kind::Mention, Kind::Follow];
    pub fn from_u8(b: u8) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| *k as u8 == b)
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Reply => "reply",
            Kind::Quote => "quote",
            Kind::Repost => "repost",
            Kind::Like => "like",
            Kind::Mention => "mention",
            Kind::Follow => "follow",
        }
    }
}

/// One interaction, as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub src: u32,
    pub dst: u32,
    /// Unix seconds.
    pub time: u32,
    /// Interned post id in `subjects.tsv`, 0 = none.
    pub subject: u32,
    pub kind: Kind,
}

impl Event {
    pub fn encode(&self) -> [u8; RECORD_BYTES] {
        let mut b = [0u8; RECORD_BYTES];
        b[0..4].copy_from_slice(&self.src.to_le_bytes());
        b[4..8].copy_from_slice(&self.dst.to_le_bytes());
        b[8..12].copy_from_slice(&self.time.to_le_bytes());
        b[12..16].copy_from_slice(&self.subject.to_le_bytes());
        b[16] = self.kind as u8;
        b
    }
    pub fn decode(b: &[u8]) -> Result<Event> {
        if b.len() != RECORD_BYTES {
            bail!("an event record is {RECORD_BYTES} bytes, got {}", b.len());
        }
        let u = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let kind = Kind::from_u8(b[16]).with_context(|| format!("unknown event kind {}", b[16]))?;
        Ok(Event { src: u(0), dst: u(4), time: u(8), subject: u(12), kind })
    }
}

/// An event as extracted, before interning.
#[derive(Clone, Debug, PartialEq)]
pub struct RawEvent {
    pub kind: Kind,
    pub dst: String,
    pub time: i64,
    pub subject: Option<String>,
}

/// Everything taken from one repo.
#[derive(Clone, Debug, Default)]
pub struct RepoExtract {
    pub did: String,
    pub rev: String,
    /// Records seen, by collection (likes are counted even when skipped).
    pub records: BTreeMap<String, u64>,
    pub events: Vec<RawEvent>,
    /// (time, JSON line) for each kept post.
    pub posts: Vec<(i64, String)>,
    /// `no-unauthenticated` when the profile carries that self-label.
    pub flags: Vec<String>,
    /// Events and posts dropped for being older than the lookback or in the future.
    pub out_of_window: u64,
    /// Records whose body could not be decoded.
    pub undecodable: u64,
    /// The CAR was too big for memory and was spilled to a temporary on-disk store.
    pub spilled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepoRow {
    pub did: String,
    /// The PDS it came from, or `file:<name>` for `trust extract`.
    pub pds: String,
    pub rev: String,
    pub fetched_at: i64,
    pub bytes: u64,
    /// `ok`, `too-big`, `not-found`, `excluded-label` (the profile's `!no-unauthenticated`), or
    /// `unreachable` (its host failed at the connection level; not settled: asked for again
    /// after `fetch.retryUnreachableAfterHours`, counted from `fetched_at`, the time it failed).
    pub status: String,
    pub handle: String,
    pub flags: Vec<String>,
    pub records: BTreeMap<String, u64>,
    pub events: u64,
    pub posts: u64,
}

const REPOS_HEADER: &str = "did\tpds\trev\tfetchedAt\tbytes\tstatus\thandle\tflags\trecords\tevents\tposts";

fn dash(s: &str) -> &str {
    if s.is_empty() { "-" } else { s }
}
fn undash(s: &str) -> String {
    if s == "-" { String::new() } else { s.to_string() }
}

impl RepoRow {
    pub fn to_line(&self) -> String {
        let records = self.records.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",");
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.did,
            dash(&self.pds),
            dash(&self.rev),
            crate::time::iso(self.fetched_at),
            self.bytes,
            self.status,
            dash(&self.handle),
            dash(&self.flags.join(",")),
            dash(&records),
            self.events,
            self.posts
        )
    }
    pub fn parse(line: &str) -> Result<RepoRow> {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 11 {
            bail!("repos.tsv: expected 11 columns, got {}", f.len());
        }
        let records = undash(f[8])
            .split(',')
            .filter(|s| !s.is_empty())
            .filter_map(|kv| kv.split_once('=').and_then(|(k, v)| Some((k.to_string(), v.parse().ok()?))))
            .collect();
        Ok(RepoRow {
            did: f[0].to_string(),
            pds: undash(f[1]),
            rev: undash(f[2]),
            fetched_at: crate::time::parse_datetime(f[3]).unwrap_or(0),
            bytes: f[4].parse().unwrap_or(0),
            status: f[5].to_string(),
            handle: undash(f[6]),
            flags: undash(f[7]).split(',').filter(|s| !s.is_empty()).map(String::from).collect(),
            records,
            events: f[9].parse().unwrap_or(0),
            posts: f[10].parse().unwrap_or(0),
        })
    }
    /// The account's own data is in the log (its outgoing edges are measured).
    pub fn fetched(&self) -> bool {
        self.status == "ok"
    }
    /// Asking again would not help (too big, gone, or excluded by its own label).
    pub fn settled(&self) -> bool {
        matches!(self.status.as_str(), "ok" | "too-big" | "not-found" | "excluded-label")
    }
    /// Recorded `unreachable` less than `retry_secs` before `now`: not to be asked for yet.
    pub fn waiting(&self, now: i64, retry_secs: i64) -> bool {
        self.status == "unreachable" && now < self.fetched_at.saturating_add(retry_secs)
    }
}

/// Strings to dense ids, in order of first sight.
#[derive(Debug, Default)]
pub struct Interner {
    ids: HashMap<String, u32>,
    list: Vec<String>,
    /// The first id (0 for accounts, 1 for subjects).
    base: u32,
    /// How many are already on disk.
    persisted: usize,
}

impl Interner {
    fn new(base: u32) -> Self {
        Interner { base, ..Default::default() }
    }
    pub fn get(&self, s: &str) -> Option<u32> {
        self.ids.get(s).copied()
    }
    pub fn intern(&mut self, s: &str) -> u32 {
        if let Some(&id) = self.ids.get(s) {
            return id;
        }
        let id = self.base + self.list.len() as u32;
        self.ids.insert(s.to_string(), id);
        self.list.push(s.to_string());
        id
    }
    pub fn name(&self, id: u32) -> Option<&str> {
        id.checked_sub(self.base).and_then(|i| self.list.get(i as usize)).map(String::as_str)
    }
    pub fn len(&self) -> usize {
        self.list.len()
    }
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
    /// One past the largest id.
    pub fn end(&self) -> u32 {
        self.base + self.list.len() as u32
    }
    fn load(path: &Path, base: u32) -> Result<Interner> {
        let mut it = Interner::new(base);
        if !path.exists() {
            return Ok(it);
        }
        for (n, line) in BufReader::new(File::open(path)?).lines().enumerate() {
            let line = line?;
            let (id, value) = line.split_once('\t').with_context(|| format!("{}: line {} has no tab", path.display(), n + 1))?;
            let id: u32 = id.parse().with_context(|| format!("{}: line {}", path.display(), n + 1))?;
            if id != base + n as u32 {
                bail!("{}: line {} has id {id}, expected {}", path.display(), n + 1, base + n as u32);
            }
            it.intern(value);
        }
        it.persisted = it.list.len();
        Ok(it)
    }
    fn unpersisted(&self) -> String {
        let mut s = String::new();
        for (i, v) in self.list.iter().enumerate().skip(self.persisted) {
            s.push_str(&format!("{}\t{}\n", self.base + i as u32, v));
        }
        s
    }
}

pub struct Log {
    pub dir: PathBuf,
    pub accounts: Interner,
    pub subjects: Interner,
    pub repos: BTreeMap<String, RepoRow>,
}

pub struct CommitStats {
    pub events: u64,
    pub posts: u64,
}

impl Log {
    pub fn open(dir: &Path) -> Result<Log> {
        fs::create_dir_all(dir.join("events")).with_context(|| format!("creating {}", dir.display()))?;
        fs::create_dir_all(dir.join("posts"))?;
        recover(dir)?;
        let accounts = Interner::load(&dir.join("accounts.tsv"), 0)?;
        let subjects = Interner::load(&dir.join("subjects.tsv"), 1)?;
        let mut repos = BTreeMap::new();
        let rp = dir.join("repos.tsv");
        if rp.exists() {
            for line in BufReader::new(File::open(&rp)?).lines() {
                let line = line?;
                if line.is_empty() || line.starts_with("did\t") {
                    continue;
                }
                let row = RepoRow::parse(&line)?;
                repos.insert(row.did.clone(), row);
            }
        }
        Ok(Log { dir: dir.to_path_buf(), accounts, subjects, repos })
    }

    /// Open a log that must already exist (for solve and frontier).
    pub fn open_existing(dir: &Path) -> Result<Log> {
        if !dir.join("accounts.tsv").exists() {
            bail!("{}: no accounts.tsv; is this a trust log? (fetch or extract into it first)", dir.display());
        }
        Log::open(dir)
    }

    pub fn event_path(&self, m: Month) -> PathBuf {
        self.dir.join("events").join(format!("{m}.bin.zst"))
    }
    pub fn post_path(&self, m: Month) -> PathBuf {
        self.dir.join("posts").join(format!("{m}.jsonl.zst"))
    }

    /// Months that have an event file, ascending.
    pub fn months(&self) -> Result<Vec<Month>> {
        let mut out = vec![];
        for e in fs::read_dir(self.dir.join("events"))? {
            let name = e?.file_name().to_string_lossy().to_string();
            if let Some(m) = name.strip_suffix(".bin.zst").and_then(Month::parse) {
                out.push(m);
            }
        }
        out.sort();
        Ok(out)
    }

    pub fn read_events(&self, m: Month) -> Result<Vec<Event>> {
        let p = self.event_path(m);
        if !p.exists() {
            return Ok(vec![]);
        }
        let mut bytes = vec![];
        zstd::stream::read::Decoder::new(File::open(&p)?)?
            .read_to_end(&mut bytes)
            .with_context(|| format!("decompressing {}", p.display()))?;
        if bytes.len() % RECORD_BYTES != 0 {
            bail!("{}: {} bytes is not a whole number of records", p.display(), bytes.len());
        }
        bytes.chunks_exact(RECORD_BYTES).map(Event::decode).collect()
    }

    pub fn read_posts(&self, m: Month) -> Result<Vec<String>> {
        let p = self.post_path(m);
        if !p.exists() {
            return Ok(vec![]);
        }
        let mut s = String::new();
        zstd::stream::read::Decoder::new(File::open(&p)?)?.read_to_string(&mut s)?;
        Ok(s.lines().map(String::from).collect())
    }

    /// Add a repo's events and posts and its row, all or nothing (see the module docs).
    pub fn commit(&mut self, x: &RepoExtract, mut row: RepoRow) -> Result<CommitStats> {
        let src = self.accounts.intern(&x.did);
        let mut by_month: BTreeMap<Month, Vec<u8>> = BTreeMap::new();
        for e in &x.events {
            let ev = Event {
                src,
                dst: self.accounts.intern(&e.dst),
                time: e.time.clamp(0, u32::MAX as i64) as u32,
                subject: e.subject.as_deref().map(|s| self.subjects.intern(s)).unwrap_or(0),
                kind: e.kind,
            };
            by_month.entry(Month::of(e.time)).or_default().extend_from_slice(&ev.encode());
        }
        let mut posts_by_month: BTreeMap<Month, String> = BTreeMap::new();
        for (t, line) in &x.posts {
            let s = posts_by_month.entry(Month::of(*t)).or_default();
            s.push_str(line);
            s.push('\n');
        }
        row.events = x.events.len() as u64;
        row.posts = x.posts.len() as u64;

        let mut appends: Vec<(PathBuf, Vec<u8>)> = vec![];
        let acc = self.accounts.unpersisted();
        if !acc.is_empty() {
            appends.push((self.dir.join("accounts.tsv"), acc.into_bytes()));
        }
        let sub = self.subjects.unpersisted();
        if !sub.is_empty() {
            appends.push((self.dir.join("subjects.tsv"), sub.into_bytes()));
        }
        for (m, bytes) in &by_month {
            appends.push((self.event_path(*m), zstd::encode_all(bytes.as_slice(), 9)?));
        }
        for (m, text) in &posts_by_month {
            appends.push((self.post_path(*m), zstd::encode_all(text.as_bytes(), 9)?));
        }
        let rp = self.dir.join("repos.tsv");
        let mut tail = String::new();
        if !rp.exists() || fs::metadata(&rp)?.len() == 0 {
            tail.push_str(REPOS_HEADER);
            tail.push('\n');
        }
        tail.push_str(&row.to_line());
        tail.push('\n');
        appends.push((rp, tail.into_bytes()));

        // The journal: each file's length before this commit (-1: it did not exist).
        let mut journal = String::new();
        for (p, _) in &appends {
            let len = if p.exists() { fs::metadata(p)?.len() as i64 } else { -1 };
            journal.push_str(&format!("{len}\t{}\n", p.display()));
        }
        let jp = self.dir.join(".pending");
        {
            let mut f = File::create(&jp)?;
            f.write_all(journal.as_bytes())?;
            f.sync_all()?;
        }
        for (p, bytes) in &appends {
            let mut f = OpenOptions::new().create(true).append(true).open(p).with_context(|| format!("appending to {}", p.display()))?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        fs::remove_file(&jp)?;
        self.accounts.persisted = self.accounts.len();
        self.subjects.persisted = self.subjects.len();
        let stats = CommitStats { events: row.events, posts: row.posts };
        self.repos.insert(row.did.clone(), row);
        Ok(stats)
    }
}

/// Undo a half-written commit (see the module docs).
fn recover(dir: &Path) -> Result<()> {
    let jp = dir.join(".pending");
    if !jp.exists() {
        return Ok(());
    }
    let text = fs::read_to_string(&jp)?;
    let mut undone = 0;
    for line in text.lines() {
        let Some((len, path)) = line.split_once('\t') else { continue };
        let len: i64 = len.parse().context(".pending: bad length")?;
        let p = PathBuf::from(path);
        if !p.exists() {
            continue;
        }
        if len < 0 {
            fs::remove_file(&p)?;
        } else if fs::metadata(&p)?.len() as i64 > len {
            OpenOptions::new().write(true).open(&p)?.set_len(len as u64)?;
        } else {
            continue;
        }
        undone += 1;
    }
    fs::remove_file(&jp)?;
    eprintln!("trust: an interrupted commit was rolled back ({undone} files restored)");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_20_bytes_and_round_trips() {
        let e = Event { src: 1, dst: 0xDEAD_BEEF, time: 1_767_225_600, subject: 42, kind: Kind::Quote };
        let b = e.encode();
        assert_eq!(b.len(), 20);
        assert_eq!(&b[0..4], &[1, 0, 0, 0]);
        assert_eq!(&b[4..8], &[0xEF, 0xBE, 0xAD, 0xDE]);
        assert_eq!(b[16], 2);
        assert_eq!(&b[17..20], &[0, 0, 0]);
        assert_eq!(Event::decode(&b).unwrap(), e);
        for k in Kind::ALL {
            let e = Event { kind: k, ..e };
            assert_eq!(Event::decode(&e.encode()).unwrap(), e);
        }
        let mut bad = b;
        bad[16] = 99;
        assert!(Event::decode(&bad).is_err());
        assert!(Event::decode(&b[..19]).is_err());
    }

    #[test]
    fn repo_rows_round_trip() {
        let mut records = BTreeMap::new();
        records.insert("app.bsky.feed.post".to_string(), 12);
        records.insert("app.bsky.feed.like".to_string(), 3);
        let r = RepoRow {
            did: "did:plc:abc".into(),
            pds: "https://pds.example".into(),
            rev: "3kabc".into(),
            fetched_at: 1_700_000_000,
            bytes: 1234,
            status: "ok".into(),
            handle: String::new(),
            flags: vec![],
            records,
            events: 5,
            posts: 6,
        };
        assert_eq!(RepoRow::parse(&r.to_line()).unwrap(), r);
    }

    #[test]
    fn a_repos_tsv_written_before_unreachable_existed_still_loads() {
        // Rows exactly as the first version of `fetch` wrote them, then rows from this one: an
        // unreachable row, and an unreachable row overtaken by a later successful fetch.
        let dir = std::env::temp_dir().join(format!("trust-log-old-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = "\
did\tpds\trev\tfetchedAt\tbytes\tstatus\thandle\tflags\trecords\tevents\tposts
did:plc:aaa\thttps://pds.example\t3kaaa\t2026-12-01T10:00:00Z\t1234\tok\ta.test\t-\tapp.bsky.feed.post=3\t5\t3
did:plc:bbb\thttps://pds.example\t-\t2026-12-01T10:00:01Z\t0\tnot-found\t-\tRepoNotFound\t-\t0\t0
did:plc:ccc\thttps://pds.example\t-\t2026-12-01T10:00:02Z\t300000000\ttoo-big\tc.test\t-\t-\t0\t0
did:plc:ddd\thttps://pds.example\t3kddd\t2026-12-01T10:00:03Z\t10\texcluded-label\t-\tno-unauthenticated\t-\t0\t0
did:plc:eee\thttps://self.example\t-\t2026-12-01T10:00:04Z\t0\tunreachable\t-\trefused\t-\t0\t0
did:plc:fff\thttps://self.example\t-\t2026-12-01T10:00:05Z\t0\tunreachable\t-\thost-down\t-\t0\t0
did:plc:fff\thttps://self.example\t3kfff\t2026-12-03T10:00:00Z\t99\tok\tf.test\t-\t-\t1\t0
";
        fs::write(dir.join("repos.tsv"), old).unwrap();
        let log = Log::open(&dir).unwrap();
        assert_eq!(log.repos.len(), 6);
        let st = |d: &str| (log.repos[d].status.as_str(), log.repos[d].settled(), log.repos[d].fetched());
        assert_eq!(st("did:plc:aaa"), ("ok", true, true));
        assert_eq!(st("did:plc:bbb"), ("not-found", true, false));
        assert_eq!(st("did:plc:ccc"), ("too-big", true, false));
        assert_eq!(st("did:plc:ddd"), ("excluded-label", true, false));
        assert_eq!(st("did:plc:eee"), ("unreachable", false, false));
        assert_eq!(st("did:plc:fff"), ("ok", true, true), "the later row wins");
        let e = &log.repos["did:plc:eee"];
        let t = crate::time::parse_datetime("2026-12-01T10:00:04Z").unwrap();
        assert!(e.waiting(t + 3600, 24 * 3600));
        assert!(!e.waiting(t + 24 * 3600, 24 * 3600), "asked for again after the hours");
        assert!(!log.repos["did:plc:aaa"].waiting(t, 24 * 3600), "only unreachable rows wait");
        let _ = fs::remove_dir_all(&dir);
    }
}
