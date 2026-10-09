use canvas_lms_agent::eval::{EvalError, EvalReport, load_cases, load_scenarios, load_snapshot, run_fixture_eval, validate_corpus};
use clap::Parser;
use std::path::PathBuf;
#[derive(Debug, Parser)]
#[command(name = "canvas-eval", about = "Run deterministic Canvas architecture fixture evaluations")]
struct Args {
    #[arg(long, default_value = "json", value_parser = ["json", "markdown"])]
    format: String,
    #[arg(long, default_value = "benchmarks/cases.jsonl")]
    cases: PathBuf,
    #[arg(long, default_value = "benchmarks/fixtures")]
    fixtures: PathBuf,
}
fn main() {
    match run() {
        Ok(report) if report.hard_gate_violations.is_empty() => {}
        Ok(_) => std::process::exit(2),
        Err(error) => {
            eprintln!("canvas-eval: {error}");
            // Exit 3 (not 2) so a missing corpus is never confused with a quality-gate failure.
            std::process::exit(3);
        }
    }
}
fn run() -> Result<EvalReport, EvalError> {
    let args = Args::parse();
    for required in [args.cases.clone(), args.fixtures.join("before.json"), args.fixtures.join("after.json"), args.fixtures.join("scenarios.json")] {
        if !required.is_file() {
            eprintln!("canvas-eval: missing fixture {}. The evaluation corpus is not bundled with this repository; pass --cases and --fixtures to point at a local copy (see BENCHMARKS.md).", required.display());
            std::process::exit(3);
        }
    }
    let cases = load_cases(&args.cases)?;
    let before = load_snapshot(&args.fixtures.join("before.json"))?;
    let after = load_snapshot(&args.fixtures.join("after.json"))?;
    let scenarios = load_scenarios(&args.fixtures.join("scenarios.json"))?;
    validate_corpus(&cases, &scenarios, &before, &after)?;
    let report = run_fixture_eval(&cases, &scenarios, &before, &after);
    match args.format.as_str() {
        "json" => println!("{}", serde_json::to_string_pretty(&report).expect("report serializes")),
        "markdown" => println!("{}", markdown_report(&report)),
        _ => unreachable!("clap validates format"),
    }
    Ok(report)
}
fn markdown_report(report: &EvalReport) -> String {
    let mut output = String::new();
    output.push_str("# Canvas architecture evaluation\n\n");
    output.push_str(&format!("Cases: {} · task instances: {} · scenarios: {}\n\n", report.case_count, report.task_instance_count, report.scenario_count));
    output.push_str(&format!("{}\n\n", report.measured_vs_simulated));
    output.push_str("All candidates share a deterministic utterance-only reference router. Scenarios are the after-snapshot plus explicit transcript overlays; this does not measure an LLM or tool-schema selection.\n\n");
    output.push_str("| Candidate | Precision | Recall | Status (scored) | Completeness | Public calls | Transcript req/pages/retries | Body bytes | Tool-output bytes | State bytes | Safety disqualified | Quality qualified | Failures |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    for candidate in &report.candidates {
        output.push_str(&format!(
            "| `{}` | {:.3} | {:.3} | {:.3} ({}) | {:.3} | {} | {}/{}/{} | {} | {} | {} | {} | {} | {} |\n",
            candidate.candidate.label(),
            candidate.fact_precision,
            candidate.fact_recall,
            candidate.status_accuracy,
            candidate.status_scored_instances,
            candidate.completeness_accuracy,
            candidate.public_tool_calls,
            candidate.replay.requests,
            candidate.replay.pages,
            candidate.replay.retries,
            candidate.replay.response_bytes,
            candidate.serialized_model_visible_bytes,
            candidate.state_bytes,
            candidate.disqualified,
            candidate.quality_qualified,
            candidate.failures.len(),
        ));
    }
    output.push_str("\nAssessment-only axes: security/privacy/deployment/maintainability use the ordinal rubric in JSON and are not benchmark evidence.\n");
    if report.hard_gate_violations.is_empty() {
        output.push_str("\nPrototype screening gates: PASS\n");
    } else {
        output.push_str("\nPrototype screening gates: FAIL\n");
        for violation in &report.hard_gate_violations {
            output.push_str(&format!("- {violation}\n"));
        }
    }
    output
}
