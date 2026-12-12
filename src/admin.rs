fn config(c: Cf, a: &Ac) -> R<X> {
    use Cf::*;
    let n = &a.p.name;
    match c {
        Alias { name, course } => {
            up(n, |p| {
                p.aliases.insert(name.to_lowercase(), course.clone());
            })?;
            Ok(f!("\"{name}\" = {course}.\n"))
        }
        Unalias { name } => {
            up(n, |p| {
                p.aliases.remove(&name.to_lowercase());
            })?;
            Ok(f!("Removed \"{name}\".\n"))
        }
        Writes { state } if state == "off" => {
            up(n, |p| p.writes = false)?;
            Ok("Writes OFF.\n".into())
        }
        Writes { .. } => {
            use std::io::{IsTerminal, Write};
            if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
                Err(e(
                    K::Wd,
                    "Turning writes on must be done by the user in their own terminal.",
                )
                .fx("Ask the user to run `canvas config writes on` themselves."))?
            }
            print!(
                "Agents can then submit/post/message after you approve each preview.\nType \"allow writes\" to confirm: "
            );
            let _ = std::io::stdout().flush();
            let mut s = X::new();
            std::io::stdin().read_line(&mut s)?;
            if s.trim() != "allow writes" {
                return Ok("Writes stay OFF.\n".into());
            }
            up(n, |p| p.writes = true)?;
            Ok("Writes ON. Each write still needs a preview + your approval.\n".into())
        }
        Show => Ok(f!(
            "profile: {n}\ncanvas: {}\nwrites: {}\nnicknames: {}\n",
            a.p.base_url,
            if a.wr() { "on" } else { "off" },
            if a.p.aliases.is_empty() {
                "none".into()
            } else {
                a.p.aliases
                    .iter()
                    .map(|(k, v)| f!("{k} → {v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        )),
    }
}
fn api(x: &mut Cx, p: &str, pa: &[X], q: Option<X>) -> R<X> {
    let c = x.cl()?;
    let mut v = if p == "graphql" {
        let t = match q {
            Some(q) if q.starts_with('@') => std::fs::read_to_string(&q[1..])?,
            Some(q) => q,
            None => Err(us("Pass GraphQL with --query '{ ... }' or --query @file."))?,
        };
        let lo = t.to_lowercase();
        if lo.contains("mutation") || lo.contains("subscription") {
            Err(e(K::Wd, "`canvas api` is read-only; mutations refused.")
                .fx("Use `canvas prepare …`."))?
        }
        let r = c.gq(&t, J::Null)?;
        json!({"data":r.get("data"),"errors":r.get("errors").cloned().unwrap_or(json!([]))})
    } else {
        if !p.starts_with("/api/v1/") || p.contains("..") || p.contains(['?', '#', '%', '\\']) {
            Err(us("Paths must start with /api/v1/."))?
        }
        let mut kv: Vec<(X, X)> = pa
            .iter()
            .map(|s| {
                s.split_once('=')
                    .map(|(k, v)| (k.into(), v.into()))
                    .ok_or_else(|| us(f!("--param {s} must be key=value")))
            })
            .collect::<R<_>>()?;
        if kv.iter().any(|(k, v)| {
            k.contains("read_state")
                || v.contains("read_state")
                || k.contains("auto_mark_as_read")
                || k.contains("access_token")
        }) {
            Err(us("read_state marks items read; not allowed in reads."))?
        }
        if p.starts_with("/api/v1/conversations/") {
            kv.push(("auto_mark_as_read".into(), "false".into()))
        }
        c.get(
            p,
            &kv.iter()
                .map(|(k, v)| (k.as_str(), v.clone()))
                .collect::<Vec<_>>(),
        )?
    };
    sv(&mut v);
    let mut t = serde_json::to_string(&v)?;
    if t.len() > 60000 {
        t=json!({"ok":false,"complete":false,"error":{"code":"budget","message":"Narrow parameters or per_page","required_bytes":t.len()}}).to_string();
    }
    t.push('\n');
    Ok(t)
}
fn doctor(a: Option<&Ac>, off: bool) -> R<V> {
    let mut v = V::new("doctor");
    let mut r: Vec<Rw> = vec![];
    let mut ck = |n: &'static str, ok: bool, d: String| {
        r.push(r![check:n,status:if ok{"ok"}else{"PROBLEM"},detail:d])
    };
    ck(
        "binary",
        true,
        f!(
            "canvas {} at {}",
            env!("CARGO_PKG_VERSION"),
            std::env::current_exe().map(|p| p.display().to_string()).d()
        ),
    );
    match a {
        None => ck(
            "profile",
            false,
            "not set up; user runs `canvas auth setup`".into(),
        ),
        Some(a) => {
            ck("profile", true, f!("{} at {}", a.p.name, a.p.base_url));
            let s = if a.et.is_some() {
                "CANVAS_ACCESS_TOKEN"
            } else {
                csrc(&a.p.name)
            };
            ck("token", s != "missing", s.into());
            match Sto::open(&a.p.name).wd() {
                Ok(d) => ck("state folder", true, d.display().to_string()),
                Err(_) => ck(
                    "state folder",
                    false,
                    "none writable; answers not cached".into(),
                ),
            }
            ck(
                "writes",
                true,
                (if a.wr() {
                    "on (each write needs preview + approval)"
                } else {
                    "off"
                })
                .into(),
            );
            if !off {
                match a
                    .tok()
                    .and_then(|t| Cl::new(&a.p.base_url, t))
                    .and_then(|c| user(&c))
                {
                    Ok(u) => ck("canvas", true, f!("signed in as {}", u.name)),
                    Err(x) => ck("canvas", false, f!("{} ({})", x.m, x.k.n())),
                }
            }
        }
    }
    if ev("CODEX_SANDBOX").is_some() {
        ck("sandbox", true, "Codex sandbox".into())
    }
    if ev("CODEX_SANDBOX_NETWORK_DISABLED").is_some() {
        ck(
            "sandbox",
            false,
            "Codex sandbox without network: add the rules from `canvas guide recipes`".into(),
        )
    }
    if let Some(p) = ev("HTTPS_PROXY").or(ev("https_proxy")) {
        ck("proxy", true, f!("using {}", sc(&p)))
    }
    v.table("checks", "CHECKS", r, 0);
    Ok(v)
}
fn guide(t: Option<&str>) -> R<X> {
    use clap::CommandFactory;
    Ok(match t.unwrap_or("overview") {
        "overview" | "commands" => {
            let mut s="Canvas for Agents | `canvas capabilities` for discovery, `canvas focus brief` for JSON, `canvas brief --peek` for text.\n".to_string();
            for c in Cli::command().get_subcommands() {
                s += &f!(
                    "  {:<9} {}\n",
                    c.get_name(),
                    c.get_about().map(|a| a.to_string()).d()
                )
            }
            s += "Topics: canvas guide refs|output|errors|writes|recipes. Each command has --help.\n";
            s
        }
        "refs" => G_REFS.into(),
        "output" => G_OUT.into(),
        "errors" => G_ERR.into(),
        "writes" => G_WR.into(),
        "recipes" => f!(
            "RECIPES\nClaude Code: /plugin marketplace add austinintelligence/Canvas-For-Agents; /plugin install canvas-lms@canvas-for-agents (adds /canvas-lms:brief, asks before writes). Reads without prompts, ~/.claude/settings.json:\n{}\nCodex: `canvas integrate codex` installs the skill + ~/.codex/rules/canvas.rules:\n{}OpenClaw: `canvas integrate openclaw`, then:\n{}\nWarm cache (hook/cron): `canvas sync --if-stale 15m --quiet`\n",
            CLAUDE,
            CODEX,
            CLAW
        ),
        o => Err(us(f!(
            "No topic \"{o}\": overview refs output errors writes recipes."
        )))?,
    })
}
fn integ(h: &str, dry: bool, rm: bool, skill_only: bool) -> R<X> {
    #[allow(deprecated)]
    let home = std::env::home_dir().ok_or_else(|| it("No home folder."))?;
    let dir = |h: &str| -> R<P> {
        Ok(match h {
            "claude" => home.join(".claude/skills/canvas-lms"),
            "codex" => home.join(".agents/skills/canvas-lms"),
            "openclaw" => std::env::var("OPENCLAW_STATE_DIR")
                .map(P::from)
                .unwrap_or(home.join(".openclaw"))
                .join("skills/canvas-lms"),
            o => Err(us(f!("Unknown host \"{o}\": claude, codex, openclaw.")))?,
        })
    };
    let rules = ev("CODEX_HOME")
        .map(P::from)
        .unwrap_or(home.join(".codex"))
        .join("rules/canvas.rules");
    let hs: Vec<&str> = if h == "all" {
        ["claude", "codex", "openclaw"]
            .into_iter()
            .filter(|h| {
                dir(h)
                    .ok()
                    .and_then(|d| d.parent()?.parent().map(Path::exists))
                    .unwrap_or(false)
            })
            .collect()
    } else {
        vec![h]
    };
    if hs.is_empty() {
        Err(nf("No Claude Code, Codex, or OpenClaw folder in home.")
            .fx("Install an agent, or name the host."))?
    }
    let mut o = X::new();
    let wf = |p: &Path, t: &str, d: &mut Vec<X>| -> R<()> {
        if !dry {
            std::fs::create_dir_all(p.parent().unwrap_or(Path::new(".")))?;
            std::fs::write(p, t)?
        }
        d.push(f!(
            "{} {}",
            if dry { "would write" } else { "wrote" },
            p.display()
        ));
        Ok(())
    };
    for h in hs {
        let d = dir(h)?;
        let mut l = vec![];
        if rm {
            let mut remove = |path: P, expected: &str| -> R<()> {
                if !path.exists() {
                    return Ok(());
                }
                if fs::read_to_string(&path)?.replace("\r\n", "\n")
                    != expected.replace("\r\n", "\n")
                {
                    l.push(f!("kept modified {}", path.display()));
                } else {
                    if !dry {
                        fs::remove_file(&path)?;
                    }
                    l.push(f!(
                        "{} {}",
                        if dry { "would remove" } else { "removed" },
                        path.display()
                    ))
                }
                Ok(())
            };
            for (n, body) in SKILL {
                remove(d.join(n), body)?;
            }
            if h == "codex" && !skill_only {
                remove(rules.clone(), CODEX)?;
            }
        } else {
            if skill_only {
                for (name, body) in SKILL {
                    let path = d.join(name);
                    if path.is_symlink() || (path.try_exists()? &&
                        fs::read_to_string(&path)?.replace("\r\n", "\n") != body.replace("\r\n", "\n")) {
                        return Err(us(f!("Existing skill differs at {}. Review it before installing.", path.display())));
                    }
                }
            }
            for (n, t) in SKILL {
                let path = d.join(n);
                if skill_only && path.exists() {
                    l.push(f!("unchanged {}", path.display()));
                } else if skill_only && !dry {
                    fs::create_dir_all(path.parent().unwrap())?;
                    fs::File::create_new(&path)?.write_all(t.as_bytes())?;
                    l.push(f!("wrote {}", path.display()));
                } else {
                    wf(&path, t, &mut l)?
                }
            }
            if h == "codex" && !skill_only {
                wf(&rules, CODEX, &mut l)?
            }
        }
        o += &f!("{}\n", h.to_uppercase());
        for x in l {
            o += &f!("  {x}\n")
        }
        if !rm && !skill_only {
            o+=&match h{"claude"=>f!("  Better: the plugin (/canvas-lms:brief + asks before writes): /plugin marketplace add austinintelligence/Canvas-For-Agents; /plugin install canvas-lms@canvas-for-agents\n  Reads without prompts (~/.claude/settings.json): {}\n",CLAUDE),"codex"=>"  Restart Codex. Check: codex execpolicy check --rules ~/.codex/rules/canvas.rules -- canvas brief\n".into(),_=>f!("  {}\n",CLAW)}
        }
    }
    Ok(o)
}
#[cfg(test)]
mod t5 {
    use super::*;
    #[test]
    fn html() {
        let (t, l) = h2t(
            "<h2>Lab&nbsp;4</h2><p>Read <a href=\"/courses/1/files/9\">the template</a> &amp; answer:</p><ul><li>Q1 &mdash; why?</li><li>Q2</li></ul><script>alert(1)</script><p>Due&#160;Friday</p>",
        );
        assert_eq!(
            t,
            "Lab 4\n\nRead the template & answer:\n\n- Q1 — why?\n- Q2\n\nDue Friday"
        );
        assert_eq!(
            l,
            vec![("the template".to_string(), "/courses/1/files/9".to_string())]
        );
        for i in [
            "<",
            "<a href=",
            "&#xFFFFFFFF;",
            "<p>x",
            "a < b > c",
            "<!-- o",
            "&;&&#;",
        ] {
            let _ = h2t(i);
        }
        assert_eq!(h2t("x &unknown; y").0, "x &unknown; y")
    }
    #[test]
    fn search() {
        let q = tk("mitosis lab");
        assert!(
            scr(&q, "Lab 4: Mitosis and Meiosis").is_some()
                && scr(&tk("mitosys"), "Mitosis notes").is_some()
                && scr(&tk("reprot"), "Lab report").is_some()
                && scr(&q, "Mitosis reading").is_none()
        );
        assert!(scr(&tk("lab"), "Lab 4").unwrap() > scr(&tk("lab"), "Collaboration").unwrap())
    }
    #[test]
    fn out() {
        let mut v = V::new("due");
        v.when = "Sun".into();
        v.ages.push(("work".into(), 40));
        v.table(
            "due",
            "DUE",
            vec![
                r![ref:"a1",title:"Lab 4",pts:20.0],
                r![ref:"a2",title:"Essay",pts:Ce::Z],
            ],
            3,
        );
        v.next.push("canvas show a1".into());
        let t = rn(
            &v,
            &O {
                f: F::Text,
                fl: vec![],
                b: 10000,
            },
        );
        let l: Vec<&str> = t.lines().collect();
        assert_eq!(
            (l[0], l[1], l[2], *l.last().unwrap()),
            (
                "canvas due · Sun · age 40s · ok",
                "DUE (5)",
                "a1  Lab 4  20",
                "NEXT canvas show a1"
            )
        );
        let j: J = serde_json::from_str(&rn(
            &v,
            &O {
                f: F::Json,
                fl: vec!["ref".into(), "pts".into()],
                b: 10000,
            },
        ))
        .unwrap();
        assert_eq!(
            (&j["due"][0], &j["due"][1], &j["due_more"]),
            (
                &json!({"ref":"a1","pts":20.0}),
                &json!({"ref":"a2"}),
                &json!(3)
            )
        )
    }
    #[test]
    fn skill_drift() {
        use clap::CommandFactory;
        let cli = Cli::command();
        let g: Vec<X> = cli
            .get_arguments()
            .filter_map(|a| a.get_long().map(|l| f!("--{l}")))
            .collect();
        let mut n = 0;
        for (nm, t) in SKILL
            .iter()
            .chain([("rules", CODEX), ("claude", CLAUDE)].iter())
        {
            for sn in t.split('`').skip(1).step_by(2).chain(
                t.split('"')
                    .skip(1)
                    .step_by(2)
                    .filter(|s| s.starts_with("Bash(canvas "))
                    .map(|s| s.trim_start_matches("Bash(")),
            ) {
                let w: Vec<&str> = sn.split_whitespace().collect();
                if w.first() != Some(&"canvas") || w.len() < 2 {
                    continue;
                }
                let vb = w[1].trim_end_matches(')');
                let Some(sub) = cli.find_subcommand(vb) else {
                    panic!("{nm}: `{sn}` unknown command {vb}")
                };
                n += 1;
                let mut sc = sub;
                if let Some(x) = w
                    .get(2)
                    .filter(|w| w.chars().all(|c| c.is_ascii_lowercase()))
                {
                    if let Some(y) = sub.find_subcommand(x) {
                        sc = y
                    } else if sub.has_subcommands() {
                        panic!("{nm}: `{sn}` unknown subcommand {x}")
                    }
                }
                for f in w.iter().filter(|w| w.starts_with("--")) {
                    let f = f.trim_end_matches([')', ',', '.', '`']);
                    assert!(
                        sc.get_arguments()
                            .any(|a| a.get_long().is_some_and(|l| f!("--{l}") == f))
                            || g.iter().any(|x| x == f),
                        "{nm}: `{sn}` unknown flag {f}"
                    )
                }
            }
        }
        assert!(n > 15, "{n}");
        for v in [
            "brief",
            "due",
            "grades",
            "changes",
            "show",
            "find",
            "course",
            "get",
            "sync",
            "guide",
            "doctor",
            "history",
            "prepare",
            "commit",
            "auth",
            "config",
            "integrate",
            "api",
        ] {
            assert!(CODEX.contains(&f!("\"{v}\"")), "{v}")
        }
    }
    #[test]
    fn guides() {
        for t in [
            None,
            Some("refs"),
            Some("output"),
            Some("errors"),
            Some("writes"),
            Some("recipes"),
        ] {
            assert!(!guide(t).unwrap().is_empty())
        }
        assert!(guide(Some("x")).is_err())
    }
}
