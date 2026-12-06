//! Lists of accounts: `--dids`, `--seeds`, `--exclude` and the opt-out list.
//!
//! Accepted shapes, decided by content:
//! - text: one account per line, the first whitespace-separated field; `#` starts a comment;
//! - JSON: an array of strings or `{ "did": ... }` objects, or an object holding such an array
//!   under `seeds` (the scraper's `membership.json`), `accounts` (`optout.json`), `dids` or
//!   `members`;
//! - not a file: a comma-separated list on the command line.
//!
//! Entries that are not DIDs (handles) are kept apart: they are matched only where a handle
//! is known.

use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccountList {
    /// DIDs in the order given, without repeats.
    pub dids: Vec<String>,
    /// Handles (lowercased, no leading @).
    pub handles: Vec<String>,
}

impl AccountList {
    pub fn add(&mut self, raw: &str) {
        let s = raw.trim().trim_start_matches('@');
        if s.is_empty() {
            return;
        }
        if is_did(s) {
            if !self.dids.iter().any(|d| d == s) {
                self.dids.push(s.to_string());
            }
        } else {
            let h = s.to_lowercase();
            if !self.handles.contains(&h) {
                self.handles.push(h);
            }
        }
    }

    pub fn extend(&mut self, other: AccountList) {
        for d in other.dids {
            self.add(&d);
        }
        for h in other.handles {
            self.add(&h);
        }
    }

    pub fn did_set(&self) -> BTreeSet<String> {
        self.dids.iter().cloned().collect()
    }
}

pub fn is_did(s: &str) -> bool {
    (s.starts_with("did:plc:") && s.len() > 8 && s[8..].bytes().all(|b| b.is_ascii_alphanumeric()))
        || (s.starts_with("did:web:") && s.len() > 8 && !s.contains('/'))
}

/// Read a list from a file path, or treat the argument as a comma-separated list.
pub fn read_list(arg: &str) -> Result<AccountList> {
    let p = Path::new(arg);
    if p.exists() {
        let text = std::fs::read_to_string(p).with_context(|| format!("reading {arg}"))?;
        parse_list(&text).with_context(|| format!("reading {arg}"))
    } else if arg.contains("did:") || arg.contains(',') {
        let mut l = AccountList::default();
        for x in arg.split(',') {
            l.add(x);
        }
        Ok(l)
    } else {
        bail!("{arg}: no such file, and not a comma-separated list of DIDs")
    }
}

pub fn parse_list(text: &str) -> Result<AccountList> {
    let mut l = AccountList::default();
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        let v: Value = serde_json::from_str(text).context("not valid JSON")?;
        let arr = match &v {
            Value::Array(a) => a.clone(),
            Value::Object(o) => {
                // A digest lists every member at the top level; taking them as seeds would be
                // a silent mistake.
                if o.get("format").and_then(Value::as_str).is_some_and(|f| f.starts_with("late-cluster-digest")) {
                    bail!(
                        "this is the scraper's digest.json, whose members are not the seeds; give membership.json, or write the seeds with `node packages/trust/bin/seeds.mjs`"
                    );
                }
                let key = ["seeds", "accounts", "dids", "members"].into_iter().find(|k| o.get(*k).is_some_and(Value::is_array));
                match key {
                    Some(k) => o[k].as_array().unwrap().clone(),
                    None => bail!("expected an array under seeds, accounts, dids or members"),
                }
            }
            _ => bail!("expected an array or an object"),
        };
        for item in arr {
            match item {
                Value::String(s) => l.add(&s),
                Value::Object(o) => {
                    if let Some(s) = o.get("did").and_then(Value::as_str) {
                        l.add(s)
                    } else if let Some(s) = o.get("handle").and_then(Value::as_str) {
                        l.add(s)
                    }
                }
                _ => {}
            }
        }
    } else {
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("");
            if let Some(first) = line.split_whitespace().next() {
                l.add(first);
            }
        }
    }
    Ok(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes() {
        let t = parse_list("did:plc:aaa  # a comment\n\n# whole-line comment\nSomeOne.bsky.social\ndid:plc:aaa\n").unwrap();
        assert_eq!(t.dids, vec!["did:plc:aaa"]);
        assert_eq!(t.handles, vec!["someone.bsky.social"]);
        let opt = parse_list(r#"{ "$comment": "x", "accounts": ["did:plc:bbb", "@x.example"] }"#).unwrap();
        assert_eq!(opt.dids, vec!["did:plc:bbb"]);
        assert_eq!(opt.handles, vec!["x.example"]);
        let m = parse_list(r#"{ "format": "late-cluster-membership/1", "seeds": [{ "did": "did:plc:ccc", "handle": "c" }], "members": [{ "did": "did:plc:zzz" }] }"#).unwrap();
        assert_eq!(m.dids, vec!["did:plc:ccc"]);
        let arr = parse_list(r#"["did:web:example.com", {"did": "did:plc:ddd"}]"#).unwrap();
        assert_eq!(arr.dids, vec!["did:web:example.com", "did:plc:ddd"]);
        assert_eq!(parse_list(r#"{ "accounts": [] }"#).unwrap(), AccountList::default());
        assert!(parse_list(r#"{ "format": "late-cluster-digest/1", "members": [{ "did": "did:plc:zzz" }] }"#).is_err());
        let c = read_list("did:plc:a1,did:plc:b2").unwrap();
        assert_eq!(c.dids.len(), 2);
    }

    #[test]
    fn did_syntax() {
        assert!(is_did("did:plc:c2x5i7fneh7xbvpvw2r3omes"));
        assert!(is_did("did:web:example.com"));
        assert!(!is_did("did:plc:"));
        assert!(!is_did("example.com"));
    }
}
