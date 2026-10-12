//! Small shared helpers: randomness, hashing, time.
use jiff::{Timestamp, Zoned, tz::TimeZone};
use sha2::{Digest, Sha256};

pub fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0_u8; bytes];
    getrandom::fill(&mut buffer).expect("operating system randomness is unavailable");
    hex(&buffer)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn now() -> Timestamp {
    Timestamp::now()
}

/// Seconds since the Unix epoch, for compact storage.
pub fn now_s() -> i64 {
    now().as_second()
}

pub fn parse_ts(raw: &str) -> Option<Timestamp> {
    raw.parse::<Timestamp>().ok()
}

/// The student's Canvas time zone, else the computer's.
pub fn zone(name: Option<&str>) -> TimeZone {
    name.and_then(|name| TimeZone::get(name).ok()).unwrap_or_else(TimeZone::system)
}

pub fn local(ts: Timestamp, tz: &TimeZone) -> Zoned {
    ts.to_zoned(tz.clone())
}

/// `Mon 10/13 23:59`: short, unambiguous within the current school year.
pub fn short_when(ts: Timestamp, tz: &TimeZone) -> String {
    local(ts, tz).strftime("%a %m/%d %H:%M").to_string()
}

pub fn short_date(ts: Timestamp, tz: &TimeZone) -> String {
    local(ts, tz).strftime("%m/%d").to_string()
}

/// Human age like `40s`, `12m`, `3h`, `2d`.
pub fn age(seconds: i64) -> String {
    let seconds = seconds.max(0);
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=172_799 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// `7d`, `12h`, `30m`, `90s`, or a bare number of seconds.
pub fn parse_duration(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    let (number, unit) = raw.split_at(raw.find(|c: char| !c.is_ascii_digit()).unwrap_or(raw.len()));
    let value: i64 = number.parse().ok()?;
    let scale = match unit {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        "w" => 604_800,
        _ => return None,
    };
    Some(value * scale)
}

#[cfg(test)]
pub struct TempDir(std::path::PathBuf);

#[cfg(test)]
#[allow(clippy::new_without_default)]
impl TempDir {
    pub fn new() -> Self {
        let path = std::env::temp_dir().join(format!("canvas-test-{}", random_hex(8)));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    pub fn path(&self) -> &std::path::Path {
        &self.0
    }
}

#[cfg(test)]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_ages_round_trip() {
        assert_eq!(parse_duration("15m"), Some(900));
        assert_eq!(parse_duration("2d"), Some(172_800));
        assert_eq!(parse_duration("0"), Some(0));
        assert_eq!(parse_duration("x"), None);
        assert_eq!(age(40), "40s");
        assert_eq!(age(7200), "2h");
    }
}
