//! `trust fetch` against a local stand-in for plc.directory and a PDS (plain HTTP on
//! 127.0.0.1): DID resolution, getRepo, a 429 with retry-after, a missing repo, the size
//! ceiling, the budget, resume, the User-Agent, and the pilot report. No outside network.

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
                        "service": [{ "id": "#atproto_pds", "type": "AtprotoPersonalDataServer", "serviceEndpoint": b }]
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
    let committed = trust_cli::config::default_path();
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&committed).unwrap()).unwrap();
    v["fetch"]["plcDirectory"] = base.into();
    v["fetch"]["minIntervalMs"] = 0.into();
    v["fetch"]["backoffBaseMs"] = 10.into();
    // This test covers the switch turned off: like records are counted and never read.
    v["likes"]["enabled"] = false.into();
    v["optOut"]["path"] = committed.parent().unwrap().join("../../scraper/config/optout.json").to_str().unwrap().into();
    let p = dir.join("trust.json");
    std::fs::write(&p, v.to_string()).unwrap();
    p
}

fn run(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_trust"))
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
    let cfg = config(&dir, &base);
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
    assert!(rounds[0].starts_with("round 1: fetched 1 repos (ok=1)"), "{}", rounds[0]);
    assert!(rounds[1].starts_with("round 2: fetched 2 repos (ok=2)") && rounds[1].contains("frontier 1"), "{}", rounds[1]);
    assert!(rounds[2].contains("unfetched share 0.0%") && rounds[2].contains("budget left 6"), "{}", rounds[2]);
    assert!(stdout.contains("crawl: stopped: the unfetched share is under 5.0%; 4 repos attempted, 0 failed"), "{stdout}");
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
    assert!(stdout.contains("round 1: fetched 0 repos;") && stdout.contains("under 5.0%"), "{stdout}");
    assert_eq!(seen.lock().unwrap().requests.len(), before);
}
