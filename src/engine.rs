//! Account-bound, read-only question engine. CLI, stdio and HTTP share this protocol.
use super::*;
use std::io::BufRead;

const MAX_FRAME: usize = 65536;
const WORK: &[Src] = &[Src::Courses, Src::Work];
fn week() -> u16 {
    7
}
fn dozen() -> usize {
    12
}
fn brief_view() -> X {
    "brief".into()
}

#[derive(De)]
#[serde(deny_unknown_fields, tag = "op", rename_all = "snake_case")]
enum Request {
    #[serde(alias = "canvas_focus")]
    Focus {
        #[serde(default = "brief_view")]
        view: X,
        course: Option<X>,
        query: Option<X>,
        #[serde(default = "week")]
        days: u16,
        #[serde(default = "dozen")]
        limit: usize,
        #[serde(default)]
        offset: usize,
        #[serde(default)]
        remote: bool,
        #[serde(default)]
        columns: bool,
        #[serde(default)]
        effort: M<X, u16>,
        minutes: Option<u16>,
    },
    #[serde(alias = "canvas_open")]
    Open {
        refs: Vec<X>,
        course: Option<X>,
        need: Option<Vec<X>>,
    },
    #[serde(alias = "canvas_verify")]
    Verify {
        target: X,
        check: X,
        file: Option<X>,
        attempt: Option<u32>,
    },
    Capabilities,
}

pub(crate) fn capabilities() -> J {
    json!({"schema":"canvas.agent.v1","ok":true,"read_only":true,
        "operations":{"focus":["brief","preview","due","undated","missing","grades","changes","search","plan"],
        "open":["prompt","rubric","feedback","materials","full"],"verify":["deadline","receipt","attempts","grade","availability"]},
        "max_rows":100,"max_refs":12,"max_batch":8,"max_input_bytes":MAX_FRAME,"formats":["objects","columns","patch"]})
}

#[derive(Default)]
struct Index {
    generation: X,
    due: Vec<(Ts, usize)>,
    boundaries: Vec<Ts>,
    undated: Vec<usize>,
    by_id: M<X, usize>,
    titles: Vec<X>,
    queries: M<X, Vec<usize>>,
}
impl Index {
    fn sync(&mut self, s: &Sn) {
        if !s.generation.is_empty() && s.generation == self.generation {
            return;
        }
        *self = Self::default();
        self.generation.clone_from(&s.generation);
        for (i, w) in s.w.iter().enumerate() {
            if let Some(t) = dts(w) {
                self.due.push((t, i))
            } else {
                self.undated.push(i)
            }
            self.by_id.insert(f!("a{}", w.id), i);
            self.titles.push(w.t.to_lowercase());
        }
        self.boundaries =
            s.w.iter()
                .flat_map(|w| [w.due.as_deref(), w.lock.as_deref(), w.unlock.as_deref()])
                .chain(s.td.iter().map(|t| t.due.as_deref()))
                .flatten()
                .filter_map(pt)
                .collect();
        self.boundaries.sort_unstable();
        self.due.sort_unstable()
    }
    fn resolve(&self, s: &Sn, q: &str, co: Option<&str>) -> R<usize> {
        let allowed = |i: usize| co.is_none_or(|c| s.w[i].c == c);
        if let Some(&i) = self.by_id.get(q).filter(|&&i| allowed(i)) {
            return Ok(i);
        }
        if q.is_empty() || q.len() > 256 || q.strip_prefix('a').is_some_and(isid) {
            return Err(nf("Unknown assignment"));
        }
        let q = q.trim().to_lowercase();
        if q.is_empty() {
            return Err(us("Empty selector"));
        }
        let mut ids: Vec<_> = self
            .titles
            .iter()
            .enumerate()
            .filter_map(|(i, t)| (allowed(i) && t.contains(&q)).then_some(i))
            .collect();
        if ids.iter().any(|&i| self.titles[i] == q) {
            ids.retain(|&i| self.titles[i] == q)
        }
        match ids.as_slice() {
            [i] => Ok(*i),
            [] => Err(nf("No matching assignment")),
            _ => {
                let mut err = e(K::Am, "Several assignments match. Select a reference.");
                err.c = ids
                    .iter()
                    .take(4)
                    .map(|&i| {
                        let w = &s.w[i];
                        f!(
                            "a{} · {} · {} · {}",
                            w.id,
                            lab(s, &w.c),
                            w.t,
                            w.due.as_deref().unwrap_or("undated")
                        )
                    })
                    .collect();
                Err(err)
            }
        }
    }
}

/// All state belongs to one immutable identity. Drop to close the session.
pub struct Engine {
    wire: Option<Wire>,
    pub(super) x: Cx,
    index: Index,
    previous: Option<(X, X, J)>,
    initial: Fr,
}
impl Engine {
    /// Create an isolated in-memory engine. The token never enters process arguments.
    pub fn new(origin: &str, token: String) -> Result<Self, String> {
        let base_url = nb(origin).map_err(|e| e.m)?;
        if token.trim().is_empty() {
            return Err("Empty credential".into());
        }
        let a = Ac {
            p: Pr {
                base_url,
                ..Default::default()
            },
            et: None,
        };
        Ok(Self::from_context(
            Cx::create(a, Fr::Def, token, true).map_err(|e| e.m)?,
        ))
    }
    pub(crate) fn from_context(x: Cx) -> Self {
        Self {
            wire: None,
            index: Index::default(),
            previous: None,
            initial: x.fr,
            x,
        }
    }
    fn counters(&self) -> (u32, u64) {
        self.x
            .cl
            .as_ref()
            .map(|c| (c.n.load(Relaxed), c.cost_milli.load(Relaxed)))
            .unwrap_or_default()
    }
    /// Execute one typed read or a bounded batch. No credentials, raw endpoints or writes in input.
    pub fn execute(&mut self, mut input: J) -> J {
        self.wire = None;
        if let Some(items) = input.get("read").and_then(J::as_array) {
            if items.is_empty() || items.len() > 8 || items.iter().any(|v| v.get("read").is_some())
            {
                return error(us("Expected 1–8 independent reads"));
            }
            let mut results = vec![];
            for item in items {
                results.push(self.execute(item.clone()));
            }
            return json!({"ok":results.iter().all(|r|vb(r,"ok")),"results":results});
        }
        self.x.observe();
        self.x.light = true;
        let start = self.counters();
        let base = input
            .as_object_mut()
            .and_then(|m| m.remove("base"))
            .and_then(|s| s.as_str().map(X::from));
        let fresh = input
            .as_object_mut()
            .and_then(|m| m.remove("fresh"))
            .is_some_and(|x| x == true);
        self.x.fr = if fresh && self.initial != Fr::Off {
            Fr::Force
        } else {
            self.initial
        };
        let key = sh(input.to_string().as_bytes());
        let req = match serde_json::from_value::<Request>(input) {
            Ok(r) => r,
            Err(_) => {
                return error(us(
                    "Invalid read. Use capabilities for supported operations.",
                ));
            }
        };
        let patchable = matches!(&req,Request::Focus{view,columns:false,..} if matches!(view.as_str(),"due"|"undated"|"missing"));
        let mut out = match self.answer(req) {
            Ok(r) => r,
            Err(e) => {
                if e.k == K::Ai {
                    self.previous = None;
                    self.index = Index::default();
                    self.x.s = Sn {
                        v: VER,
                        b: self.x.a.p.base_url.clone(),
                        ..Default::default()
                    };
                    if !self.x.memory {
                        let _guard = self.x.st.lock();
                        self.x.st.clear();
                    }
                }
                error(e)
            }
        };
        sv(&mut out);
        if patchable
            && vb(&out, "ok")
            && vb(&out, "complete")
            && let Some(rows) = out.get("items").cloned()
        {
            let version = sh(f!("{key}{rows}").as_bytes())[..24].to_owned();
            if let Some((old_key, old_ver, old)) = &self.previous
                && old_key == &key
                && Some(old_ver) == base.as_ref()
            {
                let before = old.as_array().unwrap();
                let after = rows.as_array().unwrap();
                let changed: Vec<_> = after.iter().filter(|r| !before.contains(r)).collect();
                let order: Vec<_> = after.iter().map(|r| &r["ref"]).collect();
                out.as_object_mut().unwrap().remove("items");
                out["patch"] = if before == after {
                    json!({"base":old_ver,"unchanged":true})
                } else {
                    json!({"base":old_ver,"replace":changed,"order":order})
                };
            }
            out["version"] = json!(version);
            self.previous = Some((key, version, rows));
        }
        let end = self.counters();
        out["requests"] = json!(end.0 - start.0);
        if end.1 > start.1 {
            out["canvas_cost"] = json!((end.1 - start.1) as f64 / 1000.)
        }
        out["schema"] = json!("canvas.agent.v1");
        if out.to_string().len() > 262144 {
            return error(us("Response too large. Request fewer rows or sections."));
        }
        out
    }
    /// A reusable serialized response for repeated stdio reads. Check the
    /// publication stamp and the next clock transition before borrowing bytes.
    pub fn read_line(&mut self, line: &[u8]) -> std::sync::Arc<[u8]> {
        if line.len() > MAX_FRAME {
            return encode(&error(us("Frame too large")));
        }
        let n = now();
        if let Some(hit) = &self.wire
            && line == hit.key
            && n >= hit.from
            && n < hit.until
            && (self.x.memory || self.x.stamp == self.x.st.stamp())
        {
            return hit.bytes.clone();
        }
        let Ok(req) = serde_json::from_slice::<J>(line) else {
            return encode(&error(us("Expected one JSON request per line")));
        };
        let reusable = self.initial == Fr::Def
            && !vb(&req, "fresh")
            && (req["op"] == "open"
                || (req["op"] == "focus"
                    && !vb(&req, "remote")
                    && req.get("base").is_none()
                    && matches!(
                        req["view"].as_str(),
                        Some("due" | "search" | "brief" | "undated" | "missing" | "grades")
                    )));
        let out = self.execute(req);
        if reusable && vb(&out, "ok") && vb(&out, "complete") {
            let mut until = self.wire_deadline(n);
            if let Some(t) = out["age_s"]["detail"].as_i64() {
                until = until.min(Ts::from_second(n.as_second() + 300 - t).unwrap_or(n));
            }
            if until > n {
                let mut saved = out.clone();
                saved["requests"] = json!(0);
                saved.as_object_mut().unwrap().remove("canvas_cost");
                self.wire = Some(Wire {
                    from: n,
                    until,
                    key: line.to_vec(),
                    bytes: encode(&saved),
                });
            }
        }
        encode(&out)
    }
    fn wire_deadline(&self, n: Ts) -> Ts {
        let s = &self.x.s;
        let mut until = day_end(n, &self.x.tz(), 1).unwrap_or(n);
        let ages = [
            Src::User,
            Src::Courses,
            Src::Work,
            Src::Planner,
            Src::Ann,
            Src::Inbox,
        ];
        for src in ages {
            if let Some(x) = s.src.get(src.k()) {
                until = until.min(Ts::from_second(x.at.saturating_add(src.max())).unwrap_or(n))
            }
        }
        let b = &self.index.boundaries;
        if let Some(next) = b.get(b.partition_point(|t| *t < n)) {
            until = until.min(*next)
        }
        until.min(Ts::from_second(n.as_second() + 30).unwrap_or(n))
    }
    fn load(&mut self, sources: &[Src]) -> R<()> {
        self.x.ensure(sources)?;
        self.index.sync(&self.x.s);
        Ok(())
    }
    fn wrap(&self, src: &[Src], mut result: J, mut gaps: Vec<X>) -> J {
        gaps.extend(self.x.gaps(src));
        gaps.extend(self.x.wn.clone());
        for source in src {
            if self.x.age(*source).is_none() {
                gaps.push(f!("{} unavailable", source.k()))
            }
        }
        result["ok"] = json!(true);
        result["complete"] = json!(gaps.is_empty());
        result["as_of"] = json!(now().to_string());
        result["age_s"] = json!(self.x.ages(src).into_iter().collect::<M<_, _>>());
        result["zone"] = json!(self.x.tz().iana_name().unwrap_or("local"));
        if !gaps.is_empty() {
            result["gaps"] = json!(gaps)
        }
        if self.x.fr == Fr::Off {
            result["offline"] = json!(true)
        }
        if self.x.s.light && src.contains(&Src::Work) {
            result["coverage"] = json!("workload")
        }
        result["untrusted_content"] = json!(true);
        result
    }

    fn answer(&mut self, req: Request) -> R<J> {
        match req {
            Request::Capabilities => Ok(capabilities()),
            Request::Open { refs, course, need } => self.open(refs, course, need),
            Request::Verify {
                target,
                check,
                file,
                attempt,
            } => self.verify(&target, &check, file, attempt),
            Request::Focus {
                view,
                course,
                days,
                query,
                limit,
                offset,
                remote,
                columns,
                effort,
                minutes,
            } => {
                if (!effort.is_empty() || minutes.is_some()) && view != "plan" {
                    return Err(us("Effort and minutes require plan"));
                }
                if effort.len() > 100
                    || effort.values().any(|v| *v == 0 || *v > 1440)
                    || minutes.is_some_and(|v| v == 0 || v > 1440)
                {
                    return Err(us("Plan minutes must be 1–1440, up to 100 estimates"));
                }
                if remote && view != "search" {
                    return Err(us("Remote expansion requires search"));
                }
                if columns && view == "plan" {
                    return Err(us("Plans require object rows"));
                }
                if !(1..=366).contains(&days) || !(1..=100).contains(&limit) || offset > 1_000_000 {
                    return Err(us("Limit 1–100, days 1–366, offset up to 1000000"));
                }
                let view = view.as_str();
                if view == "preview" {
                    if course.is_some() || offset != 0 {
                        return Err(us(
                            "Preview is the first cross-course page. Use due for a scoped list.",
                        ));
                    }
                    return self.preview(days, limit);
                }
                if !matches!(
                    view,
                    "brief"
                        | "due"
                        | "search"
                        | "plan"
                        | "missing"
                        | "grades"
                        | "changes"
                        | "undated"
                ) {
                    return Err(us("Unsupported view"));
                }
                let q = query.unwrap_or_default();
                if view == "search" && (q.trim().is_empty() || q.len() > 256) {
                    return Err(us("Search requires a query up to 256 bytes"));
                }
                if view == "search" && remote {
                    let v = find(&mut self.x, &q, vec![], course, offset + limit)?;
                    let mut out = rjv(
                        &v,
                        &O {
                            f: F::Json,
                            fl: vec![],
                            b: usize::MAX,
                        },
                    );
                    if let Some(rows) = out["results"].as_array_mut() {
                        rows.drain(..offset.min(rows.len()));
                    }
                    out["untrusted_content"] = json!(true);
                    return Ok(out);
                }
                let src: &[Src] = match view {
                    "brief" => &[Src::Courses, Src::Work, Src::Planner, Src::Ann, Src::Inbox],
                    "changes" => &[Src::Courses, Src::Work, Src::Ann],
                    "grades" => &[Src::Courses],
                    "search" => WORK,
                    _ => &[Src::Courses, Src::Work, Src::Planner],
                };
                self.x.light = view != "changes";
                self.load(src)?;
                let co = rcid(&self.x, &course)?;
                let s = &self.x.s;
                let allowed = |i: &str| co.as_deref().is_none_or(|x| x == i);
                if view == "grades" {
                    let list:Vec<_>=s.cs.iter().filter(|c|allowed(&c.id)).map(|c|{
                        if c.hide{json!({"ref":f!("c{}",c.id),"course":c.lab(),"hidden":true})}
                        else{json!({"ref":f!("c{}",c.id),"course":c.lab(),"score":c.score,"grade":c.grade})}
                    }).collect();
                    return Ok(self.wrap(src, paged(list, offset, limit), vec![]));
                }
                if view == "changes" {
                    let list:Vec<_>=s.ch.iter().rev().filter(|c|allowed(&c.c)).map(|c|json!({"seq":c.seq,"ref":c.r,"course":lab(s,&c.c),"change":c.w,"at":c.at})).collect();
                    let mut page = paged(list, offset, limit);
                    page["through"] = json!(s.seq);
                    page["oldest_retained"] = json!(s.ch.first().map(|c| c.seq));
                    return Ok(self.wrap(src, page, vec![]));
                }
                let n = now();
                let end = day_end(n, &self.x.tz(), days as i64)?;
                let index = &mut self.index;
                let mut hits: Vec<usize> = match view {
                    "search" => {
                        let query = q.trim().to_lowercase();
                        if index.queries.len() >= 32 {
                            index.queries.clear()
                        }
                        let ids = index.queries.entry(query.clone()).or_insert_with(|| {
                            let tokens = tk(&query);
                            let mut found: Vec<_> = index
                                .titles
                                .iter()
                                .enumerate()
                                .filter_map(|(i, t)| {
                                    if tokens.is_empty() {
                                        return None;
                                    }
                                    scr(&tokens, t).map(|score| {
                                        (
                                            std::cmp::Reverse(
                                                score + usize::from(t == &query) * 50,
                                            ),
                                            i,
                                        )
                                    })
                                })
                                .collect();
                            found.sort_unstable();
                            found.into_iter().map(|(_, i)| i).collect()
                        });
                        ids.iter()
                            .copied()
                            .filter(|&i| allowed(&s.w[i].c))
                            .collect()
                    }
                    "undated" => index
                        .undated
                        .iter()
                        .copied()
                        .filter(|&i| allowed(&s.w[i].c))
                        .collect(),
                    "missing" => {
                        s.w.iter()
                            .enumerate()
                            .filter_map(|(i, w)| (allowed(&w.c) && missing(w, n)).then_some(i))
                            .collect()
                    }
                    _ => {
                        let start = index.due.partition_point(|(d, _)| *d < n);
                        let stop = index.due.partition_point(|(d, _)| *d < end);
                        index.due[start..stop]
                            .iter()
                            .filter_map(|&(_, i)| {
                                let w = &s.w[i];
                                (allowed(&w.c) && pending(w, n)).then_some(i)
                            })
                            .collect()
                    }
                };
                if view == "plan" {
                    hits.sort_by_key(|&i| {
                        let w = &s.w[i];
                        dts(w)
                            .into_iter()
                            .chain(w.lock.as_deref().and_then(pt))
                            .min()
                    });
                }
                let mut out =
                    json!({"view":view,"total":hits.len(),"more":hits.len()>offset+limit});
                if view == "search" {
                    out["scope"] = json!("assignment titles")
                }
                if matches!(view, "due" | "brief" | "plan") {
                    out["until_exclusive"] = json!(end.to_string());
                }
                let mut rows: Vec<_> = hits
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(|&i| row(s, &s.w[i], n))
                    .collect();
                if view == "plan" {
                    let mut start = n;
                    let stop = n
                        .checked_add(jiff::SignedDuration::from_mins(i64::from(
                            minutes.unwrap_or(90),
                        )))
                        .unwrap_or(n);
                    for row in &mut rows {
                        let Some(&length) = row["ref"].as_str().and_then(|r| effort.get(r)) else {
                            row["schedule"] = json!("estimate_required");
                            continue;
                        };
                        let available = row["unlock"]
                            .as_str()
                            .and_then(pt)
                            .map_or(start, |t| t.max(start));
                        let finish = available
                            .checked_add(jiff::SignedDuration::from_mins(i64::from(length)))
                            .unwrap_or(stop);
                        let deadline = row["effective_end"].as_str().and_then(pt).unwrap_or(stop);
                        if finish > stop.min(deadline) {
                            row["schedule"] = json!("does_not_fit");
                            continue;
                        }
                        row["schedule"] =
                            json!({"start":available.to_string(),"finish":finish.to_string()});
                        start = finish
                    }
                    out["strategy"] = json!("earliest close or due, user estimates, current page");
                }
                if columns {
                    let keys = [
                        "ref",
                        "course",
                        "title",
                        "due",
                        "lock",
                        "unlock",
                        "state",
                        "hand_in",
                        "missing",
                        "planner_done",
                        "effective_end",
                    ];
                    rows = rows
                        .iter()
                        .map(|r| J::Array(keys.iter().map(|k| r[*k].clone()).collect()))
                        .collect();
                    out["columns"] = json!(keys);
                }
                out["items"] = J::Array(rows);
                if view == "brief" {
                    let count = s.w.iter().filter(|w| allowed(&w.c) && missing(w, n));
                    out["missing_total"] = json!(count.clone().count());
                    out["missing"] = J::Array(count.take(5).map(|w| row(s, w, n)).collect());
                    out["undated_total"] = json!(
                        index
                            .undated
                            .iter()
                            .filter(|&&i| allowed(&s.w[i].c))
                            .count()
                    );
                    out["announcements"] = J::Array(
                        s.an.iter()
                            .filter(|a| allowed(&a.c))
                            .take(4)
                            .map(|a| json!({"ref":f!("n{}",a.id),"title":a.t,"course":lab(s,&a.c)}))
                            .collect(),
                    );
                    out["planner"] = J::Array(
                        s.td.iter()
                            .filter(|t| {
                                !t.done
                                    && t.c.as_deref().is_none_or(allowed)
                                    && t.due
                                        .as_deref()
                                        .and_then(pt)
                                        .is_some_and(|d| d >= n && d < end)
                            })
                            .take(5)
                            .map(|t| json!({"ref":t.r,"title":t.t,"due":t.due}))
                            .collect(),
                    );
                    out["unread"] = json!(s.ib);
                }
                Ok(self.wrap(src, out, vec![]))
            }
        }
    }
    fn preview(&mut self, days: u16, limit: usize) -> R<J> {
        self.x.ensure(&[Src::User])?;
        let id = self
            .x
            .s
            .u
            .as_ref()
            .ok_or_else(|| ar("Missing identity"))?
            .id
            .clone();
        let start = now();
        let end = day_end(start, &self.x.tz(), days.into())?;
        let c = self.x.cl()?;
        let data = c.memo.read(&f!("preview/{end}/{limit}"), || {
            c.gq(
                include_str!("preview.graphql"),
                json!({"self":id,"start":start.to_string(),"end":end.to_string(),"limit":limit}),
            )
        })?;
        let user = vg(&data, "data.legacyNode")
            .ok_or_else(|| e(K::Un, "Preview unavailable. Use focus due."))?;
        if vs(user, "_id") != Some(id) || !va(&data, "errors").is_empty() {
            return Err(e(K::Un, "Preview incomplete. Use focus due."));
        }
        let items = vg(user, "courseWorkSubmissionsConnection.nodes")
            .and_then(J::as_array)
            .ok_or_else(|| e(K::Un, "Preview unsupported. Use focus due."))?;
        let age = (ns() - c.memo.oldest.load(Relaxed)).max(0);
        let mut rows = vec![];
        for node in items {
            let a = &node["assignment"];
            let due = vs(node, "cachedDueDate").or_else(|| vs(a, "dueAt"));
            if due
                .as_deref()
                .and_then(pt)
                .is_some_and(|d| d < start || d >= end)
            {
                continue;
            }
            if let Some(id) = vs(a, "_id") {
                rows.push(json!({"ref":f!("a{id}"),"title":a["name"],"course":a["course"]["name"],"due":due,"hand_in":a["submissionTypes"]}))
            }
        }
        Ok(self.wrap(&[Src::User],json!({"preview_age_s":age,"items":rows,"more":vb(user,"courseWorkSubmissionsConnection.pageInfo.hasNextPage"),"next":"focus due"}),vec!["Dashboard preview only. Some assignments may be omitted.".into()]))
    }
    fn open(&mut self, refs: Vec<X>, course: Option<X>, need: Option<Vec<X>>) -> R<J> {
        if refs.is_empty() || refs.len() > 12 {
            return Err(us("Open 1–12 assignments"));
        }
        let need = need.unwrap_or_else(|| vec!["full".into()]);
        if need.is_empty()
            || need.iter().any(|k| {
                !matches!(
                    k.as_str(),
                    "full" | "prompt" | "rubric" | "feedback" | "materials"
                )
            })
        {
            return Err(us("Unknown section"));
        }
        let wants = |k: &str| need.iter().any(|s| s == "full" || s == k);
        let exact = course.is_none()
            && refs.iter().all(|r| {
                r.strip_prefix('a')
                    .is_some_and(|id| self.x.s.w.iter().any(|w| w.id == id))
            });
        if exact && !self.x.stale(Src::Courses) && self.x.fr != Fr::Off {
            self.index.sync(&self.x.s);
        } else {
            self.load(WORK)?
        }
        let co = rcid(&self.x, &course)?;
        let ids: Vec<_> = refs
            .iter()
            .map(|q| self.index.resolve(&self.x.s, q, co.as_deref()))
            .collect::<R<_>>()?;
        let mut gaps = vec![];
        let mut list = vec![];
        let zone = self.x.tz();
        for i in ids {
            let (course, id) = {
                let w = &self.x.s.w[i];
                (w.c.clone(), w.id.clone())
            };
            let result = asg(self.x.cl()?, &course, &id, wants("feedback"));
            let mut v = V::new("open");
            let mut title = None;
            match result {
                Ok(item) => {
                    if let It::A(_, a, _) = &item {
                        title = vs(a, "name")
                    }
                    ri(item, &mut v, &self.x.s, &zone, true)
                }
                Err(e) if matches!(e.k, K::Ai | K::Ar) => return Err(e),
                Err(e) => {
                    gaps.push(f!("a{id}: {}", e.k.n()));
                    list.push(json!({"ref":f!("a{id}"),"error":e.k.n()}));
                    continue;
                }
            }
            if !wants("feedback") {
                v.gaps.clear()
            }
            gaps.extend(v.gaps.iter().map(|g| f!("a{id}: {g}")));
            let mut packet = rjv(
                &v,
                &O {
                    f: F::Json,
                    fl: vec![],
                    b: usize::MAX,
                },
            );
            packet
                .as_object_mut()
                .unwrap()
                .retain(|k, _| match k.as_str() {
                    "item" => true,
                    "instructions" => wants("prompt"),
                    "links" => wants("materials"),
                    "rubric" => wants("rubric"),
                    "feedback" => wants("feedback"),
                    _ => false,
                });
            packet["title"] = json!(title);
            list.push(packet)
        }
        let mut out = self.wrap(WORK, json!({"items":list}), gaps);
        if let Some(c) = &self.x.cl {
            out["age_s"]["detail"] = json!((ns() - c.memo.oldest.load(Relaxed)).max(0))
        }
        Ok(out)
    }
    fn verify(&mut self, target: &str, check: &str, file: Option<X>, attempt: Option<u32>) -> R<J> {
        if !matches!(
            check,
            "receipt" | "deadline" | "attempts" | "grade" | "availability"
        ) {
            return Err(us("Unknown verification"));
        }
        if !target.strip_prefix('a').is_some_and(isid) {
            return Err(us("Verification requires an exact assignment reference"));
        }
        // Only the mapping needs to be cached. Live evidence always bypasses the memo.
        if !self.x.s.w.iter().any(|w| w.id == target[1..]) {
            self.load(WORK)?
        } else {
            self.index.sync(&self.x.s)
        }
        let i = self.index.resolve(&self.x.s, target, None)?;
        let w = &self.x.s.w[i];
        let path = f!("/api/v1/courses/{}/assignments/{}", w.c, w.id);
        let uid = self.x.s.u.as_ref().map(|u| u.id.clone());
        let c = self.x.cl()?;
        let mut o = json!({"ok":true,"complete":true,"ref":target,"check":check,"source":"live","untrusted_content":true});
        if matches!(check, "deadline" | "attempts" | "availability") {
            let a = c.get(
                &path,
                &qs([("include[]", "submission"), ("include[]", "can_submit")]),
            )?;
            if vs(&a, "id").as_deref() != Some(&target[1..]) {
                return Err(e(K::Un, "Mismatched assignment"));
            }
            for key in [
                "due_at",
                "lock_at",
                "unlock_at",
                "locked_for_user",
                "allowed_attempts",
                "submission_types",
            ] {
                o[key] = a[key].clone()
            }
            o["used"] = a["submission"]["attempt"].clone();
            o["can_submit"] = a["can_submit"].clone();
            o["complete"] = json!(match check {
                "deadline" => a.get("due_at").is_some(),
                "attempts" => o["used"].is_number() && o["allowed_attempts"].is_number(),
                _ => o["locked_for_user"].is_boolean() && o["can_submit"].is_boolean(),
            });
        } else {
            let s = c.get(&f!("{path}/submissions/self"), &[])?;
            if vs(&s, "assignment_id").is_some_and(|v| v != target[1..])
                || vs(&s, "user_id").is_some_and(|v| Some(v) != uid)
            {
                return Err(e(K::Un, "Mismatched submission"));
            }
            if check == "grade" {
                if vs(&s, "posted_at").is_some() && !vb(&s, "gradeHidden") {
                    o["score"] = s["score"].clone();
                    o["grade"] = s["grade"].clone();
                    o["complete"] = json!(!o["score"].is_null() || !o["grade"].is_null())
                } else {
                    o["complete"] = json!(false);
                    o["status"] = json!("hidden_or_unavailable")
                }
            } else {
                let files: Vec<_> = va(&s, "attachments")
                    .iter()
                    .filter_map(|a| vs(a, "id").map(|id| f!("f{id}")))
                    .collect();
                let matches = matches!(
                    vs(&s, "workflow_state").as_deref(),
                    Some("submitted" | "graded" | "pending_review")
                ) && vs(&s, "submitted_at").as_deref().and_then(pt).is_some()
                    && attempt.is_none_or(|i| Some(i as u64) == s["attempt"].as_u64())
                    && file.is_none_or(|f| files.contains(&f));
                o["files"] = json!(files);
                o["attempt"] = s["attempt"].clone();
                o["submitted_at"] = s["submitted_at"].clone();
                o["state"] = s["workflow_state"].clone();
                o["status"] = json!(if matches { "confirmed" } else { "unverified" });
                o["complete"] = json!(matches);
            }
        }
        o["as_of"] = json!(now().to_string());
        Ok(o)
    }
}

struct Wire {
    from: Ts,
    until: Ts,
    key: Vec<u8>,
    bytes: std::sync::Arc<[u8]>,
}
fn encode(value: &J) -> std::sync::Arc<[u8]> {
    let mut bytes = serde_json::to_vec(value).unwrap();
    bytes.push(10);
    bytes.into()
}
fn paged(mut list: Vec<J>, offset: usize, limit: usize) -> J {
    let n = list.len();
    list.truncate(offset + limit);
    list.drain(..offset.min(list.len()));
    json!({"items":list,"total":n,"more":n>offset+limit})
}
fn row(s: &Sn, w: &W, n: Ts) -> J {
    let deadline = dts(w)
        .into_iter()
        .chain(w.lock.as_deref().and_then(pt))
        .min();
    let mut v = json!({"ref":f!("a{}",w.id),"course":lab(s,&w.c),"title":w.t,"due":w.due,"state":st(w,n).l(),"hand_in":w.ty});
    if let Some(t) = &w.lock {
        v["lock"] = json!(t)
    }
    if let Some(t) = &w.unlock {
        v["unlock"] = json!(t)
    }
    if w.done {
        v["planner_done"] = json!(true)
    }
    if w.s.as_ref().is_some_and(|s| s.miss) {
        v["missing"] = json!(true)
    }
    if let Some(d) = deadline {
        v["effective_end"] = json!(d.to_string())
    }
    v
}
fn error(err: E) -> J {
    let mut v = json!({"ok":false,"complete":false,"error":err.k.n(),"message":err.m,"retryable":err.k.r(),"candidates":err.c});
    sv(&mut v);
    v
}
pub(crate) fn session(x: Cx) -> R<X> {
    let mut engine = Engine::from_context(x);
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if input
            .by_ref()
            .take((MAX_FRAME + 1) as u64)
            .read_until(b'\n', &mut buf)?
            == 0
        {
            break;
        }
        if buf.len() > MAX_FRAME {
            writeln!(output, "{}", error(us("Frame too large")))?;
            break;
        }
        output.write_all(&engine.read_line(&buf))?;
        output.flush()?;
    }
    Ok(X::new())
}
