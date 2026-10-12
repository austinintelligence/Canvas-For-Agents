#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(error) = canvas_lms_agent::app::run().await {
        let args = std::env::args().collect::<Vec<_>>();
        let json = args.windows(2).any(|pair| pair[0] == "--format" && pair[1] == "json") || args.iter().any(|arg| arg == "--format=json");
        if json {
            // Same envelope MCP hosts receive; commit/plan map to their tools so retry advice matches.
            let tool = match args.get(1).map(String::as_str) {
                Some("commit") => "school_commit",
                Some("plan") => "school_prepare",
                _ => "school",
            };
            let envelope = canvas_lms_agent::mcp::error_envelope(tool, &serde_json::Value::Null, &error);
            println!("{}", serde_json::to_string_pretty(&envelope).unwrap_or_default());
        } else {
            eprintln!("{error}");
        }
        std::process::exit(2);
    }
}
