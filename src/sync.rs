#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Src {
    User,
    Courses,
    Work,
    Ann,
    Planner,
    Inbox,
}
impl Src {
    fn k(self) -> &'static str {
        [
            "user",
            "courses",
            "work",
            "announcements",
            "planner",
            "inbox",
        ][self as usize]
    }
    fn max(self) -> i64 {
        [86400, 900, 300, 900, 300, 300][self as usize]
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum Fr {
    #[default]
    Def,
    Force,
    Off,
    Max(i64),
}
struct Cx {
    memory: bool,
    light: bool,
    secret: X,
    stamp: Option<std::time::SystemTime>,

    a: Ac,
    st: Sto,
    s: Sn,
    fr: Fr,
    wn: Vec<X>,
    miss: Vec<X>,
    cl: Option<Cl>,
}
impl Cx {
    fn new(a: Ac, fr: Fr) -> R<Self> {
        let secret = a.tok()?;
        Self::create(a, fr, secret, false)
    }
    fn create(a: Ac, fr: Fr, secret: X, memory: bool) -> R<Self> {
        let st = Sto::bound(&a.p.name, &a.p.base_url, &secret);
        let stamp = if memory { None } else { st.stamp() };
        let s = if memory {
            Sn {
                v: VER,
                b: a.p.base_url.clone(),
                ..Default::default()
            }
        } else {
            st.load(&a.p.base_url)
        };
        Ok(Self {
            memory,
            light: false,
            secret,
            stamp,
            a,
            st,
            s,
            fr,
            wn: vec![],
            miss: vec![],
            cl: None,
        })
    }
    fn observe(&mut self) {
        self.wn.clear();
        self.miss.clear();
        if !self.memory && self.stamp != self.st.stamp() {
            self.stamp = self.st.stamp();
            self.s = self.st.load(&self.a.p.base_url);
        }
        if let Some(c) = &self.cl {
            c.memo.oldest.store(ns(), Relaxed)
        }
    }
    fn cl(&mut self) -> R<&Cl> {
        if self.fr == Fr::Off {
            Err(e(K::Nb, "Needs Canvas, but --offline was given.")
                .fx("Run again without --offline."))?
        }
        if self.cl.is_none() {
            let mut c = Cl::new(&self.a.p.base_url, self.secret.clone())?;
            if !self.memory {
                c.memo.file = self.st.p.as_ref().map(|p| p.join("reads.sqlite"));
            }
            c.memo.oldest.store(ns(), Relaxed);
            self.cl = Some(c)
        }
        let c = self.cl.as_mut().unwrap();
        c.memo.generation.clone_from(&self.s.generation);
        c.memo.ttl = match self.fr {
            Fr::Max(t) => t.clamp(0, 300),
            _ => 300,
        };
        c.memo.fresh = self.fr == Fr::Force;
        Ok(c)
    }
    fn tz(&self) -> Tz {
        tz(self
            .s
            .u
            .as_ref()
            .and_then(|u| u.tz.as_deref())
            .or(self.a.p.timezone.as_deref()))
    }
    fn age(&self, x: Src) -> Option<i64> {
        self.s
            .src
            .get(x.k())
            .filter(|s| s.at > 0)
            .map(|s| ns() - s.at)
    }
    fn stale(&self, x: Src) -> bool {
        if x == Src::Work && self.s.light && !self.light && self.fr != Fr::Off {
            return true;
        }
        match (self.fr, self.age(x)) {
            (_, None) | (Fr::Force, _) => true,
            (_, Some(a)) if a < 0 => true,
            (Fr::Off, _) => false,
            (Fr::Max(m), Some(a)) => a > m,
            (Fr::Def, Some(a)) => a > x.max(),
        }
    }
    fn ages(&self, x: &[Src]) -> Vec<(X, i64)> {
        x.iter()
            .filter_map(|s| self.age(*s).map(|a| (s.k().into(), a)))
            .collect()
    }
    fn gaps(&self, x: &[Src]) -> Vec<X> {
        x.iter()
            .chain(std::iter::once(&Src::User))
            .filter_map(|s| {
                self.s
                    .src
                    .get(s.k())
                    .and_then(|t| t.gap.as_ref())
                    .map(|g| f!("{}: {g}", s.k()))
            })
            .chain(
                (self.s.light && !self.light && x.contains(&Src::Work))
                    .then(|| "Detailed grades and linked items not loaded".to_owned()),
            )
            .chain(self.miss.iter().map(|k| f!("{k}: not saved yet (offline)")))
            .collect()
    }
    fn ensure(&mut self, x: &[Src]) -> R<()> {
        if self.s.src.get("courses").is_some_and(|s| s.at < 1)
            && self.fr == Fr::Off
            && self.s.cs.is_empty()
        {
            return Err(e(K::Nb, "No usable offline course data"));
        }
        let mut n = x.to_vec();
        if n.iter().any(|s| matches!(s, Src::Work | Src::Ann)) {
            n.push(Src::Courses)
        }
        n.push(Src::User);
        n.sort();
        n.dedup();
        let sl: Vec<Src> = n.iter().copied().filter(|s| self.stale(*s)).collect();
        if sl.is_empty() {
            return Ok(());
        }
        if self.fr == Fr::Off {
            if !n.iter().any(|s| *s != Src::User && self.age(*s).is_some()) {
                Err(e(
                    K::Nb,
                    f!(
                        "No saved data yet: {}.",
                        sl.iter().map(|s| s.k()).collect::<Vec<_>>().join(", ")
                    ),
                )
                .fx("Run once without --offline."))?
            }
            self.miss = sl
                .iter()
                .filter(|s| **s != Src::User)
                .map(|s| s.k().into())
                .collect();
            return Ok(());
        }
        let _l = if self.memory { None } else { self.st.lock() };
        if !self.memory {
            self.s = self.st.load(&self.a.p.base_url);
        }
        let sl: Vec<Src> = n.iter().copied().filter(|s| self.stale(*s)).collect();
        if sl.is_empty() {
            return Ok(());
        }
        self.cl()?;
        let c = self.cl.take().unwrap();
        let r = self.fetch(&c, &sl);
        self.cl = Some(c);
        match r {
            Err(x) if x.k == K::Nb && n.iter().all(|s| self.age(*s).is_some()) => {
                self.wn.push(f!("STALE: {} Showing saved data.", x.m));
                return Ok(());
            }
            Err(x) if x.k == K::Ai => {
                self.s = Sn {
                    b: self.a.p.base_url.clone(),
                    v: VER,
                    ..Default::default()
                };
                if !self.memory {
                    self.st.clear()
                }
                return Err(x);
            }
            r => r?,
        }
        if !self.memory {
            if let Some(w) = self.st.save(&self.s)? {
                self.wn.push(w)
            }
            self.stamp = self.st.stamp();
        }
        Ok(())
    }
    fn fetch(&mut self, c: &Cl, sl: &[Src]) -> R<()> {
        let old = self.s.clone();
        if let Some(u) = &old.u {
            let _ = c.subject.set(u.id.clone());
        }
        let wa = |s: Src| sl.contains(&s);
        let kn: Vec<X> = self.s.cs.iter().map(|c| c.id.clone()).collect();
        let et = self.s.src.get("planner").and_then(|s| s.etag.clone());
        let cc = c.conc();
        let r2 = kn.is_empty() && (wa(Src::Work) || wa(Src::Ann));
        let r1: Vec<X> = if r2 { vec![] } else { kn.clone() };
        type Ap = Box<dyn FnOnce(&mut Sn, i64) + Send>;
        type Fx = (&'static str, R<Ap>, Vec<X>);
        let mut j: Vec<Jb<Fx>> = vec![];
        if wa(Src::User) {
            j.push(Box::new(|| {
                (
                    "user",
                    user(c).map(|u| Box::new(move |s: &mut Sn, _: i64| s.u = Some(u)) as Ap),
                    vec![],
                )
            }))
        }
        if wa(Src::Courses) {
            j.push(Box::new(|| match courses(c) {
                Ok(mut cs) => {
                    let ids = cs.iter().map(|x| x.id.clone()).collect();
                    (
                        "courses",
                        Ok(Box::new(move |s: &mut Sn, _: i64| {
                            for x in &mut cs {
                                if let Some(p) = s.cs.iter().find(|p| p.id == x.id) {
                                    x.gs = p.gs.clone();
                                    x.wt |= p.wt
                                }
                            }
                            s.cs = cs
                        }) as Ap),
                        ids,
                    )
                }
                Err(x) => ("courses", Err(x), vec![]),
            }))
        }
        if wa(Src::Planner) {
            let e = et.clone();
            j.push(Box::new(move || {
                (
                    "planner",
                    planner(c, e.as_deref()).map(|p| {
                        Box::new(move |s: &mut Sn, t: i64| match p {
                            Some(p) => {
                                s.dn = p.dn;
                                s.td = p.td;
                                s.src.insert(
                                    "planner".into(),
                                    Ss {
                                        at: t,
                                        gap: None,
                                        etag: p.et,
                                    },
                                );
                            }
                            None => {
                                if let Some(x) = s.src.get_mut("planner") {
                                    x.at = t;
                                    x.gap = None
                                }
                            }
                        }) as Ap
                    }),
                    vec![],
                )
            }))
        }
        if wa(Src::Inbox) {
            j.push(Box::new(|| {
                (
                    "inbox",
                    inbox(c).map(|n| Box::new(move |s: &mut Sn, _: i64| s.ib = Some(n)) as Ap),
                    vec![],
                )
            }))
        }
        let light = self.light && (old.light || !old.src.contains_key("work"));
        let wk = |ids: Vec<X>| -> Jb<Fx> {
            Box::new(move || {
                (
                    "work",
                    work(c, &ids, light).map(|r| {
                        Box::new(move |s: &mut Sn, t: i64| {
                            let gc: S<X> = r.gaps.iter().map(|g| g.0.clone()).collect();
                            s.light = light;
                            for id in r.gs.keys() {
                                s.work_at.insert(id.clone(), t);
                            }
                            for id in &gc {
                                s.work_at.remove(id);
                            }
                            s.w = r.w;

                            for (id, (wt, gs)) in r.gs {
                                if let Some(c) = s.cs.iter_mut().find(|c| c.id == id) {
                                    c.wt = wt;
                                    c.gs = gs
                                }
                            }
                            if !r.gaps.is_empty() {
                                let n: Vec<X> = r
                                    .gaps
                                    .iter()
                                    .map(|(i, y)| f!("{} ({y})", lab(s, i)))
                                    .collect();
                                s.src.insert(
                                    "work".into(),
                                    Ss {
                                        at: t,
                                        gap: Some(f!("unreadable courses: {}", n.join("; "))),
                                        etag: None,
                                    },
                                );
                            }
                        }) as Ap
                    }),
                    vec![],
                )
            })
        };
        let an = |ids: Vec<X>| -> Jb<Fx> {
            Box::new(move || {
                (
                    "announcements",
                    anns(c, &ids, 14).map(|a| Box::new(move |s: &mut Sn, _: i64| s.an = a) as Ap),
                    vec![],
                )
            })
        };
        if !r1.is_empty() {
            if wa(Src::Work) {
                j.push(wk(r1.clone()))
            }
            if wa(Src::Ann) {
                j.push(an(r1.clone()))
            }
        }
        let mut rs = par(cc, j);
        let nc: Option<Vec<X>> = rs
            .iter()
            .find(|x| x.0 == "courses" && x.1.is_ok())
            .map(|x| x.2.clone());
        let ids = nc.clone().unwrap_or(kn.clone());
        let chg = nc
            .as_ref()
            .is_some_and(|n| n.iter().collect::<S<_>>() != r1.iter().collect::<S<_>>());
        if ids.is_empty() && nc.is_some() {
            rs.retain(|x| x.0 != "work" && x.0 != "announcements");
            for k in ["work", "announcements"] {
                rs.push((k, Ok(Box::new(|_, _| {})), vec![]))
            }
        } else if (r2 || chg) && !ids.is_empty() {
            let mut j: Vec<Jb<Fx>> = vec![];
            if wa(Src::Work) || chg && old.src.contains_key("work") {
                j.push(wk(ids.clone()))
            }
            if wa(Src::Ann) || chg && old.src.contains_key("announcements") {
                j.push(an(ids.clone()))
            }
            rs.retain(|x| x.0 != "work" && x.0 != "announcements");
            rs.extend(par(cc, j))
        }
        let t = ns();
        let mut fatal = None;
        let mut s = std::mem::take(&mut self.s);
        for (k, r, _) in rs {
            match r {
                Ok(ap) => {
                    ap(&mut s, t);
                    let en = s.src.entry(k.into()).or_default();
                    if k != "planner" && !(k == "work" && en.at == t && en.gap.is_some()) {
                        *en = Ss {
                            at: t,
                            gap: None,
                            etag: None,
                        }
                    }
                }
                Err(x) if matches!(x.k, K::Ai | K::Ar | K::Nb) => fatal = Some(x),
                Err(x) => {
                    s.src.entry(k.into()).or_default().gap = Some(x.m.clone());
                    self.wn.push(f!("{k}: {}", x.m))
                }
            }
        }
        if let Some(ref ids) = nc {
            let valid: S<_> = ids.iter().collect();
            s.w.retain(|w| valid.contains(&w.c));
            s.work_at.retain(|id, _| valid.contains(id));
            s.an.retain(|a| valid.contains(&a.c));
            s.td.retain(|t| t.c.as_ref().is_none_or(|c| valid.contains(c)));
            s.ch.retain(|a| a.c.is_empty() || valid.contains(&a.c));
        }
        if old
            .u
            .as_ref()
            .zip(s.u.as_ref())
            .is_some_and(|(a, b)| a.id != b.id)
        {
            self.s = old;
            return Err(ar("Account identity changed. Reconnect before reading."));
        }
        if s.w != old.w
            || nc.is_some() && chg
            || s.generation.is_empty()
            || wa(Src::Work)
            || old.td != s.td
        {
            s.generation = rh(16);
        }
        for w in &mut s.w {
            w.done = s.dn.contains(&w.id)
        }
        if let Some(x) = fatal {
            self.s = old;
            return Err(x);
        }
        self.s = s;
        rch(&old, &mut self.s, t);
        Ok(())
    }
    fn delivery(&self, co: &str, shown: &[Ch], skip: bool) -> Option<(X, u64)> {
        if skip || (shown.is_empty() && self.s.cur.contains_key(co)) {
            return None;
        }
        Some((co.into(), shown.last().map_or(self.s.seq, |c| c.seq)))
    }
    fn take(&mut self, co: &str, l: usize, c: Option<&str>, adv: bool) -> (Vec<Ch>, usize) {
        let cur = match self.s.cur.get(co) {
            Some(x) => *x,
            None if co == "default" => 0,
            None => {
                let q = self.s.seq;
                if adv && c.is_none() {
                    self.scur(co, q)
                }
                q
            }
        };
        if self
            .s
            .ch
            .first()
            .is_some_and(|h| cur.saturating_add(1) < h.seq)
        {
            self.wn
                .push("Change history expired. Refresh the complete view.".into())
        }
        let un: Vec<&Ch> = self
            .s
            .ch
            .iter()
            .filter(|x| x.seq > cur && c.is_none_or(|i| x.c == i))
            .collect();
        let sh: Vec<Ch> = un.iter().take(l).map(|x| (*x).clone()).collect();
        let rem = un.len() - sh.len();
        if adv
            && c.is_none()
            && let Some(x) = sh.last()
        {
            let q = x.seq;
            self.scur(co, q)
        }
        (sh, rem)
    }
    fn scur(&mut self, co: &str, q: u64) {
        let _l = self.st.lock();
        let mut t = self.st.load(&self.a.p.base_url);
        let e = t.cur.entry(co.into()).or_insert(0);
        *e = (*e).max(q);
        self.s.cur.insert(co.into(), *e);
        if let Ok(Some(w)) = self.st.save(&t) {
            self.wn.push(w)
        }
    }
    fn inval(&mut self, k: &[&str]) {
        let _l = self.st.lock();
        let mut t = self.st.load(&self.a.p.base_url);
        for k in k {
            if let Some(s) = t.src.get_mut(*k) {
                s.at = s.at.min(1);
                s.etag = None
            }
        }
        t.generation = rh(16);
        let _ = self.st.save(&t);
        self.s = t
    }
}
fn lab(s: &Sn, i: &str) -> X {
    s.cs.iter()
        .find(|c| c.id == i)
        .map_or(i.into(), |c| c.lab().into())
}
fn rch(o: &Sn, n: &mut Sn, t: i64) {
    let mut f: Vec<(X, X, X)> = vec![];
    let had = |k: &str| o.src.get(k).is_some_and(|s| s.at > 0);
    let z = tz(n.u.as_ref().and_then(|u| u.tz.as_deref()));
    let wh = |r: &Option<X>| {
        r.as_deref()
            .and_then(pt)
            .map_or("no date".into(), |t| sw(t, &z))
    };
    if had("work") {
        let pv: M<&str, &W> = o.w.iter().map(|w| (w.id.as_str(), w)).collect();
        for w in &n.w {
            let r = f!("a{}", w.id);
            let mut p = |x: String| f.push((r.clone(), w.c.clone(), x));
            let Some(b) = pv.get(w.id.as_str()) else {
                p(f!("new: {} (due {})", w.t, wh(&w.due)));
                continue;
            };
            if b.due != w.due {
                p(f!("{}: due moved {} → {}", w.t, wh(&b.due), wh(&w.due)))
            }
            if b.pts != w.pts {
                p(f!("{}: points changed", w.t))
            }
            if b.s.as_ref().is_some_and(|s| s.miss) && w.s.as_ref().is_some_and(|s| !s.miss) {
                p(f!("{}: missing flag cleared", w.t))
            }
            let (os, nw) = (b.s.as_ref(), w.s.as_ref());
            if o.light && !n.light {
                if !os.is_some_and(|s| s.miss) && nw.is_some_and(|s| s.miss) {
                    p(f!("{}: now marked missing", w.t))
                }
                continue;
            }
            let sc = |s: Option<&Sb>| s.filter(|s| !s.hid).and_then(|s| s.sc);
            match (sc(os), sc(nw)) {
                (None, Some(x)) => p(f!(
                    "{}: graded {}{}",
                    w.t,
                    fnum(x),
                    w.pts.map(|p| f!("/{}", fnum(p))).d()
                )),
                (Some(a), Some(b)) if (a - b).abs() > f64::EPSILON => {
                    p(f!("{}: score {} → {}", w.t, fnum(a), fnum(b)))
                }
                _ => {}
            }
            let (a, b) = (os.map_or(0, |s| s.uc), nw.map_or(0, |s| s.uc));
            if b > a {
                p(f!(
                    "{}: {} new comment{}",
                    w.t,
                    b - a,
                    if b - a == 1 { "" } else { "s" }
                ))
            }
            if !os.is_some_and(|s| s.miss) && nw.is_some_and(|s| s.miss) {
                p(f!("{}: now marked missing", w.t))
            }
        }
    }
    if had("work") && n.src.get("work").is_some_and(|x| x.gap.is_none()) {
        let ids: S<_> = n.w.iter().map(|w| &w.id).collect();
        for w in &o.w {
            if !ids.contains(&w.id) && n.cs.iter().any(|c| c.id == w.c) {
                f.push((f!("a{}", w.id), w.c.clone(), "No longer visible".into()))
            }
        }
    }
    if had("announcements") {
        let sn: S<&str> = o.an.iter().map(|a| a.id.as_str()).collect();
        for a in n.an.iter().filter(|a| !sn.contains(a.id.as_str())) {
            f.push((f!("n{}", a.id), a.c.clone(), f!("announcement: {}", a.t)))
        }
    }
    if had("courses") {
        for c in n.cs.iter().filter(|c| !c.hide) {
            if let (Some(a), Some(b)) = (
                o.cs.iter().find(|x| x.id == c.id).and_then(|x| x.score),
                c.score,
            ) && (a - b).abs() >= 0.05
            {
                f.push((
                    f!("c{}", c.id),
                    c.id.clone(),
                    f!("course grade {}% → {}%", fnum(a), fnum(b)),
                ))
            }
        }
    }
    for (r, c, w) in f {
        n.seq += 1;
        n.ch.push(Ch {
            seq: n.seq,
            at: t,
            r,
            c,
            w,
        })
    }
    let x = n.ch.len().saturating_sub(400);
    n.ch.drain(..x);
}
#[cfg(test)]
mod t4 {
    use super::*;
    #[test]
    fn refs() {
        for r in [
            "a123",
            "c45",
            "q9",
            "d7",
            "n8",
            "f99",
            "p45:lab-notes",
            "m3",
            "v12",
        ] {
            assert_eq!(Rf::p(r).unwrap().to_string(), r)
        }
        for j in ["", "a", "x12", "a12b", "p:s", "p12:", "a../1", "é1"] {
            assert!(Rf::p(j).is_none(), "{j}")
        }
        assert_eq!(
            Rf::u("https://s/courses/1/assignments/22?x")
                .unwrap()
                .to_string(),
            "a22"
        );
        assert_eq!(
            Rf::u("https://s/courses/1/pages/wk-3").unwrap().to_string(),
            "p1:wk-3"
        );
        assert_eq!(Rf::u("/courses/5").unwrap().to_string(), "c5");
        assert!(Rf::u("https://e.com/x").is_none())
    }
    #[test]
    fn state() {
        let n: Ts = "2026-10-12T12:00:00Z".parse().unwrap();
        let w = |d: &str, s: Option<Sb>| W {
            id: "1".into(),
            c: "c".into(),
            due: Some(d.into()),
            pts: Some(10.),
            ty: vec!["online_upload".into()],
            s,
            ..Default::default()
        };
        let (p, f) = ("2026-10-10T00:00:00Z", "2026-10-20T00:00:00Z");
        let s = |x: &str| Sb {
            st: x.into(),
            ..Default::default()
        };
        assert_eq!(st(&w(f, None), n), St::Op);
        assert_eq!(st(&w(p, Some(s("unsubmitted"))), n), St::Ov);
        assert_eq!(
            st(
                &w(
                    p,
                    Some(Sb {
                        miss: true,
                        ..s("unsubmitted")
                    })
                ),
                n
            ),
            St::Mi
        );
        assert_eq!(
            st(
                &w(
                    p,
                    Some(Sb {
                        sub: Some("x".into()),
                        ..s("submitted")
                    })
                ),
                n
            ),
            St::Sb
        );
        assert_eq!(
            st(
                &w(
                    p,
                    Some(Sb {
                        sc: Some(9.),
                        ..s("graded")
                    })
                ),
                n
            ),
            St::Gr
        );
        assert_eq!(
            st(
                &w(
                    p,
                    Some(Sb {
                        sc: Some(9.),
                        hid: true,
                        ..s("graded")
                    })
                ),
                n
            ),
            St::Sb
        );
        assert_eq!(
            st(
                &w(
                    p,
                    Some(Sb {
                        exc: true,
                        miss: true,
                        ..s("x")
                    })
                ),
                n
            ),
            St::Ex
        );
        assert_eq!(
            st(
                &W {
                    ty: vec!["on_paper".into()],
                    ..w(p, None)
                },
                n
            ),
            St::Of
        );
        assert_eq!(
            st(
                &W {
                    done: true,
                    ..w(p, None)
                },
                n
            ),
            St::Dn
        )
    }
    #[test]
    fn weight() {
        let c = Co {
            id: "c".into(),
            wt: true,
            gs: vec![
                Gr {
                    id: "g".into(),
                    w: 40.,
                    ..Default::default()
                },
                Gr {
                    id: "h".into(),
                    w: 60.,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let a = W {
            id: "1".into(),
            c: "c".into(),
            g: Some("g".into()),
            pts: Some(10.),
            ..Default::default()
        };
        let all = vec![
            a.clone(),
            W {
                id: "2".into(),
                pts: Some(30.),
                ..a.clone()
            },
        ];
        assert_eq!(wt(&a, &c, &all), Some(10.));
        assert_eq!(wt(&a, &Co { wt: false, ..c }, &all), Some(25.))
    }
    #[test]
    fn labels() {
        let l = |c: &str| {
            Co {
                code: c.into(),
                ..Default::default()
            }
            .lab()
            .to_string()
        };
        assert_eq!(
            (
                l("English 12-Lambert-4054 10"),
                l("BAHS Student Life 26-27"),
                l("BIO")
            ),
            (
                "English 12".into(),
                "BAHS Student Life 26-27".into(),
                "BIO".into()
            )
        )
    }
    #[test]
    fn changes() {
        let mut o = Sn::default();
        let w = |i: &str, d: &str, s: Option<f64>| W {
            id: i.into(),
            c: "1".into(),
            t: f!("W{i}"),
            due: Some(d.into()),
            pts: Some(10.),
            s: Some(Sb {
                st: "graded".into(),
                sc: s,
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut n = Sn {
            w: vec![w("1", "2026-10-13T04:59:00Z", None)],
            ..Default::default()
        };
        rch(&o, &mut n, 1);
        assert!(n.ch.is_empty());
        o.src.insert(
            "work".into(),
            Ss {
                at: 1,
                ..Default::default()
            },
        );
        o.w = n.w.clone();
        let mut x = Sn {
            w: vec![
                w("1", "2026-10-14T04:59:00Z", Some(9.)),
                w("2", "2026-10-20T04:59:00Z", None),
            ],
            ..Default::default()
        };
        rch(&o, &mut x, 2);
        let ws: Vec<&str> = x.ch.iter().map(|c| c.w.as_str()).collect();
        assert!(
            ws.iter().any(|w| w.contains("due moved"))
                && ws.iter().any(|w| w.contains("graded 9/10"))
                && ws.iter().any(|w| w.starts_with("new: W2")),
            "{ws:?}"
        );
        assert_eq!(x.seq, 3)
    }
    #[test]
    fn store() {
        let d = std::env::temp_dir().join(f!("cs-{}", rh(6)));
        let s = Sto {
            p: Some(d.join("p")),
            f: d.join("f"),
        };
        let mut n = s.load("https://a");
        n.src.insert(
            "courses".into(),
            Ss {
                at: 5,
                ..Default::default()
            },
        );
        assert!(s.save(&n).unwrap().is_none());
        assert_eq!(s.load("https://a").src["courses"].at, 5);
        assert!(s.load("https://b").src.is_empty());
        assert!(s.lock().is_some())
    }
}
