//! NotebookLM-style Studio artifacts: generated documents attached to a paper
//! notebook (a report, mind-map outline, flashcard deck, quiz, or HTML page).
//!
//! The research agent produces the markdown; this module only owns the
//! artifact record and its persistence. Viewers live in the frontend.

use serde::{Deserialize, Serialize};

use crate::service::AppState;
use crate::store::SessionStore;

/// Kinds the Studio can generate. `report`, `mindmap`, `flashcards` and `quiz`
/// are markdown; `html` is a self-contained HTML document.
pub(crate) const KINDS: [&str; 5] = ["report", "mindmap", "flashcards", "quiz", "html"];
pub(crate) const MAX_TITLE_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioArtifact {
    pub id: String,
    #[serde(default)]
    pub notebook_id: String,
    pub kind: String,
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub source_ids: Vec<String>,
    /// The user prompt (question) that produced the artifact, shown in the
    /// "查看提示和来源" dialog.
    #[serde(default)]
    pub prompt: String,
    pub created_at: i64,
}

fn checked_title(title: &str, content: &str, kind: &str) -> String {
    let title = title.trim();
    let title = if title.is_empty() {
        content
            .lines()
            .map(|line| line.trim().trim_start_matches('#').trim())
            .find(|line| !line.is_empty())
            .unwrap_or(kind)
    } else {
        title
    };
    title.chars().take(MAX_TITLE_CHARS).collect()
}

fn next_stamp(store: &SessionStore) -> Result<i64, String> {
    let latest = store
        .studio_artifacts(None)?
        .iter()
        .map(|artifact| artifact.created_at)
        .max()
        .unwrap_or(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Ok(now.max(latest + 1))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create(
    store: &SessionStore,
    notebook_id: &str,
    kind: &str,
    title: &str,
    content: &str,
    source_ids: &[String],
    prompt: &str,
) -> Result<StudioArtifact, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("产出物内容不能为空。".into());
    }
    if !KINDS.contains(&kind) {
        return Err(format!("不支持的产出物类型：{kind}"));
    }
    let stamp = next_stamp(store)?;
    let artifact = StudioArtifact {
        id: format!("studio-{stamp}"),
        notebook_id: notebook_id.trim().to_string(),
        kind: kind.to_string(),
        title: checked_title(title, content, kind),
        content: content.to_string(),
        source_ids: source_ids.to_vec(),
        prompt: prompt.trim().to_string(),
        created_at: stamp,
    };
    store.save_studio_artifact(&artifact)?;
    Ok(artifact)
}

pub(crate) fn list(
    store: &SessionStore,
    notebook_id: Option<&str>,
) -> Result<Vec<StudioArtifact>, String> {
    store.studio_artifacts(
        notebook_id
            .map(str::trim)
            .filter(|value| !value.is_empty()),
    )
}

pub(crate) fn forget(store: &SessionStore, id: &str) -> Result<bool, String> {
    store.delete_studio_artifact(id.trim())
}

fn find(store: &SessionStore, id: &str) -> Result<StudioArtifact, String> {
    let id = id.trim();
    store
        .studio_artifacts(None)?
        .into_iter()
        .find(|artifact| artifact.id == id)
        .ok_or_else(|| "产出物不存在。".to_string())
}

pub(crate) fn rename(store: &SessionStore, id: &str, title: &str) -> Result<String, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("标题不能为空。".into());
    }
    let title: String = title.chars().take(MAX_TITLE_CHARS).collect();
    if !store.rename_studio_artifact(id.trim(), &title)? {
        return Err("产出物不存在。".into());
    }
    Ok(title)
}

#[tauri::command]
pub fn save_studio_artifact(
    state: tauri::State<'_, AppState>,
    notebook_id: Option<String>,
    kind: String,
    title: String,
    content: String,
    source_ids: Option<Vec<String>>,
    prompt: Option<String>,
) -> Result<StudioArtifact, String> {
    create(
        &state.open_store()?,
        notebook_id.as_deref().unwrap_or(""),
        &kind,
        &title,
        &content,
        &source_ids.unwrap_or_default(),
        prompt.as_deref().unwrap_or(""),
    )
}

#[tauri::command]
pub fn list_studio_artifacts(
    state: tauri::State<'_, AppState>,
    notebook_id: Option<String>,
) -> Result<Vec<StudioArtifact>, String> {
    list(&state.open_store()?, notebook_id.as_deref())
}

#[tauri::command]
pub fn delete_studio_artifact(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    forget(&state.open_store()?, &id)
}

#[tauri::command]
pub fn rename_studio_artifact(
    state: tauri::State<'_, AppState>,
    id: String,
    title: String,
) -> Result<String, String> {
    rename(&state.open_store()?, &id, &title)
}

fn file_stem(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned: String = cleaned.chars().take(60).collect();
    if cleaned.is_empty() {
        "演示文稿".to_string()
    } else {
        cleaned
    }
}

#[tauri::command]
pub async fn export_studio_artifact(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
    format: String,
) -> Result<String, String> {
    use tauri_plugin_dialog::DialogExt;
    let artifact = find(&state.open_store()?, &id)?;
    let format = format.trim().to_ascii_lowercase();
    let (extension, label, is_pdf) = match format.as_str() {
        "pdf" => ("pdf", "PDF 文档", true),
        "pptx" => ("pptx", "PowerPoint 演示文稿", false),
        _ => return Err(format!("不支持的导出格式：{format}")),
    };
    let content = artifact.content.clone();
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        if is_pdf {
            crate::studio_export::pdf_from_html(&content)
        } else {
            crate::studio_export::pptx_bytes(&content)
        }
    })
    .await
    .map_err(|e| format!("导出调度失败：{e}"))??;
    let default_name = format!("{}.{extension}", file_stem(&artifact.title));
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_file_name(&default_name)
            .blocking_save_file()
    })
    .await
    .map_err(|e| format!("对话框调度失败：{e}"))?;
    let Some(dest) = picked else {
        return Err("已取消保存".to_string());
    };
    let dest = dest.into_path().map_err(|e| format!("路径解析失败：{e}"))?;
    std::fs::write(&dest, &bytes).map_err(|e| format!("写入失败：{e}"))?;
    Ok(format!(
        "已导出 {label}：{} ({} bytes)",
        dest.to_string_lossy(),
        bytes.len()
    ))
}

#[tauri::command]
pub fn open_studio_artifact_page(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<String, String> {
    use tauri_plugin_opener::OpenerExt;
    let artifact = find(&state.open_store()?, &id)?;
    let safe: String = artifact
        .id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let path = std::env::temp_dir().join(format!("matrixstudy-{safe}.html"));
    std::fs::write(&path, artifact.content.as_bytes())
        .map_err(|e| format!("无法写入临时文件：{e}"))?;
    app.opener()
        .open_path(path.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| format!("无法打开浏览器：{e}"))?;
    Ok(path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> SessionStore {
        let dir = tempfile::tempdir().unwrap();
        SessionStore::open(&dir.path().join("study.db")).unwrap()
    }

    #[test]
    fn saves_lists_and_deletes_artifacts() {
        let store = store();
        let first = create(
            &store,
            "nb-1",
            "report",
            "",
            "# 研究报告\n\n本文综述了 MIMO 的频谱效率。",
            &["paper-a".into()],
            "写一份研究报告",
        )
        .unwrap();
        assert_eq!(first.title, "研究报告");
        assert_eq!(first.source_ids, vec!["paper-a".to_string()]);
        assert!(first.id.starts_with("studio-"));

        let second = create(&store, "nb-1", "mindmap", "脑图", "- 主题\n  - 分支", &[], "")
            .unwrap();
        let third = create(&store, "nb-2", "quiz", "另一专题测验", "1. 题目", &[], "").unwrap();

        // listing a notebook is scoped and newest first
        let listed = list(&store, Some("nb-1")).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, second.id);
        assert_eq!(listed[1].id, first.id);

        // no filter lists every notebook
        let all = list(&store, None).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].id, third.id);

        // blank notebook ids are treated as "all"
        assert_eq!(list(&store, Some("  ")).unwrap().len(), 3);

        assert!(forget(&store, &first.id).unwrap());
        assert!(!forget(&store, &first.id).unwrap());
        assert_eq!(list(&store, Some("nb-1")).unwrap().len(), 1);
    }

    #[test]
    fn rejects_blank_content_and_unknown_kinds() {
        let store = store();
        let blank = create(&store, "nb-1", "report", "T", "   ", &[], "").unwrap_err();
        assert!(blank.contains("不能为空"));
        let unknown = create(&store, "nb-1", "video", "T", "内容", &[], "").unwrap_err();
        assert!(unknown.contains("不支持"));
        // nothing was written on failure
        assert_eq!(list(&store, None).unwrap().len(), 0);
    }

    #[test]
    fn title_falls_back_to_the_first_heading_or_line() {
        let store = store();
        let artifact = create(&store, "", "report", "", "## 第一节\n正文", &[], "").unwrap();
        assert_eq!(artifact.title, "第一节");
        let artifact = create(&store, "", "report", "", "没有标题的正文", &[], "").unwrap();
        assert_eq!(artifact.title, "没有标题的正文");
        // long titles are truncated to the cap
        let long = "题".repeat(200);
        let artifact = create(&store, "", "report", &long, "正文", &[], "").unwrap();
        assert_eq!(artifact.title.chars().count(), MAX_TITLE_CHARS);
    }
    #[test]
    fn rename_updates_title_and_rejects_blank() {
        let store = store();
        let artifact = create(&store, "nb-1", "report", "旧标题", "正文", &[], "问题").unwrap();
        assert_eq!(rename(&store, &artifact.id, "  新标题  ").unwrap(), "新标题");
        let listed = list(&store, None).unwrap();
        assert_eq!(listed[0].title, "新标题");
        assert_eq!(listed[0].prompt, "问题");
        assert!(rename(&store, &artifact.id, "  ").unwrap_err().contains("不能为空"));
        assert!(rename(&store, "studio-missing", "新").unwrap_err().contains("不存在"));
    }
}
