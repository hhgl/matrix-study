//! Debug binary: runs the spec pipeline against the real 3GPP archive and
//! prints what the reader would get. Usage:
//! `cargo run --bin spec_check -- 38.331 [release] [version-code]`
use app_lib::spec;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let input = args.first().cloned().unwrap_or_else(|| "38.331".to_string());
    let release: u8 = args.get(1).and_then(|r| r.parse().ok()).unwrap_or(spec::DEFAULT_RELEASE);
    let spec = spec::parse_spec_id(&input).expect("spec id");
    let client = spec::client().expect("http client");
    let versions = spec::fetch_versions(&client, &spec).await.expect("versions");
    println!("{spec}: {} versions", versions.len());
    for rel in spec::RELEASES {
        if let Some(v) = spec::latest_released(&versions, *rel) {
            println!(
                "  Rel-{rel}: {} ({}) {} {}{}",
                v.version,
                v.code,
                v.date,
                v.size,
                if v.frozen { " frozen" } else { " draft" }
            );
        }
    }
    let chosen = match args.get(2) {
        Some(code) => versions
            .iter()
            .find(|v| v.code == *code)
            .cloned()
            .expect("version code"),
        None => spec::latest_released(&versions, release).expect("release"),
    };
    println!("chosen: {} ({})", chosen.version, chosen.code);
    let dir = std::env::temp_dir().join(format!("matrix-spec-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("source")).unwrap();
    let zip_path = dir.join("source").join(format!("{}-{}.zip", spec.replace('.', ""), chosen.code));
    let url = spec::version_url(&spec, &chosen.code);
    let t0 = std::time::Instant::now();
    spec::download_zip(&client, &url, &zip_path).await.expect("download");
    println!("downloaded {} in {:.1}s", zip_path.display(), t0.elapsed().as_secs_f64());
    let t1 = std::time::Instant::now();
    let docx = spec::unzip_docx(&zip_path, &dir.join("source")).expect("unzip");
    println!("docx: {} ({} bytes) in {:.1}s", docx.display(), std::fs::metadata(&docx).unwrap().len(), t1.elapsed().as_secs_f64());
    let t2 = std::time::Instant::now();
    let html = spec::run_pandoc(&docx, "check").expect("pandoc");
    println!("pandoc: {} bytes in {:.1}s", html.len(), t2.elapsed().as_secs_f64());
    let headings = spec::headings(&html);
    let toc = spec::toc_pages(&html);
    let bodies = spec::sectionize(&html, &headings);
    let meta = spec::SpecMeta {
        number: spec.clone(),
        title: spec::spec_title(&spec),
        release: chosen.release,
        version: chosen.version.clone(),
        code: chosen.code.clone(),
        published: chosen.date.clone(),
        url: url.clone(),
    };
    let index = spec::build_index(&meta, &headings, &toc);
    let chunks = spec::chunks(&headings, &bodies, &toc);
    println!("headings {} (with page: {}), toc entries {}, chunks {}", headings.len(), toc.len(), toc.iter().filter(|(_, p)| p.is_some()).count(), chunks.len());
    println!("chapters {}:", index.chapters.len());
    for c in index.chapters.iter().take(16) {
        println!("  [{}] {} — {} sections, first p.{}", c.number, c.title, c.sections.len(), c.sections.first().map(|s| s.pdf_page).unwrap_or(0));
    }
    println!("  … last: [{}] {} — {} sections", index.chapters.last().unwrap().number, index.chapters.last().unwrap().title, index.chapters.last().unwrap().sections.len());
    let with_page = index.chapters.iter().flat_map(|c| c.sections.iter()).filter(|s| s.pdf_page > 0).count();
    println!("sections with printed page: {with_page}");
    println!("sample chunk: {}", chunks.first().map(|c| c.text.lines().next().unwrap_or("").to_string()).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&dir);
}
