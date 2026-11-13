# 视频截图 → 公式推导识别 → 「推导」标签页

状态：设计稿（待实现）
日期：2026-11-13
相关文件：`app/src/App.vue`、`app/src/components/VideoPlayer.vue`、`app/src/components/ChatPanel.vue`、
`app/src/lib/renderMarkdown.ts`、`app/src-tauri/src/llm.rs`、`app/src-tauri/src/commands.rs`、
`app/src-tauri/src/store.rs`

## 1. 目标

播放课程视频时，点一次「📷 截取当前帧」，系统自动认出这一帧里的内容——尤其是**公式与推导过程**——转成可读的 LaTeX 推导，并放进一个新的「推导」标签页，按时间累积。

要解决的问题：老师板书/PPT 上的推导往往一闪而过，暂停截图后还要自己抄；字幕只有口语（"所以这一步等于…"），看不到公式。截图识别把"画面里的推导"变成可复制、可回看的结构化文本。

### 非目标

- 不做整段视频的自动推导抽取（那是离线批处理，另立需求）。
- 不做公式的符号计算/验证（不判断推导对错，只做识别与排版）。
- 不替代字幕：字幕是语音，推导是画面。
- 不做多模态问答本身的改造（沿用现有聊天）。

## 2. 交互流程

```
播放中 → [📷 截取当前帧]
   │
   ├─ 立即：中间栏切到「推导」tab，插入一张"识别中…"骨架卡片
   │        （缩略图 + 当前时间点 + 所属讲义）
   │
   ├─ 后端 1–3s：截图 → 视觉模型 → 结构化 JSON
   │
   ├─ 成功：卡片变为
   │        ┌───────────────────────────────────────┐
   │        │ [缩略图]  切比雪夫不等式证明        │
   │        │           §Section 6 · 12:34 · p.4     │
   │        │ ① 设 X 的期望为 μ，方差为 σ²          │
   │        │    E[(X-μ)²] = σ²            [LaTeX]  │
   │        │ ② 由马尔可夫不等式 …                  │
   │        │ 结论：P(|X-μ| ≥ ε) ≤ σ²/ε²             │
   │        │ [复制 LaTeX] [复制 Markdown] [跳回视频] │
   │        └───────────────────────────────────────┘
   │
   └─ 失败：卡片显示原因 + [重试]，原图仍可见
```

关键点：

1. **识别是"截图"的默认后续动作**，不需要额外点按钮；但可在设置里关掉自动识别（关掉后回到现在的"加入聊天队列"行为）。
2. 截图仍然会进入聊天的待发图片队列（保留现有能力），两件事互不影响。
3. 同一帧重复截图走缓存，不再调用模型。

## 3. 标签页放在哪里

现状：左「章节树」/ 中「PDF」/ 右「视频」/ 下「聊天」，没有 tab 机制。

| 方案 | 做法 | 优点 | 缺点 |
|---|---|---|---|
| **A（推荐）** | 中间栏顶部加 tab：「教材」/「推导」 | 与 PDF 同属"阅读资料"，宽度足够放公式；不压缩视频 | 不能边看视频边看推导（但视频在右侧仍在播放） |
| B | 右侧视频栏下方抽屉 | 与视频同屏 | 视频区已经偏窄，抽屉会把画面压得更小 |
| C | 底部聊天栏加 tab | 与追问天然在一起 | 聊天区高度有限，长推导要滚动 |

选 A：中间栏本来就是"资料阅读区"，推导卡片和教材页是同类内容；实现上只需一个 tab 条 + 两个面板切换（`v-show` 保留 PDF 状态，避免切回时重新渲染）。

## 4. 数据模型

SQLite 升到 `SCHEMA_VERSION = 8`，新增：

```sql
CREATE TABLE derivations (
  id          TEXT PRIMARY KEY,        -- uuid v4
  course_id   TEXT NOT NULL,
  episode_id  TEXT NOT NULL,
  video_time  REAL NOT NULL,           -- 截图时刻（秒）
  section     TEXT,                    -- 推理：当前 segment 的 section 号，可空
  pdf_page    INTEGER,                 -- 推理：当前 segment 的 pdfPage，可空
  image_path  TEXT NOT NULL,           -- 相对课程目录：data/derivations/<id>.png
  title       TEXT NOT NULL,
  summary     TEXT NOT NULL,
  steps_json  TEXT NOT NULL,           -- [{text, latex}]
  symbols_json TEXT NOT NULL,          -- [{name, meaning}]
  result      TEXT NOT NULL,           -- 结论（可为空串）
  confidence  TEXT NOT NULL,           -- high | medium | low
  model       TEXT NOT NULL,           -- 产生它的模型 id
  created_at  INTEGER NOT NULL
);
CREATE INDEX idx_derivations_course ON derivations(course_id, created_at DESC);
```

- 图片按**课程目录**存放（`<course>/data/derivations/`），课程包自包含；`docs/course-package.md` 补一节说明。
- 删除课程不删推导（与视频一致，只从 library 移除）。
- 同画面缓存键：`sha256(png bytes)`；命中时直接返回已有记录（不新增行），并在卡片上标「已识别过」。

## 5. 后端接口

### 5.1 命令

```rust
#[tauri::command]
pub async fn analyze_frame(
    app: AppHandle,
    state: State<'_, AppState>,
    course_id: String,
    episode_id: String,
    video_time: f64,
    image_base64: String,   // PNG
) -> Result<Derivation, String>;

#[tauri::command]
pub fn list_derivations(state: State<'_, AppState>, course_id: String, limit: Option<u32>)
    -> Result<Vec<Derivation>, String>;

#[tauri::command]
pub fn delete_derivation(state: State<'_, AppState>, id: String) -> Result<(), String>;
```

- `analyze_frame` 校验 `course_id` 是当前课程；找 `Episode` 校验 `episode_id` 存在；从 segment 推出 `section` / `pdf_page`。
- 取 `chat_endpoint()`：若 `vision == false` → `Err("当前模型不支持图片识别，请在模型选择里换一个支持视觉的模型")`（用户已有 ModelPicker）。
- 串行化：`AppState` 加 `analysis_busy: AtomicBool`，重复进入返回 `Err("上一帧还在识别中")`。
- 图片：解码 base64 → 写 `<course>/data/derivations/<id>.png`（限制 ≤ 4 MB）。
- 失败不写库、保留临时图供重试（重试时前端重发同一 base64，简单）。

### 5.2 提示词（新常量 `DERIVATION_PROMPT`）

要求模型：

1. **只转录画面中真实可见的内容**；看不清的符号写 `?`，不要猜。
2. 公式一律 LaTeX：行内 `$...$`，多行对齐用 `\begin{aligned}...\end{aligned}`；不要用代码块包 JSON。
3. 按画面上的顺序给步骤；每步 `text` 是"这一步在做什么"的中文说明，`latex` 是该步的公式（可空）。
4. 若画面只是标题/文字而无推导，`steps` 可为空、`summary` 描述画面内容。
5. 输出严格 JSON（schema 见下），不要前后缀文字。

```json
{
  "title": "切比雪夫不等式的证明",
  "summary": "用马尔可夫不等式推出切比雪夫不等式",
  "steps": [
    {"text": "对非负随机变量 (X-μ)² 用马尔可夫不等式", "latex": "P((X-\\mu)^2 \\ge \\varepsilon^2) \\le \\frac{E[(X-\\mu)^2]}{\\varepsilon^2}"},
    {"text": "代入方差定义", "latex": "= \\frac{\\sigma^2}{\\varepsilon^2}"}
  ],
  "symbols": [{"name": "\\mu", "meaning": "X 的期望"}, {"name": "\\sigma^2", "meaning": "X 的方差"}],
  "result": "P(|X-\\mu| \\ge \\varepsilon) \\le \\frac{\\sigma^2}{\\varepsilon^2}",
  "confidence": "high"
}
```

解析：新增纯函数 `pub fn parse_derivation(raw: &str) -> Result<DerivationDraft, String>`（找首个 `{` 到最后一个 `}`，容忍代码围栏；`steps`/`symbols` 缺失时补空数组；`confidence` 非法时置 `medium`），单测覆盖：正常、带代码围栏、缺字段、非 JSON。

### 5.3 用量与成本

复用 `llm::complete_with_images`（已有，非流式）。可选：从响应的 `usage` 记录 token 到 `meta`，用于估算成本；第一版不强制。

## 6. 前端

### 6.1 状态

```ts
// app/src/stores/derivations.ts
interface DerivationStep { text: string; latex: string }
interface Derivation {
  id: string; courseId: string; episodeId: string; videoTime: number;
  section?: string; pdfPage?: number; imagePath: string;
  title: string; summary: string; steps: DerivationStep[];
  symbols: { name: string; meaning: string }[]; result: string;
  confidence: "high" | "medium" | "low"; model: string; createdAt: number;
}

useDerivationsStore(): {
  items: Derivation[];          // 当前课程，按 createdAt 倒序
  pending: PendingCard | null;  // 识别中的骨架
  error: string | null;
  load(courseId): Promise<void>;
  analyze({ episodeId, videoTime, imageBase64 }): Promise<Derivation | null>;
  remove(id): Promise<void>;
}
```

### 6.2 组件

- `DerivationPanel.vue`：tab 内容；空态「播放到有推导的地方，点 📷 截取当前帧」；列表渲染 `DerivationCard`；按讲分组（可折叠）。
- `DerivationCard.vue`：缩略图（点击放大）、标题、`§section · mm:ss · p.N` chip（点击 `linkage.jumpTo` 跳回该秒/页）、步骤列表（`renderMarkdown` 渲染 `text` + 公式行）、符号表、结论、置信度标签、操作按钮 `data-action`：`copy-latex`、`copy-markdown`、`jump`、`ask`、`delete`。
- `App.vue` 中间栏：

```vue
<div class="pane center">
  <div class="pane-tabs">
    <button data-tab="pdf" :class="{active: centerTab==='pdf'}">教材</button>
    <button data-tab="derivations" :class="{active: centerTab==='derivations'}">
      推导 <span v-if="derivations.items.length">{{ derivations.items.length }}</span>
    </button>
  </div>
  <PdfViewer v-show="centerTab==='pdf'" ... />
  <DerivationPanel v-show="centerTab==='derivations'" ref="derivationPanelRef" />
</div>
```

- `captureVideoFrame()` 改为：

```ts
const blob = await player.captureFrame();
const dataBase64 = await blobToBase64(blob);
chat.addPendingImage({ mediaType: "image/png", dataBase64 });   // 保留旧行为
if (autoAnalyze.value) {
  centerTab.value = "derivations";
  void derivations.analyze({ episodeId: linkage.currentEpisodeId!, videoTime: player.currentTime, imageBase64: dataBase64 });
}
```

- 「追问」：把该卡片拼成一段引用（标题 + 步骤 LaTeX + 结论），作为用户消息前缀发给聊天，例如 `关于这张截图里的推导：…\n\n为什么第 2 步成立？`——不新增后端接口，复用现有 chat。

### 6.3 渲染

复用 `renderMarkdown`（markdown-it + KaTeX 已装）。步骤的 `latex` 若不含 `$`，前端包成 `$$…$$` 再渲染，保证与聊天一致的观感。

## 7. 成本与性能

| 项 | 估算 |
|---|---|
| 单帧输入 | 1280×720 PNG ≈ 1.0–1.6k tokens |
| 输出 | 400–1200 tokens |
| 延迟 | DeepSeek/GLM 视觉 1–3s；M3 慢一些 |
| 单次成本 | 约 ¥0.01–0.03（随 provider） |
| 一节课 20 次截图 | < ¥1 |

缓存 + 串行队列把重复成本压到最低。

## 8. 分期

**P1（核心闭环，建议先做）**
- schema v8 + `derivations` CRUD；`parse_derivation` + prompt；`analyze_frame` / `list_derivations` / `delete_derivation`
- 中间栏 tab + `DerivationPanel` / `DerivationCard`；截图触发识别；错误态与重试
- 测试：Rust（解析、DB 往返、非视觉模型报错、缓存命中）、前端（store.analyze 成功/失败、卡片渲染、tab 切换）

**P2（好用）**
- 追问按钮、复制 Markdown、按讲分组折叠、推导条数徽章
- 设置项：自动识别开关、截帧分辨率（当前视频原始帧 / 放大 1.5×）
- 与字幕联动：卡片显示该时刻的 2 句字幕上下文

**P3（进阶）**
- 连续截图自动合并成一条推导（时间相邻 + 标题相似）
- 整章推导大纲导出 Markdown / PDF
- 对低置信度卡片提供「编辑 LaTeX 后重渲染」

## 9. 测试计划

Rust：
- `parse_derivation`：正常 JSON、代码围栏、缺 steps/symbols、非法 JSON、confidence 归一
- `analyze_frame`（mock HTTP，参考现有 `spawn_mock_json_server`）：成功入库、图片落盘、section/pdfPage 推理正确
- 非视觉模型 → 明确错误；并发第二次 → 忙错误
- `list_derivations` 按课程过滤、倒序、limit

前端：
- store：analyze 成功插入、失败设置 error、remove 后列表更新
- `DerivationCard`：标题/时间/步骤渲染、跳转按钮调用 linkage、错误卡片显示重试
- `App.vue`：截图后切 tab + 调用 analyze（mock player 与 store）

## 10. 风险与对策

| 风险 | 对策 |
|---|---|
| 视觉模型认错下标/符号（小字、手写） | 原图并排可点开对照；显示置信度；P3 支持编辑 LaTeX |
| 端点不支持图片 | 明确报错 + 引导到 ModelPicker；catalog 已标 vision |
| 截图太糊 | 用视频原始分辨率截图；提示"视频放大到全屏再截" |
| 推导与教材页码错位 | 页码来自当前 segment（与左侧树同源），不是模型猜的 |
| 存储增长 | PNG 体积小（~100–300KB/张），只存截图区域；提供单条删除 |
| 隐私 | 图片会发送到所选模型提供方；在设置里注明，用户可关自动识别 |

## 11. 验收标准

1. 播放任意一讲，点「截取当前帧」→ 中间栏自动切到「推导」，2–4 秒内出现结构化卡片，公式用 KaTeX 正常渲染。
2. 卡片的时间/页码 chip 点击后视频跳到对应秒、PDF 跳到对应页。
3. 同一帧再截一次不产生重复请求（缓存命中，提示已识别）。
4. 切换到不支持视觉的模型时给出一句可读的错误，不崩溃。
5. 卡片「复制 LaTeX」「复制 Markdown」内容可直接粘贴到别处渲染。
6. 重启 app 后推导仍在（按课程隔离）。
7. `cargo test` / `npx vitest run` / `npm run build` 全绿。
