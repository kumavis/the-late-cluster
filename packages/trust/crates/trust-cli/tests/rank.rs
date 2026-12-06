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
    for k in ["path", "episodesPath"] {
        if let Some(p) = v["rank"]["featured"][k].as_str() {
            v["rank"]["featured"][k] = base.join(p).to_str().unwrap().into();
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
    assert!(
        head.starts_with("rank\tscore\trawScore\tfeaturedFactor\troot\tauthor\tmonth\tposts\tactors\troot_known\n"),
        "threads.tsv as before, with the featured columns"
    );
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

// --- featured authors (`rank.featured`) and `--restart` ---------------------------------------

/// A ledger in the world's folder: three aired episodes (e1, e2, e3, a fortnight apart), a draft
/// between them, and a tracker. W was in e3 (k = 1), V last in e2 (k = 2), U counts only in e1
/// (k = 3; its e3 appearance is marked not aired, and e-draft did not air), and the seed S was in
/// e3 too: S writes nothing here, but acts on everything.
fn ledger(w: &World, e3_date: &str) -> PathBuf {
    let dir = w.dir.join("ledger");
    std::fs::create_dir_all(&dir).unwrap();
    for (id, aired, date) in
        [("e1", true, "2026-01-01"), ("e2", true, "2026-01-15"), ("e-draft", false, "2026-01-20"), ("e3", true, e3_date)]
    {
        std::fs::write(
            dir.join(format!("{id}.json")),
            serde_json::json!({ "id": id, "aired": aired, "date": date, "guests": [] }).to_string(),
        )
        .unwrap();
    }
    let ap = |e: &str, role: &str| serde_json::json!({ "episode": e, "date": "2026-01-01", "role": role });
    let tracker = serde_json::json!({
        W: { "handle": "w.example", "appearances": [ap("e3", "spoke")] },
        V: { "handle": "v.example", "appearances": [ap("e1", "shown"), ap("e2", "spoke")] },
        U: { "handle": "u.example", "appearances": [
            ap("e1", "shown"),
            ap("e-draft", "spoke"),
            { "episode": "e3", "date": "2026-01-29", "role": "spoke", "aired": false },
        ] },
        S: { "handle": "s.example", "appearances": [ap("e3", "shown")] },
    });
    let p = dir.join("featured.json");
    std::fs::write(&p, serde_json::to_string_pretty(&tracker).unwrap()).unwrap();
    p
}

fn featured_config(w: &World, name: &str, tracker: &Path, edit: impl FnOnce(&mut serde_json::Value)) -> String {
    let t = tracker.to_str().unwrap().to_string();
    config_with(w, name, |v| {
        v["rank"]["featured"]["path"] = t.into();
        v["rank"]["featured"]["episodesPath"] = serde_json::Value::Null;
        edit(v);
    })
}

fn factor_of(rows: &Rows, key: &str, value: &str) -> (f64, f64, String) {
    let r = find(rows, key, value).unwrap_or_else(|| panic!("{value} not listed"));
    (r["score"].parse().unwrap(), r["rawScore"].parse().unwrap(), r["featuredFactor"].clone())
}

#[test]
fn featured_authors_are_dampened_by_aired_episodes_since_and_their_actions_count_fully() {
    let w = World::new("rank-featured");
    let tracker = ledger(&w, "2026-01-29");
    let cfg = featured_config(&w, "trust-f.json", &tracker, |_| {});
    let base = [RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--exclude", &w.ex_x, "--config", &cfg];
    w.rank(&[&base[..], &["--label", "f"]].concat());
    let (feb, mar) = (w.t("2026-02"), w.t("2026-03"));
    let dir = w.log.join("rank/f");
    let posts = tsv(&dir.join("posts.tsv"));

    // W: the latest aired episode, 0.5. S, featured too, still counts in full as an actor.
    let (score, raw, f) = factor_of(&posts, "uri", &uri(W, "w1"));
    close(&raw.to_string(), 2.0 * mar[S] + 3.0 * mar[U] + 3.0 * mar[V]);
    assert_eq!(f, "0.5");
    close(&score.to_string(), 0.5 * raw);
    // V: last in e2, two aired episodes ago, 0.75. U: only e1 counts (e3 marked not aired,
    // e-draft did not air), three ago, 0.875.
    let (score, raw, f) = factor_of(&posts, "uri", &uri(V, "v1"));
    close(&raw.to_string(), 2.0 * feb[S] + mar[U]);
    assert_eq!(f, "0.75");
    close(&score.to_string(), 0.75 * raw);
    let (score, raw, f) = factor_of(&posts, "uri", &uri(U, "u1"));
    close(&raw.to_string(), mar[S]); // S's like alone: a featured account's like counts in full
    assert_eq!(f, "0.875");
    close(&score.to_string(), 0.875 * raw);
    // Ranked by the dampened score, ranks without a gap.
    let scores: Vec<f64> = posts.iter().map(|r| r["score"].parse().unwrap()).collect();
    assert!(scores.windows(2).all(|p| p[0] >= p[1]), "{scores:?}");
    assert_eq!(posts.iter().map(|r| r["rank"].clone()).collect::<Vec<_>>(), (1..=posts.len()).map(|i| i.to_string()).collect::<Vec<_>>());

    // Threads by their root author: w1's thread holds U's u1, and is W's.
    let threads = tsv(&dir.join("threads.tsv"));
    assert_eq!(factor_of(&threads, "root", &uri(W, "w1")).2, "0.5");
    assert_eq!(factor_of(&threads, "root", &uri(V, "v1")).2, "0.75");

    let m = meta(&dir);
    let fm = &m["featured"];
    assert_eq!(fm["enabled"], true);
    assert_eq!(fm["airedEpisodes"], serde_json::json!(["e1", "e2", "e3"]));
    assert_eq!(fm["accountsDampened"], 4, "W, V, U and S");
    assert_eq!(
        fm["byFactor"],
        serde_json::json!([{ "k": 1, "factor": 0.5, "accounts": 2 }, { "k": 2, "factor": 0.75, "accounts": 1 }, { "k": 3, "factor": 0.875, "accounts": 1 }])
    );
    assert_eq!(fm["written"]["postsDampened"], 3);
    assert!(!fm.to_string().contains("did:"), "counts only: {fm}");

    // Trust is untouched: the same vectors are reused with the dampening on or off.
    let (out, _) = w.rank(&[&base[..], &["--label", "off", "--no-featured"]].concat());
    assert!(out.contains("solved for none"), "the ledger is not part of the trust key: {out}");
    assert_eq!((w.t("2026-02"), w.t("2026-03")), (feb, mar));
    let off = tsv(&w.log.join("rank/off/posts.tsv"));
    let (score, raw, f) = factor_of(&off, "uri", &uri(W, "w1"));
    assert_eq!((score, f.as_str()), (raw, "1"));
    assert_eq!(meta(&w.log.join("rank/off"))["featured"], serde_json::json!({ "enabled": false, "why": "--no-featured" }));

    // --featured-factor replaces lastFactor: 0.2, then 0.6, 0.8.
    w.rank(&[&base[..], &["--label", "ff", "--featured-factor", "0.2"]].concat());
    let ff = tsv(&w.log.join("rank/ff/posts.tsv"));
    let fl = |u: &str| factor_of(&ff, "uri", u).2.parse::<f64>().unwrap();
    close(&fl(&uri(W, "w1")).to_string(), 0.2);
    close(&fl(&uri(V, "v1")).to_string(), 0.6);
    close(&fl(&uri(U, "u1")).to_string(), 0.8);
    assert_eq!(meta(&w.log.join("rank/ff"))["featured"]["lastFactorFrom"], "--featured-factor");

    // Only some roles: with "spoke" alone, U's one counted appearance (shown) no longer counts.
    let spoke = featured_config(&w, "trust-spoke.json", &tracker, |v| v["rank"]["featured"]["roles"] = serde_json::json!(["spoke"]));
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--exclude", &w.ex_x, "--config", &spoke, "--label", "spoke"]);
    let sp = tsv(&w.log.join("rank/spoke/posts.tsv"));
    assert_eq!(factor_of(&sp, "uri", &uri(U, "u1")).2, "1");
    assert_eq!(factor_of(&sp, "uri", &uri(V, "v1")).2, "0.75");

    // The config's switch.
    let cfg_off = featured_config(&w, "trust-off.json", &tracker, |v| v["rank"]["featured"]["enabled"] = false.into());
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--exclude", &w.ex_x, "--config", &cfg_off, "--label", "cfg-off"]);
    assert_eq!(factor_of(&tsv(&w.log.join("rank/cfg-off/posts.tsv")), "uri", &uri(W, "w1")).2, "1");
}

#[test]
fn as_of_episode_and_the_windows_end_decide_which_episodes_have_aired() {
    let w = World::new("rank-featured-asof");
    let tracker = ledger(&w, "2026-01-29");
    let cfg = featured_config(&w, "trust-f.json", &tracker, |_| {});
    let base = [RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--exclude", &w.ex_x, "--config", &cfg];

    // As if e2 were the latest: W's e3 has not happened, V is k = 1, U k = 2.
    w.rank(&[&base[..], &["--label", "e2", "--as-of-episode", "e2"]].concat());
    let posts = tsv(&w.log.join("rank/e2/posts.tsv"));
    assert_eq!(factor_of(&posts, "uri", &uri(W, "w1")).2, "1");
    assert_eq!(factor_of(&posts, "uri", &uri(V, "v1")).2, "0.5");
    assert_eq!(factor_of(&posts, "uri", &uri(U, "u1")).2, "0.75");
    let m = meta(&w.log.join("rank/e2"));
    assert_eq!(m["featured"]["airedEpisodes"], serde_json::json!(["e1", "e2"]));
    assert_eq!(m["featured"]["asOf"], serde_json::json!({ "episode": "e2" }));
    // Re-run: byte-identical.
    let first = std::fs::read(w.log.join("rank/e2/posts.tsv")).unwrap();
    w.rank(&[&base[..], &["--label", "e2", "--as-of-episode", "e2"]].concat());
    assert_eq!(std::fs::read(w.log.join("rank/e2/posts.tsv")).unwrap(), first);

    // A draft, or an unknown id, is refused.
    for bad in ["e-draft", "e9"] {
        let (code, _, err) = trust(&[&["rank", "--dir", w.l(), "--seeds", &w.seeds], &base[..], &["--as-of-episode", bad]].concat());
        assert_eq!(code, 1, "{err}");
        assert!(err.contains("--as-of-episode"), "{err}");
    }
    let (code, _, _) =
        trust(&[&["rank", "--dir", w.l(), "--seeds", &w.seeds], &base[..], &["--no-featured", "--featured-factor", "0.3"]].concat());
    assert_eq!(code, 2);
    let (code, _, _) = trust(&[&["rank", "--dir", w.l(), "--seeds", &w.seeds], &base[..], &["--featured-factor", "1.5"]].concat());
    assert_eq!(code, 2);

    // An episode dated after the window's end has not aired yet as far as this window goes.
    let tracker = ledger(&w, "2026-06-01");
    let cfg = featured_config(&w, "trust-late.json", &tracker, |_| {});
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--exclude", &w.ex_x, "--config", &cfg, "--label", "late"]);
    let posts = tsv(&w.log.join("rank/late/posts.tsv"));
    assert_eq!(factor_of(&posts, "uri", &uri(W, "w1")).2, "1");
    assert_eq!(factor_of(&posts, "uri", &uri(V, "v1")).2, "0.5");
    let m = meta(&w.log.join("rank/late"));
    assert_eq!(m["featured"]["airedEpisodes"], serde_json::json!(["e1", "e2"]));
    assert_eq!(m["featured"]["asOf"]["time"], "2026-04-01T00:00:00Z");

    // A missing tracker is an error while the dampening is on.
    let gone = featured_config(&w, "trust-gone.json", &w.dir.join("nowhere/featured.json"), |_| {});
    let (code, _, err) = trust(&["rank", "--dir", w.l(), "--seeds", &w.seeds, "--month", "2026-03", "--config", &gone]);
    assert_eq!(code, 1);
    assert!(err.contains("--no-featured"), "{err}");
    let (code, _, err) = trust(&["rank", "--dir", w.l(), "--seeds", &w.seeds, "--month", "2026-03", "--config", &gone, "--no-featured"]);
    assert_eq!(code, 0, "{err}");
}

/// Drop the two featured columns from a TSV.
fn without_featured_columns(text: &str) -> String {
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next().unwrap().split('\t').collect();
    let keep: Vec<usize> = (0..head.len()).filter(|&i| head[i] != "rawScore" && head[i] != "featuredFactor").collect();
    std::iter::once(head)
        .chain(lines.map(|l| l.split('\t').collect()))
        .map(|f: Vec<&str>| keep.iter().map(|&i| f[i]).collect::<Vec<_>>().join("\t") + "\n")
        .collect()
}

#[test]
fn off_gives_the_ranking_as_before_apart_from_the_new_columns() {
    let w = World::new("rank-featured-off");
    let tracker = ledger(&w, "2026-01-29");
    let cfg = featured_config(&w, "trust-f.json", &tracker, |_| {});
    let base = [RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--config", &cfg];
    w.rank(&[&base[..], &["--label", "off", "--no-featured"]].concat());
    w.rank(&[&base[..], &["--label", "on"]].concat());
    let read = |label: &str, f: &str| std::fs::read_to_string(w.log.join(format!("rank/{label}/{f}"))).unwrap();

    // Off: score is rawScore and the factor is 1 on every row; without the two columns the files
    // are the ones this command wrote before them.
    for f in ["posts.tsv", "threads.tsv"] {
        for r in tsv(&w.log.join(format!("rank/off/{f}"))) {
            assert_eq!((r["score"].as_str(), r["featuredFactor"].as_str()), (r["rawScore"].as_str(), "1"), "{f}");
        }
    }
    assert!(
        without_featured_columns(&read("off", "posts.tsv"))
            .starts_with("rank\tscore\turi\tauthor\tmonth\tactors\treplies\tquotes\treposts\tlikes\tthread_root\ttext_known\n")
    );
    assert!(
        without_featured_columns(&read("off", "threads.tsv")).starts_with("rank\tscore\troot\tauthor\tmonth\tposts\tactors\troot_known\n")
    );
    // A ledger that names nobody here gives the same lists as off.
    let empty = w.dir.join("empty/featured.json");
    std::fs::create_dir_all(empty.parent().unwrap()).unwrap();
    std::fs::write(&empty, "{}").unwrap();
    let cfg_empty = featured_config(&w, "trust-empty.json", &empty, |_| {});
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--config", &cfg_empty, "--label", "empty"]);
    for f in ["posts.tsv", "threads.tsv", "accounts.tsv", "hydrate.txt"] {
        assert_eq!(read("empty", f), read("off", f), "{f}");
    }
    // On: accounts.tsv is the same (trust is untouched); the lists keep their rows, re-ranked.
    assert_eq!(read("on", "accounts.tsv"), read("off", "accounts.tsv"));
    let key = |label: &str, f: &str| {
        let mut v: Vec<(String, String)> =
            tsv(&w.log.join(format!("rank/{label}/{f}"))).iter().map(|r| (r["rank"].clone(), r["rawScore"].clone())).collect();
        v.sort_by(|a, b| a.1.cmp(&b.1));
        v.into_iter().map(|x| x.1).collect::<Vec<_>>()
    };
    assert_eq!(key("on", "posts.tsv"), key("off", "posts.tsv"), "the same raw scores");
}

#[test]
fn the_outside_ranking_is_dampened_too() {
    let w = outside_world("rank-outside-featured");
    let dir = w.dir.join("ledger");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("e1.json"), r#"{ "id": "e1", "aired": true, "date": "2026-02-01" }"#).unwrap();
    // O1 was on the show; so was M1, whose reply to o1a still counts in full.
    let tracker = dir.join("featured.json");
    std::fs::write(
        &tracker,
        serde_json::json!({
            O1: { "handle": "o1.example", "appearances": [{ "episode": "e1", "date": "2026-02-01", "role": "spoke" }] },
            M1: { "handle": "m1.example", "appearances": [{ "episode": "e1", "date": "2026-02-01", "role": "shown" }] },
        })
        .to_string(),
    )
    .unwrap();
    let t = tracker.to_str().unwrap().to_string();
    let cfg = outside_config(&w, "trust-of.json", |v| {
        v["rank"]["featured"] = serde_json::json!({ "path": t, "episodesPath": null });
    });
    let m = members_arg(&w);
    w.rank(&["--month", "2026-03", "--members", &m, "--config", &cfg, "--label", "of"]);
    let mar = w.t("2026-03");
    let d = w.log.join("rank/of");
    let posts = tsv(&d.join("outside.tsv"));
    let (score, raw, f) = factor_of(&posts, "uri", &uri(O1, "o1a"));
    close(&raw.to_string(), 3.0 * mar[M1] + mar[M2] + mar[M3]);
    assert_eq!(f, "0.5");
    close(&score.to_string(), 0.5 * raw);
    assert_eq!(factor_of(&posts, "uri", &uri(O2, "o2b")).2, "1");
    let threads = tsv(&d.join("outside-threads.tsv"));
    assert_eq!(factor_of(&threads, "root", &uri(O1, "o1a")).2, "0.5");
    // M1's own thread in the main ranking is dampened as M1's.
    assert_eq!(factor_of(&tsv(&d.join("threads.tsv")), "root", &uri(M1, "m1a")).2, "0.5");
    let fm = &meta(&d)["featured"];
    assert!(fm["written"]["outsidePostsDampened"].as_u64().unwrap() >= 1);
    assert!(fm["written"]["outsideThreadsDampened"].as_u64().unwrap() >= 1);
}

#[test]
fn restart_overrides_are_kept_apart_from_the_default_vectors() {
    let w = World::new("rank-restart");
    let (out, _) = w.rank(&["--month", "2026-03"]);
    assert!(out.contains("solved for 2026-03"), "{out}");
    let bin = w.log.join("trust/2026-03.bin");
    let default = std::fs::read(&bin).unwrap();
    let key = std::fs::read(w.log.join("trust/2026-03.key")).unwrap();

    let (out, _) = w.rank(&["--month", "2026-03", "--restart", "0.05"]);
    assert!(out.contains("solved for 2026-03"), "{out}");
    let other = w.log.join("trust/restart-0.05/2026-03.bin");
    assert_ne!(std::fs::read(&other).unwrap(), default, "another restart, another vector");
    assert_eq!(std::fs::read(&bin).unwrap(), default, "the default vector is not overwritten");
    assert_eq!(std::fs::read(w.log.join("trust/2026-03.key")).unwrap(), key);
    assert_ne!(std::fs::read(w.log.join("trust/restart-0.05/2026-03.key")).unwrap(), key, "the override is in the key");
    let d = w.log.join("rank/2026-03-restart-0.05");
    assert!(d.join("posts.tsv").exists(), "the default label says which restart");
    let m = meta(&d);
    assert_eq!(m["restart"], serde_json::json!({ "value": 0.05, "override": true, "vectors": "trust/restart-0.05" }));
    assert_eq!(meta(&w.log.join("rank/2026-03"))["restart"]["override"], false);

    // Both sets are reused afterwards; the config's own value is no override.
    let (out, _) = w.rank(&["--month", "2026-03"]);
    assert!(out.contains("solved for none, reused for 2026-03"), "{out}");
    let (out, _) = w.rank(&["--month", "2026-03", "--restart", "0.05"]);
    assert!(out.contains("solved for none, reused for 2026-03"), "{out}");
    let (out, _) = w.rank(&["--month", "2026-03", "--restart", "0.15", "--label", "same"]);
    assert!(out.contains("solved for none, reused for 2026-03"), "{out}");

    // solve and frontier take it too; solve writes beside the override's vectors.
    let (code, out, err) = trust(&["solve", "--dir", w.l(), "--seeds", &w.seeds, "--month", "2026-02", "--restart", "0.05"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("restart-0.05"), "{out}");
    assert!(w.log.join("trust/restart-0.05/2026-02.bin").exists() && !w.log.join("trust/2026-02.bin").exists());
    let (code, _, err) = trust(&["frontier", "--dir", w.l(), "--seeds", &w.seeds, "--restart", "0.05"]);
    assert_eq!(code, 0, "{err}");
    for cmd in ["solve", "frontier", "rank", "crawl"] {
        let (code, _, err) = trust(&[cmd, "--dir", w.l(), "--seeds", &w.seeds, "--month", "2026-03", "--restart", "1.5"]);
        assert_eq!(code, 2, "{cmd}: {err}");
        assert!(err.contains("--restart must be between 0 and 1"), "{cmd}: {err}");
    }
}

/// A ledger of aired episodes `(id, date)` and a tracker of `(did, [episodes])`, in the world's
/// folder under `name`.
fn small_ledger(w: &World, name: &str, episodes: &[(&str, &str)], featured: &[(&str, &[&str])]) -> PathBuf {
    let dir = w.dir.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for (id, date) in episodes {
        std::fs::write(dir.join(format!("{id}.json")), serde_json::json!({ "id": id, "aired": true, "date": date }).to_string()).unwrap();
    }
    let mut tracker = serde_json::Map::new();
    for (did, eps) in featured {
        let apps: Vec<serde_json::Value> =
            eps.iter().map(|e| serde_json::json!({ "episode": e, "date": "2026-01-01", "role": "spoke" })).collect();
        tracker.insert(did.to_string(), serde_json::json!({ "handle": "x.example", "appearances": apps }));
    }
    let p = dir.join("featured.json");
    std::fs::write(&p, serde_json::Value::Object(tracker).to_string()).unwrap();
    p
}

fn factor_in_month(rows: &Rows, key: &str, value: &str, month: &str) -> String {
    rows.iter().find(|r| r[key] == value && r["month"] == month).unwrap_or_else(|| panic!("{value} not listed in {month}"))["featuredFactor"]
        .clone()
}

#[test]
fn all_months_dampens_each_month_as_of_its_own_end() {
    let w = World::new("rank-featured-per-month");
    // e1 aired in January with W; e2 on 15 March with V. February is ranked as of 1 March, when
    // only e1 had aired: V is not dampened there. March is ranked as of 1 April: V is the latest
    // guest (0.5) and W is one episode further back (0.75).
    let tracker = small_ledger(&w, "ledger-pm", &[("e1", "2026-01-01"), ("e2", "2026-03-15")], &[(W, &["e1"]), (V, &["e2"])]);
    let cfg = featured_config(&w, "trust-pm.json", &tracker, |_| {});
    w.rank(&["--all-months", "--config", &cfg, "--label", "pm"]);
    let dir = w.log.join("rank/pm");
    let posts = tsv(&dir.join("posts.tsv"));
    let v1 = uri(V, "v1");
    assert_eq!(factor_in_month(&posts, "uri", &v1, "2026-02"), "1", "e2 had not aired by the end of February");
    assert_eq!(factor_in_month(&posts, "uri", &v1, "2026-03"), "0.5");
    assert_eq!(factor_in_month(&posts, "uri", &uri(W, "w1"), "2026-03"), "0.75");
    let threads = tsv(&dir.join("threads.tsv"));
    assert_eq!(factor_in_month(&threads, "root", &v1, "2026-02"), "1");
    assert_eq!(factor_in_month(&threads, "root", &v1, "2026-03"), "0.5");

    let fm = &meta(&dir)["featured"];
    assert_eq!(fm["perMonth"], true);
    assert_eq!(fm["airedEpisodes"], serde_json::json!(["e1", "e2"]), "the window's end, as before");
    assert_eq!(fm["byMonth"]["2026-02"]["airedEpisodes"], serde_json::json!(["e1"]));
    assert_eq!(fm["byMonth"]["2026-02"]["asOf"]["time"], "2026-03-01T00:00:00Z");
    assert_eq!(fm["byMonth"]["2026-02"]["byFactor"], serde_json::json!([{ "k": 1, "factor": 0.5, "accounts": 1 }]));
    assert_eq!(fm["byMonth"]["2026-03"]["airedEpisodes"], serde_json::json!(["e1", "e2"]));
    assert_eq!(
        fm["byMonth"]["2026-03"]["byFactor"],
        serde_json::json!([{ "k": 1, "factor": 0.5, "accounts": 1 }, { "k": 2, "factor": 0.75, "accounts": 1 }])
    );
    assert!(!fm.to_string().contains("did:"), "counts only: {fm}");

    // Deterministic.
    let first = std::fs::read(dir.join("posts.tsv")).unwrap();
    w.rank(&["--all-months", "--config", &cfg, "--label", "pm"]);
    assert_eq!(std::fs::read(dir.join("posts.tsv")).unwrap(), first);

    // A single window keeps one as-of point, its end: no byMonth.
    w.rank(&[RANGE[0], RANGE[1], RANGE[2], RANGE[3], "--config", &cfg, "--label", "range"]);
    let fm = &meta(&w.log.join("rank/range"))["featured"];
    assert!(fm.get("byMonth").is_none());
    assert_eq!(factor_of(&tsv(&w.log.join("rank/range/posts.tsv")), "uri", &v1).2, "0.5");
}

#[test]
fn empty_episodes_count_by_default_and_can_be_skipped() {
    let w = World::new("rank-featured-empty");
    // e2 featured nobody. V was in e1, W in e3.
    let eps = [("e1", "2026-01-01"), ("e2", "2026-01-15"), ("e3", "2026-01-29")];
    let tracker = small_ledger(&w, "ledger-empty", &eps, &[(V, &["e1"]), (W, &["e3"])]);
    let cfg = featured_config(&w, "trust-e.json", &tracker, |_| {});
    let base = ["--month", "2026-03", "--config", &cfg];

    // Default (countEmptyEpisodes true): e2 counts, so V is three aired episodes back.
    w.rank(&[&base[..], &["--label", "count"]].concat());
    let p = tsv(&w.log.join("rank/count/posts.tsv"));
    assert_eq!(factor_of(&p, "uri", &uri(V, "v1")).2, "0.875");
    assert_eq!(factor_of(&p, "uri", &uri(W, "w1")).2, "0.5");
    let fm = &meta(&w.log.join("rank/count"))["featured"];
    assert_eq!(fm["countEmptyEpisodes"], true);
    assert_eq!(fm["emptyEpisodesSkipped"], serde_json::json!([]));

    // --skip-empty-episodes: e2 is left out of k, so V is two back.
    w.rank(&[&base[..], &["--label", "skip", "--skip-empty-episodes"]].concat());
    let p = tsv(&w.log.join("rank/skip/posts.tsv"));
    assert_eq!(factor_of(&p, "uri", &uri(V, "v1")).2, "0.75");
    assert_eq!(factor_of(&p, "uri", &uri(W, "w1")).2, "0.5");
    let fm = &meta(&w.log.join("rank/skip"))["featured"];
    assert_eq!(fm["countEmptyEpisodes"], false);
    assert_eq!(fm["countEmptyEpisodesFrom"], "--skip-empty-episodes");
    assert_eq!(fm["emptyEpisodesSkipped"], serde_json::json!(["e2"]));
    assert_eq!(fm["airedEpisodes"], serde_json::json!(["e1", "e3"]));

    // The config's switch does the same.
    let cfg_skip = featured_config(&w, "trust-e-skip.json", &tracker, |v| v["rank"]["featured"]["countEmptyEpisodes"] = false.into());
    w.rank(&["--month", "2026-03", "--config", &cfg_skip, "--label", "cfg-skip"]);
    assert_eq!(std::fs::read(w.log.join("rank/cfg-skip/posts.tsv")).unwrap(), std::fs::read(w.log.join("rank/skip/posts.tsv")).unwrap());
    assert_eq!(meta(&w.log.join("rank/cfg-skip"))["featured"]["countEmptyEpisodesFrom"], "rank.featured.countEmptyEpisodes");

    // With --no-featured it is refused as a bad argument.
    let (code, _, err) =
        trust(&["rank", "--dir", w.l(), "--seeds", &w.seeds, "--month", "2026-03", "--no-featured", "--skip-empty-episodes"]);
    assert_eq!(code, 2, "{err}");
}

// --- --all-months: every month ranked as its own window ---------------------------------------

/// A TSV's rows for one month, without the columns that number rows across the file.
fn month_rows(rows: &Rows, month: &str) -> Vec<BTreeMap<String, String>> {
    rows.iter()
        .filter(|r| r["month"] == month)
        .map(|r| r.iter().filter(|(k, _)| *k != "rank" && *k != "monthRank").map(|(k, v)| (k.clone(), v.clone())).collect())
        .collect()
}

/// A single window's rows without `rank`.
fn without_rank(rows: &Rows) -> Vec<BTreeMap<String, String>> {
    rows.iter().map(|r| r.iter().filter(|(k, _)| *k != "rank").map(|(k, v)| (k.clone(), v.clone())).collect()).collect()
}

/// The base world, with Y liking both of V's posts in March: V roots a thread in February (v1,
/// S's repost) and two in March (v1 again, U's like, and v2). With the cluster S and U alone and
/// a floor of one cluster account, V, W and X are outside, so the outside ranking spans both
/// months too.
fn two_month_world(name: &str) -> (World, String, String) {
    let w = World::new(name);
    let y = "did:plc:yyyyyyyyyyyyyyyyyyyyyyyy";
    let mut ry = Repo::new(y);
    ry.add("app.bsky.feed.like", "l1", like(&uri(V, "v1"), "2026-03-13T00:00:00Z"));
    ry.add("app.bsky.feed.like", "l2", like(&uri(V, "v2"), "2026-03-13T00:00:00Z"));
    extract(&w.dir, &w.log, &ry);
    let members = w.dir.join("members.txt");
    std::fs::write(&members, format!("{U}\n")).unwrap();
    let cfg = config_with(&w, "trust-2m.json", |v| {
        v["rank"]["outside"]["minMemberActors"] = 1.into();
        v["rank"]["outside"]["maxPerAuthor"] = 1.into();
    });
    let m = members.to_str().unwrap().to_string();
    (w, m, cfg)
}

#[test]
fn all_months_ranks_each_month_exactly_as_a_single_month_run() {
    let (w, members, cfg) = two_month_world("rank-all-equals-month");
    let common = ["--members", &members, "--config", &cfg, "--max-per-author", "1"];
    w.rank(&[&common[..], &["--all-months", "--per-month", "50", "--label", "all"]].concat());
    for m in ["2026-02", "2026-03"] {
        w.rank(&[&common[..], &["--month", m, "--top", "50", "--label", m]].concat());
    }
    let all = w.log.join("rank/all");
    for f in ["posts.tsv", "threads.tsv", "outside.tsv", "outside-threads.tsv"] {
        let whole = tsv(&all.join(f));
        // Ranks across the file run on without a gap, ranked by score; monthRank is each row's
        // place in its own month.
        assert_eq!(
            whole.iter().map(|r| r["rank"].clone()).collect::<Vec<_>>(),
            (1..=whole.len()).map(|i| i.to_string()).collect::<Vec<_>>()
        );
        let scores: Vec<f64> = whole.iter().map(|r| r["score"].parse().unwrap()).collect();
        assert!(scores.windows(2).all(|p| p[0] >= p[1]), "{f}: {scores:?}");
        let mut months_seen = 0;
        for m in ["2026-02", "2026-03"] {
            let single = tsv(&w.log.join(format!("rank/{m}/{f}")));
            assert_eq!(month_rows(&whole, m), without_rank(&single), "{f} {m}: row for row as the single month's run");
            let month_ranks: Vec<String> = whole.iter().filter(|r| r["month"] == m).map(|r| r["monthRank"].clone()).collect();
            assert_eq!(
                month_ranks,
                single.iter().map(|r| r["rank"].clone()).collect::<Vec<_>>(),
                "{f} {m}: monthRank is the single run's rank"
            );
            months_seen += usize::from(!single.is_empty());
        }
        assert_eq!(
            whole.len(),
            ["2026-02", "2026-03"].iter().map(|m| tsv(&w.log.join(format!("rank/{m}/{f}"))).len()).sum::<usize>(),
            "{f}"
        );
        assert!(months_seen == 2 || f.starts_with("outside"), "{f}: both months hold rows");
    }

    // The author cap is per month: V holds one thread in February and one in March.
    let threads = tsv(&all.join("threads.tsv"));
    let v_in = |m: &str| threads.iter().filter(|t| t["author"] == V && t["month"] == m).count();
    assert_eq!((v_in("2026-02"), v_in("2026-03")), (1, 1));
    let outside = tsv(&all.join("outside.tsv"));
    assert_eq!(outside.iter().filter(|r| r["author"] == V && r["month"] == "2026-02").count(), 1);
    assert_eq!(outside.iter().filter(|r| r["author"] == V && r["month"] == "2026-03").count(), 1, "the outside cap is per month too");

    // rank.json: byMonth holds every month's own counts, the single runs' counts exactly; the
    // year's counts are their sums.
    let meta_all = meta(&all);
    let by = meta_all["byMonth"].as_array().unwrap();
    assert_eq!(by.iter().map(|b| b["month"].as_str().unwrap()).collect::<Vec<_>>(), vec!["2026-02", "2026-03"]);
    for (b, m) in by.iter().zip(["2026-02", "2026-03"]) {
        let single = meta(&w.log.join(format!("rank/{m}")));
        for k in [
            "postsScored",
            "postsWritten",
            "threadsScored",
            "threadsOverAuthorCap",
            "threadsWritten",
            "threadAuthorsWritten",
            "actionsCounted",
        ] {
            assert_eq!(b[k], single["counts"][k], "{m} {k}");
        }
        assert_eq!(b["actionsInWindow"], single["counts"]["actionsInWindow"], "{m}");
        for k in [
            "postsScored",
            "postsWritten",
            "postsOverAuthorCap",
            "threadsScored",
            "threadsWritten",
            "threadsOverAuthorCap",
            "actionsCounted",
        ] {
            assert_eq!(b["outside"][k], single["outside"]["counts"][k], "{m} outside {k}");
        }
        assert_eq!(b["outside"]["authorsWritten"], single["outside"]["counts"]["authorsWritten"], "{m}");
    }
    let sum = |k: &str| by.iter().map(|b| b[k].as_u64().unwrap()).sum::<u64>();
    for k in ["postsScored", "postsWritten", "threadsScored", "threadsOverAuthorCap", "threadsWritten", "actionsCounted", "actionsInWindow"]
    {
        assert_eq!(meta_all["counts"][k].as_u64().unwrap(), sum(k), "{k}");
    }
    assert_eq!(meta_all["counts"]["threadsOverAuthorCap"], 1, "V's second March thread");
    assert!(meta_all["counts"]["note"].as_str().unwrap().contains("each month"));
    let osum = |k: &str| by.iter().map(|b| b["outside"][k].as_u64().unwrap()).sum::<u64>();
    for k in ["postsScored", "postsWritten", "threadsWritten", "postsOverAuthorCap"] {
        assert_eq!(meta_all["outside"]["counts"][k].as_u64().unwrap(), osum(k), "outside {k}");
    }
    assert!(meta(&w.log.join("rank/2026-03")).get("byMonth").is_none(), "a single window has no byMonth");

    // --per-month cuts within the month, after the cap, as --top does for one month.
    w.rank(&[&common[..], &["--all-months", "--per-month", "1", "--label", "one"]].concat());
    let one = tsv(&w.log.join("rank/one/threads.tsv"));
    for m in ["2026-02", "2026-03"] {
        w.rank(&[&common[..], &["--month", m, "--top", "1", "--label", &format!("{m}-one")]].concat());
        assert_eq!(month_rows(&one, m), without_rank(&tsv(&w.log.join(format!("rank/{m}-one/threads.tsv")))), "{m}");
    }
}

fn trust_now(now: &str, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_trust")).env("TRUST_NOW", now).args(args).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
}

#[test]
fn featured_as_of_now_dampens_every_month_by_todays_ledger() {
    let w = World::new("rank-featured-now");
    // V was a guest in November 2026, long after the log's months (February and March).
    let tracker = small_ledger(&w, "ledger-now", &[("e1", "2026-11-20")], &[(V, &["e1"])]);
    let cfg = featured_config(&w, "trust-now.json", &tracker, |_| {});
    let base = ["rank", "--dir", w.l(), "--seeds", &w.seeds, "--exclude", &w.ex_z, "--config", &cfg];
    let now = "2026-12-06T00:00:00Z";
    let run = |extra: &[&str]| {
        let (code, out, err) = trust_now(now, &[&base[..], extra].concat());
        assert_eq!(code, 0, "{out}\n{err}");
    };
    let v1 = uri(V, "v1");

    // window (the default): as of each month's end, November's guest is nobody in March.
    run(&["--all-months", "--label", "window"]);
    let p = tsv(&w.log.join("rank/window/posts.tsv"));
    assert_eq!(factor_in_month(&p, "uri", &v1, "2026-03"), "1");
    let fm = &meta(&w.log.join("rank/window"))["featured"];
    assert_eq!((fm["asOfMode"].as_str(), fm["asOfModeFrom"].as_str()), (Some("window"), Some("rank.featured.asOf")));
    assert_eq!(fm["perMonth"], true);

    // now: the ledger as it stands today, in every month.
    run(&["--all-months", "--featured-as-of", "now", "--label", "now"]);
    let dir = w.log.join("rank/now");
    let p = tsv(&dir.join("posts.tsv"));
    assert_eq!(factor_in_month(&p, "uri", &v1, "2026-03"), "0.5", "dampened in March by a November episode");
    assert_eq!(factor_in_month(&p, "uri", &v1, "2026-02"), "0.5");
    assert_eq!(factor_in_month(&tsv(&dir.join("threads.tsv")), "root", &v1, "2026-03"), "0.5");
    let fm = &meta(&dir)["featured"];
    assert_eq!(fm["asOfMode"], "now");
    assert_eq!(fm["asOfModeFrom"], "--featured-as-of");
    assert_eq!(fm["asOf"], serde_json::json!({ "time": now }), "the instant, from the injectable clock");
    assert_eq!(fm["airedEpisodes"], serde_json::json!(["e1"]));
    assert_eq!(fm["perMonth"], false);
    assert!(fm.get("byMonth").is_none(), "one ledger for every month");
    // Deterministic under the same clock.
    let first = std::fs::read(dir.join("rank.json")).unwrap();
    run(&["--all-months", "--featured-as-of", "now", "--label", "now"]);
    assert_eq!(std::fs::read(dir.join("rank.json")).unwrap(), first);

    // A single window too; and from the config.
    run(&["--month", "2026-03", "--featured-as-of", "now", "--label", "m-now"]);
    assert_eq!(factor_of(&tsv(&w.log.join("rank/m-now/posts.tsv")), "uri", &v1).2, "0.5");
    run(&["--month", "2026-03", "--label", "m-window"]);
    assert_eq!(factor_of(&tsv(&w.log.join("rank/m-window/posts.tsv")), "uri", &v1).2, "1");
    let cfg_now = featured_config(&w, "trust-now-cfg.json", &tracker, |v| v["rank"]["featured"]["asOf"] = "now".into());
    let (code, _, err) = trust_now(
        now,
        &["rank", "--dir", w.l(), "--seeds", &w.seeds, "--exclude", &w.ex_z, "--config", &cfg_now, "--all-months", "--label", "cfg-now"],
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(std::fs::read(w.log.join("rank/cfg-now/posts.tsv")).unwrap(), std::fs::read(dir.join("posts.tsv")).unwrap());
    assert_eq!(meta(&w.log.join("rank/cfg-now"))["featured"]["asOfModeFrom"], "rank.featured.asOf");

    // Refused: --as-of-episode beside now (by flag or by config), --no-featured with it, a bad value.
    let refused = |extra: &[&str], c: &str| {
        let (code, _, err) =
            trust_now(now, &[&["rank", "--dir", w.l(), "--seeds", &w.seeds, "--month", "2026-03", "--config", c][..], extra].concat());
        assert_eq!(code, 2, "{extra:?}: {err}");
        err
    };
    assert!(refused(&["--featured-as-of", "now", "--as-of-episode", "e1"], &cfg).contains("--as-of-episode"));
    assert!(refused(&["--as-of-episode", "e1"], &cfg_now).contains("--featured-as-of window"));
    refused(&["--no-featured", "--featured-as-of", "now"], &cfg);
    assert!(refused(&["--featured-as-of", "today"], &cfg).contains("window or now"));
    let (code, _, err) = trust_now(
        now,
        &[
            "rank",
            "--dir",
            w.l(),
            "--seeds",
            &w.seeds,
            "--month",
            "2026-03",
            "--config",
            &cfg_now,
            "--featured-as-of",
            "window",
            "--as-of-episode",
            "e1",
            "--label",
            "e1",
        ],
    );
    assert_eq!(code, 0, "--featured-as-of window lifts the config's now for --as-of-episode: {err}");
    // A bad value in the config is refused when it is read.
    let cfg_bad = featured_config(&w, "trust-bad.json", &tracker, |v| v["rank"]["featured"]["asOf"] = "later".into());
    let (code, _, _) = trust_now(now, &["rank", "--dir", w.l(), "--seeds", &w.seeds, "--month", "2026-03", "--config", &cfg_bad]);
    assert_eq!(code, 1);
}

#[test]
fn skip_empty_episodes_works_with_featured_as_of_now() {
    let w = World::new("rank-featured-now-empty");
    // Three November episodes; the middle one featured nobody. V in e1, W in e3.
    let eps = [("e1", "2026-11-01"), ("e2", "2026-11-15"), ("e3", "2026-11-29")];
    let tracker = small_ledger(&w, "ledger-now-empty", &eps, &[(V, &["e1"]), (W, &["e3"])]);
    let cfg = featured_config(&w, "trust-ne.json", &tracker, |_| {});
    let base =
        ["rank", "--dir", w.l(), "--seeds", &w.seeds, "--exclude", &w.ex_z, "--config", &cfg, "--all-months", "--featured-as-of", "now"];
    let (code, _, err) = trust_now("2026-12-06", &[&base[..], &["--label", "count"]].concat());
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = trust_now("2026-12-06", &[&base[..], &["--label", "skip", "--skip-empty-episodes"]].concat());
    assert_eq!(code, 0, "{err}");
    let count = tsv(&w.log.join("rank/count/posts.tsv"));
    let skip = tsv(&w.log.join("rank/skip/posts.tsv"));
    let v1 = uri(V, "v1");
    for m in ["2026-02", "2026-03"] {
        assert_eq!(factor_in_month(&count, "uri", &v1, m), "0.875", "{m}: e2 counts, V three back");
        assert_eq!(factor_in_month(&skip, "uri", &v1, m), "0.75", "{m}: e2 skipped, V two back");
    }
    assert_eq!(factor_in_month(&skip, "uri", &uri(W, "w1"), "2026-03"), "0.5");
    let fm = &meta(&w.log.join("rank/skip"))["featured"];
    assert_eq!(fm["emptyEpisodesSkipped"], serde_json::json!(["e2"]));
    assert_eq!(fm["asOfMode"], "now");
    assert_eq!(fm["asOf"]["time"], "2026-12-06T00:00:00Z");
}

#[test]
fn rank_json_says_which_months_have_a_shortened_trust_window() {
    let w = World::new("rank-trust-window");
    // The log's first interaction is S's repost on 15 February; trust looks back 90 days.
    w.rank(&["--all-months", "--label", "all"]);
    let m = meta(&w.log.join("rank/all"));
    let tw = &m["trustWindow"];
    assert_eq!(tw["windowDays"], 90.0);
    assert_eq!(tw["logStarts"], "2026-02-15T00:00:00Z");
    assert_eq!(
        tw["shortened"],
        serde_json::json!([{ "month": "2026-02", "days": 14.0 }, { "month": "2026-03", "days": 45.0 }]),
        "February's trust rests on 14 days, March's on 45"
    );
    let by = m["byMonth"].as_array().unwrap();
    assert_eq!((by[0]["trustWindowDays"].as_f64(), by[0]["trustWindowShortened"].as_bool()), (Some(14.0), Some(true)));
    // A 20-day trust window is whole by March.
    let cfg = config_with(&w, "trust-20.json", |v| v["time"]["windowDays"] = 20.into());
    w.rank(&["--all-months", "--config", &cfg, "--label", "short"]);
    let m = meta(&w.log.join("rank/short"));
    assert_eq!(m["trustWindow"]["shortened"], serde_json::json!([{ "month": "2026-02", "days": 14.0 }]));
    assert_eq!((m["byMonth"][1]["trustWindowDays"].as_f64(), m["byMonth"][1]["trustWindowShortened"].as_bool()), (Some(20.0), Some(false)));
    // One window says the same of its months.
    w.rank(&["--month", "2026-03", "--label", "mar"]);
    assert_eq!(meta(&w.log.join("rank/mar"))["trustWindow"]["shortened"], serde_json::json!([{ "month": "2026-03", "days": 45.0 }]));
}
