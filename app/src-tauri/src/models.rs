//! Serde types mirroring `src/data/index.json`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextbookInfo {
    pub title: String,
    pub author: String,
    pub pdf_file: String,
    pub page_offset: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub number: String,
    pub title: String,
    pub book_page: i64,
    pub pdf_page: i64,
    /// Page in extra volumes, keyed by PDF file name (lecture notes, reference book...).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub pages: std::collections::BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Chapter {
    pub number: String,
    pub title: String,
    pub sections: Vec<Section>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub section: String,
    pub video_start: f64,
    pub video_end: f64,
    pub book_page: i64,
    pub pdf_page: i64,
    /// Page in extra volumes, keyed by PDF file name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub pages: std::collections::BTreeMap<String, i64>,
    pub summary: String,
    pub confidence: String,
    pub evidence: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub id: String,
    pub title: String,
    pub video_file: String,
    pub transcript_file: String,
    pub duration_sec: f64,
    pub segments: Vec<Segment>,
    /// "review" for 习题课/复习课; empty for normal lectures. Optional in JSON so
    /// existing index files keep parsing.
    #[serde(default)]
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Index {
    pub textbook: TextbookInfo,
    /// Extra volumes a course may ship (lecture notes + reference book...).
    /// The first entry of `textbook` stays the primary one for retrieval.
    #[serde(default)]
    pub textbooks: Vec<TextbookInfo>,
    pub chapters: Vec<Chapter>,
    pub episodes: Vec<Episode>,
}

impl Index {
    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| format!("invalid index.json: {e}"))
    }

    pub fn episode(&self, id: &str) -> Option<&Episode> {
        self.episodes.iter().find(|e| e.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "textbook": {"title":"T","author":"A","pdfFile":"b.pdf","pageOffset":10},
        "chapters":[{"number":"0","title":"C0","sections":[
            {"number":"0.1","title":"S","bookPage":1,"pdfPage":11}
        ]}],
        "episodes":[{"id":"p01","title":"E1","videoFile":"p01.mp4",
            "transcriptFile":"t.json","durationSec":100.0,
            "segments":[{"section":"0.1","videoStart":0,"videoEnd":50,
            "bookPage":1,"pdfPage":11,"summary":"","confidence":"high",
            "evidence":""}]}]
    }"#;

    #[test]
    fn parses_full_index() {
        let idx = Index::from_json(SAMPLE).unwrap();
        assert_eq!(idx.textbook.page_offset, 10);
        assert_eq!(idx.chapters[0].sections[0].number, "0.1");
        assert_eq!(idx.episodes[0].segments[0].video_end, 50.0);
    }

    #[test]
    fn episode_kind_defaults_to_empty_for_lectures() {
        // Most episodes carry no `kind`; only 习题课/复习课 are marked "review".
        let idx = Index::from_json(SAMPLE).unwrap();
        assert_eq!(idx.episodes[0].kind, "");
    }

    #[test]
    fn parses_review_episode_kind() {
        let json = r#"{
            "textbook":{"title":"T","author":"A","pdfFile":"b.pdf","pageOffset":10},
            "chapters":[],
            "episodes":[{"id":"p15","title":"p15 习题课、复习课","videoFile":"v.mp4",
                "transcriptFile":"t.json","durationSec":10.0,"segments":[],"kind":"review"}]}"#;
        let idx = Index::from_json(json).unwrap();
        assert_eq!(idx.episodes[0].kind, "review");
    }

    #[test]
    fn episode_lookup() {
        let idx = Index::from_json(SAMPLE).unwrap();
        assert!(idx.episode("p01").is_some());
        assert!(idx.episode("p99").is_none());
    }

    #[test]
    fn rejects_malformed() {
        assert!(Index::from_json("{not json").is_err());
        assert!(Index::from_json("{}").is_err()); // missing fields
    }
}
