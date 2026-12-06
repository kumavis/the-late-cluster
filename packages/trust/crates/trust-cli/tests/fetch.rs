//! `trust fetch` against a local stand-in for plc.directory and a PDS (plain HTTP on
//! 127.0.0.1): DID resolution, getRepo, a 429 with retry-after, a missing repo, the size
//! ceiling, the budget, resume, the User-Agent, and the pilot report; dead hosts (a closed port
//! and a host that never answers) and the crawl's stopping rules. No outside network.

mod support;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use support::*;

const A: &str = "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "did:plc:bbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "did:plc:cccccccccccccccccccccccc";
const G: &str = "did:plc:gggggggggggggggggggggggg"; // a big repo
const X: &str = "did:plc:xxxxxxxxxxxxxxxxxxxxxxxx"; // no DID document
const O: &str = "did:plc:oooooooooooooooooooooooo"; // on the opt-out list given to --exclude

#[derive(Default)]
struct Seen {
    requests: Vec<String>,
    agents: Vec<String>,
    throttled: bool,
}

fn serve(cars: BTreeMap<String, Vec<u8>>) -> (String, Arc<Mutex<Seen>>) {
    serve_with(cars, BTreeMap::new())
}

/// As `serve`, with some DIDs' documents naming another PDS endpoint.
fn serve_with(cars: BTreeMap<String, Vec<u8>>, endpoints: BTreeMap<String, String>) -> (String, Arc<Mutex<Seen>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Seen::default()));
    let (b, s) = (base.clone(), seen.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut agent = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.to_lowercase().starts_with("user-agent:") {
                    agent = line[11..].trim().to_string();
                }
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut seen = s.lock().unwrap();
            seen.requests.push(path.clone());
            seen.agents.push(agent);
            let (status, ctype, body, extra): (&str, &str, Vec<u8>, &str) = if let Some(did) = path.strip_prefix("/did:plc:") {
                let did = format!("did:plc:{did}");
                if did == X {
                    ("404 Not Found", "application/json", br#"{"message":"DID not registered"}"#.to_vec(), "")
                } else {
                    let doc = serde_json::json!({
                        "id": did, "alsoKnownAs": [format!("at://{}.test", &did[8..12])],
                        "service": [{ "id": "#atproto_pds", "type": "AtprotoPersonalDataServer",
                                      "serviceEndpoint": endpoints.get(&did).unwrap_or(&b) }]
                    });
                    ("200 OK", "application/json", doc.to_string().into_bytes(), "")
                }
            } else if let Some(did) = path.strip_prefix("/xrpc/com.atproto.sync.getRepo?did=") {
                if did == A && !seen.throttled {
                    seen.throttled = true;
                    ("429 Too Many Requests", "application/json", br#"{"error":"RateLimitExceeded"}"#.to_vec(), "retry-after: 0\r\n")
                } else if let Some(car) = cars.get(did) {
                    ("200 OK", "application/vnd.ipld.car", car.clone(), "")
                } else {
                    ("400 Bad Request", "application/json", br#"{"error":"RepoNotFound","message":"Could not find repo"}"#.to_vec(), "")
                }
            } else {
                ("404 Not Found", "text/plain", b"no".to_vec(), "")
            };
            drop(seen);
            // The big repo streams with no content-length, as PDSs do, so the ceiling is
            // enforced while reading, not from the header.
            let length = if path.ends_with(G) { String::new() } else { format!("content-length: {}\r\n", body.len()) };
            let head = format!("HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\n{length}connection: close\r\n{extra}\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
            let mut sink = [0u8; 1];
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(5)));
            let _ = stream.read(&mut sink);
        }
    });
    (base, seen)
}

fn config(dir: &std::path::Path, base: &str) -> PathBuf {
    config_with(dir, base, |_| {})
}

fn config_with(dir: &std::path::Path, base: &str, tweak: impl Fn(&mut serde_json::Value)) -> PathBuf {
    let committed = trust_cli::config::default_path();
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&committed).unwrap()).unwrap();
    v["fetch"]["plcDirectory"] = base.into();
    v["fetch"]["minIntervalMs"] = 0.into();
    v["fetch"]["backoffBaseMs"] = 10.into();
    // This test covers the switch turned off: like records are counted and never read.
    v["likes"]["enabled"] = false.into();
    v["optOut"]["path"] = committed.parent().unwrap().join("../../scraper/config/optout.json").to_str().unwrap().into();
    tweak(&mut v);
    let p = dir.join("trust.json");
    std::fs::write(&p, v.to_string()).unwrap();
    p
}

fn run(args: &[&str]) -> (i32, String, String) {
    run_at(args, None)
}

/// Run with the clock set (`TRUST_NOW`, unix seconds), or the real one.
fn run_at(args: &[&str], now: Option<i64>) -> (i32, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_trust"));
    cmd.env_remove("TRUST_NOW");
    if let Some(t) = now {
        cmd.env("TRUST_NOW", t.to_string());
    }
    let o = cmd
        .args(args)
        // the stand-in server is local: no proxy
        .env_remove("HTTPS_PROXY")
        .env_remove("https_proxy")
        .env_remove("HTTP_PROXY")
        .env_remove("http_proxy")
        .env_remove("ALL_PROXY")
        .env_remove("all_proxy")
        .env_remove("SCRAPER_USER_AGENT")
        .output()
        .unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
}

#[test]
fn fetch_resolves_downloads_extracts_and_resumes() {
    let dir = tempdir("fetch");
    let mut a = Repo::new(A);
    a.add("app.bsky.feed.post", "a1", mention("2026-01-10T00:00:00Z", "b", B));
    a.add("app.bsky.graph.follow", "f1", follow(B, "2026-01-01T00:00:00Z"));
    a.add("app.bsky.feed.like", "l1", like(&format!("at://{B}/app.bsky.feed.post/b1"), "2026-01-02T00:00:00Z"));
    let mut b = Repo::new(B);
    b.add("app.bsky.graph.follow", "f1", follow(A, "2026-01-01T00:00:00Z"));
    let mut g = Repo::new(G);
    for i in 0..300 {
        g.add("app.bsky.feed.post", &format!("p{i:03}"), map(post(&format!("{} {i}", "y".repeat(400)), "2026-01-01T00:00:00Z")));
    }
    let o = Repo::new(O);
    let cars: BTreeMap<String, Vec<u8>> = [&a, &b, &g, &o].iter().map(|r| (r.did.clone(), r.car())).collect();
    let (base, seen) = serve(cars);
    let cfg = config(&dir, &base);
    let out = dir.join("log");
    let dids = dir.join("dids.txt");
    std::fs::write(&dids, format!("{A}\n{B}\n{C}\n{G}\n{X}\n{O}\n")).unwrap();
    let optout = dir.join("optout.json");
    std::fs::write(&optout, format!(r#"{{ "accounts": ["{O}"] }}"#)).unwrap();
    let args = |max_repos: &str| {
        vec![
            "fetch".to_string(),
            "--dids".into(),
            dids.to_str().unwrap().into(),
            "--out".into(),
            out.to_str().unwrap().into(),
            "--config".into(),
            cfg.to_str().unwrap().into(),
            "--exclude".into(),
            optout.to_str().unwrap().into(),
            "--since".into(),
            "2025".into(),
            "--max-bytes".into(),
            "60000".into(),
            "--max-repos".into(),
            max_repos.into(),
        ]
    };
    let strs = |v: &Vec<String>| v.iter().map(String::as_str).collect::<Vec<_>>().join("\u{1}");

    // Budget of 2: only A and B.
    let a2 = args("2");
    let (code, stdout, stderr) = run(&strs(&a2).split('\u{1}').collect::<Vec<_>>());
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(stderr.contains("2 to fetch (0 already done, 1 excluded, 3 over the budget of 2)"), "{stderr}");
    assert!(stdout.contains("total: 2 repos (ok=2)"), "{stdout}");
    assert!(stdout.contains("likes: off"), "{stdout}");
    {
        let s = seen.lock().unwrap();
        assert!(s.throttled, "the 429 was served");
        assert_eq!(s.requests.iter().filter(|r| r.contains(&format!("getRepo?did={A}"))).count(), 2, "retried once after the 429");
        assert!(s.agents.iter().all(|a| a == "weekly-digest-scraper/0.1"), "{:?}", s.agents);
        assert!(!s.requests.iter().any(|r| r.contains(O)), "an excluded account is never requested");
    }
    let repos = std::fs::read_to_string(out.join("repos.tsv")).unwrap();
    let row_a = repos.lines().find(|l| l.starts_with(A)).unwrap();
    let f: Vec<&str> = row_a.split('\t').collect();
    assert_eq!(f[1], base);
    assert_eq!(f[2], a.rev);
    assert_eq!(f[5], "ok");
    assert_eq!(f[6], "aaaa.test");
    assert!(f[8].contains("app.bsky.feed.like=1"), "likes counted: {row_a}");
    assert_eq!(f[9], "2", "a mention and a follow, no like: {row_a}");

    // Everything else: C has no repo, G is over the ceiling, X has no DID document.
    let (code, stdout, stderr) = run(&strs(&args("20")).split('\u{1}').collect::<Vec<_>>());
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(stderr.contains("3 to fetch (2 already done, 1 excluded"), "{stderr}");
    assert!(stdout.contains("not-found=2") && stdout.contains("too-big=1"), "{stdout}");
    let repos = std::fs::read_to_string(out.join("repos.tsv")).unwrap();
    let status = |d: &str| repos.lines().find(|l| l.starts_with(d)).map(|l| l.split('\t').nth(5).unwrap().to_string());
    assert_eq!(status(C).as_deref(), Some("not-found"));
    assert_eq!(status(G).as_deref(), Some("too-big"));
    let g_bytes: u64 = repos.lines().find(|l| l.starts_with(G)).unwrap().split('\t').nth(4).unwrap().parse().unwrap();
    assert!(g_bytes > 60_000 && g_bytes < 130_000, "abandoned mid-download, at {g_bytes} bytes");
    assert_eq!(status(X).as_deref(), Some("not-found"));
    assert_eq!(status(O), None, "an excluded account leaves no row");

    // A third run asks for nothing.
    let before = seen.lock().unwrap().requests.len();
    let (code, _, stderr) = run(&strs(&args("20")).split('\u{1}').collect::<Vec<_>>());
    assert_eq!(code, 0);
    assert!(stderr.contains("0 to fetch (5 already done"), "{stderr}");
    assert_eq!(seen.lock().unwrap().requests.len(), before);
}

#[test]
fn crawl_widens_round_by_round_until_the_unfetched_share_is_small() {
    // A (the seed) follows B and C; B follows D; C and D follow A back. Round 1 fetches A,
    // round 2 its frontier (B, C), round 3 D; then nothing unfetched is left.
    const D: &str = "did:plc:dddddddddddddddddddddddd";
    let world = || {
        let mut a = Repo::new(A);
        a.add("app.bsky.graph.follow", "f1", follow(B, "2026-01-01T00:00:00Z"));
        a.add("app.bsky.graph.follow", "f2", follow(C, "2026-01-01T00:00:00Z"));
        let mut b = Repo::new(B);
        b.add("app.bsky.graph.follow", "f1", follow(D, "2026-01-02T00:00:00Z"));
        let mut c = Repo::new(C);
        c.add("app.bsky.graph.follow", "f1", follow(A, "2026-01-02T00:00:00Z"));
        let mut d = Repo::new(D);
        d.add("app.bsky.graph.follow", "f1", follow(A, "2026-01-03T00:00:00Z"));
        [a, b, c, d].iter().map(|r| (r.did.clone(), r.car())).collect::<BTreeMap<String, Vec<u8>>>()
    };
    let dir = tempdir("crawl");
    let (base, seen) = serve(world());
    // The share stop, off by default, still works when set.
    let cfg = config_with(&dir, &base, |v| v["frontier"]["stopShare"] = 0.05.into());
    let crawl = |out: &str, extra: &[&str]| {
        let mut a = vec!["crawl", "--dir", out, "--seeds", A, "--config", cfg.to_str().unwrap(), "--since", "2025"];
        a.extend_from_slice(extra);
        run(&a)
    };
    let out = dir.join("log");
    let (code, stdout, stderr) = crawl(out.to_str().unwrap(), &["--max-rounds", "5", "--max-repos", "10"]);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    let rounds: Vec<&str> = stdout.lines().filter(|l| l.starts_with("round ")).collect();
    assert_eq!(rounds.len(), 3, "{stdout}");
    assert!(rounds[0].starts_with("round 1: fetched 1 repos (ok=1)") && rounds[0].contains("no previous round"), "{}", rounds[0]);
    assert!(rounds[1].starts_with("round 2: fetched 2 repos (ok=2)") && rounds[1].contains("frontier 1"), "{}", rounds[1]);
    assert!(rounds[2].contains("unfetched share 0.0%") && rounds[2].contains("budget left 6"), "{}", rounds[2]);
    assert!(
        stdout.contains("crawl: stopped: the unfetched share is under 5.0% (frontier.stopShare); 4 repos attempted, 0 failed"),
        "{stdout}"
    );
    let repos = std::fs::read_to_string(out.join("repos.tsv")).unwrap();
    for d in [A, B, C, D] {
        assert!(repos.lines().any(|l| l.starts_with(d) && l.contains("\tok\t")), "{d}:\n{repos}");
    }
    assert!(seen.lock().unwrap().agents.iter().all(|a| a == "weekly-digest-scraper/0.1"));

    // A budget of 2 stops after the second round, with the rest of the frontier unfetched.
    let out2 = dir.join("log2");
    let (code, stdout, stderr) = crawl(out2.to_str().unwrap(), &["--max-repos", "2"]);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(stdout.contains("crawl: stopped: the budget of 2 repos is spent; 2 repos attempted"), "{stdout}");
    assert!(stderr.contains("1 to fetch (0 already done, 0 excluded, 1 over the budget of 1)"), "{stderr}");

    // Resuming on the full log asks for nothing new and stops at once.
    let before = seen.lock().unwrap().requests.len();
    let (code, stdout, _) = crawl(out.to_str().unwrap(), &[]);
    assert_eq!(code, 0);
    assert!(stdout.contains("round 1: fetched 0 repos, 0.0 MB") && stdout.contains("under 5.0%"), "{stdout}");
    assert!(stdout.contains("vs the last crawl; no new repo, not counted"), "{stdout}");
    assert_eq!(seen.lock().unwrap().requests.len(), before);
}

/// A port with nothing listening on it: connections are refused at once.
fn closed_port() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    format!("http://{addr}")
}

/// A host that accepts connections and never answers; counts the connections.
fn silent_host() -> (String, Arc<Mutex<usize>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let n = Arc::new(Mutex::new(0usize));
    let n2 = n.clone();
    std::thread::spawn(move || {
        let mut held = vec![];
        for s in l.incoming() {
            *n2.lock().unwrap() += 1;
            held.push(s); // never written to
        }
    });
    (base, n)
}

fn repos_rows(out: &std::path::Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(out.join("repos.tsv")).unwrap().lines().skip(1).map(|l| l.split('\t').map(String::from).collect()).collect()
}

/// The last row for a DID (later rows win): (status, flags).
fn last_row(out: &std::path::Path, did: &str) -> Option<(String, String)> {
    repos_rows(out).into_iter().rev().find(|r| r[0] == did).map(|r| (r[5].clone(), r[7].clone()))
}

const R1: &str = "did:plc:rrrrrrrrrrrrrrrrrrrrrrr1"; // on a closed port
const R2: &str = "did:plc:rrrrrrrrrrrrrrrrrrrrrrr2"; // the same host
const S1: &str = "did:plc:sssssssssssssssssssssss1"; // on a host that never answers
const S2: &str = "did:plc:sssssssssssssssssssssss2"; // the same host

#[test]
fn dead_hosts_fail_fast_are_skipped_for_the_run_and_recorded_until_the_hours_pass() {
    let dir = tempdir("dead");
    let mut a = Repo::new(A);
    a.add("app.bsky.graph.follow", "f1", follow(B, "2026-01-01T00:00:00Z"));
    let refused = closed_port();
    let (silent, connections) = silent_host();
    let endpoints: BTreeMap<String, String> =
        [(R1, &refused), (R2, &refused), (S1, &silent), (S2, &silent)].iter().map(|(d, e)| (d.to_string(), e.to_string())).collect();
    let (base, seen) = serve_with([(A.to_string(), a.car())].into_iter().collect(), endpoints);
    // One repo at a time, so the order is fixed: the first on each dead host fails, the second
    // is skipped. A short read timeout stands in for a host that never answers.
    let cfg = config_with(&dir, &base, |v| {
        v["fetch"]["concurrency"] = 1.into();
        v["fetch"]["timeoutMs"] = 400.into();
        v["fetch"]["maxRetries"] = 5.into();
        v["fetch"]["connectRetries"] = 1.into();
    });
    let out = dir.join("log");
    let dids = format!("{A},{R1},{R2},{S1},{S2}");
    let fetch = |now: Option<i64>| {
        run_at(&["fetch", "--dids", &dids, "--out", out.to_str().unwrap(), "--config", cfg.to_str().unwrap(), "--since", "2025"], now)
    };

    let started = std::time::Instant::now();
    let (code, stdout, stderr) = fetch(None);
    let took = started.elapsed().as_secs_f64();
    assert_eq!(code, 0, "unreachable is recorded, not a failure:\n{stdout}\n{stderr}");
    assert!(took < 10.0, "a dead host costs a connect and one retry, not the 429 retries: {took:.1}s");
    assert_eq!(*connections.lock().unwrap(), 2, "the silent host: one try and one retry, then never again");
    assert_eq!(last_row(&out, A).unwrap().0, "ok");
    assert_eq!(last_row(&out, R1), Some(("unreachable".into(), "refused".into())));
    assert_eq!(last_row(&out, R2), Some(("unreachable".into(), "host-down".into())));
    assert_eq!(last_row(&out, S1), Some(("unreachable".into(), "no-answer".into())));
    assert_eq!(last_row(&out, S2), Some(("unreachable".into(), "host-down".into())));
    let total = stdout.lines().find(|l| l.starts_with("total:")).unwrap();
    assert!(total.contains("ok=1 unreachable=4") && total.contains("2 hosts unreachable"), "{total}");
    let host = |u: &str| u.trim_start_matches("http://").to_string();
    assert!(!total.contains(&host(&refused)) && !total.contains(&host(&silent)), "no host names in the summary: {total}");
    // The detail goes to the output folder only.
    let detail = std::fs::read_to_string(out.join("unreachable.tsv")).unwrap();
    assert!(detail.starts_with("host\trepos\twhy\tlastTried\tretryAfter\n"), "{detail}");
    assert!(detail.lines().any(|l| l.starts_with(&format!("{}\t2\thost-down,refused\t", host(&refused)))), "{detail}");
    assert!(detail.lines().any(|l| l.starts_with(&format!("{}\t2\thost-down,no-answer\t", host(&silent)))), "{detail}");
    assert!(
        seen.lock().unwrap().requests.iter().filter(|r| r.contains("getRepo")).all(|r| r.ends_with(A)),
        "only A's repo from the live PDS"
    );

    // A run an hour later asks for none of them.
    let now = trust_cli::time::now();
    let rows_before = repos_rows(&out).len();
    let (code, _, stderr) = fetch(Some(now + 3600));
    assert_eq!(code, 0);
    assert!(
        stderr.contains("0 to fetch (1 already done, 0 excluded, 0 over the budget of 20); 4 unreachable within the last 24 hours"),
        "{stderr}"
    );
    assert_eq!(*connections.lock().unwrap(), 2);
    assert_eq!(repos_rows(&out).len(), rows_before);

    // A run 25 hours later asks again (and, the hosts still dead, records them again).
    let (code, stdout, stderr) = fetch(Some(now + 25 * 3600));
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(stderr.contains("4 to fetch (1 already done"), "{stderr}");
    assert_eq!(*connections.lock().unwrap(), 4, "asked again after the hours");
    assert_eq!(repos_rows(&out).len(), rows_before + 4);
    assert_eq!(last_row(&out, S1), Some(("unreachable".into(), "no-answer".into())));
}

#[test]
fn the_crawl_skips_an_unreachable_account_and_the_frontier_offers_it_after_the_hours() {
    // A (the seed) follows B and R1; R1's PDS refuses connections, and R2 on the same host
    // turns up later through B.
    let dir = tempdir("crawl-dead");
    let mut a = Repo::new(A);
    a.add("app.bsky.graph.follow", "f1", follow(B, "2026-01-01T00:00:00Z"));
    a.add("app.bsky.graph.follow", "f2", follow(R1, "2026-01-01T00:00:00Z"));
    let mut b = Repo::new(B);
    b.add("app.bsky.graph.follow", "f1", follow(R2, "2026-01-02T00:00:00Z"));
    b.add("app.bsky.graph.follow", "f2", follow(C, "2026-01-02T00:00:00Z"));
    let mut c = Repo::new(C);
    c.add("app.bsky.graph.follow", "f1", follow(A, "2026-01-03T00:00:00Z"));
    let refused = closed_port();
    let endpoints: BTreeMap<String, String> =
        [(R1, &refused), (R2, &refused)].iter().map(|(d, e)| (d.to_string(), e.to_string())).collect();
    let (base, _seen) = serve_with([&a, &b, &c].iter().map(|r| (r.did.clone(), r.car())).collect(), endpoints);
    let cfg = config_with(&dir, &base, |v| v["fetch"]["concurrency"] = 1.into());
    let out = dir.join("log");
    let (code, stdout, stderr) = run(&[
        "crawl",
        "--dir",
        out.to_str().unwrap(),
        "--seeds",
        A,
        "--config",
        cfg.to_str().unwrap(),
        "--since",
        "2025",
        "--max-rounds",
        "6",
    ]);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    let rounds: Vec<&str> = stdout.lines().filter(|l| l.starts_with("round ")).collect();
    assert!(rounds[1].contains("(ok=1 unreachable=1; 1 host down)"), "round 2 fetches B and R1: {}", rounds[1]);
    assert!(rounds[2].contains("(ok=1 unreachable=1)"), "round 3: C, and R2 skipped on the dead host: {}", rounds[2]);
    // R1 and R2 are asked for once each, never offered again in the crawl.
    let asked = |d: &str| stdout.lines().filter(|l| l.starts_with(d)).count();
    assert_eq!((asked(R1), asked(R2)), (1, 1), "{stdout}");
    assert_eq!(last_row(&out, R2), Some(("unreachable".into(), "host-down".into())));
    let last = stdout.lines().find(|l| l.starts_with("crawl: stopped:")).unwrap();
    assert!(last.contains("nothing left that can be fetched") && last.contains("2 unreachable on 1 host"), "{last}");
    assert!(!last.contains(refused.trim_start_matches("http://")), "{last}");

    // The frontier offers them again only after the hours.
    let now = trust_cli::time::now();
    let frontier = |t: i64| {
        let (code, stdout, stderr) =
            run_at(&["frontier", "--dir", out.to_str().unwrap(), "--seeds", A, "--config", cfg.to_str().unwrap()], Some(t));
        assert_eq!(code, 0, "{stderr}");
        (stdout, stderr)
    };
    let (soon, _) = frontier(now + 3600);
    assert!(soon.trim().is_empty(), "{soon}");
    let (later, stderr) = frontier(now + 25 * 3600);
    assert!(later.contains(R1) && later.contains(R2), "{later}");
    assert!(stderr.contains("vs the last crawl round"), "the frontier prints the stability numbers: {stderr}");
}

/// A seed with two close friends, and a long chain of ever less trusted accounts hanging off
/// one of them: once A, B and C are fetched, each round adds only a low-trust account.
fn chain_world(n: usize) -> (BTreeMap<String, Vec<u8>>, Vec<String>) {
    let chain: Vec<String> = (0..n).map(|i| format!("did:plc:chain{i:019}")).collect();
    let mut a = Repo::new(A);
    a.add("app.bsky.graph.follow", "f1", follow(B, "2026-01-01T00:00:00Z"));
    a.add("app.bsky.graph.follow", "f2", follow(C, "2026-01-01T00:00:00Z"));
    let mut b = Repo::new(B);
    b.add("app.bsky.graph.follow", "f1", follow(A, "2026-01-01T00:00:00Z"));
    b.add("app.bsky.graph.follow", "f2", follow(C, "2026-01-01T00:00:00Z"));
    b.add("app.bsky.graph.follow", "f3", follow(&chain[0], "2026-01-01T00:00:00Z"));
    let mut c = Repo::new(C);
    c.add("app.bsky.graph.follow", "f1", follow(A, "2026-01-01T00:00:00Z"));
    c.add("app.bsky.graph.follow", "f2", follow(B, "2026-01-01T00:00:00Z"));
    let mut repos = vec![a, b, c];
    for i in 0..n {
        let mut r = Repo::new(&chain[i]);
        if i + 1 < n {
            r.add("app.bsky.graph.follow", "f1", follow(&chain[i + 1], "2026-01-01T00:00:00Z"));
        }
        repos.push(r);
    }
    (repos.iter().map(|r| (r.did.clone(), r.car())).collect(), chain)
}

#[test]
fn the_crawl_stops_when_the_top_of_the_ranking_holds_still() {
    let dir = tempdir("stable");
    let (cars, chain) = chain_world(10);
    let (base, _) = serve(cars);
    let cfg = config_with(&dir, &base, |v| v["crawl"]["stableTop"] = 3.into());
    let out = dir.join("log");
    let crawl = |rounds: &str| {
        run(&[
            "crawl",
            "--dir",
            out.to_str().unwrap(),
            "--seeds",
            A,
            "--config",
            cfg.to_str().unwrap(),
            "--since",
            "2025",
            "--top",
            "1",
            "--max-rounds",
            rounds,
        ])
    };
    let (code, stdout, stderr) = crawl("20");
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    let rounds: Vec<&str> = stdout.lines().filter(|l| l.starts_with("round ")).collect();
    let last = stdout.lines().find(|l| l.starts_with("crawl: stopped:")).unwrap();
    assert!(last.contains("the ranking is stable: the top 3 held for 2 rounds running"), "{stdout}");
    assert!(rounds[0].contains("top 3: no previous round"), "{}", rounds[0]);
    // While A, B and C are fetched the order among them moves, and the run is broken.
    assert!(rounds[1].contains("Spearman 0.500 vs round 1; not stable (0 of 2)"), "{}", rounds[1]);
    let n = rounds.len();
    assert!(rounds[n - 2].contains("vs round") && rounds[n - 2].contains("stable 1 of 2"), "{}", rounds[n - 2]);
    assert!(rounds[n - 1].contains("overlap 100.0%, Spearman 1.000") && rounds[n - 1].contains("stable 2 of 2"), "{}", rounds[n - 1]);
    assert!(rounds[n - 1].contains("frontier 1"), "stopped with accounts still to fetch: {}", rounds[n - 1]);
    let fetched_chain = chain.iter().filter(|d| last_row(&out, d).is_some()).count();
    assert!(fetched_chain >= 1 && fetched_chain < chain.len(), "only some of the chain: {fetched_chain}");
    let top = std::fs::read_to_string(out.join("crawl-top.tsv")).unwrap();
    assert!(top.starts_with(&format!("# month=2026-01 round={n} stable=2\nrank\tdid\n1\t")), "{top}");
    assert_eq!(top.lines().count(), 5, "{top}");
}

#[test]
fn a_resumed_crawl_compares_with_the_last_crawls_top_list() {
    let dir = tempdir("stable-resume");
    let (cars, _) = chain_world(10);
    let (base, _) = serve(cars);
    let cfg = config_with(&dir, &base, |v| v["crawl"]["stableTop"] = 3.into());
    let out = dir.join("log");
    let crawl = |rounds: &str| {
        run(&[
            "crawl",
            "--dir",
            out.to_str().unwrap(),
            "--seeds",
            A,
            "--config",
            cfg.to_str().unwrap(),
            "--since",
            "2025",
            "--top",
            "1",
            "--max-rounds",
            rounds,
        ])
    };
    // Three rounds: A, then B, then C; the rounds run out before the ranking can settle.
    let (code, stdout, stderr) = crawl("3");
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(stdout.contains("crawl: stopped: the 3 rounds ran out"), "{stdout}");
    let top = std::fs::read_to_string(out.join("crawl-top.tsv")).unwrap();
    assert!(top.starts_with("# month=2026-01 round=3 "), "{top}");

    // Resumed: round 1 asks for nothing new (the seed is done) and is not counted; round 2
    // fetches the next account and compares with the list the last crawl left.
    let (code, stdout, stderr) = crawl("20");
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(stderr.contains("comparing first with the last crawl's round 3"), "{stderr}");
    let rounds: Vec<&str> = stdout.lines().filter(|l| l.starts_with("round ")).collect();
    assert!(rounds[0].contains("fetched 0 repos") && rounds[0].contains("vs the last crawl; no new repo, not counted"), "{}", rounds[0]);
    assert!(rounds[1].contains("fetched 1 repos (ok=1)") && rounds[1].contains("vs the last crawl; "), "{}", rounds[1]);
    assert!(!rounds[1].contains("no previous round"), "{}", rounds[1]);
    assert!(rounds.get(2).is_none_or(|r| r.contains("vs round 2")), "{rounds:?}");
    assert!(stdout.contains("crawl: stopped: the ranking is stable"), "{stdout}");
}
