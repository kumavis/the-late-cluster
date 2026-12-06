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
