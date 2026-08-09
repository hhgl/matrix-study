# 《工程矩阵理论》学习桌面应用 — 设计文档

- 日期:2026-08-07
- 项目:`/Users/hangl/Projects/006 MatrixStudy`
- 教材:张明淳《工程矩阵理论》第2版(周建华修订,东南大学出版社,2011),扫描版 PDF
- 视频:东南大学周建华教授 2022 春季班,16 集 MP4,全部已用 Whisper(mlx)转写,`_result.json` 含分段时间戳

## 1. 目标

一个本地运行的 macOS(Apple Silicon)桌面应用,把课本、课程视频、课程转写稿和大模型答疑整合在一个界面里:

- 左侧**学习索引**:按课本章节目录组织,每个节关联到具体视频集与时间点
- 中间 **PDF 显示**:渲染扫描版课本,可翻页/跳转/缩放/框选截图
- 右侧 **视频播放**:播放对应课程视频,可播放/暂停/seek/倍速
- 底部**答疑区**:暂停视频后,基于当前讲解片段向大模型提问(默认用 **ccSwitch 当前激活模型**,Anthropic 协议),支持把 PDF 框选区域作为图片提问(需视觉模型)
- **联动**:点索引同时驱动 PDF 翻页和视频跳转;视频播放时"跟随模式"自动同步 PDF 页和索引高亮

## 2. 非目标(v1 不做)

- OCR 课本(v1 答疑只基于转写文字 + 用户框选截图,不做整本 OCR)
- 用户在 app 内做长篇笔记/书签标注
- 全文搜索转写稿
- Anki/闪卡导出
- 深色主题(v1 先做浅色,后续再加)
- 系统级区域截图、截全屏(只做 PDF 框选)

## 3. 技术栈

| 层 | 选型 | 理由 |
|----|------|------|
| 桌面壳 | Tauri 2.x(Rust 后端) | 体积小、内存低、arm64 原生,asset 协议可流式读本地大文件 |
| 前端 | Vue 3 + Vite + TypeScript + Pinia | 组件化、状态清晰,用户主语言为 JS |
| PDF | pdf.js(npm,渲染到 canvas) | 渲染扫描页、支持框选取像素 |
| 视频 | 原生 `<video>` + Tauri `convertFileSrc` | 原生支持 Range/seek |
| LLM | Rust `reqwest` + SSE,**Anthropic Messages API 兼容** | 默认跟随 ccSwitch 激活模型;该端点同时托管火山方舟/DeepSeek/Claude 等 |
| 模型来源 | 读取 **ccSwitch** 激活配置(`~/.claude/settings.json` 的 env + `~/.cc-switch/cc-switch.db`) | 无需在 app 内单独填 key,在 ccSwitch 切换即生效 |
| 测试(Rust) | cargo test | 后端单元测试 |
| 测试(前端/纯逻辑) | Vitest | 状态逻辑、时间区间查询、坐标换算 |
| 测试(组件) | Vue Test Utils + happy-dom | 组件交互(pdf.js/canvas 部分用替身) |

环境已核实:rustc 1.97、cargo 1.97、node v22.23.1、npm 10.9.8,均 arm64 原生。Tauri CLI 未装,创建项目时安装。

## 4. 数据模型

所有关联预先生成到前端只读数据文件 `src/data/index.json`。它既是 app 数据源,也可单独导出成 Markdown 索引。

```jsonc
{
  "textbook": {
    "title": "工程矩阵理论（第2版）",
    "author": "张明淳",
    "pdfFile": "工程矩阵理论第二版.pdf",
    "pageOffset": 8             // 书内页码 -> PDF 页(0-based):pdfPage = bookPage + pageOffset。已用 OCR 核对:PDF 第9页(0-based)印「•1•」且为 0.1 节
  },
  "chapters": [
    {
      "number": "0",
      "title": "复习与引申",
      "sections": [
        { "number": "0.1", "title": "矩阵的分块", "bookPage": 1, "pdfPage": 11 },
        { "number": "0.2", "title": "矩阵的秩、线性方程组及矩阵的满秩分解", "bookPage": 5, "pdfPage": 15 }
      ]
    }
    // ... 第1~6章,页码从 PDF 目录逐节读取
  ],
  "episodes": [
    {
      "id": "p02",
      "title": "第0章-复习与引申、第1章-线性空间和线性变换",
      "videoFile": "p02 - 【工程矩阵理论 ⧸ 矩阵论】 … p02 第0章…、第1章….mp4",
      "transcriptFile": "transcripts/p02 - … _result.json",
      "durationSec": 9220,
      "segments": [
        {
          "section": "0.2",
          "videoStart": 0,
          "videoEnd": 1122,
          "bookPage": 5,
          "pdfPage": 15,
          "summary": "从满秩分解开始,复习秩的性质与线性方程组",
          "confidence": "high",      // high | medium | low
          "evidence": "那我们接着上一次讲到的,矩阵的秩和满秩分解…"
        }
      ]
    }
  ]
}
```

字段约定:
- `pageOffset = 10` 已核对(书 p.1 正文对应 PDF 第 11 页)。目录中各节页码读取后再校验,不靠推测。
- 一个 `section` 可出现在多个 episode 的 segments 中(跨集节),索引树展示多个入口。
- `segments` 在单个 episode 内按 `videoStart` 升序、时间区间不重叠、连续覆盖(允许个别 gap,标注 low 置信度)。
- `confidence` 与 `evidence` 用于在 UI 中提示可信度,不假装精确。

转写稿 `_result.json` 结构:`{ text, language, segments: [{ id, start, end, text, ... }] }`,start/end 单位秒。

## 5. 项目结构

```
006 MatrixStudy/
├── app/
│   ├── src-tauri/                      # Rust 后端
│   │   ├── src/
│   │   │   ├── main.rs                 # Tauri 启动、注册命令/事件、asset 协议配置
│   │   │   ├── models.rs               # Index/Episode/Segment/ChatMsg 等结构体(serde)
│   │   │   ├── paths.rs                # 媒体/转写稿绝对路径解析与安全校验
│   │   │   ├── transcript.rs           # 读取 _result.json、按时间窗取片段
│   │   │   ├── ccs.rs                  # 读 ccSwitch:~/.claude/settings.json env + cc-switch.db provider 名
│   │   │   ├── llm.rs                  # Anthropic Messages 客户端、SSE 流式、消息构造
│   │   │   ├── config.rs               # 手动覆盖配置读写 + Keychain;与 ccs 合并出最终 LlmConfig
│   │   │   └── commands.rs             # #[tauri::command] 入口
│   │   ├── tests/                      # Rust 集成测试
│   │   ├── tauri.conf.json             # assetProtocol scope 指向视频目录与 PDF
│   │   └── Cargo.toml
│   └── src/                            # Vue 前端
│       ├── main.ts、App.vue
│       ├── components/
│       │   ├── IndexTree.vue
│       │   ├── PdfViewer.vue
│       │   ├── VideoPlayer.vue
│       │   ├── ChatPanel.vue
│       │   └── Splitter.vue
│       ├── stores/
│       │   ├── index.ts                # 加载 index.json、派生查询
│       │   ├── player.ts               # 当前集、currentTime、播放状态
│       │   ├── pdf.ts                  # 当前 pdfPage、缩放、框选模式
│       │   └── chat.ts                 # 消息、流式状态、附件图片
│       ├── lib/
│       │   ├── segmentQuery.ts         # 按时间查 segment、节→位置聚合(纯函数)
│       │   ├── pdfCoords.ts            # 选区 CSS 像素 <-> canvas/源 PDF 坐标
│       │   └── cropCanvas.ts           # 从渲染 canvas 裁出 PNG blob
│       ├── data/index.json
│       └── test/                       # Vitest 单测
├── scripts/
│   ├── generate_index.py               # 阶段一:分析转写稿生成 index.json
│   ├── batch_transcribe.py             # 已有
│   └── batch_transcribe_turbo.py       # 已有
└── docs/superpowers/specs/
    └── 2026-08-07-matrix-study-app-design.md
```

## 6. 后端设计(Rust)

### 6.1 Tauri 命令

| 命令 | 入参 | 返回 | 说明 |
|------|------|------|------|
| `load_index` | — | `Index` | 读取并解析 `index.json` |
| `resolve_asset` | `kind`(pdf\|video), `filename` | asset URL(String) | 路径校验后 `convertFileSrc` |
| `get_transcript_window` | `episode_id, center_sec, before_sec, after_sec` | `String` | 从该集 `_result.json` 取 `[center-before, center+after]` 内 segments 文本拼接 |
| `get_llm_config` | — | `LlmConfig`(不含 token 明文,只标 hasToken) | 读 ccSwitch env+db 或手动覆盖,返回 base_url/model/provider 名/vision 标志 |
| `reload_llm_config` | — | `LlmConfig` | 重新从 ccSwitch 读取(切换模型后调用) |
| `save_manual_override` | `LlmConfig` | `()` | 保存手动覆盖配置(含 token,写 Keychain) |
| `chat` | `ChatRequest` | 通过 event `chat://chunk` 流式返回 | 见 6.3,走 Anthropic Messages 协议 |

### 6.2 路径与安全

- 媒体根目录固定为 `/Users/hangl/Videos/MatrixTheory-Bilibili`(可在配置中覆盖,但必须校验规范化后仍在允许根目录内)。
- `resolve_asset` 拒绝含 `..` 的文件名,canonicalize 后确认前缀在允许范围内。
- `tauri.conf.json` 的 `assetProtocol.scope` 限定到上述目录,防止任意文件读取。

### 6.3 LLM 调用(ccSwitch 激活模型 + Anthropic 协议)

**模型来源(已在本机核实):**
- ccSwitch 把当前激活的 Claude provider 写入 `~/.claude/settings.json` 的 `env`:
  `ANTHROPIC_BASE_URL`、`ANTHROPIC_AUTH_TOKEN`、`ANTHROPIC_MODEL`。
- provider 的显示名存在 SQLite `~/.cc-switch/cc-switch.db`:
  `settings.json` 里 `currentProviderClaude` 是激活 provider 的 UUID;`providers` 表按该 UUID 可取 `name`(如 "volark-coding")。
- app **默认直接读取以上来源**,即用户在 ccSwitch 切换模型后,app 点"重新读取"即可跟随;不在 app 内重复管理 key。
- 另提供"手动覆盖"入口(base_url / token / model / 是否支持视觉),仅当用户想让 app 用和 Claude Code 不同的模型时使用;覆盖值存 app 数据目录(可选 Keychain)。

**协议:Anthropic Messages API**
- `POST {ANTHROPIC_BASE_URL}/v1/messages`,Header:
  `anthropic-version: 2023-06-01`、`content-type: application/json`、
  优先 `x-api-key: {token}`,若端点要求 Bearer 则同时/改用 `Authorization: Bearer {token}`(以 ccSwitch/方舟 coding 端点实际接受方式为准,实现时用一个最小请求验证)。
- 请求体:`{ model, max_tokens, stream: true, system, messages }`。
- 消息构造:
  - `system`:固定角色("你是工程矩阵理论课程助教,依据东南大学周建华教授讲课内容回答,不确定时说明")。
  - 最后一条 user message 的 `content` 为数组:文本(问题 + 转写片段引用),以及可选图片 `{ type: "image", source: { type: "base64", media_type: "image/png", data } }`。
- 流式 SSE 事件解析(Anthropic 格式,非 OpenAI):
  - `message_start` → 开始一条助手消息
  - `content_block_start` / `content_block_delta`(`input_json_delta`/`text_delta`)→ 累加文本,通过 Tauri event `chat://chunk` 推给前端
  - `content_block_stop`、`message_delta`(含 `stop_reason`)、`message_stop` → 发 `chat://done`
  - 任何 SSE `event: error` 或 HTTP 非 2xx → 发 `chat://error`,带服务端返回的错误信息
- 视觉兼容:`vision` 标志(默认按模型名启发式推断,可手动改)。若带图但 `vision=false`,后端在发送前直接返回明确错误,提示"在 ccSwitch 切到支持视觉的模型或在设置中开启视觉";若接口本身返回不支持图片的错误,同样透传明确提示。不臆测模型能力。
- 不重试、不做多余抽象(YAGNI);网络/HTTP 错误原样返回前端展示。

### 6.4 配置与密钥

- 默认**零配置**:直接读 ccSwitch 写入的 env 与 db,无需在 app 内填 key。
- 手动覆盖值存 app 数据目录 `settings.json`:`{ baseUrl, model, token?, vision, useManualOverride }`;token 可选写入 macOS Keychain。
- 读取优先级:手动覆盖(若开启)> `~/.claude/settings.json` env。
- provider 显示名从 cc-switch.db 关联读取,仅用于 UI 展示。
- 测试不依赖真实 settings.json/db/Keychain,用 trait/接口注入内存假数据。

## 7. 前端设计(Vue)

### 7.1 状态(Pinia)

- `indexStore`:加载后的 Index;派生 `sectionsFlat`、`sectionLocations(sectionNumber) -> [{episodeId, videoStart}]`、`segmentAt(episodeId, time) -> Segment`。
- `playerStore`:`currentEpisodeId`、`currentTime`、`playing`、`followMode`(默认 true)、`playbackRate`。
- `pdfStore`:`pdfPage`、`scale`、`selectionMode`、`pendingCrop`。
- `chatStore`:`messages[]`、`streaming`、`pendingImages[]`、错误信息。

### 7.2 联动行为

- 点索引节 → 若该节有多个入口,弹小菜单选集;否则设 `currentEpisodeId`、`video.currentTime = segment.videoStart`、`pdfPage = segment.pdfPage`、`followMode=true`。
- 视频 `timeupdate` → `segmentAt` 查当前段;若与当前高亮段不同且 `followMode` 为 true,更新 PDF 页(仅在用户未手动翻页时)与索引高亮。
- 用户手动翻 PDF/拖动滚动 → 临时挂起跟随(设一个暂停跟随的时间戳);视频 seek 或再次点索引恢复跟随。
- 视频暂停 → `chatStore` 自动以 `currentTime` 调 `get_transcript_window`(before=120s,after=120s),结果作为"待附带上下文"在聊天区顶部提示(展示来源区间,不自动塞入每条消息,发送时附上)。

### 7.3 PDF 查看器与框选截图

- pdf.js 渲染当前页到 canvas,记录渲染时的 `viewport.scale` 与 canvas 实际 CSS 尺寸、devicePixelRatio。
- 框选模式:canvas 上叠加透明层监听 pointer 事件,记录 CSS 像素下的选区矩形;渲染半透明遮罩 + 边框。
- 确认选区:用离屏 canvas,把"页面源 canvas"按
  `sx = rect.left * dpr / cssToCanvasScale ...` 裁出对应像素,`canvas.toBlob('image/png')` 得到图片(精确处理 viewport.scale / dpr / CSS 缩放三层比例,保证所见即所裁)。
- 裁出的图片进入 `pendingImages`,聊天输入框上方显示缩略图,可删除;可连续框多页累加。

### 7.4 聊天

- 发送:组装消息(文本 + 待附带转写上下文引用 + 多张图片 data URI)→ 调 `chat`;订阅 `chat://chunk` 追加到最后一条助手消息。
- 消息持久化到 app 本地(图片写本地数据目录,消息存 JSON),下次打开恢复对话。
- 错误(网络、401、模型不支持图片)在消息流中明确展示。

## 8. 阶段一:生成 index.json

这是 app 的数据基础,必须先做并核对,再写 app。

- 输入:16 集 `_result.json`(含分段文字和时间戳)+ PDF 目录(章节节名与起始页)。
- 方法:为每集派一个子代理,读取该集转写稿全文(必要时分块)+ 相关章节目录,识别教授讲到各节的时间区间。判定信号:口述章节/节标题、"翻到第 X 页"、定理/概念名、话题转折。
- 输出:每集 `segments[]`,字段如第 4 节,含 confidence 与 evidence 原句。
- 汇总:脚本(或手动)合并 16 集结果 + 课本章节表 → `index.json`。
- 核对:抽查至少每集 2 个边界点,对照转写原文验证时间戳与节名;低置信度段保留并标注,不删除、不硬凑。
- 如实声明:Whisper 对数学术语/英文人名有识别错误,可能造成少量边界偏差;覆盖矩阵会显示哪些节被视频覆盖、哪些可能跳过。

## 9. TDD 测试策略

**铁律:没有失败的测试,不写生产代码。** 每个功能按 Red-Green-Refactor:先写一个失败测试、确认它因"功能缺失"而失败、写最小代码通过、再重构。

### 9.1 纯逻辑优先(覆盖最核心、最易测的部分)

这些是 app 的"大脑",必须有充分单测,不依赖 DOM/视频/PDF:

**Rust(cargo test)**
- `transcript.rs`:
  - 给定构造的 segments 列表,`time_window` 正确返回区间内文本(边界:完全在前/后、跨边界、空区间、before/after 为 0)
  - 按时间排序、忽略零时长段的行为
  - 解析一个最小 `_result.json` fixture
- `paths.rs`:
  - 合法文件名通过;含 `..`、绝对路径、非允许扩展名被拒
  - 根目录配置变更后校验仍生效
- `ccs.rs`(用临时目录 fixture,不碰真实 ~/.claude):
  - 从 `settings.json` 的 `env` 正确读出 base_url/token/model
  - 给定 cc-switch.db(用 rusqlite 在临时目录建最小表)与 currentProviderClaude UUID,正确关联出 provider name
  - env 缺失字段 / db 不存在时返回明确错误而非 panic
  - 优先级:手动覆盖开启时覆盖 ccs 值;关闭时用 ccs 值
- `llm.rs`(消息构造,不发真实网络):
  - 纯文本问题生成 Anthropic `messages`,system 正确设置
  - 带转写上下文时拼入同一条 user text
  - 带图片时生成 `{type:"image",source:{type:"base64",media_type:"image/png",data}}` content block
  - vision=false 却带图 → 返回错误
  - Anthropic SSE 解析:给定 `message_start`、若干 `content_block_delta`(text_delta)、`message_delta`、`message_stop` 事件流,按顺序产出文本块并在 stop 时结束;`event: error` 产生错误;畸形/未知事件跳过而非 panic
- `models.rs`:`pageOffset` 换算(pdfPage = bookPage + offset)的反查等辅助函数

**前端(Vitest,纯 TS)**
- `segmentQuery.ts`:
  - `segmentAt(segments, t)` 命中正确区间
  - t 恰在边界、t 早于第一个、晚于最后一个、空 segments
  - `sectionLocations` 跨集聚合正确
  - 按节查 episode 入口
- `pdfCoords.ts`:
  - 给定 viewport.scale、cssWidth、dpr,CSS 选区矩形正确换算到源 canvas 裁剪矩形
  - 缩放=1、2、非整数 dpr 下结果一致(核心回归,防止截图偏移)
- `cropCanvas.ts`:用 `node-canvas` 或轻量替身验证裁剪区域尺寸/位置(若环境装 canvas 成本高,则把坐标换算测透,裁图函数只做薄封装,以坐标单测保证正确性)。

### 9.2 组件测试(Vue Test Utils + happy-dom)

- `IndexTree`:渲染章节;点击叶子节点发出正确事件(集 id + 时间);跨集节弹菜单。
- `ChatPanel`:发送时把文本 + 附带上下文 + 图片组装进消息;收到 `chat://chunk` 事件追加文本;错误展示。
- `PdfViewer` 框选交互(用一个 stub canvas 派发 pointer 事件):进入框选模式、拖出矩形、确认后产生裁剪调用参数正确、取消则不产生。
- 视频/pdf.js 的真实渲染在 jsdom 不可用,用 stub 替代;真实渲染正确性靠手测 + 上面的纯逻辑坐标测试保证。

### 9.3 集成/端到端

- 不引入重型 E2E 框架(YAGNI)。关键集成用 Rust 集成测试:`tauri::test` 模拟调用 `load_index`、`get_transcript_window`、`get_llm_config`(用临时 HOME 下的假 ccs fixture),`chat` 用本地 mock HTTP server(返回固定 Anthropic SSE 事件流)验证流式解析与事件,**不依赖真实外部 API、不依赖真实 key、不碰真实 ~/.claude 配置**。
- 真实 LLM、真实视频/PDF 的端到端行为通过手动验收清单确认(见第 11 节)。

### 9.4 测试数据

- 用小型 fixture:`tests/fixtures/mini_result.json`(几条 segments)、`tests/fixtures/mini_index.json`(2 章 3 节 2 集)、`tests/fixtures/ccs/settings.json` + 一个用 rusqlite 临时生成的 mini `cc-switch.db`。
- 不用真实 5MB 的 result.json 跑单测,保持测试快。

### 9.5 TDD 执行顺序(与实现顺序对应)

1. `models.rs` + `segmentQuery.ts`(数据模型/查询)
2. `transcript.rs` + `paths.rs`(后端取数/安全)
3. `ccs.rs`(读 ccSwitch env/db,fixture 注入临时路径)
4. `llm.rs`(Anthropic 消息构造 + SSE 解析)
5. Rust 命令接线 + config 合并(集成测试)
6. 前端 stores + 联动逻辑(纯逻辑测试先行)
7. `pdfCoords.ts` / 框选裁剪(坐标测试先行)
8. 组件交互
9. 最后才接真实 pdf.js / video / ccSwitch 激活模型做手动验收

每一项都先写失败测试再实现。配置文件、Tauri scaffolding、依赖清单这类配置代码按 TDD 技能约定属于例外,不强制测试。

## 10. 实现阶段划分(交付顺序)

- **阶段 0**:Tauri + Vue + TS + Vitest 脚手架,跑通空窗口与测试。
- **阶段 1**:生成并核对 `index.json`(数据先行,见第 8 节)。
- **阶段 2**:后端命令(load_index / resolve_asset / get_transcript_window)+ 测试。
- **阶段 3**:三栏布局 + 索引树 + PDF 渲染 + 视频播放,点击联动(纯逻辑 TDD 先行,再接 UI)。
- **阶段 4**:跟随模式、跨集节选择、手动翻页挂起逻辑。
- **阶段 5**:ccSwitch 配置读取 + 设置页 + `chat` 文本流式(Anthropic 消息构造/SSE TDD 先行)。
- **阶段 6**:PDF 框选截图 + 多模态提问(坐标换算 TDD 先行)。
- **阶段 7**:对话持久化、错误处理打磨、手动验收。

## 11. 验收标准

- [ ] 启动应用,左侧显示课本 0~6 章完整目录,中 PDF、右视频正常加载
- [ ] 点任意节:PDF 翻到正确页(书页码与 PDF 页差 10)、视频跳到正确时间并播放
- [ ] 跨集节(如 1.1)能选择不同集入口
- [ ] 视频播放时跟随模式自动翻 PDF/高亮索引;手动翻 PDF 后不被强行拉回
- [ ] 暂停视频,聊天区显示已附带的讲解片段时间区间;提问后模型流式回答
- [ ] PDF 框选一块(题/公式)发送,视觉模型能基于图片回答;非视觉模型给出明确报错
- [ ] 应用默认显示 ccSwitch 激活模型(provider 名 + model),在 ccSwitch 切换后点"重新读取"即更新;可手动覆盖
- [ ] 所有自动化测试通过,输出无 warning
- [ ] 对话与图片在重启后恢复

## 12. 风险与如实声明

1. **Whisper 转写错误**:数学术语、英文人名(Schur/Jordan/Hermite 等)同音错字可能导致少量 segment 边界偏差。用 confidence/evidence 标注,不掩盖;阶段一抽查核对。
2. **页码偏差**:`pageOffset=10` 已核对正文起始;书末答案/索引区若有空白页可能 ±1,逐章核对而非推测。
3. **扫描版 PDF**:v1 不 OCR,答疑基于转写讲解 + 截图,不基于课本文字层——这是已确认的取舍。
4. **模型视觉能力(不确定项,如实标注)**:当前 ccSwitch 激活模型为火山方舟 `ark-code-latest`(Anthropic 协议端点 `ark.cn-beijing.volces.com/api/coding`)。该 coding 套餐底层含 Doubao-Seed-Code,标称支持视觉,但**未找到官方文档明确证实 `ark-code-latest` 在 Anthropic `/v1/messages` 端点上接受 image content block**。因此:app 支持发送图片;若接口返回不支持,明确提示用户在 ccSwitch 切到已知支持视觉的模型(或手动覆盖配置),不臆测、不静默失败。
5. **ccSwitch 数据格式是实现细节,可能随版本变化**:已核实本机 2026-08-07 的 schema(`providers`、`settings.json` 的 `currentProviderClaude`、`~/.claude/settings.json` env)。`ccs.rs` 对缺失字段/文件做容错;解析失败时回退到让用户手动配置,不崩溃。
6. **大文件性能**:16 个 MP4 每个约 350MB,通过 Tauri asset 协议原生 Range 处理,不整文件载入内存;转写稿(每个约 2MB JSON)按需读取窗口,不全量驻留前端。
7. **非 git 仓库**:当前目录未初始化 git。代码与文档写文件,但不擅自 `git init`;如需版本控制由用户决定。

## 13. 待用户确认/提供

- 是否需要 `git init`(默认不做)
- LLM 默认零配置(跟随 ccSwitch);仅当需用与 Claude Code 不同的模型时才在设置里手动覆盖
