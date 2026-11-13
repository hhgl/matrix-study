# 依赖清单

分四层：桌面运行时、前端、Rust 后端、可选工具。除「可选工具」外都必须具备才能编译运行。

## 1. 系统 / 运行时

| 依赖 | 版本（实测） | 说明 |
|---|---|---|
| macOS | 14+ | 只在此平台验证过 |
| Node.js | v24.17.0（≥ 20） | 前端构建与开发服务器 |
| npm | 10.9.9 | 随 Node 安装 |
| Rust | 1.97.0（stable 通道） | 通过 `rustup` 安装 |
| Xcode Command Line Tools | — | macOS 上编译 Rust/Tauri 必需 |

```bash
xcode-select --install
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

## 2. 前端（`app/package.json`，`npm ci` 安装）

运行时：`vue 3.5`、`pinia 4`、`@tauri-apps/api 2`、`@tauri-apps/plugin-dialog 2.8`、`@tauri-apps/plugin-opener 2`、`katex 0.16`、`markdown-it 14`、`markdown-it-katex 2`、`pdfjs-dist 6`

开发/测试：`vite 6`、`typescript 5.6`、`vue-tsc 2`、`vitest 4`、`@vue/test-utils 2`、`happy-dom 20`、`@napi-rs/canvas`、`@tauri-apps/cli 2`

完整版本以 `app/package.json` 为准；`npm ci` 后由 `package-lock.json` 锁定。

## 3. Rust 后端（`app/src-tauri/Cargo.toml`）

| crate | 版本 | 用途 |
|---|---|---|
| `tauri` | 2（`protocol-asset`） | 桌面壳、自定义 asset 协议 |
| `tauri-plugin-opener` / `tauri-plugin-dialog` | 2 / 2.8.4 | 打开链接、选择文件夹 |
| `serde` / `serde_json` | 1 | 数据契约（camelCase） |
| `rusqlite` | 0.32（bundled） | SQLite + FTS5，会话/索引/推导缓存 |
| `reqwest` | 0.12（rustls） | 模型 API、讲义下载 |
| `tokio` | 1（full） | 异步运行时 |
| `futures-util` | 0.3 | SSE 流解析 |
| `tiny_http` | 0.12 | 本地媒体服务（视频/PDF/截图） |
| `lopdf` | 0.47 | 讲义 PDF 合并、书签读取 |
| `dirs` | 5 | 定位 `~/Videos` 等目录 |

`cargo check` / `cargo test` 会按 `Cargo.lock` 拉取；首次编译约 3–5 分钟。

## 4. 可选工具（缺失时对应功能不可用，其余正常）

| 工具 | 版本（实测） | 用途 | 安装 |
|---|---|---|---|
| `ffmpeg` / `ffprobe` | 9.0.2 | 自动分章抽帧、读取时长 | `brew install ffmpeg` |
| `yt-dlp` | 2026.08.19 | B 站 / YouTube / OCW 视频下载 | `brew install yt-dlp` |
| Python | 3.12.13 | 离线数据管线 | `brew install python` |
| `mlx-whisper` | 0.4.3 | 本地语音转写（Apple Silicon） | `pip install -r requirements.txt` |
| `pypdf` | 7.0.1 | 讲义 PDF 合并 | 同上 |

Python 环境建议独立：

```bash
python3 -m venv ~/.venvs/whisper
~/.venvs/whisper/bin/pip install -r requirements.txt
~/.venvs/whisper/bin/python scripts/transcribe_dir.py "/path/to/course" --language ""
```

应用通过 `MATRIXSTUDY_PYTHON` 查找解释器，默认探测 `~/.venvs/whisper/bin/python`。

## 5. 不需要的

- 不需要全局安装 `tauri-cli`：`npm run tauri` 走 `@tauri-apps/cli`（devDependency）
- 不需要数据库服务：SQLite 由 `rusqlite` 静态编入（`bundled`，含 FTS5）
- 不需要 `poppler` / `pdftotext`：PDF 文本提取由 `pdfjs-dist` 在前端完成
