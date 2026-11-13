// Verifies the asset-protocol scope glob semantics that the app relies on:
// course folders contain Chinese names, spaces and exotic characters (the
// U+29F8 ⧸ in the original textbook file name). Tauri's fs::Scope uses the
// `glob` crate with the same MatchOptions.
//
// The test builds its own media folder so it runs on any machine — the app's
// default scope is `$VIDEO/**`, and every real course directory is added at
// runtime via `asset_protocol_scope().allow_directory`.

use glob::MatchOptions;
use std::path::Path;

const OPTS: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

#[test]
fn scope_matches_chinese_and_spaced_file_names() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("工程矩阵理论 第二版.pdf");
    let video = dir.path().join("p01 - 【工程矩阵理论】第0章 ⧸ 复习.mp4");
    std::fs::write(&pdf, b"%PDF-1.4").unwrap();
    std::fs::write(&video, b"fake").unwrap();

    let pattern = glob::Pattern::new(&format!("{}/**", dir.path().display())).unwrap();
    assert!(pattern.matches_path_with(&pdf, OPTS), "scope must match {pdf:?}");
    assert!(
        pattern.matches_path_with(&video, OPTS),
        "scope must match {video:?}"
    );
}

#[test]
fn scope_does_not_match_outside_the_course_folder() {
    let dir = tempfile::tempdir().unwrap();
    let pattern = glob::Pattern::new(&format!("{}/**", dir.path().display())).unwrap();
    assert!(!pattern.matches_path_with(Path::new("/etc/passwd"), OPTS));
    let sibling = dir.path().parent().unwrap().join("secret.mp4");
    assert!(!pattern.matches_path_with(&sibling, OPTS));
}

#[test]
fn shipped_config_has_no_author_specific_paths() {
    let conf: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let scope = conf["app"]["security"]["assetProtocol"]["scope"]
        .as_array()
        .expect("scope array");
    assert!(!scope.is_empty(), "asset scope must not be empty");
    for entry in scope {
        let entry = entry.as_str().unwrap();
        assert!(
            !entry.starts_with("/Users/"),
            "author-specific path leaked into the config: {entry}"
        );
    }
}
