//! Write path end to end: prepare → approve → commit, against a stateful mock Canvas.
mod mock;

use mock::{Canvas, Fixture};
use std::process::Command;

struct Run {
    code: i32,
    stdout: String,
}

fn canvas(home: &std::path::Path, base: &str, writes: bool, args: &[&str]) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_canvas"));
    command.args(args).env("CANVAS_HOME", home).env("CANVAS_BASE_URL", base).env("CANVAS_ACCESS_TOKEN", "test-token").env_remove("CANVAS_READ_ONLY").env_remove("CANVAS_FORMAT").env_remove("CODEX_SANDBOX_NETWORK_DISABLED");
    if writes {
        command.env("CANVAS_ALLOW_WRITES", "1");
    } else {
        command.env_remove("CANVAS_ALLOW_WRITES");
    }
    let output = command.output().expect("run canvas");
    Run { code: output.status.code().unwrap_or(-1), stdout: String::from_utf8_lossy(&output.stdout).into() }
}

fn temp() -> std::path::PathBuf {
    // A counter, not the clock: macOS time has microsecond resolution and tests run in parallel.
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("canvas-w-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The commit line printed by prepare (after "run: ").
fn commit_args(prepare_output: &str) -> (String, String) {
    let line = prepare_output.lines().find(|l| l.trim_start().starts_with("command: canvas commit ")).expect("commit line");
    let rest = line.trim_start().trim_start_matches("command: canvas commit ");
    let (token, summary) = rest.split_once(' ').unwrap();
    (token.to_string(), summary.trim_matches('\'').to_string())
}

#[test]
fn text_submission_is_previewed_gated_committed_once_and_verified() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    let prepared = canvas(&home, &mock.base, false, &["prepare", "submit", "a101", "--text", "My lab report.\n\nResults section."]);
    assert_eq!(prepared.code, 0, "{}", prepared.stdout);
    assert!(prepared.stdout.contains("PREVIEW (Canvas unchanged)"), "{}", prepared.stdout);
    assert!(prepared.stdout.contains("attempt: 1 of 2"), "{}", prepared.stdout);
    assert!(prepared.stdout.contains("Writes are OFF"), "{}", prepared.stdout);
    assert!(mock.fixture().posts.is_empty(), "prepare never writes");
    let (token, summary) = commit_args(&prepared.stdout);
    assert_eq!(summary, "submit a101 text 5 words");

    let blocked = canvas(&home, &mock.base, false, &["commit", &token, &summary]);
    assert_eq!(blocked.code, 7, "writes off: {}", blocked.stdout);
    assert!(blocked.stdout.contains("writes_disabled"));

    let wrong = canvas(&home, &mock.base, true, &["commit", &token, "submit a101 text 999 words"]);
    assert_eq!(wrong.code, 8, "summary must match: {}", wrong.stdout);

    let done = canvas(&home, &mock.base, true, &["commit", &token, &summary]);
    assert_eq!(done.code, 0, "{}", done.stdout);
    assert!(done.stdout.contains("DONE") && done.stdout.contains("attempt 1 in Canvas"), "{}", done.stdout);
    assert_eq!(mock.fixture().posts.len(), 1);
    assert!(mock.fixture().posts[0].contains("<p>My lab report.</p><p>Results section.</p>"), "{:?}", mock.fixture().posts);

    let again = canvas(&home, &mock.base, true, &["commit", &token, &summary]);
    assert_eq!(again.code, 8, "single use: {}", again.stdout);
    assert_eq!(mock.fixture().posts.len(), 1, "never written twice");

    let history = canvas(&home, &mock.base, false, &["history"]);
    assert!(history.stdout.contains("done") && history.stdout.contains("submit a101"), "{}", history.stdout);
}

#[test]
fn a_failed_write_is_uncertain_and_never_replayed() {
    let mock = Canvas::start(Fixture { fail_writes: Some(502), ..Fixture::default() });
    let home = temp();
    let prepared = canvas(&home, &mock.base, true, &["prepare", "submit", "a101", "--text", "hello"]);
    let (token, summary) = commit_args(&prepared.stdout);
    let failed = canvas(&home, &mock.base, true, &["commit", &token, &summary]);
    assert_eq!(failed.code, 9, "{}", failed.stdout);
    assert!(failed.stdout.contains("state_uncertain") && failed.stdout.contains("Do NOT retry"), "{}", failed.stdout);
    mock.update(|f| f.fail_writes = None);
    let retry = canvas(&home, &mock.base, true, &["commit", &token, &summary]);
    assert_eq!(retry.code, 9, "an uncertain plan cannot be replayed: {}", retry.stdout);
    assert_eq!(mock.fixture().posts.len(), 1);
}

#[test]
fn a_rejected_write_says_nothing_changed() {
    let mock = Canvas::start(Fixture { fail_writes: Some(422), ..Fixture::default() });
    let home = temp();
    let prepared = canvas(&home, &mock.base, true, &["prepare", "submit", "a101", "--text", "hello"]);
    let (token, summary) = commit_args(&prepared.stdout);
    let rejected = canvas(&home, &mock.base, true, &["commit", &token, &summary]);
    assert_eq!(rejected.code, 2, "{}", rejected.stdout);
    assert!(rejected.stdout.contains("nothing changed"), "{}", rejected.stdout);
}

#[test]
fn file_submissions_upload_then_submit_and_detect_file_changes() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    let file = home.join("lab4.pdf");
    std::fs::write(&file, b"%PDF-1.4 test").unwrap();
    let prepared = canvas(&home, &mock.base, true, &["prepare", "submit", "a101", "--file", file.to_str().unwrap()]);
    assert_eq!(prepared.code, 0, "{}", prepared.stdout);
    let (token, summary) = commit_args(&prepared.stdout);
    assert_eq!(summary, "submit a101 file lab4.pdf 1KB");

    std::fs::write(&file, b"%PDF-1.4 changed").unwrap();
    let changed = canvas(&home, &mock.base, true, &["commit", &token, &summary]);
    assert_eq!(changed.code, 8, "edited file invalidates the plan: {}", changed.stdout);
    assert!(mock.fixture().posts.is_empty());

    let prepared = canvas(&home, &mock.base, true, &["prepare", "submit", "a101", "--file", file.to_str().unwrap()]);
    let (token, summary) = commit_args(&prepared.stdout);
    let done = canvas(&home, &mock.base, true, &["commit", &token, &summary]);
    assert_eq!(done.code, 0, "{}", done.stdout);
    let posts = mock.fixture().posts;
    assert!(posts[0].starts_with("upload "), "{posts:?}");
    assert!(posts[1].contains("\"file_ids\":[\"555\"]"), "{posts:?}");
}

#[test]
fn replies_go_to_graded_discussions_and_quizzes_are_refused() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    let prepared = canvas(&home, &mock.base, true, &["prepare", "reply", "a104", "--text", "I agree because the data shows it."]);
    assert_eq!(prepared.code, 0, "{}", prepared.stdout);
    let (token, summary) = commit_args(&prepared.stdout);
    assert!(summary.starts_with("reply d301"), "{summary}");
    let done = canvas(&home, &mock.base, true, &["commit", &token, &summary]);
    assert_eq!(done.code, 0, "{}", done.stdout);
    assert!(done.stdout.contains("reply e9 posted"), "{}", done.stdout);

    let read_only = Command::new(env!("CARGO_BIN_EXE_canvas")).args(["commit", "p_00000000000000000000", "x"]).env("CANVAS_HOME", &home).env("CANVAS_BASE_URL", &mock.base).env("CANVAS_ACCESS_TOKEN", "t").output().unwrap();
    assert_eq!(read_only.status.code(), Some(8));
}

#[test]
fn private_files_are_never_sent_and_previews_are_complete() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    let secret = home.join("config").join("notes.txt");
    std::fs::create_dir_all(secret.parent().unwrap()).unwrap();
    std::fs::write(&secret, "token 1234~abc").unwrap();
    let refused = canvas(&home, &mock.base, true, &["prepare", "comment", "a101", "--text-file", secret.to_str().unwrap()]);
    assert_eq!(refused.code, 7, "config folder is private: {}", refused.stdout);
    let hidden = home.join(".env");
    std::fs::write(&hidden, "SECRET=1").unwrap();
    let refused = canvas(&home, &mock.base, true, &["prepare", "submit", "a101", "--file", hidden.to_str().unwrap()]);
    assert_eq!(refused.code, 7, "hidden files are private: {}", refused.stdout);

    let long = home.join("essay.txt");
    let text = format!("{} THE-END", "word ".repeat(4000));
    std::fs::write(&long, &text).unwrap();
    let prepared = canvas(&home, &mock.base, true, &["prepare", "submit", "a101", "--text-file", long.to_str().unwrap()]);
    assert_eq!(prepared.code, 0, "{}", prepared.stdout);
    assert!(prepared.stdout.contains("THE-END"), "the whole text is previewed despite the default budget");
    assert!(prepared.stdout.contains("command: canvas commit "), "the commit line is never cut");
}
