//! UTC dates without a dependency: RFC 3339 parsing, months, and TID timestamps.

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// (year, month, day) for days since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn num(s: &str) -> Option<i64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// Parse an RFC 3339 / ISO 8601 date-time to unix seconds. Accepts `YYYY-MM-DDTHH:MM:SS`
/// with optional fraction and `Z` or `±HH:MM` (no zone means UTC), a space for `T`, and a bare
/// date `YYYY-MM-DD` (midnight UTC).
pub fn parse_datetime(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.len() < 10 {
        return None;
    }
    let (y, m, d) = (num(s.get(0..4)?)?, num(s.get(5..7)?)? as u32, num(s.get(8..10)?)? as u32);
    if s.as_bytes()[4] != b'-' || s.as_bytes()[7] != b'-' || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let days = days_from_civil(y, m, d);
    if s.len() == 10 {
        return Some(days * 86_400);
    }
    let rest = &s[10..];
    if !(rest.starts_with('T') || rest.starts_with('t') || rest.starts_with(' ')) || rest.len() < 9 {
        return None;
    }
    let (hh, mm, ss) = (num(rest.get(1..3)?)?, num(rest.get(4..6)?)?, num(rest.get(7..9)?)?);
    if hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    let mut tail = &rest[9..];
    if let Some(frac) = tail.strip_prefix('.') {
        let n = frac.bytes().take_while(|b| b.is_ascii_digit()).count();
        if n == 0 {
            return None;
        }
        tail = &frac[n..];
    }
    let offset = match tail {
        "" | "Z" | "z" => 0,
        t if (t.starts_with('+') || t.starts_with('-')) && t.len() == 6 && &t[3..4] == ":" => {
            let o = num(&t[1..3])? * 3600 + num(&t[4..6])? * 60;
            if t.starts_with('-') { -o } else { o }
        }
        _ => return None,
    };
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss - offset)
}

pub fn iso(secs: i64) -> String {
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let r = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", r / 3600, r % 3600 / 60, r % 60)
}

/// A calendar month, UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Month {
    pub year: i32,
    pub month: u32,
}

impl Month {
    pub fn of(secs: i64) -> Month {
        let (y, m, _) = civil_from_days(secs.div_euclid(86_400));
        Month { year: y as i32, month: m }
    }
    pub fn parse(s: &str) -> Option<Month> {
        let s = s.trim();
        if s.len() != 7 || &s[4..5] != "-" {
            return None;
        }
        let (y, m) = (num(&s[0..4])? as i32, num(&s[5..7])? as u32);
        (1..=12).contains(&m).then_some(Month { year: y, month: m })
    }
    pub fn start(self) -> i64 {
        days_from_civil(self.year as i64, self.month, 1) * 86_400
    }
    /// The first second after the month.
    pub fn end(self) -> i64 {
        self.next().start()
    }
    pub fn next(self) -> Month {
        if self.month == 12 { Month { year: self.year + 1, month: 1 } } else { Month { year: self.year, month: self.month + 1 } }
    }
    pub fn prev(self) -> Month {
        if self.month == 1 { Month { year: self.year - 1, month: 12 } } else { Month { year: self.year, month: self.month - 1 } }
    }
}

impl std::fmt::Display for Month {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}", self.year, self.month)
    }
}

const TID_ALPHABET: &[u8] = b"234567abcdefghijklmnopqrstuvwxyz";

/// The timestamp (unix seconds) in an atproto TID record key, if the key is a TID.
pub fn tid_seconds(rkey: &str) -> Option<i64> {
    let b = rkey.as_bytes();
    if b.len() != 13 {
        return None;
    }
    let mut v: u64 = 0;
    for &c in b {
        let i = TID_ALPHABET.iter().position(|&a| a == c)? as u64;
        v = (v << 5) | i;
    }
    if v >> 63 != 0 {
        return None;
    }
    Some(((v >> 10) / 1_000_000) as i64)
}

/// Unix seconds now. `TRUST_NOW` (unix seconds or a date-time) overrides the clock: the tests
/// use it to stand a run some hours after an earlier one.
pub fn now() -> i64 {
    if let Some(t) = std::env::var("TRUST_NOW").ok().and_then(|v| v.trim().parse::<i64>().ok().or_else(|| parse_datetime(&v))) {
        return t;
    }
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        for z in [-1000i64, 0, 1, 365, 10_957, 20_000, 20_454] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(parse_datetime("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_datetime("2026-03-01T00:00:00.123456Z"), Some(Month { year: 2026, month: 3 }.start()));
        assert_eq!(parse_datetime("2026-03-01T01:00:00+01:00"), Some(Month { year: 2026, month: 3 }.start()));
        assert_eq!(parse_datetime("2026-03-01"), Some(Month { year: 2026, month: 3 }.start()));
        assert_eq!(parse_datetime("2026-13-01T00:00:00Z"), None);
        assert_eq!(parse_datetime("nonsense"), None);
        assert_eq!(iso(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn months() {
        let m = Month::parse("2025-12").unwrap();
        assert_eq!(m.next().to_string(), "2026-01");
        assert_eq!(m.next().prev(), m);
        assert_eq!(Month::of(m.end() - 1), m);
        assert_eq!(Month::of(m.end()), m.next());
        assert_eq!(Month::parse("2025-13"), None);
    }

    #[test]
    fn tids() {
        // 3jzfcijpj2z2a is a TID from the atproto spec examples (2023).
        let s = tid_seconds("3jzfcijpj2z2a").unwrap();
        assert_eq!(Month::of(s).year, 2023);
        assert_eq!(tid_seconds("self"), None);
    }
}
