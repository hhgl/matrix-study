//! Reads a PDF's bookmark outline so textbook-only courses can get a real
//! chapter tree instead of an empty placeholder.

/// One flattened outline entry: nesting level (0-based), title, 1-based page.
pub type OutlineEntry = (usize, String, u32);

/// Flattened bookmarks of a PDF in document order. Empty when the file is
/// unreadable or has no outline — callers fall back to a section-less tree.
pub fn pdf_outline(path: &std::path::Path, max: usize) -> Vec<OutlineEntry> {
    let Ok(doc) = lopdf::Document::load(path) else {
        return Vec::new();
    };
    let Ok(toc) = doc.get_toc() else {
        return Vec::new();
    };
    toc.toc
        .into_iter()
        .take(max)
        .map(|entry| {
            // Decoded bookmark titles can carry stray NUL padding (PDFDocEncoding).
            let title: String = entry
                .title
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            (entry.level.saturating_sub(1), title.trim().to_string(), entry.page as u32)
        })
        .filter(|(_, title, _)| !title.is_empty())
        .collect()
}

/// Number of pages in the PDF, capped at `cap`. 0 when unreadable.
pub fn pdf_page_count(path: &std::path::Path, cap: usize) -> u32 {
    let Ok(doc) = lopdf::Document::load(path) else {
        return 0;
    };
    doc.get_pages().len().min(cap) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_of_a_bookmarked_pdf_is_flat_document_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.pdf");
        crate::courses::tests::write_pdf_with_outline(
            &path,
            &[("第一章 引言", 0), ("第二章 线性空间", 1)],
        );
        let outline = pdf_outline(&path, 200);
        assert_eq!(
            outline,
            vec![
                (0, "第一章 引言".to_string(), 1),
                (0, "第二章 线性空间".to_string(), 2),
            ]
        );
    }

    #[test]
    fn outline_of_an_unbookmarked_pdf_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plain.pdf");
        crate::courses::tests::write_pdf_with_outline(&path, &[]);
        assert!(pdf_outline(&path, 200).is_empty());
    }

    #[test]
    fn outline_titles_lose_control_characters_and_padding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nul.pdf");
        crate::courses::tests::write_pdf_with_outline(&path, &[("第一章 引言\u{0}", 0)]);
        let outline = pdf_outline(&path, 200);
        assert_eq!(outline.len(), 1);
        assert_eq!(outline[0].1, "第一章 引言");
    }

    #[test]
    fn page_count_of_a_scanned_deck_is_its_page_total() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.pdf");
        crate::courses::tests::write_pdf_with_outline(&path, &[]);
        assert_eq!(pdf_page_count(&path, 200), 1);
        assert_eq!(pdf_page_count(&path, 0), 0);
        assert_eq!(pdf_page_count(std::path::Path::new("/nonexistent/x.pdf"), 5), 0);
    }

    #[test]
    fn outline_of_a_missing_file_is_empty() {
        assert!(pdf_outline(std::path::Path::new("/nonexistent/x.pdf"), 10).is_empty());
    }
}
