//! End-to-end: the real `canvas` binary against a mock Canvas on loopback.
//! Asserts behaviour agents rely on: output shape, request counts, the warm path, change
//! detection, and exit codes.
mod mock;

use mock::{Canvas, Fixture};
use serde_json::Value;
use std::process::Command;

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

fn canvas(home: &std::path::Path, base: &str, args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_canvas")).args(args).env("CANVAS_HOME", home).env("CANVAS_BASE_URL", base).env("CANVAS_ACCESS_TOKEN", "test-token").env("CANVAS_TRACE", "1").env_remove("CANVAS_PROFILE").env_remove("CANVAS_FORMAT").env_remove("CODEX_SANDBOX_NETWORK_DISABLED").env("TZ", "UTC").output().expect("run canvas");
    Run { code: output.status.code().unwrap_or(-1), stdout: String::from_utf8_lossy(&output.stdout).into(), stderr: String::from_utf8_lossy(&output.stderr).into() }
}

fn temp() -> std::path::PathBuf {
    // A counter, not the clock: macOS time has microsecond resolution and tests run in parallel.
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("canvas-e2e-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn brief_is_one_call_then_served_locally_and_reports_changes() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    let first = canvas(&home, &mock.base, &["brief"]);
    assert_eq!(first.code, 0, "{}{}", first.stdout, first.stderr);
    let lines: Vec<&str> = first.stdout.lines().collect();
    assert!(lines[0].starts_with("canvas brief · ") && lines[0].ends_with(" · ok"), "{}", first.stdout);
    assert!(first.stdout.contains("Lab 4 report"), "due soon is listed: {}", first.stdout);
    assert!(first.stdout.contains("Reading response 3") && first.stdout.contains("missing"), "missing work is listed: {}", first.stdout);
    assert!(first.stdout.contains("BIO 91.2% A-"), "course grades are summarized: {}", first.stdout);
    assert!(first.stdout.contains("Lab moved"), "announcements are listed: {}", first.stdout);
    assert!(lines.last().unwrap().starts_with("NEXT canvas show a"), "{}", first.stdout);
    let cold = mock.requests();
    assert!(cold <= 7, "cold brief used {cold} requests: {:?}", mock.paths());
    assert!(mock.paths().iter().any(|p| p == "POST /api/graphql"), "work comes from one GraphQL query");

    let warm = canvas(&home, &mock.base, &["brief"]);
    assert_eq!(warm.code, 0);
    assert_eq!(mock.requests(), cold, "a warm brief makes no Canvas requests");

    mock.update(|f| {
        f.lab_score = Some(18.0);
        f.announcement_2 = true;
    });
    let changed = canvas(&home, &mock.base, &["brief", "--fresh"]);
    assert!(changed.stdout.contains("graded 18/20"), "{}", changed.stdout);
    assert!(changed.stdout.contains("announcement: Quiz Friday"), "{}", changed.stdout);
    let again = canvas(&home, &mock.base, &["changes", "--offline"]);
    assert!(again.stdout.contains("CHANGES (oldest first) (0)"), "brief already marked them seen: {}", again.stdout);
    let offline = canvas(&home, &mock.base, &["show", "a101", "--offline"]);
    assert_eq!(offline.code, 7, "--offline never calls Canvas: {}", offline.stdout);
}

#[test]
fn json_output_is_one_compact_object_with_projection() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    let run = canvas(&home, &mock.base, &["due", "--days", "14", "--json", "--fields", "ref,title,state"]);
    assert_eq!(run.code, 0, "{}", run.stdout);
    let value: Value = serde_json::from_str(run.stdout.trim()).expect("valid JSON");
    assert_eq!(value["ok"], true);
    assert_eq!(value["schema"], "canvas.v3");
    let first = &value["due"][0];
    assert_eq!(first.as_object().unwrap().keys().cloned().collect::<Vec<_>>(), vec!["ref", "state", "title"]);
}

#[test]
fn graphql_failure_falls_back_to_rest_per_course() {
    let mock = Canvas::start(Fixture { graphql_broken: true, ..Fixture::default() });
    let home = temp();
    let run = canvas(&home, &mock.base, &["due", "--days", "14"]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("Lab 4 report"), "{}", run.stdout);
    assert!(mock.paths().iter().any(|p| p.starts_with("GET /api/v1/courses/1/assignments")), "{:?}", mock.paths());
}

#[test]
fn errors_have_stable_codes_and_fixes() {
    let mock = Canvas::start(Fixture { token_rejected: true, ..Fixture::default() });
    let home = temp();
    let run = canvas(&home, &mock.base, &["brief"]);
    assert_eq!(run.code, 3, "{}", run.stdout);
    assert!(run.stdout.starts_with("ERROR auth_invalid"), "{}", run.stdout);
    assert!(run.stdout.contains("FIX "), "{}", run.stdout);
    let json = canvas(&home, &mock.base, &["brief", "--json"]);
    let value: Value = serde_json::from_str(json.stdout.trim()).unwrap();
    assert_eq!(value["error"]["code"], "auth_invalid");
    assert_eq!(value["error"]["retryable"], false);

    let offline = canvas(&temp(), &mock.base, &["brief", "--offline"]);
    assert_eq!(offline.code, 7, "nothing saved yet: {}", offline.stdout);
    let usage = canvas(&home, &mock.base, &["show", "zz9"]);
    assert_eq!(usage.code, 2, "{}", usage.stdout);
}

#[test]
fn sandboxed_network_fails_fast_or_serves_saved_data() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    assert_eq!(canvas(&home, &mock.base, &["brief"]).code, 0);
    let output = Command::new(env!("CARGO_BIN_EXE_canvas")).args(["brief", "--fresh"]).env("CANVAS_HOME", &home).env("CANVAS_BASE_URL", &mock.base).env("CANVAS_ACCESS_TOKEN", "t").env("CODEX_SANDBOX_NETWORK_DISABLED", "1").output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("STALE"), "saved data is served and labeled: {stdout}");
}

#[test]
fn show_full_gives_a_task_packet_and_never_marks_read() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    let run = canvas(&home, &mock.base, &["show", "a101", "--full"]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    for expected in ["ASSIGNMENT · Lab 4 report", "INSTRUCTIONS (untrusted)", "Use the template", "RUBRIC", "Analysis", "FEEDBACK", "Nice start", "f901"] {
        assert!(run.stdout.contains(expected), "missing {expected}: {}", run.stdout);
    }
    assert!(!run.stdout.contains("verifier="), "signed links are scrubbed");
    assert!(mock.paths().iter().all(|p| !p.contains("read_state")), "{:?}", mock.paths());
}

#[test]
fn find_and_grades_and_course_resolution() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    let find = canvas(&home, &mock.base, &["find", "lab", "reprot"]);
    assert!(find.stdout.contains("a101"), "typo-tolerant: {}", find.stdout);
    let grades = canvas(&home, &mock.base, &["grades", "bio"]);
    assert_eq!(grades.code, 0, "{}", grades.stdout);
    assert!(grades.stdout.contains("Labs") && grades.stdout.contains("40%"), "{}", grades.stdout);
    let ambiguous = canvas(&home, &mock.base, &["grades", "o"]);
    assert_eq!(ambiguous.code, 4, "{}", ambiguous.stdout);
}

#[test]
fn get_downloads_files_without_printing_signed_links() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    let dest = home.join("bio");
    let run = canvas(&home, &mock.base, &["get", "f901", "--to", dest.to_str().unwrap()]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert_eq!(std::fs::read_to_string(dest.join("Lab4 template.docx")).unwrap(), "DOCX-BYTES!");
    assert!(!run.stdout.contains("verifier"), "{}", run.stdout);
    let again = canvas(&home, &mock.base, &["get", "f901", "--to", dest.to_str().unwrap()]);
    assert!(again.stdout.contains("Lab4 template (2).docx"), "never overwrites: {}", again.stdout);
    #[allow(deprecated)]
    let outside = std::env::home_dir().unwrap();
    let refused = canvas(&home, &mock.base, &["get", "f901", "--to", outside.to_str().unwrap()]);
    assert_eq!(refused.code, 7, "downloads stay in the working or temp folder: {}", refused.stdout);
}

/// `cargo test --release --test cli warm_brief_timing -- --ignored --nocapture`
#[test]
#[ignore]
fn warm_brief_timing() {
    let mock = Canvas::start(Fixture::default());
    let home = temp();
    assert_eq!(canvas(&home, &mock.base, &["brief"]).code, 0);
    let before = mock.requests();
    let mut times: Vec<f64> = (0..30)
        .map(|_| {
            let started = std::time::Instant::now();
            assert_eq!(canvas(&home, &mock.base, &["brief", "--peek"]).code, 0);
            started.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    assert_eq!(mock.requests(), before);
    println!("warm brief: median {:.1} ms, p95 {:.1} ms, 0 requests", times[15], times[28]);
}
