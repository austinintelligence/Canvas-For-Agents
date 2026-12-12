#![allow(
    clippy::style,
    clippy::complexity,
    clippy::type_complexity,
    clippy::possible_missing_else
)]
use clap::{Args, Parser, Subcommand};
use jiff::{Timestamp as Ts, civil::Date, tz::TimeZone as Tz};
use serde::{Deserialize as De, Serialize as Se};
use serde_json::{Value as J, json};
use std::{
    collections::{BTreeMap as M, BTreeSet as S},
    env, fs,
    io::{IsTerminal, Read, Write},
    net::{IpAddr, Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf as P},
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    time::{Duration as Du, Instant},
};
macro_rules!f{($($t:tt)*)=>{format!($($t)*)}}
type X = String;
macro_rules!r{($($k:tt:$v:expr),*)=>{vec![$((stringify!($k),Ce::from($v))),*]}}
trait D<T> {
    fn d(self) -> T;
}
impl<T: Default> D<T> for Option<T> {
    fn d(self) -> T {
        self.unwrap_or_default()
    }
}
impl<T: Default, E> D<T> for Result<T, E> {
    fn d(self) -> T {
        self.unwrap_or_default()
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum K {
    Us,
    Ar,
    Ai,
    Nf,
    Am,
    Un,
    Rl,
    Pd,
    Nb,
    Wd,
    Pi,
    Su,
    In,
}
const KT: [(&str, i32); 13] = [
    ("usage", 2),
    ("auth_required", 3),
    ("auth_invalid", 3),
    ("not_found", 4),
    ("ambiguous", 4),
    ("unavailable", 5),
    ("rate_limited", 6),
    ("permission_denied", 7),
    ("network_blocked", 7),
    ("writes_disabled", 7),
    ("plan_invalid", 8),
    ("state_uncertain", 9),
    ("internal", 1),
];
impl K {
    fn n(self) -> &'static str {
        KT[self as usize].0
    }
    fn x(self) -> i32 {
        KT[self as usize].1
    }
    fn r(self) -> bool {
        matches!(self, K::Un | K::Rl)
    }
}
#[derive(Debug)]
struct E {
    k: K,
    m: String,
    f: Option<X>,
    c: Vec<X>,
}
type R<T> = Result<T, E>;
fn e(k: K, m: impl Into<X>) -> E {
    E {
        k,
        m: m.into(),
        f: None,
        c: vec![],
    }
}
impl E {
    fn fx(mut self, f: impl Into<X>) -> E {
        self.f = Some(f.into());
        self
    }
}
fn us(m: impl Into<X>) -> E {
    e(K::Us, m).fx("See `canvas guide` or `canvas <cmd> --help`.")
}
fn nf(m: impl Into<X>) -> E {
    e(K::Nf, m)
}
fn it(m: impl Into<X>) -> E {
    e(K::In, m)
}
fn ar(m: impl Into<X>) -> E {
    e(K::Ar, m)
        .fx("User runs `canvas auth setup` in their own terminal. Never paste tokens in chat.")
}
fn uc(m: impl Into<X>) -> E {
    e(K::Su, m).fx("Do NOT retry. Check with `canvas show <ref>`, tell the user.")
}
impl From<std::io::Error> for E {
    fn from(x: std::io::Error) -> E {
        it(f!("file error: {x}"))
    }
}
impl From<serde_json::Error> for E {
    fn from(x: serde_json::Error) -> E {
        it(f!("data error: {x}"))
    }
}
fn rh(n: usize) -> X {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).expect("no OS randomness");
    hx(&b)
}
fn hx(b: &[u8]) -> X {
    b.iter().map(|b| f!("{b:02x}")).collect()
}
fn sh(b: &[u8]) -> X {
    use sha2::Digest;
    hx(&sha2::Sha256::digest(b))
}
fn now() -> Ts {
    Ts::now()
}
fn ns() -> i64 {
    now().as_second()
}
fn pt(r: &str) -> Option<Ts> {
    r.parse().ok()
}
fn tz(n: Option<&str>) -> Tz {
    n.and_then(|n| Tz::get(n).ok()).unwrap_or_else(Tz::system)
}
fn sw(t: Ts, z: &Tz) -> X {
    t.to_zoned(z.clone()).strftime("%a %m/%d %H:%M").to_string()
}
fn sd(t: Ts, z: &Tz) -> X {
    t.to_zoned(z.clone()).strftime("%m/%d").to_string()
}
fn ag(s: i64) -> X {
    let s = s.max(0);
    match s {
        0..=59 => f!("{s}s"),
        60..=3599 => f!("{}m", s / 60),
        3600..=172799 => f!("{}h", s / 3600),
        _ => f!("{}d", s / 86400),
    }
}
fn pd(r: &str) -> Option<i64> {
    let r = r.trim();
    let (n, u) = r.split_at(r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len()));
    Some(
        n.parse::<i64>().ok()?
            * match u {
                "" | "s" => 1,
                "m" => 60,
                "h" => 3600,
                "d" => 86400,
                "w" => 604800,
                _ => return None,
            },
    )
}
fn fnum(v: f64) -> X {
    if (v - v.round()).abs() < 0.005 {
        f!("{}", v.round() as i64)
    } else {
        f!("{v:.2}").trim_end_matches('0').into()
    }
}
include!("cli.rs");
include!("auth.rs");
include!("http.rs");
include!("canvas.rs");
include!("writes.rs");
include!("model.rs");
include!("storage.rs");
include!("sync.rs");
include!("render.rs");
include!("views.rs");
include!("admin.rs");
include!("resources.rs");
mod cache;
mod engine;
mod traffic;
pub use engine::Engine;
#[cfg(feature = "hosted")]
mod hosted;
