const APP: &str = "canvas-for-agents";
fn ev(n: &str) -> Option<X> {
    env::var(n).ok().filter(|v| !v.trim().is_empty())
}
fn fl(n: &str) -> bool {
    ev(n).is_some_and(|v| matches!(v.trim(), "1" | "true" | "yes" | "on"))
}
fn ro() -> bool {
    fl("CANVAS_READ_ONLY")
}
#[derive(Clone, Default, De, Se)]
#[serde(default)]
struct Cfg {
    profiles: M<X, Pr>,
    default_profile: Option<X>,
}
#[derive(Clone, Debug, Default, De, Se)]
#[serde(default)]
struct Pr {
    name: String,
    base_url: String,
    user: Option<X>,
    timezone: Option<X>,
    aliases: M<X, X>,
    writes: bool,
}
#[derive(Clone, Debug)]
struct Ac {
    p: Pr,
    et: Option<X>,
}
impl Ac {
    fn tok(&self) -> R<X> {
        if let Some(t) = &self.et {
            return Ok(t.clone());
        }
        cr(&self.p.name)?.ok_or_else(|| ar(f!("No token saved for profile \"{}\".", self.p.name)))
    }
    fn wr(&self) -> bool {
        !ro()
            && if self.et.is_some() {
                fl("CANVAS_ALLOW_WRITES")
            } else {
                self.p.writes && ev("CANVAS_TOKEN_COMMAND").is_none()
            }
    }
}
fn dirs() -> Option<(P, P)> {
    if let Some(h) = ev("CANVAS_HOME").map(P::from) {
        return Some((h.join("config"), h.join("state")));
    }
    if cfg!(windows) {
        let r = P::from(ev("APPDATA")?);
        let l = ev("LOCALAPPDATA").map(P::from).unwrap_or(r.clone());
        return Some((r.join(APP), l.join(APP).join("state")));
    }
    #[allow(deprecated)]
    let h = env::home_dir()?;
    let x = |v: &str, f: &str| {
        ev(v)
            .map(P::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| h.join(f))
            .join(APP)
    };
    Some((
        x("XDG_CONFIG_HOME", ".config"),
        x("XDG_STATE_HOME", ".local/state"),
    ))
}
fn sdir(p: &str) -> Option<P> {
    dirs().map(|d| d.1.join(sn(p)))
}
fn fdir(p: &str) -> P {
    env::temp_dir()
        .join(f!(
            "{APP}-{}",
            sn(&env::var("USER")
                .or(env::var("USERNAME"))
                .unwrap_or("user".into()))
        ))
        .join(sn(p))
}
fn sn(r: &str) -> X {
    let c: String = r
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if c.is_empty() || c != r || c.len() > 80 {
        f!("profile-{}", sh(r.as_bytes()))
    } else {
        c
    }
}
fn cp(n: &str) -> Option<P> {
    dirs().map(|d| d.0.join(n))
}
fn rjs<T: Default + for<'a> De<'a>>(p: &Path, fix: &str) -> R<T> {
    match fs::read_to_string(p) {
        Ok(t) => {
            rs(p, 0o600);
            serde_json::from_str(&t)
                .map_err(|_| e(K::Us, f!("{} is not valid JSON.", p.display())).fx(fix))
        }
        Err(x) if x.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(x) => Err(x.into()),
    }
}
fn lf() -> R<Cfg> {
    cp("profiles.json").map_or(Ok(Cfg::default()), |p| {
        rjs(&p, "Fix or delete it, then `canvas auth setup`.")
    })
}
fn sf(f: &Cfg) -> R<()> {
    wo(
        &cp("profiles.json").ok_or_else(|| it("No config folder."))?,
        &serde_json::to_vec_pretty(f)?,
    )
}
fn wo(p: &Path, b: &[u8]) -> R<()> {
    let d = p.parent().ok_or_else(|| it("path has no folder"))?;
    fs::create_dir_all(d)?;
    rs(d, 0o700);
    let t = p.with_extension(f!("tmp-{}", rh(6)));
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let r = o
        .open(&t)
        .and_then(|mut h| {
            h.write_all(b)?;
            h.sync_all()
        })
        .and_then(|_| fs::rename(&t, p));
    if let Err(x) = r {
        let _ = fs::remove_file(&t);
        Err(x)?
    }
    Ok(())
}
#[allow(unused_variables)]
fn rs(p: &Path, m: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(p, fs::Permissions::from_mode(m));
    }
}
fn sp(p: &Path) -> R<P> {
    let a = fs::canonicalize(p).map_err(|_| us(f!("{} does not exist.", p.display())))?;
    let h = a.components().any(
        |c| matches!(c,std::path::Component::Normal(n)if n.to_string_lossy().starts_with('.')),
    );
    let i = dirs()
        .map(|d| [d.0, d.1])
        .into_iter()
        .flatten()
        .chain([env::temp_dir().join(APP)])
        .filter_map(|d| fs::canonicalize(d).ok())
        .any(|d| a.starts_with(d))
        || a.to_string_lossy().contains(APP);
    if h || i {
        Err(e(
            K::Pd,
            f!(
                "{} is private (hidden or Canvas-for-Agents file); not sent.",
                p.display()
            ),
        )
        .fx("Copy the content to a normal project file."))?
    }
    Ok(a)
}
fn nb(r: &str) -> R<X> {
    let bad = || {
        e(
            K::Us,
            "Enter the full Canvas address, e.g. https://school.instructure.com.",
        )
    };
    let r = r.trim();
    let r = if r.contains("://") {
        r.into()
    } else {
        f!("https://{r}")
    };
    let mut u = url::Url::parse(&r).map_err(|_| bad())?;
    if !u.username().is_empty() || u.password().is_some() {
        Err(e(
            K::Us,
            "Canvas addresses can't include a username or password.",
        ))?
    }
    if u.scheme() != "https" && !(u.scheme() == "http" && lb(u.host_str().unwrap_or(""))) {
        Err(e(K::Us, "Canvas needs an https address."))?
    }
    if u.host_str().is_none() {
        Err(bad())?
    }
    u.set_query(None);
    u.set_fragment(None);
    u.set_path("");
    Ok(u.to_string().trim_end_matches('/').into())
}
fn lb(h: &str) -> bool {
    let h = h.trim_start_matches('[').trim_end_matches(']');
    h.eq_ignore_ascii_case("localhost") || h.parse::<IpAddr>().is_ok_and(|a| a.is_loopback())
}
fn la(q: Option<&str>) -> R<Ac> {
    if q.is_none()
        && let Some(b) = ev("CANVAS_BASE_URL")
    {
        let b = nb(&b)?;
        let t = ev("CANVAS_ACCESS_TOKEN")
            .ok_or_else(|| ar("CANVAS_BASE_URL set but CANVAS_ACCESS_TOKEN missing."))?;
        let n = ev("CANVAS_PROFILE").unwrap_or("environment".into());
        let mut p = Pr::default();
        p.name = n;
        p.base_url = b;
        return Ok(Ac { p, et: Some(t) });
    }
    let f = lf()?;
    let n = q
        .map(Into::into)
        .or_else(|| ev("CANVAS_PROFILE"))
        .or(f.default_profile.clone())
        .or_else(|| f.profiles.keys().next().cloned())
        .ok_or_else(|| ar("Canvas is not set up yet."))?;
    let mut p = f
        .profiles
        .get(&n)
        .cloned()
        .ok_or_else(|| ar(f!("Profile \"{n}\" is not saved.")))?;
    p.base_url = nb(&p.base_url)?;
    Ok(Ac { p, et: None })
}
fn up(n: &str, c: impl FnOnce(&mut Pr)) -> R<()> {
    let mut f = lf()?;
    c(f.profiles
        .get_mut(n)
        .ok_or_else(|| nf(f!("No profile \"{n}\".")))?);
    sf(&f)
}
#[derive(Default, De, Se)]
#[serde(default)]
struct Cr {
    tokens: M<X, X>,
}
const CRF: &str = "Remove it and run `canvas auth setup`.";
fn cr(n: &str) -> R<Option<X>> {
    if let Some(c) = ev("CANVAS_TOKEN_COMMAND") {
        return tc(&c, n, 30000).map(Some);
    }
    let Some(p) = cp("credentials.json") else {
        return Ok(None);
    };
    Ok(rjs::<Cr>(&p, CRF)?
        .tokens
        .remove(n)
        .filter(|t| !t.trim().is_empty()))
}
fn cw(n: &str, t: Option<&str>) -> R<()> {
    let Some(p) = cp("credentials.json") else {
        return if t.is_some() {
            Err(it("No config folder."))
        } else {
            Ok(())
        };
    };
    let mut f = match rjs::<Cr>(&p, CRF) {
        Err(x) if x.k == K::Us => {
            let _ = fs::rename(&p, p.with_extension("json.bak"));
            Cr::default()
        }
        o => o?,
    };
    if match t {
        Some(t) => {
            f.tokens.insert(n.into(), t.into());
            true
        }
        None => f.tokens.remove(n).is_some(),
    } {
        wo(&p, &serde_json::to_vec_pretty(&f)?)?
    }
    Ok(())
}
fn csrc(n: &str) -> &'static str {
    if ev("CANVAS_TOKEN_COMMAND").is_some() {
        "CANVAS_TOKEN_COMMAND"
    } else if cp("credentials.json")
        .and_then(|p| rjs::<Cr>(&p, CRF).ok())
        .is_some_and(|f| f.tokens.contains_key(n))
    {
        "credentials file"
    } else {
        "missing"
    }
}
fn tc(c: &str, n: &str, ms: u64) -> R<X> {
    use std::process::{Command, Stdio};
    let er = |m: String| e(K::Ar, m);
    #[cfg(windows)]
    let mut p = {
        use std::os::windows::process::CommandExt;
        let mut p = Command::new("cmd");
        p.arg("/C").raw_arg(c);
        p
    };
    #[cfg(not(windows))]
    let mut p = {
        let mut p = Command::new("sh");
        p.args(["-c", c]);
        p
    };
    let mut ch = p
        .env("CANVAS_PROFILE_NAME", n)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|x| er(f!("CANVAS_TOKEN_COMMAND could not start: {x}")))?;
    let mut o = ch
        .stdout
        .take()
        .ok_or_else(|| er("CANVAS_TOKEN_COMMAND: no output.".into()))?;
    let rd = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = o.read_to_end(&mut b);
        b
    });
    let dl = Instant::now() + Du::from_millis(ms);
    let st = loop {
        match ch.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() >= dl => {
                let _ = ch.kill();
                let _ = ch.wait();
                Err(er(f!(
                    "CANVAS_TOKEN_COMMAND did not finish in {}s. Unlock the password manager or fix the command.",
                    ms / 1000
                )))?
            }
            Ok(None) => std::thread::sleep(Du::from_millis(25)),
            Err(x) => Err(er(f!("CANVAS_TOKEN_COMMAND wait failed: {x}")))?,
        }
    };
    let b = rd.join().d();
    if !st.success() {
        Err(er(f!("CANVAS_TOKEN_COMMAND failed ({st}).")))?
    }
    X::from_utf8(b)
        .map_err(|_| er("CANVAS_TOKEN_COMMAND printed non-text.".into()))?
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(Into::into)
        .ok_or_else(|| er("CANVAS_TOKEN_COMMAND printed nothing.".into()))
}
fn auth(c: Au) -> R<X> {
    let d = |p: Option<X>| p.unwrap_or("default".into());
    match c {
        Au::Setup { profile, no_open } => setup(d(profile), no_open),
        Au::Login { profile, url } => {
            let b = nb(&url)?;
            let t = if std::io::stdin().is_terminal() {
                rpassword::prompt_password("Canvas access token (hidden): ")?
            } else {
                let mut s = X::new();
                std::io::stdin().read_to_string(&mut s)?;
                s.lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("")
                    .into()
            };
            conn(d(profile), b, t.trim().into())
        }
        Au::Status => {
            let a = match la(None) {
                Ok(a) => a,
                Err(x) if x.k == K::Ar => {
                    return Ok(f!("Not set up: {}\nRun `canvas auth setup`.\n", x.m));
                }
                Err(x) => Err(x)?,
            };
            let s = if a.et.is_some() {
                "CANVAS_ACCESS_TOKEN"
            } else {
                csrc(&a.p.name)
            };
            Ok(f!(
                "Profile: {}\nCanvas: {}\nUser: {}\nToken: {s}\nWrites: {}\n{}",
                a.p.name,
                a.p.base_url,
                a.p.user.as_deref().unwrap_or("?"),
                if ro() {
                    "off (CANVAS_READ_ONLY)"
                } else if a.wr() {
                    "on"
                } else {
                    "off"
                },
                if s == "missing" {
                    "No token saved. Run `canvas auth setup`.\n"
                } else {
                    ""
                }
            ))
        }
        Au::List => {
            let f = lf()?;
            Ok(if f.profiles.is_empty() {
                "No profiles. Run `canvas auth setup`.\n".into()
            } else {
                f.profiles
                    .values()
                    .map(|p| {
                        f!(
                            "{}{} — {}\n",
                            p.name,
                            if f.default_profile.as_ref() == Some(&p.name) {
                                " (default)"
                            } else {
                                ""
                            },
                            p.base_url
                        )
                    })
                    .collect()
            })
        }
        Au::Use { profile } => {
            let mut f = lf()?;
            if !f.profiles.contains_key(&profile) {
                Err(nf(f!("No profile \"{profile}\".")))?
            }
            f.default_profile = Some(profile.clone());
            sf(&f)?;
            Ok(f!("Using profile \"{profile}\".\n"))
        }
        Au::Logout { profile } => {
            let n = d(profile);
            cw(&n, None)?;
            let mut f = lf()?;
            f.profiles.remove(&n);
            if f.default_profile.as_deref() == Some(n.as_str()) {
                f.default_profile = f.profiles.keys().next().cloned()
            }
            sf(&f)?;
            Sto::open(&n).clear();
            Ok(f!(
                "Removed profile \"{n}\" and its data. Revoke the token in Canvas too.\n"
            ))
        }
    }
}
fn conn(n: String, b: String, t: String) -> R<X> {
    if t.is_empty() {
        Err(us("Empty token."))?
    }
    let u = user(&Cl::new(&b, t.clone())?)?;
    let mut f = lf()?;
    f.profiles.remove(&n);
    f.profiles.insert(
        n.clone(),
        Pr {
            name: n.clone(),
            base_url: b,
            user: Some(u.name.clone()),
            timezone: u.tz,
            aliases: M::new(),
            writes: false,
        },
    );
    f.default_profile = Some(n.clone());
    sf(&f)?;
    cw(&n, Some(&t))?;
    Sto::open(&n).clear();
    Ok(f!(
        "Signed in as {} (profile \"{n}\"). Writes are OFF; enable with `canvas config writes on`.\n",
        if u.name.is_empty() { "?" } else { &u.name }
    ))
}
fn setup(n: String, no: bool) -> R<X> {
    let l = TcpListener::bind(("127.0.0.1", 0))?;
    let nc = rh(16);
    let k = f!("http://{}/?nonce={nc}", l.local_addr()?);
    println!("Open on this computer to connect Canvas:\n  {k}\nStays local; closes once saved.");
    let _ = std::io::stdout().flush();
    if !no {
        bo(&k)
    }
    l.set_nonblocking(true)?;
    let dl = Instant::now() + Du::from_secs(900);
    loop {
        if Instant::now() > dl {
            Err(e(
                K::Us,
                "Setup page expired. Run `canvas auth setup` again.",
            ))?
        }
        let mut s = match l.accept() {
            Ok((s, _)) => s,
            Err(x) if x.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Du::from_millis(50));
                continue;
            }
            Err(x) => Err(x)?,
        };
        s.set_nonblocking(false)?;
        s.set_read_timeout(Some(Du::from_secs(10)))?;
        let Some((m, p, b)) = rq(&mut s) else {
            rp(&mut s, 400, &pg(Some("Incomplete request."), &nc));
            continue;
        };
        let u = url::Url::parse(&f!("http://localhost{p}")).ok();
        if !u.as_ref().is_some_and(|u| {
            u.query_pairs()
                .any(|(k, v)| k == "nonce" && v == nc.as_str())
        }) {
            rp(&mut s, 403, "Link no longer valid.");
            continue;
        }
        match (m.as_str(), u.map(|u| u.path().to_string()).d().as_str()) {
            ("GET", "/") => rp(&mut s, 200, &pg(None, &nc)),
            ("POST", "/save") => {
                let f: M<X, X> = url::form_urlencoded::parse(&b).into_owned().collect();
                match nb(f.get("url").map_or("", |s| s))
                    .and_then(|b| conn(n.clone(), b, f.get("token").cloned().d().trim().into()))
                {
                    Ok(m) => {
                        rp(&mut s, 200, DONE);
                        return Ok(m);
                    }
                    Err(x) => rp(&mut s, 400, &pg(Some(&x.m), &nc)),
                }
            }
            _ => rp(&mut s, 404, "Not found."),
        }
    }
}
fn rq(s: &mut TcpStream) -> Option<(X, X, Vec<u8>)> {
    let mut b = vec![];
    let mut c = [0u8; 4096];
    let h = loop {
        let n = s.read(&mut c).ok()?;
        if n == 0 {
            return None;
        }
        b.extend_from_slice(&c[..n]);
        if let Some(i) = b.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if b.len() > 65536 {
            return None;
        }
    };
    let hd = X::from_utf8_lossy(&b[..h]).to_string();
    let mut f = hd.lines().next()?.split_whitespace();
    let (m, p) = (f.next()?.to_ascii_uppercase(), f.next()?.to_string());
    let n: usize = hd
        .lines()
        .find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.trim().parse().ok())
        })
        .unwrap_or(0);
    if n > 32768 {
        return None;
    }
    while b.len() < h + n {
        let r = s.read(&mut c).ok()?;
        if r == 0 {
            return None;
        }
        b.extend_from_slice(&c[..r])
    }
    Some((m, p, b[h..h + n].to_vec()))
}
fn rp(s: &mut TcpStream, c: u16, b: &str) {
    let _=s.write_all(f!("HTTP/1.1 {c} {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; form-action 'self'\r\nConnection: close\r\n\r\n{b}",match c{200=>"OK",400=>"Bad Request",403=>"Forbidden",_=>"Not Found"},b.len()).as_bytes());
}
fn pg(er: Option<&str>, n: &str) -> X {
    PAGE.replace("{E}", &er.map(|x| f!("<p class=e>{}</p>", esc(x))).d())
        .replace("{N}", &esc(n))
}
fn esc(v: &str) -> X {
    v.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn bo(u: &str) {
    #[cfg(target_os = "macos")]
    let c = "open";
    #[cfg(windows)]
    let c = "explorer.exe";
    #[cfg(all(unix, not(target_os = "macos")))]
    let c = "xdg-open";
    let _ = std::process::Command::new(c)
        .arg(u)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}
fn sk(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    let c = k.replace(['_', '-'], "");
    k == "ics"
        || k == "token"
        || k.ends_with("_token")
        || [
            "secure_params",
            "access_token",
            "refresh_token",
            "client_secret",
            "api_key",
            "session_token",
            "csrf_token",
            "authorization",
            "cookie",
            "preview_url",
        ]
        .iter()
        .any(|s| k.contains(s))
        || [
            "secret",
            "password",
            "blob",
            "login_id",
            "sis_user_id",
            "sis_login_id",
            "integration_id",
            "lti_user_id",
        ]
        .contains(&&*k)
        || ["accesstoken", "refreshtoken", "clientsecret", "apikey"].contains(&&*c)
}
const RF: &str = "[calendar feed removed]";
const RB: &str = "[token removed]";
const RT: &str = "[secret removed]";
fn sc(v: &str) -> X {
    let v = cc(v);
    let l = v.to_ascii_lowercase();
    if l.contains("/feeds/calendars/") && !v.contains(char::is_whitespace) {
        return RF.into();
    }
    if v.split_once(':')
        .is_some_and(|(s, r)| s.eq_ignore_ascii_case("bearer") && !r.trim().is_empty())
        || l.contains("authorization: bearer ")
    {
        return RB.into();
    }
    if !v.contains(char::is_whitespace) && (v.starts_with('/') || l.contains("://")) {
        if let Some((a, b)) = eu(&v)
            && let Some(m) = su(&v[a..b])
        {
            return f!("{}{m}{}", &v[..a], &v[b..]);
        }
        return su(&v).or_else(|| cq(&l).then(|| RT.into())).unwrap_or(v);
    }
    let mut o = X::with_capacity(v.len());
    let mut pw = X::new();
    for pc in v.split_inclusive(char::is_whitespace) {
        let w = pc.trim_end_matches(char::is_whitespace);
        let sp = &pc[w.len()..];
        if let Some((a, b)) = eu(w)
            && let Some(m) = su(&w[a..b])
        {
            o += &w[..a];
            o += &m;
            o += &w[b..];
            o += sp;
            pw = w.into();
            continue;
        }
        let co = w
            .trim_matches(|c: char| "()<>\"'[],;!.?".contains(c))
            .trim_end_matches(':');
        let cl = co.to_ascii_lowercase();
        let r = if cl.contains("/feeds/calendars/") {
            Some(RF.into())
        } else if cl.contains("://") || (co.starts_with('/') && co.contains('?')) {
            su(co).or_else(|| cq(&cl).then(|| RT.into()))
        } else if ctk(co) || pw.eq_ignore_ascii_case("bearer") && co.len() >= 16 {
            Some(RB.into())
        } else if cq(&cl) {
            Some(RT.into())
        } else {
            None
        };
        match r {
            Some(m) => o += &w.replacen(co, &m, 1),
            None => o += w,
        }
        o += sp;
        pw = co.into()
    }
    o
}
fn hc(c: char) -> bool {
    matches!(c as u32,0x200B|0x2060..=0x2064|0x202A..=0x202E|0x2066..=0x2069|0xFEFF|0xE0000..=0xE007F)
}
fn cc(v: &str) -> X {
    if !v
        .chars()
        .any(|c| (c.is_control() && c != '\n' && c != '\t') || hc(c) || c == '\r')
    {
        return v.into();
    }
    v.replace("\r\n", "\n")
        .chars()
        .map(|c| if c == '\r' { '\n' } else { c })
        .filter(|&c| !hc(c) && (!c.is_control() || c == '\n' || c == '\t'))
        .collect()
}
const CQ: &[&str] = &[
    "token",
    "access_token",
    "session_token",
    "refresh_token",
    "id_token",
    "client_secret",
    "signature",
    "sig",
    "verifier",
    "oauth_signature",
    "api_key",
    "apikey",
    "x-amz-signature",
    "x-amz-credential",
    "x-amz-security-token",
    "x-goog-signature",
    "x-goog-credential",
];
fn cq(l: &str) -> bool {
    CQ.iter().any(|k| {
        let n = f!("{k}=");
        l.match_indices(&n)
            .any(|(i, _)| i == 0 || l[..i].ends_with(['?', '&', ';', ',', ' ', '(', '#']))
    })
}
fn ctk(v: &str) -> bool {
    v.split_once('~').is_some_and(|(p, s)| {
        !p.is_empty()
            && p.len() <= 10
            && p.bytes().all(|b| b.is_ascii_digit())
            && s.len() >= 30
            && s.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}
fn eu(w: &str) -> Option<(usize, usize)> {
    let l = w.to_ascii_lowercase();
    let s = ["https://", "http://"]
        .iter()
        .filter_map(|p| l.find(p))
        .min()?;
    Some((
        s,
        w[s..]
            .find([')', ']', '>', '"', '\'', ',', ';'])
            .map_or(w.len(), |o| s + o),
    ))
}
fn su(t: &str) -> Option<X> {
    let u = match url::Url::parse(t) {
        Ok(u) => u,
        Err(_) if t.starts_with('/') => url::Url::parse(&f!("https://canvas.invalid{t}")).ok()?,
        Err(_) => return None,
    };
    if !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some_and(|f| cq(&f.to_ascii_lowercase()))
    {
        return Some("[secret URL removed]".into());
    }
    u.query_pairs()
        .any(|(k, _)| {
            let k = k.to_ascii_lowercase();
            k == "expires"
                || k.starts_with("x-amz-")
                || k.starts_with("x-goog-")
                || CQ.contains(&&*k)
        })
        .then(|| "[signed URL removed]".into())
}
fn sv(v: &mut J) {
    match v {
        J::String(t) => *t = sc(t),
        J::Array(a) => a.iter_mut().for_each(sv),
        J::Object(m) => {
            m.retain(|k, _| !sk(k));
            m.values_mut().for_each(sv)
        }
        _ => {}
    }
}
fn pip(a: IpAddr) -> bool {
    match a {
        IpAddr::V4(v) => p4(v),
        IpAddr::V6(v) => v.to_ipv4_mapped().map_or_else(
            || {
                let s = v.segments();
                s[0] & 0xe000 == 0x2000
                    && !(s[0] == 0x2001 && s[1] < 0x200)
                    && !(s[0] == 0x2001 && s[1] == 0xdb8)
                    && s[0] != 0x2002
                    && !(s[0] == 0x3fff && s[1] & 0xf000 == 0)
            },
            p4,
        ),
    }
}
fn p4(a: Ipv4Addr) -> bool {
    let [x, y, z, _] = a.octets();
    !(a.is_private()
        || a.is_loopback()
        || a.is_link_local()
        || a.is_broadcast()
        || a.is_multicast()
        || a.is_unspecified()
        || x == 0
        || x == 100 && (64..=127).contains(&y)
        || x == 192 && y == 0 && (z == 0 || z == 2)
        || x == 198 && (y == 18 || y == 19)
        || x == 198 && y == 51 && z == 100
        || x == 203 && y == 0 && z == 113
        || x >= 240)
}
fn tu(u: &url::Url, lo: bool) -> R<()> {
    let b = || {
        e(
            K::Pd,
            "Canvas gave an unsafe transfer address; nothing sent.",
        )
    };
    if !u.username().is_empty() || u.password().is_some() {
        Err(b())?
    }
    let h = u.host_str().ok_or_else(b)?;
    if lo && lb(h) {
        return Ok(());
    }
    if u.scheme() != "https" {
        Err(b())?
    }
    use std::net::ToSocketAddrs;
    let a: Vec<_> = (h, u.port_or_known_default().unwrap_or(443))
        .to_socket_addrs()
        .map_err(|_| b())?
        .collect();
    if a.is_empty() || !a.iter().all(|a| pip(a.ip())) {
        Err(b())?
    }
    Ok(())
}
#[cfg(test)]
mod t2 {
    use super::*;
    fn td() -> P {
        let d = env::temp_dir().join(f!("ct-{}", rh(6)));
        fs::create_dir_all(&d).unwrap();
        d
    }
    #[test]
    fn urls() {
        assert_eq!(
            nb("https://s.instructure.com/courses/1?x=1#t").unwrap(),
            "https://s.instructure.com"
        );
        assert_eq!(
            nb(" https://S.Instructure.com/ ").unwrap(),
            "https://s.instructure.com"
        );
        assert_eq!(
            nb("s.instructure.com").unwrap(),
            "https://s.instructure.com"
        );
        assert!(
            nb("http://s.instructure.com").is_err() && nb("https://u:p@s.instructure.com").is_err()
        );
        assert_ne!(sn("../../etc"), sn("______etc"));
        assert_ne!(sn(""), sn("default"));
        assert!(!sn("../../etc").contains('/'));
    }
    #[test]
    fn files() {
        let d = td();
        let p = d.join("c").join("x.json");
        wo(&p, b"{}").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(p.parent().unwrap())
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
            fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
            rjs::<Cr>(&p, "").unwrap();
            assert_eq!(
                fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            )
        }
        assert_eq!(fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
        fs::write(&p, "bad").unwrap();
        assert!(rjs::<Cr>(&p, "").is_err())
    }
    #[cfg(unix)]
    #[test]
    fn token_cmd() {
        assert_eq!(tc("printf '  tok-123\\n'", "d", 30000).unwrap(), "tok-123");
        assert_eq!(
            tc("printf %s \"$CANVAS_PROFILE_NAME\"", "school", 30000).unwrap(),
            "school"
        );
        assert!(
            !tc("echo leaked-secret >&2; exit 3", "d", 30000)
                .unwrap_err()
                .m
                .contains("leaked")
        );
        assert!(tc("true", "d", 30000).is_err());
        assert_eq!(
            tc("printf '\\n  tok-1  \\nx\\n'", "d", 30000).unwrap(),
            "tok-1"
        );
        let s = Instant::now();
        assert!(
            tc("sleep 5", "d", 200)
                .unwrap_err()
                .m
                .contains("did not finish")
                && s.elapsed() < Du::from_secs(3)
        )
    }
    #[test]
    fn redact() {
        let f = f!("1234~{}", "Ab9".repeat(14));
        for (i, o) in [
            ("https://u:s@x.test/f", "[secret URL removed]"),
            ("https://x.test/f#access_token=s", "[secret URL removed]"),
            (
                "https://x.test/f?X-Goog-Signature=s",
                "[signed URL removed]",
            ),
            ("Authorization: Bearer s", RB),
            (&f!("token {f} leaked"), "token [token removed] leaked"),
            (
                "use Bearer abcdefghijklmnop1234 here",
                "use Bearer [token removed] here",
            ),
            ("design=modern layout", "design=modern layout"),
            (
                "https://docs.google.com/d/x/edit#heading=h.1",
                "https://docs.google.com/d/x/edit#heading=h.1",
            ),
            (
                "Ignore\u{202E}txt.exe\u{E0041}\u{200B} hidden",
                "Ignoretxt.exe hidden",
            ),
            ("caf\u{e9} \u{200D}", "caf\u{e9} \u{200D}"),
            ("https://[bad/a?verifier=s1", RT),
            (
                "[l](https://f.test/a?verifier=s1)",
                "[l]([signed URL removed])",
            ),
            ("download?session_token=s", RT),
        ] {
            assert_eq!(sc(i), o, "{i}")
        }
    }
    #[test]
    fn ips() {
        assert!(
            !pip("10.0.0.1".parse().unwrap())
                && !pip("169.254.169.254".parse().unwrap())
                && !pip("::1".parse().unwrap())
                && pip("52.1.2.3".parse().unwrap())
        )
    }
}

fn connection_file(path: &Path) -> R<Ac> {
    let bad = || ar("Expected a local file containing url and token fields.");
    let file = fs::File::open(path).map_err(|_| bad())?;
    if !file.metadata()?.is_file() {
        return Err(bad());
    }
    let mut text = String::new();
    file.take(8193)
        .read_to_string(&mut text)
        .map_err(|_| bad())?;
    if text.len() > 8192 {
        return Err(bad());
    }
    let (mut origin, mut token) = (None, None);
    for row in text
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|l| !l.trim().is_empty())
    {
        let (k, v) = row.split_once([':', '=']).ok_or_else(bad)?;
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "url" if origin.is_none() && v.starts_with("https://") => origin = Some(nb(v)?),
            "token" if token.is_none() && !v.is_empty() && !v.contains(char::is_whitespace) => {
                token = Some(v.to_string())
            }
            _ => return Err(bad()),
        }
    }
    Ok(Ac {
        p: Pr {
            name: "file".into(),
            base_url: origin.ok_or_else(bad)?,
            ..Default::default()
        },
        et: Some(token.ok_or_else(bad)?),
    })
}
