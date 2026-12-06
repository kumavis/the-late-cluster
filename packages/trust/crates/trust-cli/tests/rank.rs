//! `trust rank` on a tiny world scored by hand: the expected scores are written out from the
//! formula with the solved monthly vectors, so these tests check the scoring, not the solver.

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::*;

const S: &str = "did:plc:ssssssssssssssssssssssss"; // the seed
const U: &str = "did:plc:uuuuuuuuuuuuuuuuuuuuuuuu";
const V: &str = "did:plc:vvvvvvvvvvvvvvvvvvvvvvvv";
const W: &str = "did:plc:wwwwwwwwwwwwwwwwwwwwwwww"; // an author never fetched (at first)
const X: &str = "did:plc:xxxxxxxxxxxxxxxxxxxxxxxx"; // excluded in some runs
const Z: &str = "did:plc:zzzzzzzzzzzzzzzzzzzzzzzz"; // always excluded, never fetched

fn uri(did: &str, rkey: &str) -> String {
    format!("at://{did}/app.bsky.feed.post/{rkey}")
}

fn repos() -> Vec<Repo> {
    let (w1, u1, u2, v1, x1, z1) = (uri(W, "w1"), uri(U, "u1"), uri(U, "u2"), uri(V, "v1"), uri(X, "x1"), uri(Z, "z1"));
    let mut s = Repo::new(S);
    for (i, d) in [U, V, W, X].iter().enumerate() {
        s.add("app.bsky.graph.follow", &format!("f{i}"), follow(d, "2025-12-01T00:00:00Z"));
    }
    s.add("app.bsky.feed.like", "l1", like(&w1, "2026-03-02T00:00:00Z"));
    s.add("app.bsky.feed.repost", "r1", repost(&w1, "2026-03-03T00:00:00Z"));
    s.add("app.bsky.feed.like", "l2", like(&u1, "2026-03-06T00:00:00Z"));
    s.add("app.bsky.feed.repost", "r2", repost(&v1, "2026-02-15T00:00:00Z"));
    s.add("app.bsky.feed.like", "l3", like(&z1, "2026-03-07T00:00:00Z"));
    s.add("app.bsky.feed.repost", "r3", repost(&x1, "2026-03-08T00:00:00Z"));
    s.add("app.bsky.feed.like", "l4", like(&u2, "2026-03-12T00:00:00Z"));

    let mut u = Repo::new(U);
    u.add("app.bsky.graph.follow", "f1", follow(S, "2025-12-01T00:00:00Z"));
    u.add("app.bsky.feed.post", "u1", reply("yes", "2026-03-04T00:00:00Z", &w1, &w1));
    u.add("app.bsky.feed.like", "l1", like(&u1, "2026-03-05T00:00:00Z")); // their own post
    u.add("app.bsky.feed.like", "l2", like(&v1, "2026-03-05T00:00:00Z"));
    u.add("app.bsky.feed.post", "u2", reply("in z's thread", "2026-03-09T00:00:00Z", &z1, &z1));

    let mut v = Repo::new(V);
    v.add("app.bsky.graph.follow", "f1", follow(U, "2025-12-01T00:00:00Z"));
    v.add("app.bsky.feed.post", "v1", map(post("a thing", "2026-02-10T00:00:00Z")));
    v.add("app.bsky.feed.post", "v2", quote("look", "2026-03-10T00:00:00Z", &w1));

    let mut x = Repo::new(X);
    x.add("app.bsky.graph.follow", "f1", follow(S, "2025-12-01T00:00:00Z"));
    x.add("app.bsky.feed.post", "x1", map(post("mine", "2026-03-01T00:00:00Z")));
    x.add("app.bsky.feed.like", "l1", like(&w1, "2026-03-11T00:00:00Z"));
    vec![s, u, v, x]
}

fn w_repo() -> Repo {
    let mut w = Repo::new(W);
    w.add("app.bsky.feed.post", "w1", map(post("the post", "2026-03-01T00:00:00Z")));
    w.add("app.bsky.graph.follow", "f1", follow(V, "2025-12-01T00:00:00Z"));
    w
}

fn trust(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_trust")).args(args).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
}

struct World {
    dir: PathBuf,
    log: PathBuf,
    seeds: String,
    ex_z: String,
    ex_x: String,
}

impl World {
    fn new(name: &str) -> World {
        let dir = tempdir(name);
        let log = dir.join("log");
        for r in repos() {
            extract(&dir, &log, &r);
        }
        let seeds = dir.join("seeds.txt");
        std::fs::write(&seeds, format!("{S}\n")).unwrap();
        let ex_z = dir.join("ex-z.txt");
        std::fs::write(&ex_z, format!("{Z}\n")).unwrap();
        let ex_x = dir.join("ex-x.json");
        std::fs::write(&ex_x, format!(r#"{{ "accounts": ["{X}"] }}"#)).unwrap();
        World { log, seeds: seeds.to_str().unwrap().into(), ex_z: ex_z.to_str().unwrap().into(), ex_x: ex_x.to_str().unwrap().into(), dir }
    }
    fn l(&self) -> &str {
        self.log.to_str().unwrap()
    }
    fn rank(&self, extra: &[&str]) -> (String, String) {
        let mut a = vec!["rank", "--dir", self.l(), "--seeds", &self.seeds, "--exclude", &self.ex_z];
        a.extend_from_slice(extra);
        let (code, out, err) = trust(&a);
        assert_eq!(code, 0, "{out}\n{err}");
        (out, err)
    }
    /// A month's trust by DID.
    fn t(&self, month: &str) -> BTreeMap<String, f64> {
        let bin = std::fs::read(self.log.join(format!("trust/{month}.bin"))).unwrap();
        let v: Vec<f64> = bin.chunks(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect();
        let accounts = std::fs::read_to_string(self.log.join("accounts.tsv")).unwrap();
        accounts.lines().map(|l| l.split_once('\t').unwrap()).map(|(id, d)| (d.to_string(), v[id.parse::<usize>().unwrap()])).collect()
    }
}

/// The committed config, changed by `edit`, written into the world's folder with its paths
/// made absolute (they are relative to the config file's folder).
fn config_with(w: &World, name: &str, edit: impl FnOnce(&mut serde_json::Value)) -> String {
    let committed = trust_cli::config::default_path();
    let base = committed.parent().unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&committed).unwrap()).unwrap();
    v["optOut"]["path"] = base.join(v["optOut"]["path"].as_str().unwrap()).to_str().unwrap().into();
    for k in ["path", "handlesPath", "clusterPath"] {
        if let Some(p) = v["show"][k].as_str() {
            v["show"][k] = base.join(p).to_str().unwrap().into();
        }
    }
    edit(&mut v);
    let cfg = w.dir.join(name);
    std::fs::write(&cfg, v.to_string()).unwrap();
    cfg.to_str().unwrap().into()
}

fn meta(dir: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(dir.join("rank.json")).unwrap()).unwrap()
}

fn extract(dir: &Path, log: &Path, r: &Repo) {
    let car = r.write(dir);
    let (code, out, err) =
        trust(&["extract", "--car", car.to_str().unwrap(), "--did", &r.did, "--out", log.to_str().unwrap(), "--since", "2025-06-01"]);
    assert_eq!(code, 0, "{out}{err}");
}

type Rows = Vec<BTreeMap<String, String>>;

fn tsv(p: &Path) -> Rows {
    let text = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next().unwrap().split('\t').collect();
    lines.map(|l| head.iter().zip(l.split('\t')).map(|(h, v)| (h.to_string(), v.to_string())).collect()).collect()
}

fn find<'a>(rows: &'a Rows, key: &str, value: &str) -> Option<&'a BTreeMap<String, String>> {
    rows.iter().find(|r| r[key] == value)
}

fn close(got: &str, want: f64) {
    let g: f64 = got.parse().unwrap();
    assert!((g - want).abs() <= 1e-5 * want.abs().max(1e-12), "got {g}, want {want}");
}

const RANGE: [&str; 4] = ["--since", "2026-02-01", "--until", "2026-04-01"];

#[test]
fn scores_by_hand_once_per_account_never_the_author_with_exclusions() {
    let w = World::new("rank-hand");
    let mut a = RANGE.to_vec();
    a.extend(["--exclude", &w.ex_x]);
    let (out, _) = w.rank(&a);
    assert!(out.contains("trust solved for 2026-02 2026-03, reused for none"), "{out}");
    let dir = w.log.join("rank/2026-02-01T0000Z_2026-04-01T0000Z");
    let (feb, mar) = (w.t("2026-02"), w.t("2026-03"));
    let posts = tsv(&dir.join("posts.tsv"));

    // w1: S liked and reposted it (once, at the repost: 2), U replied (3), V quoted (3); X's
    // like is excluded.
    let w1 = find(&posts, "uri", &uri(W, "w1")).expect("w1 ranked");
    close(&w1["score"], 2.0 * mar[S] + 3.0 * mar[U] + 3.0 * mar[V]);
    assert_eq!((w1["actors"].as_str(), w1["replies"].as_str(), w1["quotes"].as_str()), ("3", "1", "1"));
    assert_eq!((w1["reposts"].as_str(), w1["likes"].as_str()), ("1", "1"), "S counts in both kinds, once in the score");
    assert_eq!(w1["author"], W);
    assert_eq!(w1["thread_root"], uri(W, "w1"), "known from U's reply");
    assert_eq!(w1["text_known"], "0");
    assert_eq!(w1["month"], "2026-03");
    assert_eq!(w1["rank"], "1");

    // u1: S's like only; U's like of their own post does not count.
    let u1 = find(&posts, "uri", &uri(U, "u1")).unwrap();
    close(&u1["score"], mar[S]);
    assert_eq!(u1["actors"], "1");
    assert_eq!(u1["thread_root"], uri(W, "w1"));
    assert_eq!(u1["text_known"], "1");

    // v1: S's repost in February uses February's vector; U's like in March uses March's.
    let v1 = find(&posts, "uri", &uri(V, "v1")).unwrap();
    close(&v1["score"], 2.0 * feb[S] + mar[U]);
    assert_eq!(v1["month"], "2026-02");
    assert_ne!(feb[S], mar[S], "the months' vectors differ, so the month matters");

    // Excluded authors (Z, X), and a post in Z's thread, never appear, not even as an address.
    for f in ["posts.tsv", "threads.tsv", "accounts.tsv", "hydrate.txt"] {
        let text = std::fs::read_to_string(dir.join(f)).unwrap();
        assert!(!text.contains(Z) && !text.contains(X), "{f}:\n{text}");
        assert!(!text.contains(&uri(U, "u2")), "{f}: u2 sits in an excluded account's thread");
    }
    assert_eq!(posts.len(), 3, "w1, u1, v1");

    // Threads: w1 and u1 together; S once at its strongest (2 for the repost of w1).
    let threads = tsv(&dir.join("threads.tsv"));
    let th = find(&threads, "root", &uri(W, "w1")).unwrap();
    close(&th["score"], 2.0 * mar[S] + 3.0 * mar[U] + 3.0 * mar[V]);
    assert_eq!((th["posts"].as_str(), th["actors"].as_str(), th["root_known"].as_str()), ("2", "3", "1"));
    let tv = find(&threads, "root", &uri(V, "v1")).unwrap();
    assert_eq!(tv["root_known"], "0");

    // hydrate.txt: the listed posts whose text the log lacks.
    assert_eq!(std::fs::read_to_string(dir.join("hydrate.txt")).unwrap(), format!("{}\n", uri(W, "w1")));

    // accounts.tsv: the seed first, with the window's mean trust; W is not fetched.
    let accounts = tsv(&dir.join("accounts.tsv"));
    assert_eq!(accounts[0]["did"], S);
    assert_eq!(accounts[0]["seed"], "yes");
    close(&accounts[0]["trust"], (feb[S] + mar[S]) / 2.0);
    assert_eq!(find(&accounts, "did", W).unwrap()["fetched"], "no");

    let meta: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("rank.json")).unwrap()).unwrap();
    assert_eq!(meta["window"]["months"], serde_json::json!(["2026-02", "2026-03"]));
    assert_eq!(meta["window"]["start"], "2026-02-01T00:00:00Z");
    assert_eq!(meta["likes"], true);
    assert!(meta["counts"]["selfActionsIgnored"].as_u64().unwrap() >= 1);
    assert_eq!(meta["counts"]["excludedActorActions"], 1, "X's like of w1");
    assert_eq!(meta["counts"]["excludedAuthorActions"], 3, "S's like of z1 and repost of x1, U's reply to z1");
    assert_eq!(meta["counts"]["excludedThreadActions"], 1, "S's like of u2");
    assert!(meta["unfetchedShare"]["2026-03"].as_f64().unwrap() > 0.0);

    // Without X excluded, X's like adds X's trust to w1.
    let (_, _) = w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--label", "with-x"]);
    let mar2 = w.t("2026-03");
    let posts = tsv(&w.log.join("rank/with-x/posts.tsv"));
    assert!(mar2[X] > 0.0);
    close(&find(&posts, "uri", &uri(W, "w1")).unwrap()["score"], 2.0 * mar2[S] + 3.0 * mar2[U] + 3.0 * mar2[V] + mar2[X]);
    assert!(find(&posts, "uri", &uri(X, "x1")).is_some(), "x1 is back once X is not excluded");
}

#[test]
fn month_windows_use_that_months_vector_only() {
    let w = World::new("rank-month");
    w.rank(&["--month", "2026-03"]);
    let mar = w.t("2026-03");
    let posts = tsv(&w.log.join("rank/2026-03/posts.tsv"));
    // S's February repost of v1 is outside the window.
    close(&find(&posts, "uri", &uri(V, "v1")).unwrap()["score"], mar[U]);
    assert!(!w.log.join("trust/2026-02.bin").exists(), "only the window's month is solved");
}

#[test]
fn output_is_byte_identical_and_stale_vectors_are_solved_again() {
    let w = World::new("rank-det");
    let dir = w.log.join("rank/det");
    let files = ["posts.tsv", "threads.tsv", "accounts.tsv", "rank.json", "hydrate.txt"];
    let read = || files.iter().map(|f| std::fs::read(dir.join(f)).unwrap()).collect::<Vec<_>>();
    let args = [RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--label", "det"];
    w.rank(&args);
    let first = read();
    let (out, _) = w.rank(&args);
    assert!(out.contains("solved for none, reused for 2026-02 2026-03"), "{out}");
    assert_eq!(read(), first, "the same log gives the same bytes");
    std::fs::remove_dir_all(w.log.join("trust")).unwrap();
    let (out, _) = w.rank(&args);
    assert!(out.contains("solved for 2026-02 2026-03"), "{out}");
    assert_eq!(read(), first, "solved afresh, the same bytes");

    // A new repo in the log makes every vector stale.
    extract(&w.dir, &w.log, &w_repo());
    let (out, _) = w.rank(&args);
    assert!(out.contains("solved for 2026-02 2026-03"), "{out}");
    let posts = tsv(&dir.join("posts.tsv"));
    assert_eq!(find(&posts, "uri", &uri(W, "w1")).unwrap()["text_known"], "1", "W's post is in the log now");
    assert_eq!(std::fs::read_to_string(dir.join("hydrate.txt")).unwrap(), "");

    // So does a different seed list.
    let seeds2 = w.dir.join("seeds2.txt");
    std::fs::write(&seeds2, format!("{S}\n{U}\n")).unwrap();
    let (code, out, err) = trust(&[
        "rank",
        "--dir",
        w.l(),
        "--seeds",
        seeds2.to_str().unwrap(),
        "--exclude",
        &w.ex_z,
        "--month",
        "2026-03",
        "--label",
        "two-seeds",
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("solved for 2026-03"), "{out}");
}

#[test]
fn likes_off_removes_like_actions_and_like_edges() {
    let w = World::new("rank-likes");
    let cfg = config_with(&w, "trust.json", |v| v["likes"]["enabled"] = false.into());
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--label", "on"]);
    let on = tsv(&w.log.join("rank/on/posts.tsv"));
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--label", "off", "--config", &cfg]);
    let (feb, mar) = (w.t("2026-02"), w.t("2026-03"));
    let off = tsv(&w.log.join("rank/off/posts.tsv"));
    assert!(find(&on, "uri", &uri(U, "u1")).is_some());
    assert!(find(&off, "uri", &uri(U, "u1")).is_none(), "u1 had only a like");
    close(&find(&off, "uri", &uri(V, "v1")).unwrap()["score"], 2.0 * feb[S]);
    let w1 = find(&off, "uri", &uri(W, "w1")).unwrap();
    close(&w1["score"], 2.0 * mar[S] + 3.0 * mar[U] + 3.0 * mar[V]);
    assert_eq!(w1["likes"], "0");
    let meta: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(w.log.join("rank/off/rank.json")).unwrap()).unwrap();
    assert_eq!(meta["likes"], false);
    assert!(meta["counts"]["likesIgnored"].as_u64().unwrap() >= 4);
}

#[test]
fn followers_add_a_size_adjusted_rank_and_all_months_keeps_the_best_per_month() {
    let w = World::new("rank-extra");
    let fl = w.dir.join("followers.tsv");
    std::fs::write(&fl, format!("did\tfollowers\n{W}\t100000\n{V}\t10\n")).unwrap();
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--label", "fl", "--followers", fl.to_str().unwrap()]);
    let posts = tsv(&w.log.join("rank/fl/posts.tsv"));
    let w1 = find(&posts, "uri", &uri(W, "w1")).unwrap();
    close(&w1["adjusted"], w1["score"].parse::<f64>().unwrap() / (100_010f64).ln());
    let u1 = find(&posts, "uri", &uri(U, "u1")).unwrap();
    assert_eq!((u1["followers"].as_str(), u1["adjusted"].as_str(), u1["adjusted_rank"].as_str()), ("-", "-", "-"));
    let v1 = find(&posts, "uri", &uri(V, "v1")).unwrap();
    // v1's author is small, so it rises above w1 once adjusted
    assert_eq!((v1["adjusted_rank"].as_str(), w1["adjusted_rank"].as_str()), ("1", "2"));

    w.rank(&["--all-months", "--per-month", "1"]);
    let posts = tsv(&w.log.join("rank/all-months/posts.tsv"));
    let months: Vec<&str> = posts.iter().map(|r| r["month"].as_str()).collect();
    let mut sorted = months.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(months.len(), sorted.len(), "at most one post per month: {months:?}");
    assert!(months.contains(&"2026-02") && months.contains(&"2026-03"), "{months:?}");
    assert_eq!(find(&posts, "month", "2026-02").unwrap()["uri"], uri(V, "v1"));
}

#[test]
fn the_shows_own_posts_and_threads_are_left_out_and_it_never_counts_as_an_actor() {
    let w = World::new("rank-show");
    // The committed config names the show's real account, which this world does not hold.
    let (_, _) = w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--exclude", &w.ex_x, "--label", "none"]);
    let m = meta(&w.log.join("rank/none"));
    for k in ["showActorActions", "showAuthorActions", "showThreadActions", "showPostsLeftOut"] {
        assert_eq!(m["counts"][k], 0, "{k}");
    }
    assert!(!m["show"]["dids"].as_array().unwrap().is_empty(), "the show's DID comes from show.config.json");
    let before = w.t("2026-03");

    // V is the show (by show.config.json's bluesky.did): its post v1 goes, and its quote of w1
    // no longer counts.
    let show_v = w.dir.join("show-v.json");
    std::fs::write(&show_v, format!(r#"{{ "bluesky": {{ "did": "{V}" }} }}"#)).unwrap();
    let cfg = config_with(&w, "trust-v.json", |v| {
        v["show"] = serde_json::json!({ "path": show_v.to_str().unwrap() });
    });
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--exclude", &w.ex_x, "--label", "v", "--config", &cfg]);
    let mar = w.t("2026-03");
    let dir = w.log.join("rank/v");
    let posts = tsv(&dir.join("posts.tsv"));
    close(&find(&posts, "uri", &uri(W, "w1")).unwrap()["score"], 2.0 * mar[S] + 3.0 * mar[U]);
    assert_eq!(find(&posts, "uri", &uri(W, "w1")).unwrap()["quotes"], "0");
    for f in ["posts.tsv", "threads.tsv", "hydrate.txt"] {
        assert!(!std::fs::read_to_string(dir.join(f)).unwrap().contains(&uri(V, "v1")), "{f}");
    }
    let m = meta(&dir);
    assert_eq!(m["counts"]["showActorActions"], 1, "V's quote of w1");
    assert_eq!(m["counts"]["showAuthorActions"], 2, "S's repost and U's like of v1");
    assert_eq!(m["counts"]["showThreadActions"], 0);
    assert_eq!(m["counts"]["showPostsLeftOut"], 1);
    assert_eq!(m["show"]["dids"], serde_json::json!([V]));

    // W is the show (a DID among the scraper's show.json handles): w1 goes, and so does u1,
    // U's reply in w1's thread.
    let show_w = w.dir.join("show-w.json");
    std::fs::write(&show_w, format!(r#"{{ "handles": ["{W}", "nobody.example"] }}"#)).unwrap();
    let cfg = config_with(&w, "trust-w.json", |v| {
        v["show"] = serde_json::json!({ "handlesPath": show_w.to_str().unwrap() });
    });
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--exclude", &w.ex_x, "--label", "w", "--config", &cfg]);
    let dir = w.log.join("rank/w");
    let posts = tsv(&dir.join("posts.tsv"));
    assert_eq!(posts.iter().map(|r| r["uri"].clone()).collect::<Vec<_>>(), vec![uri(V, "v1")]);
    let threads = tsv(&dir.join("threads.tsv"));
    assert!(threads.iter().all(|t| t["author"] != W), "no thread rooted on the show");
    let m = meta(&dir);
    assert_eq!(m["counts"]["showThreadActions"], 1, "S's like of u1");
    assert_eq!(m["counts"]["showPostsLeftOut"], 2, "w1 and u1");
    assert_eq!(m["show"]["handles"], serde_json::json!(["nobody.example"]));

    // Trust is untouched: the show is still in the matrix, so the vectors are the same.
    assert_eq!(w.t("2026-03"), before, "solve does not change for the show");
}

#[test]
fn max_per_author_caps_one_authors_threads_and_is_off_by_default() {
    let w = World::new("rank-cap");
    // Y likes both of V's posts, so V roots two threads.
    let y = "did:plc:yyyyyyyyyyyyyyyyyyyyyyyy";
    let mut ry = Repo::new(y);
    ry.add("app.bsky.feed.like", "l1", like(&uri(V, "v1"), "2026-03-13T00:00:00Z"));
    ry.add("app.bsky.feed.like", "l2", like(&uri(V, "v2"), "2026-03-13T00:00:00Z"));
    extract(&w.dir, &w.log, &ry);
    let v_threads = |label: &str| tsv(&w.log.join(format!("rank/{label}/threads.tsv"))).iter().filter(|t| t["author"] == V).count();

    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--label", "off"]);
    assert_eq!(v_threads("off"), 2);
    let m = meta(&w.log.join("rank/off"));
    assert_eq!(m["counts"]["threadsOverAuthorCap"], 0);
    assert_eq!(m["limits"]["maxPerAuthor"], 0);

    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--label", "cap", "--max-per-author", "1"]);
    assert_eq!(v_threads("cap"), 1);
    let threads = tsv(&w.log.join("rank/cap/threads.tsv"));
    let ranks: Vec<String> = threads.iter().map(|t| t["rank"].clone()).collect();
    assert_eq!(ranks, (1..=threads.len()).map(|i| i.to_string()).collect::<Vec<_>>(), "ranks run on without a gap");
    let off = tsv(&w.log.join("rank/off/threads.tsv"));
    let best_v = off.iter().find(|t| t["author"] == V).unwrap();
    assert!(find(&threads, "root", &best_v["root"]).is_some(), "the author's best thread is the one kept");
    let m = meta(&w.log.join("rank/cap"));
    assert_eq!(m["counts"]["threadsOverAuthorCap"], 1);
    assert_eq!(m["counts"]["threadsScored"], off.len(), "scoring is unchanged; only the list is capped");
    assert_eq!(tsv(&w.log.join("rank/cap/posts.tsv")).len(), tsv(&w.log.join("rank/off/posts.tsv")).len(), "posts.tsv is not capped");

    // The same from the config.
    let cfg = config_with(&w, "trust-cap.json", |v| v["rank"]["maxPerAuthor"] = 1.into());
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--label", "cfg", "--config", &cfg]);
    assert_eq!(v_threads("cfg"), 1);
}

#[test]
fn bad_windows_are_refused() {
    let w = World::new("rank-args");
    let base = ["rank", "--dir", w.l(), "--seeds", &w.seeds];
    let run = |extra: &[&str]| trust(&[&base[..], extra].concat()).0;
    assert_eq!(run(&[]), 2);
    assert_eq!(run(&["--since", "2026-02-01"]), 2);
    assert_eq!(run(&["--since", "2026-03-01", "--until", "2026-02-01"]), 2);
    assert_eq!(run(&["--month", "2026-03", "--all-months"]), 2);
    assert_eq!(run(&["--month", "2026-3"]), 2);
    assert_eq!(run(&["--month", "2026-03", "--label", "../x"]), 1);
}

// --- the outside ranking (`--members`) --------------------------------------------------------

const M1: &str = "did:plc:m1m1m1m1m1m1m1m1m1m1m1m1"; // members
const M2: &str = "did:plc:m2m2m2m2m2m2m2m2m2m2m2m2";
const M3: &str = "did:plc:m3m3m3m3m3m3m3m3m3m3m3m3";
const N: &str = "did:plc:nnnnnnnnnnnnnnnnnnnnnnnn"; // fetched, followed by the seed, not a member
const O1: &str = "did:plc:o1o1o1o1o1o1o1o1o1o1o1o1"; // outside: two hops (S -> M1 -> O1)
const O2: &str = "did:plc:o2o2o2o2o2o2o2o2o2o2o2o2"; // outside: no known path
const O3: &str = "did:plc:o3o3o3o3o3o3o3o3o3o3o3o3"; // outside: one hop (S -> O3)
const O4: &str = "did:plc:o4o4o4o4o4o4o4o4o4o4o4o4"; // outside, replying in a member's thread
const SH: &str = "did:plc:shshshshshshshshshshshsh"; // the show, by config

/// A world for the outside ranking. Every action is in March 2026.
fn outside_world(name: &str) -> World {
    let dir = tempdir(name);
    let log = dir.join("log");
    let t = "2026-03-05T00:00:00Z";
    let (o1a, o1b, o1c, o2a, o2b, o3a, o4, m1a, z1, sh1) = (
        uri(O1, "o1a"),
        uri(O1, "o1b"),
        uri(O1, "o1c"),
        uri(O2, "o2a"),
        uri(O2, "o2b"),
        uri(O3, "o3a"),
        uri(O4, "o4"),
        uri(M1, "m1a"),
        uri(Z, "z1"),
        uri(SH, "sh1"),
    );
    let mut s = Repo::new(S);
    for (i, d) in [M1, M2, M3, N, O3].iter().enumerate() {
        s.add("app.bsky.graph.follow", &format!("f{i}"), follow(d, "2025-12-01T00:00:00Z"));
    }
    s.add("app.bsky.feed.like", "l1", like(&o2b, t));
    let mut m1 = Repo::new(M1);
    m1.add("app.bsky.graph.follow", "f1", follow(O1, "2025-12-01T00:00:00Z"));
    m1.add("app.bsky.graph.follow", "f2", follow(S, "2025-12-01T00:00:00Z"));
    m1.add("app.bsky.feed.post", "m1a", map(post("a member's post", "2026-03-01T00:00:00Z")));
    m1.add("app.bsky.feed.post", "r1", reply("yes", t, &o1a, &o1a));
    let mut m2 = Repo::new(M2);
    m2.add("app.bsky.graph.follow", "f1", follow(S, "2025-12-01T00:00:00Z"));
    m2.add("app.bsky.feed.post", "r1", reply("and you", t, &m1a, &o4));
    m2.add("app.bsky.feed.like", "lm", like(&m1a, t));
    let mut m3 = Repo::new(M3);
    m3.add("app.bsky.graph.follow", "f1", follow(S, "2025-12-01T00:00:00Z"));
    m3.add("app.bsky.feed.like", "lm", like(&m1a, t));
    let mut n = Repo::new(N);
    n.add("app.bsky.graph.follow", "f1", follow(S, "2025-12-01T00:00:00Z"));
    n.add("app.bsky.feed.like", "l1", like(&o1a, t));
    n.add("app.bsky.feed.like", "l2", like(&o2a, t));
    n.add("app.bsky.feed.like", "l3", like(&m1a, t));
    // M1 replied to o1a (above); M1, M2 and M3 act on the rest.
    for (k, r) in [("m1", &mut m1), ("m2", &mut m2), ("m3", &mut m3)] {
        if k != "m1" {
            r.add("app.bsky.feed.like", "a1", like(&o1a, t));
        }
        r.add("app.bsky.feed.repost", "b1", repost(&o1b, t));
        r.add("app.bsky.feed.like", "c1", like(&o1c, t));
        if k != "m3" {
            r.add("app.bsky.feed.like", "d1", like(&o2a, t)); // two members only: under the floor
        }
        r.add("app.bsky.feed.like", "e1", like(&o2b, t));
        r.add("app.bsky.feed.like", "f1x", like(&o3a, t));
        if k != "m2" {
            r.add("app.bsky.feed.like", "g1", like(&o4, t)); // with M2's reply, three members
        }
        r.add("app.bsky.feed.like", "h1", like(&z1, t));
        r.add("app.bsky.feed.like", "i1", like(&sh1, t));
    }
    for r in [s, m1, m2, m3, n] {
        extract(&dir, &log, &r);
    }
    let seeds = dir.join("seeds.txt");
    std::fs::write(&seeds, format!("{S}\n")).unwrap();
    let ex_z = dir.join("ex-z.txt");
    std::fs::write(&ex_z, format!("{Z}\n")).unwrap();
    let members = dir.join("membership.json");
    std::fs::write(
        &members,
        format!(
            r#"{{ "format": "late-cluster-membership/1", "seeds": [{{ "did": "{S}", "handle": "s.example" }}], "members": [{{ "did": "{M1}" }}, {{ "did": "{M2}" }}, {{ "did": "{M3}" }}, {{ "did": "{S}" }}] }}"#
        ),
    )
    .unwrap();
    World { log, seeds: seeds.to_str().unwrap().into(), ex_z: ex_z.to_str().unwrap().into(), ex_x: String::new(), dir }
}

fn outside_config(w: &World, name: &str, edit: impl FnOnce(&mut serde_json::Value)) -> String {
    let show = w.dir.join("show-sh.json");
    std::fs::write(&show, format!(r#"{{ "bluesky": {{ "did": "{SH}" }} }}"#)).unwrap();
    config_with(w, name, |v| {
        v["show"] = serde_json::json!({ "path": show.to_str().unwrap() });
        edit(v);
    })
}

fn members_arg(w: &World) -> String {
    w.dir.join("membership.json").to_str().unwrap().to_string()
}

#[test]
fn outside_lists_non_members_scored_by_the_cluster_alone_with_floor_cap_and_hops() {
    let w = outside_world("rank-outside");
    let cfg = outside_config(&w, "trust.json", |_| {});
    let m = members_arg(&w);
    let (out, _) = w.rank(&["--month", "2026-03", "--members", &m, "--config", &cfg, "--label", "o"]);
    assert!(out.contains("outside the cluster, 5 posts and 4 threads"), "{out}");
    let dir = w.log.join("rank/o");
    let mar = w.t("2026-03");
    let posts = tsv(&dir.join("outside.tsv"));
    let uris: BTreeMap<String, &BTreeMap<String, String>> = posts.iter().map(|r| (r["uri"].clone(), r)).collect();
    let want = [uri(O1, "o1a"), uri(O1, "o1b"), uri(O2, "o2b"), uri(O3, "o3a"), uri(O4, "o4")];
    assert_eq!(uris.keys().cloned().collect::<Vec<_>>(), {
        let mut v = want.to_vec();
        v.sort();
        v
    });

    // o1a: M1's reply (3) and M2's and M3's likes; N's like is not the cluster's.
    let o1a = uris[&uri(O1, "o1a")];
    close(&o1a["score"], 3.0 * mar[M1] + mar[M2] + mar[M3]);
    assert_eq!((o1a["memberActors"].as_str(), o1a["replies"].as_str(), o1a["likes"].as_str()), ("3", "1", "2"));
    assert_eq!(o1a["thread_root"], uri(O1, "o1a"));
    // o2b: the seed counts as the cluster too.
    close(&uris[&uri(O2, "o2b")]["score"], mar[S] + mar[M1] + mar[M2] + mar[M3]);
    assert_eq!(uris[&uri(O2, "o2b")]["memberActors"], "4");

    // Hops: S -> M1 -> O1 is 2, S -> O3 is 1, O2 and O4 have no known path.
    let hops = |u: &str| uris[u]["authorHops"].clone();
    assert_eq!(
        (hops(&uri(O1, "o1a")), hops(&uri(O3, "o3a")), hops(&uri(O2, "o2b")), hops(&uri(O4, "o4"))),
        ("2".into(), "1".into(), "-".into(), "-".into())
    );
    // The author's rank is accounts.tsv's.
    let accounts = tsv(&dir.join("accounts.tsv"));
    assert_eq!(o1a["authorTrustRank"], find(&accounts, "did", O1).expect("O1 has trust")["rank"]);

    // Members, the excluded account and the show are not outside; o2a had two members; O1's third
    // post (likes only, the weakest) is over the cap of two per author.
    for u in [uri(M1, "m1a"), uri(Z, "z1"), uri(SH, "sh1"), uri(O2, "o2a"), uri(O1, "o1c")] {
        assert!(!uris.contains_key(&u), "{u}");
    }
    assert!(find(&tsv(&dir.join("posts.tsv")), "uri", &uri(M1, "m1a")).is_some(), "the main ranking is unchanged");
    assert!(find(&tsv(&dir.join("posts.tsv")), "uri", &uri(O1, "o1c")).is_some());

    // Threads: o4 sits in M1's thread, so it is listed as a post and not as a thread.
    let threads = tsv(&dir.join("outside-threads.tsv"));
    assert_eq!(uris[&uri(O4, "o4")]["thread_root"], uri(M1, "m1a"));
    assert!(threads.iter().all(|t| t["author"] != M1 && t["root"] != uri(M1, "m1a")));
    let t1 = find(&threads, "root", &uri(O1, "o1a")).unwrap();
    assert_eq!((t1["memberActors"].as_str(), t1["root_known"].as_str(), t1["authorHops"].as_str()), ("3", "1", "2"));
    assert_eq!(threads.iter().filter(|t| t["author"] == O1).count(), 2, "the cap holds for threads too");

    // threads.tsv gains the cluster's share of each thread's actors and the author's hops: M1's
    // thread has M2, M3 and N on m1a and M1, M2 and M3 on o4.
    let main = find(&tsv(&dir.join("threads.tsv")), "root", &uri(M1, "m1a")).cloned().unwrap();
    assert_eq!((main["actors"].as_str(), main["memberActors"].as_str(), main["authorHops"].as_str()), ("4", "3", "1"));

    // Who acted is never written: no actor's DID in either file (M1 appears only as o4's root).
    for f in ["outside.tsv", "outside-threads.tsv"] {
        let text = std::fs::read_to_string(dir.join(f)).unwrap();
        for d in [S, M2, M3, N, Z, SH] {
            assert!(!text.contains(d), "{f} names {d}");
        }
    }
    let meta = meta(&dir);
    let o = &meta["outside"];
    let text = o.to_string();
    assert!(!text.contains("did:"), "rank.json's outside section names nobody: {text}");
    assert_eq!(o["counts"]["postsOverAuthorCap"], 1);
    assert_eq!(o["counts"]["postsBelowFloor"], 1, "o2a");
    assert_eq!(o["counts"]["threadsRootedInCluster"], 1, "o4's thread is M1's");
    assert_eq!(o["counts"]["postsWritten"], 5);
    assert_eq!(o["counts"]["authorsWithoutKnownHops"], 2);
    assert_eq!(o["cluster"]["given"], 4);
    assert_eq!(o["limits"], serde_json::json!({ "minMemberActors": 3, "maxPerAuthor": 2, "minHops": 0, "top": 300 }));
}

#[test]
fn outside_min_hops_drops_near_authors_and_keeps_unknown_ones() {
    let w = outside_world("rank-outside-hops");
    let cfg = outside_config(&w, "trust-hops.json", |v| v["rank"]["outside"]["minHops"] = 2.into());
    let m = members_arg(&w);
    w.rank(&["--month", "2026-03", "--members", &m, "--config", &cfg, "--label", "h"]);
    let dir = w.log.join("rank/h");
    let posts = tsv(&dir.join("outside.tsv"));
    assert!(find(&posts, "uri", &uri(O3, "o3a")).is_none(), "one hop is nearer than two");
    assert!(find(&posts, "uri", &uri(O1, "o1a")).is_some(), "two hops is not");
    assert!(find(&posts, "uri", &uri(O2, "o2b")).is_some(), "no known path is kept");
    assert_eq!(meta(&dir)["outside"]["counts"]["postsNearerThanMinHops"], 1);
    let ranks: Vec<String> = posts.iter().map(|r| r["rank"].clone()).collect();
    assert_eq!(ranks, (1..=posts.len()).map(|i| i.to_string()).collect::<Vec<_>>());
}

#[test]
fn outside_is_deterministic_takes_a_did_list_and_is_absent_without_members() {
    let w = outside_world("rank-outside-det");
    let cfg = outside_config(&w, "trust.json", |_| {});
    let m = members_arg(&w);
    let files = ["outside.tsv", "outside-threads.tsv", "rank.json", "posts.tsv"];
    let read = |label: &str| files.iter().map(|f| std::fs::read(w.log.join(format!("rank/{label}/{f}"))).unwrap()).collect::<Vec<_>>();
    w.rank(&["--month", "2026-03", "--members", &m, "--config", &cfg, "--label", "a"]);
    let first = read("a");
    w.rank(&["--month", "2026-03", "--members", &m, "--config", &cfg, "--label", "a"]);
    assert_eq!(read("a"), first, "byte-identical");

    // A plain DID-per-line file gives the same lists.
    let txt = w.dir.join("members.txt");
    std::fs::write(&txt, format!("# the cluster\n{M1}\n{M2}\n{M3}\n")).unwrap();
    w.rank(&["--month", "2026-03", "--members", txt.to_str().unwrap(), "--config", &cfg, "--label", "b"]);
    assert_eq!(read("b")[..2], first[..2]);

    // Without --members nothing about the outside is written.
    w.rank(&["--month", "2026-03", "--config", &cfg, "--label", "c"]);
    assert!(!w.log.join("rank/c/outside.tsv").exists() && !w.log.join("rank/c/outside-threads.tsv").exists());
    assert!(meta(&w.log.join("rank/c")).get("outside").is_none());
    let head = std::fs::read_to_string(w.log.join("rank/c/threads.tsv")).unwrap();
    assert!(head.starts_with("rank\tscore\troot\tauthor\tmonth\tposts\tactors\troot_known\n"), "threads.tsv as before");
    assert_eq!(std::fs::read(w.log.join("rank/c/posts.tsv")).unwrap(), first[3], "posts.tsv does not depend on --members");

    // --all-months ranks the outside month by month, as the main lists.
    w.rank(&["--all-months", "--members", &m, "--config", &cfg, "--label", "all"]);
    let all = tsv(&w.log.join("rank/all/outside.tsv"));
    assert!(!all.is_empty() && all.iter().all(|r| r["month"] == "2026-03"), "{all:?}");

    // A members file with neither array is refused.
    let bad = w.dir.join("bad.json");
    std::fs::write(&bad, r#"{ "accounts": [] }"#).unwrap();
    let (code, _, err) = trust(&["rank", "--dir", w.l(), "--seeds", &w.seeds, "--month", "2026-03", "--members", bad.to_str().unwrap()]);
    assert_eq!(code, 1, "{err}");
}
