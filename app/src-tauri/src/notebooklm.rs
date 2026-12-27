use crate::{
    research::{ResearchAnswer, ResearchSource},
    service::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf, process::Stdio, sync::Arc, time::Duration};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Binding {
    notebook_id: String,
    sources: HashMap<String, String>,
}

fn valid_id(id: &str) -> bool {
    id.len() >= 8
        && id.len() <= 100
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[derive(Deserialize, Serialize)]
pub(crate) struct NotebookItem {
    id: String,
    title: String,
}

/// 把确认后的记忆拼到问题前（设计稿 §5.3「用户偏好上下文」区）。
/// 不附加任何 memory 工具提示、[mem-…] 内部标记或 scope 元数据。
pub(crate) fn compose_prompt(question: &str, preface: &str) -> String {
    if preface.is_empty() {
        question.to_string()
    } else {
        format!("{preface}\n\n问题：{question}")
    }
}

// ---------- NotebookLM 专用常驻服务（走 crate::mcp::McpDaemon）----------

fn resolve_npx() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join("npx");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let home = dirs::home_dir()?;
    for candidate in [
        home.join(".local/bin/npx"),
        PathBuf::from("/opt/homebrew/bin/npx"),
        PathBuf::from("/usr/local/bin/npx"),
    ] {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// 清理上次异常退出留下的浏览器 profile 锁；锁文件指向已死的进程才删除。
fn cleanup_stale_locks(profile: &PathBuf) {
    for name in ["SingletonLock", "SingletonSocket", "SingletonCookie"] {
        let path = profile.join(name);
        if name == "SingletonLock" {
            if let Ok(target) = std::fs::read_link(&path) {
                let text = target.to_string_lossy();
                if let Some(pid_part) = text.split('-').next() {
                    if let Ok(pid) = pid_part.parse::<i32>() {
                        if std::process::Command::new("kill")
                            .args(["-0", &pid.to_string()])
                            .output()
                            .map(|out| out.status.success())
                            .unwrap_or(false)
                        {
                            continue; // 进程仍活着，别动锁
                        }
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&path);
    }
}

fn server_log_file() -> Stdio {
    let path = dirs::home_dir().map_or_else(
        || PathBuf::from("/tmp"),
        |home| home.join(".matrixstudy/notebooklm-server.log"),
    );
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map(Stdio::from)
        .unwrap_or(Stdio::null())
}

fn spawn_daemon() -> std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<Arc<crate::mcp::McpDaemon>, String>> + Send>,
> {
    Box::pin(async move {
        let npx = resolve_npx().ok_or(
            "无法启动 NotebookLM 服务：请先安装 Node.js（需要 npx 命令）。".to_string(),
        )?;
        let profile = dirs::home_dir()
            .map(|home| home.join("Library/Application Support/notebooklm-mcp/chrome_profile"))
            .ok_or("无法定位 NotebookLM 配置目录。")?;
        cleanup_stale_locks(&profile);
        crate::mcp::McpDaemon::spawn(npx, &["-y", "notebooklm-mcp@latest"], server_log_file()).await
    })
}

async fn daemon_tool(name: &str, args: Value, timeout: Duration) -> Result<Value, String> {
    let name = Arc::new(name.to_string());
    let args = Arc::new(args);
    crate::mcp::daemon_call(spawn_daemon, move |daemon| {
        let name = Arc::clone(&name);
        let args = Arc::clone(&args);
        async move {
        let result = daemon.call_tool(&name, Arc::unwrap_or_clone(args), timeout).await?;
        let payload: Value = serde_json::from_str(&result.text)
            .map_err(|_| "NotebookLM 返回内容无法解析。".to_string())?;
        if payload.get("success").and_then(Value::as_bool) == Some(false) {
            let message = payload
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("未知错误");
            return Err(classify_error(message));
        }
        Ok(payload)
        }
    })
    .await
}

/// 把服务器报错归类为可操作的中文提示。
fn classify_error(message: &str) -> String {
    let text = message.to_ascii_lowercase();
    if text.contains("authenticat")
        || text.contains("login")
        || text.contains("sign in")
        || text.contains("cookie")
        || text.contains("account chooser")
    {
        return "NotebookLM 登录会话已失效，请点击「登录 NotebookLM」重新登录。".into();
    }
    if text.contains("timed out") || text.contains("timeout") {
        return "NotebookLM 请求超时，请稍后重试。".into();
    }
    message.to_string()
}

/// 把 NotebookLM 引用映射回本机文献：按标题做宽松匹配。
fn map_citations(
    citations: &[Value],
    sources: &HashMap<String, (String, String)>,
) -> Vec<ResearchSource> {
    let mut results = Vec::new();
    for citation in citations {
        let label = citation
            .get("number")
            .and_then(Value::as_u64)
            .map(|number| number.to_string())
            .unwrap_or_else(|| (results.len() + 1).to_string());
        let source_name = citation
            .get("sourceName")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let excerpt = citation
            .get("sourceText")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let normalized = normalize_title(source_name);
        let matched = sources.values().find(|(_, title)| {
            let course = normalize_title(title);
            !course.is_empty()
                && !normalized.is_empty()
                && (course.contains(&normalized) || normalized.contains(&course))
        });
        if let Some((local_id, title)) = matched {
            results.push(ResearchSource {
                label,
                source_id: local_id.clone(),
                title: title.clone(),
                page: None,
                section: None,
                excerpt: excerpt.to_string(),
            });
        } else if sources.is_empty() {
            // Standalone binding: keep the notebook's own source title.
            results.push(ResearchSource {
                label,
                source_id: String::new(),
                title: source_name.to_string(),
                page: None,
                section: None,
                excerpt: excerpt.to_string(),
            });
        }
    }
    results
}

fn normalize_title(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[derive(Deserialize)]
struct ToolPayload {
    #[serde(default)]
    data: Value,
}

#[tauri::command]
pub(crate) async fn login_notebooklm(fresh: bool, reuse_chrome: bool) -> Result<(), String> {
    let _ = (fresh, reuse_chrome); // 旧 CLI 参数保留兼容；新路径始终打开浏览器引导登录
    daemon_tool("setup_auth", json!({}), Duration::from_secs(360)).await?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn list_notebooklm_notebooks() -> Result<Vec<NotebookItem>, String> {
    parse_notebook_items(
        daemon_tool("list_notebooks", json!({}), Duration::from_secs(30)).await?,
        "NotebookLM 笔记本列表格式无法读取。",
    )
}

/// Scrape the FULL remote notebook list from notebook.google.com.
/// Slow (~1 min: opens the library page and scrolls until stable) — only
/// wired to the explicit "刷新列表" action, not to tab opens.
#[tauri::command]
pub(crate) async fn discover_notebooklm_notebooks() -> Result<Vec<NotebookItem>, String> {
    parse_notebook_items(
        daemon_tool("discover_notebooks", json!({}), Duration::from_secs(180)).await?,
        "NotebookLM 远端笔记本抓取结果无法读取。",
    )
}

fn parse_notebook_items(payload: Value, malformed: &str) -> Result<Vec<NotebookItem>, String> {
    let parsed: ToolPayload =
        serde_json::from_value(payload).map_err(|_| malformed.to_string())?;
    let notebooks = parsed
        .data
        .get("notebooks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let items = notebooks
        .into_iter()
        .filter_map(|entry| {
            let id = entry.get("id")?.as_str()?.to_string();
            let title = entry
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| entry.get("title").and_then(Value::as_str))
                .unwrap_or("未命名笔记本")
                .to_string();
            Some(NotebookItem { id, title })
        })
        .collect();
    Ok(items)
}

fn decode_ask(
    payload: Value,
    sources: &HashMap<String, (String, String)>,
) -> Result<ResearchAnswer, String> {
    let data = payload
        .get("data")
        .ok_or_else(|| classify_error(payload.get("error").and_then(Value::as_str).unwrap_or("NotebookLM 没有返回数据。")))?;
    let answer = data
        .get("answer")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or("NotebookLM 未返回回答。")?
        .to_string();
    let citations = data
        .get("sources")
        .and_then(Value::as_array)
        .map(|items| map_citations(items, sources))
        .unwrap_or_default();
    Ok(ResearchAnswer {
        text: answer,
        citations,
        evidence: Vec::new(),
        context: None,
        unavailable: Vec::new(),
        coverage: Vec::new(),
        provider: Some("notebooklm".into()),
    })
}

pub(crate) async fn ask(
    state: &AppState,
    binding: Binding,
    question: &str,
    selected: &[String],
    memory_preface: &str,
) -> Result<ResearchAnswer, String> {
    // Standalone notebook binding (topic library → NotebookLM tab): no local
    // documents, so there is nothing to map — the notebook's own sources
    // answer the question and citations keep NotebookLM's source titles.
    let standalone = selected.is_empty() && binding.sources.is_empty();
    if !valid_id(&binding.notebook_id)
        || (selected.is_empty() && !standalone)
        || question.trim().is_empty()
        || question.chars().count() > 4000
    {
        return Err("请填写完整 NotebookLM 笔记本 ID、问题，并至少选择 1 篇文献。".into());
    }
    let mut sources = HashMap::new();
    for id in selected {
        let remote = binding
            .sources
            .get(id)
            .filter(|id| valid_id(id))
            .ok_or("请为每篇已选文献填写完整的 NotebookLM 来源 ID。")?;
        let course = state.course_by_id(id)?;
        if sources
            .insert(remote.clone(), (id.clone(), course.title))
            .is_some()
        {
            return Err("多篇已选文献不能绑定同一个 NotebookLM 来源 ID。".into());
        }
    }
    let prompt = compose_prompt(question, memory_preface);
    let notebook_url = format!(
        "https://notebook.google.com/notebook/{}",
        binding.notebook_id
    );
    let payload = daemon_tool(
        "ask_question",
        json!({
            "question": prompt.as_str(),
            "notebook_url": notebook_url.as_str(),
            "source_format": "json"
        }),
        Duration::from_secs(180),
    )
    .await?;
    let answer = decode_ask(payload, &sources)?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_defaults_to_question_without_memory() {
        assert_eq!(compose_prompt("问题", ""), "问题");
    }

    #[test]
    fn prompt_puts_confirmed_memory_before_the_question() {
        let prompt = compose_prompt("问题", "用户偏好上下文：\n- 偏好：先给结论");
        assert!(prompt.starts_with("用户偏好上下文"));
        assert!(prompt.ends_with("问题：问题"));
        assert!(prompt.contains("问题："), "{prompt}");
        assert!(!prompt.contains("mem-"), "{prompt}");
    }

    #[test]
    fn auth_failures_are_classified_for_relogin() {
        let message = classify_error("Failed to authenticate session after setup_auth");
        assert!(message.contains("重新登录"), "{message}");
        let other = classify_error("Notebook not found in library: x");
        assert_eq!(other, "Notebook not found in library: x");
    }

    #[test]
    fn citations_match_selected_courses_by_title() {
        let sources = HashMap::from([(
            "remote-a".to_string(),
            ("local-a".to_string(), "Massive MIMO Networks".to_string()),
        )]);
        let citations = vec![
            json!({"marker":"[1]","number":1,"sourceName":"massive mimo networks (book)","sourceText":"Quote"}),
            json!({"marker":"[2]","number":2,"sourceName":"另一份资料","sourceText":"无关"}),
        ];
        let mapped = map_citations(&citations, &sources);
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].source_id, "local-a");
        assert_eq!(mapped[0].title, "Massive MIMO Networks");
        assert_eq!(mapped[0].excerpt, "Quote");
        assert_eq!(mapped[0].label, "1");
    }

    #[test]
    fn ask_payload_requires_answer_and_maps_sources() {
        let sources = HashMap::from([(
            "remote-a".to_string(),
            ("local-a".to_string(), "论文".to_string()),
        )]);
        let payload = json!({
            "success": true,
            "data": {
                "answer": "Answer [1]",
                "sources": [
                    {"marker":"[1]","number":1,"sourceName":"论文","sourceText":"Quote"}
                ]
            }
        });
        let answer = decode_ask(payload, &sources).unwrap();
        assert_eq!(answer.text, "Answer [1]");
        assert_eq!(answer.citations.len(), 1);
        assert_eq!(answer.citations[0].page, None);
        assert_eq!(answer.provider.as_deref(), Some("notebooklm"));

        let empty = json!({"success": true, "data": {"answer": "  "}});
        assert!(decode_ask(empty, &sources).is_err());
    }

    #[test]
    fn notebook_items_read_from_library_payload() {
        let payload = json!({
            "success": true,
            "data": {"notebooks": [
                {"id": "backup-notebook", "name": "备用账号笔记本", "url": "https://x"}
            ]}
        });
        let parsed: ToolPayload = serde_json::from_value(payload).unwrap();
        let notebooks = parsed.data.get("notebooks").and_then(Value::as_array).unwrap();
        let item = NotebookItem {
            id: notebooks[0].get("id").unwrap().as_str().unwrap().to_string(),
            title: notebooks[0].get("name").unwrap().as_str().unwrap().to_string(),
        };
        assert_eq!(item.id, "backup-notebook");
        assert_eq!(item.title, "备用账号笔记本");
    }
}
