//! A PDF the user already has becomes a paper course: page text, a title
//! guess and a composed index, without touching the network.

use lopdf::{dictionary, Document, Object, Stream};

/// One page with a Helvetica text line, so pdf-extract has something to read.
fn text_pdf(path: &std::path::Path, text: &str) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let content = Stream::new(
        dictionary! {},
        format!("BT /F1 12 Tf 20 180 Td ({text}) Tj ET").into_bytes(),
    );
    let content_id = doc.add_object(content);
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![Object::Integer(0), Object::Integer(0), Object::Integer(200), Object::Integer(200)],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font_id } },
        "Contents" => content_id,
    });
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! {
        "Type" => "Pages",
        "Kids" => vec![page_id.into()],
        "Count" => 1,
    }));
    let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog_id);
    doc.save(path).expect("save test pdf");
}

#[test]
fn a_local_pdf_becomes_a_paper_course() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pdf = tmp.path().join("My Local Paper.pdf");
    text_pdf(&pdf, "Attention Is All You Need");

    let pages = app_lib::paper::pdf_page_texts(&pdf).expect("page texts");
    assert_eq!(pages.len(), 1);
    assert!(pages[0].contains("Attention"), "extracted: {:?}", pages[0]);

    let meta = app_lib::paper::local_paper_meta(&pages, "My Local Paper");
    assert_eq!(meta.title, "Attention Is All You Need");
    assert!(meta.authors.is_empty(), "no author line -> no authors");

    let outline = app_lib::pdf_outline::pdf_outline(&pdf, 64);
    assert!(outline.is_empty(), "the test PDF has no bookmarks");
    let (index, sections) = app_lib::paper::compose_local(&meta, &pages, &outline);
    assert_eq!(index.textbook.pdf_file, "paper.pdf");
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].number, "1");
}
