fn vg<'a>(v: &'a J, p: &str) -> Option<&'a J> {
    p.split('|').find_map(|p| {
        p.split('.')
            .try_fold(v, |v, k| v.get(k))
            .filter(|v| !v.is_null())
    })
}
fn vs(v: &J, p: &str) -> Option<X> {
    match vg(v, p)? {
        J::String(s) => Some(s.clone()),
        J::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
fn vf(v: &J, p: &str) -> Option<f64> {
    vg(v, p)?.as_f64()
}
fn vb(v: &J, p: &str) -> bool {
    vg(v, p).and_then(J::as_bool) == Some(true)
}
fn vu(v: &J, p: &str) -> u32 {
    vg(v, p).and_then(J::as_u64).unwrap_or(0) as u32
}
fn va<'a>(v: &'a J, p: &str) -> &'a [J] {
    vg(v, p).and_then(J::as_array).map_or(&[], |a| a)
}
fn cut(t: &str, m: usize) -> X {
    if t.chars().count() <= m {
        t.into()
    } else {
        t.chars().take(m).chain(['…']).collect()
    }
}
type Jb<'a, T> = Box<dyn FnOnce() -> T + Send + 'a>;
fn par<'a, T: Send>(n: usize, j: Vec<Jb<'a, T>>) -> Vec<T> {
    let q = Mutex::new(j.into_iter().enumerate().collect::<Vec<_>>());
    let r = Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..n.max(1) {
            s.spawn(|| {
                while let Some((i, f)) = {
                    let x = q.lock().unwrap().pop();
                    x
                } {
                    let v = f();
                    r.lock().unwrap().push((i, v))
                }
            });
        }
    });
    let mut r = r.into_inner().unwrap();
    r.sort_by_key(|x| x.0);
    r.into_iter().map(|x| x.1).collect()
}
struct Cl {
    subject: std::sync::OnceLock<X>,
    budget: std::sync::Arc<traffic::Budget>,
    memo: cache::Memo,
    cost_milli: std::sync::atomic::AtomicU64,

    ag: ureq::Agent,
    b: url::Url,
    tk: String,
    rem: Mutex<Option<f64>>,
    n: AtomicU32,
    tr: bool,
}
struct Rs {
    st: u16,
    et: Option<X>,
    nx: Option<X>,
    bd: Vec<u8>,
}
type Q<'a> = &'a [(&'a str, X)];
fn dj(b: &[u8]) -> R<J> {
    serde_json::from_slice(b).map_err(|x| e(K::Un, f!("Canvas returned unreadable data ({x}).")))
}
fn nbk() -> E {
    e(K::Nb,"Network blocked by the agent sandbox.").fx("User approves running `canvas` outside the sandbox, or runs `canvas integrate codex` once. --offline uses saved data.")
}
fn te(x: ureq::Error) -> E {
    let t = x.to_string();
    e(
        K::Un,
        f!(
            "Canvas {} ({t}).",
            if t.to_ascii_lowercase().contains("timeout") {
                "timed out"
            } else {
                "unreachable"
            }
        ),
    )
    .fx("Check the connection and retry; --offline uses saved data.")
}
fn se(s: u16, b: &[u8], wa: &str) -> E {
    let t = X::from_utf8_lossy(&b[..b.len().min(4096)]).to_ascii_lowercase();
    let d = serde_json::from_slice::<J>(b)
        .ok()
        .and_then(|v| {
            v.pointer("/errors/0/message")
                .or(v.get("message"))
                .and_then(J::as_str)
                .map(sc)
        })
        .unwrap_or(f!("HTTP {s}"));
    let pd = || {
        e(
            K::Pd,
            f!("Canvas doesn't allow this account to see that ({d})."),
        )
    };
    let rl = || e(K::Rl, "Canvas is rate-limiting.").fx("Wait a minute, retry.");
    match s {
        401 if t.contains("\"unauthorized\"") || t.contains("not authorized") => pd(),
        401 if t.contains("unauthenticated")
            || t.contains("access token")
            || wa.to_ascii_lowercase().contains("canvas") =>
        {
            e(K::Ai, "Canvas rejected the saved token (expired/revoked).")
                .fx("User makes a new token in Canvas and runs `canvas auth setup`.")
        }
        429 => rl(),
        403 if t.contains("rate limit exceeded") => rl(),
        401 | 403 => pd(),
        404 => nf(f!("Canvas can't find that ({d}).")),
        400 | 409 | 422 => e(K::Us, f!("Canvas refused ({d}).")),
        500..=599 => e(K::Un, f!("Canvas server problem ({d}).")).fx("Retry shortly."),
        _ => e(K::Un, f!("Canvas answered {s} ({d}).")),
    }
}
fn rts() -> ureq::tls::RootCerts {
    let c: Vec<_> = ev("SSL_CERT_FILE")
        .and_then(|p| std::fs::read(p).ok())
        .map(|b| {
            ureq::tls::parse_pem(&b)
                .filter_map(|i| match i {
                    Ok(ureq::tls::PemItem::Certificate(c)) => Some(c.to_owned()),
                    _ => None,
                })
                .collect()
        })
        .d();
    if c.is_empty() {
        ureq::tls::RootCerts::WebPki
    } else {
        ureq::tls::RootCerts::new_with_certs(&c)
    }
}
impl Cl {
    fn new(b: &str, tk: String) -> R<Cl> {
        Ok(Cl{subject:Default::default(),cost_milli:Default::default(),budget:traffic::Budget::new(4,Du::ZERO),memo:cache::Memo::default(),b:url::Url::parse(b).map_err(|_|us("Saved Canvas address invalid."))?,ag:ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).user_agent(f!("canvas-for-agents/{} (+https://github.com/austinintelligence/Canvas-For-Agents)",env!("CARGO_PKG_VERSION"))).timeout_connect(Some(Du::from_secs(10))).timeout_global(Some(Du::from_secs(60))).tls_config(ureq::tls::TlsConfig::builder().root_certs(rts()).build()).build().new_agent(),tk,rem:Mutex::new(None),n:AtomicU32::new(0),tr:ev("CANVAS_TRACE").is_some()})
    }
    fn conc(&self) -> usize {
        if self.rem.lock().unwrap().is_some_and(|l| l < 300.) {
            1
        } else {
            4
        }
    }
    fn url(&self, p: &str, q: Q) -> R<url::Url> {
        let mut u = self.b.join(p).map_err(|_| it(f!("bad path {p}")))?;
        if !q.is_empty() {
            u.query_pairs_mut()
                .extend_pairs(q.iter().map(|(k, v)| (*k, v.as_str())));
        }
        Ok(u)
    }
    fn so(&self, u: &url::Url) -> bool {
        u.scheme() == self.b.scheme()
            && u.host_str() == self.b.host_str()
            && u.port_or_known_default() == self.b.port_or_known_default()
    }
    fn lo(&self) -> bool {
        lb(self.b.host_str().unwrap_or(""))
    }
    fn rq(&self, m: &str, u: url::Url, b: Option<&[u8]>, et: Option<&str>, rt: u8) -> R<Rs> {
        if !self.so(&u) {
            Err(it("the token never leaves the Canvas origin"))?
        }
        if ev("CODEX_SANDBOX_NETWORK_DISABLED").is_some() {
            Err(nbk())?
        }
        let mut a = 0;
        loop {
            a += 1;
            match self.once(m, &u, b, et) {
                Err(x) if a < 3 && rt > 1 && x.k != K::Rl && x.k.r() => {
                    std::thread::sleep(Du::from_millis(
                        400 * 2u64.pow(a - 1) + u64::from_str_radix(&rh(2), 16).unwrap_or(0) % 300,
                    ))
                }
                r => return r,
            }
        }
    }
    fn once(&self, m: &str, u: &url::Url, b: Option<&[u8]>, et: Option<&str>) -> R<Rs> {
        let _permit = self.budget.enter(self.conc())?;
        let t = Instant::now();
        self.n.fetch_add(1, Relaxed);
        let a = f!("Bearer {}", self.tk);
        let ac = "application/json+canvas-string-ids, application/json";
        let r = if m == "GET" {
            let mut q = self
                .ag
                .get(u.as_str())
                .header("Authorization", &a)
                .header("Accept", ac);
            if let Some(e) = et {
                q = q.header("If-None-Match", e)
            }
            q.call()
        } else {
            (if m == "PUT" {
                self.ag.put(u.as_str())
            } else {
                self.ag.post(u.as_str())
            })
            .header("Authorization", &a)
            .header("Accept", ac)
            .header("Content-Type", "application/json")
            .send(b.d())
        };
        let mut r = r.map_err(te)?;
        let st = r.status().as_u16();
        let h = |n: &str| {
            r.headers()
                .get(n)
                .and_then(|v| v.to_str().ok())
                .map(X::from)
        };
        if let Some(l) = h("x-rate-limit-remaining").and_then(|v| v.trim().parse().ok()) {
            *self.rem.lock().unwrap() = Some(l)
        }
        let cost = h("x-request-cost")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or_default();
        self.cost_milli.fetch_add((cost * 1000.) as u64, Relaxed);
        self.budget.account(
            cost,
            (st == 429).then(|| h("retry-after").and_then(|s| s.parse().ok()).unwrap_or(5)),
        );
        let (et, nx, wa) = (
            h("etag"),
            h("link").and_then(|l| {
                l.split(',').find_map(|p| {
                    let (u, x) = p.split_once(';')?;
                    x.contains("rel=\"next\"")
                        .then(|| u.trim().trim_matches(['<', '>']).into())
                })
            }),
            h("www-authenticate").d(),
        );
        let bd = r
            .body_mut()
            .with_config()
            .limit(48 << 20)
            .read_to_vec()
            .map_err(te)?;
        if self.tr {
            eprintln!(
                "canvas: {m} {} → {st} {}B {}ms",
                u.path(),
                bd.len(),
                t.elapsed().as_millis()
            )
        }
        if st < 300 || st == 304 {
            Ok(Rs { st, et, nx, bd })
        } else {
            Err(se(st, &bd, &wa))
        }
    }
    fn get(&self, p: &str, q: Q) -> R<J> {
        dj(&self.rq("GET", self.url(p, q)?, None, None, 2)?.bd)
    }
    fn gu(&self, u: &url::Url) -> R<J> {
        dj(&self.rq("GET", u.clone(), None, None, 2)?.bd)
    }
    fn pages(
        &self,
        p: &str,
        q: Q,
        cap: usize,
        et: Option<&str>,
    ) -> R<Option<(Vec<J>, bool, Option<X>)>> {
        let mut r = self.rq("GET", self.url(p, q)?, None, et, 2)?;
        if r.st == 304 {
            return Ok(None);
        }
        let et = if r.nx.is_some() { None } else { r.et.clone() };
        let mut it = vec![];
        let mut seen = S::new();
        loop {
            if let J::Array(a) = dj(&r.bd)? {
                it.extend(a)
            } else {
                return Err(e(K::Un, "Expected a list from Canvas"));
            }
            if it.len() >= cap {
                let m = r.nx.is_some() || it.len() > cap;
                it.truncate(cap);
                return Ok(Some((it, m, et)));
            }
            let Some(n) = r.nx.as_deref().map(url::Url::parse) else {
                break;
            };
            let n = n.map_err(|_| e(K::Un, "Malformed pagination link"))?;
            if !self.so(&n)
                || !n.path().starts_with("/api/v1/")
                || !seen.insert(n.clone())
                || seen.len() > 256
            {
                return Err(e(K::Un, "Invalid or repeated pagination link"));
            }
            r = self.rq("GET", n, None, None, 2)?
        }
        Ok(Some((it, false, et)))
    }
    fn all(&self, p: &str, q: Q, cap: usize) -> R<(Vec<J>, bool)> {
        let (v, m, _) = self.pages(p, q, cap, None)?.d();
        if m && cap != 20 {
            return Err(e(K::Un, "Canvas list exceeded the safety limit"));
        }
        Ok((v, m))
    }
    fn gq(&self, q: &str, v: J) -> R<J> {
        dj(&self
            .rq(
                "POST",
                self.url("/api/graphql", &[])?,
                Some(&serde_json::to_vec(&json!({"query":q,"variables":v}))?),
                None,
                1,
            )?
            .bd)
    }
    fn wr(&self, m: &str, p: &str, b: &J) -> R<J> {
        let u = self.url(p, &[])?;
        let r = self.rq(m, u, Some(&serde_json::to_vec(b)?), None, 0)?;
        if r.bd.is_empty() {
            Ok(J::Null)
        } else {
            dj(&r.bd)
        }
    }
    fn dl(&self, s: &url::Url, d: &Path) -> R<u64> {
        let mut u = s.clone();
        for _ in 0..6 {
            let same = self.so(&u);
            if !same {
                tu(&u, self.lo())?
            }
            let mut q = self
                .ag
                .get(u.as_str())
                .config()
                .timeout_global(Some(Du::from_secs(1800)))
                .build();
            if same {
                q = q.header("Authorization", &f!("Bearer {}", self.tk))
            }
            self.n.fetch_add(1, Relaxed);
            let mut r = q.call().map_err(te)?;
            let st = r.status().as_u16();
            if (300..400).contains(&st) {
                let l = r
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| e(K::Un, "File redirect without destination."))?;
                u = u.join(l).map_err(|_| e(K::Un, "Invalid file redirect."))?;
                continue;
            }
            if st >= 300 {
                Err(se(
                    st,
                    &r.body_mut().with_config().limit(65536).read_to_vec().d(),
                    "",
                ))?
            }
            let p = d.with_extension(f!("partial-{}", rh(4)));
            let mut f = fs::File::create_new(&p)?;
            let c = std::io::copy(
                &mut r.body_mut().with_config().limit(1 << 30).reader(),
                &mut f,
            );
            drop(f);
            return match c {
                Ok(n) => {
                    let publish = fs::hard_link(&p, d);
                    let _ = fs::remove_file(&p);
                    publish?;
                    Ok(n)
                }
                Err(x) => {
                    let _ = fs::remove_file(&p);
                    Err(e(K::Un, f!("Download interrupted ({x}).")))
                }
            };
        }
        Err(e(K::Un, "Too many download redirects."))
    }
    fn up(&self, u: &url::Url, ct: &str, b: Vec<u8>) -> R<(u16, Option<X>, Vec<u8>)> {
        tu(u, self.lo())?;
        let mut r = self
            .ag
            .post(u.as_str())
            .config()
            .timeout_global(Some(Du::from_secs(1800)))
            .build()
            .header("Content-Type", ct)
            .send(&b[..])
            .map_err(te)?;
        let l = r
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(X::from);
        Ok((
            r.status().as_u16(),
            l,
            r.body_mut().with_config().limit(48 << 20).read_to_vec().d(),
        ))
    }
}
