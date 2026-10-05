#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(error) = canvas_lms_agent::app::run().await {
        eprintln!("{error}");
        std::process::exit(2);
    }
}
