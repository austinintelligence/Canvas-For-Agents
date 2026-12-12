#[derive(Clone, Debug, Default, De, Se, PartialEq)]
#[serde(default)]
struct Pl {
    c: Option<X>,
    t: Option<X>,
    x: Option<X>,
    url: Option<X>,
    f: Option<Fs>,
    to: Vec<(X, X)>,
    sub: Option<X>,
    date: Option<X>,
    title: Option<X>,
}
#[derive(Clone, Debug, Default, De, Se, PartialEq)]
#[serde(default)]
struct Bf {
    dg: String,
    lb: String,
    dt: Vec<(X, X)>,
    att: u32,
    ov: Option<X>,
    cm: u32,
}
fn dg(v: &[Option<&J>]) -> X {
    sh(serde_json::to_string(v).d().as_bytes())[..16].into()
}
fn ct2(p: &Pl) -> (&str, &str) {
    (p.c.as_deref().unwrap_or(""), p.t.as_deref().unwrap_or(""))
}
fn pf(c: &Cl, op: &str, p: &Pl) -> R<Bf> {
    let (co, t) = ct2(p);
    let ap = f!("/api/v1/courses/{co}/assignments/{t}");
    let nm = |v: &J, k: &str| vs(v, k).d();
    let ef = |s: &str| vec![("effect".to_string(), s.to_string())];
    Ok(match op {
        "submit" => {
            let a = c.get(
                &ap,
                &qs([("include[]", "submission"), ("include[]", "can_submit")]),
            )?;
            gate(&a, p)?;
            let att = vu(&a, "submission.attempt");
            let mut dt = vec![(
                "attempt".into(),
                match vg(&a, "allowed_attempts")
                    .and_then(J::as_i64)
                    .filter(|n| *n > 0)
                {
                    Some(n) => f!("{} of {n}", att + 1),
                    None => f!("{}", att + 1),
                },
            )];
            if let Some(d) = vs(&a, "due_at") {
                dt.push(("due".into(), d))
            }
            dt.push((
                "effect".into(),
                "instructor sees it; can't be withdrawn".into(),
            ));
            Bf {
                dg: dg(&[
                    vg(&a, "updated_at"),
                    vg(&a, "lock_at"),
                    vg(&a, "due_at"),
                    vg(&a, "submission.attempt"),
                    vg(&a, "submission.workflow_state"),
                ]),
                lb: nm(&a, "name"),
                dt,
                att,
                ..Default::default()
            }
        }
        "comment" => {
            let a = c.get(&ap, &[])?;
            let s = c.get(
                &f!("{ap}/submissions/self"),
                &qs([("include[]", "submission_comments")]),
            )?;
            Bf {
                dg: dg(&[
                    vg(&a, "id"),
                    vg(&a, "updated_at"),
                    vg(&s, "attempt"),
                    vg(&s, "submission_comments"),
                ]),
                lb: nm(&a, "name"),
                dt: ef("submission comment the instructor sees"),
                att: vu(&s, "attempt"),
                cm: va(&s, "submission_comments").len() as u32,
                ..Default::default()
            }
        }
        "reply" => {
            let v = c.get(&f!("/api/v1/courses/{co}/discussion_topics/{t}"), &[])?;
            if vb(&v, "locked_for_user") || vb(&v, "locked") {
                Err(e(K::Pd, "Discussion is locked for replies."))?
            }
            Bf {
                dg: dg(&[
                    vg(&v, "id"),
                    vg(&v, "locked"),
                    vg(&v, "title"),
                    vg(&v, "updated_at"),
                ]),
                lb: nm(&v, "title"),
                dt: ef(if vb(&v, "is_announcement") {
                    "reply to an announcement"
                } else {
                    "post visible to the class"
                }),
                ..Default::default()
            }
        }
        "message" => Bf {
            lb: p.sub.clone().d(),
            dt: vec![
                (
                    "to".into(),
                    p.to.iter()
                        .map(|x| x.1.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                ),
                ("effect".into(), "Canvas inbox message".into()),
            ],
            ..Default::default()
        },
        "done" | "undone" => {
            let a = c.get(&ap, &[])?;
            let ov = c
                .all(
                    "/api/v1/planner/overrides",
                    &qs([("per_page", "100")]),
                    2000,
                )?
                .0
                .iter()
                .find(|o| {
                    vs(o, "plannable_type").as_deref() == Some("assignment")
                        && vs(o, "plannable_id").as_deref() == Some(t)
                })
                .and_then(|o| vs(o, "id"));
            Bf {
                lb: nm(&a, "name"),
                dt: ef(if op == "done" {
                    "marks it done in your planner (private)"
                } else {
                    "marks it not done in your planner"
                }),
                ov,
                ..Default::default()
            }
        }
        _ => Bf {
            lb: p.title.clone().d(),
            dt: vec![
                ("date".into(), p.date.clone().d()),
                ("effect".into(), "private planner note".into()),
            ],
            ..Default::default()
        },
    })
}
fn gate(a: &J, p: &Pl) -> R<()> {
    let no = |m: String| Err(e(K::Pd, m));
    let ts = |k: &str| vs(a, k).as_deref().and_then(pt);
    if vb(a, "locked_for_user") {
        return no("Canvas has this assignment locked for you.".into());
    }
    if ts("unlock_at").is_some_and(|t| t > now()) {
        return no("Not open for submissions yet.".into());
    }
    if ts("lock_at").is_some_and(|t| t <= now()) {
        return no("Closed for submissions.".into());
    }
    if vg(a, "can_submit").and_then(J::as_bool) == Some(false) {
        return no("Canvas says you can't submit this right now.".into());
    }
    if let Some(n) = vg(a, "allowed_attempts")
        .and_then(J::as_i64)
        .filter(|n| *n > 0)
        && vu(a, "submission.attempt") as i64 >= n
    {
        return no(f!("All {n} attempts used."));
    }
    let ty: Vec<&str> = va(a, "submission_types")
        .iter()
        .filter_map(J::as_str)
        .collect();
    let w = if p.f.is_some() {
        "online_upload"
    } else if p.url.is_some() {
        "online_url"
    } else {
        "online_text_entry"
    };
    if !ty.contains(&w) {
        return no(f!("Doesn't accept {w} (accepts: {}).", ty.join(", ")));
    }
    if let Some(f) = &p.f {
        let al: Vec<&str> = va(a, "allowed_extensions")
            .iter()
            .filter_map(J::as_str)
            .collect();
        let x = f.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if !al.is_empty()
            && !al
                .iter()
                .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&x))
        {
            return no(f!("Accepted file types: {}.", al.join(", ")));
        }
    }
    Ok(())
}
fn t2h(t: &str) -> X {
    t.split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .map(|p| {
            f!(
                "<p>{}</p>",
                p.trim()
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('\n', "<br>")
            )
        })
        .collect()
}
fn apy(c: &Cl, op: &str, p: &Pl, b: &Bf, fb: Option<Vec<u8>>) -> R<J> {
    let (co, t) = ct2(p);
    let ap = f!("/api/v1/courses/{co}/assignments/{t}");
    let x = p.x.as_deref().unwrap_or("");
    match op {
        "submit" => {
            let s = if let (Some(f), Some(b)) = (&p.f, fb) {
                json!({"submission_type":"online_upload","file_ids":[upl(c,&ap,f,b)?]})
            } else if let Some(u) = &p.url {
                json!({"submission_type":"online_url","url":u})
            } else {
                json!({"submission_type":"online_text_entry","body":t2h(x)})
            };
            c.wr("POST", &f!("{ap}/submissions"), &json!({"submission":s}))
        }
        "comment" => c.wr(
            "PUT",
            &f!("{ap}/submissions/self"),
            &json!({"comment":{"text_comment":p.x,"attempt":b.att.max(1)}}),
        ),
        "reply" => c.wr(
            "POST",
            &f!("/api/v1/courses/{co}/discussion_topics/{t}/entries"),
            &json!({"message":t2h(x)}),
        ),
        "message" => {
            let ids: Vec<&str> = p.to.iter().map(|r| r.0.as_str()).collect();
            let mut v = json!({"recipients":ids,"subject":p.sub,"body":p.x,"force_new":true,"group_conversation":ids.len()>1});
            if let Some(c) = &p.c {
                v["context_code"] = json!(f!("course_{c}"))
            }
            c.wr("POST", "/api/v1/conversations", &v)
        }
        "done" | "undone" => {
            let m = op == "done";
            match &b.ov {
                Some(i) => c.wr(
                    "PUT",
                    &f!("/api/v1/planner/overrides/{i}"),
                    &json!({"marked_complete":m}),
                ),
                None => c.wr(
                    "POST",
                    "/api/v1/planner/overrides",
                    &json!({"plannable_type":"assignment","plannable_id":t,"marked_complete":m}),
                ),
            }
        }
        _ => {
            let mut v = json!({"title":p.title,"details":p.x,"todo_date":p.date});
            if let Some(c) = &p.c {
                v["course_id"] = json!(c)
            }
            c.wr("POST", "/api/v1/planner_notes", &v)
        }
    }
}
fn upl(c: &Cl, ap: &str, f: &Fs, b: Vec<u8>) -> R<X> {
    let r = c.wr(
        "POST",
        &f!("{ap}/submissions/self/files"),
        &json!({"name":f.name,"size":f.bytes,"content_type":f.ct,"on_duplicate":"rename"}),
    )?;
    let u = url::Url::parse(
        &vs(&r, "upload_url").ok_or_else(|| e(K::Un, "Canvas gave no upload address."))?,
    )
    .map_err(|_| e(K::Un, "Invalid upload address."))?;
    let bd = f!("canvas-{}", rh(12));
    let mut x = vec![];
    for (k, v) in vg(&r, "upload_params")
        .and_then(J::as_object)
        .into_iter()
        .flatten()
    {
        x.extend(
            f!(
                "--{bd}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{}\r\n",
                v.as_str().map_or(v.to_string(), Into::into)
            )
            .as_bytes(),
        )
    }
    x.extend(f!("--{bd}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",f.name.replace(['"','\r','\n'],"_"),f.ct).as_bytes());
    x.extend(b);
    x.extend(f!("\r\n--{bd}--\r\n").as_bytes());
    let (s, l, y) = c.up(&u, &f!("multipart/form-data; boundary={bd}"), x)?;
    let v = match (s, l) {
        (300..=399 | 201, Some(l)) => {
            let k = u
                .join(&l)
                .map_err(|_| e(K::Un, "Invalid upload confirmation."))?;
            if !c.so(&k) {
                Err(e(K::Un, "Upload confirmation outside Canvas."))?
            }
            c.gu(&k)?
        }
        (200..=299, _) => serde_json::from_slice(&y).unwrap_or(J::Null),
        (s, _) => Err(e(K::Us, f!("Storage refused the upload (HTTP {s}).")))?,
    };
    vs(&v, "id")
        .filter(|i| !i.is_empty())
        .ok_or_else(|| e(K::Un, "Canvas stored the file but didn't confirm it."))
}
fn ck(c: &Cl, op: &str, p: &Pl, b: &Bf, r: &J) -> R<X> {
    let (co, t) = ct2(p);
    let sp = f!("/api/v1/courses/{co}/assignments/{t}/submissions/self");
    let no = |w: &str| {
        Err(uc(f!(
            "Canvas accepted it but readback didn't confirm ({w})."
        )))
    };
    let id = |v: &J| vs(v, "id").d();
    match op {
        "submit" => {
            let s = c.get(&sp, &[])?;
            let st = vs(&s, "workflow_state").d();
            let a = vu(&s, "attempt");
            if ["submitted", "pending_review", "graded"].contains(&&*st)
                && a == b.att + 1
                && !id(r).is_empty()
                && vu(r, "attempt") == a
                && vs(&s, "id").is_none_or(|sid| sid == id(r))
                && vs(&s, "assignment_id").is_none_or(|aid| aid == t)
            {
                Ok(f!("attempt {a} in Canvas ({st})"))
            } else {
                no("no new attempt")
            }
        }
        "comment" => {
            let s = c.get(&sp, &qs([("include[]", "submission_comments")]))?;
            let l = va(&s, "submission_comments");
            let x = p.x.as_deref().unwrap_or("").trim();
            if l.len() as u32 > b.cm
                && l.iter()
                    .any(|c| vs(c, "comment").is_some_and(|t| t.trim() == x))
            {
                Ok("comment visible".into())
            } else {
                no("comment not found")
            }
        }
        "reply" => {
            let i = id(r);
            let es = c.get(
                &f!("/api/v1/courses/{co}/discussion_topics/{t}/entries"),
                &qs([("per_page", "100")]),
            )?;
            if !i.is_empty() && es.as_array().is_some_and(|a| a.iter().any(|e| id(e) == i)) {
                Ok(f!("reply {i} posted"))
            } else {
                no("reply not listed")
            }
        }
        "message" => {
            let ids: Vec<X> = match r {
                J::Array(a) => a.iter().map(id).collect(),
                o => vec![id(o)],
            };
            let Some(i) = ids.first().filter(|i| !i.is_empty()) else {
                return no("no conversation returned");
            };
            let v = c.get(
                &f!("/api/v1/conversations/{i}"),
                &qs([("auto_mark_as_read", "false")]),
            )?;
            let x = p.x.as_deref().unwrap_or("");
            if va(&v, "messages").iter().any(|m| {
                vs(m, "body").is_some_and(|b| !x.trim().is_empty() && b.trim() == x.trim())
            }) {
                Ok(f!("sent (conversation v{i})"))
            } else {
                no("message not found")
            }
        }
        "done" | "undone" => {
            let i = vs(r, "id").or(b.ov.clone()).d();
            let w = op == "done";
            if vg(
                &c.get(&f!("/api/v1/planner/overrides/{i}"), &[])?,
                "marked_complete",
            )
            .and_then(J::as_bool)
                == Some(w)
            {
                Ok(f!("planner shows {}", if w { "done" } else { "not done" }))
            } else {
                no("planner unchanged")
            }
        }
        _ => {
            let i = id(r);
            if vs(&c.get(&f!("/api/v1/planner_notes/{i}"), &[])?, "title") == p.title {
                Ok(f!("planner note {i} saved"))
            } else {
                no("note not found")
            }
        }
    }
}
fn rej(x: &E) -> bool {
    matches!(
        x.k,
        K::Us | K::Nf | K::Pd | K::Ai | K::Ar | K::Rl | K::Nb | K::Wd
    )
}
#[derive(Clone, Debug, Default, De, Se)]
#[serde(default)]
struct Pa {
    v: u32,
    token: String,
    summary: String,
    op: String,
    profile: String,
    base_url: String,
    user_id: String,
    created: i64,
    expires: i64,
    nonce: String,
    p: Pl,
    b: Bf,
    state: String,
}
impl Pa {
    fn fp(&self) -> X {
        let mut c = self.clone();
        c.token.clear();
        c.state.clear();
        sh(serde_json::to_string(&c).d().as_bytes())
    }
}
fn rtx(t: T) -> R<Option<X>> {
    let s = match (t.text, t.text_file) {
        (Some(_), Some(_)) => return Err(us("Use --text or --text-file, not both.")),
        (Some(s), _) => Some(s),
        (_, Some(f)) if f.as_os_str() == "-" => {
            let mut s = X::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)?;
            Some(s)
        }
        (_, Some(f)) => {
            let p = sp(&f)?;
            Some(
                fs::read_to_string(&p)
                    .map_err(|_| us(f!("Can't read {} as text.", p.display())))?,
            )
        }
        _ => None,
    };
    let s = s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if s.as_ref().is_some_and(|s| s.len() > 65536) {
        Err(us("Text over 64 KB; attach as a file."))?
    }
    Ok(s)
}
fn sum(op: &str, tg: Option<&str>, p: &Pl) -> X {
    let w = |t: &Option<X>| t.as_deref().map_or(0, |t| t.split_whitespace().count());
    let d = match op {
        "submit" => match (&p.f, &p.url) {
            (Some(f), _) => f!("file {} {}KB", f.name, f.bytes.div_ceil(1024)),
            (_, Some(_)) => "link".into(),
            _ => f!("text {} words", w(&p.x)),
        },
        "comment" | "reply" => f!("{} words", w(&p.x)),
        "message" => f!(
            "to {} {} words",
            p.to.iter()
                .map(|x| x.1.split_whitespace().next().unwrap_or(""))
                .collect::<Vec<_>>()
                .join(","),
            w(&p.x)
        ),
        "note" => f!(
            "{} {}",
            p.date.as_deref().unwrap_or(""),
            p.title.as_deref().unwrap_or("")
        ),
        _ => X::new(),
    };
    f!("{op} {} {d}", tg.unwrap_or(""))
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " ._:,/-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect::<X>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(120)
        .collect()
}
fn pdir(x: &Cx) -> R<P> {
    let d = x.st.wd()?.join("plans");
    fs::create_dir_all(&d)?;
    rs(&d, 0o700);
    Ok(d)
}
fn fpl(x: &Cx, t: &str) -> R<(P, Pa)> {
    for d in x.st.ds() {
        let p = d.join("plans").join(f!("{t}.json"));
        if let Ok(b) = fs::read(&p) {
            return Ok((
                p,
                serde_json::from_slice(&b)
                    .map_err(|_| e(K::Pi, "Plan file damaged.").fx("Prepare again."))?,
            ));
        }
    }
    Err(
        e(K::Pi, "No plan with that token (expired or other profile).")
            .fx("Prepare again; get fresh approval."),
    )
}
fn svp(p: &Path, a: &Pa) -> R<()> {
    wo(p, &serde_json::to_vec_pretty(a)?)
}
fn tgt(x: &mut Cx, op: &str, r: Option<&str>) -> R<(Option<X>, Option<X>, Option<X>)> {
    let Some(r) = r else {
        return if matches!(op, "message" | "note") {
            Ok((None, None, None))
        } else {
            Err(us(f!("`canvas prepare {op}` needs a target ref.")))
        };
    };
    let f = checked_ref(x, r).ok_or_else(|| us(f!("\"{r}\" is not a ref.")))?;
    x.ensure(&[Src::Courses, Src::Work])?;
    let s = &x.s;
    let d = f.to_string();
    let i = f.i.clone();
    match (op, f.k) {
        ("submit" | "comment" | "done" | "undone", 'a') => {
            let w =
                s.w.iter()
                    .find(|w| w.id == i)
                    .ok_or_else(|| nf(f!("{d} isn't in a current course.")))?;
            Ok((Some(w.c.clone()), Some(i), Some(d)))
        }
        (_, 'q') if op != "reply" => Err(us(
            "Quizzes/tests are taken in Canvas; never submitted here.",
        )),
        ("reply", 'd' | 'n') => {
            let c =
                s.w.iter()
                    .find(|w| w.tid.as_ref() == Some(&i))
                    .map(|w| w.c.clone())
                    .or_else(|| s.an.iter().find(|a| a.id == i).map(|a| a.c.clone()))
                    .or_else(|| {
                        s.td.iter()
                            .find(|t| t.r == f!("d{i}"))
                            .and_then(|t| t.c.clone())
                    })
                    .ok_or_else(|| nf(f!("d{i}: unknown discussion; `canvas show d{i}` first.")))?;
            Ok((Some(c), Some(i), Some(d)))
        }
        ("reply", 'a') => {
            let w =
                s.w.iter()
                    .find(|w| w.id == i && w.tid.is_some())
                    .ok_or_else(|| us(f!("{d} isn't a graded discussion; reply needs a d-ref.")))?;
            Ok((
                Some(w.c.clone()),
                w.tid.clone(),
                w.tid.as_ref().map(|t| f!("d{t}")),
            ))
        }
        _ => Err(us(f!("`{op}` doesn't work on {d}."))),
    }
}
fn rcp(x: &mut Cx, to: &[X]) -> R<(Vec<(X, X)>, Option<X>)> {
    let mut o = vec![];
    let mut cc = None;
    for r in to {
        if let Some(c) = r.strip_prefix("teachers:") {
            x.ensure(&[Src::Courses])?;
            let c = rc(x, c)?.id.clone();
            for p in x
                .cl()?
                .all(
                    &f!("/api/v1/courses/{c}/users"),
                    &qs([("enrollment_type[]", "teacher"), ("per_page", "20")]),
                    20,
                )?
                .0
            {
                o.push((vs(&p, "id").d(), vs(&p, "name").unwrap_or("teacher".into())))
            }
            cc = Some(c)
        } else if !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()) {
            o.push((r.clone(), f!("user {r}")))
        } else {
            Err(us(f!("--to {r}: use teachers:<course> or a user id.")))?
        }
    }
    if o.is_empty() {
        Err(us("Message needs a recipient (--to teachers:BIO)."))?
    }
    if o.len() > 20 {
        Err(us("Max 20 recipients."))?
    }
    Ok((o, cc))
}
fn prepare(x: &mut Cx, o: Op) -> R<V> {
    use Op::*;
    let d = T::default;
    let (op, tg, t, url, file, to, sub, date, title, course) = match o {
        Submit {
            target,
            t,
            url,
            file,
        } => (
            "submit",
            Some(target),
            t,
            url,
            file,
            vec![],
            None,
            None,
            None,
            None,
        ),
        Comment { target, t } => (
            "comment",
            Some(target),
            t,
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
        ),
        Reply { target, t } => (
            "reply",
            Some(target),
            t,
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
        ),
        Message {
            to,
            subject,
            t,
            course,
        } => (
            "message",
            None,
            t,
            None,
            None,
            to,
            Some(subject),
            None,
            None,
            course,
        ),
        Done { target } => (
            "done",
            Some(target),
            d(),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
        ),
        Undone { target } => (
            "undone",
            Some(target),
            d(),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
        ),
        Note {
            date,
            title,
            t,
            course,
        } => (
            "note",
            None,
            t,
            None,
            None,
            vec![],
            None,
            Some(date),
            Some(title),
            course,
        ),
    };
    let tx = rtx(t)?;
    let (c, ti, disp) = tgt(x, op, tg.as_deref())?;
    let mut p = Pl {
        c,
        t: ti,
        x: tx,
        url,
        sub,
        date,
        title,
        ..Default::default()
    };
    let crs = |x: &mut Cx| {
        course
            .as_deref()
            .map(|c| rc(x, c).map(|c| c.id.clone()))
            .transpose()
    };
    match op {
        "submit" => {
            if [p.x.is_some(), p.url.is_some(), file.is_some()]
                .iter()
                .filter(|b| **b)
                .count()
                != 1
            {
                Err(us(
                    "submit needs exactly one of --text/--text-file, --url, --file.",
                ))?
            }
            if p.url
                .as_deref()
                .is_some_and(|u| !u.starts_with("https://") && !u.starts_with("http://"))
            {
                Err(us("--url must be http(s)."))?
            }
            if let Some(f) = &file {
                p.f = Some(fsr(f)?.0)
            }
        }
        "comment" | "reply" if p.x.is_none() => {
            return Err(us(f!("{op} needs --text or --text-file.")));
        }
        "message" => {
            if p.x.is_none() || p.sub.as_deref().is_none_or(|s| s.trim().is_empty()) {
                Err(us("message needs --subject and --text/--text-file."))?
            }
            let (r, c) = rcp(x, &to)?;
            p.to = r;
            p.c = crs(x)?.or(c)
        }
        "note" => {
            let z = x.tz();
            p.date = Some(sod(pday(p.date.as_deref().unwrap_or(""), &z)?, &z).to_string());
            if p.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
                Err(us("note needs --title."))?
            }
            p.c = crs(x)?
        }
        _ => {}
    }
    if [p.x.as_ref(), p.url.as_ref(), p.sub.as_ref()]
        .into_iter()
        .flatten()
        .any(|v| sc(v) != *v)
    {
        return Err(us(
            "Preview cannot safely display this content. Remove secrets and control characters.",
        ));
    }
    let pr = x.a.p.clone();
    let c = x.cl()?;
    let u = user(c)?;
    let b = pf(c, op, &p)?;
    let n = ns();
    let mut a = Pa {
        v: 2,
        summary: sum(op, disp.as_deref(), &p),
        op: op.into(),
        profile: pr.name,
        base_url: pr.base_url,
        user_id: u.id,
        created: n,
        expires: n + 900,
        nonce: rh(16),
        p,
        b,
        state: "pending".into(),
        ..Default::default()
    };
    a.token = f!("p_{}", &a.fp()[..20]);
    svp(&pdir(x)?.join(f!("{}.json", a.token)), &a)?;
    let z = x.tz();
    let mut v = V::new("prepare");
    v.when = hw(&z);
    let cl = a.p.c.as_deref().map(|c| lab(&x.s, c));
    let mut pr: Rw =
        r![action:a.summary.clone(),target:f!("{}{}",cl.map(|c|f!("{c} · ")).d(),a.b.lb)];
    for (k, val) in &a.b.dt {
        pr.push((
            match k.as_str() {
                "attempt" => "attempt",
                "due" => "due",
                "effect" => "effect",
                "to" => "to",
                "date" => "date",
                _ => "detail",
            },
            if k == "due" {
                pt(val).map_or(val.clone(), |t| sw(t, &z))
            } else {
                val.clone()
            }
            .into(),
        ))
    }
    if let Some(f) = &a.p.f {
        pr.push((
            "file",
            f!(
                "{} · {} KB · {} · sha256 {}",
                f.path,
                f.bytes.div_ceil(1024),
                f.ct,
                &f.sha[..12]
            )
            .into(),
        ))
    }
    if let Some(u) = &a.p.url {
        pr.push(("url", u.clone().into()))
    }
    if let Some(s) = &a.p.sub {
        pr.push(("subject", s.clone().into()))
    }
    pr.push((
        "expires",
        sw(Ts::from_second(a.expires).unwrap_or(now()), &z).into(),
    ));
    v.fields("preview", "PREVIEW (Canvas unchanged)", pr);
    if let Some(t) = &a.p.x {
        let r = sc(t);
        if r != *t {
            v.wn.push(
                "Text looks like it holds a credential or signed link (shown redacted); remove it."
                    .into(),
            )
        }
        v.fields("text_info","",r![text_size:f!("{} words · {} bytes · sha256 {}",t.split_whitespace().count(),t.len(),&sh(t.as_bytes())[..12])]);
        v.text("text", "TEXT (complete)", r, false)
    }
    if !x.a.wr() {
        v.wn.push("Writes are OFF: user must run `canvas config writes on` before commit.".into())
    }
    let cm = f!("canvas commit {} '{}'", a.token, a.summary);
    v.next.push(f!(
        "Show the user this preview; only after they approve it run: {cm}"
    ));
    v.fields("commit", "", r![token:a.token.clone(),command:cm]);
    Ok(v)
}
fn commit(x: &mut Cx, tk: &str, sm: &str) -> R<V> {
    let pi = |m: &str, f: &str| e(K::Pi, m).fx(f);
    if !(tk.len() == 22 && tk.starts_with("p_") && tk[2..].bytes().all(|b| b.is_ascii_hexdigit())) {
        Err(pi(
            "Not a plan token.",
            "Copy the exact commit line from `canvas prepare`.",
        ))?
    }
    let (p, mut a) = fpl(x, tk)?;
    if a.summary != sm.trim() {
        Err(pi(
            &f!(
                "Summary doesn't match this plan (expected '{}').",
                a.summary
            ),
            "Run the exact printed commit line after the user approves that preview.",
        ))?
    }
    match &*a.state {
        "pending" => {}
        "done" => {
            return Err(pi(
                "Plan already committed.",
                "Single use; see `canvas history`.",
            ));
        }
        "uncertain" => {
            return Err(uc(
                "An earlier commit of this plan may have reached Canvas.",
            ));
        }
        _ => Err(pi("Canvas rejected this plan earlier.", "Prepare again."))?,
    }
    if a.expires <= ns() {
        Err(pi(
            "Plan expired (15 min).",
            "Prepare again; get fresh approval.",
        ))?
    }
    if a.v != 2
        || a.profile != x.a.p.name
        || a.base_url != x.a.p.base_url
        || f!("p_{}", &a.fp()[..20]) != a.token
    {
        Err(pi(
            "Plan is for another profile or was modified.",
            "Prepare again.",
        ))?
    }
    if !x.a.wr() {
        Err(
            e(K::Wd, "Writes are OFF for this profile; nothing changed.").fx(
                "User runs `canvas config writes on` in their own terminal, then commit again.",
            ),
        )?
    }
    let _c = Clm::take(&p)?;
    if fpl(x, tk)?.1.state != "pending" {
        Err(pi(
            "Plan already used by another commit.",
            "See `canvas history`; never commit it again.",
        ))?
    }
    let fb = match &a.p.f {
        Some(f) => {
            let (n, b) = fsr(Path::new(&f.path))?;
            if n.sha != f.sha {
                Err(pi(
                    "File changed after the preview; nothing sent.",
                    "Prepare again so the user approves the new file.",
                ))?
            }
            Some(b)
        }
        None => None,
    };
    let c = x.cl()?;
    if user(c)?.id != a.user_id {
        Err(e(K::Pi, "Signed-in Canvas user changed; nothing sent."))?
    }
    let checked = pf(c, &a.op, &a.p)?;
    if checked.dg != a.b.dg
        || checked.ov != a.b.ov
        || checked.lb != a.b.lb
        || checked.att != a.b.att
    {
        Err(pi(
            "Canvas changed since the preview (deadline/lock/attempt); nothing sent.",
            "Prepare again; show the new preview.",
        ))?
    }
    a.state = "uncertain".into();
    svp(&p, &a)?;
    let r = match apy(c, &a.op, &a.p, &a.b, fb) {
        Ok(r) => r,
        Err(y) if rej(&y) && a.p.f.is_none() => {
            a.state = "rejected".into();
            let _ = svp(&p, &a);
            au(x, &a, "rejected", &y.m);
            Err(E {
                m: f!("Canvas refused; nothing changed: {}", y.m),
                ..y
            })?
        }
        Err(y) => {
            au(x, &a, "uncertain", &y.m);
            Err(uc(f!(
                "Canvas may have applied this but it couldn't be confirmed ({}).",
                y.m
            )))?
        }
    };
    let c = x.cl()?;
    let vd = match ck(c, &a.op, &a.p, &a.b, &r) {
        Ok(v) => v,
        Err(y) => {
            au(x, &a, "uncertain", &y.m);
            Err(if y.k == K::Su {
                y
            } else {
                uc(f!("Canvas accepted it but readback failed ({}).", y.m))
            })?
        }
    };
    a.state = "done".into();
    let mut v = V::new("commit");
    v.when = hw(&x.tz());
    if svp(&p, &a).is_err() {
        v.wn.push(
            "Done and verified, but the plan couldn't be marked used. Never commit it again."
                .into(),
        )
    }
    au(x, &a, "done", &vd);
    x.inval(&["work", "planner"]);
    v.fields("result", "DONE", r![action:a.summary.clone(),verified:vd]);
    if let Some(t) =
        a.p.t
            .as_ref()
            .filter(|_| matches!(&*a.op, "submit" | "comment"))
    {
        v.next.push(f!("canvas show a{t}"))
    }
    Ok(v)
}
struct Clm(P);
impl Clm {
    fn take(p: &Path) -> R<Clm> {
        let c = p.with_extension("claim");
        for _ in 0..2 {
            match fs::OpenOptions::new().write(true).create_new(true).open(&c) {
                Ok(_) => return Ok(Clm(c)),
                Err(y) if y.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !(fs::metadata(&c)
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|m| m.elapsed().ok())
                        .is_some_and(|a| a.as_secs() > 1800)
                        && fs::remove_file(&c).is_ok())
                    {
                        Err(e(K::Pi, "Another commit of this plan is running.")
                            .fx("Wait, then `canvas history`."))?
                    }
                }
                Err(y) => Err(y)?,
            }
        }
        Err(e(K::Pi, "Couldn't claim the plan."))
    }
}
impl Drop for Clm {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn au(x: &Cx, a: &Pa, o: &str, d: &str) {
    use std::io::Write;
    let Ok(dir) = x.st.wd() else { return };
    let mut op = fs::OpenOptions::new();
    op.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        op.mode(0o600);
    }
    if let Ok(mut f) = op.open(dir.join("audit.jsonl")) {
        let _ = writeln!(
            f,
            "{}",
            json!({"at":now().to_string(),"profile":a.profile,"plan":a.token,"op":a.op,"summary":a.summary,"outcome":o,"detail":sc(d)})
        );
    }
}
fn history(x: &Cx, l: usize) -> R<V> {
    let mut v = V::new("history");
    v.when = hw(&x.tz());
    let mut r: Vec<(X, Rw)> = vec![];
    for d in x.st.ds() {
        for ln in fs::read_to_string(d.join("audit.jsonl")).d().lines() {
            if let Ok(j) = serde_json::from_str::<J>(ln) {
                let f = |k: &str| vs(&j, k).d();
                r.push((
                    f("at"),
                    r![when:f("at"),outcome:f("outcome"),action:f("summary"),detail:f("detail")],
                ))
            }
        }
    }
    r.sort_by(|a, b| b.0.cmp(&a.0));
    let m = r.len().saturating_sub(l);
    v.table(
        "history",
        "CHANGES MADE BY THIS TOOL",
        r.into_iter().take(l).map(|x| x.1).collect(),
        m,
    );
    Ok(v)
}
#[cfg(test)]
mod t3 {
    use super::*;
    #[test]
    fn no_field_aliases() {
        for f in [FA, FS, FAF, FSF] {
            let mut d = 0;
            let o: String = f
                .chars()
                .filter(|c| {
                    if *c == '(' {
                        d += 1
                    }
                    let k = d == 0;
                    if *c == ')' {
                        d -= 1
                    }
                    k
                })
                .collect();
            assert!(
                !o.replace("fragment A on", "")
                    .replace("fragment S on", "")
                    .contains(':')
                    || f.starts_with("filter"),
                "{f}"
            )
        }
    }
    #[test]
    fn misc() {
        assert_eq!(
            t2h("Hi <b>\n\nSecond\nline"),
            "<p>Hi &lt;b&gt;</p><p>Second<br>line</p>"
        );
        assert_eq!(cty("R.PDF"), "application/pdf");
        let p = Pl {
            f: Some(Fs {
                name: "Lab 4 'final'.pdf".into(),
                bytes: 2048,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            sum("submit", Some("a101"), &p),
            "submit a101 file Lab 4 _final_.pdf 2KB"
        );
        assert_eq!(se(403, b"Rate Limit Exceeded", "").k, K::Rl);
        assert_eq!(se(401, br#"{"status":"unauthenticated"}"#, "").k, K::Ai);
        assert_eq!(se(401, br#"{"status":"unauthorized"}"#, "").k, K::Pd);
        assert_eq!(se(404, b"{}", "").k, K::Nf);
        let j: Vec<Jb<usize>> = (0..10usize)
            .map(|i| Box::new(move || i * 2) as Jb<usize>)
            .collect();
        assert_eq!(par(3, j), (0..10).map(|i| i * 2).collect::<Vec<_>>())
    }
}
