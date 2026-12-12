#[derive(Parser)]
#[command(
    name = "canvas",
    version,
    about = "Canvas for Agents | Start with `canvas capabilities` or `canvas focus brief`.",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    c: C,
    #[command(flatten)]
    g: G,
}
#[derive(Args, Clone)]
struct G {
    #[arg(
        long,
        global = true,
        value_enum,
        env = "CANVAS_FORMAT",
        default_value = "text"
    )]
    format: F,
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true, value_delimiter = ',')]
    fields: Vec<X>,
    #[arg(long,global=true,conflicts_with_all=["fresh","max_age"])]
    offline: bool,
    #[arg(long, global = true)]
    fresh: bool,
    #[arg(long, global = true)]
    max_age: Option<X>,
    #[arg(long, global = true)]
    profile: Option<X>,
    /// Read only. Use a local two-line URL and token file for this invocation.
    #[arg(long, global = true, conflicts_with = "profile")]
    connection_file: Option<P>,
    #[arg(long, global = true, default_value_t = 8000)]
    budget: usize,
}
#[derive(Args, Clone, Default)]
struct T {
    #[arg(long)]
    text: Option<X>,
    #[arg(long)]
    text_file: Option<P>,
}
#[derive(Subcommand)]
enum C {
    /// Ask a question about work, grades, changes or course materials.
    Focus {
        /// brief, preview, due, missing, undated, grades, changes, search or plan
        #[arg(default_value = "brief")]
        view: String,
        #[arg(long)]
        course: Option<X>,
        #[arg(long)]
        query: Option<X>,
        #[arg(long, default_value_t = 7)]
        days: u16,
        #[arg(long, default_value_t = 12)]
        limit: usize,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long)]
        columns: bool,
        #[arg(long)]
        remote: bool,
    },
    /// Resolve one or more assignment refs or a unique title and open task packets.
    Open {
        #[arg(required = true)]
        refs: Vec<X>,
        #[arg(long)]
        course: Option<X>,
        #[arg(long, value_delimiter = ',')]
        /// Comma-separated sections from prompt, rubric, feedback, materials or full
        need: Option<Vec<X>>,
    },
    /// Read fresh evidence for one assignment without changing it.
    Verify {
        target: X,
        /// receipt, deadline, attempts, grade or availability
        #[arg(long, default_value = "receipt")]
        check: X,
        #[arg(long)]
        file: Option<X>,
        #[arg(long)]
        attempt: Option<u32>,
    },
    /// Process bounded read-only JSON lines on stdin, keeping one warm engine.
    Session {
        #[arg(long, conflicts_with = "offline")]
        memory_only: bool,
    },
    /// Show the agent protocol and supported read operations.
    Capabilities,
    #[cfg(feature = "hosted")]
    /// Run a loopback read gateway with a protected operator configuration.
    Serve {
        #[arg(long)]
        config: P,
        #[arg(long, default_value_t = 7331)]
        port: u16,
    },

    /// Summarize the student day in text. Use --peek to preserve the changes cursor.
    Brief {
        #[arg(long, default_value_t = 7)]
        days: i64,
        #[arg(long)]
        course: Option<X>,
        #[arg(long, default_value = "default")]
        consumer: String,
        #[arg(long)]
        peek: bool,
        #[arg(long, value_name = "MARKER")]
        quiet_unless_new: Option<X>,
    },
    /// List coursework by due date or missing status.
    Due {
        #[arg(long)]
        days: Option<i64>,
        #[arg(long)]
        from: Option<X>,
        #[arg(long)]
        to: Option<X>,
        #[arg(long)]
        missing: bool,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        by_day: bool,
        #[arg(long)]
        course: Option<X>,
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Show current grades across courses or in one course.
    Grades {
        course: Option<X>,
    },
    /// Read a consumer journal. Use --peek to leave it untouched.
    Changes {
        #[arg(long, default_value = "default")]
        consumer: String,
        #[arg(long)]
        peek: bool,
        #[arg(long)]
        course: Option<X>,
    },
    /// Inspect Canvas references, including resources and discussions.
    Show {
        #[arg(required = true)]
        refs: Vec<X>,
        #[arg(long)]
        full: bool,
    },
    /// Search saved sources and course resources.
    Find {
        #[arg(required = true)]
        query: Vec<X>,
        #[arg(long, value_delimiter = ',')]
        kind: Vec<X>,
        #[arg(long)]
        course: Option<X>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Download referenced files to a local directory.
    Get {
        #[arg(required = true)]
        refs: Vec<X>,
        #[arg(long, default_value = ".")]
        to: P,
    },
    /// Explore a course, modules or syllabus.
    Course {
        course: String,
        #[arg(long)]
        modules: bool,
        #[arg(long)]
        syllabus: bool,
    },
    /// Refresh a saved snapshot.
    Sync {
        #[arg(long)]
        if_stale: Option<X>,
        #[arg(long)]
        quiet: bool,
    },
    /// Run a local, restricted Canvas API read.
    Api {
        path: String,
        #[arg(long = "param", value_name = "KEY=VALUE")]
        params: Vec<X>,
        #[arg(long)]
        query: Option<X>,
    },
    /// Preview a local action for approval without sending it.
    Prepare {
        #[command(subcommand)]
        op: Op,
    },
    /// Apply one approved plan with the exact printed summary.
    Commit {
        token: String,
        summary: String,
    },
    /// Inspect the local action log.
    History {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Connect or manage personal profiles.
    Auth {
        #[command(subcommand)]
        c: Au,
    },
    /// Manage course aliases and local write settings.
    Config {
        #[command(subcommand)]
        c: Cf,
    },
    /// Install or remove an agent skill. Prefer --skill-only to preserve host policy.
    Integrate {
        /// codex, claude, openclaw or all
        host: String,
        /// Skip permission rules and refuse to overwrite customized skill files.
        #[arg(long)]
        skill_only: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        remove: bool,
    },
    /// Read built-in reference topics.
    Guide {
        topic: Option<X>,
    },
    /// Check the local installation and connection.
    Doctor,
}
#[derive(Subcommand)]
enum Op {
    Submit {
        target: String,
        #[command(flatten)]
        t: T,
        #[arg(long)]
        url: Option<X>,
        #[arg(long)]
        file: Option<P>,
    },
    Comment {
        target: String,
        #[command(flatten)]
        t: T,
    },
    Reply {
        target: String,
        #[command(flatten)]
        t: T,
    },
    Message {
        #[arg(long, required = true)]
        to: Vec<X>,
        #[arg(long)]
        subject: String,
        #[command(flatten)]
        t: T,
        #[arg(long)]
        course: Option<X>,
    },
    Done {
        target: String,
    },
    Undone {
        target: String,
    },
    Note {
        #[arg(long)]
        date: String,
        #[arg(long)]
        title: String,
        #[command(flatten)]
        t: T,
        #[arg(long)]
        course: Option<X>,
    },
}
#[derive(Subcommand)]
enum Au {
    Setup {
        #[arg(long)]
        profile: Option<X>,
        #[arg(long)]
        no_open: bool,
    },
    Login {
        #[arg(long)]
        profile: Option<X>,
        #[arg(long)]
        url: String,
    },
    Status,
    List,
    Use {
        profile: String,
    },
    Logout {
        profile: Option<X>,
    },
}
#[derive(Subcommand)]
enum Cf {
    Alias {
        name: String,
        course: String,
    },
    Unalias {
        name: String,
    },
    Writes {
        #[arg(value_parser=["on","off"])]
        state: String,
    },
    Show,
}
pub fn main() {
    std::process::exit(run())
}
fn run() -> i32 {
    let c = match Cli::try_parse() {
        Ok(c) => c,
        Err(x) => {
            let _ = x.print();
            return if x.use_stderr() { 2 } else { 0 };
        }
    };
    if matches!(c.c, C::Prepare { .. } | C::Commit { .. })
        && (c.g.format == F::Tsv || !c.g.fields.is_empty())
    {
        println!("Approval previews and receipts require unprojected text or JSON.");
        return 2;
    }
    let f = if c.g.json { F::Json } else { c.g.format };
    let o = O {
        f,
        fl: c.g.fields.clone(),
        b: if matches!(c.c, C::Prepare { .. } | C::Commit { .. }) {
            usize::MAX
        } else {
            c.g.budget.max(500)
        },
    };
    let structured = matches!(c.c, C::Focus { .. } | C::Open { .. } | C::Verify { .. });
    match go(c, &o) {
        Ok(s) => {
            print!("{s}");
            if structured
                && let Ok(v) = serde_json::from_str::<J>(&s)
                && v["ok"] == false
            {
                return KT
                    .iter()
                    .find(|(name, _)| v["error"] == *name)
                    .map_or(1, |x| x.1);
            }
            0
        }
        Err(x) => {
            let f = if structured { F::Json } else { f };
            print!("{}", re(&x, f));
            if f == F::Json {
                println!()
            }
            x.k.x()
        }
    }
}
fn deliver(context: &mut Cx, view: V, o: &O) -> R<X> {
    let mut output = view.mk.clone().unwrap_or_else(|| rn(&view, o));
    let safe = view.mk.is_none()
        && view.gaps.is_empty()
        && o.fl.is_empty()
        && o.f != F::Tsv
        && !output.contains("cut at budget")
        && !output.contains("\"code\":\"budget\"");
    if !output.ends_with('\n') {
        output.push('\n')
    }
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(output.as_bytes())?;
    stdout.flush()?;
    if safe && let Some((co, seq)) = view.ack {
        context.scur(&co, seq)
    }
    Ok(String::new())
}
fn go(c: Cli, o: &O) -> R<X> {
    use Fr;
    let g = c.g;
    let fr = if g.offline {
        Fr::Off
    } else if g.fresh {
        Fr::Force
    } else if let Some(a) = &g.max_age {
        Fr::Max(pd(a).ok_or_else(|| us("--max-age takes 30s, 10m, 2h"))?)
    } else {
        Fr::Def
    };
    let pf = g.profile.as_deref();
    let r = |v: V| match &v.mk {
        Some(m) => f!("{m}\n"),
        None => {
            let mut t = rn(&v, o);
            if !t.ends_with('\n') {
                t.push('\n')
            }
            t
        }
    };
    if g.connection_file.is_some()
        && matches!(
            c.c,
            C::Auth { .. }
                | C::Prepare { .. }
                | C::Commit { .. }
                | C::Config { .. }
                | C::Doctor
                | C::Api { .. }
                | C::Integrate { .. }
        )
    {
        return Err(us("--connection-file is for read commands only"));
    }
    let volatile = matches!(c.c, C::Session { memory_only: true });
    let cx = || -> R<Cx> {
        let account = match &g.connection_file {
            Some(file) => connection_file(file)?,
            None => la(pf)?,
        };
        if volatile {
            let secret = account.tok()?;
            Cx::create(account, fr, secret, true)
        } else {
            Cx::new(account, fr)
        }
    };
    let agent = |request: J| -> R<X> {
        let mut en = Engine::from_context(cx()?);
        Ok(en.execute(request).to_string() + "\n")
    };
    match c.c {
        C::Focus {
            view,
            course,
            query,
            days,
            limit,
            offset,
            columns,
            remote,
        } => agent(
            json!({"op":"focus","view":view,"course":course,"query":query,"days":days,"limit":limit,"offset":offset,"columns":columns,"remote":remote}),
        ),
        C::Open { refs, course, need } => {
            agent(json!({"op":"open","refs":refs,"course":course,"need":need}))
        }
        C::Verify {
            target,
            check,
            file,
            attempt,
        } => agent(
            json!({"op":"verify","target":target,"check":check,"file":file,"attempt":attempt}),
        ),
        C::Capabilities => Ok(engine::capabilities().to_string() + "\n"),
        C::Session { .. } => engine::session(cx()?),
        #[cfg(feature = "hosted")]
        C::Serve { config, port } => hosted::serve(&config, port),

        C::Auth { c } => auth(c),
        C::Integrate {
            host,
            dry_run,
            remove,
            skill_only,
        } => integ(&host, dry_run, remove, skill_only),
        C::Guide { topic } => guide(topic.as_deref()),
        C::Doctor => doctor(la(pf).ok().as_ref(), g.offline).map(r),
        C::Config { c } => config(c, &la(pf)?),
        C::Brief {
            days,
            course,
            consumer,
            peek,
            quiet_unless_new,
        } => {
            let mut context = cx()?;
            let view = brief(
                &mut context,
                days.clamp(1, 60),
                course,
                &consumer,
                peek,
                quiet_unless_new,
            )?;
            deliver(&mut context, view, o)
        }
        C::Due {
            days,
            from,
            to,
            missing,
            all,
            by_day,
            course,
            limit,
        } => due(
            &mut cx()?,
            days,
            from,
            to,
            missing,
            all,
            by_day,
            course,
            limit,
        )
        .map(r),
        C::Grades { course } => grades(&mut cx()?, course).map(r),
        C::Changes {
            consumer,
            peek,
            course,
        } => {
            let mut context = cx()?;
            let view = changes(&mut context, &consumer, peek, course)?;
            deliver(&mut context, view, o)
        }
        C::Show { refs, full } => show(&mut cx()?, &refs, full).map(r),
        C::Find {
            query,
            kind,
            course,
            limit,
        } => find(&mut cx()?, &query.join(" "), kind, course, limit).map(r),
        C::Get { refs, to } => get(&mut cx()?, &refs, &to).map(r),
        C::Course {
            course,
            modules,
            syllabus,
        } => crv(&mut cx()?, &course, modules, syllabus).map(r),
        C::Sync { if_stale, quiet } => {
            let v = sync(&mut cx()?, if_stale)?;
            Ok(if quiet { X::new() } else { r(v) })
        }
        C::Api {
            path,
            params,
            query,
        } => api(&mut cx()?, &path, &params, query),
        C::Prepare { op } => prepare(&mut cx()?, op).map(r),
        C::Commit { token, summary } => commit(&mut cx()?, &token, &summary).map(r),
        C::History { limit } => history(&cx()?, limit).map(r),
    }
}
#[cfg(test)]
mod t1 {
    use super::*;
    #[test]
    fn base() {
        assert_eq!(
            (K::Ar.x(), K::Su.x(), K::Su.r(), K::Pi.r(), K::Rl.r()),
            (3, 9, false, false, true)
        );
        assert_eq!(
            (pd("15m"), pd("2d"), pd("0"), pd("x")),
            (Some(900), Some(172800), Some(0), None)
        );
        assert_eq!(
            (ag(40), ag(7200), fnum(24.98), fnum(25.0)),
            ("40s".into(), "2h".into(), "24.98".into(), "25".into())
        )
    }
}
