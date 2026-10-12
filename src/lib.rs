//! canvas: a student's Canvas LMS for AI agents. One binary, a local snapshot, task-shaped commands.
pub mod admin;
pub mod atomic;
pub mod auth;
pub mod canvas;
pub mod cli;
pub mod config;
pub mod credentials;
pub mod err;
pub mod html;
pub mod integrate;
pub mod model;
pub mod out;
pub mod plan;
pub mod redact;
pub mod state;
pub mod store;
pub mod sync;
pub mod util;
pub mod views;

use clap::Parser;
use cli::{Cli, Command, FormatArg};
use err::{Error, Result};
use out::{Format, Options};
use sync::{Ctx, Freshness};

/// Run the CLI and return the process exit code.
pub fn run() -> i32 {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let _ = error.print();
            return if error.use_stderr() { 2 } else { 0 };
        }
    };
    let format = if cli.global.json {
        Format::Json
    } else {
        match cli.global.format {
            FormatArg::Text => Format::Text,
            FormatArg::Json => Format::Json,
            FormatArg::Tsv => Format::Tsv,
        }
    };
    let options = Options { format, fields: cli.global.fields.clone(), budget: cli.global.budget.max(500) };
    match dispatch(cli, &options) {
        Ok(output) => {
            print!("{output}");
            0
        }
        Err(error) => {
            print!("{}", out::render_error(&error, format));
            if format == Format::Json {
                println!();
            }
            error.code.exit()
        }
    }
}

fn freshness(global: &cli::Global) -> Result<Freshness> {
    Ok(if global.offline {
        Freshness::Offline
    } else if global.fresh {
        Freshness::Force
    } else if let Some(age) = &global.max_age {
        Freshness::MaxAge(util::parse_duration(age).ok_or_else(|| Error::usage("--max-age takes a duration like 30s, 10m, or 2h"))?)
    } else {
        Freshness::Default
    })
}

fn dispatch(cli: Cli, options: &Options) -> Result<String> {
    // A preview the user approves must never be cut short by the output budget.
    let preview_options;
    let options = if matches!(cli.command, Command::Prepare { .. }) {
        preview_options = Options { format: options.format, fields: Vec::new(), budget: usize::MAX };
        &preview_options
    } else {
        options
    };
    let global = cli.global.clone();
    let fresh = freshness(&global)?;
    let profile = global.profile.as_deref();
    let render = |view: out::View| -> String {
        match &view.empty_marker {
            Some(marker) => format!("{marker}\n"),
            None => {
                let mut text = out::render(&view, options);
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                text
            }
        }
    };
    let ctx = || -> Result<Ctx> { Ok(Ctx::new(config::load_active(profile)?, fresh)) };
    match cli.command {
        Command::Auth { command } => auth::run(command),
        Command::Integrate { host, dry_run, remove } => integrate::integrate(&host, dry_run, remove),
        Command::Guide { topic } => admin::guide(topic.as_deref()),
        Command::Doctor => {
            let active = config::load_active(profile).ok();
            admin::doctor(active.as_ref(), global.offline).map(render)
        }
        Command::Config { command } => admin::config_command(command, &config::load_active(profile)?),
        Command::Brief { days, course, consumer, peek, quiet_unless_new } => views::academic::brief(&mut ctx()?, views::academic::BriefArgs { days: days.clamp(1, 60), course, consumer, peek, quiet_unless_new }).map(render),
        Command::Due { days, from, to, missing, all, by_day, course, limit } => views::academic::due(&mut ctx()?, views::academic::DueArgs { days, from, to, missing, all, by_day, course, limit }).map(render),
        Command::Grades { course } => views::academic::grades(&mut ctx()?, course).map(render),
        Command::Changes { consumer, peek, course } => views::academic::changes(&mut ctx()?, &consumer, peek, course).map(render),
        Command::Show { refs, full } => views::show::show(&mut ctx()?, &refs, full).map(render),
        Command::Find { query, kind, course, limit } => views::find::find(&mut ctx()?, views::find::FindArgs { query: query.join(" "), kinds: kind, course, limit }).map(render),
        Command::Get { refs, to } => views::show::get(&mut ctx()?, &refs, &to).map(render),
        Command::Course { course, modules, syllabus } => views::course::course(&mut ctx()?, &course, modules, syllabus).map(render),
        Command::Sync { if_stale, quiet } => {
            let view = admin::sync(&mut ctx()?, if_stale)?;
            Ok(if quiet { String::new() } else { render(view) })
        }
        Command::Api { path, params, query } => admin::api(&mut ctx()?, &path, &params, query),
        Command::Prepare { op } => plan::prepare(&mut ctx()?, prepare_request(op)).map(render),
        Command::Commit { token, summary } => plan::commit(&mut ctx()?, &token, &summary).map(render),
        Command::History { limit } => plan::history(&ctx()?, limit).map(render),
    }
}

fn prepare_request(op: cli::PrepareOp) -> plan::Request {
    use canvas::write::Op;
    use cli::PrepareOp as P;
    let empty = plan::Request { op: Op::Done, target: None, text: None, text_file: None, url: None, file: None, to: Vec::new(), subject: None, date: None, title: None, course: None };
    match op {
        P::Submit { target, text, url, file } => plan::Request { op: Op::Submit, target: Some(target), text: text.text, text_file: text.text_file, url, file, ..empty },
        P::Comment { target, text } => plan::Request { op: Op::Comment, target: Some(target), text: text.text, text_file: text.text_file, ..empty },
        P::Reply { target, text } => plan::Request { op: Op::Reply, target: Some(target), text: text.text, text_file: text.text_file, ..empty },
        P::Message { to, subject, text, course } => plan::Request { op: Op::Message, to, subject: Some(subject), text: text.text, text_file: text.text_file, course, ..empty },
        P::Done { target } => plan::Request { op: Op::Done, target: Some(target), ..empty },
        P::Undone { target } => plan::Request { op: Op::Undone, target: Some(target), ..empty },
        P::Note { date, title, text, course } => plan::Request { op: Op::Note, date: Some(date), title: Some(title), text: text.text, text_file: text.text_file, course, ..empty },
    }
}
