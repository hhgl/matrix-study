//! Debug helper: fetch a paper from arXiv, build the reading tree and print a
//! summary — without touching the app's library. Useful to check what the
//! importer will produce before adding the course in the UI.
//!
//! ```sh
//! cargo run --bin probe_paper -- 2310.06825 [/tmp/out]
//! ```

use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(input) = args.next() else {
        eprintln!("用法：probe_paper <arXiv id 或链接> [输出目录]");
        std::process::exit(2);
    };
    let out = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("matrixstudy-paper"));
    let id = app_lib::paper::arxiv_id(&input).unwrap_or_else(|| {
        eprintln!("无法识别 arXiv 编号：{input}");
        std::process::exit(2);
    });
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async move {
        let client = app_lib::paper::client().expect("http client");
        let abs = app_lib::paper::fetch_text(&client, &format!("{}{id}", app_lib::paper::ABS_URL))
            .await
            .expect("abs page");
        let mut meta = app_lib::paper::parse_abs_page(&abs, &id).expect("metadata");
        println!("标题：{}", meta.title);
        println!("作者：{}", meta.authors.join("; "));
        println!("年份：{:?}", meta.year);
        println!("摘要：{}…", meta.abstract_.chars().take(120).collect::<String>());
        let html = app_lib::paper::fetch_html(&client, &id).await.expect("html");
        println!("HTML 版：{}", html.is_some());
        std::fs::create_dir_all(&out).expect("out dir");
        let pdf = out.join(app_lib::paper::PDF_FILE);
        let bytes = app_lib::paper::download_pdf(&client, &id, &pdf)
            .await
            .expect("pdf");
        println!("PDF：{} 字节 -> {}", bytes, pdf.display());
        let pages = app_lib::paper::pdf_page_texts(&pdf).expect("pdf text");
        println!("PDF 页数：{}", pages.len());
        let (index, sections) = app_lib::paper::compose(&mut meta, html.as_deref(), &pages);
        println!(
            "章节：{} 章 / {} 节 / {} 个正文块",
            index.chapters.len(),
            index.chapters.iter().map(|c| c.sections.len()).sum::<usize>(),
            sections.len()
        );
        for chapter in index.chapters.iter().take(6) {
            println!("  {} {}", chapter.number, chapter.title);
            for section in chapter.sections.iter().take(4) {
                println!("    {} {} (p.{})", section.number, section.title, section.pdf_page);
            }
        }
        std::fs::create_dir_all(out.join("data")).expect("data dir");
        std::fs::write(
            out.join("data").join("index.json"),
            serde_json::to_string_pretty(&index).expect("index json"),
        )
        .expect("write index");
        app_lib::paper::write_meta(&out.join("data"), &meta).expect("write meta");
        app_lib::paper::write_text(&out.join("data"), &sections).expect("write text");
        println!(
            "检索块：{}",
            app_lib::paper::chunks_from_sections(&sections).len()
        );
    });
}
