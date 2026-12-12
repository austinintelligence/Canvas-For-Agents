const VER: u32 = 3;
#[derive(Clone, Debug, Default, De, Se)]
#[serde(default)]
struct Sn {
    generation: String,
    light: bool,
    work_at: M<X, i64>,
    v: u32,
    b: String,
    u: Option<Us>,
    src: M<X, Ss>,
    cs: Vec<Co>,
    w: Vec<W>,
    an: Vec<An>,
    td: Vec<Td>,
    ib: Option<u32>,
    dn: S<X>,
    ch: Vec<Ch>,
    seq: u64,
    cur: M<X, u64>,
}
#[derive(Clone, Debug, Default, De, Se)]
#[serde(default)]
struct Us {
    id: String,
    name: String,
    tz: Option<X>,
}
#[derive(Clone, Debug, Default, De, Se)]
#[serde(default)]
struct Ss {
    at: i64,
    gap: Option<X>,
    etag: Option<X>,
}
#[derive(Clone, Debug, Default, De, Se)]
#[serde(default)]
struct Co {
    id: String,
    code: String,
    name: String,
    nick: Option<X>,
    term: Option<X>,
    start: Option<X>,
    tch: Vec<X>,
    score: Option<f64>,
    grade: Option<X>,
    hide: bool,
    wt: bool,
    gs: Vec<Gr>,
}
impl Co {
    fn lab(&self) -> &str {
        if let Some(n) = self.nick.as_deref().filter(|s| !s.is_empty()) {
            return n;
        }
        let c = if self.code.is_empty() {
            &self.name
        } else {
            &self.code
        };
        match c.split_once('-') {
            Some((h, t))
                if c.len() > 16
                    && !h.trim().is_empty()
                    && t.chars().any(|c| c.is_ascii_digit())
                    && t.chars().any(char::is_alphabetic) =>
            {
                h.trim()
            }
            _ => c,
        }
    }
}
#[derive(Clone, Debug, Default, De, Se, PartialEq)]
#[serde(default)]
struct Gr {
    id: String,
    name: String,
    w: f64,
    dl: u32,
    dh: u32,
    nd: Vec<X>,
}
#[derive(Clone, Debug, Default, De, Se, PartialEq)]
#[serde(default)]
struct W {
    id: String,
    c: String,
    k: u8,
    t: String,
    due: Option<X>,
    lock: Option<X>,
    unlock: Option<X>,
    pts: Option<f64>,
    g: Option<X>,
    ty: Vec<X>,
    omit: bool,
    upd: Option<X>,
    qid: Option<X>,
    tid: Option<X>,
    s: Option<Sb>,
    done: bool,
}
#[derive(Clone, Debug, Default, De, Se, PartialEq)]
#[serde(default)]
struct Sb {
    st: String,
    sub: Option<X>,
    gr: Option<X>,
    sc: Option<f64>,
    gd: Option<X>,
    late: bool,
    miss: bool,
    exc: bool,
    hid: bool,
    att: u32,
    uc: u32,
}
#[derive(Clone, Debug, Default, De, Se, PartialEq)]
#[serde(default)]
struct An {
    id: String,
    c: String,
    t: String,
    at: Option<X>,
    by: Option<X>,
    x: String,
}
#[derive(Clone, Debug, Default, De, Se, PartialEq)]
#[serde(default)]
struct Td {
    r: String,
    c: Option<X>,
    k: String,
    t: String,
    due: Option<X>,
    done: bool,
}
#[derive(Clone, Debug, Default, De, Se, PartialEq)]
#[serde(default)]
struct Ch {
    seq: u64,
    at: i64,
    r: String,
    c: String,
    w: String,
}
#[derive(Clone, Debug, PartialEq)]
struct Rf {
    k: char,
    i: String,
    c: String,
}
fn isid(r: &str) -> bool {
    !r.is_empty()
        && r.len() <= 24
        && r.bytes().all(|b| b.is_ascii_digit() || b == b'~')
        && r.as_bytes()[0].is_ascii_digit()
}
impl Rf {
    fn p(r: &str) -> Option<Rf> {
        let r = r.trim();
        if let Some(x) = r.strip_prefix('p')
            && let Some((c, s)) = x.split_once(':')
        {
            return (isid(c) && !s.is_empty()).then(|| Rf {
                k: 'p',
                i: s.into(),
                c: c.into(),
            });
        }
        let k = r.chars().next()?;
        (r.len() > 1 && "caqdnfmv".contains(k) && isid(&r[1..])).then(|| Rf {
            k,
            i: r[1..].into(),
            c: String::new(),
        })
    }
    fn u(r: &str) -> Option<Rf> {
        let p = r
            .split("://")
            .nth(1)
            .map_or(r, |x| x.find('/').map_or("", |a| &x[a..]));
        let s: Vec<&str> = p
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .trim_matches('/')
            .split('/')
            .collect();
        let (k, i, c) = match s.as_slice() {
            ["courses", c] => ('c', *c, ""),
            ["courses", _, "assignments", a, ..] => ('a', *a, ""),
            ["courses", _, "quizzes", q, ..] => ('q', *q, ""),
            ["courses", _, "discussion_topics", d, ..] => ('d', *d, ""),
            ["courses", _, "announcements", n, ..] => ('n', *n, ""),
            ["courses", _, "files", f, ..] | ["files", f, ..] => ('f', *f, ""),
            ["courses", c, "pages", s, ..] => ('p', *s, *c),
            ["courses", _, "modules", m, ..] => ('m', *m, ""),
            ["conversations", v, ..] => ('v', *v, ""),
            _ => return None,
        };
        isid(if k == 'p' { c } else { i }).then(|| Rf {
            k,
            i: i.into(),
            c: c.into(),
        })
    }
    fn any(r: &str) -> Option<Rf> {
        Rf::p(r).or_else(|| Rf::u(r))
    }
}
impl std::fmt::Display for Rf {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.k == 'p' {
            write!(f, "p{}:{}", self.c, self.i)
        } else {
            write!(f, "{}{}", self.k, self.i)
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum St {
    Mi,
    Ov,
    Op,
    Sb,
    Gr,
    Ex,
    Dn,
    Of,
}
impl St {
    fn l(self) -> &'static str {
        [
            "missing",
            "overdue",
            "open",
            "submitted",
            "graded",
            "excused",
            "done",
            "offline",
        ][self as usize]
    }
    fn un(self) -> bool {
        self <= St::Op || self == St::Of
    }
}
fn st(w: &W, n: Ts) -> St {
    let s = w.s.as_ref();
    if s.is_some_and(|s| s.exc) {
        return St::Ex;
    }
    if let Some(s) = s {
        if s.st == "graded" && !s.hid && (s.sc.is_some() || s.gd.is_some()) {
            return St::Gr;
        }
        if s.sub.is_some() || ["submitted", "pending_review", "graded"].contains(&&*s.st) {
            return St::Sb;
        }
    }
    if w.done {
        return St::Dn;
    }
    if s.is_some_and(|s| s.miss) {
        return St::Mi;
    }
    let of = !w.ty.is_empty()
        && w.ty.iter().all(|t| {
            [
                "none",
                "on_paper",
                "not_graded",
                "external_tool",
                "wiki_page",
            ]
            .contains(&&**t)
        });
    if of {
        St::Of
    } else if w.due.as_deref().and_then(pt).is_some_and(|d| d < n) {
        St::Ov
    } else {
        St::Op
    }
}
fn wt(w: &W, c: &Co, a: &[W]) -> Option<f64> {
    let p = w.pts.filter(|p| *p > 0.)?;
    if w.omit {
        return Some(0.);
    }
    let ct = |x: &&W| {
        x.c == w.c
            && !x.omit
            && x.pts.is_some_and(|p| p > 0.)
            && !x.s.as_ref().is_some_and(|s| s.exc)
    };
    if c.wt {
        let g = c.gs.iter().find(|g| Some(&g.id) == w.g.as_ref())?;
        let t: f64 = a
            .iter()
            .filter(ct)
            .filter(|x| x.g == w.g)
            .filter_map(|x| x.pts)
            .sum();
        let s: f64 = c.gs.iter().map(|g| g.w).sum();
        (t > 0. && s > 0.).then(|| g.w / s * 100. * p / t)
    } else {
        let t: f64 = a.iter().filter(ct).filter_map(|x| x.pts).sum();
        (t > 0.).then(|| p / t * 100.)
    }
}

// Do not convert links from a different institution into local references.
fn checked_ref(x: &Cx, input: &str) -> Option<Rf> {
    if input.starts_with("//") {
        return None;
    }
    if input.contains("://") {
        let u = url::Url::parse(input).ok()?;
        if !u.username().is_empty()
            || u.password().is_some()
            || u.origin() != url::Url::parse(&x.a.p.base_url).ok()?.origin()
        {
            return None;
        }
    }
    let r = Rf::any(input)?;
    if r.k == 'p' && (r.i.contains(['?', '#', '/', '\\', '%']) || r.i == ".." || r.i == ".") {
        return None;
    }
    Some(r)
}
