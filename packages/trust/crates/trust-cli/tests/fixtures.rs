//! Fixture-driven tests of extraction, the log, exclusions and the whole command line.
//! Nothing here touches the network: every repo is a CAR built in `support`.

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::*;
use trust_cli::config::{Config, default_path};
use trust_cli::extract::{Options, extract};
use trust_cli::ids::{AccountList, parse_list};
use trust_cli::log::{Event, Kind, Log, RECORD_BYTES, RawEvent, RepoRow};
use trust_cli::solve::{MonthlyGraphs, Population};
use trust_cli::time::{Month, parse_datetime};

const A: &str = "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "did:plc:bbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "did:plc:cccccccccccccccccccccccc";
const D: &str = "did:plc:dddddddddddddddddddddddd";
const E: &str = "did:plc:eeeeeeeeeeeeeeeeeeeeeeee";

fn uri(did: &str, rkey: &str) -> String {
    format!("at://{did}/app.bsky.feed.post/{rkey}")
}

fn t(s: &str) -> i64 {
    parse_datetime(s).unwrap()
}

/// Four repos. A is the seed; E is talked about but never fetched; D's profile opts out of
/// logged-out viewers.
fn world() -> Vec<Repo> {
    let (b1, c1, e1, e2) = (uri(B, "b1"), uri(C, "c1"), uri(E, "e1"), uri(E, "e2"));
    let mut a = Repo::new(A);
    a.add("app.bsky.actor.profile", "self", profile(&[]));
    a.add("app.bsky.feed.post", "a1", mention("2026-01-10T12:00:00.000Z", "bee", B));
    a.add("app.bsky.feed.post", "a2", reply("yes", "2026-02-05T10:00:00Z", &b1, &b1));
    a.add("app.bsky.feed.post", "a3", quote("this", "2026-03-03T09:00:00Z", &c1));
    a.add("app.bsky.feed.post", "a4", quote_with_media("and this", "2026-03-20T09:00:00Z", &e1));
    a.add("app.bsky.feed.post", "a0", map(post("long ago", "2024-01-01T00:00:00Z")));
    a.add("app.bsky.feed.repost", "r1", repost(&b1, "2026-02-20T00:00:00Z"));
    a.add("app.bsky.feed.repost", "r0", repost(&b1, "2024-02-01T00:00:00Z"));
    a.add("app.bsky.feed.like", "l1", like(&c1, "2026-03-01T00:00:00Z"));
    a.add("app.bsky.feed.like", "l2", like(&format!("at://{B}/app.bsky.feed.generator/x"), "2026-03-01T00:00:00Z"));
    a.add("app.bsky.graph.follow", "f1", follow(B, "2025-12-01T00:00:00Z"));
    a.add("app.bsky.graph.follow", "f2", follow(C, "2026-02-01T00:00:00Z"));
    a.add("app.bsky.graph.follow", "f3", follow(E, "2026-01-15T00:00:00Z"));
    a.add("app.bsky.graph.follow", "f0", follow(D, "2023-05-01T00:00:00Z"));
    a.add(
        "app.bsky.graph.block",
        "k1",
        map(vec![("$type", s("app.bsky.graph.block")), ("subject", s(E)), ("createdAt", s("2026-01-01T00:00:00Z"))]),
    );

    let mut b = Repo::new(B);
    b.add("app.bsky.feed.post", "b1", map(post("hello", "2026-01-05T00:00:00Z")));
    b.add("app.bsky.feed.post", "b2", reply("hi", "2026-01-11T00:00:00Z", &uri(A, "a1"), &uri(A, "a1")));
    b.add("app.bsky.feed.post", "b3", quote("see", "2026-03-10T00:00:00Z", &e2));
    b.add("app.bsky.graph.follow", "f1", follow(A, "2025-11-01T00:00:00Z"));
    b.add("app.bsky.feed.repost", "r1", repost(&uri(A, "a3"), "2026-03-04T00:00:00Z"));

    let mut c = Repo::new(C);
    c.add("app.bsky.feed.post", "c1", map(post("a thing I made", "2026-02-25T00:00:00Z")));
    c.add("app.bsky.feed.post", "c2", reply("nice", "2026-02-02T00:00:00Z", &b1, &b1));
    c.add("app.bsky.feed.post", "c3", mention("2026-03-15T00:00:00Z", "e", E));
    c.add("app.bsky.graph.follow", "f1", follow(A, "2026-01-01T00:00:00Z"));
    c.add("app.bsky.graph.follow", "f2", follow(B, "2026-01-01T00:00:00Z"));

    let mut d = Repo::new(D);
    d.add("app.bsky.actor.profile", "self", profile(&["!no-unauthenticated"]));
    d.add("app.bsky.feed.post", "d1", mention("2026-03-01T00:00:00Z", "a", A));
    d.add("app.bsky.graph.follow", "f1", follow(A, "2026-01-01T00:00:00Z"));
    vec![a, b, c, d]
}

fn opts(likes: bool, dir: &Path) -> Options {
    Options { likes, since: t("2025-06-01"), now: t("2026-12-01"), mem_limit_mb: 64, spill_dir: dir.join("spill") }
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap()
}

fn run_extract(repo: &Repo, o: &Options) -> trust_cli::log::RepoExtract {
    rt().block_on(extract(repo.car().as_slice(), &repo.did, o)).unwrap()
}

fn ev(kind: Kind, dst: &str, time: &str, subject: Option<&str>) -> RawEvent {
    RawEvent { kind, dst: dst.to_string(), time: t(time), subject: subject.map(String::from) }
}

fn sorted(mut v: Vec<RawEvent>) -> Vec<RawEvent> {
    v.sort_by(|a, b| (a.time, a.kind, &a.dst).cmp(&(b.time, b.kind, &b.dst)));
    v
}

#[test]
fn extracts_events_and_posts_without_likes() {
    let dir = tempdir("extract");
    let a = &world()[0];
    let x = run_extract(a, &opts(false, &dir));
    let b1 = uri(B, "b1");
    let want = sorted(vec![
        ev(Kind::Follow, D, "2023-05-01T00:00:00Z", None),
        ev(Kind::Follow, B, "2025-12-01T00:00:00Z", None),
        ev(Kind::Mention, B, "2026-01-10T12:00:00Z", None),
        ev(Kind::Follow, E, "2026-01-15T00:00:00Z", None),
        ev(Kind::Follow, C, "2026-02-01T00:00:00Z", None),
        ev(Kind::Reply, B, "2026-02-05T10:00:00Z", Some(&b1)),
        ev(Kind::Repost, B, "2026-02-20T00:00:00Z", Some(&b1)),
        ev(Kind::Quote, C, "2026-03-03T09:00:00Z", Some(&uri(C, "c1"))),
        ev(Kind::Quote, E, "2026-03-20T09:00:00Z", Some(&uri(E, "e1"))),
    ]);
    assert_eq!(sorted(x.events.clone()), want);
    assert!(x.events.iter().all(|e| e.kind != Kind::Like), "likes are off: no like event");
    assert_eq!(x.rev, a.rev);
    // Every record is counted, likes included; two are out of the window (a0, r0).
    assert_eq!(x.records["app.bsky.feed.like"], 2);
    assert_eq!(x.records["app.bsky.feed.post"], 5);
    assert_eq!(x.records["app.bsky.graph.block"], 1);
    assert_eq!(x.out_of_window, 2);
    assert_eq!(x.undecodable, 0);
    assert!(x.flags.is_empty());
    assert!(!x.spilled);

    // Posts: the four in the window, in the scraper's field names.
    assert_eq!(x.posts.len(), 4);
    let posts: BTreeMap<String, serde_json::Value> = x
        .posts
        .iter()
        .map(|(_, l)| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .map(|v| (v["uri"].as_str().unwrap().to_string(), v))
        .collect();
    let a1 = &posts[&uri(A, "a1")];
    assert_eq!(a1["authorDid"], A);
    assert_eq!(a1["createdAt"], "2026-01-10T12:00:00.000Z");
    assert_eq!(a1["langs"], serde_json::json!(["en"]));
    assert_eq!(a1["mentions"], serde_json::json!([{ "did": B, "text": "@bee" }]));
    assert_eq!(a1["links"], serde_json::json!([{ "url": "https://Example.com/x", "domain": "example.com" }]));
    assert_eq!(a1["tags"], serde_json::json!(["plotters"]));
    assert!(a1["reply"].is_null() && a1["quote"].is_null());
    assert!(a1.get("counts").is_none(), "no hydrated counts");
    assert_eq!(posts[&uri(A, "a2")]["reply"], serde_json::json!({ "root": b1, "parent": b1 }));
    assert_eq!(posts[&uri(A, "a3")]["quote"], serde_json::json!({ "uri": uri(C, "c1") }));
    assert_eq!(posts[&uri(A, "a4")]["quote"], serde_json::json!({ "uri": uri(E, "e1") }));
}

#[test]
fn likes_are_read_only_when_switched_on() {
    let dir = tempdir("likes");
    let x = run_extract(&world()[0], &opts(true, &dir));
    let likes: Vec<&RawEvent> = x.events.iter().filter(|e| e.kind == Kind::Like).collect();
    // the like of a feed generator is not a post, so only one
    assert_eq!(likes, vec![&ev(Kind::Like, C, "2026-03-01T00:00:00Z", Some(&uri(C, "c1")))]);
}

#[test]
fn a_profile_with_no_unauthenticated_keeps_nothing() {
    let dir = tempdir("label");
    let x = run_extract(&world()[3], &opts(false, &dir));
    assert_eq!(x.flags, vec!["no-unauthenticated"]);
    assert!(x.events.is_empty() && x.posts.is_empty());
}

#[test]
fn the_commit_must_name_the_did() {
    let dir = tempdir("wrongdid");
    let r = rt().block_on(extract(world()[0].car().as_slice(), B, &opts(false, &dir)));
    assert!(format!("{:#}", r.unwrap_err()).contains("not did:plc:bbbb"));
}

#[test]
fn deep_msts_walk_in_order_and_dates_fall_back_to_the_tid() {
    // 600 follows make a tree several levels deep; the mst writer and repo-stream must agree.
    let dir = tempdir("deep");
    let mut r = Repo::new(A);
    let base = t("2026-01-01T00:00:00Z");
    for i in 0..600 {
        let created = if i == 7 { "not a date".to_string() } else { trust_cli::time::iso(base + i * 3600) };
        r.add("app.bsky.graph.follow", &tid(base + i * 3600, 0), follow(&format!("did:plc:f{i:023}"), &created));
    }
    let depths: std::collections::BTreeSet<u32> = r.records.iter().map(|(k, _)| mst_depth(k)).collect();
    assert!(depths.len() >= 3, "expected several MST levels, got {depths:?}");
    let x = run_extract(&r, &opts(false, &dir));
    assert_eq!(x.events.len(), 600);
    let seventh = x.events.iter().find(|e| e.dst == format!("did:plc:f{:023}", 7)).unwrap();
    assert_eq!(seventh.time, base + 7 * 3600, "an unparseable createdAt is dated by the record key");
}

#[test]
fn a_car_over_the_memory_limit_spills_to_disk() {
    let dir = tempdir("spill");
    let mut r = Repo::new(A);
    let pad = "x".repeat(3000);
    for i in 0..800 {
        r.add("app.bsky.feed.post", &format!("p{i:04}"), map(post(&format!("{pad} {i}"), "2026-02-01T00:00:00Z")));
    }
    let mut o = opts(false, &dir);
    o.mem_limit_mb = 1; // the CAR is about 2.4 MB
    let x = run_extract(&r, &o);
    assert!(x.spilled);
    assert_eq!(x.posts.len(), 800);
    assert!(!o.spill_dir.exists(), "the spill store is removed afterwards");
}

fn row(did: &str) -> RepoRow {
    RepoRow {
        did: did.into(),
        pds: "file:x".into(),
        rev: "r".into(),
        fetched_at: 0,
        bytes: 1,
        status: "ok".into(),
        handle: String::new(),
        flags: vec![],
        records: BTreeMap::new(),
        events: 0,
        posts: 0,
    }
}

#[test]
fn months_partition_events_and_posts_and_records_round_trip() {
    let dir = tempdir("months");
    let mut log = Log::open(&dir.join("log")).unwrap();
    let x = run_extract(&world()[0], &opts(false, &dir));
    log.commit(&x, row(A)).unwrap();
    let months: Vec<String> = log.months().unwrap().iter().map(Month::to_string).collect();
    assert_eq!(months, ["2023-05", "2025-12", "2026-01", "2026-02", "2026-03"]);
    let mut total = 0;
    for m in log.months().unwrap() {
        let events = log.read_events(m).unwrap();
        assert!(events.iter().all(|e| Month::of(e.time as i64) == m), "{m}");
        total += events.len();
        // the file is the 20-byte records, zstd-compressed
        let raw = zstd::decode_all(std::fs::File::open(log.event_path(m)).unwrap()).unwrap();
        assert_eq!(raw.len(), events.len() * RECORD_BYTES);
        let decoded: Vec<Event> = raw.chunks(RECORD_BYTES).map(|c| Event::decode(c).unwrap()).collect();
        assert_eq!(decoded, events);
    }
    assert_eq!(total, 9);
    // ids: A first (the repo owner), then targets in order of first sight
    assert_eq!(log.accounts.name(0), Some(A));
    let mar = log.read_events(Month::parse("2026-03").unwrap()).unwrap();
    let q = mar.iter().find(|e| e.kind == Kind::Quote && log.accounts.name(e.dst) == Some(E)).unwrap();
    assert_eq!(log.subjects.name(q.subject), Some(uri(E, "e1").as_str()));
    assert!(mar.iter().all(|e| e.src == 0));
    // posts by month
    assert_eq!(log.read_posts(Month::parse("2026-03").unwrap()).unwrap().len(), 2);
    assert_eq!(log.read_posts(Month::parse("2026-01").unwrap()).unwrap().len(), 1);
    // the files on disk: accounts from 0, subjects from 1
    let accounts = std::fs::read_to_string(dir.join("log/accounts.tsv")).unwrap();
    assert!(accounts.starts_with(&format!("0\t{A}\n")));
    let subjects = std::fs::read_to_string(dir.join("log/subjects.tsv")).unwrap();
    assert!(subjects.starts_with("1\tat://"));
}

#[test]
fn resume_state_survives_reopening_and_a_crash_mid_commit_is_rolled_back() {
    let dir = tempdir("resume");
    let w = world();
    {
        let mut log = Log::open(&dir).unwrap();
        log.commit(&run_extract(&w[0], &opts(false, &dir)), RepoRow { rev: w[0].rev.clone(), ..row(A) }).unwrap();
    }
    let log = Log::open(&dir).unwrap();
    assert!(log.repos[A].settled() && log.repos[A].fetched());
    assert_eq!(log.repos[A].rev, w[0].rev);
    assert_eq!(log.repos[A].events, 9);
    let accounts_before = std::fs::read(dir.join("accounts.tsv")).unwrap();
    let feb = log.event_path(Month::parse("2026-02").unwrap());
    let feb_before = std::fs::read(&feb).unwrap();
    drop(log);

    // A crash after the journal and part of the appends: garbage on two files, a new month.
    let new_month = dir.join("events/2026-04.bin.zst");
    std::fs::write(
        dir.join(".pending"),
        format!(
            "{}\t{}\n{}\t{}\n-1\t{}\n",
            accounts_before.len(),
            dir.join("accounts.tsv").display(),
            feb_before.len(),
            feb.display(),
            new_month.display()
        ),
    )
    .unwrap();
    use std::io::Write;
    std::fs::OpenOptions::new().append(true).open(dir.join("accounts.tsv")).unwrap().write_all(b"99\tdid:plc:half\n").unwrap();
    std::fs::OpenOptions::new().append(true).open(&feb).unwrap().write_all(b"partial frame").unwrap();
    std::fs::write(&new_month, b"x").unwrap();

    let log = Log::open(&dir).unwrap();
    assert_eq!(std::fs::read(dir.join("accounts.tsv")).unwrap(), accounts_before);
    assert_eq!(std::fs::read(&feb).unwrap(), feb_before);
    assert!(!new_month.exists());
    assert!(!dir.join(".pending").exists());
    assert_eq!(log.read_events(Month::parse("2026-02").unwrap()).unwrap().len(), 3);
}

fn load_world(dir: &Path) -> Log {
    let mut log = Log::open(dir).unwrap();
    for r in world() {
        let x = run_extract(&r, &opts(false, dir));
        let status = if x.flags.is_empty() { "ok" } else { "excluded-label" };
        log.commit(&x, RepoRow { status: status.into(), flags: x.flags.clone(), ..row(&r.did) }).unwrap();
    }
    log
}

fn list(dids: &[&str]) -> AccountList {
    let mut l = AccountList::default();
    for d in dids {
        l.add(d);
    }
    l
}

#[test]
fn exclusions_remove_rows_and_columns() {
    let dir = tempdir("exclude");
    let log = load_world(&dir);
    let cfg = Config::load(&default_path()).unwrap();
    let m = Month::parse("2026-03").unwrap();
    let id = |d: &str| log.accounts.get(d).unwrap();

    let all = Population::new(&log, &list(&[A]), &AccountList::default()).unwrap();
    // D is excluded by its own label even with no --exclude
    assert!(all.excluded[id(D) as usize]);
    let g = MonthlyGraphs::new(&cfg, &log, &all).unwrap().month(m).unwrap();
    let touches = |mat: &eigentrust::Transposed, x: u32| {
        let row = mat.row_ptr[x as usize] != mat.row_ptr[x as usize + 1];
        let col = mat.col.contains(&x);
        (row, col)
    };
    assert_eq!(touches(&g.matrix, id(C)), (true, true), "C trusts and is trusted");
    assert_eq!(touches(&g.matrix, id(D)), (false, false), "D is gone");

    let ex = Population::new(&log, &list(&[A]), &list(&[C])).unwrap();
    let g = MonthlyGraphs::new(&cfg, &log, &ex).unwrap().month(m).unwrap();
    assert_eq!(touches(&g.matrix, id(C)), (false, false), "C removed as a row and a column");
    let s = eigentrust::solve(&g.matrix, &ex.pre_trust(), &trust_cli::solve::options(&cfg), None).unwrap();
    assert_eq!(s.t[id(C) as usize], 0.0);
    assert_eq!(s.t[id(D) as usize], 0.0);

    // an excluded seed is dropped; with no seed left, solve refuses
    assert!(Population::new(&log, &list(&[A]), &list(&[A])).is_err());
    // the opt-out file's own shape works as --exclude
    let optout = parse_list(&format!(r#"{{ "$comment": "x", "accounts": ["{C}"] }}"#)).unwrap();
    assert!(Population::new(&log, &list(&[A]), &optout).unwrap().excluded[id(C) as usize]);
}

#[test]
fn month_weights_follow_the_formula() {
    // B's edges in 2026-03: follows A (w 2) and, in the 90 days before 1 April, a reply to A
    // on 11 January and a repost of A on 4 March. B also quotes E (3, 10 March).
    let dir = tempdir("weights");
    let log = load_world(&dir);
    let cfg = Config::load(&default_path()).unwrap();
    let pop = Population::new(&log, &list(&[A]), &AccountList::default()).unwrap();
    let g = MonthlyGraphs::new(&cfg, &log, &pop).unwrap().month(Month::parse("2026-03").unwrap()).unwrap();
    let end = t("2026-04-01T00:00:00Z") as f64;
    let decay = |when: &str| (-(end - t(when) as f64) / (30.0 * 86_400.0)).exp2();
    let to_a = 2.0 + (1.0 + 3.0 * decay("2026-01-11T00:00:00Z") + 2.0 * decay("2026-03-04T00:00:00Z")).ln();
    let to_e = (1.0 + 3.0 * decay("2026-03-10T00:00:00Z")).ln();
    let (b, a, e) = (log.accounts.get(B).unwrap(), log.accounts.get(A).unwrap(), log.accounts.get(E).unwrap());
    let c_ij = |dst: u32| {
        let r = g.matrix.row_ptr[dst as usize] as usize..g.matrix.row_ptr[dst as usize + 1] as usize;
        r.into_iter().find(|&k| g.matrix.col[k] == b).map(|k| g.matrix.val[k] as f64).unwrap()
    };
    assert!((c_ij(a) - to_a / (to_a + to_e)).abs() < 1e-6);
    assert!((c_ij(e) - to_e / (to_a + to_e)).abs() < 1e-6);
}

fn trust_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_trust"))
}

fn trust(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(trust_bin()).args(args).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
}

#[test]
fn end_to_end_extract_solve_frontier() {
    let dir = tempdir("e2e");
    let out = dir.join("data/trust/pilot");
    let o = out.to_str().unwrap();
    for r in world() {
        let car = r.write(&dir);
        let (code, stdout, stderr) =
            trust(&["extract", "--car", car.to_str().unwrap(), "--did", &r.did, "--out", o, "--since", "2025-06-01"]);
        assert_eq!(code, 0, "{stdout}{stderr}");
        assert!(stdout.starts_with(&format!("extract: {}", r.did)), "{stdout}");
    }
    // a second extract of the same repo is a no-op (resume)
    let car = world()[0].write(&dir);
    let (code, stdout, _) = trust(&["extract", "--car", car.to_str().unwrap(), "--did", A, "--out", o]);
    assert_eq!(code, 0);
    assert!(stdout.contains("already in repos.tsv"));
    let repos = std::fs::read_to_string(out.join("repos.tsv")).unwrap();
    assert_eq!(repos.lines().count(), 5, "a header and four repos:\n{repos}");
    assert!(repos.lines().any(|l| l.starts_with(D) && l.contains("\texcluded-label\t")));

    let seeds = dir.join("seeds.txt");
    std::fs::write(&seeds, format!("# seeds\n{A}\n")).unwrap();
    let (code, stdout, stderr) = trust(&["solve", "--dir", o, "--seeds", seeds.to_str().unwrap(), "--all-months", "--per-seed"]);
    assert_eq!(code, 0, "{stdout}{stderr}");
    // from the first month with an interaction (2026-01) to the last (2026-03)
    let lines: Vec<&str> = stdout.lines().filter(|l| l.starts_with("2026-")).collect();
    assert_eq!(lines.len(), 3, "{stdout}");
    assert!(lines.iter().all(|l| l.contains("unfetched share")), "{stdout}");
    for m in ["2026-01", "2026-02", "2026-03"] {
        let bin = std::fs::read(out.join(format!("trust/{m}.bin"))).unwrap();
        let t: Vec<f64> = bin.chunks(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect();
        assert!((t.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!(out.join(format!("trust/{m}.tsv")).exists());
        assert!(out.join(format!("trust/{m}.per-seed.tsv")).exists());
    }
    let top = std::fs::read_to_string(out.join("trust/2026-03.tsv")).unwrap();
    let rows: Vec<Vec<&str>> = top.lines().skip(1).map(|l| l.split('\t').collect()).collect();
    assert_eq!(rows[0][1], A, "the seed is first:\n{top}");
    assert!(rows.iter().all(|r| r[1] != D), "an excluded account never appears");
    let e_row = rows.iter().find(|r| r[1] == E).expect("E has trust");
    assert_eq!(e_row[4], "no");
    let per_seed = std::fs::read_to_string(out.join("trust/2026-03.per-seed.tsv")).unwrap();
    assert!(per_seed.starts_with(&format!("did\ttrust\t{A}\n")));
    // one seed: every share is 1
    assert!(per_seed.lines().skip(1).all(|l| l.ends_with("\t1.0000")), "{per_seed}");

    let (code, stdout, stderr) = trust(&["frontier", "--dir", o, "--seeds", seeds.to_str().unwrap(), "--top", "10"]);
    assert_eq!(code, 0, "{stderr}");
    let listed: Vec<&str> = stdout.lines().collect();
    assert_eq!(listed[0], E, "the best-trusted unfetched account comes first: {stdout}");
    assert!(!listed.contains(&D) && !listed.contains(&A) && !listed.contains(&B));
    assert!(stderr.contains("unfetched share"), "{stderr}");

    // --exclude takes the opt-out file's shape, and removes C everywhere
    let optout = dir.join("optout.json");
    std::fs::write(&optout, format!(r#"{{ "$comment": "x", "accounts": ["{C}"] }}"#)).unwrap();
    let (code, _, stderr) =
        trust(&["solve", "--dir", o, "--seeds", seeds.to_str().unwrap(), "--month", "2026-03", "--exclude", optout.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let top = std::fs::read_to_string(out.join("trust/2026-03.tsv")).unwrap();
    assert!(!top.contains(C));

    // an excluded DID is refused by extract
    let (code, _, stderr) =
        trust(&["extract", "--car", car.to_str().unwrap(), "--did", C, "--out", o, "--exclude", optout.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stderr.contains("excluded"));
}

#[test]
fn the_command_line_refuses_bad_arguments() {
    assert_eq!(trust(&[]).0, 2);
    assert_eq!(trust(&["solve", "--dir"]).0, 2);
    assert_eq!(trust(&["solve", "--bogus", "x"]).0, 2);
    assert_eq!(trust(&["solve", "--dir", "/nonexistent", "--seeds", "did:plc:a", "--month", "2026-13"]).0, 1);
    assert_eq!(trust(&["frobnicate"]).0, 2);
    assert_eq!(trust(&["rank"]).0, 2, "rank needs a window");
    // --since takes <n>d: a car that does not exist fails (1) only after --since parsed
    let tmp = tempdir("since-days");
    let o = tmp.to_str().unwrap();
    assert_eq!(trust(&["extract", "--car", "/nonexistent.car", "--did", A, "--out", o, "--since", "125d"]).0, 1);
    assert_eq!(trust(&["extract", "--car", "/nonexistent.car", "--did", A, "--out", o, "--since", "12x5d"]).0, 2);
    assert_eq!(trust(&["crawl", "--dir", "/nonexistent", "--seeds", "did:plc:a", "--max-rounds", "0"]).0, 2);
    assert_eq!(trust(&["--help"]).0, 0);
}
