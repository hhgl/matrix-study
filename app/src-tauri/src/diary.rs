//! Diary: one plain Markdown file per day under `<Documents>/MatrixStudy-Diary`.
//!
//! Files carry a minimal front-matter block (`date` / `mood` / `tags`) so any
//! Markdown tool (Quiet, Obsidian, Typora) can open them; the app owns the
//! block on save and never rewrites the body text. Saving is atomic
//! (tmp + rename) and guarded by an mtime conflict check so external edits
//! are never clobbered silently.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DIARY_DIR_NAME: &str = "MatrixStudy-Diary";

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiaryDaySummary {
    pub date: String,
    pub title: String,
    pub mood: Option<String>,
    pub tags: Vec<String>,
    pub words: usize,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiaryDocument {
    pub date: String,
    pub mood: Option<String>,
    pub tags: Vec<String>,
    pub body: String,
    pub mtime_ns: u64,
}

#[derive(Debug)]
pub enum DiaryError {
    InvalidDate(String),
    InvalidImage(String),
    Conflict { date: String, disk_mtime_ns: u64 },
    Io(io::Error),
}

impl fmt::Display for DiaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiaryError::InvalidDate(s) => write!(f, "日期格式无效：{s}（应为 yyyy-mm-dd）"),
            DiaryError::InvalidImage(msg) => write!(f, "图片保存失败：{msg}"),
            DiaryError::Conflict { date, disk_mtime_ns: _ } => write!(
                f,
                "日记 {date} 在磁盘上已被外部修改（可能是在 Quiet/Obsidian 等工具里编辑的）。请先刷新合并，或选择强制覆盖。"
            ),
            DiaryError::Io(e) => write!(f, "日记文件读写失败：{e}"),
        }
    }
}

impl std::error::Error for DiaryError {}

impl From<io::Error> for DiaryError {
    fn from(e: io::Error) -> Self {
        DiaryError::Io(e)
    }
}

/// The diary root lives next to `MatrixStudy-Papers` in the user's Documents
/// folder (visible, syncable, Quiet-compatible). Falls back to
/// `<home>/Documents` when the OS has no registered Documents directory.
pub fn documents_diary_root(home: &Path) -> PathBuf {
    dirs::document_dir()
        .or_else(|| Some(home.join("Documents")))
        .unwrap()
        .join(DIARY_DIR_NAME)
}

pub struct Diary {
    root: PathBuf,
}

impl Diary {
    /// `documents_dir` is the parent directory (usually `~/Documents`);
    /// the diary itself lives in the `MatrixStudy-Diary` subfolder.
    pub fn new(documents_dir: impl AsRef<Path>) -> Self {
        Self::at_root(documents_dir.as_ref().join(DIARY_DIR_NAME))
    }

    /// Constructs the diary whose notes live directly in `root` (nothing
    /// appended) — for callers that already hold the diary root, e.g.
    /// [`documents_diary_root`].
    pub fn at_root(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn file_for(&self, date: &str) -> Result<PathBuf, DiaryError> {
        validate_date(date)?;
        Ok(self.root.join(format!("{date}.md")))
    }

    /// Summaries of every entry in `month` (`yyyy-MM`), sorted by date.
    /// Only files that exist are returned; the calendar derives "which days
    /// have entries" from this list.
    pub fn list_month(&self, month: &str) -> Result<Vec<DiaryDaySummary>, DiaryError> {
        validate_month(month)?;
        if !self.root.is_dir() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let prefix = format!("{month}-");
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(date) = diary_file_date(name) else {
                continue;
            };
            if !date.starts_with(&prefix) {
                continue;
            }
            let raw = match fs::read_to_string(entry.path()) {
                Ok(raw) => raw,
                Err(_) => continue,
            };
            out.push(summary_for(&date, &raw));
        }
        out.sort_by(|a, b| a.date.cmp(&b.date));
        Ok(out)
    }

    /// Full document for `date`, or `None` when no entry exists yet.
    pub fn read(&self, date: &str) -> Result<Option<DiaryDocument>, DiaryError> {
        let path = self.file_for(date)?;
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path)?;
        let mtime_ns = mtime_ns(&path);
        let (fm, body) = parse_document(&raw);
        Ok(Some(DiaryDocument {
            date: date.to_string(),
            mood: fm.mood,
            tags: fm.tags,
            body: body.to_string(),
            mtime_ns,
        }))
    }

    /// Atomically writes the entry. `base_mtime_ms` is the mtime the editor
    /// last saw; when the file on disk has moved on (an external editor wrote
    /// it), the save is refused with [`DiaryError::Conflict`] unless
    /// `force` is set. For a brand-new date pass `None`.
    pub fn save(
        &self,
        date: &str,
        mood: Option<&str>,
        tags: &[String],
        body: &str,
        base_mtime_ns: Option<u64>,
        force: bool,
    ) -> Result<DiaryDocument, DiaryError> {
        let path = self.file_for(date)?;
        let mood = mood.map(str::trim).filter(|m| !m.is_empty());
        let tags = normalize_tags(tags);
        fs::create_dir_all(&self.root)?;
        if path.exists() && !force && mtime_ns(&path) != base_mtime_ns.unwrap_or(u64::MAX) {
            return Err(DiaryError::Conflict {
                date: date.to_string(),
                disk_mtime_ns: mtime_ns(&path),
            });
        }
        let rendered = render_document(date, mood, &tags, body);
        atomic_write(&path, rendered.as_bytes())?;
        Ok(DiaryDocument {
            date: date.to_string(),
            mood: mood.map(str::to_string),
            tags,
            body: body.to_string(),
            mtime_ns: mtime_ns(&path),
        })
    }

    /// Directory holding pasted/attached images, next to the daily notes.
    pub fn assets_dir(&self) -> PathBuf {
        self.root.join("assets")
    }

    /// Stores pasted image bytes under `<root>/assets/` and returns the
    /// path to reference from a note body, relative to the diary root
    /// (`assets/<date>-<hex>.<ext>`), so Obsidian/Quiet resolve it the
    /// same way the app does.
    pub fn save_image(
        &self,
        date: &str,
        image_base64: &str,
        ext: &str,
    ) -> Result<SavedImage, DiaryError> {
        validate_date(date)?;
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(image_base64.trim())
            .map_err(|e| DiaryError::InvalidImage(format!("图片数据不是有效的 base64：{e}")))?;
        if bytes.is_empty() {
            return Err(DiaryError::InvalidImage("图片数据为空".to_string()));
        }
        let ext = normalized_image_ext(ext);
        fs::create_dir_all(self.assets_dir())?;
        let name = unique_image_name(date, &ext);
        atomic_write(&self.assets_dir().join(&name), &bytes)?;
        Ok(SavedImage {
            relative_path: format!("assets/{name}"),
        })
    }
}

/// Image file extensions the paste flow accepts; anything else becomes `png`.
const IMAGE_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "avif"];

/// A saved image under the diary `assets/` folder.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedImage {
    /// Reference usable inside a note body, e.g. `assets/2026-12-21-1f3a2.png`.
    pub relative_path: String,
}

fn normalized_image_ext(ext: &str) -> String {
    let lower = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if IMAGE_EXTENSIONS.contains(&lower.as_str()) {
        lower
    } else {
        "png".to_string()
    }
}

fn unique_image_name(date: &str, ext: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static IMAGE_SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = IMAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{date}-{nanos:x}{seq:02x}.{ext}")
}

// ---------------------------------------------------------------------------
// front matter
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Clone, PartialEq)]
struct FrontMatter {
    mood: Option<String>,
    tags: Vec<String>,
}

/// Splits `---\\n...yaml...\\n---` off the top of `raw`. Anything malformed
/// (missing delimiters, unparsable fields) degrades to "no front matter":
/// the whole text is the body and defaults apply. Never loses user text.
fn parse_document(raw: &str) -> (FrontMatter, &str) {
    let raw = raw.trim_start_matches('\u{feff}');
    let mut lines = raw.split_inclusive('\n');
    let first = lines.next().unwrap_or("");
    if first.trim_end() != "---" {
        return (FrontMatter::default(), raw);
    }
    let mut inner = String::new();
    let mut rest_start = first.len();
    let mut closed = false;
    for line in lines {
        rest_start += line.len();
        if line.trim_end() == "---" {
            closed = true;
            break;
        }
        inner.push_str(line);
    }
    if !closed {
        return (FrontMatter::default(), raw);
    }
    // The writer puts one blank line between "---" and the body, and one
    // trailing newline after it; eat exactly those so the body read back
    // equals the body written.
    let raw_body = &raw[rest_start..];
    let body = raw_body
        .strip_prefix('\n')
        .unwrap_or(raw_body)
        .strip_suffix('\n')
        .unwrap_or(raw_body.strip_prefix('\n').unwrap_or(raw_body));
    (parse_fields(&inner), body)
}

fn parse_fields(inner: &str) -> FrontMatter {
    let mut fm = FrontMatter::default();
    for line in inner.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = unquote(value.trim());
        match key {
            "mood" if !value.is_empty() => fm.mood = Some(value),
            "tags" => fm.tags = parse_tags_value(&value),
            _ => {}
        }
    }
    fm
}

/// Accepts Quiet/Obsidian's inline form `[a, b]`, a bare `a, b`, and a
/// single plain word.
fn parse_tags_value(value: &str) -> Vec<String> {
    let value = value
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(value);
    normalize_tags(&value.split(',').map(str::to_string).collect::<Vec<_>>())
}

fn normalize_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let tag = unquote(tag.trim());
        if !tag.is_empty() && !out.contains(&tag) {
            out.push(tag);
        }
    }
    out
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && (bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"'
            || bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\'')
    {
        return value[1..value.len() - 1].to_string();
    }
    value.to_string()
}

fn render_document(date: &str, mood: Option<&str>, tags: &[String], body: &str) -> String {
    let mut out = String::from("---\n");
    out.push_str(&format!("date: {date}\n"));
    if let Some(mood) = mood {
        out.push_str(&format!("mood: {mood}\n"));
    }
    if !tags.is_empty() {
        out.push_str(&format!("tags: [{}]\n", tags.join(", ")));
    }
    out.push_str("---\n\n");
    out.push_str(body.trim_end());
    out.push('\n');
    out
}

fn summary_for(date: &str, raw: &str) -> DiaryDaySummary {
    let (fm, body) = parse_document(raw);
    let title = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.trim_start_matches('#').trim())
        .unwrap_or("")
        .to_string();
    let words = body.chars().filter(|c| !c.is_whitespace()).count();
    DiaryDaySummary {
        date: date.to_string(),
        title,
        mood: fm.mood,
        tags: fm.tags,
        words,
    }
}

// ---------------------------------------------------------------------------
// dates & files
// ---------------------------------------------------------------------------

/// Strict `yyyy-mm-dd` with real calendar ranges (leap years included).
pub fn validate_date(date: &str) -> Result<(), DiaryError> {
    let parts: Vec<&str> = date.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return Err(DiaryError::InvalidDate(date.to_string()));
    }
    let (Ok(y), Ok(m), Ok(d)) = (
        parts[0].parse::<i32>(),
        parts[1].parse::<i32>(),
        parts[2].parse::<i32>(),
    ) else {
        return Err(DiaryError::InvalidDate(date.to_string()));
    };
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return Err(DiaryError::InvalidDate(date.to_string()));
    }
    Ok(())
}

fn validate_month(month: &str) -> Result<(), DiaryError> {
    let parts: Vec<&str> = month.split('-').collect();
    let ok = parts.len() == 2
        && parts[0].len() == 4
        && parts[1].len() == 2
        && parts[0].chars().all(|c| c.is_ascii_digit())
        && parts[1].chars().all(|c| c.is_ascii_digit())
        && parts[1]
            .parse::<i32>()
            .map(|m| (1..=12).contains(&m))
            .unwrap_or(false);
    if ok {
        Ok(())
    } else {
        Err(DiaryError::InvalidDate(month.to_string()))
    }
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 0,
    }
}

/// `2026-12-21.md` → `2026-12-21`; anything else → `None`.
fn diary_file_date(name: &str) -> Option<String> {
    let stem = name.strip_suffix(".md")?;
    let bytes = stem.as_bytes();
    if stem.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !stem.chars().enumerate().all(|(i, c)| {
            i == 4 || i == 7 || c.is_ascii_digit()
        })
    {
        return None;
    }
    if validate_date(stem).is_err() {
        return None;
    }
    Some(stem.to_string())
}

fn mtime_ns(path: &Path) -> u64 {
    // Nanosecond precision: two writes in the same millisecond (our save,
    // then an external editor's) must stay distinguishable. u64 nanos cover
    // dates until year 2262.
    path.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("md.{}.tmp", std::process::id()));
    fs::write(&tmp, bytes)?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

// ---------------------------------------------------------------------------
// tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn diary(dir: &Path) -> Diary {
        Diary::new(dir)
    }

    fn b64(bytes: &[u8]) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn at_root_places_notes_directly_in_the_given_directory() {
        let dir = tmp();
        let d = Diary::at_root(dir.path());
        assert_eq!(d.file_for("2026-12-21").unwrap(), dir.path().join("2026-12-21.md"));
    }

    #[test]
    fn save_image_writes_bytes_into_assets_and_returns_relative_path() {
        let dir = tmp();
        let d = diary(dir.path());
        let bytes = b"\x89PNG\r\n\x1a\npixeldata";
        let saved = d
            .save_image("2026-12-21", &b64(bytes), "png")
            .unwrap();
        assert!(saved.relative_path.starts_with("assets/2026-12-21-"));
        assert!(saved.relative_path.ends_with(".png"));
        let stored = fs::read(d.assets_dir().join(&saved.relative_path["assets/".len()..])).unwrap();
        assert_eq!(stored, bytes.as_slice());
    }

    #[test]
    fn save_image_normalizes_extensions_with_a_whitelist() {
        let dir = tmp();
        let d = diary(dir.path());
        let jpeg = d.save_image("2026-12-21", &b64(b"jpg"), ".JPEG").unwrap();
        assert!(jpeg.relative_path.ends_with(".jpeg"));
        let webp = d.save_image("2026-12-21", &b64(b"w"), "WebP").unwrap();
        assert!(webp.relative_path.ends_with(".webp"));
        // Unknown extensions fall back to png instead of trusting the input.
        let odd = d.save_image("2026-12-21", &b64(b"x"), "../../evil.sh").unwrap();
        assert!(odd.relative_path.ends_with(".png"));
        // The only slash is the `assets/` prefix — sanitized ext adds none.
        assert_eq!(odd.relative_path.matches('/').count(), 1);
        let name = &odd.relative_path["assets/".len()..];
        assert!(!name.contains('/'));
    }

    #[test]
    fn save_image_names_are_unique_for_rapid_calls() {
        let dir = tmp();
        let d = diary(dir.path());
        let a = d.save_image("2026-12-21", &b64(b"1"), "png").unwrap();
        let b = d.save_image("2026-12-21", &b64(b"2"), "png").unwrap();
        assert_ne!(a.relative_path, b.relative_path);
        assert_eq!(fs::read_dir(d.assets_dir()).unwrap().count(), 2);
    }

    #[test]
    fn save_image_rejects_bad_base64_and_empty_payload_and_bad_date() {
        let dir = tmp();
        let d = diary(dir.path());
        assert!(d.save_image("2026-12-21", "not-base64!!", "png").is_err());
        assert!(d.save_image("2026-12-21", &b64(b""), "png").is_err());
        assert!(d.save_image("2026-2-21", &b64(b"x"), "png").is_err());
    }

    #[test]
    fn save_then_read_roundtrips_front_matter_and_body() {
        let dir = tmp();
        let d = diary(dir.path());
        let saved = d
            .save(
                "2026-12-21",
                Some("good"),
                &["V2X".to_string(), "强化学习".to_string()],
                "# 今日\n\n读了论文。",
                None,
                false,
            )
            .unwrap();
        assert_eq!(saved.mood.as_deref(), Some("good"));
        let doc = d.read("2026-12-21").unwrap().unwrap();
        assert_eq!(doc.mood.as_deref(), Some("good"));
        assert_eq!(doc.tags, vec!["V2X", "强化学习"]);
        assert_eq!(doc.body, "# 今日\n\n读了论文。");
        let raw = std::fs::read_to_string(d.file_for("2026-12-21").unwrap()).unwrap();
        assert!(raw.starts_with("---\ndate: 2026-12-21\nmood: good\ntags: [V2X, 强化学习]\n---\n"));
    }

    #[test]
    fn save_without_mood_and_tags_omits_their_lines() {
        let dir = tmp();
        let d = diary(dir.path());
        d.save("2026-12-01", None, &[], "正文", None, false).unwrap();
        let raw = std::fs::read_to_string(d.file_for("2026-12-01").unwrap()).unwrap();
        assert_eq!(raw, "---\ndate: 2026-12-01\n---\n\n正文\n");
    }

    #[test]
    fn malformed_front_matter_degrades_to_body() {
        let dir = tmp();
        let d = diary(dir.path());
        std::fs::create_dir_all(d.root()).unwrap();
        std::fs::write(d.file_for("2026-12-02").unwrap(), "没有 front matter 的正文").unwrap();
        let doc = d.read("2026-12-02").unwrap().unwrap();
        assert_eq!(doc.mood, None);
        assert!(doc.tags.is_empty());
        assert_eq!(doc.body, "没有 front matter 的正文");
    }

    #[test]
    fn unterminated_front_matter_is_body() {
        let dir = tmp();
        let d = diary(dir.path());
        std::fs::create_dir_all(d.root()).unwrap();
        std::fs::write(d.file_for("2026-12-03").unwrap(), "---\nmood: good\n正文").unwrap();
        let doc = d.read("2026-12-03").unwrap().unwrap();
        assert_eq!(doc.mood, None);
        assert_eq!(doc.body, "---\nmood: good\n正文");
    }

    #[test]
    fn save_creates_the_directory_and_leaves_no_tmp_files() {
        let dir = tmp();
        let d = diary(dir.path());
        assert!(!d.root().exists());
        d.save("2026-12-04", None, &[], "x", None, false).unwrap();
        assert!(d.root().is_dir());
        let files: Vec<_> = std::fs::read_dir(d.root())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files, vec!["2026-12-04.md"]);
    }

    #[test]
    fn external_edit_conflicts_then_force_overrides() {
        let dir = tmp();
        let d = diary(dir.path());
        let first = d.save("2026-12-05", None, &[], "v1", None, false).unwrap();
        // Quiet/Obsidian writes the file behind our back.
        std::fs::write(d.file_for("2026-12-05").unwrap(), "外部编辑").unwrap();
        let err = d
            .save("2026-12-05", None, &[], "v2", Some(first.mtime_ns), false)
            .unwrap_err();
        match &err {
            DiaryError::Conflict { date, disk_mtime_ns } => {
                assert_eq!(date, "2026-12-05");
                assert!(*disk_mtime_ns != first.mtime_ns);
            }
            other => panic!("expected conflict, got {other:?}"),
        }
        assert!(err.to_string().contains("外部修改"));
        // Force wins; read sees the new body.
        d.save("2026-12-05", None, &[], "v2", Some(first.mtime_ns), true)
            .unwrap();
        assert_eq!(d.read("2026-12-05").unwrap().unwrap().body, "v2");
    }

    #[test]
    fn saving_a_new_date_that_just_appeared_conflicts() {
        let dir = tmp();
        let d = diary(dir.path());
        std::fs::create_dir_all(d.root()).unwrap();
        std::fs::write(d.file_for("2026-12-06").unwrap(), "外部先写的").unwrap();
        assert!(matches!(
            d.save("2026-12-06", None, &[], "x", None, false),
            Err(DiaryError::Conflict { .. })
        ));
    }

    #[test]
    fn saving_a_fresh_new_date_without_base_is_ok() {
        let dir = tmp();
        let d = diary(dir.path());
        assert!(d.save("2026-12-07", None, &[], "x", None, false).is_ok());
    }

    #[test]
    fn unchanged_mtime_saves_cleanly() {
        let dir = tmp();
        let d = diary(dir.path());
        let first = d.save("2026-12-08", None, &[], "v1", None, false).unwrap();
        d.save("2026-12-08", Some("ok"), &[], "v1 改", Some(first.mtime_ns), false)
            .unwrap();
        assert_eq!(d.read("2026-12-08").unwrap().unwrap().body, "v1 改");
    }

    #[test]
    fn list_month_scans_names_and_extracts_summaries() {
        let dir = tmp();
        let d = diary(dir.path());
        std::fs::create_dir_all(d.root()).unwrap();
        std::fs::write(
            d.file_for("2026-12-01").unwrap(),
            "---\ndate: 2026-12-01\nmood: good\ntags: [a, b]\n---\n\n# 标题行\n\n正文内容",
        )
        .unwrap();
        std::fs::write(d.file_for("2026-12-15").unwrap(), "随便写的").unwrap();
        std::fs::write(d.file_for("2026-11-30").unwrap(), "别月不算").unwrap();
        std::fs::write(d.file_for("2026-12-31").unwrap(), "第三篇").unwrap();
        std::fs::write(d.root().join("garbage.md"), "非日期文件").unwrap();
        std::fs::write(d.root().join("2026-12-99.md"), "非法日期").unwrap();
        let list = d.list_month("2026-12").unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].date, "2026-12-01");
        assert_eq!(list[0].title, "标题行");
        assert_eq!(list[0].mood.as_deref(), Some("good"));
        assert_eq!(list[0].tags, vec!["a", "b"]);
        assert_eq!(list[0].words, "#标题行正文内容".chars().count());
        assert_eq!(list[1].date, "2026-12-15");
        assert_eq!(list[1].title, "随便写的");
        assert_eq!(list[2].date, "2026-12-31");
    }

    #[test]
    fn list_month_is_empty_without_the_directory() {
        let dir = tmp();
        assert_eq!(diary(dir.path()).list_month("2026-12").unwrap(), Vec::new());
    }

    #[test]
    fn date_validation_rejects_bogus_calendars() {
        for bad in [
            "2026-13-01", "2026-02-30", "2026-1-1", "abc", "2026-00-10", "2026-12",
            "2026-12-32", "2023-02-29", "",
        ] {
            assert!(validate_date(bad).is_err(), "{bad} should be invalid");
        }
        for good in ["2026-12-21", "2024-02-29", "2000-02-29"] {
            assert!(validate_date(good).is_ok(), "{good} should be valid");
        }
        assert!(validate_date("2023-02-29").is_err());
    }

    #[test]
    fn invalid_dates_are_refused_on_read_and_save() {
        let dir = tmp();
        let d = diary(dir.path());
        assert!(matches!(
            d.read("not-a-date"),
            Err(DiaryError::InvalidDate(_))
        ));
        assert!(matches!(
            d.save("2026-02-30", None, &[], "x", None, false),
            Err(DiaryError::InvalidDate(_))
        ));
    }

    #[test]
    fn tags_are_normalized_and_quoted_values_unwrapped() {
        let dir = tmp();
        let d = diary(dir.path());
        std::fs::create_dir_all(d.root()).unwrap();
        std::fs::write(
            d.file_for("2026-12-09").unwrap(),
            "---\ntags: [\"引号\", b, '单引', b, ]\n---\n\n正文",
        )
        .unwrap();
        let doc = d.read("2026-12-09").unwrap().unwrap();
        assert_eq!(doc.tags, vec!["引号", "b", "单引"]);
        let saved = d
            .save(
                "2026-12-10",
                None,
                &[" x ".to_string(), "x".to_string(), String::new(), "y".to_string()],
                "b",
                None,
                false,
            )
            .unwrap();
        assert_eq!(saved.tags, vec!["x", "y"]);
    }

    #[test]
    fn month_validation_rejects_bad_months() {
        for bad in ["2026-00", "2026-13", "20261-2", "x", "2026"] {
            assert!(validate_month(bad).is_err(), "{bad} should be invalid");
        }
        assert!(validate_month("2026-12").is_ok());
    }

    #[test]
    fn diary_root_sits_beside_documents() {
        let root = documents_diary_root(Path::new("/home/u"));
        assert!(root.ends_with("MatrixStudy-Diary"));
    }
}
