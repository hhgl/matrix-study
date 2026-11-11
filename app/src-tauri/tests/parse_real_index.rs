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

    // 习题课/复习课 carry no section mapping (they are listed by episode instead)
    // and must be marked kind="review"; every other episode must be segmented.
    let review: Vec<_> = idx.episodes.iter().filter(|e| e.kind == "review").collect();
    assert_eq!(review.len(), 3, "expected 3 review sessions (p07/p15/p16)");
    for ep in &review {
        assert!(ep.segments.is_empty(), "{} review episode should have no segments", ep.id);
    }

    // every segment's section must exist in the TOC; times must be ordered.
    let section_nums: std::collections::HashSet<_> = idx
        .chapters
        .iter()
        .flat_map(|c| c.sections.iter().map(|s| s.number.clone()))
        .collect();
    for ep in idx.episodes.iter().filter(|e| e.kind != "review") {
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

    // Coverage: the vision-derived index maps every section except §1.7, which
    // the lecturer demonstrably skipped (883 probed frames, no content).
    let mapped: std::collections::HashSet<_> = idx
        .episodes
        .iter()
        .flat_map(|e| e.segments.iter().map(|s| s.section.clone()))
        .collect();
    assert!(
        mapped.len() >= 28,
        "expected >= 28 sections with video mapping, got {}: {:?}",
        mapped.len(),
        mapped
    );
    assert!(!mapped.contains("1.7"), "§1.7 is not taught, it must stay unmapped");

    // Anchor points: both were hand-checked against the video. Boundaries now come
    // from on-screen topic changes, so allow a wider tolerance than the old
    // transcript-era anchors did.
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
    // p02 switches to chapter 1 a bit after the 4078.9 s announcement.
    assert!((anchor("p02", "1.1") - 4078.9).abs() < 240.0);
    // chapter 3 starts at the top of p09.
    assert!(anchor("p09", "3.1") < 300.0);
    // §5.1 starts early in p13.
    assert!(anchor("p13", "5.1") < 300.0);
}
