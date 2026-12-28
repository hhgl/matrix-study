use crate::{
    research::{ResearchAnswer, ResearchSource},
    service::AppState,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, io::Write, path::PathBuf, process::Stdio, sync::Arc, time::Duration};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Binding {
    notebook_id: String,
    sources: HashMap<String, String>,
    /// 独立笔记本（无本地文献）下，用户在来源栏勾选的远端来源 ID。
    #[serde(default)]
    source_ids: Vec<String>,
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

#[derive(Serialize)]
pub(crate) struct NotebookSource {
    id: String,
    title: String,
}

/// NotebookLM 端已生成的 Studio 产出物（只读镜像，供 Studio 面板展示）。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NotebookStudioItem {
    id: String,
    kind: String,
    title: String,
    status: String,
    created_at: Option<String>,
    source_count: usize,
    error_reason: Option<String>,
    artifact_url: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NotebookStudioListing {
    notebook_url: Option<String>,
    items: Vec<NotebookStudioItem>,
}

/// `studio_create` 成功提交后的结果：只关心任务 ID 与初始状态，之后轮询 `get_notebooklm_studio_item`。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NotebookStudioCreation {
    artifact_id: String,
    status: String,
}

/// 下载到应用生成目录后的 NotebookLM 产出物，供 Studio 阅读器在应用内预览。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NotebookStudioDownload {
    artifact_id: String,
    kind: String,
    /// 应用内预览方式：pdf / image / audio / video / markdown / html / mindmap / code / unsupported
    preview: String,
    /// 本地绝对路径，位于 `$APPDATA/generated/notebooklm/**`（assetProtocol 允许范围）。
    path: String,
    /// 文本类预览的内容（二进制类为 null）。
    text: Option<String>,
}

/// 应用数据目录（与 Tauri `app_data_dir()` 一致），用于定位生成文件目录。
fn app_data_root() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.matrixstudy.app")
}

/// NotebookLM 下载根目录：与 Tauri assetProtocol 的 `$APPDATA/generated/**` 范围一致。
fn notebooklm_download_root() -> PathBuf {
    app_data_root().join("generated")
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

fn resolve_tool(name: &str) -> Option<PathBuf> {
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let home = dirs::home_dir()?;
    for candidate in [
        home.join(".local/bin").join(name),
        PathBuf::from("/opt/homebrew/bin").join(name),
        PathBuf::from("/usr/local/bin").join(name),
    ] {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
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
        let binary = resolve_tool("notebooklm-mcp").ok_or(
            "无法启动 NotebookLM 服务：请先安装 notebooklm-mcp-cli（需要 notebooklm-mcp 命令）。"
                .to_string(),
        )?;
        // 产出物下载到应用生成目录，之后通过 assetProtocol 在应用内直接预览。
        let download_root = notebooklm_download_root();
        let _ = std::fs::create_dir_all(&download_root);
        let download_root = download_root.to_string_lossy().into_owned();
        crate::mcp::McpDaemon::spawn_with_env(
            binary,
            &[],
            server_log_file(),
            &[("NOTEBOOKLM_DOWNLOAD_DIR", download_root.as_str())],
        )
        .await
    })
}

/// 新版 notebooklm-mcp 用 `status: "success" | "error"` 表达结果；错误可带 hint。
fn tool_result(payload: Value) -> Result<Value, String> {
    let failed = payload.get("status").and_then(Value::as_str) == Some("error")
        || payload.get("success").and_then(Value::as_bool) == Some(false);
    if failed {
        let message = payload
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("未知错误");
        let hint = payload
            .get("hint")
            .and_then(Value::as_str)
            .filter(|hint| !hint.is_empty());
        let text = match hint {
            Some(hint) => format!("{message}（{hint}）"),
            None => message.to_string(),
        };
        return Err(classify_error(&text));
    }
    Ok(payload)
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
        tool_result(payload)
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

/// 把 NotebookLM 引用映射回本机文献：按来源 ID 精确匹配；
/// 未绑定的独立笔记本用远端来源标题展示。
fn map_citations(
    references: &[Value],
    sources: &HashMap<String, (String, String)>,
    remote_titles: &HashMap<String, String>,
) -> Vec<ResearchSource> {
    let mut results = Vec::new();
    for reference in references {
        let source_id = reference
            .get("source_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if source_id.is_empty() {
            continue;
        }
        let label = reference
            .get("citation_number")
            .and_then(Value::as_u64)
            .map(|number| number.to_string())
            .unwrap_or_else(|| (results.len() + 1).to_string());
        let excerpt = reference
            .get("cited_text")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if let Some((local_id, title)) = sources.get(source_id) {
            results.push(ResearchSource {
                label,
                source_id: local_id.clone(),
                title: title.clone(),
                page: None,
                section: None,
                excerpt: excerpt.to_string(),
            });
        } else if let Some(title) = remote_titles.get(source_id) {
            results.push(ResearchSource {
                label,
                source_id: String::new(),
                title: title.clone(),
                page: None,
                section: None,
                excerpt: excerpt.to_string(),
            });
        } else if sources.is_empty() && remote_titles.is_empty() {
            results.push(ResearchSource {
                label,
                source_id: String::new(),
                title: source_id.to_string(),
                page: None,
                section: None,
                excerpt: excerpt.to_string(),
            });
        }
    }
    results
}

#[tauri::command]
pub(crate) async fn login_notebooklm(fresh: bool) -> Result<(), String> {
    let nlm = resolve_tool("nlm").ok_or_else(|| {
        "无法启动 NotebookLM 登录：请先安装 notebooklm-mcp-cli（需要 nlm 命令）。".to_string()
    })?;
    let profile_exists = dirs::home_dir()
        .map(|home| home.join(".notebooklm-mcp-cli/profiles/default").exists())
        .unwrap_or(false);
    let mut args: Vec<String> = vec!["login".into()];
    if !profile_exists {
        args.push("--storage".into());
        args.push("file".into());
    }
    if fresh {
        args.push("--clear".into());
        args.push("--force".into());
    }
    let mut child = tokio::process::Command::new(&nlm)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("无法启动 NotebookLM 登录：{e}"))?;
    let output = tokio::time::timeout(Duration::from_secs(360), child.wait_with_output())
        .await
        .map_err(|_| "等待 Google 登录超时，请重试。".to_string())?
        .map_err(|e| format!("无法等待 NotebookLM 登录：{e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let log_path = dirs::home_dir()
        .map(|home| home.join(".matrixstudy/notebooklm-login.log"))
        .unwrap_or_else(|| PathBuf::from("/tmp/notebooklm-login.log"));
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
    {
        let _ = writeln!(file, "--- login fresh={fresh} ---\n{stdout}\n{stderr}");
    }
    if !output.status.success() {
        let tail = stderr
            .lines()
            .chain(stdout.lines())
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("");
        return Err(if tail.is_empty() {
            "NotebookLM 登录未完成，请重试。".to_string()
        } else {
            format!("NotebookLM 登录未完成：{tail}")
        });
    }
    // 让常驻服务丢掉旧客户端，读取刚保存的登录。
    daemon_tool("refresh_auth", json!({}), Duration::from_secs(60)).await?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn list_notebooklm_sources(
    notebook_id: String,
) -> Result<Vec<NotebookSource>, String> {
    if !valid_id(&notebook_id) {
        return Err("NotebookLM 笔记本 ID 无效。".into());
    }
    let payload = daemon_tool(
        "notebook_get",
        json!({ "notebook_id": notebook_id }),
        Duration::from_secs(60),
    )
    .await?;
    parse_notebook_sources(payload, "NotebookLM 来源列表格式无法读取。")
}

fn parse_notebook_sources(payload: Value, malformed: &str) -> Result<Vec<NotebookSource>, String> {
    let sources = payload
        .get("sources")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed.to_string())?;
    Ok(sources
        .iter()
        .filter_map(|entry| {
            let id = entry.get("id")?.as_str()?.to_string();
            let title = entry
                .get("title")
                .and_then(Value::as_str)
                .filter(|title| !title.trim().is_empty())
                .unwrap_or(&id)
                .to_string();
            Some(NotebookSource { id, title })
        })
        .collect())
}

#[tauri::command]
pub(crate) async fn list_notebooklm_notebooks() -> Result<Vec<NotebookItem>, String> {
    parse_notebook_items(
        daemon_tool(
            "notebook_list",
            json!({ "max_results": 1000 }),
            Duration::from_secs(60),
        )
        .await?,
        "NotebookLM 笔记本列表格式无法读取。",
    )
}

fn parse_notebook_items(payload: Value, malformed: &str) -> Result<Vec<NotebookItem>, String> {
    let notebooks = payload
        .get("notebooks")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed.to_string())?;
    let items = notebooks
        .iter()
        .filter_map(|entry| {
            let id = entry.get("id")?.as_str()?.to_string();
            let title = entry
                .get("title")
                .and_then(Value::as_str)
                .or_else(|| entry.get("name").and_then(Value::as_str))
                .unwrap_or("未命名笔记本")
                .to_string();
            Some(NotebookItem { id, title })
        })
        .collect();
    Ok(items)
}

/// 拉取某个 NotebookLM 笔记本已生成的 Studio 产出物（只读）。
/// 分页读取 `studio_status`（含详情：来源数、链接），按创建时间倒序合并。
#[tauri::command]
pub(crate) async fn list_notebooklm_studio(notebook_id: String) -> Result<NotebookStudioListing, String> {
    if !valid_id(&notebook_id) {
        return Err("NotebookLM 笔记本 ID 无效。".into());
    }
    let mut items: Vec<NotebookStudioItem> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut notebook_url: Option<String> = None;
    let mut offset = 0u64;
    for _ in 0..50 {
        let payload = daemon_tool(
            "studio_status",
            json!({
                "notebook_id": notebook_id,
                "action": "status",
                "include_details": true,
                "limit": 100,
                "offset": offset,
            }),
            Duration::from_secs(90),
        )
        .await?;
        if notebook_url.is_none() {
            notebook_url = payload
                .get("notebook_url")
                .and_then(Value::as_str)
                .filter(|url| !url.trim().is_empty())
                .map(String::from);
        }
        let mut page = parse_notebook_studio_items(
            &payload,
            "NotebookLM 产出物列表格式无法读取。",
        )?;
        let returned = page.len();
        for item in page.drain(..) {
            if seen.insert(item.id.clone()) {
                items.push(item);
            }
        }
        let has_more = payload
            .get("pagination")
            .and_then(|page| page.get("has_more"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !has_more || returned == 0 {
            break;
        }
        offset += returned as u64;
    }
    sort_studio_items(&mut items);
    Ok(NotebookStudioListing { notebook_url, items })
}

/// 最新生成的排在最前；缺少创建时间的排在最后（稳定排序）。
fn sort_studio_items(items: &mut [NotebookStudioItem]) {
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
}

fn parse_notebook_studio_items(
    payload: &Value,
    malformed: &str,
) -> Result<Vec<NotebookStudioItem>, String> {
    let artifacts = payload
        .get("artifacts")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed.to_string())?;
    Ok(artifacts
        .iter()
        .filter_map(|entry| {
            let id = entry.get("artifact_id")?.as_str()?.trim();
            if id.is_empty() {
                return None;
            }
            let kind = entry
                .get("type")
                .and_then(Value::as_str)
                .filter(|kind| !kind.trim().is_empty())
                .unwrap_or("unknown")
                .to_string();
            let title = entry
                .get("title")
                .and_then(Value::as_str)
                .filter(|title| !title.trim().is_empty())
                .unwrap_or(id)
                .to_string();
            let status = entry
                .get("status")
                .and_then(Value::as_str)
                .filter(|status| !status.trim().is_empty())
                .unwrap_or("unknown")
                .to_string();
            let created_at = entry
                .get("created_at")
                .and_then(Value::as_str)
                .filter(|stamp| !stamp.trim().is_empty())
                .map(String::from);
            let source_count = entry
                .get("source_ids")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let error_reason = entry
                .get("error_reason")
                .and_then(Value::as_str)
                .filter(|reason| !reason.trim().is_empty())
                .map(String::from);
            let artifact_url = entry
                .get("artifact_url")
                .and_then(Value::as_str)
                .filter(|url| !url.trim().is_empty())
                .map(String::from);
            Some(NotebookStudioItem {
                id: id.to_string(),
                kind,
                title,
                status,
                created_at,
                source_count,
                error_reason,
                artifact_url,
            })
        })
        .collect())
}

/// 把「演示文稿」对话框的选项转换为 `studio_create(artifact_type="slide_deck")` 参数。
/// 只保留 NotebookLM 支持的三种格式/长度/语言约束；空描述时交给 NotebookLM 自行发挥。
fn slide_deck_create_args(
    notebook_id: &str,
    source_ids: &[String],
    slide_format: &str,
    slide_length: &str,
    language: &str,
    focus_prompt: &str,
) -> Result<Value, String> {
    if !valid_id(notebook_id) {
        return Err("NotebookLM 笔记本 ID 无效。".into());
    }
    if source_ids.iter().any(|id| !valid_id(id)) {
        return Err("NotebookLM 来源 ID 无效，请刷新笔记本列表后重试。".into());
    }
    if !matches!(slide_format, "detailed_deck" | "presenter_slides") {
        return Err("演示文稿格式无效。".into());
    }
    if !matches!(slide_length, "short" | "default") {
        return Err("演示文稿时长无效。".into());
    }
    let language = language.trim();
    if language.is_empty()
        || language.len() > 16
        || !language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err("演示文稿语言无效。".into());
    }
    let focus_prompt = focus_prompt.trim();
    if focus_prompt.chars().count() > 4000 {
        return Err("演示文稿描述过长（最多 4000 字）。".into());
    }
    let mut args = serde_json::Map::new();
    args.insert("notebook_id".into(), json!(notebook_id));
    args.insert("artifact_type".into(), json!("slide_deck"));
    args.insert("confirm".into(), json!(true));
    args.insert("slide_format".into(), json!(slide_format));
    args.insert("slide_length".into(), json!(slide_length));
    args.insert("language".into(), json!(language));
    if !source_ids.is_empty() {
        args.insert("source_ids".into(), json!(source_ids));
    }
    if !focus_prompt.is_empty() {
        args.insert("focus_prompt".into(), json!(focus_prompt));
    }
    Ok(Value::Object(args))
}

fn parse_slide_deck_creation(payload: &Value) -> Result<NotebookStudioCreation, String> {
    let artifact_id = payload
        .get("artifact_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| "NotebookLM 没有返回演示文稿 ID。".to_string())?;
    let status = payload
        .get("artifact_status")
        .and_then(Value::as_str)
        .filter(|status| !status.trim().is_empty())
        .unwrap_or("in_progress")
        .to_string();
    Ok(NotebookStudioCreation {
        artifact_id: artifact_id.to_string(),
        status,
    })
}

/// 提交一个远程演示文稿生成任务。生成是异步的：返回任务 ID 后由前端轮询
/// `get_notebooklm_studio_item`，完成后自动刷新 Studio 列表。
#[tauri::command]
pub(crate) async fn create_notebooklm_slide_deck(
    notebook_id: String,
    source_ids: Vec<String>,
    slide_format: String,
    slide_length: String,
    language: String,
    focus_prompt: String,
) -> Result<NotebookStudioCreation, String> {
    let args = slide_deck_create_args(
        &notebook_id,
        &source_ids,
        &slide_format,
        &slide_length,
        &language,
        &focus_prompt,
    )?;
    let payload = daemon_tool("studio_create", args, Duration::from_secs(120)).await?;
    parse_slide_deck_creation(&payload)
}

/// 读取单个 Studio 产出物的最新状态（用于轮询刚提交的演示文稿）。
#[tauri::command]
pub(crate) async fn get_notebooklm_studio_item(
    notebook_id: String,
    artifact_id: String,
) -> Result<NotebookStudioItem, String> {
    if !valid_id(&notebook_id) {
        return Err("NotebookLM 笔记本 ID 无效。".into());
    }
    if !valid_id(&artifact_id) {
        return Err("NotebookLM 产出物 ID 无效。".into());
    }
    let payload = daemon_tool(
        "studio_status",
        json!({
            "notebook_id": notebook_id,
            "action": "status",
            "artifact_id": artifact_id,
            "include_details": true,
            "limit": 100,
            "offset": 0,
        }),
        Duration::from_secs(90),
    )
    .await?;
    let items = parse_notebook_studio_items(&payload, "NotebookLM 产出物列表格式无法读取。")?;
    items
        .into_iter()
        .find(|item| item.id == artifact_id)
        .ok_or_else(|| "NotebookLM 还没有返回这个演示文稿的状态。".to_string())
}

/// 各类 NotebookLM 产出物对应的下载参数与本地文件扩展名。
struct DownloadSpec {
    tool_kind: &'static str,
    extension: &'static str,
    output_format: Option<&'static str>,
}

fn download_spec(kind: &str) -> Result<DownloadSpec, String> {
    let spec = match kind {
        "audio" => DownloadSpec { tool_kind: "audio", extension: "m4a", output_format: None },
        "video" => DownloadSpec { tool_kind: "video", extension: "mp4", output_format: None },
        "report" | "interactive_report" => DownloadSpec { tool_kind: "report", extension: "md", output_format: None },
        "mind_map" => DownloadSpec { tool_kind: "mind_map", extension: "json", output_format: None },
        "slide_deck" => DownloadSpec { tool_kind: "slide_deck", extension: "pdf", output_format: None },
        "infographic" => DownloadSpec { tool_kind: "infographic", extension: "png", output_format: None },
        "comic" => DownloadSpec { tool_kind: "comic", extension: "pdf", output_format: None },
        "data_table" => DownloadSpec { tool_kind: "data_table", extension: "csv", output_format: None },
        "data_table_xlsx" => DownloadSpec { tool_kind: "data_table_xlsx", extension: "xlsx", output_format: None },
        "file" => DownloadSpec { tool_kind: "file", extension: "bin", output_format: None },
        "site" => DownloadSpec { tool_kind: "site", extension: "html", output_format: None },
        "quiz" => DownloadSpec { tool_kind: "quiz", extension: "md", output_format: Some("markdown") },
        "flashcards" => DownloadSpec { tool_kind: "flashcards", extension: "md", output_format: Some("markdown") },
        "unknown" | "" => return Err("NotebookLM 产出物类型无法识别，无法下载。".into()),
        other => return Err(format!("暂不支持下载这种 NotebookLM 产出物：{other}")),
    };
    Ok(spec)
}

fn download_relative_path(notebook_id: &str, artifact_id: &str, extension: &str) -> String {
    format!("notebooklm/{notebook_id}/{artifact_id}.{extension}")
}

fn read_text_preview(path: &std::path::Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("读取 NotebookLM 产出物文本失败：{e}"))
}

/// 决定下载后的应用内预览方式与文本内容。
fn download_preview(kind: &str, path: &std::path::Path) -> Result<(String, Option<String>), String> {
    let preview = match kind {
        "audio" => "audio",
        "video" => "video",
        "infographic" => "image",
        "slide_deck" | "comic" => "pdf",
        "report" | "interactive_report" | "quiz" | "flashcards" => "markdown",
        "mind_map" => "mindmap",
        "site" => "html",
        "data_table" => "code",
        "data_table_xlsx" => "unsupported",
        "file" => {
            let mut head = [0u8; 16];
            let read = std::fs::File::open(path)
                .and_then(|mut file| std::io::Read::read(&mut file, &mut head))
                .unwrap_or(0);
            let head = &head[..read];
            if head.starts_with(b"%PDF") {
                "pdf"
            } else if head.starts_with(&[0x89, b'P', b'N', b'G'])
                || head.starts_with(&[0xFF, 0xD8])
                || head.starts_with(b"GIF8")
                || (head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP")
            {
                "image"
            } else if std::fs::read_to_string(path).is_ok() {
                "code"
            } else {
                "unsupported"
            }
        }
        _ => "unsupported",
    };
    let text = if matches!(preview, "markdown" | "mindmap" | "html" | "code") {
        Some(read_text_preview(path)?)
    } else {
        None
    };
    Ok((preview.to_string(), text))
}

/// 下载（或复用已下载的）NotebookLM 产出物到应用生成目录，返回应用内预览信息。
#[tauri::command]
pub(crate) async fn download_notebooklm_studio_item(
    notebook_id: String,
    artifact_id: String,
    kind: String,
) -> Result<NotebookStudioDownload, String> {
    if !valid_id(&notebook_id) {
        return Err("NotebookLM 笔记本 ID 无效。".into());
    }
    if !valid_id(&artifact_id) {
        return Err("NotebookLM 产出物 ID 无效。".into());
    }
    let spec = download_spec(&kind)?;
    let root = notebooklm_download_root();
    std::fs::create_dir_all(&root).map_err(|e| format!("无法创建 NotebookLM 下载目录：{e}"))?;
    let root = std::fs::canonicalize(&root).map_err(|e| format!("无法定位 NotebookLM 下载目录：{e}"))?;

    let mut cached = root.join(download_relative_path(&notebook_id, &artifact_id, spec.extension));
    if !cached.is_file() && spec.extension == "bin" {
        // `file` 类型的 PDF 导出会被下载工具自动改成 .pdf 后缀。
        cached = root.join(download_relative_path(&notebook_id, &artifact_id, "pdf"));
    }

    let path = if cached.is_file() {
        cached
    } else {
        let output_path = download_relative_path(&notebook_id, &artifact_id, spec.extension);
        let mut args = serde_json::Map::new();
        args.insert("notebook_id".into(), json!(notebook_id));
        args.insert("artifact_id".into(), json!(artifact_id));
        args.insert("artifact_type".into(), json!(spec.tool_kind));
        args.insert("output_path".into(), json!(output_path));
        if let Some(format) = spec.output_format {
            args.insert("output_format".into(), json!(format));
        }
        args.insert("wait".into(), json!(false));
        let payload = daemon_tool("download_artifact", Value::Object(args), Duration::from_secs(300)).await?;
        let saved = payload
            .get("path")
            .and_then(Value::as_str)
            .ok_or("NotebookLM 没有返回下载文件的路径。")?;
        let saved = std::fs::canonicalize(saved)
            .map_err(|e| format!("读取下载的 NotebookLM 产出物失败：{e}"))?;
        if !saved.starts_with(&root) {
            return Err("NotebookLM 下载文件不在应用生成目录内，已拒绝读取。".into());
        }
        saved
    };

    let (preview, text) = download_preview(&kind, &path)?;
    Ok(NotebookStudioDownload {
        artifact_id,
        kind,
        preview,
        path: path.to_string_lossy().into_owned(),
        text,
    })
}

fn decode_ask(
    payload: Value,
    sources: &HashMap<String, (String, String)>,
    remote_titles: &HashMap<String, String>,
) -> Result<ResearchAnswer, String> {
    let answer = payload
        .get("answer")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| {
            classify_error(
                payload
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("NotebookLM 未返回回答。"),
            )
        })?
        .to_string();
    let citations = payload
        .get("references")
        .and_then(Value::as_array)
        .map(|items| map_citations(items, sources, remote_titles))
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

async fn notebook_source_titles(notebook_id: &str) -> HashMap<String, String> {
    let mut titles = HashMap::new();
    let Ok(payload) = daemon_tool(
        "notebook_get",
        json!({ "notebook_id": notebook_id }),
        Duration::from_secs(60),
    )
    .await
    else {
        return titles;
    };
    if let Some(items) = payload.get("sources").and_then(Value::as_array) {
        for item in items {
            if let (Some(id), Some(title)) = (
                item.get("id").and_then(Value::as_str),
                item.get("title").and_then(Value::as_str),
            ) {
                titles.insert(id.to_string(), title.to_string());
            }
        }
    }
    titles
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
    if standalone && binding.source_ids.iter().any(|id| !valid_id(id)) {
        return Err("NotebookLM 来源 ID 无效，请刷新笔记本列表后重试。".into());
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
    let remote_titles = notebook_source_titles(&binding.notebook_id).await;
    let mut args = serde_json::Map::new();
    args.insert("notebook_id".into(), json!(binding.notebook_id));
    args.insert("query".into(), json!(prompt));
    args.insert("timeout".into(), json!(180.0));
    // 本地专题：只能查询已映射的本地文献；独立笔记本：查询来源栏勾选的远端来源
    // （不勾选则交给 NotebookLM 查询全部来源）。
    let query_sources: Vec<String> = if sources.is_empty() {
        binding.source_ids.clone()
    } else {
        sources.keys().cloned().collect()
    };
    if !query_sources.is_empty() {
        args.insert("source_ids".into(), json!(query_sources));
    }
    let payload = daemon_tool(
        "notebook_query",
        Value::Object(args),
        Duration::from_secs(240),
    )
    .await?;
    let answer = decode_ask(payload, &sources, &remote_titles)?;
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
        let missing = classify_error("No authentication found. Run 'nlm login' to authenticate");
        assert!(missing.contains("重新登录"), "{missing}");
    }

    #[test]
    fn error_status_payloads_are_classified() {
        let err = tool_result(json!({
            "status": "error",
            "error": "No authentication found",
            "hint": "Run 'nlm login'"
        }))
        .unwrap_err();
        assert!(err.contains("重新登录"), "{err}");
        let ok = tool_result(json!({ "status": "success", "notebooks": [] })).unwrap();
        assert_eq!(ok["status"], "success");
    }

    #[test]
    fn citations_match_remote_source_ids_to_local_courses() {
        let sources = HashMap::from([(
            "remote-a".to_string(),
            ("local-a".to_string(), "Massive MIMO Networks".to_string()),
        )]);
        let titles = HashMap::from([(
            "remote-a".to_string(),
            "massive mimo networks (book)".to_string(),
        )]);
        let references = vec![
            json!({"source_id": "remote-a", "citation_number": 1, "cited_text": "Quote"}),
            json!({"source_id": "remote-b", "citation_number": 2, "cited_text": "无关"}),
        ];
        let mapped = map_citations(&references, &sources, &titles);
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].source_id, "local-a");
        assert_eq!(mapped[0].title, "Massive MIMO Networks");
        assert_eq!(mapped[0].excerpt, "Quote");
        assert_eq!(mapped[0].label, "1");
    }

    #[test]
    fn standalone_citations_keep_remote_titles() {
        let sources = HashMap::new();
        let titles = HashMap::from([("remote-a".to_string(), "论文 A".to_string())]);
        let references =
            vec![json!({"source_id": "remote-a", "citation_number": 1, "cited_text": "Quote"})];
        let mapped = map_citations(&references, &sources, &titles);
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].source_id, "");
        assert_eq!(mapped[0].title, "论文 A");
    }

    #[test]
    fn ask_payload_requires_answer_and_maps_references() {
        let sources = HashMap::from([(
            "remote-a".to_string(),
            ("local-a".to_string(), "论文".to_string()),
        )]);
        let titles = HashMap::from([("remote-a".to_string(), "论文".to_string())]);
        let payload = json!({
            "status": "success",
            "answer": "Answer [1]",
            "question": "Q",
            "conversation_id": "conv-1",
            "sources_used": ["remote-a"],
            "citations": {"1": "remote-a"},
            "references": [
                {"source_id": "remote-a", "citation_number": 1, "cited_text": "Quote"}
            ]
        });
        let answer = decode_ask(payload, &sources, &titles).unwrap();
        assert_eq!(answer.text, "Answer [1]");
        assert_eq!(answer.citations.len(), 1);
        assert_eq!(answer.citations[0].page, None);
        assert_eq!(answer.provider.as_deref(), Some("notebooklm"));

        let empty = json!({"status": "success", "answer": "  "});
        assert!(decode_ask(empty, &sources, &titles).is_err());
    }

    #[test]
    fn notebook_items_read_from_remote_list_payload() {
        let payload = json!({
            "status": "success",
            "notebooks": [
                {"id": "backup-notebook", "title": "备用账号笔记本", "source_count": 1,
                 "url": "https://notebook.google.com/notebook/backup-notebook"}
            ],
            "count": 1
        });
        let items = parse_notebook_items(payload, "bad").unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "backup-notebook");
        assert_eq!(items[0].title, "备用账号笔记本");

        assert!(parse_notebook_items(json!({"status": "success"}), "bad").is_err());
    }

    #[test]
    fn notebook_sources_read_from_remote_get_payload() {
        let payload = json!({
            "status": "success",
            "sources": [
                {"id": "src-a", "title": "论文 A"},
                {"id": "src-b", "title": ""},
                {"title": "无 ID"}
            ]
        });
        let items = parse_notebook_sources(payload, "bad").unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "src-a");
        assert_eq!(items[0].title, "论文 A");
        assert_eq!(items[1].title, "src-b");

        assert!(parse_notebook_sources(json!({"status": "success"}), "bad").is_err());
    }

    #[test]
    fn studio_items_are_parsed_with_sources_links_and_errors() {
        let payload = json!({
            "status": "success",
            "artifacts": [
                {
                    "artifact_id": "deck-1",
                    "type": "slide_deck",
                    "title": "t-SNE 数学原理可视化解析",
                    "status": "completed",
                    "created_at": "2026-12-27T07:06:26Z",
                    "source_ids": ["s1", "s2", "s3"],
                    "artifact_url": "https://notebook.google.com/notebook/nb/artifact/deck-1"
                },
                {
                    "artifact_id": "mm-1",
                    "type": "mind_map",
                    "title": "思维导图",
                    "status": "completed",
                    "created_at": null
                },
                {
                    "artifact_id": "rep-1",
                    "type": "report",
                    "title": "",
                    "status": "failed",
                    "created_at": "2026-12-20T00:00:00Z",
                    "error_reason": "quota exceeded"
                },
                {"type": "report", "title": "无 ID 条目"}
            ]
        });
        assert_eq!(payload["status"], "success");
        let items = parse_notebook_studio_items(&payload, "bad").unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].id, "deck-1");
        assert_eq!(items[0].kind, "slide_deck");
        assert_eq!(items[0].source_count, 3);
        assert_eq!(items[0].artifact_url.as_deref(), Some("https://notebook.google.com/notebook/nb/artifact/deck-1"));
        assert_eq!(items[1].source_count, 0);
        assert!(items[1].artifact_url.is_none());
        assert_eq!(items[1].title, "思维导图");
        assert_eq!(items[2].title, "rep-1");
        assert_eq!(items[2].status, "failed");
        assert_eq!(items[2].error_reason.as_deref(), Some("quota exceeded"));

        assert!(parse_notebook_studio_items(&json!({"status": "success"}), "bad").is_err());
    }

    #[test]
    fn studio_items_sort_newest_first_and_keep_missing_dates_last() {
        let payload = json!({
            "status": "success",
            "artifacts": [
                {"artifact_id": "old", "type": "report", "title": "旧", "status": "completed", "created_at": "2026-11-01T00:00:00Z"},
                {"artifact_id": "none", "type": "mind_map", "title": "无时间", "status": "completed"},
                {"artifact_id": "new", "type": "slide_deck", "title": "新", "status": "completed", "created_at": "2026-12-27T07:06:26Z"}
            ]
        });
        let mut items = parse_notebook_studio_items(&payload, "bad").unwrap();
        sort_studio_items(&mut items);
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["new", "old", "none"]);
    }

    #[test]
    fn slide_deck_create_args_map_options_and_omit_empty_fields() {
        let args = slide_deck_create_args(
            "8945ee75-e023-49db-95ac-ef2bb3f121e4",
            &["source-a".to_string(), "source-b".to_string()],
            "presenter_slides",
            "short",
            "zh-CN",
            "  面向新手  ",
        )
        .unwrap();
        assert_eq!(args["notebook_id"], "8945ee75-e023-49db-95ac-ef2bb3f121e4");
        assert_eq!(args["artifact_type"], "slide_deck");
        assert_eq!(args["confirm"], true);
        assert_eq!(args["slide_format"], "presenter_slides");
        assert_eq!(args["slide_length"], "short");
        assert_eq!(args["language"], "zh-CN");
        assert_eq!(args["source_ids"], json!(["source-a", "source-b"]));
        assert_eq!(args["focus_prompt"], "面向新手");

        let minimal = slide_deck_create_args(
            "nb-123456",
            &[],
            "detailed_deck",
            "default",
            "en",
            "   ",
        )
        .unwrap();
        assert!(minimal.get("source_ids").is_none());
        assert!(minimal.get("focus_prompt").is_none());
        assert_eq!(minimal["slide_format"], "detailed_deck");
        assert_eq!(minimal["language"], "en");
    }

    #[test]
    fn slide_deck_create_args_reject_invalid_inputs() {
        let valid = |source_ids: &[String], format: &str, length: &str, lang: &str, prompt: &str| {
            slide_deck_create_args("nb-123456", source_ids, format, length, lang, prompt)
        };
        assert!(valid(&[], "detailed_deck", "default", "zh-CN", "").is_ok());
        assert!(valid(&[], "detailed_deck", "default", "zh", "").is_ok());
        assert!(valid(&[], "html", "default", "zh-CN", "").is_err());
        assert!(valid(&[], "detailed_deck", "medium", "zh-CN", "").is_err());
        assert!(valid(&[], "detailed_deck", "default", "", "").is_err());
        assert!(valid(&[], "detailed_deck", "default", "zh CN", "").is_err());
        assert!(valid(&["bad id".to_string()], "detailed_deck", "default", "zh-CN", "").is_err());
        assert!(valid(&[], "detailed_deck", "default", "zh-CN", &"长".repeat(4001)).is_err());
        assert!(slide_deck_create_args("bad", &[], "detailed_deck", "default", "zh-CN", "").is_err());
    }

    #[test]
    fn slide_deck_creation_reads_artifact_id_and_status() {
        let created = parse_slide_deck_creation(&json!({
            "status": "success",
            "artifact_id": " deck-1 ",
            "artifact_status": "in_progress"
        }))
        .unwrap();
        assert_eq!(created.artifact_id, "deck-1");
        assert_eq!(created.status, "in_progress");

        let defaulted = parse_slide_deck_creation(&json!({
            "status": "success",
            "artifact_id": "deck-2"
        }))
        .unwrap();
        assert_eq!(defaulted.status, "in_progress");

        assert!(parse_slide_deck_creation(&json!({"status": "success"})).is_err());
    }

    #[test]
    fn binding_accepts_selected_remote_source_ids() {
        let binding: Binding = serde_json::from_value(json!({
            "notebookId": "8945ee75-e023-49db-95ac-ef2bb3f121e4",
            "sources": {},
            "sourceIds": ["src-a", "src-b"]
        }))
        .unwrap();
        assert_eq!(binding.source_ids, vec!["src-a", "src-b"]);

        let legacy: Binding = serde_json::from_value(json!({
            "notebookId": "8945ee75-e023-49db-95ac-ef2bb3f121e4",
            "sources": {}
        }))
        .unwrap();
        assert!(legacy.source_ids.is_empty());
    }

    #[test]
    fn download_spec_maps_each_notebooklm_kind() {
        let deck = download_spec("slide_deck").unwrap();
        assert_eq!(deck.tool_kind, "slide_deck");
        assert_eq!(deck.extension, "pdf");
        assert!(deck.output_format.is_none());
        assert_eq!(
            download_relative_path("nb-123456", "deck-1234", deck.extension),
            "notebooklm/nb-123456/deck-1234.pdf"
        );

        let report = download_spec("interactive_report").unwrap();
        assert_eq!(report.tool_kind, "report");
        assert_eq!(report.extension, "md");

        let quiz = download_spec("quiz").unwrap();
        assert_eq!(quiz.output_format, Some("markdown"));
        assert_eq!(quiz.extension, "md");

        assert!(download_spec("unknown").is_err());
        assert!(download_spec("transcript").is_err());
    }

    #[test]
    fn download_preview_reads_text_and_sniffs_generic_files() {
        let dir = std::env::temp_dir().join(format!("matrixstudy-download-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let report = dir.join("report.md");
        std::fs::write(&report, "# 报告\n内容").unwrap();
        let (preview, text) = download_preview("interactive_report", &report).unwrap();
        assert_eq!(preview, "markdown");
        assert_eq!(text.as_deref(), Some("# 报告\n内容"));

        let mind_map = dir.join("map.json");
        std::fs::write(&mind_map, r#"{"name":"根"}"#).unwrap();
        let (preview, text) = download_preview("mind_map", &mind_map).unwrap();
        assert_eq!(preview, "mindmap");
        assert_eq!(text.as_deref(), Some(r#"{"name":"根"}"#));

        let deck = dir.join("deck.pdf");
        std::fs::write(&deck, b"%PDF-1.7 ...").unwrap();
        let (preview, text) = download_preview("slide_deck", &deck).unwrap();
        assert_eq!(preview, "pdf");
        assert!(text.is_none());

        let generic_pdf = dir.join("export.bin");
        std::fs::write(&generic_pdf, b"%PDF-1.4 ...").unwrap();
        assert_eq!(download_preview("file", &generic_pdf).unwrap().0, "pdf");

        let png = dir.join("chart.bin");
        std::fs::write(&png, [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0]).unwrap();
        assert_eq!(download_preview("file", &png).unwrap().0, "image");

        let text_file = dir.join("notes.bin");
        std::fs::write(&text_file, "纯文本").unwrap();
        assert_eq!(download_preview("file", &text_file).unwrap().0, "code");

        let binary = dir.join("archive.bin");
        std::fs::write(&binary, [0, 159, 146, 150]).unwrap();
        assert_eq!(download_preview("file", &binary).unwrap().0, "unsupported");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
