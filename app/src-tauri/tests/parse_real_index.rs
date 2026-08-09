// Integration smoke test: the shipped data/index.json must parse into the
// models::Index type and satisfy basic invariants.
use std::path::Path;

#[test]
fn shipped_index_parses_and_is_consistent() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = root.join("..").join("src").join("data").join("index.json");
    let json = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let idx: app_lib::models::Index =
        serde_json::from_str(&json).expect("index.json should parse");

    assert!(!idx.chapters.is_empty(), "chapters");
    assert_eq!(idx.episodes.len(), 16, "16 episodes");

    // page offset is used consistently: pdfPage = bookPage + offset.
    for ch in &idx.chapters {
        for s in &ch.sections {
            assert_eq!(s.pdf_page, s.book_page + idx.textbook.page_offset,
                "section {} pdf/book page mismatch", s.number);
        }
    }

    // every segment's section must exist in the TOC; times must be ordered.
    let section_nums: std::collections::HashSet<_> = idx
        .chapters
        .iter()
        .flat_map(|c| c.sections.iter().map(|s| s.number.clone()))
        .collect();
    for ep in &idx.episodes {
        assert!(!ep.segments.is_empty(), "{} has segments", ep.id);
        let mut prev_end = 0.0;
        for s in &ep.segments {
            assert!(section_nums.contains(&s.section),
                "{} segment references unknown section {}", ep.id, s.section);
            assert!(s.video_start >= prev_end - 0.01,
                "{} segments out of order at {}", ep.id, s.section);
            assert!(s.video_end > s.video_start,
                "{} segment {} has non-positive duration", ep.id, s.section);
            prev_end = s.video_end;
        }
        // segments cover (approximately) the whole episode.
        let last = ep.segments.last().unwrap();
        assert!((last.video_end - ep.duration_sec).abs() < 1.0,
            "{} last segment ends at {} but duration is {}",
            ep.id, last.video_end, ep.duration_sec);
    }

    // Coverage: at least 15 distinct sections should have a video mapping.
    // (Originally only 8; the section-segments pipeline expanded this.)
    let mapped: std::collections::HashSet<_> = idx
        .episodes
        .iter()
        .flat_map(|e| e.segments.iter().map(|s| s.section.clone()))
        .collect();
    assert!(
        mapped.len() >= 15,
        "expected >= 15 sections with video mapping, got {}: {:?}",
        mapped.len(),
        mapped
    );

    // Anchor points: chapter transitions that were located by explicit
    // lecturer announcements must be within a small tolerance.
    let anchor = |eid: &str, section: &str| -> f64 {
        idx.episodes
            .iter()
            .find(|e| e.id == eid)
            .unwrap_or_else(|| panic!("no episode {}", eid))
            .segments
            .iter()
            .find(|s| s.section == section)
            .unwrap_or_else(|| panic!("no segment {section} in {eid}"))
            .video_start
    };
    assert!((anchor("p02", "1.1") - 4078.9).abs() < 1.0);
    assert!((anchor("p09", "3.1") - 247.0).abs() < 1.0);
    assert!((anchor("p11", "4.1") - 5471.7).abs() < 1.0);
    assert!((anchor("p13", "5.1") - 514.0).abs() < 1.0);
}
