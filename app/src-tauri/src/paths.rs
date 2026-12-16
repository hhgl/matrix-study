//! Resolve and validate media file paths.
//!
//! The app reads a fixed media directory (videos + PDF). User-supplied
//! filenames must never escape that directory via `..` or absolute paths.

use std::path::{Path, PathBuf};

/// The kinds of asset the backend will serve over the asset protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    Pdf,
    Video,
    Transcript,
    /// PNG frames captured from the video, stored with the derivations.
    Derivation,
    /// Formula crops saved with their explanations.
    Formula,
    /// Pictures extracted from a 3GPP spec's .docx into `<course>/data/media`.
    SpecMedia,
    /// Figure images of the whole-paper bilingual reader (`reader/assets/...`).
    Reader,
}

impl AssetKind {
    fn allowed_extensions(self) -> &'static [&'static str] {
        match self {
            AssetKind::Pdf => &["pdf"],
            AssetKind::Video => &["mp4", "m4v", "mov"],
            AssetKind::Transcript => &["json"],
            AssetKind::Derivation => &["png"],
            AssetKind::Formula => &["png"],
            AssetKind::SpecMedia => &["png", "jpg", "jpeg", "gif", "svg", "emf", "wmf"],
            AssetKind::Reader => &["png", "jpg", "jpeg"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaRoots {
    /// Directory containing videos and (optionally) the PDF.
    pub media_dir: PathBuf,
}

impl MediaRoots {
    pub fn new(media_dir: impl Into<PathBuf>) -> Self {
        let dir = media_dir.into();
        // Canonicalize so symlink components in the root (e.g. /tmp ->
        // /private/tmp on macOS) don't break the starts_with() containment
        // check against canonicalized children. If the dir doesn't exist yet,
        // fall back to the given path.
        let media_dir = dir.canonicalize().unwrap_or(dir);
        Self { media_dir }
    }

    /// Resolves `filename` within `media_dir`, rejecting absolute paths,
    /// path traversal (`..`), disallowed extensions, and files that don't
    /// resolve inside `media_dir` after symlink canonicalization.
    pub fn resolve(&self, filename: &str, kind: AssetKind) -> Result<PathBuf, String> {
        if filename.is_empty() {
            return Err("empty filename".to_string());
        }
        let p = Path::new(filename);
        if p.is_absolute() {
            return Err("absolute paths are not allowed".to_string());
        }
        // Reject any traversal component before touching the filesystem.
        if p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err("path traversal is not allowed".to_string());
        }
        // Check extension.
        let ext_ok = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| kind.allowed_extensions().contains(&e))
            .unwrap_or(false);
        if !ext_ok {
            return Err(format!(
                "file extension not allowed; expected one of {:?}",
                kind.allowed_extensions()
            ));
        }

        let candidate = self.media_dir.join(p);
        // Canonicalize resolves symlinks; if the file exists, verify the real
        // path stays under media_dir. If it doesn't exist, fall back to a
        // lexical containment check (we already blocked `..`).
        match candidate.canonicalize() {
            Ok(canon) => {
                if canon.starts_with(&self.media_dir) {
                    Ok(canon)
                } else {
                    Err("resolved path escapes media directory".to_string())
                }
            }
            Err(_) => {
                if candidate.starts_with(&self.media_dir) {
                    Ok(candidate)
                } else {
                    Err("resolved path escapes media directory".to_string())
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> MediaRoots {
        MediaRoots::new("/tmp/matrix-test-media")
    }

    #[test]
    fn accepts_a_simple_pdf_filename() {
        let path = roots().resolve("book.pdf", AssetKind::Pdf).unwrap();
        assert!(path.ends_with("book.pdf"));
    }

    #[test]
    fn accepts_a_simple_video_filename() {
        let path = roots().resolve("p01.mp4", AssetKind::Video).unwrap();
        assert!(path.ends_with("p01.mp4"));
    }

    #[test]
    fn rejects_path_traversal() {
        let err = roots().resolve("../../etc/passwd", AssetKind::Pdf).unwrap_err();
        assert!(err.contains("traversal") || err.contains("escapes"));
    }

    #[test]
    fn rejects_absolute_paths() {
        let err = roots().resolve("/etc/passwd", AssetKind::Pdf).unwrap_err();
        assert!(err.contains("absolute"));
    }

    #[test]
    fn rejects_wrong_extension() {
        assert!(roots().resolve("movie.mp4", AssetKind::Pdf).is_err());
        assert!(roots().resolve("book.pdf", AssetKind::Video).is_err());
    }

    #[test]
    fn rejects_missing_extension() {
        assert!(roots().resolve("noext", AssetKind::Pdf).is_err());
    }

    #[test]
    fn rejects_empty_filename() {
        assert!(roots().resolve("", AssetKind::Video).is_err());
    }

    #[test]
    fn allows_subdirectory_inside_media_root() {
        let ok = roots().resolve("sub/p01.mp4", AssetKind::Video).unwrap();
        assert!(ok.to_string_lossy().contains("sub/p01.mp4"));
    }

    #[test]
    fn rejects_symlink_escaping_media_root() {
        // Use a temp dir for real symlink behavior.
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        // Create a target outside media, and a symlink inside media pointing at it.
        let outside = tmp.path().join("outside.pdf");
        std::fs::write(&outside, b"x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, media.join("evil.pdf")).unwrap();

        let roots = MediaRoots::new(media);
        let err = roots.resolve("evil.pdf", AssetKind::Pdf).unwrap_err();
        assert!(err.contains("escapes"), "got: {err}");
    }
}
