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

/// Studio 生成任务检查点：一次产物生成的稳定任务 ID（=requestId）与重建字段。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioTask {
    pub id: String,
    pub kind: String,
    pub mode: String,
    pub question: String,
    #[serde(default)]
    pub source_ids: Vec<String>,
    #[serde(default)]
    pub notebook_id: String,
    pub status: String,
    #[serde(default)]
    pub error: String,
    pub created_at: i64,
    pub updated_at: i64,
}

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

/// Splits markdown into `(heading_line, block)` sections. The preamble
/// (text before the first heading) keeps an empty heading line. Blocks keep
/// their heading so a revision can be spliced back byte-for-byte elsewhere.
pub(crate) fn split_sections(content: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    for line in content.lines() {
        let is_heading = line.starts_with('#') && !line.starts_with("#!");
        if is_heading {
            sections.push((line.trim_end().to_string(), String::new()));
        } else {
            if sections.is_empty() {
                sections.push((String::new(), String::new()));
            }
            let block = &mut sections.last_mut().unwrap().1;
            block.push_str(line);
            block.push('\n');
        }
    }
    sections
}

/// Returns the section blocks joined back into one document, with the block
/// under `heading` replaced by `replacement`. Unknown headings are refused —
/// a revision must never silently rewrite the whole document.
pub(crate) fn splice_section(
    content: &str,
    heading: &str,
    replacement: &str,
) -> Result<String, String> {
    let mut replaced = false;
    let mut out = String::new();
    for (line, block) in split_sections(content) {
        if line == heading {
            replaced = true;
            out.push_str(replacement.trim_end());
            out.push('\n');
        } else {
            if !line.is_empty() {
                out.push_str(&line);
                out.push('\n');
            }
            out.push_str(block.trim_end());
            if !block.trim_end().is_empty() {
                out.push('\n');
            }
        }
    }
    if !replaced {
        return Err(format!("找不到要修改的小节：{heading}"));
    }
    Ok(out.trim_end().to_string())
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

/// 重启恢复视图：只列出可操作的检查点——running（应用退出时被打断）
/// 与 failed（生成失败）。completed/interrupted（用户主动取消）不展示。
#[tauri::command]
pub fn list_studio_tasks(state: tauri::State<'_, AppState>) -> Result<Vec<StudioTask>, String> {
    state
        .open_store()?
        .studio_tasks(Some(&["running", "failed"]))
}

#[tauri::command]
pub fn delete_studio_task(state: tauri::State<'_, AppState>, id: String) -> Result<bool, String> {
    state.open_store()?.delete_studio_task(id.trim())
}

/// 单次小节改写的系统提示：只输出目标小节，标题行逐字保留。
pub(crate) const REVISE_SYSTEM: &str = "你是 Studio 文档编辑器。只改写指定小节：输出该小节完整的 Markdown 块，第一行必须逐字保留原小节标题行。不要输出其它小节、代码围栏或解释。保持文档其余部分不动。";

/// 按产物类型组装修订提示词：大纲 + 目标小节原文 + 指令。
/// 未指明小节时取最长的标题块（通常是主体）。返回 (目标标题行, 用户提示词)。
pub(crate) fn build_revision_prompt(
    artifact: &StudioArtifact,
    instruction: &str,
    section: Option<&str>,
) -> Result<(String, String), String> {
    let sections = split_sections(&artifact.content);
    let target = section
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            sections
                .iter()
                .filter(|(heading, _)| !heading.is_empty())
                .max_by_key(|(_, body)| body.chars().count())
                .map(|(heading, _)| heading.clone())
        })
        .ok_or_else(|| "该产出物没有可修改的小节。".to_string())?;
    let target_body = sections
        .iter()
        .find(|(heading, _)| *heading == target)
        .map(|(_, body)| body.trim().to_string())
        .ok_or_else(|| format!("找不到要修改的小节：{target}"))?;
    let mut user = format!("文档类型：{}\n大纲：\n", artifact.kind);
    for (heading, _) in sections.iter().filter(|(h, _)| !h.is_empty()) {
        user.push_str(&format!("- {heading}\n"));
    }
    user.push_str(&format!(
        "\n【要修改的小节原文】\n{}\n\n【修改指令】\n{instruction}",
        target_body
    ));
    Ok((target, user))
}

pub(crate) fn find_artifact(store: &SessionStore, id: &str) -> Result<StudioArtifact, String> {
    find(store, id)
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

/// AI 修订一个 Studio 产物的小节：只重写目标小节，原版保留为另一条产物。
#[tauri::command]
pub async fn revise_studio_artifact(
    state: tauri::State<'_, AppState>,
    id: String,
    instruction: String,
    section: Option<String>,
) -> Result<StudioArtifact, String> {
    let _ = state.begin_task();
    state
        .revise_studio_artifact(&id, &instruction, section)
        .await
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
    fn build_revision_prompt_defaults_to_the_longest_section_and_rejects_unknown() {
        let artifact = StudioArtifact {
            id: "s1".into(),
            notebook_id: "n".into(),
            kind: "report".into(),
            title: "T".into(),
            content: "# 报告\n\n## 背景一\n短\n\n## 方法\n很长的正文内容在这里。\n".into(),
            source_ids: vec![],
            prompt: String::new(),
            created_at: 1,
        };
        let (target, user) = build_revision_prompt(&artifact, "改写", None).unwrap();
        assert_eq!(target, "## 方法");
        assert!(user.contains("- ## 背景"));
        assert!(user.contains("很长的正文内容"));
        assert!(user.ends_with("【修改指令】\n改写"));
        let err = build_revision_prompt(&artifact, "改写", Some("## 缺失")).unwrap_err();
        assert!(err.contains("找不到要修改的小节"));
    }

    #[test]
    fn split_sections_keeps_the_preamble_and_groups_markdown_blocks() {
        let content = "前言一句。\n## 概述\n概述内容。\n## 方法\n方法内容。";
        let sections = split_sections(content);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].0, "");
        assert!(sections[0].1.starts_with("前言一句。"));
        assert_eq!(sections[1].0, "## 概述");
        assert!(sections[1].1.contains("概述内容。"));
        assert_eq!(sections[2].0, "## 方法");
    }

    #[test]
    fn splice_section_replaces_only_the_target_block() {
        let content = "## A\n旧A\n## B\n旧B";
        let out = splice_section(content, "## B", "## B\n新B").unwrap();
        assert!(out.contains("新B"));
        assert!(out.contains("旧A"));
        assert!(!out.contains("旧B"));
        // 标题不存在时明确报错，不静默改全文。
        assert!(splice_section(content, "## X", "x").is_err());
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
