fn user(c: &Cl) -> R<Us> {
    let v = c.get("/api/v1/users/self/profile", &[])?;
    let id = vs(&v, "id")
        .filter(|s| isid(s))
        .ok_or_else(|| ar("Missing Canvas identity"))?;
    if c.subject.get_or_init(|| id.clone()) != &id {
        return Err(ar("Canvas subject changed"));
    }
    Ok(Us {
        id,
        name: vs(&v, "name").or(vs(&v, "short_name")).d(),
        tz: vs(&v, "time_zone"),
    })
}
fn qs<const N: usize>(a: [(&'static str, &str); N]) -> Vec<(&'static str, X)> {
    a.map(|(k, v)| (k, v.to_string())).into()
}
fn courses(c: &Cl) -> R<Vec<Co>> {
    let records = c
        .all(
            "/api/v1/courses",
            &qs([
                ("enrollment_state", "active"),
                ("include[]", "total_scores"),
                ("include[]", "current_grading_period_scores"),
                ("include[]", "term"),
                ("include[]", "teachers"),
                ("per_page", "100"),
            ]),
            200,
        )?
        .0;
    if records
        .iter()
        .any(|r| !vs(r, "id").is_some_and(|v| isid(&v)))
    {
        return Err(e(K::Un, "Missing course ID"));
    }
    Ok(records
        .iter()
        .filter(|c| !vb(c, "access_restricted_by_date") && vs(c, "name").is_some())
        .map(|x| {
            let es = va(x, "enrollments");
            let en = es
                .iter()
                .find(|e| vs(e, "type").is_some_and(|k| k.contains("student")))
                .or(es.first());
            let p = |e: &J| {
                vb(e, "multiple_grading_periods_enabled")
                    && vf(e, "current_period_computed_current_score").is_some()
            };
            let (score, grade) = en.map_or((None, None), |e| {
                if p(e) {
                    (
                        vf(e, "current_period_computed_current_score"),
                        vs(e, "current_period_computed_current_grade"),
                    )
                } else {
                    (
                        vf(e, "computed_current_score"),
                        vs(e, "computed_current_grade"),
                    )
                }
            });
            let n = vs(x, "name").d();
            let (name, nick) = match vs(x, "original_name") {
                Some(o) if o != n => (o, Some(n)),
                _ => (n, None),
            };
            Co {
                id: vs(x, "id").d(),
                code: vs(x, "course_code").d(),
                name,
                nick,
                start: vs(x, "term.start_at").or(vs(x, "start_at")),
                term: vs(x, "term.name").filter(|t| !t.eq_ignore_ascii_case("default term")),
                tch: va(x, "teachers")
                    .iter()
                    .filter_map(|t| vs(t, "display_name"))
                    .collect(),
                score: score.filter(|_| !vb(x, "hide_final_grades")),
                grade: grade.filter(|_| !vb(x, "hide_final_grades")),
                hide: vb(x, "hide_final_grades"),
                wt: vb(x, "apply_assignment_group_weights"),
                gs: vec![],
            }
        })
        .collect())
}
const FA: &str = "fragment A on Assignment{_id name dueAt lockAt unlockAt pointsPossible submissionTypes assignmentGroupId omitFromFinalGrade updatedAt published quiz{_id} discussion{_id}}";
const FS: &str = "fragment S on Submission{assignmentId cachedDueDate state submittedAt gradedAt score grade late missing excused gradeHidden attempt unreadCommentCount}";
const FAF: &str = "filter:{gradingPeriodId:null}";
const FSF: &str = "filter:{states:[unsubmitted,submitted,pending_review,graded]}";
fn aw(a: &J, c: &str, s: Option<&J>) -> W {
    let qid = vs(a, "quiz_id|quiz._id");
    let tid = vs(a, "discussion_topic.id|discussion._id");
    W {
        id: vs(a, "id|_id").d(),
        c: c.into(),
        k: if qid.is_some() {
            1
        } else if tid.is_some() {
            2
        } else {
            0
        },
        t: vs(a, "name").d(),
        due: s
            .and_then(|x| vs(x, "cachedDueDate"))
            .or_else(|| vs(a, "due_at|dueAt")),
        lock: vs(a, "lock_at|lockAt"),
        unlock: vs(a, "unlock_at|unlockAt"),
        pts: vf(a, "points_possible|pointsPossible"),
        g: vs(a, "assignment_group_id|assignmentGroupId"),
        ty: va(a, "submission_types|submissionTypes")
            .iter()
            .filter_map(|t| t.as_str().map(Into::into))
            .collect(),
        omit: vb(a, "omit_from_final_grade|omitFromFinalGrade"),
        upd: vs(a, "updated_at|updatedAt"),
        qid,
        tid,
        s: s.map(|s| Sb {
            st: vs(s, "workflow_state|state").d(),
            sub: vs(s, "submitted_at|submittedAt"),
            gr: vs(s, "graded_at|gradedAt"),
            sc: vf(s, "score"),
            gd: vs(s, "grade"),
            late: vb(s, "late"),
            miss: vb(s, "missing"),
            exc: vb(s, "excused"),
            hid: vb(s, "gradeHidden")
                || vg(s, "gradeHidden").is_none()
                    && vs(s, "posted_at").is_none()
                    && vs(s, "graded_at").is_some()
                    && vf(s, "score").is_none(),
            att: vu(s, "attempt"),
            uc: vu(s, "unreadCommentCount"),
        }),
        done: false,
    }
}
fn gw(g: &J) -> Gr {
    Gr {
        id: vs(g, "id|_id").d(),
        name: vs(g, "name").d(),
        w: vf(g, "group_weight|groupWeight").unwrap_or(0.),
        dl: vu(g, "rules.drop_lowest|rules.dropLowest"),
        dh: vu(g, "rules.drop_highest|rules.dropHighest"),
        nd: va(g, "rules.never_drop|rules.neverDrop")
            .iter()
            .filter_map(|x| {
                vs(x, "_id").or(match x {
                    J::String(s) => Some(s.clone()),
                    J::Number(n) => Some(n.to_string()),
                    _ => None,
                })
            })
            .collect(),
    }
}
fn pubd(a: &&J) -> bool {
    a.is_object() && vg(a, "published").and_then(J::as_bool) != Some(false)
}
struct Wr {
    w: Vec<W>,
    gs: M<X, (bool, Vec<Gr>)>,
    gaps: Vec<(X, X)>,
}
fn dash(c: &Cl, ids: &[&str], o: &mut Wr, light: bool) -> R<S<X>> {
    let mut sv = S::new();
    let me = c
        .subject
        .get()
        .ok_or_else(|| e(K::Un, "No verified subject"))?;
    for ch in ids.chunks(12) {
        let q = if light {
            include_str!("work.graphql").to_owned()
        } else {
            f!(
                "query Inventory($ids:[ID!]!,$me:ID!){{courses(ids:$ids){{_id applyGroupWeights assignmentGroupsConnection(first:100){{pageInfo{{hasNextPage}}nodes{{_id name groupWeight rules{{dropLowest dropHighest neverDrop{{_id}}}}}}}} assignmentsConnection({FAF},first:100){{pageInfo{{hasNextPage endCursor}}nodes{{...A}}}} submissionsConnection({FSF},studentIds:[$me],first:100){{pageInfo{{hasNextPage endCursor}}nodes{{...S}}}}}}}}{FA}{FS}"
            )
        };
        let d = c.gq(&q, json!({"ids":ch,"me":me}))?;
        if !va(&d, "errors").is_empty() {
            continue;
        }
        for co in va(&d, "data.courses") {
            let id = vs(co, "_id").d();
            if !ch.contains(&id.as_str())
                || sv.contains(&id)
                || !light && !vg(co, "assignmentGroupsConnection.nodes").is_some_and(J::is_array)
                || vb(co, "assignmentGroupsConnection.pageInfo.hasNextPage")
            {
                continue;
            }
            let pages = |name: &str| -> R<Option<Vec<J>>> {
                match gp(c, co, name, &id) {
                    Ok(nodes) => Ok(Some(nodes)),
                    Err(e) if matches!(e.k, K::Ai | K::Nb | K::Rl) => Err(e),
                    Err(_) => Ok(None),
                }
            };
            let Some(a) = pages("assignmentsConnection")? else {
                continue;
            };
            let Some(s) = pages("submissionsConnection")? else {
                continue;
            };
            let sm: M<X, &J> = s
                .iter()
                .filter_map(|s| Some((vs(s, "assignmentId")?, s)))
                .collect();
            o.w.extend(
                a.iter()
                    .filter(pubd)
                    .map(|a| aw(a, &id, vs(a, "_id").and_then(|i| sm.get(&i).copied()))),
            );
            o.gs.insert(
                id.clone(),
                (
                    vb(co, "applyGroupWeights"),
                    va(co, "assignmentGroupsConnection.nodes")
                        .iter()
                        .filter(|g| g.is_object())
                        .map(gw)
                        .collect(),
                ),
            );
            sv.insert(id);
        }
    }
    Ok(sv)
}
fn gp(c: &Cl, co: &J, f: &str, id: &str) -> R<Vec<J>> {
    let mut page = co.get(f).cloned().unwrap_or(J::Null);
    let mut seen = S::new();
    let mut out = Vec::new();
    let (fl, fr, fg, subject) = if f.starts_with('a') {
        (FAF, "A", FA, "")
    } else {
        (FSF, "S", FS, ",studentIds:[$me]")
    };
    let var = if subject.is_empty() { "" } else { ",$me:ID!" };
    let bad = || e(K::Un, "Incomplete GraphQL connection");
    loop {
        let nodes = page
            .get_mut("nodes")
            .and_then(J::as_array_mut)
            .ok_or_else(bad)?;
        if nodes.iter().any(|n| {
            vs(n, if fr == "A" { "_id" } else { "assignmentId" }).is_none_or(|v| !isid(&v))
        }) {
            return Err(bad());
        }
        out.append(nodes);
        match page.pointer("/pageInfo/hasNextPage").and_then(J::as_bool) {
            Some(false) => return Ok(out),
            Some(true) => {}
            None => return Err(bad()),
        }
        let after = vs(&page, "pageInfo.endCursor")
            .filter(|s| !s.is_empty())
            .ok_or_else(bad)?;
        if !seen.insert(after.clone()) || seen.len() > 100 {
            return Err(bad());
        }
        let d=c.gq(&f!("query P($id:ID!,$after:String{var}){{course(id:$id){{{f}({fl}{subject},first:100,after:$after){{pageInfo{{hasNextPage endCursor}}nodes{{...{fr}}}}}}}}}{fg}"),json!({"id":id,"after":after,"me":c.subject.get()}))?;
        if !va(&d, "errors").is_empty() {
            return Err(bad());
        }
        page = vg(&d, &f!("data.course.{f}")).cloned().ok_or_else(bad)?;
    }
}
fn rcw(c: &Cl, co: &str) -> R<(Vec<W>, bool, Vec<Gr>)> {
    let a = c
        .all(
            &f!("/api/v1/courses/{co}/assignments"),
            &qs([
                ("include[]", "submission"),
                ("per_page", "100"),
                ("order_by", "due_at"),
            ]),
            2000,
        )?
        .0;
    let g = c
        .all(
            &f!("/api/v1/courses/{co}/assignment_groups"),
            &qs([("per_page", "100")]),
            200,
        )?
        .0;
    if a.iter().any(|r| !vs(r, "id").is_some_and(|v| isid(&v))) {
        return Err(e(K::Un, "Invalid assignment list"));
    }
    Ok((
        a.iter()
            .filter(pubd)
            .map(|a| aw(a, co, vg(a, "submission")))
            .collect(),
        g.iter().any(|g| vf(g, "group_weight").unwrap_or(0.) > 0.),
        g.iter().map(gw).collect(),
    ))
}
fn work(c: &Cl, ids: &[X], light: bool) -> R<Wr> {
    let wd: Vec<&str> = ids.iter().map(X::as_str).collect();
    let mut r = Wr {
        w: vec![],
        gs: M::new(),
        gaps: vec![],
    };
    let mut sv = S::new();
    if ev("CANVAS_NO_GRAPHQL").is_none() {
        let mut t = Wr {
            w: vec![],
            gs: M::new(),
            gaps: vec![],
        };
        match dash(c, &wd, &mut t, light) {
            Ok(s) => {
                sv = s;
                r.w = t.w;
                r.gs = t.gs
            }
            Err(x) if matches!(x.k, K::Ai | K::Nb | K::Rl) => return Err(x),
            _ => {}
        }
    }
    let j: Vec<Jb<(X, R<(Vec<W>, bool, Vec<Gr>)>)>> = wd
        .iter()
        .filter(|i| !sv.contains(**i))
        .map(|i| {
            let i = i.to_string();
            Box::new(move || {
                let o = rcw(c, &i);
                (i, o)
            }) as Jb<_>
        })
        .collect();
    for (i, o) in par(c.conc(), j) {
        match o {
            Ok((w, wt, g)) => {
                r.w.extend(w);
                r.gs.insert(i, (wt, g));
            }
            Err(x) if matches!(x.k, K::Ai | K::Nb) => return Err(x),
            Err(x) => r.gaps.push((i, x.m)),
        }
    }
    Ok(r)
}
fn anns(c: &Cl, ids: &[X], d: i64) -> R<Vec<An>> {
    let st = now()
        .checked_sub(jiff::SignedDuration::from_hours(24 * d))
        .unwrap_or(now())
        .to_string();
    let mut o = vec![];
    for ch in ids.chunks(20) {
        let mut q: Vec<(&str, X)> = ch
            .iter()
            .map(|i| ("context_codes[]", f!("course_{i}")))
            .collect();
        q.extend(qs([("start_date", &*st), ("per_page", "50")]));
        o.extend(c.all("/api/v1/announcements", &q, 200)?.0.iter().map(|a| {
            An {
                id: vs(a, "id").d(),
                c: vs(a, "context_code")
                    .d()
                    .trim_start_matches("course_")
                    .into(),
                t: vs(a, "title").d(),
                at: vs(a, "posted_at"),
                by: vs(a, "author.display_name"),
                x: sc(&cut(&h2t(&vs(a, "message").d()).0, 1500)),
            }
        }))
    }
    o.sort_by(|a, b| b.at.cmp(&a.at));
    Ok(o)
}
struct Pn {
    et: Option<X>,
    dn: S<X>,
    td: Vec<Td>,
}
fn planner(c: &Cl, et: Option<&str>) -> R<Option<Pn>> {
    let n = now();
    let h = |d: i64| {
        n.checked_add(jiff::SignedDuration::from_hours(24 * d))
            .unwrap_or(n)
            .to_string()
    };
    let Some((it, more, et)) = c.pages(
        "/api/v1/planner/items",
        &[
            ("start_date", h(-21)),
            ("end_date", h(28)),
            ("per_page", "100".into()),
        ],
        1000,
        et,
    )?
    else {
        return Ok(None);
    };
    if more {
        Err(e(K::Un, "over 1000 planner items; planner incomplete"))?
    }
    let mut p = Pn {
        et,
        dn: S::new(),
        td: vec![],
    };
    for i in &it {
        let k = vs(i, "plannable_type").d();
        let id = vs(i, "plannable_id").d();
        let mk = vb(i, "planner_override.marked_complete") || vb(i, "planner_override.dismissed");
        let aid = vs(i, "plannable.assignment_id");
        if k == "assignment" || matches!(&*k, "quiz" | "discussion_topic") && aid.is_some() {
            if mk {
                p.dn.insert(if k == "assignment" {
                    id
                } else {
                    aid.unwrap_or(id)
                });
            }
        } else {
            p.td.push(Td {
                r: match &*k {
                    "wiki_page" => vs(i, "html_url")
                        .and_then(|u| Rf::u(&u))
                        .map_or(f!("page:{id}"), |r| r.to_string()),
                    "discussion_topic" => f!("d{id}"),
                    "quiz" => f!("q{id}"),
                    "announcement" => f!("n{id}"),
                    _ => "-".into(),
                },
                c: vs(i, "course_id"),
                k: k.replace('_', " "),
                t: vs(i, "plannable.title").or(vs(i, "plannable.name")).d(),
                due: vs(i, "plannable_date"),
                done: mk,
            })
        }
    }
    Ok(Some(p))
}
fn inbox(c: &Cl) -> R<u32> {
    Ok(vs(
        &c.get("/api/v1/conversations/unread_count", &[])?,
        "unread_count",
    )
    .and_then(|n| n.parse().ok())
    .unwrap_or(0))
}
#[derive(Clone, Debug, Default, De, Se, PartialEq)]
#[serde(default)]
struct Fs {
    path: String,
    name: String,
    bytes: u64,
    sha: String,
    ct: String,
}
fn fsr(p: &Path) -> R<(Fs, Vec<u8>)> {
    sp(p)?;
    let m = fs::symlink_metadata(p).map_err(|_| us(f!("{} does not exist.", p.display())))?;
    if m.file_type().is_symlink() || !m.is_file() {
        Err(us("Upload must be a regular file (not folder/symlink)."))?
    }
    if m.len() > 100 << 20 {
        Err(us("Files over 100 MB: upload in Canvas directly."))?
    }
    let b = fs::read(p)?;
    let a = fs::canonicalize(p)?;
    let n = a
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("upload")
        .to_string();
    Ok((
        Fs {
            path: a.display().to_string(),
            ct: cty(&n).into(),
            name: n,
            bytes: b.len() as u64,
            sha: sh(&b),
        },
        b,
    ))
}
fn cty(n: &str) -> &'static str {
    let x = n.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    for (e, t) in [
        ("pdf", "application/pdf"),
        ("doc", "application/msword"),
        (
            "docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        ("ppt", "application/vnd.ms-powerpoint"),
        (
            "pptx",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ),
        ("xls", "application/vnd.ms-excel"),
        (
            "xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
        ("csv", "text/csv"),
        ("html", "text/html"),
        ("htm", "text/html"),
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("gif", "image/gif"),
        ("mp4", "video/mp4"),
        ("mp3", "audio/mpeg"),
        ("zip", "application/zip"),
    ] {
        if x == e {
            return t;
        }
    }
    if ["txt", "md", "py", "java", "c", "cpp", "rs", "js", "ts"].contains(&&*x) {
        "text/plain"
    } else {
        "application/octet-stream"
    }
}
