#[derive(Clone, Copy, PartialEq, clap::ValueEnum)]
enum F {
    Text,
    Json,
    Tsv,
}
struct O {
    f: F,
    fl: Vec<X>,
    b: usize,
}
#[derive(Clone, Debug)]
enum Ce {
    T(X),
    N(f64),
    Z,
}
impl From<&str> for Ce {
    fn from(v: &str) -> Ce {
        Ce::T(v.into())
    }
}
impl From<X> for Ce {
    fn from(v: String) -> Ce {
        Ce::T(v)
    }
}
impl From<Option<X>> for Ce {
    fn from(v: Option<X>) -> Ce {
        v.map_or(Ce::Z, Ce::T)
    }
}
impl From<f64> for Ce {
    fn from(v: f64) -> Ce {
        Ce::N(v)
    }
}
impl From<Option<f64>> for Ce {
    fn from(v: Option<f64>) -> Ce {
        v.map_or(Ce::Z, Ce::N)
    }
}
type Rw = Vec<(&'static str, Ce)>;
enum Bk {
    Tb(&'static str, X, Vec<Rw>, usize),
    Fd(&'static str, X, Rw),
    Tx(&'static str, X, X, bool),
}
#[derive(Default)]
struct V {
    ack: Option<(X, u64)>,
    items: Vec<J>,
    cmd: String,
    when: String,
    ages: Vec<(X, i64)>,
    gaps: Vec<X>,
    wn: Vec<X>,
    bk: Vec<Bk>,
    next: Vec<X>,
    cur: Option<X>,
    mk: Option<X>,
}
impl V {
    fn new(c: &str) -> V {
        V {
            cmd: c.into(),
            ..Default::default()
        }
    }
    fn table(&mut self, n: &'static str, t: impl Into<X>, r: Vec<Rw>, m: usize) {
        self.bk.push(Bk::Tb(n, t.into(), r, m))
    }
    fn fields(&mut self, n: &'static str, t: impl Into<X>, p: Rw) {
        self.bk.push(Bk::Fd(n, t.into(), p))
    }
    fn text(&mut self, n: &'static str, t: impl Into<X>, b: String, u: bool) {
        self.bk.push(Bk::Tx(n, t.into(), b, u))
    }
}
fn kp(o: &O, k: &str) -> bool {
    o.fl.is_empty() || o.fl.iter().any(|f| f == k)
}
fn cel(c: &Ce) -> X {
    match c {
        Ce::T(t) => t.clone(),
        Ce::N(n) => fnum(*n),
        Ce::Z => "-".into(),
    }
}
fn rn(v: &V, o: &O) -> X {
    match o.f {
        F::Text => sc(&rt(v, o)),
        F::Json => {
            let mut j = rjv(v, o);
            sv(&mut j);
            let txt = j.to_string();
            if txt.len() <= o.b {
                txt
            } else {
                json!({"schema":"canvas.v3","ok":false,"complete":false,"error":{"code":"budget","message":"Narrow --fields or --limit, or increase --budget","required_bytes":txt.len()}}).to_string()
            }
        }
        F::Tsv => sc(&rtv(v, o)),
    }
}
fn rt(v: &V, o: &O) -> X {
    let mut s = f!("canvas {}", v.cmd);
    if !v.when.is_empty() {
        s += &f!(" · {}", v.when)
    }
    if let Some(a) = v.ages.iter().map(|x| x.1).max() {
        s += &f!(" · age {}", ag(a))
    }
    s += &if v.gaps.is_empty() {
        " · ok".into()
    } else {
        f!(" · PARTIAL: {}", v.gaps.join("; "))
    };
    s += "\n";
    for w in &v.wn {
        s += &f!("NOTE {w}\n")
    }
    for b in &v.bk {
        match b {
            Bk::Tb(_, t, r, m) => {
                s += &f!("{t} ({})\n", r.len() + m);
                if r.is_empty() {
                    s += "  -\n";
                    continue;
                }
                let c: Vec<Vec<X>> = r
                    .iter()
                    .map(|r| r.iter().filter(|x| kp(o, x.0)).map(|x| cel(&x.1)).collect())
                    .collect();
                let mut w = vec![0; c.iter().map(Vec::len).max().unwrap_or(0)];
                for r in &c {
                    for (i, x) in r.iter().enumerate() {
                        w[i] = w[i].max(x.chars().count().min(48))
                    }
                }
                for r in &c {
                    let mut l = X::new();
                    for (i, x) in r.iter().enumerate() {
                        if i + 1 == r.len() {
                            l += x
                        } else {
                            l += &f!("{:<w$}  ", cut(x, 47), w = w[i])
                        }
                    }
                    s += l.trim_end();
                    s += "\n";
                    if s.len() > o.b {
                        break;
                    }
                }
                if *m > 0 {
                    s += &f!("  … +{m} (--limit)\n")
                }
            }
            Bk::Fd(_, t, p) => {
                if !t.is_empty() {
                    s += &f!("{t}\n")
                }
                for (k, c) in p.iter().filter(|x| kp(o, x.0) && !matches!(x.1, Ce::Z)) {
                    s += &f!("  {k}: {}\n", cel(c))
                }
            }
            Bk::Tx(_, t, b, u) => {
                if b.trim().is_empty() {
                    continue;
                }
                s += &f!(
                    "{t}{}\n{}\n",
                    if *u { " (untrusted)" } else { "" },
                    b.trim_end()
                )
            }
        }
        if s.len() > o.b {
            let mut c = o.b.min(s.len());
            while !s.is_char_boundary(c) {
                c -= 1
            }
            s.truncate(c);
            s += "\n… cut at budget (--budget, --limit, or one item)\n";
            break;
        }
    }
    if let Some(c) = &v.cur {
        s += &f!("CURSOR {c}\n")
    }
    if !v.next.is_empty() {
        s += &f!("NEXT {}\n", v.next.join(" · "))
    }
    s
}
fn cj(c: &Ce) -> J {
    match c {
        Ce::T(t) => json!(t),
        Ce::N(n) => json!((n * 100.).round() / 100.),
        Ce::Z => J::Null,
    }
}
fn rjv(v: &V, o: &O) -> J {
    let mut m = serde_json::Map::new();
    let ob = |r: &Rw| {
        J::Object(
            r.iter()
                .filter(|x| kp(o, x.0) && !matches!(x.1, Ce::Z))
                .map(|(k, c)| (k.to_string(), cj(c)))
                .collect(),
        )
    };
    for (k, x) in [
        ("schema", json!("canvas.v3")),
        ("ok", json!(true)),
        ("cmd", json!(v.cmd)),
        ("as_of", json!(now().to_string())),
        ("complete", json!(v.gaps.is_empty())),
        ("gaps", json!(v.gaps)),
        (
            "age_s",
            json!(
                v.ages
                    .iter()
                    .cloned()
                    .collect::<std::collections::BTreeMap<_, _>>()
            ),
        ),
    ] {
        m.insert(k.into(), x);
    }
    if !v.wn.is_empty() {
        m.insert("warnings".into(), json!(v.wn));
    }
    for b in &v.bk {
        match b {
            Bk::Tb(n, _, r, mo) => {
                let dest = m.entry(n.to_string()).or_insert_with(|| J::Array(vec![]));
                if let Some(list) = dest.as_array_mut() {
                    list.extend(r.iter().map(ob))
                }
                if *mo > 0 {
                    m.insert(f!("{n}_more"), json!(mo));
                }
            }
            Bk::Fd(n, _, p) => {
                m.insert(n.to_string(), ob(p));
            }
            Bk::Tx(n, _, b, _) => {
                m.insert(n.to_string(), json!(b));
            }
        }
    }
    if !v.items.is_empty() {
        m.insert("items".into(), json!(v.items));
    }
    if let Some(c) = &v.cur {
        m.insert("cursor".into(), json!(c));
    }
    m.insert("next".into(), json!(v.next));
    J::Object(m)
}
fn rtv(v: &V, o: &O) -> X {
    let mut s = X::new();
    for b in &v.bk {
        if let Bk::Tb(n, _, r, _) = b
            && let Some(f) = r.first()
        {
            s += &f!(
                "# {n}\n{}\n",
                f.iter()
                    .map(|x| x.0)
                    .filter(|k| kp(o, k))
                    .collect::<Vec<_>>()
                    .join("\t")
            );
            for r in r {
                s += &r
                    .iter()
                    .filter(|x| kp(o, x.0))
                    .map(|x| cel(&x.1).replace(['\t', '\n'], " "))
                    .collect::<Vec<_>>()
                    .join("\t");
                s += "\n"
            }
        }
    }
    s
}
fn re(x: &E, f: F) -> X {
    let t = raw_error(x, f);
    if f == F::Json {
        if let Ok(mut j) = serde_json::from_str::<J>(&t) {
            sv(&mut j);
            return j.to_string();
        }
    }
    sc(&t)
}
fn raw_error(x: &E, f: F) -> X {
    if f == F::Json {
        json!({"schema":"canvas.v3","ok":false,"error":{"code":x.k.n(),"retryable":x.k.r(),"message":x.m,"fix":x.f,"candidates":x.c}}).to_string()
    } else {
        let mut s = f!("ERROR {} · {}\n", x.k.n(), x.m);
        for c in &x.c {
            s += &f!("  {c}\n")
        }
        if let Some(f) = &x.f {
            s += &f!("FIX {f}\n")
        }
        s
    }
}
fn h2t(h: &str) -> (X, Vec<(X, X)>) {
    let mut o = X::with_capacity(h.len() / 2);
    let mut ln: Vec<(X, X)> = vec![];
    let mut op: Option<(X, usize)> = None;
    let mut sk: Option<X> = None;
    let mut pre = 0usize;
    let mut r = h;
    while !r.is_empty() {
        let Some(lt) = r.find('<') else {
            if sk.is_none() {
                ptx(&mut o, r, pre > 0)
            }
            break;
        };
        if sk.is_none() {
            ptx(&mut o, &r[..lt], pre > 0)
        }
        r = &r[lt..];
        if r.starts_with("<!--") {
            r = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        let Some(gt) = r.find('>') else { break };
        let tg = &r[1..gt];
        r = &r[gt + 1..];
        let cl = tg.starts_with('/');
        let n = tg
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<X>()
            .to_ascii_lowercase();
        if let Some(e) = &sk {
            if cl && n == *e {
                sk = None
            }
            continue;
        }
        match (n.as_str(), cl) {
            ("script" | "style" | "noscript" | "template", false) => sk = Some(n.clone()),
            ("br", _) => o.push('\n'),
            ("li", false) => {
                nl(&mut o);
                o += "- "
            }
            ("pre", false) => {
                pre += 1;
                nl(&mut o)
            }
            ("pre", true) => {
                pre = pre.saturating_sub(1);
                nl(&mut o)
            }
            ("td" | "th", true) => o += " | ",
            (
                "p" | "div" | "ul" | "ol" | "table" | "tr" | "blockquote" | "section" | "article"
                | "header" | "footer" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hr" | "dl"
                | "dt" | "dd" | "figure",
                _,
            ) => {
                nl(&mut o);
                if !o.is_empty() && !o.ends_with("\n\n") {
                    o.push('\n')
                }
            }
            ("a", false) => {
                if let Some(h) = at(tg, "href") {
                    op = Some((h, o.len()))
                }
            }
            ("a", true) => {
                if let Some((h, s)) = op.take() {
                    let l = o.get(s..).unwrap_or("").trim().to_string();
                    if !h.starts_with("javascript:")
                        && !h.starts_with('#')
                        && !ln.iter().any(|x| x.1 == h)
                    {
                        ln.push((l, h))
                    }
                }
            }
            ("img", _) => {
                if let Some(a) = at(tg, "alt").filter(|a| !a.trim().is_empty()) {
                    o += &f!("[image: {}]", a.trim())
                }
            }
            ("iframe", false) => {
                if let Some(s) = at(tg, "src") {
                    ln.push(("embedded".into(), s))
                }
            }
            _ => {}
        }
    }
    let mut t = X::new();
    let mut bl = 0;
    for l in o.lines() {
        let l = l.trim_end().trim_start_matches(' ');
        if l.is_empty() {
            bl += 1;
            continue;
        }
        if !t.is_empty() {
            t += if bl > 0 { "\n\n" } else { "\n" }
        }
        bl = 0;
        t += l
    }
    (t, ln)
}
fn ptx(o: &mut X, r: &str, pre: bool) {
    let d = de(r);
    if pre {
        *o += &d;
        return;
    }
    for (i, w) in d.split(char::is_whitespace).enumerate() {
        if i > 0 && !o.is_empty() && !o.ends_with([' ', '\n']) {
            o.push(' ')
        }
        *o += w
    }
}
fn nl(o: &mut X) {
    while o.ends_with(' ') {
        o.pop();
    }
    if !o.is_empty() && !o.ends_with('\n') {
        o.push('\n')
    }
}
fn at(t: &str, n: &str) -> Option<X> {
    let l = t.to_ascii_lowercase();
    let mut s = 0;
    while let Some(f) = l[s..].find(n) {
        let a = s + f;
        s = a + n.len();
        let af = l[a + n.len()..].trim_start();
        if !(a == 0 || l.as_bytes()[a - 1].is_ascii_whitespace()) || !af.starts_with('=') {
            continue;
        }
        let v = t[t.len() - af.len() + 1..].trim_start();
        let p = match v.chars().next()? {
            q @ ('"' | '\'') => v[1..].split(q).next().unwrap_or(""),
            _ => v
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                .unwrap_or(""),
        };
        return Some(de(p));
    }
    None
}
fn de(r: &str) -> X {
    if !r.contains('&') {
        return r.into();
    }
    let mut o = X::with_capacity(r.len());
    let mut r = r;
    while let Some(a) = r.find('&') {
        o += &r[..a];
        r = &r[a..];
        match r
            .find(';')
            .filter(|e| *e <= 10)
            .and_then(|e| en(&r[1..e]).map(|c| (c, e)))
        {
            Some((c, e)) => {
                o.push(c);
                r = &r[e + 1..]
            }
            None => {
                o.push('&');
                r = &r[1..]
            }
        }
    }
    o + r
}
fn en(n: &str) -> Option<char> {
    if let Some(x) = n.strip_prefix('#') {
        let c = match x.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16).ok()?,
            None => x.parse().ok()?,
        };
        return char::from_u32(c).filter(|c| !c.is_control() || *c == '\n' || *c == '\t');
    }
    let mut i = ENT.split(' ');
    while let (Some(k), Some(v)) = (i.next(), i.next()) {
        if k == n {
            let c = v.chars().next()?;
            return Some(if c == '\u{a0}' { ' ' } else { c });
        }
    }
    None
}
