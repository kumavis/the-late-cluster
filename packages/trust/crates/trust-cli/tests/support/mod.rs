//! Test support: a minimal DAG-CBOR encoder, an atproto MST builder and a CARv1 writer, so
//! the tests can make real repo CARs without the network. The MST follows the atproto spec
//! (key depth = leading zero bits of SHA-256(key) / 2, fanout 4, prefix-compressed keys), and
//! repo-stream validates key order and depth when it walks one.
#![allow(dead_code)]

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub enum V {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Bytes(Vec<u8>),
    Arr(Vec<V>),
    Map(Vec<(String, V)>),
    /// A CID link (tag 42).
    Link(Vec<u8>),
}

pub fn s(x: &str) -> V {
    V::Str(x.to_string())
}

pub fn map(pairs: Vec<(&str, V)>) -> V {
    V::Map(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn head(out: &mut Vec<u8>, major: u8, n: u64) {
    let m = major << 5;
    match n {
        0..=23 => out.push(m | n as u8),
        24..=0xff => out.extend([m | 24, n as u8]),
        0x100..=0xffff => {
            out.push(m | 25);
            out.extend((n as u16).to_be_bytes())
        }
        0x1_0000..=0xffff_ffff => {
            out.push(m | 26);
            out.extend((n as u32).to_be_bytes())
        }
        _ => {
            out.push(m | 27);
            out.extend(n.to_be_bytes())
        }
    }
}

/// DAG-CBOR: map keys sorted by length, then bytewise.
pub fn cbor(v: &V) -> Vec<u8> {
    let mut out = vec![];
    enc(v, &mut out);
    out
}

fn enc(v: &V, out: &mut Vec<u8>) {
    match v {
        V::Null => out.push(0xf6),
        V::Bool(b) => out.push(if *b { 0xf5 } else { 0xf4 }),
        V::Int(i) if *i >= 0 => head(out, 0, *i as u64),
        V::Int(i) => head(out, 1, (-1 - *i) as u64),
        V::Str(s) => {
            head(out, 3, s.len() as u64);
            out.extend(s.as_bytes())
        }
        V::Bytes(b) => {
            head(out, 2, b.len() as u64);
            out.extend(b)
        }
        V::Arr(a) => {
            head(out, 4, a.len() as u64);
            for x in a {
                enc(x, out)
            }
        }
        V::Map(m) => {
            let mut m: Vec<&(String, V)> = m.iter().collect();
            m.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then(a.0.as_bytes().cmp(b.0.as_bytes())));
            head(out, 5, m.len() as u64);
            for (k, x) in m {
                enc(&V::Str(k.clone()), out);
                enc(x, out)
            }
        }
        V::Link(cid) => {
            head(out, 6, 42);
            let mut b = vec![0u8];
            b.extend(cid);
            enc(&V::Bytes(b), out)
        }
    }
}

/// CIDv1, dag-cbor, sha2-256.
pub fn cid_of(block: &[u8]) -> Vec<u8> {
    let mut c = vec![0x01, 0x71, 0x12, 0x20];
    c.extend(Sha256::digest(block));
    c
}

fn varint(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

pub fn mst_depth(key: &str) -> u32 {
    let d = Sha256::digest(key.as_bytes());
    u128::from_be_bytes(d[..16].try_into().unwrap()).leading_zeros() / 2
}

struct Blocks(Vec<(Vec<u8>, Vec<u8>)>);

impl Blocks {
    fn put(&mut self, data: Vec<u8>) -> Vec<u8> {
        let c = cid_of(&data);
        if !self.0.iter().any(|(k, _)| *k == c) {
            self.0.push((c.clone(), data));
        }
        c
    }
}

/// Build the node at `depth` over sorted (key, value-cid) entries; None when there are none.
fn build_node(blocks: &mut Blocks, entries: &[(String, Vec<u8>)], depth: u32) -> Option<Vec<u8>> {
    if entries.is_empty() {
        return None;
    }
    let mut left: Option<Vec<u8>> = None;
    let mut es: Vec<(String, Vec<u8>, Option<Vec<u8>>)> = vec![];
    let mut run: Vec<(String, Vec<u8>)> = vec![];
    for (k, v) in entries {
        if mst_depth(k) == depth {
            let sub = if depth > 0 { build_node(blocks, &run, depth - 1) } else { None };
            run.clear();
            match es.last_mut() {
                Some(last) => last.2 = sub,
                None => left = sub,
            }
            es.push((k.clone(), v.clone(), None));
        } else {
            assert!(mst_depth(k) < depth, "keys deeper than the node");
            run.push((k.clone(), v.clone()));
        }
    }
    let sub = if depth > 0 { build_node(blocks, &run, depth - 1) } else { None };
    match es.last_mut() {
        Some(last) => last.2 = sub,
        None => left = sub,
    }
    let mut prev: &[u8] = b"";
    let mut e = vec![];
    for (k, v, t) in &es {
        let kb = k.as_bytes();
        let p = prev.iter().zip(kb).take_while(|(a, b)| a == b).count();
        e.push(map(vec![
            ("k", V::Bytes(kb[p..].to_vec())),
            ("p", V::Int(p as i64)),
            ("t", t.clone().map(V::Link).unwrap_or(V::Null)),
            ("v", V::Link(v.clone())),
        ]));
        prev = kb;
    }
    let node = map(vec![("e", V::Arr(e)), ("l", left.map(V::Link).unwrap_or(V::Null))]);
    Some(blocks.put(cbor(&node)))
}

/// A repo: records by `collection/rkey`.
pub struct Repo {
    pub did: String,
    pub rev: String,
    pub records: Vec<(String, V)>,
}

impl Repo {
    pub fn new(did: &str) -> Repo {
        Repo { did: did.to_string(), rev: "3mabcdefghij2".to_string(), records: vec![] }
    }

    pub fn add(&mut self, collection: &str, rkey: &str, record: V) -> String {
        let key = format!("{collection}/{rkey}");
        self.records.push((key, record));
        format!("at://{}/{collection}/{rkey}", self.did)
    }

    /// A CARv1 with the commit as its root, then the MST and record blocks.
    pub fn car(&self) -> Vec<u8> {
        let mut blocks = Blocks(vec![]);
        let mut entries: Vec<(String, Vec<u8>)> = self.records.iter().map(|(k, v)| (k.clone(), blocks.put(cbor(v)))).collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries.dedup_by(|a, b| a.0 == b.0);
        let root_depth = entries.iter().map(|(k, _)| mst_depth(k)).max().unwrap_or(0);
        let root = build_node(&mut blocks, &entries, root_depth)
            .unwrap_or_else(|| blocks.put(cbor(&map(vec![("e", V::Arr(vec![])), ("l", V::Null)]))));
        let commit = cbor(&map(vec![
            ("did", s(&self.did)),
            ("version", V::Int(3)),
            ("data", V::Link(root)),
            ("rev", s(&self.rev)),
            ("prev", V::Null),
            ("sig", V::Bytes(vec![0u8; 64])),
        ]));
        let commit_cid = cid_of(&commit);
        let header = cbor(&map(vec![("roots", V::Arr(vec![V::Link(commit_cid.clone())])), ("version", V::Int(1))]));
        let mut out = vec![];
        varint(header.len() as u64, &mut out);
        out.extend(&header);
        let mut write = |c: &[u8], d: &[u8]| {
            varint((c.len() + d.len()) as u64, &mut out);
            out.extend(c);
            out.extend(d);
        };
        // The commit last, as PDSs often do: repo-stream must not care.
        for (c, d) in &blocks.0 {
            write(c, d);
        }
        write(&commit_cid, &commit);
        out
    }

    pub fn write(&self, dir: &Path) -> PathBuf {
        let p = dir.join(format!("{}.car", self.did.replace(':', "_")));
        std::fs::write(&p, self.car()).unwrap();
        p
    }
}

// --- records ---------------------------------------------------------------------------------

pub fn post(text: &str, created: &str) -> Vec<(&'static str, V)> {
    vec![("$type", s("app.bsky.feed.post")), ("text", s(text)), ("createdAt", s(created)), ("langs", V::Arr(vec![s("en")]))]
}

pub fn strong(uri: &str) -> V {
    map(vec![("uri", s(uri)), ("cid", s("bafyreib2rxk3rybk3aobmv5cjuql3bm2twh4jo5uxgf5ahcuzfakeexmpl"))])
}

pub fn reply(text: &str, created: &str, root: &str, parent: &str) -> V {
    let mut p = post(text, created);
    p.push(("reply", map(vec![("root", strong(root)), ("parent", strong(parent))])));
    map(p)
}

pub fn quote(text: &str, created: &str, quoted: &str) -> V {
    let mut p = post(text, created);
    p.push(("embed", map(vec![("$type", s("app.bsky.embed.record")), ("record", strong(quoted))])));
    map(p)
}

/// A quote with pictures: the blob carries a CID link that extraction must skip over.
pub fn quote_with_media(text: &str, created: &str, quoted: &str) -> V {
    let image = map(vec![
        ("alt", s("a picture")),
        (
            "image",
            map(vec![("$type", s("blob")), ("ref", V::Link(cid_of(b"picture"))), ("mimeType", s("image/jpeg")), ("size", V::Int(1234))]),
        ),
    ]);
    let mut p = post(text, created);
    p.push((
        "embed",
        map(vec![
            ("$type", s("app.bsky.embed.recordWithMedia")),
            ("record", map(vec![("$type", s("app.bsky.embed.record")), ("record", strong(quoted))])),
            ("media", map(vec![("$type", s("app.bsky.embed.images")), ("images", V::Arr(vec![image]))])),
        ]),
    ));
    map(p)
}

/// A post mentioning `did` as "@name" at the start, with a link and a tag facet.
pub fn mention(created: &str, name: &str, did: &str) -> V {
    let text = format!("@{name} look https://Example.com/x #Plotters");
    let at = format!("@{name}").len() as i64;
    let link_start = text.find("https://").unwrap() as i64;
    let tag_start = text.find('#').unwrap() as i64;
    let facet = |a: i64, b: i64, feat: V| {
        map(vec![("index", map(vec![("byteStart", V::Int(a)), ("byteEnd", V::Int(b))])), ("features", V::Arr(vec![feat]))])
    };
    let mut p = post(&text, created);
    p.push((
        "facets",
        V::Arr(vec![
            facet(0, at, map(vec![("$type", s("app.bsky.richtext.facet#mention")), ("did", s(did))])),
            facet(
                link_start,
                link_start + 21,
                map(vec![("$type", s("app.bsky.richtext.facet#link")), ("uri", s("https://Example.com/x"))]),
            ),
            facet(tag_start, text.len() as i64, map(vec![("$type", s("app.bsky.richtext.facet#tag")), ("tag", s("Plotters"))])),
        ]),
    ));
    map(p)
}

pub fn subject_record(kind: &str, uri: &str, created: &str) -> V {
    map(vec![("$type", s(kind)), ("subject", strong(uri)), ("createdAt", s(created))])
}

pub fn repost(uri: &str, created: &str) -> V {
    subject_record("app.bsky.feed.repost", uri, created)
}

pub fn like(uri: &str, created: &str) -> V {
    subject_record("app.bsky.feed.like", uri, created)
}

pub fn follow(did: &str, created: &str) -> V {
    map(vec![("$type", s("app.bsky.graph.follow")), ("subject", s(did)), ("createdAt", s(created))])
}

pub fn profile(labels: &[&str]) -> V {
    let mut p = vec![("$type", s("app.bsky.actor.profile")), ("displayName", s("Someone"))];
    if !labels.is_empty() {
        p.push((
            "labels",
            map(vec![
                ("$type", s("com.atproto.label.defs#selfLabels")),
                ("values", V::Arr(labels.iter().map(|l| map(vec![("val", s(l))])).collect())),
            ]),
        ));
    }
    map(p)
}

/// A TID record key for a time (microseconds; clock id 0).
pub fn tid(unix_secs: i64, n: u64) -> String {
    const A: &[u8] = b"234567abcdefghijklmnopqrstuvwxyz";
    let v: u64 = ((unix_secs as u64 * 1_000_000 + n) << 10) & !(1 << 63);
    (0..13).rev().map(|i| A[((v >> (5 * i)) & 31) as usize] as char).collect()
}

pub fn tempdir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("trust-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}
