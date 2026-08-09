// Verifies the asset-protocol scope glob in tauri.conf.json actually matches
// the real media files (Chinese names, spaces, the U+29F8 ⧸ character).
// Tauri's fs::Scope uses the `glob` crate with the same MatchOptions.

use glob::MatchOptions;
use std::path::Path;

const SCOPE_DIR: &str = "/Users/hangl/Videos/MatrixTheory-Bilibili";
const OPTS: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

#[test]
fn scope_matches_real_pdf_and_videos() {
    let dir = Path::new(SCOPE_DIR);
    // mirror the conf: ["<dir>/**"]
    let pattern = glob::Pattern::new(&format!("{SCOPE_DIR}/**")).unwrap();

    // PDF
    let pdf = dir.join("工程矩阵理论第二版.pdf");
    assert!(pdf.exists(), "PDF must exist at {pdf:?}");
    assert!(pattern.matches_path_with(&pdf, OPTS), "scope must match PDF");

    // every mp4 in the real dir
    let mut count = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) == Some("mp4") {
            count += 1;
            assert!(
                pattern.matches_path_with(&path, OPTS),
                "scope must match video {}",
                path.display()
            );
        }
    }
    assert!(count >= 16, "expected at least 16 videos, found {count}");
}

#[test]
fn scope_does_not_match_outside_media_dir() {
    let pattern = glob::Pattern::new(&format!("{SCOPE_DIR}/**")).unwrap();
    assert!(!pattern.matches_path_with(Path::new("/etc/passwd"), OPTS));
    assert!(!pattern.matches_path_with(
        Path::new("/Users/hangl/Videos/other/secret.mp4"),
        OPTS
    ));
}
