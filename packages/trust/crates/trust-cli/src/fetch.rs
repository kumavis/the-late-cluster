//! `trust fetch`: resolve each DID's PDS, download its repo with `com.atproto.sync.getRepo`,
//! extract it while it streams in, and discard the CAR.
//!
//! Politeness is the scraper's (packages/scraper/README.md, "Politeness"): a generic
//! User-Agent, read-only and unauthenticated requests, at most `perHostConcurrency` requests in
//! flight per host and `minIntervalMs` between request starts on a host, retries on 429, 5xx
//! and network errors with exponential backoff that honours `retry-after` and
//! `ratelimit-reset`, a hard budget of repos per run, and a size ceiling per repo.
//!
//! Dead hosts fail fast. A connection-level failure (DNS, refused, reset, TLS, a connect
//! timeout of `connectTimeoutMs`, or no answer at all within `timeoutMs`) is retried only
//! `connectRetries` times; then the host is marked down for the rest of the run (the client
//! lives as long as the run, every round of a crawl included), every other repo on it is
//! skipped without a request, and each is recorded `unreachable` in `repos.tsv`, to be asked
//! for again after `retryUnreachableAfterHours`. The PLC directory is never marked down.

use crate::config::{Config, check_user_agent};
use crate::extract::{self, Options as ExtractOptions};
use crate::log::{Log, RepoExtract, RepoRow};
use anyhow::{Context, Result, anyhow};
use futures_util::{StreamExt, TryStreamExt};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context as TaskContext, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Per-host limits: a semaphore for requests in flight, and the earliest next start.
struct Host {
    slots: Arc<Semaphore>,
    next_start: tokio::sync::Mutex<Instant>,
}

pub struct Http {
    client: reqwest::Client,
    hosts: Mutex<HashMap<String, Arc<Host>>>,
    per_host: usize,
    min_interval: Duration,
    max_retries: u32,
    connect_retries: u32,
    backoff_base: Duration,
    /// The PLC directory's host: never marked down (its failure is ours, not an account's).
    plc_host: String,
    /// Hosts that failed at the connection level in this run, with why.
    down: Mutex<BTreeMap<String, &'static str>>,
    pub requests: AtomicU64,
}

#[derive(Debug)]
pub enum FetchError {
    /// A definite answer that asking again will not change (status, XRPC error name).
    Gone(u16, String),
    TooBig(u64),
    /// The host failed at the connection level, now or earlier in this run (the reason, or
    /// `host-down` when the request was never made).
    Unreachable(&'static str, String),
    Other(anyhow::Error),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Gone(s, e) => write!(f, "HTTP {s} {e}"),
            FetchError::TooBig(n) => write!(f, "over the size ceiling at {n} bytes"),
            FetchError::Unreachable(why, e) => write!(f, "unreachable ({why}): {e}"),
            FetchError::Other(e) => write!(f, "{e:#}"),
        }
    }
}

impl From<anyhow::Error> for FetchError {
    fn from(e: anyhow::Error) -> Self {
        FetchError::Other(e)
    }
}

pub fn host_of(url: &str) -> String {
    url.split_once("://").map(|x| x.1).unwrap_or(url).split(['/', '?']).next().unwrap_or("").to_lowercase()
}

/// Why a request failed at the connection level, or None when it did not (an answer came, or
/// the failure was later than the connection). `no-answer`: connected, but not one byte of a
/// response within the read timeout.
pub fn connect_failure(e: &reqwest::Error) -> Option<&'static str> {
    // The causes only: the top level's text holds the URL, and a host name can hold any word.
    let mut chain = String::new();
    let mut src: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(e);
    let mut io_kind = None;
    while let Some(x) = src {
        chain.push_str(&x.to_string().to_lowercase());
        chain.push(' ');
        if let Some(io) = x.downcast_ref::<std::io::Error>() {
            io_kind = io_kind.or(Some(io.kind()));
        }
        src = x.source();
    }
    use std::io::ErrorKind as K;
    let tls = || chain.contains("certificate") || chain.contains("handshake") || chain.contains("tls");
    let dns = || chain.contains("dns error") || chain.contains("failed to lookup") || chain.contains("name or service not known");
    match io_kind {
        Some(K::ConnectionRefused) => return Some("refused"),
        Some(K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe | K::NotConnected) => return Some("reset"),
        _ => {}
    }
    if e.is_connect() {
        return Some(if dns() {
            "dns"
        } else if e.is_timeout() || chain.contains("timed out") {
            "connect-timeout"
        } else if tls() {
            "tls"
        } else {
            "connect"
        });
    }
    if e.is_timeout() {
        return Some("no-answer");
    }
    None
}

/// Seconds to wait from `retry-after` (seconds) or `ratelimit-reset` (unix seconds).
fn wait_hint(h: &reqwest::header::HeaderMap) -> Option<Duration> {
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<i64>().ok());
    if let Some(s) = get("retry-after") {
        return Some(Duration::from_secs(s.clamp(0, 600) as u64));
    }
    if let Some(reset) = get("ratelimit-reset") {
        let now = crate::time::now();
        return Some(Duration::from_secs((reset - now).clamp(0, 600) as u64));
    }
    None
}

impl Http {
    pub fn new(cfg: &Config) -> Result<Http> {
        let ua = std::env::var("SCRAPER_USER_AGENT").unwrap_or_else(|_| cfg.fetch.user_agent.clone());
        check_user_agent(&ua)?;
        // reqwest reads HTTPS_PROXY / HTTP_PROXY / NO_PROXY itself; rustls-platform-verifier
        // reads the system store, and SSL_CERT_FILE / SSL_CERT_DIR when set.
        let client = reqwest::Client::builder()
            .user_agent(ua)
            .connect_timeout(Duration::from_millis(cfg.fetch.connect_timeout_ms.max(1)))
            .read_timeout(Duration::from_millis(cfg.fetch.timeout_ms))
            .build()
            .context("building the HTTP client")?;
        Ok(Http {
            client,
            hosts: Mutex::new(HashMap::new()),
            per_host: cfg.fetch.per_host_concurrency.max(1),
            min_interval: Duration::from_millis(cfg.fetch.min_interval_ms),
            max_retries: cfg.fetch.max_retries,
            connect_retries: cfg.fetch.connect_retries,
            backoff_base: Duration::from_millis(cfg.fetch.backoff_base_ms),
            plc_host: host_of(&cfg.fetch.plc_directory),
            down: Mutex::new(BTreeMap::new()),
            requests: AtomicU64::new(0),
        })
    }

    fn host(&self, url: &str) -> Arc<Host> {
        let mut hosts = self.hosts.lock().unwrap();
        hosts
            .entry(host_of(url))
            .or_insert_with(|| {
                Arc::new(Host { slots: Arc::new(Semaphore::new(self.per_host)), next_start: tokio::sync::Mutex::new(Instant::now()) })
            })
            .clone()
    }

    /// The hosts marked down in this run, with the first reason.
    pub fn down_hosts(&self) -> BTreeMap<String, &'static str> {
        self.down.lock().unwrap().clone()
    }

    fn is_down(&self, host: &str) -> bool {
        self.down.lock().unwrap().contains_key(host)
    }

    /// GET with the politeness rules. On success the host slot is held until the returned
    /// permit is dropped, so a streamed body counts against the host's concurrency.
    pub async fn get(&self, url: &str) -> Result<(reqwest::Response, OwnedSemaphorePermit), FetchError> {
        let name = host_of(url);
        let host = self.host(url);
        let mut attempt = 0;
        let mut connect_fails = 0;
        loop {
            if self.is_down(&name) {
                return Err(FetchError::Unreachable("host-down", "skipped: the host failed earlier in this run".into()));
            }
            let permit = host.slots.clone().acquire_owned().await.map_err(|e| anyhow!(e))?;
            if self.is_down(&name) {
                return Err(FetchError::Unreachable("host-down", "skipped: the host failed earlier in this run".into()));
            }
            {
                let mut next = host.next_start.lock().await;
                let now = Instant::now();
                if *next > now {
                    tokio::time::sleep(*next - now).await;
                }
                *next = Instant::now() + self.min_interval;
            }
            self.requests.fetch_add(1, Ordering::Relaxed);
            let backoff = self.backoff_base * 2u32.saturating_pow(attempt);
            let mut connect: Option<&'static str> = None;
            let (wait, err) = match self.client.get(url).send().await {
                Ok(r) if r.status().is_success() => {
                    // Pause the host early when the server says the budget is nearly spent.
                    let remaining =
                        r.headers().get("ratelimit-remaining").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok());
                    if remaining.is_some_and(|x| x <= 1)
                        && let Some(w) = wait_hint(r.headers())
                    {
                        *host.next_start.lock().await = Instant::now() + w;
                    }
                    return Ok((r, permit));
                }
                Ok(r) if r.status().as_u16() == 429 || r.status().is_server_error() => {
                    let w = wait_hint(r.headers()).unwrap_or(backoff).max(backoff.min(Duration::from_secs(1)));
                    (w, anyhow!("HTTP {} from {}", r.status().as_u16(), host_of(url)))
                }
                Ok(r) => {
                    let status = r.status().as_u16();
                    let body = r.text().await.unwrap_or_default();
                    let name = serde_json::from_str::<serde_json::Value>(&body)
                        .ok()
                        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(String::from))
                        .unwrap_or_default();
                    return Err(FetchError::Gone(status, name));
                }
                Err(e) => {
                    connect = connect_failure(&e);
                    (backoff, anyhow!(e).context(format!("GET {}", host_of(url))))
                }
            };
            drop(permit);
            attempt += 1;
            if let Some(why) = connect {
                connect_fails += 1;
                if connect_fails > self.connect_retries || attempt > self.max_retries {
                    let n = connect_fails - 1;
                    let err = err.context(format!("a connection-level failure ({why}), gave up after {n} retries"));
                    if name == self.plc_host {
                        return Err(FetchError::Other(err));
                    }
                    self.down.lock().unwrap().entry(name).or_insert(why);
                    return Err(FetchError::Unreachable(why, format!("{err:#}")));
                }
            } else if attempt > self.max_retries {
                return Err(FetchError::Other(err.context(format!("gave up after {} retries", self.max_retries))));
            }
            tokio::time::sleep(wait).await;
        }
    }

    pub async fn get_json(&self, url: &str) -> Result<serde_json::Value, FetchError> {
        let (r, _permit) = self.get(url).await?;
        let text = r.text().await.map_err(|e| anyhow!(e))?;
        Ok(serde_json::from_str(&text).map_err(|e| anyhow!(e).context(format!("JSON from {}", host_of(url))))?)
    }
}

/// The PDS and handle from a DID document.
pub fn pds_from_doc(doc: &serde_json::Value) -> Option<(String, String)> {
    let pds = doc.get("service")?.as_array()?.iter().find(|s| {
        s.get("id").and_then(|i| i.as_str()).is_some_and(|i| i.ends_with("#atproto_pds"))
            && s.get("type").and_then(|t| t.as_str()) == Some("AtprotoPersonalDataServer")
    })?;
    let endpoint = pds.get("serviceEndpoint")?.as_str()?.trim_end_matches('/').to_string();
    let handle = doc
        .get("alsoKnownAs")
        .and_then(|a| a.as_array())
        .and_then(|a| a.iter().filter_map(|x| x.as_str()).find_map(|x| x.strip_prefix("at://")))
        .unwrap_or("")
        .to_lowercase();
    Some((endpoint, handle))
}

/// The URL of a DID's document: plc.directory, or did:web's well-known path.
pub fn did_doc_url(did: &str, plc: &str) -> Result<String> {
    if did.starts_with("did:plc:") {
        Ok(format!("{}/{did}", plc.trim_end_matches('/')))
    } else if let Some(host) = did.strip_prefix("did:web:") {
        if host.contains(':') && !host.contains("%3A") {
            return Err(anyhow!("{did}: did:web with a path is not supported"));
        }
        Ok(format!("https://{}/.well-known/did.json", host.replace("%3A", ":")))
    } else {
        Err(anyhow!("{did}: unsupported DID method"))
    }
}

/// An AsyncRead that counts bytes and fails past a ceiling.
struct Counted<R> {
    inner: R,
    seen: Arc<AtomicU64>,
    limit: u64,
}

impl<R: AsyncRead + Unpin> AsyncRead for Counted<R> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let r = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &r {
            let n = (buf.filled().len() - before) as u64;
            let total = self.seen.fetch_add(n, Ordering::Relaxed) + n;
            if total > self.limit {
                return Poll::Ready(Err(std::io::Error::other(TOO_BIG)));
            }
        }
        r
    }
}

const TOO_BIG: &str = "repo over the size ceiling";

pub struct Outcome {
    pub row: RepoRow,
    pub extract: Option<RepoExtract>,
    pub seconds: f64,
    pub error: Option<String>,
}

/// A definite "it is not there": 404, 410, or an XRPC `Repo…` error (RepoNotFound,
/// RepoTakendown, RepoDeactivated, RepoSuspended). Anything else (401, 403 from a proxy, ...)
/// is not recorded, so the next run asks again.
fn settles(status: u16, error: &str) -> bool {
    status == 404 || status == 410 || (status == 400 && error.starts_with("Repo"))
}

async fn fetch_one(
    http: &Http,
    cfg: &Config,
    did: &str,
    opts: &ExtractOptions,
    max_bytes: u64,
    excluded_handles: &BTreeSet<String>,
) -> Outcome {
    let started = Instant::now();
    let mut row = RepoRow {
        did: did.to_string(),
        pds: String::new(),
        rev: String::new(),
        fetched_at: crate::time::now(),
        bytes: 0,
        status: String::new(),
        handle: String::new(),
        flags: vec![],
        records: BTreeMap::new(),
        events: 0,
        posts: 0,
    };
    let done = |row: RepoRow, x: Option<RepoExtract>, err: Option<String>| Outcome {
        row,
        extract: x,
        seconds: started.elapsed().as_secs_f64(),
        error: err,
    };

    let doc_url = did_doc_url(did, &cfg.fetch.plc_directory);
    let doc = match &doc_url {
        Ok(u) => http.get_json(u).await,
        Err(e) => Err(FetchError::Other(anyhow!("{e:#}"))),
    };
    let (pds, handle) = match doc {
        Ok(d) => match pds_from_doc(&d) {
            Some(x) => x,
            None => {
                row.status = "not-found".into();
                row.flags.push("no-pds".into());
                return done(row, None, Some("no PDS in the DID document".into()));
            }
        },
        Err(FetchError::Gone(s, e)) if settles(s, &e) => {
            row.status = "not-found".into();
            row.flags.push(format!("did-{s}"));
            return done(row, None, Some(format!("DID document: HTTP {s} {e}")));
        }
        Err(FetchError::Unreachable(why, e)) => {
            // A did:web host (the PLC directory is never marked down).
            row.status = "unreachable".into();
            row.pds = doc_url.ok().map(|u| format!("https://{}", host_of(&u))).unwrap_or_default();
            row.flags.push(why.into());
            row.fetched_at = crate::time::now();
            return done(row, None, Some(format!("DID document: {e}")));
        }
        Err(e) => return done(row, None, Some(format!("DID document: {e}"))),
    };
    if !handle.is_empty() && excluded_handles.contains(&handle) {
        row.status = "excluded".into();
        return done(row, None, None);
    }
    row.pds = pds.clone();
    row.handle = handle;

    let url = format!("{pds}/xrpc/com.atproto.sync.getRepo?did={did}");
    let (resp, _permit) = match http.get(&url).await {
        Ok(x) => x,
        Err(FetchError::Gone(s, e)) if settles(s, &e) => {
            row.status = "not-found".into();
            row.flags.push(if e.is_empty() { format!("http-{s}") } else { e.clone() });
            return done(row, None, Some(format!("getRepo: HTTP {s} {e}")));
        }
        Err(FetchError::Unreachable(why, e)) => {
            row.status = "unreachable".into();
            row.flags.push(why.into());
            row.fetched_at = crate::time::now();
            return done(row, None, Some(format!("getRepo: {e}")));
        }
        Err(e) => return done(row, None, Some(format!("getRepo: {e}"))),
    };
    if let Some(len) = resp.content_length()
        && len > max_bytes
    {
        row.status = "too-big".into();
        row.bytes = len;
        return done(row, None, Some(format!("content-length {len} over the ceiling {max_bytes}")));
    }
    let seen = Arc::new(AtomicU64::new(0));
    let body = resp.bytes_stream().map_err(std::io::Error::other);
    let reader = Counted { inner: tokio_util::io::StreamReader::new(body), seen: seen.clone(), limit: max_bytes };
    let result = extract::extract(tokio::io::BufReader::with_capacity(1 << 16, reader), did, opts).await;
    row.bytes = seen.load(Ordering::Relaxed);
    match result {
        Ok(x) => {
            row.rev = x.rev.clone();
            row.records = x.records.clone();
            row.flags.extend(x.flags.iter().cloned());
            if x.spilled {
                row.flags.push("spilled".into());
            }
            row.status = if x.flags.iter().any(|f| f == "no-unauthenticated") { "excluded-label".into() } else { "ok".into() };
            done(row, Some(x), None)
        }
        Err(e) if format!("{e:#}").contains(TOO_BIG) => {
            row.status = "too-big".into();
            done(row, None, Some(format!("over the ceiling of {max_bytes} bytes")))
        }
        Err(e) => done(row, None, Some(format!("{e:#}"))),
    }
}

pub struct FetchArgs {
    pub dids: Vec<String>,
    pub max_repos: usize,
    pub max_bytes: u64,
    pub since: i64,
    pub excluded: BTreeSet<String>,
    pub excluded_handles: BTreeSet<String>,
    /// The time to judge `unreachable` rows by (`fetch.retryUnreachableAfterHours`).
    pub now: i64,
}

/// What one fetch did.
#[derive(Clone, Debug, Default)]
pub struct FetchSummary {
    /// Repos asked for (the budget spent).
    pub attempted: usize,
    /// Failed and not recorded: the next run asks again.
    pub failed: usize,
    pub by_status: BTreeMap<String, usize>,
    pub over_budget: usize,
    /// Bytes downloaded, and the wall-clock seconds the fetch took.
    pub bytes: u64,
    pub seconds: f64,
    /// Repos recorded `unreachable` in this fetch.
    pub unreachable: Vec<String>,
    /// Hosts first marked down in this fetch.
    pub hosts_down: usize,
    /// Skipped: recorded unreachable less than `retryUnreachableAfterHours` ago.
    pub waiting: usize,
}

/// Fetch, extract and commit. Prints the pilot report.
pub async fn run(cfg: &Config, log: &mut Log, args: FetchArgs) -> Result<FetchSummary> {
    let http = Arc::new(Http::new(cfg)?);
    run_with(&http, cfg, log, args).await
}

/// As `run`, with a client shared across calls (the crawl keeps one, so each host's pacing
/// and request count carry over from round to round).
pub async fn run_with(http: &Arc<Http>, cfg: &Config, log: &mut Log, args: FetchArgs) -> Result<FetchSummary> {
    let started = Instant::now();
    let down_before = http.down_hosts().len();
    let retry = cfg.fetch.retry_unreachable_secs();
    let mut skipped_done = 0;
    let mut skipped_excluded = 0;
    let mut waiting = 0;
    let mut todo = vec![];
    for d in &args.dids {
        if args.excluded.contains(d) {
            skipped_excluded += 1;
        } else if log.repos.get(d).is_some_and(RepoRow::settled) {
            skipped_done += 1;
        } else if log.repos.get(d).is_some_and(|r| r.waiting(args.now, retry)) {
            waiting += 1;
        } else if !todo.contains(d) {
            todo.push(d.clone());
        }
    }
    let over_budget = todo.len().saturating_sub(args.max_repos);
    todo.truncate(args.max_repos);
    let attempted = todo.len();
    eprintln!(
        "fetch: {} to fetch ({} already done, {} excluded, {} over the budget of {}){}",
        todo.len(),
        skipped_done,
        skipped_excluded,
        over_budget,
        args.max_repos,
        if waiting > 0 {
            format!("; {waiting} unreachable within the last {} hours, not asked for again yet", cfg.fetch.retry_unreachable_after_hours)
        } else {
            String::new()
        }
    );

    let tmp = log.dir.join(".tmp");
    let base = ExtractOptions {
        likes: cfg.likes.enabled,
        since: args.since,
        now: crate::time::now(),
        mem_limit_mb: cfg.fetch.mem_limit_mb,
        spill_dir: tmp.clone(),
    };
    let cfg = Arc::new(cfg.clone());
    let handles = Arc::new(args.excluded_handles.clone());
    let mut stream = futures_util::stream::iter(todo.into_iter().enumerate())
        .map(|(i, did)| {
            let (http, cfg, handles) = (http.clone(), cfg.clone(), handles.clone());
            let opts = ExtractOptions { spill_dir: base.spill_dir.join(format!("{}-{i}", std::process::id())), ..base.clone() };
            let max = args.max_bytes;
            async move { fetch_one(&http, &cfg, &did, &opts, max, &handles).await }
        })
        .buffer_unordered(cfg.fetch.concurrency.max(1));

    let mut report = Report::default();
    let mut unreachable = vec![];
    while let Some(o) = stream.next().await {
        if o.row.status == "unreachable" {
            unreachable.push(o.row.did.clone());
        }
        match (&o.error, o.row.status.as_str()) {
            (_, "excluded") => {
                report.excluded += 1;
                continue;
            }
            (Some(_), "") => {
                report.add(&o, 0, 0);
                continue; // not settled: retried next run
            }
            _ => {}
        }
        let empty = RepoExtract { did: o.row.did.clone(), ..Default::default() };
        let x = match (&o.extract, o.row.status.as_str()) {
            (Some(x), "ok") => x,
            _ => &empty,
        };
        let stats = log.commit(x, o.row.clone()).context("committing to the log")?;
        report.add(&o, stats.events, stats.posts);
    }
    drop(stream);
    let _ = std::fs::remove_dir_all(&tmp);
    let hosts_down = http.down_hosts().len().saturating_sub(down_before);
    report.hosts_down = hosts_down;
    report.print(http.requests.load(Ordering::Relaxed), cfg.likes.enabled);
    write_unreachable(log, retry)?;
    Ok(FetchSummary {
        attempted,
        failed: report.failed,
        by_status: report.by_status.clone(),
        over_budget,
        bytes: report.bytes,
        seconds: started.elapsed().as_secs_f64(),
        unreachable,
        hosts_down,
        waiting,
    })
}

/// `<dir>/unreachable.tsv`, rewritten from `repos.tsv`: one line per host whose repos are
/// recorded unreachable now (a later successful fetch takes a repo off), with how many, why,
/// when last tried and when they will be asked for again. Host names stay in this file, in the
/// gitignored output folder, and out of the printed summaries: a self-hosted PDS's name can
/// identify a person.
pub fn write_unreachable(log: &Log, retry_secs: i64) -> Result<()> {
    let path = log.dir.join("unreachable.tsv");
    let mut by_host: BTreeMap<String, (usize, BTreeSet<String>, i64)> = BTreeMap::new();
    for r in log.repos.values().filter(|r| r.status == "unreachable") {
        let host = if r.pds.is_empty() { "-".to_string() } else { host_of(&r.pds) };
        let e = by_host.entry(host).or_default();
        e.0 += 1;
        e.1.extend(r.flags.iter().cloned());
        e.2 = e.2.max(r.fetched_at);
    }
    if by_host.is_empty() && !path.exists() {
        return Ok(());
    }
    let mut text = String::from("host\trepos\twhy\tlastTried\tretryAfter\n");
    for (host, (n, why, last)) in &by_host {
        let why = why.iter().map(String::as_str).collect::<Vec<_>>().join(",");
        text.push_str(&format!("{host}\t{n}\t{why}\t{}\t{}\n", crate::time::iso(*last), crate::time::iso(last.saturating_add(retry_secs))));
    }
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

#[derive(Default)]
struct Report {
    rows: Vec<String>,
    bytes: u64,
    seconds: f64,
    events: u64,
    posts: u64,
    records: BTreeMap<String, u64>,
    failed: usize,
    excluded: usize,
    by_status: BTreeMap<String, usize>,
    hosts_down: usize,
}

/// Short collection names for the report.
fn short(c: &str) -> &str {
    c.strip_prefix("app.bsky.").unwrap_or(c)
}

impl Report {
    fn add(&mut self, o: &Outcome, events: u64, posts: u64) {
        let status = if o.row.status.is_empty() { "failed" } else { o.row.status.as_str() };
        *self.by_status.entry(status.to_string()).or_default() += 1;
        if o.row.status.is_empty() {
            self.failed += 1;
        }
        self.bytes += o.row.bytes;
        self.seconds += o.seconds;
        self.events += events;
        self.posts += posts;
        for (k, v) in &o.row.records {
            *self.records.entry(k.clone()).or_default() += v;
        }
        let mut recs: Vec<(&String, &u64)> = o.row.records.iter().collect();
        recs.sort_by(|a, b| b.1.cmp(a.1));
        let recs = recs.iter().take(6).map(|(k, v)| format!("{}={v}", short(k))).collect::<Vec<_>>().join(" ");
        self.rows.push(format!(
            "{}\t{}\t{}\t{:.1}\t{}\t{}\t{}\t{}{}",
            o.row.did,
            host_of(&o.row.pds),
            o.row.bytes,
            o.seconds,
            status,
            events,
            posts,
            recs,
            o.error.as_ref().map(|e| format!("\t({e})")).unwrap_or_default()
        ));
    }

    fn print(&self, requests: u64, likes: bool) {
        println!("did\thost\tbytes\tseconds\tstatus\tevents\tposts\trecords");
        for r in &self.rows {
            println!("{r}");
        }
        let records = self.records.iter().map(|(k, v)| format!("{}={v}", short(k))).collect::<Vec<_>>().join(" ");
        let statuses = self.by_status.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
        // Counts only: a self-hosted PDS's name can identify a person (the names are in
        // <dir>/unreachable.tsv).
        let down = if self.hosts_down > 0 {
            format!(", {} host{} unreachable (see unreachable.tsv)", self.hosts_down, if self.hosts_down == 1 { "" } else { "s" })
        } else {
            String::new()
        };
        println!(
            "total: {} repos ({statuses}){down}, {} excluded, {:.1} MB, {:.1} repo-seconds, {} requests; {} events kept, {} posts kept",
            self.rows.len(),
            self.excluded,
            self.bytes as f64 / 1e6,
            self.seconds,
            requests,
            self.events,
            self.posts
        );
        println!("records seen: {records}");
        if !likes {
            println!("likes: off (config likes.enabled); like records were counted, never read");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn did_documents() {
        let doc = serde_json::json!({
            "id": "did:plc:abc",
            "alsoKnownAs": ["at://Someone.example"],
            "service": [
                { "id": "#atproto_labeler", "type": "AtprotoLabeler", "serviceEndpoint": "https://labeler.example" },
                { "id": "#atproto_pds", "type": "AtprotoPersonalDataServer", "serviceEndpoint": "https://pds.example/" }
            ]
        });
        assert_eq!(pds_from_doc(&doc), Some(("https://pds.example".to_string(), "someone.example".to_string())));
        assert_eq!(pds_from_doc(&serde_json::json!({ "service": [] })), None);
        assert_eq!(did_doc_url("did:plc:abc", "https://plc.directory/").unwrap(), "https://plc.directory/did:plc:abc");
        assert_eq!(did_doc_url("did:web:example.com", "x").unwrap(), "https://example.com/.well-known/did.json");
        assert_eq!(did_doc_url("did:web:localhost%3A8080", "x").unwrap(), "https://localhost:8080/.well-known/did.json");
        assert!(did_doc_url("did:key:z6M", "x").is_err());
        assert_eq!(host_of("https://Pds.Example:443/xrpc/x?y"), "pds.example:443");
    }

    #[test]
    fn rate_limit_hints() {
        let mut h = reqwest::header::HeaderMap::new();
        h.insert("retry-after", "7".parse().unwrap());
        assert_eq!(wait_hint(&h), Some(Duration::from_secs(7)));
        let mut h = reqwest::header::HeaderMap::new();
        h.insert("ratelimit-reset", (crate::time::now() + 30).to_string().parse().unwrap());
        let w = wait_hint(&h).unwrap();
        assert!(w >= Duration::from_secs(29) && w <= Duration::from_secs(30));
        assert_eq!(wait_hint(&reqwest::header::HeaderMap::new()), None);
    }
}
