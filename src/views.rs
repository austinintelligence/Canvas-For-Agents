fn rc<'a>(x: &'a Cx, r: &str) -> R<&'a Co> {
    let cs = &x.s.cs;
    let n = r.trim();
    let n =
        x.a.p
            .aliases
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map_or(n, |x| x.1.as_str());
    let id = n
        .strip_prefix('c')
        .filter(|r| r.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or(n);
    if let Some(c) = cs.iter().find(|c| c.id == id) {
        return Ok(c);
    }
    let l = n.to_lowercase();
    let ex: Vec<&Co> = cs
        .iter()
        .filter(|c| {
            c.code.to_lowercase() == l
                || c.nick.as_deref().is_some_and(|k| k.to_lowercase() == l)
                || c.name.to_lowercase() == l
        })
        .collect();
    if ex.len() == 1 {
        return Ok(ex[0]);
    }
    let pa: Vec<&Co> = cs
        .iter()
        .filter(|c| {
            [&*c.code, &*c.name, c.nick.as_deref().unwrap_or("")]
                .iter()
                .any(|f| f.to_lowercase().contains(&l))
        })
        .collect();
    match pa.len() {
        1 => Ok(pa[0]),
        0 => Err(nf(f!("No current course matches \"{r}\".")).fx(
            "`canvas grades` lists courses; `canvas config alias <name> <course>` adds a nickname.",
        )),
        _ => {
            let mut y = e(
                K::Am,
                f!("\"{r}\" matches {} courses; use a ref:", pa.len()),
            );
            y.c = pa
                .iter()
                .map(|c| f!("c{}  {}  {}", c.id, c.code, c.name))
                .collect();
            Err(y)
        }
    }
}
fn dts(w: &W) -> Option<Ts> {
    w.due.as_deref().and_then(pt)
}
fn bt(s: &Sn, w: &W) -> bool {
    matches!((s.cs.iter().find(|c|c.id==w.c).and_then(|c|c.start.as_deref()).and_then(pt),dts(w)),(Some(s),Some(d))if d<s)
}
fn wrow(s: &Sn, w: &W, n: Ts, z: &Tz) -> Rw {
    let t = st(w, n);
    let c = s.cs.iter().find(|c| c.id == w.c);
    let g = c
        .filter(|_| !s.light)
        .and_then(|c| wt(w, c, &s.w))
        .filter(|x| *x > 0.);
    let d = if t == St::Gr {
        w.s.as_ref()
            .and_then(|s| s.sc)
            .map(|x| f!("{}{}", fnum(x), w.pts.map(|p| f!("/{}", fnum(p))).d()))
    } else {
        w.pts.filter(|p| *p > 0.).map(|p| f!("{} pts", fnum(p)))
    };
    let uc = w.s.as_ref().map_or(0, |s| s.uc);
    let mut r: Rw = r![ref:f!("a{}",w.id),course:c.map_or(w.c.clone(),|c|c.lab().into()),title:w.t.clone(),due:dts(w).map_or("no due date".into(),|t|sw(t,z)),state:t.l(),points:d,weight:g.map(|g|f!("{g:.1}%"))];
    if !w.ty.is_empty() {
        r.push(("method", w.ty.join(",").into()))
    }
    if let Some(lock) = w.lock.as_deref().and_then(pt) {
        r.push(("closes", sw(lock, z).into()))
    }
    if uc > 0 {
        r.push((
            "comments",
            f!("{uc} unread comment{}", if uc == 1 { "" } else { "s" }).into(),
        ))
    }
    r
}
fn pday(r: &str, z: &Tz) -> R<Date> {
    let t = now().to_zoned(z.clone()).date();
    let r = r.trim().to_lowercase();
    let p: Vec<&str> = r.split('-').collect();
    match r.as_str() {
        "today" => Some(t),
        "tomorrow" => t.tomorrow().ok(),
        "yesterday" => t.yesterday().ok(),
        _ if p.len() == 3 => {
            (|| Date::new(p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?).ok())()
        }
        _ => None,
    }
    .ok_or_else(|| us(f!("\"{r}\" isn't a date; use YYYY-MM-DD, today, tomorrow.")))
}
fn sod(d: Date, z: &Tz) -> Ts {
    d.to_zoned(z.clone())
        .map(|z| z.timestamp())
        .unwrap_or(now())
}
fn hw(z: &Tz) -> X {
    now()
        .to_zoned(z.clone())
        .strftime("%a %m/%d %H:%M %Z")
        .to_string()
}
fn fm(v: &mut V, x: &Cx, s: &[Src]) {
    v.when = hw(&x.tz());
    v.ages = x.ages(s);
    v.gaps = x.gaps(s);
    v.wn.extend(x.wn.iter().cloned())
}
fn rcid(x: &Cx, c: &Option<X>) -> R<Option<X>> {
    c.as_deref()
        .map(|r| rc(x, r).map(|c| c.id.clone()))
        .transpose()
}
fn pending(w: &W, n: Ts) -> bool {
    st(w, n).un()
        || (w.done
            && w.s.as_ref().is_none_or(|s| {
                !s.exc
                    && s.sub.is_none()
                    && !matches!(s.st.as_str(), "graded" | "submitted" | "pending_review")
            }))
}
fn missing(w: &W, n: Ts) -> bool {
    matches!(st(w, n), St::Mi | St::Ov) || w.s.as_ref().is_some_and(|s| s.miss && !s.exc)
}
fn day_end(n: Ts, z: &Tz, d: i64) -> R<Ts> {
    let date = n
        .to_zoned(z.clone())
        .date()
        .checked_add(jiff::Span::new().days(d))
        .map_err(|_| us("Bad days"))?;
    Ok(sod(date, z))
}
fn h7(n: Ts, d: i64) -> Ts {
    n.checked_add(jiff::SignedDuration::from_hours(24 * d))
        .unwrap_or(n)
}
fn brief(x: &mut Cx, days: i64, co: Option<X>, cn: &str, peek: bool, q: Option<X>) -> R<V> {
    const B: &[Src] = &[Src::Courses, Src::Work, Src::Ann, Src::Planner, Src::Inbox];
    x.ensure(B)?;
    let c = rcid(x, &co)?;
    let c = c.as_deref();
    let (ch, un) = x.take(cn, 15, c, false);
    let (n, z) = (now(), x.tz());
    let s = &x.s;
    let hz = day_end(n, &z, days)?;
    let mut v = V::new("brief");
    v.ack = x.delivery(cn, &ch, peek || c.is_some());
    fm(&mut v, x, B);
    let ic = |w: &W| c.is_none_or(|i| w.c == i);
    let mut du: Vec<&W> =
        s.w.iter()
            .filter(|w| ic(w) && pending(w, n) && dts(w).is_some_and(|d| d >= n && d < hz))
            .collect();
    du.sort_by_key(|w| dts(w));
    let mut dr: Vec<Rw> = du.iter().map(|w| wrow(s, w, n, &z)).collect();
    let up: Vec<&Td> =
        s.td.iter()
            .filter(|t| {
                !t.done
                    && c.is_none_or(|i| t.c.as_deref() == Some(i))
                    && t.due
                        .as_deref()
                        .and_then(pt)
                        .is_some_and(|d| d >= n && d < hz)
            })
            .collect();
    let tw = |t: &Td| t.due.as_deref().and_then(pt).map(|d| sw(d, &z));
    dr.extend(up.iter().filter(|t|t.k!="calendar event").map(|t|r![ref:t.r.clone(),course:t.c.as_deref().map(|i|lab(s,i)),title:t.t.clone(),due:tw(t),state:t.k.clone()]));
    v.table("due", f!("DUE {days}D"), dr, 0);
    let ev: Vec<Rw> = up
        .iter()
        .filter(|t| t.k == "calendar event")
        .take(8)
        .map(|t| r![when:tw(t),course:t.c.as_deref().map(|i|lab(s,i)),title:t.t.clone()])
        .collect();
    if !ev.is_empty() {
        v.table("events", "CALENDAR", ev, 0)
    }
    let am: Vec<&W> = s.w.iter().filter(|w| ic(w) && missing(w, n)).collect();
    let rs = am.iter().filter(|w| bt(s, w)).count();
    let mut mi: Vec<&W> = am.into_iter().filter(|w| !bt(s, w)).collect();
    mi.sort_by_key(|w| std::cmp::Reverse(dts(w)));
    v.table(
        "missing",
        "MISSING",
        mi.iter().take(10).map(|w| wrow(s, w, n, &z)).collect(),
        mi.len().saturating_sub(10),
    );
    if rs > 0 {
        v.wn.push(f!("{rs} missing item(s) due before their term began hidden (copied-course leftovers): `canvas due --missing --all`."))
    }
    let nn = ch.len();
    v.table(
        "new",
        "NEW (oldest first)",
        ch.iter()
            .map(|c| r![ref:c.r.clone(),course:lab(s,&c.c),what:c.w.clone()])
            .collect(),
        un,
    );
    let wk = h7(n, -7);
    let mut gr: Vec<&W> =
        s.w.iter()
            .filter(|w| {
                ic(w)
                    && st(w, n) == St::Gr
                    && w.s
                        .as_ref()
                        .and_then(|s| s.gr.as_deref())
                        .and_then(pt)
                        .is_some_and(|g| g >= wk)
            })
            .collect();
    gr.sort_by_key(|w| std::cmp::Reverse(w.s.as_ref().and_then(|s| s.gr.clone())));
    v.table(
        "graded",
        "GRADED 7D",
        gr.iter().take(8).map(|w| wrow(s, w, n, &z)).collect(),
        gr.len().saturating_sub(8),
    );
    v.table("announcements","ANNOUNCEMENTS 7D",s.an.iter().filter(|a|c.is_none_or(|i|a.c==i)&&a.at.as_deref().and_then(pt).is_some_and(|p|p>=wk)).take(6).map(|a|r![ref:f!("n{}",a.id),course:lab(s,&a.c),title:a.t.clone(),posted:a.at.as_deref().and_then(pt).map(|p|sd(p,&z))]).collect(),0);
    let g: Vec<X> =
        s.cs.iter()
            .filter(|k| c.is_none_or(|i| k.id == i) && !k.hide)
            .filter_map(|k| {
                k.score.map(|x| {
                    f!(
                        "{} {}%{}",
                        k.lab(),
                        fnum(x),
                        k.grade.as_deref().map(|g| f!(" {g}")).d()
                    )
                })
            })
            .collect();
    let mut p: Rw = r![grades:if g.is_empty(){"not shown".into()}else{g.join(" · ")}];
    if let Some(u) = s.ib.filter(|u| *u > 0) {
        p.push(("inbox", f!("{u} unread messages").into()))
    }
    v.fields("summary", "", p);
    if let Some(w) = du.first() {
        v.next.push(f!("canvas show a{} --full", w.id))
    }
    if let Some(w) = mi.first() {
        v.next.push(f!("canvas show a{}", w.id))
    }
    if un > 0 {
        v.next.push("canvas changes".into())
    }
    v.next.push("canvas due --days 14".into());
    if let Some(m) =
        q.filter(|_| nn == 0 && v.gaps.is_empty() && v.wn.is_empty() && x.fr != Fr::Off)
    {
        v.mk = Some(m)
    }
    Ok(v)
}
fn due(
    x: &mut Cx,
    days: Option<i64>,
    fr: Option<X>,
    to: Option<X>,
    mi: bool,
    all: bool,
    bd: bool,
    co: Option<X>,
    l: usize,
) -> R<V> {
    const B: &[Src] = &[Src::Courses, Src::Work, Src::Planner];
    x.ensure(B)?;
    let (n, z) = (now(), x.tz());
    let c = rcid(x, &co)?;
    let s = &x.s;
    let mut v = V::new("due");
    fm(&mut v, x, B);
    let ic = |w: &W| c.as_deref().is_none_or(|i| w.c == i);
    let mut it: Vec<&W> = if mi {
        s.w.iter()
            .filter(|w| ic(w) && missing(w, n) && (all || !bt(s, w)))
            .collect()
    } else {
        let a = match &fr {
            Some(d) => sod(pday(d, &z)?, &z),
            None => n,
        };
        let b = match (&to, days) {
            (Some(d), _) => sod(pday(d, &z)?.tomorrow().map_err(|_| us("bad --to"))?, &z),
            (None, d) => day_end(a, &z, d.unwrap_or(7).clamp(1, 366))?,
        };
        s.w.iter()
            .filter(|w| {
                ic(w)
                    && (dts(w).is_some_and(|d| d >= a && d < b) || all && w.due.is_none())
                    && (all || pending(w, n))
            })
            .collect()
    };
    it.sort_by_key(|w| dts(w));
    if bd && !mi {
        let mut cu = X::new();
        let mut r = vec![];
        for w in it.iter().take(l) {
            let d = dts(w)
                .map(|d| d.to_zoned(z.clone()).strftime("%a %m/%d").to_string())
                .d();
            if d != cu {
                if !r.is_empty() {
                    v.table("due", cu.to_uppercase(), std::mem::take(&mut r), 0)
                }
                cu = d
            }
            r.push(wrow(s, w, n, &z))
        }
        if !r.is_empty() {
            v.table("due", cu.to_uppercase(), r, it.len().saturating_sub(l))
        }
        if it.is_empty() || l == 0 {
            v.table("due", "DUE", vec![], it.len())
        }
    } else {
        v.table(
            "due",
            if mi { "MISSING" } else { "DUE" },
            it.iter().take(l).map(|w| wrow(s, w, n, &z)).collect(),
            it.len().saturating_sub(l),
        )
    }
    if let Some(w) = it.first() {
        v.next.push(f!("canvas show a{} --full", w.id))
    }
    Ok(v)
}
fn grades(x: &mut Cx, co: Option<X>) -> R<V> {
    const B: &[Src] = &[Src::Courses, Src::Work];
    x.ensure(B)?;
    let (n, z) = (now(), x.tz());
    let mut v = V::new("grades");
    fm(&mut v, x, B);
    let sc = |c: &Co| {
        if c.hide {
            "hidden by teacher".into()
        } else {
            c.score
                .map_or("no grade yet".into(), |s| f!("{}%", fnum(s)))
        }
    };
    let Some(r) = co else {
        v.table("courses","COURSES",x.s.cs.iter().map(|c|r![ref:f!("c{}",c.id),course:c.lab(),name:c.name.clone(),score:sc(c),grade:c.grade.clone(),teacher:c.tch.first().cloned()]).collect(),0);
        v.next.push("canvas grades <course>".into());
        return Ok(v);
    };
    let c = rc(x, &r)?.clone();
    let s = &x.s;
    v.fields("course",f!("{} · {}",c.lab(),c.name),r![score:sc(&c),grade:c.grade.clone(),weighting:if c.wt{"by assignment group"}else{"total points"},teacher:c.tch.join(", ")]);
    let ic: Vec<&W> = s.w.iter().filter(|w| w.c == c.id).collect();
    v.table("groups","GROUPS (graded so far, before drops)",c.gs.iter().map(|g|{let gd:Vec<&&W>=ic.iter().filter(|w|w.g.as_ref()==Some(&g.id)&&st(w,n)==St::Gr&&!w.omit).collect();let e:f64=gd.iter().filter_map(|w|w.s.as_ref().and_then(|s|s.sc)).sum();let p:f64=gd.iter().filter_map(|w|w.pts).sum();let mut ru=vec![];if g.dl>0{ru.push(f!("drops lowest {}",g.dl))}if g.dh>0{ru.push(f!("drops highest {}",g.dh))}r![group:g.name.clone(),weight:c.wt.then(||f!("{}%",fnum(g.w))),earned:f!("{}/{}",fnum(e),fnum(p)),percent:(p>0.).then(||f!("{}%",fnum(e/p*100.))),rules:(!ru.is_empty()).then(||ru.join(", "))]}).collect(),0);
    let mut gd: Vec<&&W> = ic.iter().filter(|w| st(w, n) == St::Gr).collect();
    gd.sort_by_key(|w| std::cmp::Reverse(w.s.as_ref().and_then(|s| s.gr.clone())));
    v.table(
        "graded",
        "GRADED",
        gd.iter().take(15).map(|w| wrow(s, w, n, &z)).collect(),
        gd.len().saturating_sub(15),
    );
    let mut up: Vec<&&W> = ic
        .iter()
        .filter(|w| st(w, n).un() && w.pts.is_some_and(|p| p > 0.))
        .collect();
    up.sort_by_key(|w| dts(w));
    v.table(
        "remaining",
        "TO DO",
        up.iter().take(10).map(|w| wrow(s, w, n, &z)).collect(),
        up.len().saturating_sub(10),
    );
    Ok(v)
}
fn changes(x: &mut Cx, cn: &str, peek: bool, co: Option<X>) -> R<V> {
    const B: &[Src] = &[Src::Courses, Src::Work, Src::Ann];
    x.ensure(B)?;
    let c = rcid(x, &co)?;
    let first = !x.s.cur.contains_key(cn);
    let (ch, un) = x.take(cn, 40, c.as_deref(), false);
    let z = x.tz();
    let mut v = V::new("changes");
    v.ack = x.delivery(cn, &ch, peek || c.is_some());
    fm(&mut v, x, B);
    v.table("changes","CHANGES (oldest first)",ch.iter().map(|c|r![ref:c.r.clone(),course:lab(&x.s,&c.c),what:c.w.clone(),seen:sw(Ts::from_second(c.at).unwrap_or(now()),&z)]).collect(),un);
    if un > 0 {
        v.next.push("canvas changes (again for more)".into())
    }
    if first && ch.is_empty() && !peek && c.is_none() {
        v.wn.push("Baseline saved; later calls report changes since now.".into())
    }
    v.cur = Some(f!("{cn}:{}", ch.last().map_or(x.s.seq, |i| i.seq)));
    Ok(v)
}
enum It {
    A(X, J, Option<J>),
    D(X, J),
    N(X, J),
    P(X, J),
    F(J),
    C(J),
    K(X),
}
fn cof(s: &Sn, r: &Rf) -> Option<X> {
    let i = &r.i;
    let w = |f: &dyn Fn(&W) -> bool| s.w.iter().find(|w| f(w)).map(|w| w.c.clone());
    match r.k {
        'a' => w(&|w| &w.id == i),
        'q' => w(&|w| w.qid.as_ref() == Some(i)),
        'd' => w(&|w| w.tid.as_ref() == Some(i)).or_else(|| {
            s.td.iter()
                .find(|t| t.r == f!("d{i}"))
                .and_then(|t| t.c.clone())
        }),
        'n' => s.an.iter().find(|a| &a.id == i).map(|a| a.c.clone()),
        'p' => Some(r.c.clone()),
        _ => None,
    }
}
fn fic(c: &Cl, s: &Sn, p: impl Fn(&str) -> X) -> R<(X, J)> {
    let j: Vec<Jb<Option<(X, J)>>> =
        s.cs.iter()
            .map(|k| {
                let (i, u) = (k.id.clone(), p(&k.id));
                Box::new(move || c.get(&u, &[]).ok().map(|v| (i, v))) as Jb<_>
            })
            .collect();
    par(c.conc(), j)
        .into_iter()
        .flatten()
        .next()
        .ok_or_else(|| nf("No current course has that item."))
}
fn asg(c: &Cl, co: &str, i: &str, full: bool) -> R<It> {
    let p = f!("/api/v1/courses/{co}/assignments/{i}");
    let detail = || c.memo.read(&p, || c.get(&p, &[]));
    let sp = f!("{p}/submissions/self");
    let feedback = || {
        c.memo.read(&sp, || {
            c.get(
                &sp,
                &qs([
                    ("include[]", "submission_comments"),
                    ("include[]", "rubric_assessment"),
                ]),
            )
        })
    };
    let (a, s) = if full {
        std::thread::scope(|t| {
            let h = t.spawn(feedback);
            (detail(), Some(h.join().unwrap()))
        })
    } else {
        (detail(), None)
    };
    let a = a?;
    if vs(&a, "id").as_deref() != Some(i) {
        return Err(e(K::Un, "Assignment ID mismatch"));
    }
    let s = match s {
        Some(Err(e)) if matches!(e.k, K::Ai | K::Ar) => return Err(e),
        Some(Ok(v)) if v.is_object() && vs(&v, "assignment_id").is_none_or(|id| id == i) => Some(v),
        _ => None,
    };
    Ok(It::A(co.into(), a, s))
}
fn fi(c: &Cl, s: &Sn, r: &Rf, full: bool) -> R<It> {
    let i = &r.i;
    let tp = |co: &str| f!("/api/v1/courses/{co}/discussion_topics/{i}");
    let qp = |co: &str| f!("/api/v1/courses/{co}/quizzes/{i}");
    let fc = |p: &dyn Fn(&str) -> X| -> R<(X, J)> {
        match cof(s, r) {
            Some(co) => {
                let v = c.get(&p(&co), &[])?;
                Ok((co, v))
            }
            None => fic(c, s, p),
        }
    };
    match r.k {
        'a' => asg(
            c,
            &cof(s, r).ok_or_else(|| nf(f!("a{i} isn't in a current course.")))?,
            i,
            full,
        ),
        'q' => {
            if let Some(w) = s.w.iter().find(|w| w.qid.as_ref() == Some(i)) {
                return asg(c, &w.c, &w.id, full);
            }
            let (co, v) = fc(&qp)?;
            Ok(It::D(
                co,
                json!({"id":v.get("id"),"title":v.get("title"),"message":v.get("description"),"due_at":v.get("due_at"),"quiz":true,"time_limit":v.get("time_limit"),"allowed_attempts":v.get("allowed_attempts"),"question_count":v.get("question_count")}),
            ))
        }
        'd' | 'n' => {
            if r.k == 'd'
                && let Some(w) = s.w.iter().find(|w| w.tid.as_ref() == Some(i))
            {
                return Ok(It::D(w.c.clone(), c.get(&tp(&w.c), &[])?));
            }
            let (co, v) = fc(&tp)?;
            Ok(if r.k == 'd' {
                It::D(co, v)
            } else {
                It::N(co, v)
            })
        }
        'p' => Ok(It::P(
            r.c.clone(),
            c.get(
                &f!(
                    "/api/v1/courses/{}/pages/{}",
                    r.c,
                    url::form_urlencoded::byte_serialize(i.as_bytes()).collect::<X>()
                ),
                &[],
            )?,
        )),
        'f' => Ok(It::F(c.get(&f!("/api/v1/files/{i}"), &[])?)),
        'v' => Ok(It::C(c.get(
            &f!("/api/v1/conversations/{i}"),
            &[("auto_mark_as_read", "false".into())],
        )?)),
        'c' => Ok(It::K(i.clone())),
        _ => {
            Err(e(K::Us, "Modules show with their course.")
                .fx("`canvas course <course> --modules`."))
        }
    }
}
fn gs(v: &J, k: &str) -> Option<X> {
    vg(v, k).and_then(|x| match x {
        J::String(t) if !t.is_empty() => Some(sc(t)),
        J::Number(n) => Some(n.to_string()),
        J::Bool(b) => Some(b.to_string()),
        _ => None,
    })
}
fn wh(v: &J, k: &str, z: &Tz) -> Ce {
    gs(v, k)
        .as_deref()
        .and_then(pt)
        .map_or(Ce::Z, |t| Ce::T(sw(t, z)))
}
fn bdy(v: &J, k: &str) -> (X, Vec<(X, X)>) {
    let (t, l) = h2t(vg(v, k).and_then(J::as_str).unwrap_or(""));
    (sc(&t), l)
}
fn lr(l: &[(X, X)]) -> Vec<Rw> {
    l.iter()
        .map(|(a, h)| {
            let r = Rf::u(h).map(|r| r.to_string());
            let u = if r.is_some() { None } else { Some(sc(h)) };
            r![ref:r,label:cut(a,60),url:u]
        })
        .collect()
}
fn ri(i: It, v: &mut V, s: &Sn, z: &Tz, full: bool) {
    match i {
        It::A(co, a, sb) => {
            let id = gs(&a, "id").d();
            let w = s.w.iter().find(|w| w.id == id);
            let k = s.cs.iter().find(|c| c.id == co);
            let pp = vf(&a, "points_possible");
            let ls = |k: &str| {
                Some(
                    va(&a, k)
                        .iter()
                        .filter_map(J::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                )
                .filter(|x| !x.is_empty())
            };
            let mut p: Rw = r![ref:f!("a{id}"),course:lab(s,&co),due:wh(&a,"due_at",z),available:wh(&a,"unlock_at",z),closes:wh(&a,"lock_at",z),points:pp,weight:w.zip(k).filter(|_|!s.light).and_then(|(w,k)|wt(w,k,&s.w)).filter(|x|*x>0.).map(|x|f!("{x:.1}% of course grade")),state:sb.as_ref().and_then(|s|vs(s,"workflow_state")),submit_as:ls("submission_types"),file_types:ls("allowed_extensions")];
            if full && sb.is_none() {
                v.gaps.push(f!("a{id}: feedback and attempts unavailable"))
            }
            let used = sb
                .as_ref()
                .and_then(|s| s.get("attempt"))
                .and_then(J::as_u64);
            if let Some(used) = used
                && let Some(al) = vg(&a, "allowed_attempts")
                    .and_then(J::as_i64)
                    .filter(|n| *n > 0)
            {
                p.push(("attempts", f!("{used} of {al} used").into()))
            }
            if let Some(sb) = &sb {
                if !vb(sb, "gradeHidden")
                    && vs(sb, "posted_at").is_some()
                    && let Some(x) = vf(sb, "score")
                {
                    p.push((
                        "score",
                        f!("{}{}", fnum(x), pp.map(|p| f!("/{}", fnum(p))).d()).into(),
                    ))
                }
                p.push(("submitted", wh(sb, "submitted_at", z)));
                if vb(sb, "late") {
                    p.push(("late", "yes".into()))
                }
            }
            if vb(&a, "locked_for_user") {
                p.push((
                    "locked",
                    vs(&a, "lock_explanation").map(|t| h2t(&t).0).into(),
                ))
            }
            v.fields("item", f!("ASSIGNMENT · {}", gs(&a, "name").d()), p);
            let (t, l) = bdy(&a, "description");
            v.text(
                "instructions",
                "INSTRUCTIONS",
                if full { t } else { cut(&t, 1200) },
                true,
            );
            if full {
                if let Some(rb) = vg(&a, "rubric").and_then(J::as_array) {
                    let asd = sb
                        .as_ref()
                        .and_then(|s| vg(s, "rubric_assessment"))
                        .cloned()
                        .unwrap_or(J::Null);
                    v.table("rubric","RUBRIC",rb.iter().map(|c|{let ci=gs(c,"id").d();r![criterion:gs(c,"description"),points:vf(c,"points"),earned:asd.get(&ci).and_then(|x|vf(x,"points")),details:gs(c,"long_description").map(|d|cut(&h2t(&d).0,200))]}).collect(),0)
                }
                if let Some(cm) = sb
                    .as_ref()
                    .map(|s| va(s, "submission_comments"))
                    .filter(|c| !c.is_empty())
                {
                    v.table("feedback","FEEDBACK",cm.iter().map(|c|r![from:gs(c,"author_name"),when:wh(c,"created_at",z),comment:gs(c,"comment").map(|t|cut(&t,600))]).collect(),0)
                }
                if !l.is_empty() {
                    v.table("links", "LINKED", lr(&l), 0)
                }
            } else {
                v.next.push(f!("canvas show a{id} --full"))
            }
        }
        It::D(co, a) => {
            let id = gs(&a, "id").d();
            let q = a.get("quiz").is_some();
            v.fields("item",f!("{} · {}",if q{"QUIZ"}else{"DISCUSSION"},gs(&a,"title").d()),r![ref:f!("{}{id}",if q{"q"}else{"d"}),course:lab(s,&co),posted:wh(&a,"posted_at",z),due:a.get("assignment").map_or_else(||wh(&a,"due_at",z),|x|wh(x,"due_at",z)),replies:vf(&a,"discussion_subentry_count"),unread:vf(&a,"unread_count"),time_limit:gs(&a,"time_limit").map(|t|f!("{t} min")),questions:gs(&a,"question_count"),attempts:gs(&a,"allowed_attempts")]);
            let (t, l) = bdy(&a, "message");
            v.text("body", "PROMPT", if full { t } else { cut(&t, 1200) }, true);
            if full && !l.is_empty() {
                v.table("links", "LINKED", lr(&l), 0)
            }
        }
        It::N(co, a) => {
            v.fields("item",f!("ANNOUNCEMENT · {}",gs(&a,"title").d()),r![ref:f!("n{}",gs(&a,"id").d()),course:lab(s,&co),posted:wh(&a,"posted_at",z),from:gs(&a,"author.display_name")]);
            let (t, l) = bdy(&a, "message");
            v.text("body", "MESSAGE", t, true);
            if full && !l.is_empty() {
                v.table("links", "LINKED", lr(&l), 0)
            }
        }
        It::P(co, a) => {
            v.fields("item",f!("PAGE · {}",gs(&a,"title").d()),r![ref:f!("p{co}:{}",gs(&a,"url").d()),course:lab(s,&co),updated:wh(&a,"updated_at",z)]);
            let (t, l) = bdy(&a, "body");
            v.text(
                "body",
                "CONTENT",
                if full { t } else { cut(&t, 2000) },
                true,
            );
            if !l.is_empty() {
                v.table("links", "LINKED", lr(&l), 0)
            }
        }
        It::F(a) => {
            let sz = vf(&a, "size").map(|b| {
                if b >= 1048576. {
                    f!("{:.1} MB", b / 1048576.)
                } else {
                    f!("{} KB", (b / 1024.).ceil())
                }
            });
            v.fields("item",f!("FILE · {}",gs(&a,"display_name").d()),r![ref:f!("f{}",gs(&a,"id").d()),type:gs(&a,"content-type"),size:sz,updated:wh(&a,"updated_at",z),locked:vb(&a,"locked_for_user").then(||"yes".to_string())])
        }
        It::C(a) => {
            let ps = va(&a, "participants");
            v.fields("item",f!("THREAD · {}",gs(&a,"subject").d()),r![ref:f!("v{}",gs(&a,"id").d()),with:ps.iter().filter_map(|x|gs(x,"name")).collect::<Vec<_>>().join(", ")]);
            let nm: std::collections::BTreeMap<X, X> = ps
                .iter()
                .filter_map(|x| Some((vs(x, "id")?, gs(x, "name")?)))
                .collect();
            v.table("messages","MESSAGES (newest first)",va(&a,"messages").iter().take(20).map(|m|r![from:vs(m,"author_id").and_then(|i|nm.get(&i).cloned()),when:wh(m,"created_at",z),message:gs(m,"body").map(|b|cut(&b,800))]).collect(),0)
        }
        It::K(i) => {
            v.fields("item", "COURSE", r![ref:f!("c{i}"),course:lab(s,&i)]);
            v.next.push(f!("canvas course c{i}"))
        }
    }
}
fn show(x: &mut Cx, refs: &[X], full: bool) -> R<V> {
    let p: Vec<Rf> = refs
        .iter()
        .map(|r| {
            checked_ref(x, r).ok_or_else(|| {
                us(f!(
                    "\"{r}\" isn't a ref (a123 d7 n8 q5 f9 p45:slug v3) or Canvas link."
                ))
            })
        })
        .collect::<R<_>>()?;
    if p.len() > 12 {
        Err(us("Max 12 items per show."))?
    }
    const B: &[Src] = &[Src::Courses, Src::Work, Src::Ann];
    x.ensure(B)?;
    let mut v = V::new("show");
    fm(&mut v, x, B);
    let s = x.s.clone();
    let z = x.tz();
    let c = x.cl()?;
    let j: Vec<Jb<R<It>>> = p
        .iter()
        .map(|r| {
            let (r, s) = (r.clone(), &s);
            Box::new(move || fi(c, s, &r, full)) as Jb<_>
        })
        .collect();
    let rs = par(c.conc(), j);
    let one = rs.len() == 1;
    for (r, y) in p.iter().zip(rs) {
        if !one {
            let mut item = V::new("show");
            match y {
                Ok(i) => ri(i, &mut item, &s, &z, full),
                Err(err) => {
                    item.gaps.push(err.k.n().into());
                    item.fields("error", r.to_string(), r![error:err.m]);
                }
            }
            let mut data = rjv(
                &item,
                &O {
                    f: F::Json,
                    fl: vec![],
                    b: usize::MAX,
                },
            );
            data["ref"] = json!(r.to_string());
            v.items.push(data);
            v.gaps.extend(item.gaps);
            v.bk.extend(item.bk);
            v.next.extend(item.next);
            continue;
        }
        match y {
            Ok(i) => ri(i, &mut v, &s, &z, full),
            Err(y) if one => return Err(y),
            Err(y) => v.fields("error", r.to_string(), r![error:f!("{} ({})",y.m,y.k.n())]),
        }
    }
    Ok(v)
}
fn get(x: &mut Cx, refs: &[X], to: &Path) -> R<V> {
    let ids: Vec<X> = refs
        .iter()
        .map(|r| match checked_ref(x, r) {
            Some(f) if f.k == 'f' => Ok(f.i),
            _ => Err(us(f!("\"{r}\" isn't a file ref (f123) or file link."))),
        })
        .collect::<R<_>>()?;
    if ids.len() > 20 {
        Err(us("Max 20 files per get."))?
    }
    if to.components().any(|c| {
        matches!(c, std::path::Component::ParentDir)
            || matches!(c,std::path::Component::Normal(s) if s.to_string_lossy().starts_with('.'))
    }) {
        return Err(e(K::Pd, "Invalid download directory"));
    }
    let absolute = std::path::absolute(to)?;
    let ancestor = absolute
        .ancestors()
        .find(|p| p.exists())
        .ok_or_else(|| us("Bad destination"))?;
    let t = fs::canonicalize(ancestor)?;
    let ok = [std::env::current_dir().ok(), Some(std::env::temp_dir())]
        .into_iter()
        .flatten()
        .filter_map(|d| std::fs::canonicalize(d).ok())
        .any(|r| t.starts_with(&r));
    let hid = t.components().any(
        |c| matches!(c,std::path::Component::Normal(n)if n.to_string_lossy().starts_with('.')),
    );
    if !ok || hid {
        Err(e(
            K::Pd,
            f!(
                "{} is outside the current folder; downloads stay in it.",
                to.display()
            ),
        )
        .fx("Use a folder inside the current directory, e.g. --to ./canvas-files"))?
    }
    fs::create_dir_all(&absolute)?;
    let resolved = fs::canonicalize(&absolute)?;
    if !resolved.starts_with(&t) {
        return Err(e(K::Pd, "Directory changed"));
    }
    let t = resolved;
    let c = x.cl()?;
    let mut r = vec![];
    for i in ids {
        let m = c.get(&f!("/api/v1/files/{i}"), &[])?;
        if vb(&m, "locked_for_user") {
            r.push(r![ref:f!("f{i}"),status:"locked in Canvas",path:Ce::Z]);
            continue;
        }
        let nm: String = vs(&m, "display_name")
            .or(vs(&m, "filename"))
            .unwrap_or("download".into())
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || " ._-()".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let nm: String = nm
            .trim()
            .trim_start_matches('.')
            .chars()
            .take(120)
            .collect();
        let nm = if nm.is_empty() { "download".into() } else { nm };
        let mut d = t.join(&nm);
        if d.exists() {
            let p = Path::new(&nm);
            let (sm, ex) = (
                p.file_stem().and_then(|s| s.to_str()).unwrap_or("download"),
                p.extension()
                    .and_then(|s| s.to_str())
                    .map(|e| f!(".{e}"))
                    .d(),
            );
            if let Some(q) = (2..1000)
                .map(|k| t.join(f!("{sm} ({k}){ex}")))
                .find(|p| !p.exists())
            {
                d = q
            }
        }
        let src = match vs(&m, "url").and_then(|u| url::Url::parse(&u).ok()) {
            Some(u) => u,
            None => c.url(&f!("/api/v1/files/{i}/download"), &[])?,
        };
        let b = c.dl(&src, &d)?;
        r.push(r![ref:f!("f{i}"),status:f!("{} KB",b.div_ceil(1024)),path:d.display().to_string()])
    }
    let mut v = V::new("get");
    v.when = hw(&x.tz());
    v.table("files", "DOWNLOADED", r, 0);
    v.next.push("Read the files with your own tools.".into());
    Ok(v)
}
fn tk(q: &str) -> Vec<X> {
    q.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(Into::into)
        .collect()
}
fn scr(t: &[X], x: &str) -> Option<usize> {
    let w = tk(x);
    t.iter()
        .map(|t| {
            w.iter()
                .map(|w| {
                    if w == t {
                        4
                    } else if w.starts_with(&**t) {
                        3
                    } else if w.contains(&**t) {
                        2
                    } else if t.len() >= 4 && ds(w, t) <= 1 {
                        1
                    } else {
                        0
                    }
                })
                .max()
                .filter(|s| *s > 0)
        })
        .sum()
}
fn ds(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 {
        return 2;
    }
    let i = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if i == a.len().min(b.len()) {
        return a.len().abs_diff(b.len());
    }
    let ok = match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Less => a[i..] == b[i + 1..],
        std::cmp::Ordering::Greater => a[i + 1..] == b[i..],
        _ => {
            a[i + 1..] == b[i + 1..]
                || (i + 1 < a.len()
                    && a[i] == b[i + 1]
                    && a[i + 1] == b[i]
                    && a[i + 2..] == b[i + 2..])
        }
    };
    if ok { 1 } else { 2 }
}
fn find(x: &mut Cx, q: &str, kinds: Vec<X>, co: Option<X>, l: usize) -> R<V> {
    let tm = tk(q);
    if tm.is_empty() {
        Err(us("Give words to search for."))?
    }
    const B: &[Src] = &[Src::Courses, Src::Work, Src::Ann, Src::Planner];
    x.ensure(B)?;
    let c = rcid(x, &co)?;
    let wa =
        |k: &str| kinds.is_empty() || kinds.iter().any(|x| x == k || x.trim_end_matches('s') == k);
    let ic = |i: &str| c.as_deref().is_none_or(|c| c == i);
    let (n, z) = (now(), x.tz());
    let s = x.s.clone();
    let mut h: Vec<(usize, Rw)> = vec![];
    for w in s.w.iter().filter(|w| ic(&w.c)) {
        let k = ["assignment", "quiz", "discussion"][w.k as usize % 3];
        if !wa(k) && !wa("assignment") {
            continue;
        }
        if let Some(sc) = scr(&tm, &w.t) {
            h.push((sc+1,r![ref:f!("a{}",w.id),kind:k,course:lab(&s,&w.c),title:w.t.clone(),when:w.due.as_deref().and_then(pt).map(|d|f!("due {}",sd(d,&z))),state:st(w,n).l()]))
        }
    }
    if wa("announcement") {
        for a in s.an.iter().filter(|a| ic(&a.c)) {
            if let Some(sc) = scr(&tm, &a.t).or(scr(&tm, &a.x).map(|s| s / 2)) {
                h.push((sc,r![ref:f!("n{}",a.id),kind:"announcement",course:lab(&s,&a.c),title:a.t.clone(),when:a.at.as_deref().and_then(pt).map(|p|sd(p,&z))]))
            }
        }
    }
    for t in
        s.td.iter()
            .filter(|t| t.c.as_deref().is_none_or(ic) && (wa(&t.k) || kinds.is_empty()))
    {
        if let Some(sc) = scr(&tm, &t.t) {
            h.push((sc,r![ref:t.r.clone(),kind:t.k.clone(),course:t.c.as_deref().map(|c|lab(&s,c)),title:t.t.clone()]))
        }
    }
    if wa("course") {
        for k in s.cs.iter().filter(|k| ic(&k.id)) {
            if let Some(sc) = scr(&tm, &f!("{} {} {}", k.code, k.name, k.nick.clone().d())) {
                h.push((
                    sc,
                    r![ref:f!("c{}",k.id),kind:"course",course:k.lab(),title:k.name.clone()],
                ))
            }
        }
    }
    let mut v = V::new("find");
    fm(&mut v, x, B);
    let rk: Vec<&'static str> = ["file", "page"].into_iter().filter(|k| wa(k)).collect();
    if !rk.is_empty() && x.fr == Fr::Off {
        v.gaps
            .push("Offline: file and page search unavailable".into());
    } else if !rk.is_empty() && q.trim().len() >= 2 {
        let cl = x.cl()?;
        let qq = q.trim().to_string();
        let mut j: Vec<Jb<(X, X, &str, R<(Vec<J>, bool)>)>> = vec![];
        for k in s.cs.iter().filter(|k| ic(&k.id)) {
            for t in &rk {
                let (i, lb, qq, t) = (k.id.clone(), k.lab().to_string(), qq.clone(), *t);
                j.push(Box::new(move || {
                    let key = f!("search/{i}/{t}/{qq}");
                    let r = cl
                        .memo
                        .read(&key, || {
                            let (mut rows, more) = cl.all(
                                &f!("/api/v1/courses/{i}/{t}s"),
                                &[("search_term", qq), ("per_page", "20".into())],
                                20,
                            )?;
                            for row in &mut rows {
                                if let Some(o) = row.as_object_mut() {
                                    o.retain(|k, _| {
                                        matches!(
                                            k.as_str(),
                                            "id" | "display_name" | "title" | "url" | "updated_at"
                                        )
                                    })
                                }
                            }
                            Ok(json!([rows, more]))
                        })
                        .and_then(|j| Ok(serde_json::from_value(j)?));
                    (i, lb, t, r)
                }))
            }
        }
        let mut na = 0;
        for (i, lb, t, r) in par(cl.conc(), j) {
            match r {
                Ok((it, more)) => {
                    if more {
                        v.gaps.push(f!("{lb}: {t} results limited"))
                    }
                    for m in it {
                        let ti = vs(&m, "display_name").or(vs(&m, "title")).d();
                        let rf = if t == "file" {
                            f!("f{}", vs(&m, "id").d())
                        } else {
                            Rf {
                                k: 'p',
                                i: vs(&m, "url").d(),
                                c: i.clone(),
                            }
                            .to_string()
                        };
                        h.push((scr(&tm,&ti).unwrap_or(1)+1,r![ref:rf,kind:t,course:lb.clone(),title:ti,when:vs(&m,"updated_at").as_deref().and_then(pt).map(|d|f!("updated {}",sd(d,&z)))]))
                    }
                }
                Err(err) if matches!(err.k, K::Ai | K::Ar) => return Err(err),
                Err(_) => na += 1,
            }
        }
        if na > 0 {
            v.gaps.push(f!("{na} course file/page lists unavailable (hidden/locked); results may be incomplete."))
        }
    }
    h.sort_by_key(|x| std::cmp::Reverse(x.0));
    let m = h.len().saturating_sub(l);
    v.table(
        "results",
        f!("RESULTS \"{}\"", q.trim()),
        h.into_iter().take(l).map(|x| x.1).collect(),
        m,
    );
    Ok(v)
}
fn crv(x: &mut Cx, r: &str, mo: bool, sy: bool) -> R<V> {
    const B: &[Src] = &[Src::Courses, Src::Work];
    x.ensure(B)?;
    let k = rc(x, r)?.clone();
    let (n, z) = (now(), x.tz());
    let mut v = V::new("course");
    fm(&mut v, x, B);
    v.fields("course",f!("{} · {}",k.lab(),k.name),r![ref:f!("c{}",k.id),code:k.code.clone(),term:k.term.clone(),teachers:k.tch.join(", "),score:if k.hide{Some("hidden by teacher".into())}else{k.score.map(|s|f!("{}%{}",fnum(s),k.grade.as_deref().map(|g|f!(" {g}")).d()))}]);
    let s = &x.s;
    let mut u: Vec<&W> =
        s.w.iter()
            .filter(|w| w.c == k.id && st(w, n).un())
            .collect();
    u.sort_by_key(|w| dts(w));
    v.table(
        "todo",
        "TO DO",
        u.iter().take(8).map(|w| wrow(s, w, n, &z)).collect(),
        u.len().saturating_sub(8),
    );
    let id = k.id.clone();
    if sy || mo {
        let c = x.cl()?;
        if sy {
            let r = c.get(
                &f!("/api/v1/courses/{id}"),
                &[("include[]", "syllabus_body".into())],
            )?;
            let t = vs(&r, "syllabus_body").map(|h| sc(&h2t(&h).0)).d();
            v.text(
                "syllabus",
                "SYLLABUS",
                if t.is_empty() {
                    "No syllabus text (maybe a file: `canvas find syllabus --kind file`).".into()
                } else {
                    t
                },
                true,
            )
        }
        if mo {
            let (it, cp) = c.all(
                &f!("/api/v1/courses/{id}/modules"),
                &[("include[]", "items".into()), ("per_page", "50".into())],
                200,
            )?;
            let mut r: Vec<Rw> = vec![];
            let mut expanded = 0;
            for m in &it {
                r.push(r![ref:f!("m{}",vs(m,"id").d()),type:"MODULE",title:vs(m,"name"),status:vs(m,"state")]);
                let extra;
                let items = if let Some(a) = m.get("items").and_then(J::as_array) {
                    a.as_slice()
                } else if let Some(mid) = vs(m, "id").filter(|v| isid(v))
                    && expanded < 8
                {
                    expanded += 1;
                    match c.all(
                        &f!("/api/v1/courses/{id}/modules/{mid}/items"),
                        &qs([("per_page", "100")]),
                        500,
                    ) {
                        Ok((rows, _)) => {
                            extra = rows;
                            extra.as_slice()
                        }
                        Err(_) => {
                            v.gaps.push(f!("Module m{mid} unavailable"));
                            continue;
                        }
                    }
                } else {
                    v.gaps
                        .push("Missing module items. Expansion limit reached.".into());
                    continue;
                };
                for i in items {
                    let k = vs(i, "type").d();
                    let rf = vs(i, "html_url")
                        .and_then(|u| Rf::u(&u))
                        .map(|r| r.to_string())
                        .or_else(|| (k == "File").then(|| f!("f{}", vs(i, "content_id").d())));
                    let st = vg(i, "completion_requirement").map(|r| {
                        if vb(r, "completed") {
                            "done".to_string()
                        } else {
                            f!("to do: {}", vs(r, "type").d().replace('_', " "))
                        }
                    });
                    r.push(r![ref:rf,type:k.to_lowercase(),title:f!("  {}",cut(&vs(i,"title").d(),70)),status:st])
                }
            }
            v.table("modules", "MODULES", r, usize::from(cp))
        }
    } else {
        v.next.push(f!("canvas course c{id} --modules"));
        v.next.push(f!("canvas course c{id} --syllabus"))
    }
    Ok(v)
}
fn sync(x: &mut Cx, i: Option<X>) -> R<V> {
    if x.fr == Fr::Off {
        Err(us("`canvas sync` needs Canvas; drop --offline."))?
    }
    x.fr = match i {
        Some(a) => Fr::Max(pd(&a).ok_or_else(|| us("--if-stale takes e.g. 15m"))?),
        None => Fr::Force,
    };
    const A: &[Src] = &[
        Src::User,
        Src::Courses,
        Src::Work,
        Src::Ann,
        Src::Planner,
        Src::Inbox,
    ];
    x.ensure(A)?;
    let mut v = V::new("sync");
    fm(&mut v, x, A);
    let s = &x.s;
    let c = s.cur.get("default").copied().unwrap_or(0);
    let n = |k: usize| k as f64;
    v.fields("snapshot","SAVED",r![courses:n(s.cs.len()),work:n(s.w.len()),announcements:n(s.an.len()),todos:n(s.td.len()),changes_pending:n(s.ch.iter().filter(|x|x.seq>c).count())]);
    Ok(v)
}
