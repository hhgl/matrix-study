//! Course packages: one directory carries everything about one course
//! (videos, optional PDF, transcripts, index.json), plus the app-level
//! `library.json` that lists them and remembers the active one.

use crate::models::{Chapter, Episode, Index, Section, Segment, TextbookInfo};
use crate::paths::MediaRoots;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const COURSE_FILE: &str = "course.json";
pub const LIBRARY_FILE: &str = "library.json";
const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "mov", "webm", "m4v"];

/// One course package.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Course {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub instructor: String,
    /// Package root: videos and the PDF live here.
    pub path: PathBuf,
    /// Where `index.json`/`courseware.json` live; defaults to `<path>/data`.
    #[serde(default)]
    pub data_dir: Option<PathBuf>,
    /// Whisper transcripts; defaults to `<path>/transcripts`.
    #[serde(default)]
    pub transcript_dir: Option<PathBuf>,
    /// PDF page = printed page + offset (calibration for jumping).
    #[serde(default)]
    pub page_offset: i64,
    /// "" / "course" for lecture courses, "paper" for a single paper.
    #[serde(default)]
    pub kind: String,
    /// Sidebar group name; `None` courses render under 未分组.
    #[serde(default)]
    pub group: Option<String>,
}

impl Course {
    pub fn new(id: impl Into<String>, title: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Course {
            id: id.into(),
            title: title.into(),
            instructor: String::new(),
            path: path.into(),
            data_dir: None,
            transcript_dir: None,
            page_offset: 0,
            kind: String::new(),
            group: None,
        }
    }

    pub fn data_dir(&self) -> PathBuf {
        self.data_dir
            .clone()
            .unwrap_or_else(|| self.path.join("data"))
    }

    pub fn transcript_dir(&self) -> PathBuf {
        self.transcript_dir
            .clone()
            .unwrap_or_else(|| self.path.join("transcripts"))
    }

    /// Asset root for video/PDF resolution.
    pub fn roots(&self) -> MediaRoots {
        MediaRoots::new(self.path.clone())
    }
}

/// A named group of papers in the library. A paper belongs to at most one
/// group; the group only stores paper ids, so removing a paper never needs to
/// rewrite the course itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub paper_ids: Vec<String>,
    /// Icon shared with the topic-notebook entity (a 分组 IS a notebook).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
}

/// The app-level list of course packages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub active_course_id: String,
    #[serde(default)]
    pub courses: Vec<Course>,
    #[serde(default)]
    pub paper_groups: Vec<PaperGroup>,
}

impl Library {
    /// The migration path: the pre-course-package build of the app had exactly
    /// one course, whose media dir and data dir were injected. Wrap those as the
    /// first package so behaviour does not change on upgrade.
    pub fn with_default_course(
        id: &str,
        title: &str,
        media_dir: PathBuf,
        data_dir: PathBuf,
    ) -> Self {
        let mut course = Course::new(id, title, media_dir);
        course.data_dir = Some(data_dir);
        Library {
            active_course_id: id.to_string(),
            courses: vec![course],
            paper_groups: Vec::new(),
        }
    }

    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read_to_string(path) {
            Ok(raw) => serde_json::from_str(&raw)
                .map(Some)
                .map_err(|e| format!("invalid library.json: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot read library.json: {e}")),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let raw = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, raw).map_err(|e| format!("cannot write library.json: {e}"))
    }

    pub fn active(&self) -> Option<&Course> {
        self.courses
            .iter()
            .find(|c| c.id == self.active_course_id)
            .or_else(|| self.courses.first())
    }

    pub fn switch(&mut self, id: &str) -> Result<(), String> {
        if self.courses.iter().any(|c| c.id == id) {
            self.active_course_id = id.to_string();
            Ok(())
        } else {
            Err(format!("unknown course id: {id}"))
        }
    }

    /// Startup resilience: if the selected course's directory has vanished
    /// from disk (moved, renamed, deleted), re-point the selection to the
    /// first course whose directory still exists. Returns `Some(new id)` when
    /// the selection was moved, `None` when it is already valid or nothing
    /// survives to fall back to (the caller decides the last resort).
    pub fn ensure_active_available(&mut self) -> Option<String> {
        if self.active().map(|c| c.path.is_dir()).unwrap_or(false) {
            return None;
        }
        let fallback = self
            .courses
            .iter()
            .find(|c| c.path.is_dir())
            .map(|c| c.id.clone())?;
        self.active_course_id = fallback.clone();
        Some(fallback)
    }

    pub fn add(&mut self, mut course: Course) -> Result<(), String> {
        if course.id.trim().is_empty() {
            return Err("course id must not be empty".to_string());
        }
        // A stale registration whose directory no longer exists on disk must
        // not block re-importing the same location (e.g. a deleted 3GPP spec
        // being downloaded again): drop the dead entries instead of refusing.
        let collides = |c: &Course| c.id == course.id || same_path(&c.path, &course.path);
        // Duplicate checks run against LIVE registrations only…
        if let Some(existing) = self
            .courses
            .iter()
            .find(|c| collides(c) && c.path.is_dir())
        {
            return Err(if existing.id == course.id {
                format!("course id already exists: {}", course.id)
            } else {
                format!("该目录已经作为课程「{}」添加过了", existing.title)
            });
        }
        // …then the dead ones are dropped so the location can be re-imported.
        let stale_ids: Vec<String> = self
            .courses
            .iter()
            .filter(|c| collides(c))
            .map(|c| c.id.clone())
            .collect();
        if !stale_ids.is_empty() {
            if self.active_course_id.is_empty()
                || stale_ids.iter().any(|id| *id == self.active_course_id)
            {
                self.active_course_id = course.id.clone();
            }
            self.courses
                .retain(|c| !stale_ids.iter().any(|id| *id == c.id));
        }
        if course.title.trim().is_empty() {
            course.title = course
                .path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| course.id.clone());
        }
        if course.id.trim().len() > 60 {
            course.id = course.id.chars().take(60).collect();
        }
        self.courses.push(course.clone());
        if self.active().is_none() {
            self.active_course_id = course.id;
        }
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let before = self.courses.len();
        self.courses.retain(|c| c.id != id);
        if self.courses.len() == before {
            return Err(format!("unknown course id: {id}"));
        }
        for group in &mut self.paper_groups {
            group.paper_ids.retain(|paper| paper != id);
        }
        if self.active_course_id == id {
            self.active_course_id = self
                .courses
                .first()
                .map(|c| c.id.clone())
                .unwrap_or_default();
        }
        Ok(())
    }

    /// Creates a named paper group. Names are trimmed and must be unique
    /// (case-insensitively) among the existing groups.
    pub fn create_group(&mut self, name: &str) -> Result<PaperGroup, String> {
        let name = checked_group_name(name)?;
        if self
            .paper_groups
            .iter()
            .any(|g| g.name.to_lowercase() == name.to_lowercase())
        {
            return Err(format!("分组「{name}」已存在"));
        }
        let group = PaperGroup {
            id: self.next_group_id(),
            name,
            paper_ids: Vec::new(),
            emoji: None,
        };
        self.paper_groups.push(group.clone());
        Ok(group)
    }

    pub fn rename_group(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = checked_group_name(name)?;
        if self
            .paper_groups
            .iter()
            .any(|g| g.id != id && g.name.to_lowercase() == name.to_lowercase())
        {
            return Err(format!("分组「{name}」已存在"));
        }
        let group = self
            .paper_groups
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or_else(|| "分组不存在".to_string())?;
        group.name = name;
        Ok(())
    }

    pub fn delete_group(&mut self, id: &str) -> Result<(), String> {
        let before = self.paper_groups.len();
        self.paper_groups.retain(|g| g.id != id);
        if self.paper_groups.len() == before {
            return Err("分组不存在".to_string());
        }
        Ok(())
    }

    /// Puts a paper into `group_id`, or leaves it ungrouped when `None`. Only
    /// papers (`kind == "paper"`) can be grouped, and a paper belongs to at most
    /// one group.
    pub fn set_paper_group(&mut self, paper_id: &str, group_id: Option<&str>) -> Result<(), String> {
        let course = self
            .courses
            .iter()
            .find(|c| c.id == paper_id)
            .ok_or_else(|| format!("unknown course id: {paper_id}"))?;
        if course.kind != "paper" {
            return Err("只能对论文分组".to_string());
        }
        if let Some(group_id) = group_id {
            if !self.paper_groups.iter().any(|g| g.id == group_id) {
                return Err("分组不存在".to_string());
            }
        }
        for group in &mut self.paper_groups {
            group.paper_ids.retain(|id| id != paper_id);
        }
        if let Some(group_id) = group_id {
            if let Some(group) = self.paper_groups.iter_mut().find(|g| g.id == group_id) {
                group.paper_ids.push(paper_id.to_string());
            }
        }
        Ok(())
    }

    fn next_group_id(&self) -> String {
        let mut n = 1;
        loop {
            let candidate = format!("g-{n}");
            if !self.paper_groups.iter().any(|g| g.id == candidate) {
                return candidate;
            }
            n += 1;
        }
    }
}

fn checked_group_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("分组名称不能为空".to_string());
    }
    if name.chars().count() > 40 {
        return Err("分组名称过长（上限 40 字）".to_string());
    }
    Ok(name.to_string())
}

/// Loads `library.json`, or migrates a single-course install into one on first
/// run (the pre-course-package build shipped exactly one course).
pub fn load_or_migrate(
    library_path: &Path,
    media_dir: PathBuf,
    data_dir: PathBuf,
    title: &str,
) -> Result<Library, String> {
    if let Some(lib) = Library::load(library_path)? {
        if lib.active().is_some() {
            return Ok(lib);
        }
    }
    let lib = Library::with_default_course(DEFAULT_ID, title, media_dir, data_dir);
    lib.save(library_path)?;
    Ok(lib)
}

/// Id of the migrated single-course package.
pub const DEFAULT_ID: &str = "matrix-theory";

fn same_path(a: &Path, b: &Path) -> bool {
    let ca = a.canonicalize().unwrap_or_else(|_| a.to_path_buf());
    let cb = b.canonicalize().unwrap_or_else(|_| b.to_path_buf());
    ca == cb
}

/// What a directory offers — shown in the "add course" preview so the user can
/// see what will work (videos, PDF, transcripts, index) before committing.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseScan {
    pub path: String,
    pub title: String,
    pub videos: Vec<String>,
    pub pdf: Option<String>,
    pub transcript_files: usize,
    pub has_index: bool,
    pub has_courseware: bool,
}

impl CourseScan {
    /// A directory is a usable course when it has media, or when it already
    /// carries a reading tree (a spec ships only HTML + index.json).
    pub fn is_usable(&self) -> bool {
        !self.videos.is_empty() || self.pdf.is_some() || self.has_index
    }
}

/// Video file names in a course directory, sorted for a stable episode order.
pub fn video_files(path: &Path) -> Result<Vec<String>, String> {
    let mut videos: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(path).map_err(|e| format!("读取目录失败: {e}"))?.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if VIDEO_EXTS.contains(&ext.as_str()) {
            videos.push(name);
        }
    }
    videos.sort();
    Ok(videos)
}

/// First PDF in a course directory (the textbook, when there is one).
pub fn pdf_file(path: &Path) -> Option<String> {
    all_pdf_files(path).into_iter().next()
}

/// Every PDF in the directory, sorted by file name for stable ordering.
pub fn all_pdf_files(path: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| name.to_lowercase().ends_with(".pdf"))
        .collect();
    names.sort();
    names
}

/// Writes a minimal `data/index.json` for a directory that has videos but no
/// chapter data: one chapter "全部视频", one section per video file, each
/// episode a single segment covering the whole file. A directory with only a
/// PDF gets a "教材" chapter whose sections come from the PDF bookmark
/// outline, and every further PDF becomes its own chapter. PDFs without a
/// bookmark outline (scanned slide decks) list one section per page. Never
/// overwrites an existing index — hand-authored chapter trees stay authoritative.
pub fn write_placeholder_index(
    path: &Path,
    title: &str,
    instructor: &str,
) -> Result<bool, String> {
    let data = path.join("data");
    let target = data.join("index.json");
    if target.is_file() {
        return Ok(false);
    }
    let videos = video_files(path)?;
    let pdfs = all_pdf_files(path);
    let pdf = pdfs.first().cloned();
    // Extra PDFs become selectable volumes in the reader's volume picker.
    let extra_volumes: Vec<TextbookInfo> = if videos.is_empty() {
        pdfs.iter()
            .skip(1)
            .map(|file| TextbookInfo {
                title: Path::new(file)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| file.clone()),
                author: String::new(),
                pdf_file: file.clone(),
                page_offset: 0,
            })
            .collect()
    } else {
        Vec::new()
    };
    std::fs::create_dir_all(&data).map_err(|e| format!("创建数据目录失败: {e}"))?;

    let mut sections = Vec::new();
    let mut episodes = Vec::new();
    // A textbook-only course (PDFs but no videos) gets one chapter per PDF.
    // Sections come from the PDF bookmark outline; scanned decks have no
    // outline and no text layer, so they fall back to one "第 N 页" section
    // per slide page. Each section records its owning PDF in `pages` so the
    // reader can switch volumes when the tree is clicked.
    let mut chapters: Vec<Chapter> = Vec::new();
    let mut running = 0usize;
    if videos.is_empty() {
        for (ci, file) in pdfs.iter().enumerate() {
            let stem = Path::new(file)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| file.clone());
            let mut ch_sections = Vec::new();
            let outline = crate::pdf_outline::pdf_outline(&path.join(file), 200);
            if outline.is_empty() {
                let total = crate::pdf_outline::pdf_page_count(&path.join(file), 200);
                for page in 1..=total {
                    running += 1;
                    ch_sections.push(Section {
                        number: format!("s{running:02}"),
                        title: format!("第 {page} 页"),
                        book_page: 0,
                        pdf_page: i64::from(page),
                        pages: [(file.clone(), i64::from(page))].into_iter().collect(),
                    });
                }
            } else {
                for (_, title, page) in outline {
                    running += 1;
                    ch_sections.push(Section {
                        number: format!("s{running:02}"),
                        title,
                        book_page: 0,
                        pdf_page: i64::from(page),
                        pages: [(file.clone(), i64::from(page))].into_iter().collect(),
                    });
                }
            }
            chapters.push(Chapter {
                number: format!("c{:02}", ci + 1),
                title: if pdfs.len() == 1 { "教材".to_string() } else { stem },
                sections: ch_sections,
            });
        }
    }
    let chapter_title = if videos.is_empty() { "教材" } else { "全部视频" };
    for (i, name) in videos.iter().enumerate() {
        let number = format!("v{:02}", i + 1);
        let id = format!("p{:02}", i + 1);
        let stem = Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| name.clone());
        sections.push(Section {
            number: number.clone(),
            title: stem.clone(),
            book_page: 0,
            pdf_page: 0,
            pages: Default::default(),
        });
        episodes.push(Episode {
            id,
            title: stem,
            video_file: name.clone(),
            transcript_file: String::new(),
            duration_sec: 0.0,
            kind: String::new(),
            segments: vec![Segment {
                section: number,
                video_start: 0.0,
                video_end: 86_400.0,
                book_page: 0,
                pdf_page: 0,
                pages: Default::default(),
                summary: String::new(),
                confidence: String::new(),
                evidence: String::new(),
            }],
        });
    }

    let index = Index {
        textbook: TextbookInfo {
            // Label the primary volume by its file name (same rule as the
            // extra volumes) so multi-PDF courses don't show the course name
            // on the first picker item while every other item shows a file.
            title: pdf
                .as_deref()
                .and_then(|f| Path::new(f).file_stem())
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| title.to_string()),
            author: instructor.to_string(),
            pdf_file: pdf.unwrap_or_default(),
            page_offset: 0,
        },
        textbooks: extra_volumes,
        chapters: if videos.is_empty() {
            chapters
        } else {
            vec![Chapter {
                number: "0".to_string(),
                title: chapter_title.to_string(),
                sections,
            }]
        },
        episodes,
        supplements: Vec::new(),
    };
    let json = serde_json::to_string_pretty(&index)
        .map_err(|e| format!("索引序列化失败: {e}"))?;
    std::fs::write(&target, json).map_err(|e| format!("写入索引失败: {e}"))?;
    Ok(true)
}

/// Scans a directory to see whether it can become a course package.
pub fn scan(path: &Path) -> Result<CourseScan, String> {
    if !path.is_dir() {
        return Err(format!("目录不存在: {}", path.display()));
    }
    let videos = video_files(path)?;
    let pdf = pdf_file(path);

    let transcript_dir = path.join("transcripts");
    let transcript_files = std::fs::read_dir(&transcript_dir)
        .map(|d| {
            d.flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .ends_with("_result.json")
                })
                .count()
        })
        .unwrap_or(0);

    let data = path.join("data");
    let has_index = data.join("index.json").is_file();
    let has_courseware = data.join("courseware.json").is_file();

    let title = std::fs::read_to_string(path.join(COURSE_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str::<Course>(&raw).ok())
        .map(|c| c.title)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| {
            path.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "新课程".to_string())
        });

    Ok(CourseScan {
        path: path.to_string_lossy().to_string(),
        title,
        videos,
        pdf,
        transcript_files,
        has_index,
        has_courseware,
    })
}

/// Where `index.json` lives for a course.
pub fn load_index(course: &Course) -> Result<crate::models::Index, String> {
    let path = course.data_dir().join("index.json");
    let json = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    crate::models::Index::from_json(&json)
}

/// A course whose index only has the single placeholder chapter was generated
/// by [`write_placeholder_index`] and can still be re-chaptered automatically.
/// "全部视频" marks video courses; "教材" marks textbook-only courses whose
/// sections mirror the PDF bookmark outline.
pub fn is_placeholder(index: &crate::models::Index) -> bool {
    index.chapters.len() == 1 && matches!(index.chapters[0].title.as_str(), "全部视频" | "教材")
}

/// Page counts per PDF path, keyed by (mtime, len). `course_statuses` parses
/// every textbook PDF on each panel open; without this cache that is ~2s of
/// lopdf work per click on the main thread (whole-app freeze).
struct PdfPagesCache {
    hits: std::sync::atomic::AtomicUsize,
    misses: std::sync::atomic::AtomicUsize,
    entries: std::sync::Mutex<
        std::collections::HashMap<
            PathBuf,
            (Option<std::time::SystemTime>, u64, Option<usize>),
        >,
    >,
}

fn pdf_cache() -> &'static PdfPagesCache {
    use std::sync::atomic::AtomicUsize;
    static CACHE: std::sync::OnceLock<PdfPagesCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| PdfPagesCache {
        hits: AtomicUsize::new(0),
        misses: AtomicUsize::new(0),
        entries: std::sync::Mutex::new(std::collections::HashMap::new()),
    })
}

/// Test/observability hooks for the PDF page cache.
pub fn pdf_cache_hits() -> usize {
    use std::sync::atomic::Ordering;
    pdf_cache().hits.load(Ordering::Relaxed)
}

pub fn pdf_cache_misses() -> usize {
    use std::sync::atomic::Ordering;
    pdf_cache().misses.load(Ordering::Relaxed)
}

/// Pages in a PDF, or `None` when the file is unreadable. Cached per
/// (mtime, size): a rewritten file re-parses.
pub fn pdf_pages(path: &Path) -> Option<usize> {
    use std::sync::atomic::Ordering;
    let meta = std::fs::metadata(path).ok();
    let stamp: (Option<std::time::SystemTime>, u64) = match &meta {
        Some(meta) => (meta.modified().ok(), meta.len()),
        None => (None, u64::MAX),
    };
    let cache = pdf_cache();
    if let Ok(entries) = cache.entries.lock() {
        if let Some((mtime, len, pages)) = entries.get(path) {
            if *mtime == stamp.0 && *len == stamp.1 {
                cache.hits.fetch_add(1, Ordering::Relaxed);
                return *pages;
            }
        }
    }
    cache.misses.fetch_add(1, Ordering::Relaxed);
    let pages = lopdf::Document::load(path).ok().map(|doc| doc.get_pages().len());
    if let Ok(mut entries) = cache.entries.lock() {
        entries.insert(path.to_path_buf(), (stamp.0, stamp.1, pages));
    }
    pages
}

/// Number of `transcripts/*_result.json` files.
pub fn transcript_count(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with("_result.json")
        })
        .count()
}

/// What a course package contains right now.
///
/// Importing a course can take a long time (14 lectures, several GB), so the UI
/// needs a cheap way to answer "did everything arrive?": how many videos, how
/// many transcripts, whether the textbook PDF is attached, how many chapters
/// the index describes.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseStatus {
    pub videos: usize,
    pub transcripts: usize,
    pub episodes: usize,
    pub chapters: usize,
    pub sections: usize,
    pub has_index: bool,
    pub placeholder_index: bool,
    pub textbook: Option<String>,
    pub textbook_pages: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseStatusRow {
    pub course_id: String,
    pub status: CourseStatus,
}

/// Counts what is on disk for one course.
pub fn course_status(course: &Course) -> Result<CourseStatus, String> {
    let videos = video_files(&course.path)?.len();
    let transcripts = transcript_count(&course.transcript_dir());
    let index = load_index(course).ok();
    let (episodes, chapters, sections, has_index, placeholder_index) = match &index {
        Some(index) => (
            index.episodes.len(),
            index.chapters.len(),
            index
                .chapters
                .iter()
                .map(|chapter| chapter.sections.len())
                .sum::<usize>(),
            true,
            is_placeholder(index),
        ),
        None => (0, 0, 0, false, false),
    };
    let attached = index.as_ref().and_then(|index| {
        let name = index.textbook.pdf_file.trim();
        if name.is_empty() {
            return None;
        }
        let path = course.path.join(name);
        path.is_file().then(|| (name.to_string(), path))
    });
    let (textbook, textbook_pages) = match attached {
        Some((name, path)) => (Some(name), pdf_pages(&path)),
        None => (None, None),
    };
    Ok(CourseStatus {
        videos,
        transcripts,
        episodes,
        chapters,
        sections,
        has_index,
        placeholder_index,
        textbook,
        textbook_pages,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn library_roundtrips_through_disk() {
        let dir = tmp();
        let path = dir.path().join(LIBRARY_FILE);
        let mut lib = Library::with_default_course(
            "matrix",
            "工程矩阵理论",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        lib.add(Course::new("physics", "大学物理", dir.path().join("phys")))
            .unwrap();
        lib.switch("physics").unwrap();
        lib.save(&path).unwrap();

        let back = Library::load(&path).unwrap().expect("library exists");
        assert_eq!(back, lib);
        assert_eq!(back.active().unwrap().id, "physics");
    }

    #[test]
    fn load_returns_none_when_missing() {
        let dir = tmp();
        assert!(Library::load(&dir.path().join(LIBRARY_FILE)).unwrap().is_none());
    }

    #[test]
    fn ensure_active_available_repoints_when_the_selected_dir_vanishes() {
        let dir = tmp();
        let mut lib = Library::with_default_course(
            "matrix",
            "工程矩阵理论",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        std::fs::create_dir_all(dir.path().join("phys")).unwrap();
        lib.add(Course::new("physics", "大学物理", dir.path().join("phys")))
            .unwrap();
        lib.switch("matrix").unwrap(); // active selection now points at a missing dir

        assert_eq!(lib.ensure_active_available().as_deref(), Some("physics"));
        assert_eq!(lib.active_course_id, "physics");
    }

    #[test]
    fn ensure_active_available_keeps_a_healthy_selection() {
        let dir = tmp();
        std::fs::create_dir_all(dir.path().join("media")).unwrap();
        let mut lib = Library::with_default_course(
            "matrix",
            "工程矩阵理论",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        assert_eq!(lib.ensure_active_available(), None);
        assert_eq!(lib.active_course_id, "matrix");
    }

    #[test]
    fn ensure_active_available_does_nothing_when_no_directory_survives() {
        let dir = tmp();
        let mut lib = Library::with_default_course(
            "matrix",
            "工程矩阵理论",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        // Nothing on disk to fall back to: leave the selection as-is (the
        // caller decides the last-resort behaviour).
        assert_eq!(lib.ensure_active_available(), None);
        assert_eq!(lib.active_course_id, "matrix");
    }

    #[test]
    fn re_importing_a_course_whose_directory_vanished_replaces_the_stale_entry() {
        let dir = tmp();
        let mut lib = Library::with_default_course(
            "matrix",
            "工程矩阵理论",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        let spec_dir = dir.path().join("3GPP 38.331");
        // Registered once; the directory has since been deleted.
        lib.add(Course::new("specid", "3GPP TS 38.331", spec_dir.clone()))
            .unwrap();
        lib.switch("specid").unwrap();

        // Re-importing the same location must succeed, not report a duplicate.
        lib.add(Course::new("specid", "3GPP TS 38.331", spec_dir))
            .unwrap();
        assert_eq!(lib.courses.iter().filter(|c| c.id == "specid").count(), 1);
        // The re-imported course becomes the selection (the stale one is gone).
        assert_eq!(lib.active_course_id, "specid");
    }

    #[test]
    fn adding_a_duplicate_of_a_live_course_still_refuses() {
        let dir = tmp();
        let mut lib = Library::with_default_course(
            "matrix",
            "工程矩阵理论",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        std::fs::create_dir_all(dir.path().join("live")).unwrap();
        lib.add(Course::new("specid", "3GPP TS 38.331", dir.path().join("live")))
            .unwrap();
        let err = lib
            .add(Course::new("other", "另一门课", dir.path().join("live")))
            .unwrap_err();
        assert!(err.contains("添加过了"), "{err}");
    }

    #[test]
    fn course_group_roundtrips_through_disk() {
        let dir = tmp();
        let path = dir.path().join(LIBRARY_FILE);
        let mut lib = Library::with_default_course(
            "matrix",
            "工程矩阵理论",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        lib.courses[0].group = Some("数学".to_string());
        lib.save(&path).unwrap();
        let back = Library::load(&path).unwrap().expect("exists");
        assert_eq!(back.courses[0].group.as_deref(), Some("数学"));

        // a library written before the field existed still loads (serde default)
        let legacy = format!(
            r#"{{"activeCourseId":"matrix","courses":[{{"id":"matrix","title":"工程矩阵理论","instructor":"","path":"{}"}}]}}"#,
            dir.path().join("media").to_string_lossy().replace('\\', "\\\\")
        );
        std::fs::write(&path, legacy).unwrap();
        let back = Library::load(&path).unwrap().expect("exists");
        assert_eq!(back.courses[0].group, None);
    }

    #[test]
    fn migration_creates_one_course_with_pinned_data_dir() {
        let dir = tmp();
        let lib = Library::with_default_course(
            "matrix-theory",
            "工程矩阵理论",
            dir.path().join("media"),
            dir.path().join("legacy-data"),
        );
        let course = lib.active().unwrap();
        assert_eq!(course.path, dir.path().join("media"));
        assert_eq!(course.data_dir(), dir.path().join("legacy-data"));
        assert_eq!(course.transcript_dir(), dir.path().join("media/transcripts"));
    }

    #[test]
    fn switching_to_an_unknown_course_is_an_error() {
        let mut lib = Library::with_default_course(
            "a",
            "A",
            PathBuf::from("/tmp/a"),
            PathBuf::from("/tmp/a/data"),
        );
        assert!(lib.switch("nope").is_err());
        assert_eq!(lib.active_course_id, "a");
    }

    #[test]
    fn adding_duplicates_by_id_or_path_is_refused() {
        let dir = tmp();
        // The duplicate refusal applies to registrations whose directories
        // still exist; vanished ones are replaced instead (see the
        // re_importing_* test).
        std::fs::create_dir_all(dir.path().join("media")).unwrap();
        std::fs::create_dir_all(dir.path().join("other")).unwrap();
        let mut lib = Library::with_default_course(
            "a",
            "A",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        lib.add(Course::new("a", "dup", dir.path().join("other"))).unwrap_err();
        lib.add(Course::new("b", "same dir", dir.path().join("media"))).unwrap_err();
        lib.add(Course::new("b", "new", dir.path().join("media2"))).unwrap();
        assert_eq!(lib.courses.len(), 2);
    }

    fn paper_course(id: &str, dir: &Path) -> Course {
        let mut course = Course::new(id, id, dir.join(id));
        course.kind = "paper".to_string();
        course
    }

    #[test]
    fn paper_groups_are_created_trimmed_and_deduplicated() {
        let dir = tmp();
        let mut lib = Library::with_default_course(
            "a",
            "A",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        let group = lib.create_group("  组A ").unwrap();
        assert_eq!(group.name, "组A");
        assert!(lib.create_group("   ").is_err());
        assert!(lib.create_group("组A").is_err());
        assert!(lib.create_group("组a").is_err());
        let second = lib.create_group("组B").unwrap();
        assert_ne!(second.id, group.id);
        assert_eq!(lib.paper_groups, vec![group, second]);
    }

    #[test]
    fn a_paper_belongs_to_one_group_and_only_papers_can_join() {
        let dir = tmp();
        let mut lib = Library::with_default_course(
            "a",
            "A",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        lib.add(paper_course("p1", dir.path())).unwrap();
        lib.add(paper_course("p2", dir.path())).unwrap();
        let g1 = lib.create_group("一").unwrap();
        let g2 = lib.create_group("二").unwrap();
        lib.set_paper_group("p1", Some(&g1.id)).unwrap();
        lib.set_paper_group("p2", Some(&g1.id)).unwrap();
        assert!(lib.set_paper_group("a", Some(&g1.id)).is_err());
        assert!(lib.set_paper_group("p1", Some("nope")).is_err());
        lib.set_paper_group("p1", Some(&g2.id)).unwrap();
        let in_g1 = lib.paper_groups.iter().find(|g| g.id == g1.id).unwrap();
        let in_g2 = lib.paper_groups.iter().find(|g| g.id == g2.id).unwrap();
        assert_eq!(in_g1.paper_ids, vec!["p2".to_string()]);
        assert_eq!(in_g2.paper_ids, vec!["p1".to_string()]);
        lib.set_paper_group("p1", None).unwrap();
        assert!(lib
            .paper_groups
            .iter()
            .all(|g| !g.paper_ids.contains(&"p1".to_string())));
    }

    #[test]
    fn renaming_and_deleting_groups_keeps_members_consistent() {
        let dir = tmp();
        let mut lib = Library::with_default_course(
            "a",
            "A",
            dir.path().join("media"),
            dir.path().join("data"),
        );
        lib.add(paper_course("p1", dir.path())).unwrap();
        lib.add(paper_course("p2", dir.path())).unwrap();
        let g1 = lib.create_group("旧").unwrap();
        let g2 = lib.create_group("别的").unwrap();
        lib.set_paper_group("p1", Some(&g1.id)).unwrap();
        lib.rename_group(&g1.id, " 新 ").unwrap();
        assert_eq!(lib.paper_groups[0].name, "新");
        assert!(lib.rename_group(&g1.id, " ").is_err());
        assert!(lib.rename_group(&g1.id, "别的").is_err());
        assert!(lib.rename_group("nope", "x").is_err());
        lib.delete_group(&g1.id).unwrap();
        assert_eq!(lib.paper_groups, vec![g2]);
        assert!(lib.delete_group(&g1.id).is_err());
        lib.set_paper_group("p2", Some(lib.paper_groups[0].id.clone().as_str())).unwrap();
        lib.remove("p2").unwrap();
        assert!(lib.paper_groups[0].paper_ids.is_empty());
    }

    #[test]
    fn a_library_without_paper_groups_still_loads() {
        let dir = tmp();
        let path = dir.path().join(LIBRARY_FILE);
        let raw = r#"{
            "activeCourseId": "a",
            "courses": [
                {"id": "a", "title": "A", "path": "/tmp/a"}
            ]
        }"#;
        std::fs::write(&path, raw).unwrap();
        let lib = Library::load(&path).unwrap().unwrap();
        assert!(lib.paper_groups.is_empty());
    }

    #[test]
    fn removing_the_active_course_selects_another_one() {
        let dir = tmp();
        let mut lib = Library::with_default_course(
            "a",
            "A",
            dir.path().join("m1"),
            dir.path().join("d1"),
        );
        lib.add(Course::new("b", "B", dir.path().join("m2"))).unwrap();
        lib.switch("b").unwrap();
        lib.remove("b").unwrap();
        assert_eq!(lib.active_course_id, "a");
        assert!(lib.remove("b").is_err());
    }

    #[test]
    fn scan_reports_what_a_directory_offers() {
        let dir = tmp();
        std::fs::write(dir.path().join("p01.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("p02.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("book.pdf"), b"x").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        std::fs::create_dir_all(dir.path().join("transcripts")).unwrap();
        std::fs::write(dir.path().join("transcripts/p01_result.json"), b"{}").unwrap();
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join("data/index.json"), b"{}").unwrap();

        let s = scan(dir.path()).unwrap();
        assert_eq!(s.videos, vec!["p01.mp4", "p02.mp4"]);
        assert_eq!(s.pdf.as_deref(), Some("book.pdf"));
        assert_eq!(s.transcript_files, 1);
        assert!(s.has_index);
        assert!(!s.has_courseware);
        assert!(s.is_usable());
        assert_eq!(s.title, dir.path().file_name().unwrap().to_string_lossy());
    }

    #[test]
    fn load_or_migrate_creates_a_default_library_once() {
        let dir = tmp();
        let lib_path = dir.path().join(LIBRARY_FILE);
        let lib = load_or_migrate(
            &lib_path,
            dir.path().join("media"),
            dir.path().join("data"),
            "工程矩阵理论",
        )
        .unwrap();
        assert_eq!(lib.courses.len(), 1);
        assert_eq!(lib.active_course_id, DEFAULT_ID);
        assert!(lib_path.is_file(), "migration must persist the library");

        // Second call reads the file instead of re-creating it.
        let again = load_or_migrate(
            &lib_path,
            dir.path().join("other-media"),
            dir.path().join("other-data"),
            "别的课",
        )
        .unwrap();
        assert_eq!(again, lib);
    }

    #[test]
    fn load_or_migrate_replaces_an_empty_library() {
        let dir = tmp();
        let lib_path = dir.path().join(LIBRARY_FILE);
        let empty = Library {
            active_course_id: String::new(),
            courses: Vec::new(),
            paper_groups: Vec::new(),
        };
        empty.save(&lib_path).unwrap();
        let lib = load_or_migrate(
            &lib_path,
            dir.path().join("media"),
            dir.path().join("data"),
            "工程矩阵理论",
        )
        .unwrap();
        assert_eq!(lib.courses.len(), 1);
    }

    #[test]
    fn scan_prefers_the_title_from_course_json() {
        let dir = tmp();
        std::fs::write(dir.path().join("p01.mp4"), b"x").unwrap();
        std::fs::write(
            dir.path().join(COURSE_FILE),
            r#"{"id":"x","title":"高等数学","path":"/tmp/x"}"#,
        )
        .unwrap();
        let s = scan(dir.path()).unwrap();
        assert_eq!(s.title, "高等数学");
    }

    #[test]
    fn scan_of_a_missing_directory_fails() {
        let dir = tmp();
        assert!(scan(&dir.path().join("nope")).is_err());
    }

    #[test]
    fn scan_of_an_empty_directory_is_not_usable() {
        let dir = tmp();
        let s = scan(dir.path()).unwrap();
        assert!(!s.is_usable());
        assert!(s.videos.is_empty());
        assert!(s.pdf.is_none());
    }

    #[test]
    fn placeholder_index_describes_every_video() {
        let dir = tmp();
        std::fs::write(dir.path().join("p01.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("p02.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("book.pdf"), b"x").unwrap();

        let wrote = write_placeholder_index(dir.path(), "高等数学", "张三").unwrap();
        assert!(wrote);

        let raw = std::fs::read_to_string(dir.path().join("data/index.json")).unwrap();
        let index = crate::models::Index::from_json(&raw).unwrap();
        // Volume labels come from the file name, not the course title.
        assert_eq!(index.textbook.title, "book");
        assert_eq!(index.textbook.pdf_file, "book.pdf");
        assert_eq!(index.chapters.len(), 1);
        assert_eq!(index.chapters[0].title, "全部视频");
        let numbers: Vec<&str> = index.chapters[0]
            .sections
            .iter()
            .map(|s| s.number.as_str())
            .collect();
        assert_eq!(numbers, vec!["v01", "v02"]);
        assert_eq!(index.episodes.len(), 2);
        assert_eq!(index.episodes[0].video_file, "p01.mp4");
        assert_eq!(index.episodes[0].segments[0].section, "v01");
        assert_eq!(index.episodes[1].segments[0].section, "v02");
    }

    #[test]
    fn placeholder_index_never_overwrites_a_real_index() {
        let dir = tmp();
        std::fs::write(dir.path().join("p01.mp4"), b"x").unwrap();
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join("data/index.json"), r#"{"chapters":[]}"#).unwrap();

        let wrote = write_placeholder_index(dir.path(), "高等数学", "张三").unwrap();
        assert!(!wrote);
        let raw = std::fs::read_to_string(dir.path().join("data/index.json")).unwrap();
        assert_eq!(raw, r#"{"chapters":[]}"#);
    }

    #[test]
    fn placeholder_index_without_videos_is_still_written() {
        let dir = tmp();
        std::fs::write(dir.path().join("book.pdf"), b"x").unwrap();
        assert!(write_placeholder_index(dir.path(), "只看书", "").unwrap());
        let raw = std::fs::read_to_string(dir.path().join("data/index.json")).unwrap();
        // The course title survives in the course record; the volume label
        // itself comes from the PDF file name.
        assert!(raw.contains("book.pdf"));
    }
    #[test]
    fn placeholder_index_of_a_textbook_uses_the_pdf_outline() {
        let dir = tmp();
        write_pdf_with_outline(
            &dir.path().join("book.pdf"),
            &[("第一章 引言", 0), ("第二章 线性空间", 1)],
        );
        assert!(write_placeholder_index(dir.path(), "只看书", "").unwrap());
        let raw = std::fs::read_to_string(dir.path().join("data/index.json")).unwrap();
        let index = crate::models::Index::from_json(&raw).unwrap();
        assert_eq!(index.chapters.len(), 1);
        assert_eq!(index.chapters[0].title, "教材");
        assert_eq!(index.episodes.len(), 0);
        let secs = &index.chapters[0].sections;
        assert_eq!(secs.len(), 2);
        assert_eq!(secs[0].number, "s01");
        assert_eq!(secs[0].title, "第一章 引言");
        assert_eq!(secs[0].pdf_page, 1);
        assert_eq!(secs[1].pdf_page, 2);
        assert!(is_placeholder(&index));
        assert!(scan(dir.path()).unwrap().is_usable());
    }
    #[test]
    fn placeholder_index_of_a_textbook_registers_extra_pdfs_as_volumes() {
        let dir = tmp();
        write_pdf_with_outline(&dir.path().join("b_ch2.pdf"), &[("第二章", 0)]);
        write_pdf_with_outline(&dir.path().join("a_ch1.pdf"), &[("第一章", 0)]);
        assert!(write_placeholder_index(dir.path(), "多册", "").unwrap());
        let raw = std::fs::read_to_string(dir.path().join("data/index.json")).unwrap();
        let index = crate::models::Index::from_json(&raw).unwrap();
        // Sorted names: the first becomes primary, the rest extra volumes.
        assert_eq!(index.textbook.pdf_file, "a_ch1.pdf");
        // The primary volume is labeled by its file name too, so the picker
        // never hides a real document behind the course title.
        assert_eq!(index.textbook.title, "a_ch1");
        assert_eq!(
            index
                .textbooks
                .iter()
                .map(|b| (b.pdf_file.as_str(), b.title.as_str()))
                .collect::<Vec<_>>(),
            vec![("b_ch2.pdf", "b_ch2")]
        );
        assert_eq!(index.chapters[0].sections.len(), 1);
        assert_eq!(index.chapters[0].sections[0].title, "第一章");
    }
    #[test]
    fn placeholder_index_of_a_scanned_deck_lists_its_pages() {
        let dir = tmp();
        write_pdf_with_outline(&dir.path().join("deck.pdf"), &[]);
        assert!(write_placeholder_index(dir.path(), "扫描讲义", "").unwrap());
        let raw = std::fs::read_to_string(dir.path().join("data/index.json")).unwrap();
        let index = crate::models::Index::from_json(&raw).unwrap();
        assert_eq!(index.chapters.len(), 1);
        assert_eq!(index.chapters[0].title, "教材");
        let secs = &index.chapters[0].sections;
        assert_eq!(secs.len(), 1);
        assert_eq!(secs[0].title, "第 1 页");
        assert_eq!(secs[0].pdf_page, 1);
        assert_eq!(secs[0].pages.get("deck.pdf"), Some(&1));
    }

    #[test]
    fn placeholder_index_of_mixed_decks_builds_one_chapter_per_pdf() {
        let dir = tmp();
        write_pdf_with_outline(&dir.path().join("a_outlined.pdf"), &[("第一章", 0)]);
        write_pdf_with_outline(&dir.path().join("b_scanned.pdf"), &[]);
        write_pdf_with_outline(&dir.path().join("c_scanned2.pdf"), &[]);
        assert!(write_placeholder_index(dir.path(), "多册扫描", "").unwrap());
        let raw = std::fs::read_to_string(dir.path().join("data/index.json")).unwrap();
        let index = crate::models::Index::from_json(&raw).unwrap();
        let titles = index
            .chapters
            .iter()
            .map(|c| (c.title.as_str(), c.sections.len()))
            .collect::<Vec<_>>();
        assert_eq!(
            titles,
            vec![("a_outlined", 1), ("b_scanned", 1), ("c_scanned2", 1)]
        );
        // Section numbers run globally across chapters; each section carries
        // its owning PDF so the reader can switch volumes on click.
        let nums = index
            .chapters
            .iter()
            .flat_map(|c| c.sections.iter().map(|s| s.number.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(nums, vec!["s01", "s02", "s03"]);
        let ch3 = &index.chapters[2].sections[0];
        assert_eq!(ch3.title, "第 1 页");
        assert_eq!(ch3.pages.get("c_scanned2.pdf"), Some(&1));
        // Primary keeps its outline section title and page anchor.
        let ch1 = &index.chapters[0].sections[0];
        assert_eq!(ch1.title, "第一章");
        assert_eq!(ch1.pages.get("a_outlined.pdf"), Some(&1));
    }

    /// Writes a PDF with `items.len()` pages, each bookmarked: (title, 0-based
    /// page). Test fixture for outline-driven placeholder indexes.
    pub(crate) fn write_pdf_with_outline(path: &Path, items: &[(&str, u32)]) {
        use lopdf::{dictionary, Bookmark, Document, Object, Stream};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let page_count = items.len().max(1);
        let mut page_ids = Vec::new();
        for _ in 0..page_count {
            let content_id = doc.add_object(Stream::new(dictionary! {}, b"BT ET".to_vec()));
            page_ids.push(doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "MediaBox" => vec![Object::Integer(0), Object::Integer(0), Object::Integer(200), Object::Integer(200)],
                "Contents" => content_id,
            }));
        }
        doc.objects.insert(pages_id, Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => page_ids.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>(),
            "Count" => page_ids.len() as i64,
        }));
        let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog_id);
        for (title, page_index) in items {
            doc.add_bookmark(Bookmark::new(title.to_string(), [0.0; 3], 0, page_ids[*page_index as usize]), None);
        }
        if let Some(outline_id) = doc.build_outline() {
            if let Ok(catalog) = doc.catalog_mut() {
                catalog.set("Outlines", Object::Reference(outline_id));
            }
        }
        doc.save(path).unwrap();
    }

    fn one_page_pdf(path: &Path) {
        use lopdf::{dictionary, Document, Object, Stream};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let content = Stream::new(dictionary! {}, b"BT ET".to_vec());
        let content_id = doc.add_object(content);
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![Object::Integer(0), Object::Integer(0), Object::Integer(200), Object::Integer(200)],
            "Contents" => content_id,
        });
        doc.objects.insert(pages_id, Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
        }));
        let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog_id);
        doc.save(path).unwrap();
    }

    fn status_fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("course");
        std::fs::create_dir_all(root.join("transcripts")).unwrap();
        std::fs::create_dir_all(root.join("data")).unwrap();
        for name in ["p01 线性空间.mp4", "p02 矩阵.mp4", "p03 分块.mp4"] {
            std::fs::write(root.join(name), b"v").unwrap();
        }
        std::fs::write(root.join("transcripts/p01_result.json"), b"{}").unwrap();
        std::fs::write(root.join("transcripts/p02_result.json"), b"{}").unwrap();
        one_page_pdf(&root.join("textbook.pdf"));
        let index = serde_json::json!({
            "textbook": {"title": "教材", "author": "", "pdfFile": "textbook.pdf", "pageOffset": 0},
            "chapters": [
                {"number": "0", "title": "第0章", "sections": [
                    {"number": "0.1", "title": "a", "bookPage": 1, "pdfPage": 1}
                ]},
                {"number": "1", "title": "第1章", "sections": [
                    {"number": "1.1", "title": "b", "bookPage": 2, "pdfPage": 2},
                    {"number": "1.2", "title": "c", "bookPage": 3, "pdfPage": 3}
                ]}
            ],
            "episodes": [
                {"id": "p01", "title": "一", "videoFile": "p01 线性空间.mp4",
                 "transcriptFile": "transcripts/p01_result.json", "durationSec": 10.0, "segments": []},
                {"id": "p02", "title": "二", "videoFile": "p02 矩阵.mp4",
                 "transcriptFile": "", "durationSec": 10.0, "segments": []}
            ]
        });
        std::fs::write(root.join("data/index.json"), index.to_string()).unwrap();
        dir
    }

    #[test]
    fn status_counts_videos_transcripts_and_textbook() {
        let dir = status_fixture();
        let course = Course::new("c1", "测试课程", dir.path().join("course"));
        let status = course_status(&course).unwrap();
        assert_eq!(status.videos, 3);
        assert_eq!(status.transcripts, 2);
        assert_eq!(status.episodes, 2);
        assert_eq!(status.chapters, 2);
        assert_eq!(status.sections, 3);
        assert!(status.has_index);
        assert!(!status.placeholder_index);
        assert_eq!(status.textbook.as_deref(), Some("textbook.pdf"));
        assert_eq!(status.textbook_pages, Some(1));
    }

    #[test]
    fn status_reports_a_course_without_index_or_textbook() {
        let dir = tmp();
        std::fs::write(dir.path().join("p01.mp4"), b"x").unwrap();
        let course = Course::new("c2", "空课程", dir.path());
        let status = course_status(&course).unwrap();
        assert_eq!(status.videos, 1);
        assert_eq!(status.transcripts, 0);
        assert!(!status.has_index);
        assert_eq!(status.episodes, 0);
        assert_eq!(status.textbook, None);
    }

    #[test]
    fn pdf_pages_caches_by_mtime_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.pdf");
        write_pdf_with_outline(&path, &[]);
        let first = pdf_pages(&path).unwrap();
        assert_eq!(first, 1);
        let hits = crate::courses::pdf_cache_hits();
        let misses = crate::courses::pdf_cache_misses();
        assert_eq!(pdf_pages(&path).unwrap(), 1);
        assert_eq!(crate::courses::pdf_cache_hits(), hits + 1);
        assert_eq!(crate::courses::pdf_cache_misses(), misses);
        // A rewritten file (same path, new mtime/size) must re-parse.
        write_pdf_with_outline(&path, &[("a", 0)]);
        let misses = crate::courses::pdf_cache_misses();
        assert_eq!(pdf_pages(&path).unwrap(), 1);
        assert_eq!(crate::courses::pdf_cache_misses(), misses + 1);
    }

    #[test]
    fn placeholder_index_is_reported_as_such() {
        let dir = tmp();
        std::fs::write(dir.path().join("p01.mp4"), b"x").unwrap();
        write_placeholder_index(dir.path(), "课程", "").unwrap();
        let course = Course::new("c3", "课程", dir.path());
        let status = course_status(&course).unwrap();
        assert!(status.has_index);
        assert!(status.placeholder_index);
        assert_eq!(status.episodes, 1);
    }
}
