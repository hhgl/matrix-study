# MatrixStudy · 课程学习工作台

把一门课的视频、教材、字幕和提问放在同一个窗口里：点左侧章节，视频跳到对应讲次、PDF 跳到对应页码，字幕跟着播放走；随时截图让视觉模型把黑板上的推导整理成带 LaTeX 的卡片。

Tauri 2 + Vue 3 + TypeScript + Rust，本地优先：课程内容、索引、对话、截图结果都存在你自己的磁盘上。

## 功能

- **视频 / 教材 / 字幕联动**：章节树一处点击，视频定位到讲次、PDF 定位到页码；字幕按转写稿逐行高亮，可点行跳转
- **中文配音**：把英文讲稿翻成中文，用 DeepSeek TTS 合成为整讲音轨并与视频合并（`🗣 中文配音` 按钮）
- **课程问答**：检索转写稿 + 教材 + 讲义片段后作答，回答带可点击的 `§章节 · 时间 · 页码` 引用；支持多轮、会话持久化、超长会话自动摘要压缩、跨会话召回
- **截图推导**：`📷 截取当前帧` 把画面交给视觉模型，生成「标题 / 分步推导 / 符号表 / 结论」卡片；`✂ 框选板书` 只截黑板提高识别率，`⧉ 合并上一帧` 让后一帧补全被擦掉的步骤；同一帧不重复计费
- **课程管理**：本地目录扫描导入、B 站视频下载（含字幕/弹幕转写）、NYCU OCW 讲义下载并合并成教材 PDF；无章节的课程可按转写稿（或抽帧）自动分章
- **多模型**：从 ccSwitch 读取 provider，标题栏随时切换；也可在 ⚙ 里手填 base URL / model / token，带连通性测试
- **读论文 / 读协议**：从 arXiv 导入论文（`📄 论文`），或从 3GPP 下载规范（`📐 协议`，默认 5G 常用表、Rel-16 最新冻结版）；两者都用左侧章节树定位、问答引用 `§条款 · p.页`；论文/规范支持划词翻译与页边批注、框选图表/公式解读、AI 速览、高亮笔记

## 技术栈

| 层 | 技术 |
|---|---|
| 桌面壳 | Tauri 2（Rust） |
| 前端 | Vue 3 (`<script setup lang="ts">`) + Pinia + TypeScript strict |
| 后端 | Rust：媒体服务、SQLite(FTS5)、LLM 客户端、子进程调度 |
| 测试 | vitest（前端 270 项）、cargo test（后端 301 项） |
| 数据管线 | Python 脚本（抽帧、Whisper 转录、索引生成），离线运行 |

## 快速开始

前置：macOS、Node ≥ 20、Rust stable（`rustup`）、Xcode Command Line Tools。

```bash
git clone https://github.com/hhgl/matrix-study.git
cd matrix-study/app
npm ci
npm run tauri dev      # 首次会编译 Rust 依赖，约 3–5 分钟
```

`npm run tauri build` 产出 `.app` / `.dmg`（配置在 `app/src-tauri/tauri.conf.json`）。

> 开发时的 debug 二进制通过 `devUrl` 加载 `http://localhost:1420`，所以**必须**用 `npm run tauri dev` 启动（它会自动拉起 vite）。单独跑 `cargo run` 会白屏。

### 第一次打开

新装时没有课程内容，应用会创建一个空的「我的课程」并提示添加：

1. 标题栏「我的课程 ▾」→「＋ 添加课程…」
2. **本地目录**：选择文件夹（里面放视频 + 可选 PDF；`transcripts/p01_result.json` 有转写稿会自动用于字幕和问答）
3. **B 站**：粘贴视频/合集地址 → 预览 → 选择保存目录 → 导入（需要 `yt-dlp`）
4. **OCW**：粘贴课程页面 → 预览讲义 → 导入（需要可访问该站点的网络，可填代理）

没有章节信息的课程会自动生成占位目录，之后可用标题栏的「自动分章」按转写稿或画面切章。

## 模型配置

应用不会保存任何密钥到仓库里，两种方式二选一：

- **ccSwitch**（默认）：读取 `~/.claude/settings.json` 与 `~/.cc-switch/cc-switch.db` 里已有的 provider
- **应用内 ⚙ 手动覆盖**：填 base URL / model / token，保存在 `~/Library/Application Support/com.matrixstudy.app/settings.json`，只留在本机

视觉识别（截图推导）需要支持图片的模型；识别失败时会提示换模型。ccSwitch 里切换 provider 后，点标题栏的 `↻` 重新加载。

## 可选工具

应用会在需要时调用它们，缺失时相应功能不可用（其余功能正常）：

| 工具 | 用途 |
|---|---|
| `ffmpeg` / `ffprobe` | 自动分章抽帧、读取视频时长 |
| `yt-dlp` | B 站 / YouTube / OCW 视频下载 |
| `mlx-whisper`（Python venv） | 本地语音转写；见 `scripts/transcribe_dir.py` |
| `pandoc` | 把 3GPP 规范的 docx 转成可检索章节的 HTML（读协议必需） |
| `libwmf` / `libemf2svg` / `librsvg` | 规范里的 Visio 图、公式是 WMF/EMF 矢量图，导入时转成 PNG（`brew install libwmf libemf2svg librsvg`；缺了只影响图片，文字照常） |

Python 依赖见 [`requirements.txt`](requirements.txt)，完整版本矩阵见 [`DEPENDENCIES.md`](DEPENDENCIES.md)。

自建转写环境：

```bash
python3 -m venv ~/.venvs/whisper
~/.venvs/whisper/bin/pip install -r requirements.txt
~/.venvs/whisper/bin/python scripts/transcribe_dir.py "/path/to/course" --language ""
```

## 目录结构

```
app/                     前端 + Tauri 后端
  src/                   Vue 组件、Pinia store、API 契约（TypeScript）
  src-tauri/src/         Rust：media / store / retrieval / llm / ocw / autochapters / derivation …
  src-tauri/tests/       集成测试与 fixture
  src/data/              默认课程索引（随仓库分发）
docs/
  course-package.md      课程包格式：course.json / library.json / data/index.json
  superpowers/           设计文档与分期计划
scripts/                 离线数据管线（抽帧、转录、索引、OCR 工具）
```

## 测试

```bash
cd app && npx vitest run        # 前端 270 项
cd app && npm run build         # vue-tsc + vite（类型闸门）
cd app/src-tauri && cargo test  # 后端 301 项 + 集成 4 项
```

## 说明

- 仓库不含任何教材扫描件、课程视频或个人配置；`book/`、`work_dir/` 已在 `.gitignore` 中
- 课程内容版权归原作者/出版方，本工具只做本地学习用途
- 环境变量：`MATRIX_STUDY_MEDIA_DIR`（默认课程目录）、`MATRIX_STUDY_DATA_DIR`（索引目录）、`MATRIXSTUDY_PYTHON`（whisper 解释器）

> 转写：选中 DeepSeek 模型时导入无字幕课程会调用 DeepSeek ASR（$0.116/小时，限时半价）；其它模型回退到本地 `mlx-whisper`。
