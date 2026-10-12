//! The command line: the single source for `--help`, `canvas guide`, and the skill check.
//! Global flags work anywhere, but documentation always puts them AFTER the subcommand so agent
//! hosts can allow `canvas brief *` and still ask before `canvas commit *`.
use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Parser, Debug)]
#[command(name = "canvas", version, about = "A student's Canvas LMS for AI agents. Start with `canvas brief`.", long_about = None, disable_help_subcommand = true)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
    #[command(flatten)]
    pub global: Global,
}

#[derive(Args, Debug, Clone)]
pub struct Global {
    /// Output: text (default, compact), json, or tsv (tables, tab-separated)
    #[arg(long, global = true, value_enum, env = "CANVAS_FORMAT", default_value = "text")]
    pub format: FormatArg,
    /// Shorthand for --format json
    #[arg(long, global = true)]
    pub json: bool,
    /// Keep only these fields in rows (comma separated, e.g. ref,title,due)
    #[arg(long, global = true, value_delimiter = ',')]
    pub fields: Vec<String>,
    /// Answer only from saved data; never call Canvas
    #[arg(long, global = true, conflicts_with_all = ["fresh", "max_age"])]
    pub offline: bool,
    /// Refresh everything this command needs from Canvas
    #[arg(long, global = true)]
    pub fresh: bool,
    /// Refresh data older than this (e.g. 30s, 10m, 2h)
    #[arg(long, global = true)]
    pub max_age: Option<String>,
    /// Canvas profile to use (default: CANVAS_PROFILE or the saved default)
    #[arg(long, global = true)]
    pub profile: Option<String>,
    /// Maximum output size in bytes for text
    #[arg(long, global = true, default_value_t = 8000)]
    pub budget: usize,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum FormatArg {
    Text,
    Json,
    Tsv,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Everything that matters now: due soon, missing, new grades and changes, announcements, course grades
    Brief {
        /// Look this many days ahead
        #[arg(long, default_value_t = 7)]
        days: i64,
        /// Only this course (code, nickname, name, or c123)
        #[arg(long)]
        course: Option<String>,
        /// Whose "since last check" this is (e.g. morning for a scheduled job)
        #[arg(long, default_value = "default")]
        consumer: String,
        /// Show new changes without marking them seen
        #[arg(long)]
        peek: bool,
        /// Print only this marker when nothing changed (e.g. NO_REPLY for OpenClaw cron)
        #[arg(long, value_name = "MARKER")]
        quiet_unless_new: Option<String>,
    },
    /// Unfinished work by due date (or --missing, --all, --by-day)
    Due {
        /// Days ahead from today (default 7)
        #[arg(long)]
        days: Option<i64>,
        /// Start day: YYYY-MM-DD, today, tomorrow
        #[arg(long)]
        from: Option<String>,
        /// End day (inclusive)
        #[arg(long)]
        to: Option<String>,
        /// Only missing or overdue work
        #[arg(long)]
        missing: bool,
        /// Include submitted and graded work
        #[arg(long)]
        all: bool,
        /// Group by day (weekly planning)
        #[arg(long)]
        by_day: bool,
        #[arg(long)]
        course: Option<String>,
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Course grades, or one course's groups, graded work, and what is left
    Grades {
        /// Course code, nickname, name, or c123
        course: Option<String>,
    },
    /// What changed since this consumer last checked (grades, due dates, new work, announcements)
    Changes {
        #[arg(long, default_value = "default")]
        consumer: String,
        /// Do not mark changes as seen
        #[arg(long)]
        peek: bool,
        #[arg(long)]
        course: Option<String>,
    },
    /// Show items in detail: a123 d7 n8 q5 f9 p45:slug v3, or Canvas links
    Show {
        #[arg(required = true)]
        refs: Vec<String>,
        /// Everything needed to do the work: full instructions, rubric, feedback, linked files
        #[arg(long)]
        full: bool,
    },
    /// Search assignments, announcements, files, pages, and courses
    Find {
        #[arg(required = true)]
        query: Vec<String>,
        /// assignment, quiz, discussion, announcement, file, page, course
        #[arg(long, value_delimiter = ',')]
        kind: Vec<String>,
        #[arg(long)]
        course: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Download Canvas files (f-refs or file links) into a folder, then read them with your own tools
    Get {
        #[arg(required = true)]
        refs: Vec<String>,
        /// Destination folder (created if missing)
        #[arg(long, default_value = ".")]
        to: std::path::PathBuf,
        /// Replace existing files instead of adding a numbered copy
        #[arg(long)]
        overwrite: bool,
    },
    /// One course: teachers, grade, what is left; --syllabus and --modules on request
    Course {
        course: String,
        #[arg(long)]
        modules: bool,
        #[arg(long)]
        syllabus: bool,
    },
    /// Refresh the local snapshot now (useful from hooks and scheduled jobs)
    Sync {
        /// Only if the snapshot is older than this (e.g. 15m)
        #[arg(long)]
        if_stale: Option<String>,
        #[arg(long)]
        quiet: bool,
    },
    /// Read-only Canvas API escape hatch: GET /api/v1/... or a GraphQL query (mutations refused)
    Api {
        /// API path such as /api/v1/users/self/todo, or `graphql`
        path: String,
        /// Query parameters as key=value (repeatable)
        #[arg(long = "param", value_name = "KEY=VALUE")]
        params: Vec<String>,
        /// GraphQL query text, or @file
        #[arg(long)]
        query: Option<String>,
    },
    /// Preview a Canvas change (submit, comment, reply, message, done, undone, note). Changes nothing.
    Prepare {
        #[command(subcommand)]
        op: PrepareOp,
    },
    /// Apply a prepared change after the user approved its preview: `canvas commit <token> '<summary>'`
    Commit { token: String, summary: String },
    /// Canvas changes this tool has made (audit log)
    History {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Sign in and manage profiles (run by the user in their own terminal)
    Auth {
        #[command(subcommand)]
        command: AuthCommand,
    },
    /// Course nicknames and the write switch
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Install the canvas-lms skill for claude, codex, openclaw, or all (and Codex rules)
    Integrate {
        host: String,
        /// Show what would be written without writing
        #[arg(long)]
        dry_run: bool,
        /// Remove what integrate installed
        #[arg(long)]
        remove: bool,
    },
    /// Agent-oriented documentation: overview, refs, output, errors, writes, recipes
    Guide { topic: Option<String> },
    /// Diagnose setup: credentials, network, sandbox, cache folders
    Doctor,
}

#[derive(Args, Debug, Clone)]
pub struct TextArgs {
    /// The text to send
    #[arg(long)]
    pub text: Option<String>,
    /// Read the text from a file (`-` for stdin)
    #[arg(long)]
    pub text_file: Option<std::path::PathBuf>,
}

#[derive(Subcommand, Debug)]
pub enum PrepareOp {
    /// Submit to an assignment: exactly one of --text/--text-file, --url, --file
    Submit {
        target: String,
        #[command(flatten)]
        text: TextArgs,
        #[arg(long)]
        url: Option<String>,
        #[arg(long)]
        file: Option<std::path::PathBuf>,
    },
    /// Comment on your submission for an assignment
    Comment {
        target: String,
        #[command(flatten)]
        text: TextArgs,
    },
    /// Reply to a discussion (d-ref or a graded discussion's a-ref)
    Reply {
        target: String,
        #[command(flatten)]
        text: TextArgs,
    },
    /// Send an inbox message: --to teachers:<course> or a user id (repeatable)
    Message {
        #[arg(long, required = true)]
        to: Vec<String>,
        #[arg(long)]
        subject: String,
        #[command(flatten)]
        text: TextArgs,
        #[arg(long)]
        course: Option<String>,
    },
    /// Mark an assignment done in your planner (only you see this)
    Done { target: String },
    /// Mark an assignment not done in your planner
    Undone { target: String },
    /// Add a personal planner note
    Note {
        #[arg(long)]
        date: String,
        #[arg(long)]
        title: String,
        #[command(flatten)]
        text: TextArgs,
        #[arg(long)]
        course: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum AuthCommand {
    /// Open a private local page to enter the Canvas address and token
    Setup {
        #[arg(long)]
        profile: Option<String>,
        /// Print the link instead of opening a browser (SSH, headless)
        #[arg(long)]
        no_open: bool,
    },
    /// Type the token in this terminal (hidden), or pipe it on stdin
    Login {
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        url: String,
    },
    Status,
    List,
    Use {
        profile: String,
    },
    Logout {
        profile: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum ConfigCommand {
    /// Nickname a course: `canvas config alias bio "AP Biology"`
    Alias {
        name: String,
        course: String,
    },
    Unalias {
        name: String,
    },
    /// Allow or forbid Canvas writes for this profile (turning on needs a person at a terminal)
    Writes {
        state: OnOff,
    },
    Show,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum OnOff {
    On,
    Off,
}
