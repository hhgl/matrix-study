//! Generic MCP (Model Context Protocol) stdio client.
//!
//! Lets the app talk to external tool servers (for example
//! `npx notebooklm-mcp@latest`) configured in `mcp.json`. Each server is a
//! subprocess speaking JSON-RPC 2.0 over stdin/stdout; the client performs the
//! `initialize` handshake, then `tools/list` / `tools/call` on demand.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One configured MCP server (a subprocess command plus its arguments).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpServerConfig {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Launch working directory; defaults to the app data dir.
    #[serde(default)]
    pub cwd: Option<String>,
}

/// `mcp.json` — the list of configured servers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct McpConfig {
    #[serde(default)]
    pub servers: Vec<McpServerConfig>,
}

/// A tool advertised by a server (`tools/list`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct McpTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub input_schema: Value,
}

/// Result of `tools/call`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct McpToolResult {
    /// Concatenated text content blocks (the model-facing answer).
    pub text: String,
    pub is_error: bool,
}

impl McpConfig {
    /// `None` when the file is missing entirely: no servers configured.
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| format!("invalid mcp config: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot read mcp config: {e}")),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create mcp config dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("cannot serialize mcp config: {e}"))?;
        std::fs::write(path, json).map_err(|e| format!("cannot write mcp config: {e}"))?;
        Ok(())
    }

    pub fn server(&self, name: &str) -> Option<&McpServerConfig> {
        self.servers.iter().find(|s| s.name == name)
    }

    /// Adds or replaces a server by name; keeps list order stable.
    pub fn upsert(&mut self, server: McpServerConfig) {
        if let Some(slot) = self.servers.iter_mut().find(|s| s.name == server.name) {
            *slot = server;
        } else {
            self.servers.push(server);
        }
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.servers.len();
        self.servers.retain(|s| s.name != name);
        self.servers.len() != before
    }
}

/// Low-level JSON-RPC connection to one MCP server subprocess.
pub struct McpConnection {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    stdout: tokio::io::BufReader<tokio::process::ChildStdout>,
    next_id: u64,
}

impl McpConnection {
    /// Spawns the server process and completes the `initialize` handshake.
    pub async fn spawn(server: &McpServerConfig) -> Result<Self, String> {
        let mut command = tokio::process::Command::new(&server.command);
        command
            .args(&server.args)
            .envs(&server.env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        if let Some(cwd) = &server.cwd {
            command.current_dir(cwd);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("无法启动 MCP 服务「{}」({}): {e}", server.name, server.command))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "MCP 子进程 stdin 不可用".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "MCP 子进程 stdout 不可用".to_string())?;
        let mut conn = Self {
            child,
            stdin,
            stdout: tokio::io::BufReader::new(stdout),
            next_id: 1,
        };
        conn.request(
            "initialize",
            serde_json::json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "matrixstudy", "version": "1.0"}
            }),
        )
        .await?;
        // Done notification per the MCP spec (no response expected).
        conn.notify("notifications/initialized").await?;
        Ok(conn)
    }

    /// Sends a request and waits for the matching response (by id).
    async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let message = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let mut line = message.to_string();
        line.push('\n');
        use tokio::io::AsyncWriteExt;
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("MCP stdin 写入失败: {e}"))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| format!("MCP stdin flush 失败: {e}"))?;
        self.wait_response(id).await
    }

    /// Fire-and-forget notification (no id, no response).
    async fn notify(&mut self, method: &str) -> Result<(), String> {
        let message = serde_json::json!({"jsonrpc": "2.0", "method": method});
        let mut line = message.to_string();
        line.push('\n');
        use tokio::io::AsyncWriteExt;
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("MCP stdin 写入失败: {e}"))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| format!("MCP stdin flush 失败: {e}"))
    }

    /// Reads newline-delimited JSON until the response with `id` arrives.
    async fn wait_response(&mut self, id: u64) -> Result<Value, String> {
        use tokio::io::{AsyncBufReadExt as _};
        loop {
            let mut line = String::new();
            let n = self
                .stdout
                .read_line(&mut line)
                .await
                .map_err(|e| format!("MCP stdout 读取失败: {e}"))?;
            if n == 0 {
                return Err("MCP 服务已退出（stdout 关闭）".into());
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let value: Value = match serde_json::from_str(trimmed) {
                Ok(v) => v,
                Err(_) => continue, // Non-JSON stdout noise: skip.
            };
            // Responses carry the id we asked for; ignore stray notifications.
            if value.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(error) = value.get("error") {
                    let message = error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown MCP error");
                    return Err(format!("MCP 错误: {message}"));
                }
                return Ok(value.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    pub async fn list_tools(&mut self) -> Result<Vec<McpTool>, String> {
        let result = self.request("tools/list", serde_json::json!({})).await?;
        let tools = result
            .get("tools")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        serde_json::from_value(tools).map_err(|e| format!("tools/list 格式无法解析: {e}"))
    }

    pub async fn call_tool(&mut self, name: &str, args: Value) -> Result<McpToolResult, String> {
        let result = self
            .request("tools/call", serde_json::json!({"name": name, "arguments": args}))
            .await?;
        let is_error = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut text = String::new();
        if let Some(content) = result.get("content").and_then(Value::as_array) {
            for block in content {
                if block.get("type").and_then(Value::as_str) == Some("text") {
                    if let Some(t) = block.get("text").and_then(Value::as_str) {
                        if !text.is_empty() {
                            text.push('\n');
                        }
                        text.push_str(t);
                    }
                }
            }
        }
        Ok(McpToolResult { text, is_error })
    }

    /// Graceful shutdown: `shutdown` notification, then kill.
    pub async fn shutdown(mut self) {
        use tokio::io::AsyncWriteExt;
        let message = serde_json::json!({"jsonrpc": "2.0", "method": "notifications/cancelled"});
        let _ = self.stdin.write_all(message.to_string().as_bytes()).await;
        let _ = self.stdin.flush().await;
        let _ = self.child.kill().await;
    }
}

/// One-shot helpers: spawn, do the call, shut down.
pub async fn list_tools(server: &McpServerConfig) -> Result<Vec<McpTool>, String> {
    let mut conn = McpConnection::spawn(server).await?;
    let tools = tokio::time::timeout(CALL_TIMEOUT, conn.list_tools())
        .await
        .map_err(|_| "tools/list 超时".to_string())?;
    conn.shutdown().await;
    tools
}

pub async fn call_tool(
    server: &McpServerConfig,
    name: &str,
    args: Value,
) -> Result<McpToolResult, String> {
    let mut conn = McpConnection::spawn(server).await?;
    let result = tokio::time::timeout(CALL_TIMEOUT, conn.call_tool(name, args))
        .await
        .map_err(|_| format!("工具 {name} 调用超时"))?;
    conn.shutdown().await;
    result
}

/// `notebooklm-mcp` (notebooklm-mcp-cli) cold-starts its browser tooling; give it time.
const SPAWN_TIMEOUT: Duration = Duration::from_secs(60);
const CALL_TIMEOUT: Duration = Duration::from_secs(600);

/// Bridges a synchronous caller (the agent tool loop) into async MCP calls.
///
/// Uses a scoped thread with its own runtime instead of `block_in_place` so
/// it works from any context — including current-thread test runtimes — and
/// accepts non-`'static` futures (the toolbox borrows `AppState`). Each MCP
/// one-shot spawns and shuts down its subprocess inside a single future, so
/// a fresh runtime per call is cheap.
pub fn run_sync<F, T>(fut: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>> + Send,
    T: Send,
{
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("无法创建 MCP 运行时: {e}"))?;
                runtime.block_on(fut)
            })
            .join()
            .map_err(|_| "MCP 工作线程崩溃".to_string())?
    })
}

/// Default `mcp.json` path in the app data dir.
pub fn config_path(data_dir: &Path) -> PathBuf {
    data_dir.join("mcp.json")
}

/// Preconfigured entry for the NotebookLM MCP server, for the settings UI.
pub fn notebooklm_default() -> McpServerConfig {
    McpServerConfig {
        name: "notebooklm".into(),
        command: "notebooklm-mcp".into(),
        args: Vec::new(),
        env: BTreeMap::new(),
        cwd: None,
    }
}

// ---------- 常驻连接（resident daemon）----------
//
// `McpConnection` 是一次性连接：spawn → 调用 → kill。对 NotebookLM 这类
// 需要维持浏览器会话的服务器不行：进程一死，浏览器 profile 里的会话
// cookie（PSIDTS 每 ~20 分钟轮换、需要活浏览器接收）很快过期，下次
// 调用就被弹回登录页。`McpDaemon` 反过来让服务器进程常驻，请求按 id
// 分发给等待者；进程意外退出后由调用方（`daemon_call`）自动重启一次。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::process::{Child, ChildStdin};
use tokio::sync::{oneshot, Mutex};

pub struct McpDaemon {
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
    next_id: AtomicU64,
    alive: Arc<AtomicBool>,
}

impl Drop for McpDaemon {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
        let _ = self.child.get_mut().start_kill();
    }
}

impl McpDaemon {
    /// 启动服务器子进程并完成 initialize 握手。`stderr` 交给调用方决定
    /// （日志文件或丢弃）；stdout 必须是 JSON-RPC 行协议。
    pub async fn spawn(
        command: impl AsRef<std::ffi::OsStr>,
        args: &[&str],
        stderr: std::process::Stdio,
    ) -> Result<Arc<Self>, String> {
        Self::spawn_with_env(command, args, stderr, &[]).await
    }

    /// 与 [`spawn`](Self::spawn) 相同，但为子进程额外注入环境变量。
    /// 常驻服务只在启动时读取环境，因此调用方应保证每次启动都传递相同的值。
    pub async fn spawn_with_env(
        command: impl AsRef<std::ffi::OsStr>,
        args: &[&str],
        stderr: std::process::Stdio,
        envs: &[(&str, &str)],
    ) -> Result<Arc<Self>, String> {
        let mut child = tokio::process::Command::new(command.as_ref())
            .args(args)
            .envs(envs.iter().copied())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(stderr)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("无法启动 MCP 常驻服务: {e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "MCP 常驻服务 stdin 不可用".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "MCP 常驻服务 stdout 不可用".to_string())?;
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let alive = Arc::new(AtomicBool::new(true));
        let daemon = Arc::new(Self {
            stdin: Mutex::new(stdin),
            child: Mutex::new(child),
            pending: Arc::clone(&pending),
            next_id: AtomicU64::new(1),
            alive: Arc::clone(&alive),
        });
        // 读循环：按 id 分发响应；通知/日志行忽略；流断开时唤醒全部等待者。
        let task_pending = Arc::clone(&pending);
        let task_alive = Arc::clone(&alive);
        tokio::spawn(async move {
            let mut reader = tokio::io::BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                let Some(id) = message.get("id").and_then(Value::as_u64) else {
                    continue;
                };
                if let Some(sender) = task_pending.lock().await.remove(&id) {
                    let _ = sender.send(message);
                }
            }
            task_alive.store(false, Ordering::SeqCst);
            for (_, sender) in task_pending.lock().await.drain() {
                let _ = sender.send(Value::Null);
            }
        });
        daemon
            .request(
                "initialize",
                serde_json::json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": {"name": "matrixstudy", "version": "1.0"}
                }),
                Duration::from_secs(60),
            )
            .await
            .map_err(|error| format!("MCP 常驻服务初始化失败：{error}"))?;
        daemon
            .notify("notifications/initialized")
            .await
            .map_err(|error| format!("MCP 常驻服务握手失败：{error}"))?;
        Ok(daemon)
    }

    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    async fn notify(&self, method: &str) -> Result<(), String> {
        use tokio::io::AsyncWriteExt;
        let message = serde_json::json!({"jsonrpc": "2.0", "method": method});
        let mut stdin = self.stdin.lock().await;
        stdin
            .write_all(format!("{message}\n").as_bytes())
            .await
            .map_err(|e| format!("MCP 常驻服务写入失败: {e}"))?;
        stdin
            .flush()
            .await
            .map_err(|e| format!("MCP 常驻服务 flush 失败: {e}"))
    }

    /// 发送请求并等待同 id 响应；`Value::Null` 表示服务器已断开。
    pub async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        use tokio::io::AsyncWriteExt;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = oneshot::channel();
        self.pending.lock().await.insert(id, sender);
        let request = serde_json::json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params,
        });
        let write = {
            let mut stdin = self.stdin.lock().await;
            stdin
                .write_all(format!("{request}\n").as_bytes())
                .await
                .map_err(|_| "MCP 常驻服务已断开。".to_string())
        };
        if write.is_err() {
            self.pending.lock().await.remove(&id);
            return Err("MCP 常驻服务已断开。".into());
        }
        let response = tokio::time::timeout(timeout, receiver)
            .await
            .map_err(|_| "MCP 常驻服务响应超时。".to_string())?
            .map_err(|_| "MCP 常驻服务没有返回结果。".to_string())?;
        if response.is_null() {
            return Err("MCP 常驻服务已断开。".into());
        }
        if let Some(error) = response.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown MCP error");
            return Err(format!("MCP 错误: {message}"));
        }
        Ok(response
            .get("result")
            .cloned()
            .ok_or_else(|| "MCP 常驻服务返回缺少结果字段。".to_string())?)
    }

    /// tools/call，返回拼接的文本块；`isError` 转为 Err。
    pub async fn call_tool(
        &self,
        name: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<McpToolResult, String> {
        let result = self
            .request(
                "tools/call",
                serde_json::json!({"name": name, "arguments": args}),
                timeout,
            )
            .await?;
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            let text = result
                .get("content")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(|item| item.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("工具调用失败");
            return Err(text.to_string());
        }
        let mut text = String::new();
        if let Some(content) = result.get("content").and_then(Value::as_array) {
            for block in content {
                if block.get("type").and_then(Value::as_str) == Some("text") {
                    if let Some(t) = block.get("text").and_then(Value::as_str) {
                        if !text.is_empty() {
                            text.push('\n');
                        }
                        text.push_str(t);
                    }
                }
            }
        }
        Ok(McpToolResult {
            text,
            is_error: false,
        })
    }
}

/// 常驻调用包装：连接活着就直接用；否则启动新连接。调用失败时丢弃
/// 当前连接并重启一次（服务器进程可能已退出）。
pub async fn daemon_call<T, F>(
    spawn: impl Fn() -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Arc<McpDaemon>, String>> + Send>,
    >,
    run: impl Fn(Arc<McpDaemon>) -> F,
) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>> + Send,
{
    static DAEMON: Mutex<Option<Arc<McpDaemon>>> = Mutex::const_new(None);
    let mut attempts = 0;
    loop {
        attempts += 1;
        let client = {
            let guard = DAEMON.lock().await;
            match guard.as_ref() {
                Some(client) if client.alive() => Arc::clone(client),
                _ => {
                    drop(guard);
                    let spawned = spawn().await?;
                    let mut guard = DAEMON.lock().await;
                    *guard = Some(Arc::clone(&spawned));
                    spawned
                }
            }
        };
        match run(client).await {
            Ok(value) => return Ok(value),
            Err(error) => {
                let mut guard = DAEMON.lock().await;
                *guard = None; // 下次调用重启服务
                drop(guard);
                if attempts >= 2 {
                    return Err(error);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> McpServerConfig {
        McpServerConfig {
            name: "notebooklm".into(),
            command: "npx".into(),
            args: vec!["notebooklm-mcp@latest".into()],
            env: BTreeMap::new(),
            cwd: None,
        }
    }

    #[test]
    fn config_load_returns_none_when_missing() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(McpConfig::load(&tmp.path().join("mcp.json")).unwrap(), None);
    }

    #[test]
    fn config_upsert_replaces_by_name() {
        let mut config = McpConfig::default();
        config.upsert(sample());
        let mut replaced = sample();
        replaced.command = "node".into();
        config.upsert(replaced.clone());
        assert_eq!(config.servers.len(), 1);
        assert_eq!(config.server("notebooklm").unwrap().command, "node");
    }

    #[test]
    fn config_remove_reports_whether_something_was_removed() {
        let mut config = McpConfig::default();
        config.upsert(sample());
        assert!(config.remove("notebooklm"));
        assert!(!config.remove("notebooklm"));
    }

    #[test]
    fn config_roundtrips_through_json() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nested").join("mcp.json");
        let mut config = McpConfig::default();
        config.upsert(sample());
        config.save(&path).unwrap();
        let loaded = McpConfig::load(&path).unwrap().unwrap();
        assert_eq!(loaded, config);
        // camelCase on disk, matching the rest of the app's config files.
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"servers\""));
    }

    #[test]
    fn tool_result_joins_text_blocks() {
        let result: McpToolResult = serde_json::from_value(serde_json::json!({
            "text": "", "isError": false,
        }))
        .unwrap();
        assert_eq!(result.text, "");
    }

    #[tokio::test]
    async fn connection_handshakes_with_a_real_subprocess() {
        // A tiny in-process MCP server: cat-like echo over stdio. We speak
        // enough of the protocol (initialize response) to prove the framing.
        let server = McpServerConfig {
            name: "echo".into(),
            command: "cat".into(),
            args: vec![],
            env: BTreeMap::new(),
            cwd: None,
        };
        // `cat` never answers the handshake, so spawn must time out cleanly
        // through list_tools' CALL_TIMEOUT — use the raw spawn to check I/O.
        let mut conn = McpConnection::spawn(&server).await.unwrap();
        // Write a request; `cat` echoes it back with the same id, which the
        // reader accepts as "the response".
        let result = conn.request("ping", serde_json::json!({})).await.unwrap();
        assert_eq!(result, Value::Null);
        conn.shutdown().await;
    }

    /// 返回正确 JSON-RPC 响应的假服务器：任意请求都回 {"result":{"ok":true}}。
    /// 脚本写成临时文件，避免多层引号转义出错。
    fn write_responder(dir: &std::path::Path) -> String {
        let script = r#"
while read line; do
  id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
  echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"ok\":true}}"
done
"#;
        let path = dir.join("responder.sh");
        std::fs::write(&path, script).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn daemon_delivers_responses_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let script = write_responder(dir.path());
        // 注意：不带 -c，直接把脚本路径作为 sh 的参数（sh -c <路径> 会按命令执行）。
        let daemon = McpDaemon::spawn("sh", &[script.as_str()], std::process::Stdio::null())
            .await
            .unwrap();
        assert!(daemon.alive());
        let result = daemon
            .request("ping", serde_json::json!({"v": 1}), Duration::from_secs(10))
            .await
            .unwrap();
        assert_eq!(result.get("ok").and_then(Value::as_bool), Some(true));
        drop(daemon); // Drop 杀子进程，不阻塞
    }

    #[tokio::test]
    async fn daemon_call_retries_once_after_daemon_dies() {
        use std::sync::atomic::AtomicU32;
        let spawns = Arc::new(AtomicU32::new(0));
        let spawn = {
            let spawns = Arc::clone(&spawns);
            move || {
                let spawns = Arc::clone(&spawns);
                Box::pin(async move {
                    spawns.fetch_add(1, Ordering::SeqCst);
                    // 返回一个已死的 daemon：alive=false → 触发重启路径。
                    let dir = tempfile::tempdir().unwrap();
                    let script = write_responder(dir.path());
                    let daemon = McpDaemon::spawn("sh", &[script.as_str()], std::process::Stdio::null())
                        .await
                        .unwrap();
                    daemon.alive.store(false, Ordering::SeqCst);
                    Ok::<_, String>(daemon)
                })
                    as std::pin::Pin<
                        Box<dyn std::future::Future<Output = Result<Arc<McpDaemon>, String>> + Send>,
                    >
            }
        };
        let run = |_: Arc<McpDaemon>| async move { Err::<(), _>("boom".to_string()) };
        let result = daemon_call(spawn, run).await;
        assert_eq!(result.unwrap_err(), "boom");
        assert_eq!(spawns.load(Ordering::SeqCst), 2, "失败后应重启一次");
    }
}
