//! Debug helper: read the arXiv discovery feed the way the「探索」tab does.
//!
//! ```sh
//! cargo run --bin discover_check --                       # newest cs.LG
//! cargo run --bin discover_check -- "sliding window"      # keyword search
//! cargo run --bin discover_check -- "au:Yann LeCun"       # author feed
//! cargo run --bin discover_check -- "" cs.CV 6            # category, N rows
//! ```

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let input = args.next().unwrap_or_default();
    let category = args.next().unwrap_or_default();
    let max: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(8);
    let kind = app_lib::paper::FeedKind::from_input(&input, &category);
    let client = app_lib::paper::client().expect("http client");
    let started = std::time::Instant::now();
    match app_lib::paper::fetch_feed(&client, &kind, max).await {
        Ok(feed) => {
            println!(
                "[{} ms] query {} → {} of {} total",
                started.elapsed().as_millis(),
                feed.query,
                feed.papers.len(),
                feed.total
            );
            for p in &feed.papers {
                println!(
                    "{}  {}  | {} | {} | {} authors | comment: {}",
                    p.published, p.arxiv_id, p.title, p.primary_category, p.authors.len(), p.comment
                );
            }
        }
        Err(error) => {
            eprintln!("failed: {error}");
            std::process::exit(1);
        }
    }
}
