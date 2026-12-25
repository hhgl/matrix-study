use crate::{
    research::{ResearchAnswer, ResearchSource},
    service::AppState,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tokio::io::AsyncWriteExt;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Binding {
    notebook_id: String,
    sources: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Reply {
    answer: String,
    #[serde(default)]
    references: Vec<Reference>,
}

#[derive(Deserialize)]
struct Reference {
    source_id: String,
    citation_number: Option<u32>,
    cited_text: Option<String>,
}

fn valid_id(id: &str) -> bool {
    id.len() >= 8
        && id.len() <= 100
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn decode(
    raw: &[u8],
    sources: &HashMap<String, (String, String)>,
) -> Result<ResearchAnswer, String> {
    let reply: Reply =
        serde_json::from_slice(raw).map_err(|_| "NotebookLM 没有返回可读取的回答。".to_string())?;
    if reply.answer.trim().is_empty() {
        return Err("NotebookLM 未返回回答。".into());
    }
    let citations = reply
        .references
        .into_iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let (source_id, title) = sources.get(&item.source_id)?;
            Some(ResearchSource {
                label: item.citation_number.map_or_else(
                    || format!("来源 {}", index + 1),
                    |number| number.to_string(),
                ),
                source_id: source_id.clone(),
                title: title.clone(),
                page: None,
                section: None,
                excerpt: item.cited_text.unwrap_or_default(),
            })
        })
        .collect();
    Ok(ResearchAnswer {
        text: reply.answer,
        citations,
        evidence: Vec::new(),
        context: None,
        unavailable: Vec::new(),
        coverage: Vec::new(),
        provider: Some("notebooklm".into()),
    })
}

fn cli() -> tokio::process::Command {
    let executable = dirs::home_dir()
        .map(|home| home.join(".local/bin/notebooklm"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| "notebooklm".into());
    tokio::process::Command::new(executable)
}

#[derive(Deserialize, Serialize)]
pub(crate) struct NotebookItem {
    id: String,
    title: String,
}

#[derive(Deserialize)]
struct NotebookList {
    notebooks: Vec<NotebookItem>,
}

#[tauri::command]
pub(crate) async fn login_notebooklm(fresh: bool, reuse_chrome: bool) -> Result<(), String> {
    static LOGIN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = LOGIN
        .try_lock()
        .map_err(|_| "NotebookLM 登录窗口已打开。")?;
    let mut command = cli();
    command.arg("login");
    if reuse_chrome {
        command.args(["--browser-cookies", "chrome"]);
    } else {
        command.args(["--browser", "chrome", "--browser-timeout", "300"]);
        if fresh {
            command.arg("--fresh");
        }
    }
    command
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let output = tokio::time::timeout(std::time::Duration::from_secs(320), command.output())
        .await
        .map_err(|_| "NotebookLM 登录超时，请重新打开登录窗口。")?
        .map_err(|_| "无法启动 NotebookLM CLI，请检查安装。")?;
    if !output.status.success() {
        let response = format!(
            "{} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .to_ascii_lowercase();
        if reuse_chrome {
            if response.contains("rookie-cookies") && response.contains("install") {
                return Err("当前 NotebookLM CLI 缺少浏览器会话导入组件。".into());
            }
            if response.contains("multiple accounts") || response.contains("multiple google") {
                return Err(
                    "Chrome 中检测到多个 Google 账号。请使用「登录 NotebookLM」选择账号。".into(),
                );
            }
            return Err("未能使用 Chrome 的 NotebookLM 会话。请确认已在 Chrome 登录，并在 macOS 提示时允许钥匙串访问。".into());
        }
        if response.contains("browser window was closed") {
            return Err(
                "Chrome 在登录完成前关闭了。可以重试，或重新建立 NotebookLM 登录会话。".into(),
            );
        }
        return Err(
            "NotebookLM 登录未完成。请确认 Chrome 可用，并在浏览器中完成 Google 登录后重试。"
                .into(),
        );
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn list_notebooklm_notebooks() -> Result<Vec<NotebookItem>, String> {
    let mut command = cli();
    command
        .args(["list", "--json"])
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null());
    let output = tokio::time::timeout(std::time::Duration::from_secs(30), command.output())
        .await
        .map_err(|_| "读取 NotebookLM 笔记本列表超时。".to_string())?
        .map_err(|_| "无法启动 NotebookLM CLI，请检查安装。".to_string())?;
    let list = decode_notebook_list(output.status.success(), &output.stdout, &output.stderr)?;
    Ok(list.notebooks)
}

fn decode_notebook_list(
    success: bool,
    stdout: &[u8],
    stderr: &[u8],
) -> Result<NotebookList, String> {
    if success {
        if let Ok(list) = serde_json::from_slice(stdout) {
            return Ok(list);
        }
    }
    let response = format!(
        "{} {}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    )
    .to_ascii_lowercase();
    if response.contains("nodename nor servname") || response.contains("name resolution") {
        return Err("无法解析 NotebookLM 服务地址，请检查网络或代理后刷新。".into());
    }
    if response.contains("missing required cookies") {
        return Err("NotebookLM 登录会话不完整，请选择「清除旧会话并重新登录」。".into());
    }
    if success && !response.contains("\"error\"") {
        return Err("NotebookLM 笔记本列表格式无法读取。".into());
    }
    Err("无法读取 NotebookLM 笔记本，请重新登录后重试。".into())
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

pub(crate) async fn ask(
    state: &AppState,
    binding: Binding,
    question: &str,
    selected: &[String],
    memory_preface: &str,
) -> Result<ResearchAnswer, String> {
    if !valid_id(&binding.notebook_id)
        || selected.is_empty()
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
    let mut command = cli();
    command.args([
        "ask",
        "-n",
        &binding.notebook_id,
        "--json",
        "--prompt-file",
        "-",
        "--request-timeout",
        "90",
    ]);
    for remote in sources.keys() {
        command.args(["-s", remote]);
    }
    let mut child = command
        .kill_on_drop(true)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "找不到 NotebookLM CLI，请先安装并登录。".to_string())?;
    let prompt = compose_prompt(question, memory_preface);
    let mut input = child.stdin.take().ok_or("无法打开 NotebookLM 问题输入。")?;
    let output = tokio::time::timeout(std::time::Duration::from_secs(110), async move {
        input.write_all(prompt.as_bytes()).await?;
        drop(input);
        child.wait_with_output().await
    })
    .await
    .map_err(|_| "NotebookLM 等待超时。".to_string())?
    .map_err(|_| "无法读取 NotebookLM 返回结果。".to_string())?;
    if !output.status.success() {
        return Err("NotebookLM 请求失败，请检查 CLI 登录状态、笔记本和来源 ID。".into());
    }
    decode(&output.stdout, &sources)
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
        assert!(!prompt.contains("mem-"), "{prompt}");
    }

    #[test]
    fn notebook_list_reports_incomplete_session_from_cli_json() {
        let response =
            br#"{"error":true,"code":"UNEXPECTED_ERROR","message":"Missing required cookies"}"#;
        let result = decode_notebook_list(true, response, &[]);
        assert!(matches!(result, Err(message) if message.contains("清除旧会话并重新登录")));
        let list = decode_notebook_list(true, br#"{"notebooks":[]}"#, &[]).unwrap();
        assert!(list.notebooks.is_empty());
    }

    #[test]
    fn maps_only_selected_references_and_keeps_page_unknown() {
        let sources = HashMap::from([("remote-a".into(), ("local-a".into(), "论文".into()))]);
        let answer = decode(br#"{"answer":"Answer [1]","references":[{"source_id":"remote-a","citation_number":1,"cited_text":"Quote"},{"source_id":"outside","citation_number":2}]}"#, &sources).unwrap();
        assert_eq!(answer.citations.len(), 1);
        assert_eq!(answer.citations[0].source_id, "local-a");
        assert_eq!(answer.citations[0].page, None);
        assert_eq!(answer.citations[0].excerpt, "Quote");
    }
}
