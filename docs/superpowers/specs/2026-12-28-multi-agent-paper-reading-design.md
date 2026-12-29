# MatrixStudy 论文专题多智能体协同研读设计

状态：设计稿（2026-12-28），待评审；本文不含实现承诺。
范围：本地「论文专题」阅读场景（`PaperNotebooks.vue` + `app/src-tauri`）。NotebookLM 远端知识库不在本设计内。
相关设计：[专题文献库](2026-12-06-paper-notebooks.md)、[统一上下文内核](2026-12-24-context-refactor.md)、[记忆与 Studio](2026-12-22-memory-studio-backlog.md)。

## 1. 目标与边界

**要解决的事**：一个专题里通常有 10–70 篇论文。用户想让每篇论文都被认真细读，同时得到一个跨论文的对比、共识、分歧与缺口，并最终产出可读报告。现在只有一个研究 Agent 按需翻几篇、共享一个上下文窗口，无法保证每篇都读到，也没法并行。

**做法**：把「一次深入的问答」拆成有界的三段流水线（Map-Reduce）：

1. **总控智能体**：和用户交互、把任务拆到每篇论文、等待与重试、汇总结果；只读每篇的结构化摘要（digest），不读全文。
2. **细读智能体 × N**：每篇论文一个，只读这一篇原文，产出结构化摘要和可核对证据引文。
3. **报告智能体**：只读汇总结果和已验证的证据表，按模板写报告。

**明确不做（v1）**：
- 不做自由对话式 agent 群聊、agent 互相调用、无限自治循环；
- 不做自动后台守护、不做自动恢复未完成运行（重启只标记中断，用户手动重跑，已完成 digest 可保留复用）；
- 不给细读智能体新增 MCP/联网工具（避免 N 个并发 Agent 各自触网不可控）；不放宽来源权限；
- 不复用现有单轮对话 `run_turn` 的上下文历史来喂每个 Agent（每个 Agent 是独立上下文）。

**硬约束**（沿用现有项目规则）：Rust/Tauri/Vue、SQLite 权威数据、`#[serde(default)]` 向后兼容、新命令独立于旧路径不回归、TDD 先行、中文界面与文档。

## 2. 为什么不是让现有研究 Agent 直接读

现有 `agent::answer_with_images` 是「一个问题 + 多个 source 的工具循环」。对 1–3 篇有效，对 N 篇存在四个问题：

| 问题 | 现有路径 | 本设计 |
| --- | --- | --- |
| 覆盖不可控 | 模型决定翻哪篇，可能漏读 | 每篇固定派发一个任务，覆盖率可量化 |
| 上下文稀释 | 全部论文共享一个窗口 | 每篇独立上下文，只把结构化 digest 带回 |
| 串行与失败耦合 | 单循环、单点失败 | 并行 fan-out，单篇失败不阻塞其它 |
| 审计链弱 | 回答里的引用靠事后提取 | 每条结论带原文引文 + 页码，落库前逐条原文校验 |

同时尽量**复用现有零件**而不是另造一套：
- `agent.rs` 的 `Toolbox`/`ToolSource`/`tool_defs`（`paper_outline`、`search_passages`、`read_section`、`search_readings`、`load_skill`）已有工具循环和上下文预算；
- `context.rs` 统一内核（token 估算、窗口/预算规划、溢出缩减重试）；
- `llm.rs` 的 `messages_with_tools`/`complete`/`complete_streaming`；
- `studio.rs::create` + `StudioArtifact` 保存报告；`NoteReader` 展示；
- `paper_notebooks.rs` 的 `PaperNotebook`/`Evidence` 与 `relevant_notes`；
- `research_history.rs` 的检查点与事件模式（但新路径用独立表与事件）。

## 3. 角色

```
                 ┌──────────── 用户 ────────────┐
                 │ 提问 / 确认计划 / 追问 / 生成报告 │
                 └──────────────┬───────────────┘
                                │
                    ┌───────────▼────────────┐
                    │ 总控 Coordinator        │
                    │  规划 / 派发 / 重试 / 汇总 │  ← 只读论文目录 + digest(JSON)
                    └───┬───────┬───────┬────┘
               派发   │       │       │       ┌───────────────────────┐
                  ┌───▼───┐┌──▼────┐┌─▼─────┐ │ 报告 Reporter          │
                  │细读 A ││细读 B  ││细读 C  │◄┤ 只读汇总+已验证证据表  │
                  │(论文) ││(论文)  ││(论文)  │ │ → Markdown / HTML      │
                  └───────┘└───────┘└───────┘ └───────────┬───────────┘
              每篇：独立上下文、只读单篇原文、输出 JSON       │
                                                ┌──────────▼───────────┐
                                                │ StudioArtifact + 阅读器 │
                                                └───────────────────────┘
```

| 角色 | 职责 | 输入 | 输出 | 可用工具（v1） |
| --- | --- | --- | --- | --- |
| 总控 | 理解任务、生成/修订每篇细读任务、派发、等待/重试、校验证据、生成汇总、对用户作答、把汇总交给报告 | 用户问题、专题目录（标题/作者/摘要片段）、专题笔记、本轮各篇 digest、`TeamSynthesis`（后续轮） | `TeamPlan`、`TeamSynthesis`、用户回复 | 无工具；只读结构化数据 |
| 细读 A…N | 单篇精读，回答分配的问题，给出带证据的结论 | 论文原文（仅此篇）+ 1 个 `PaperTaskSpec` | `PaperDigest`（JSON） | 现有本地阅读工具，限定 source=该篇；默认加载 `nature-paper-xray` 技能；禁用 MCP、禁用长期记忆写入 |
| 报告 | 把汇总与证据整理成可读报告 | `TeamSynthesis` + 已验证证据表 + 报告模板（沿用 `buildReportPrompt` 的模板与 `interactive/document` 两种格式） | `ReportDraft`（Markdown 或自包含 HTML） | 无工具；不读论文原文 |

**用户只和总控交互**。内部 Agent 的消息不直接暴露给用户；界面展示每篇的状态与可展开步骤（沿用 `AgentStep` 的展示方式）。

## 4. 流程与状态机

```mermaid
stateDiagram-v2
    [*] --> planning: 用户发起（选题 + 问题）
    planning --> awaiting_plan: 需要确认计划（可跳过）
    awaiting_plan --> reading: 用户确认/编辑后开始
    planning --> reading: 不等确认/自动开始
    reading --> synthesizing: 所有任务终态且至少一篇成功
    reading --> failed: 全部失败
    synthesizing --> ready: 汇总完成（等用户看/追问）
    ready --> reading: 用户追问触发二次派发（指定论文）
    ready --> reporting: 用户点「生成报告」
    reporting --> completed: 报告保存为 Studio 产物
    planning --> cancelled
    reading --> cancelled
    synthesizing --> cancelled
    reporting --> cancelled
```

- 运行态 `TeamRunStatus`：`planning | awaiting_plan | reading | synthesizing | ready | reporting | completed | failed | cancelled`。
- 任务态 `TeamTaskStatus`：`queued | running | completed | failed | skipped`。
- 进入 `reading` 后每篇一个任务并发执行，上限 `MAX_CONCURRENCY`（默认 3，可配 1–4）。
- 至少一篇成功即进入 `synthesizing`；未完成/失败的论文写进 `coverage`，报告必须显式标注缺口。
- **幂等与重入**：每个任务写自己的行；run 状态流转用一次短事务，避免长事务锁库。
- **重启恢复**：启动/首次读取时把 `planning/awaiting_plan/reading/synthesizing/reporting` 的旧 run 标为 `failed`（`error = "应用退出，运行中断"`）或新增 `interrupted` 状态；已完成任务与 digest 保留，可「复用已完成结果重新汇总」。
- **取消**：`cancel_team_run(run_id)` 置该 run 的取消标记；细读循环与阶段交界检查；在途请求直接被 future 丢弃；已完成任务的 digest 保留，run 最终态 `cancelled`。取消是整轮级（v1 不支持单独取消某篇）。
- 追问：
  - 轻量追问：总控直接基于 `TeamSynthesis` + digest 回答，不发新任务；
  - 需要新证据：总控生成针对某些论文的新 `PaperTaskSpec`（第二轮），完成后重新汇总；用户可编辑要补派的论文。
- 报告：
  - 默认由用户点「生成报告」触发（避免额外花费）；
  - `options.autoReport = true` 时汇总完成自动进入 `reporting`；
  - v1 复用现有报告模板弹窗（格式 `interactive`/`document`，模板 `学习概览` 等），提示词沿用 `buildReportPrompt` 的模板描述与输出规则，但输入换成 `TeamSynthesis` + 证据表。

## 5. 数据契约（Agent 间只走 JSON）

所有 Agent 之间的通信是结构化 JSON；不用自由文本互发。解析规则：去代码围栏 → 提取第一个平衡 `{...}` → 失败则让同一 Agent 做一次「仅修复为合法 JSON」的重试 → 仍失败标记任务失败并保存原文片段（不阻塞其它任务）。

### 5.1 请求与计划

```jsonc
// TeamRequest（前端 → 后端）
{
  "notebookId": "g-2",
  "sourceIds": ["paper-1", "paper-2"],
  "question": "这批论文在信道建模上有哪些共同假设和分歧？",
  "mode": "compare",                 // 复用 ResearchMode
  "options": {
    "autoStart": false,              // true = 不等确认直接开始
    "autoReport": false,
    "concurrency": 3,
    "reportFormat": "document",      // 可选；不填时用户点生成报告时再选
    "reportTemplate": { "name": "学习概览", "description": "..." }
  }
}

// TeamPlan（总控 → 后端/前端）
{
  "summary": "本轮要比较 3 篇论文的信道建模假设与求解方法差异。",
  "tasks": [
    {
      "paperId": "paper-1",
      "title": "Multi-circuit learning ...",
      "focus": "提取论文的噪声模型假设与训练目标",
      "questions": [
        "其可微分噪声模型与物理噪声演化的关系是什么？",
        "可辨识性结论依赖哪些假设？"
      ]
    }
  ],
  "skipped": [ { "paperId": "paper-x", "reason": "标题/摘要与问题无关" } ]
}
```

总控规划输入只给**目录级信息**：专题标题/说明、论文标题/作者/摘要前 ~300 字（如可获得）、用户问题、专题笔记摘要。不要把全文塞给总控。

- `tasks` 每篇 ≤ 4 个问题、`focus` 1–2 句；`skipped` 需给理由（用户可在确认界面把 skipped 的论文加回来）。
- 规划输出上游失败时：总控走「每篇通用任务」兜底（`focus = 用户问题原文`），并告知用户规划降级。

### 5.2 单篇细读结果（核心校验对象）

```jsonc
// PaperDigest（细读 Agent → 后端，校验后进总控）
{
  "paperId": "paper-1",
  "title": "Multi-circuit learning ...",
  "oneLine": "提出用可微分的多电路噪声模型结合 Fisher 信息辨识噪声参数。",
  "researchQuestion": "…",
  "method": "…",                       // 1–3 句
  "findings": [
    {
      "claim": "多电路模型在 10 比特下预测误差低于单电路模型 1/7。",
      "evidence": [
        {
          "quote": "…≤200 字原文…",
          "page": 3,                   // 可选
          "section": "III-A Experimental setup", // 可选
          "kind": "result"             // definition | assumption | result | limitation | method
        }
      ],
      "confidence": "high"             // high | medium | low
    }
  ],
  "assumptions": ["…"],
  "limitations": ["…"],
  "unanswered": ["任务里问但本文没找到的问题（可空）"]
}
```

**证据校验（提交前强制）**：
- 每条 `quote` 在论文的 chunks 文本中做归一化（压缩空白、统一破折号/引号）后的子串匹配；能匹配则记录命中的 chunk 的 page/section；不匹配则标记 `verified=false` 并从报告中剔除（保留在 digest 供用户看，但明确标注未验证）。
- 不匹配率高的论文（例如 >50% 的证据未通过）标记该任务 `failed` 原因「引文无法核对」，不进入汇总（或降级为低置信度并在 coverage 说明——默认失败更安全）。
- 展示给总控的 digest 是文档作者版本：`oneLine`、`findings`（claim + 已验证 evidence 索引）、`assumptions`、`limitations`、`unanswered`，总量受限（约 1500–2500 字/篇）。

### 5.3 汇总

```jsonc
// TeamSynthesis
{
  "overview": "3 篇论文围绕…，共同假设是…；主要分歧在…",
  "methodComparison": [
    { "dimension": "噪声模型", "values": { "paper-1": "…", "paper-2": "…", "paper-3": "…" } }
  ],
  "consensus": [ { "point": "…", "paperIds": ["paper-1", "paper-2"], "evidenceRefs": ["paper-1#0", "paper-2#1"] } ],
  "conflicts": [
    { "topic": "…", "positions": [ { "paperIds": ["paper-1"], "claim": "…", "evidenceRefs": ["paper-1#2"] },
                                    { "paperIds": ["paper-2"], "claim": "…", "evidenceRefs": ["paper-2#0"] } ] }
  ],
  "gaps": [ "…" ],
  "readingPath": [ { "paperId": "paper-1", "why": "…", "order": 1 } ],
  "coverage": { "total": 3, "completed": 2, "failed": ["paper-3"], "skipped": ["paper-x"] }
}
```

- `evidenceRefs` 使用 `pageId#findingIndex` 形式引用已验证证据，报告里可展开成原文引文。
- 输入超预算时：按每篇截断 `findings`（保留 claim 与 1 条证据）→ 减少 `methodComparison` 列 → 必要时只保留每篇 digest 的 `oneLine`/`limitations`，并在 `coverage.truncated` 记录；超多篇（> `MAX_SINGLE_PASS_PAPERS`，建议 12）走分层汇总：先每 6 篇合成 partial synthesis，再 reduce。
- 汇总与证据编号由后端组装进提示词；报告阶段不允许引用 `evidenceRefs` 之外的证据。

### 5.4 报告

```jsonc
// ReportDraft
{ "title": "…", "kind": "report" | "html", "content": "Markdown 或自包含 HTML" }
```

- 沿用现有 `buildReportPrompt` 的模板插槽与输出格式规则（`document` → 结构化 Markdown，`interactive` → 自包含 HTML，只能使用给定的 `TeamSynthesis` 与已验证证据，缺失处标 `【证据不足】` 或写入局限节）。
- 报告保存为 `StudioArtifact`：`notebook_id = 专题 id`、`kind = "report"|"html"`、`source_ids = 实际参与并成功的论文 id`、`prompt = 用户问题`、`content = 报告正文`；前端在 `NoteReader`/Studio 面板展示，报告所在 run 记录 `report_artifact_id`。
- 校验：不完整 HTML 拒绝保存（沿用现有错误提示），允许用户重试。

### 5.5 进度事件

`team-progress` 事件（与 `research-progress` 分开，避免现有监听器误收）：

```jsonc
{
  "runId": "…",
  "stage": "planning|reading|synthesizing|reporting|done|error",
  "done": 1, "total": 3,
  "task": {
    "id": "…", "paperId": "…", "title": "…", "status": "queued|running|completed|failed|skipped",
    "step": { "kind": "tool|think|text", "name": "search_passages", "summary": "…" } // 可选
  },
  "error": "…" // 可选
}
```

前端用 `get_team_run(runId)` 在重连/刷新时拉全量；事件只带增量。

## 6. 存储设计（SQLite，独立表）

在 `app/src-tauri/src/store.rs` 的 schema 初始化里新增（`SCHEMA_VERSION` 递增，`CREATE TABLE IF NOT EXISTS`）：

```sql
CREATE TABLE IF NOT EXISTS team_runs (
  id TEXT PRIMARY KEY,
  notebook_id TEXT NOT NULL,
  question TEXT NOT NULL,
  source_ids TEXT NOT NULL DEFAULT '[]',   -- JSON
  options TEXT NOT NULL DEFAULT '{}',      -- JSON
  status TEXT NOT NULL,
  plan TEXT,                               -- JSON TeamPlan
  synthesis TEXT,                          -- JSON TeamSynthesis
  report_artifact_id TEXT,
  error TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_team_runs_notebook ON team_runs(notebook_id, updated_at);

CREATE TABLE IF NOT EXISTS team_tasks (
  id TEXT PRIMARY KEY,                     -- run_id + ":" + paper_id（或在轮次后加序号）
  run_id TEXT NOT NULL,
  paper_id TEXT NOT NULL,
  title TEXT,
  spec TEXT NOT NULL,                      -- JSON PaperTaskSpec
  status TEXT NOT NULL,
  digest TEXT,                             -- JSON PaperDigest（含 verified 标记）
  steps TEXT NOT NULL DEFAULT '[]',        -- JSON AgentStep[]
  error TEXT,
  attempts INTEGER NOT NULL DEFAULT 0,
  started_at INTEGER,
  finished_at INTEGER,
  updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_team_tasks_run ON team_tasks(run_id);
```

- 权限/归属：`team_runs.source_ids` 与任务 `paper_id` 都必须属于对应专题的 `paper_notebooks.sources`，否则拒绝。
- 不写 `research_conversations`/`messages`，不污染现有研究历史；需要时另给「转存为专题笔记」动作（把选中的 finding 作为 `Evidence` 写入 `paper_notebooks.notes`，带 `source_id`、page、citations）。
- 所有新字段读写都提供默认值；旧库无需迁移数据。
- 并发：每个任务完成后在短事务里 `UPDATE team_tasks`；run 状态由编排任务串行更新；WAL + 每次新连接（沿用 `AppState::open_store()`）。

## 7. 后端实现接入点

### 7.1 新模块 `app/src-tauri/src/team.rs`（建议 600–900 行）

职责：
- 数据结构与 serde 契约（`TeamRequest/TeamPlan/PaperDigest/TeamSynthesis/ReportDraft/TeamRunView/TeamProgress`）；
- 提示词常量（`PLAN_SYSTEM`、`SYNTHESIS_SYSTEM`、`REPORT_SYSTEM`、`READER_ROLE_PROMPT`）与 JSON 解析/修复；
- 证据校验（对论文 chunks 做归一化子串匹配，产出 `verified` 与 page/section）；
- 状态机编排：`plan` → fan-out → `synthesize` →（可选）`report`；并发上限与取消；
- 可注入的 reader 函数以便单测不调真实模型（见 §11）：
  ```rust
  // 抽象：测试里注入返回固定 JSON 的 stub；生产走 agent 的细读入口
  type ReaderFn<'a> = &'a (dyn Fn(PaperTaskSpec, /*cancel*/ Arc<AtomicBool>, &'a (dyn Fn(&AgentStep) + Send + Sync)) -> Pin<Box<dyn Future<Output = Result<PaperDigest, String>> + Send + 'a>> + Send + Sync);
  ```
- 命令：
  - `start_team_run(state, request) -> TeamRunView`（幂等：请求携带可选 `runId`，重入时若 run 已存在且非终态则继续/返回）；
  - `get_team_run(state, run_id) -> TeamRunView`；
  - `list_team_runs(state, notebook_id: Option<String>) -> Vec<TeamRunSummary>`；
  - `cancel_team_run(state, run_id)`；
  - `generate_team_report(state, run_id, options: ReportOptions) -> StudioArtifact`；
  - 可选 P4：`ask_team(state, run_id, question) -> TeamRunView`（总控追问/二次派发）。
- 事件：`app.emit("team-progress", payload)`（`AppHandle::emit`；`team.rs` 里传 `on_progress: &(dyn Fn(TeamProgress) + Send + Sync)` 保持可测）。
- 端点与 failover：复用 `state.chat_endpoint()`（标题栏选择优先；现有各调用方各自拿 `ChatEndpoint`）；模型/协议由现有配置决定；v1 不引入额外 failover 层，短时网络错误（reqwest 错误/5xx）自动重试 1 次。

### 7.2 `app/src-tauri/src/agent.rs`：增加受控的细读入口

不改变 `answer_with_images`/`answer` 行为（旧测试全部保留）。新增一个共享实现入口或包装：

```rust
pub(crate) struct AgentRole {
    pub name: &'static str,              // "paper-reader"
    pub system_extra: &'static str,       // reader 角色提示 + JSON 输出契约
    pub allow_mcp: bool,                  // reader = false
    pub allow_memory_write: bool,         // reader = false
    pub max_steps: usize,                 // reader = 8
    pub output_mode: OutputMode,          // Text | Json
}
```

具体实现建议（最小侵入）：
- 把现有 `answer_with_images` 主体抽成 `run_agent(...) -> Result<AgentOutcome, AgentFailure>`，原 `answer_with_images` 用默认角色调用（`allow_mcp` 按配置有无 MCP 工具决定，`max_steps` 用 `run_step_budget`，`output_mode=Text`）；
- `run_agent` 内：
  - 系统提示 = 现有 `SYSTEM`/模式提示/工具说明 + `role.system_extra`（仅 reader 非空）；
  - `tools_now` 过滤：`role.allow_mcp == false` 时去掉 `mcp_discover`/`mcp_call`；`allow_memory_write == false` 已有 `save_memory` 过滤；
  - 工具仍由 `source_ids` 限制（reader 传 `vec![paper_id]`），天然只能读该篇；
  - 结束条件：调用方传入的 `max_steps` 覆盖 `run_step_budget`；`output_mode=Json` 时在最终答案上要求仅输出 JSON（实际给模型的指令在 `role.system_extra`）；若模型仍输出文本，走 `team.rs` 的修复重试（再发一次「只输出 JSON」的短消息，或者让 `team.rs` 单独发 repair 请求）。
- 默认技能：reader 的 `task.spec` 里 `skill = Some("nature-paper-xray")`（用户可在任务卡上换技能；总控不加载技能）。
- 取消：给 `run_agent` 增加可选 `cancel: Option<Arc<AtomicBool>>`（现有 `answer_with_images` 传 `None`，循环里保留 `state.is_research_cancelled()`；`team` 传入 run 级 token，循环每步检查 `cancel.load(Ordering::Relaxed)` 与全局取消任一为真）。
- 进度：沿用 `on_step` 回调，把 `AgentStep` 转成 `TeamProgress.task.step`；每步节流或在 `team.rs` 里逐条 emit。
- 预算：`context.rs` 已接入 Agent 循环（针对当前端点窗口）；reader 每篇只带单篇 chunks 的 `search_passages` 结果，不应内联全文。若 context 内核需要为 reader 场景指定更小输入目标，可在调用前用 `context` 的现有配置或仅靠工具循环默认预算（建议 v1 沿用研究场景预算）。

### 7.3 `app/src-tauri/src/lib.rs`

- `mod team;`
- `invoke_handler` 注册 `team::start_team_run`、`team::get_team_run`、`team::list_team_runs`、`team::cancel_team_run`、`team::generate_team_report`（及可选的 `team::ask_team`）。
- 命令里用 `app.emit("team-progress", …)` 发送进度（参考 `research_history.rs` 发 `research-progress` 的写法）。

### 7.4 `app/src-tauri/src/store.rs`

- 新增建表与 `team_*` 读写 helper（可放在 `team.rs` 内以 `SessionStore` 为参数，减少 `store.rs` 膨胀；仅 schema 初始化在 `store.rs`）。
- `SCHEMA_VERSION` 升级；补一个旧库升级测试（v1 → 新版本不丢数据）。

### 7.5 取消标记

- `AppState` 新增 `team_cancels: Mutex<HashMap<String, Arc<AtomicBool>>>`（或 `DashMap` 不需要，标准 `Mutex` 足够）；
- `begin_team_run(run_id) -> Arc<AtomicBool>`、`cancel_team_run(run_id)`、`take_team_cancel(run_id)`（run 结束清理）；
- 细读循环与 `team.rs` 阶段交界都检查该 token；取消后不再开新任务，已完成 digests 保留。

## 8. 并发、预算与失败处理

| 项 | 默认值/策略 |
| --- | --- |
| 并发上限 | 3（`options.concurrency` 1–4，或后端常量 `MAX_TEAM_CONCURRENCY=3`）；同一 run 内用 `futures_util::stream::iter(tasks).map(...).buffer_unordered(limit)` 在同一 future 内驱动（无需 `tokio::spawn` 移动 `&AppState`） |
| 论文范围 | 1–20 篇（>12 篇提示分两批或走分层汇总；超 20 拒绝并提示） |
| 单篇 reader | `max_steps = 8`，单次输出目标 ≤ 2,500 tokens；工具结果按既有上下文内核预算裁剪 |
| 单篇超时 | 每次 LLM 调用沿用现有超时（工具循环 `complete`/`messages_with_tools` 超时 + 总轮 15 分钟）；单篇任务另设 10 分钟上限 |
| 整轮超时 | 30 分钟（软上限，到达后标记未完成任务失败并汇总已完成部分） |
| 重试 | 仅瞬态错误（网络/5xx/超时/JSON 修复后仍失败除外）自动重试 1 次，指数退避（1s/3s）；证据无法核对/论文无正文不重试 |
| 失败策略 | 单篇失败不阻塞；至少 1 篇成功继续汇总；全部失败 run=failed |
| 计划降级 | 规划调用失败或 JSON 无法解析 → 用「每篇通用任务 + 用户问题」兜底，并在 plan.summary 标明降级 |
| 汇总降级 | 汇总调用失败 → 重试 1 次；仍失败则 run=failed 但保留所有 digest，可点「重新汇总」 |
| 报告降级 | 报告失败/HTML 不完整 → 不保存，保留汇总与重试按钮 |
| 成本提示 | 确认计划界面显示「将并行细读 N 篇，预计 N 次细读调用」；不显示不可靠的金额 |

**上下文预算**：
- 规划输入：专题信息 + 论文目录（每篇标题/作者/摘要片段 ≤300 字）+ 专题笔记摘要（≤2000 字）+ 用户问题。整体 ≤ ~16k 字符（约 4k–8k tokens 级）。
- 单篇 reader 工具循环：走现有 `agent.rs` 的 `context::plan_agent` 预算（当前按模型窗口，研究场景默认 64k 输入目标/8k 输出）；**禁止内联整篇论文**，仅通过工具检索片段。
- 汇总输入：每篇 digest 规范化后 ≤ 2000 字；总预算按端点窗口动态算（`state.context_window` + `chars_per_token_for`），超预算按 §5.3 截断并记录 `coverage.truncated`。
- 报告输入：`TeamSynthesis`（≤ ~8k 字）+ 证据表（每条 ≤200 字引文）+ 模板描述；超时/超长按摘要与证据优先级裁剪。

## 9. 前端设计

### 9.1 入口

- **主入口**：`app/src/components/PaperNotebooks.vue` 专题详情页工具栏，在「用专题文献提问」旁新增 **「协同研读」** 按钮（需要已选 `researchSources` ≥1 篇；建议 ≥2 篇时高亮，1 篇也可用）。点击后 `emit("team-run", researchSources, active.id)`，由 `App.vue` 打开协同研读面板/页面（复用现有 `research-open` 流程的导航方式，避免破坏现有入口）。
- 研究助手内可选补充入口（P4 可选）：对当前专题的 `Studio` 区域加「协同研读」入口。不强制改 `ResearchAssistant.vue` 主流程。
- 历史入口：专题页或协同研读面板头部列出该专题历史 run（`listTeamRuns(notebookId)`）。

### 9.2 `TeamRunPanel.vue`（新组件）

布局（在应用主内容区，与 NoteReader 并列/全屏都用现有布局模式）：
1. 顶部：`协同研读 · {专题标题}` + 返回专题 / 关闭；范围内论文数量。
2. 新建 run 表单（无进行中 run 时显示）：问题输入框（多行）、已选 N 篇、选项（「先确认计划」默认开）、开始按钮。
3. 计划区（`awaiting_plan`）：总控 summary + 每篇任务卡（论文标题、focus、questions，可编辑/移除；skipped 列表可加回）+ 「开始细读」/「取消」。若 `autoStart` 则跳过此区直接进入阅读。
4. 进度区：阶段条 `规划 → 细读 (done/total) → 汇总 → 生成报告 → 完成`；每篇卡片：状态徽标（排队/阅读中/完成/失败/跳过/取消）、当前步骤（`AgentStep` 的 name/summary，单行最新步，可展开全部 steps）、失败原因/重试按钮（受限：对 failed 可「重试本篇」——P4 可选，v1 可「重新研读」整轮或重新汇总）。
5. 汇总区（`ready`）：overview、方法对比表（按 dimension 行、paper 列）、共识/分歧/缺口列表（evidenceRefs 可 hover/点击展开引文）、阅读路线、coverage 提示（哪些失败/跳过/截断）。
6. 报告区：按钮「生成报告」打开报告选项（复用 `ReportDialog` 的格式/模板选择）→ 报告写入 Studio 后，复用 `NoteReader` 在这个面板或右侧阅读区展示；保存成功给出「已保存到 Studio 产出物」提示。
7. 追问框（P4 可选）：输入问题 → `askTeam(runId, question)`；返回总控答复（Markdown 渲染）；若总控给出新一轮 `PaperTaskSpec`，则进入第二轮 reading。

组件状态用局部 `ref`/`reactive`（新页面，不塞进 chat store）；监听 `team-progress`（`onTeamProgress`），首次进入调用 `getTeamRun`/`listTeamRuns` 恢复；run 结束取消监听。

### 9.3 API（`app/src/api/index.ts`）

```ts
export interface PaperTaskSpec { paperId: string; title?: string; focus: string; questions: string[] }
export interface TeamPlan { summary: string; tasks: PaperTaskSpec[]; skipped: { paperId: string; reason: string }[] }
export interface TeamEvidence { quote: string; page?: number; section?: string; kind?: string; verified?: boolean }
export interface PaperFinding { claim: string; evidence: TeamEvidence[]; confidence: "high"|"medium"|"low" }
export interface PaperDigest { paperId: string; title: string; oneLine: string; researchQuestion: string; method: string;
  findings: PaperFinding[]; assumptions: string[]; limitations: string[]; unanswered: string[] }
export interface TeamTask { id: string; paperId: string; title: string; spec: PaperTaskSpec; status: TeamTaskStatus; digest?: PaperDigest; steps: AgentStep[]; error?: string }
export interface TeamRun { id: string; notebookId: string; question: string; sourceIds: string[]; status: TeamRunStatus; plan?: TeamPlan; synthesis?: TeamSynthesis; reportArtifactId?: string; report?: StudioArtifact; tasks: TeamTask[]; error?: string; createdAt: number; updatedAt: number }
export function startTeamRun(request: TeamRequest): Promise<TeamRun>;              // invoke("start_team_run", { request })
export function getTeamRun(runId: string): Promise<TeamRun>;
export function listTeamRuns(notebookId?: string): Promise<TeamRun[]>;
export function cancelTeamRun(runId: string): Promise<void>;
export function generateTeamReport(runId: string, options: ReportOptions): Promise<StudioArtifact>;
export function onTeamProgress(handler: (payload: TeamProgress) => void): Promise<UnlistenFn>; // listen("team-progress", ...)
```

返回结构与后端 `TeamRunView` 的 camelCase serde 对齐（沿用现有 `#[serde(rename_all = "camelCase")]` 风格）。

### 9.4 `PaperNotebooks.vue` 改动

- 工具栏新增「协同研读」按钮（`data-action="team-run"`，`disabled` 条件同「用专题文献提问」）。
- `defineEmits` 增加 `"team-run": [sourceIds: string[], notebookId: string]`。
- `App.vue` 处理该事件：打开专题协同面板（新 `view` /模态），传入 notebookId 与 sourceIds；返回时回到原专题。

## 10. 与现有路径的关系

- **不修改** `research_history::run_turn`、`agent::answer_with_images` 的现有行为与消息格式；`TeamRun` 不进入 `research_conversations`，不与普通对话混排。
- **复用**：课程/论文加载（`state.course_by_id`、`paper::chunks_from_dir`、`paper::read_sections`）、工具定义与执行、`context` 预算、`llm` 流式/非流式调用、`StudioArtifact` 保存与 `NoteReader` 展示、报告模板与 `ReportDialog` 选项。
- **记忆**：总控可读专题 `relevant_notes` 摘要；不自动把细读结果写入长期记忆（`memory::*`），v1 仅存 run 记录；「转存专题笔记」是单独的显式动作（P4/P5）。
- **权限/来源**：每篇 reader 的 source 只能是该篇 paper；总控/报告只能看本轮 run 的数据；不得跨专题读其它论文。
- **NotebookLM 专题**：本设计针对本地论文专题；NotebookLM 远端笔记本不走此路径（现有远端 Studio 生成流程不变）。

## 11. 实施分期与测试计划

按 TDD 分切片，每个切片先写失败测试再实现；每期跑 `cd app && npx vitest run`、`npx vue-tsc --noEmit`、`cd app/src-tauri && cargo test`；改后端/前端 bundle 后用 `touch app/src-tauri/src/lib.rs app/src-tauri/build.rs && bash scripts/rebuild-app.sh` 重建并实机验证。

### P0 契约、解析与证据校验（1 天）

- `team.rs` 数据结构 + serde 往返测试（缺省字段、camelCase）；
- JSON 提取/修复：代码围栏、前后说明文字、损坏 JSON 的修复重试路径（注入固定响应 stub）；
- 证据校验：归一化子串匹配（换行/空白/引号/连字符）、未匹配标记、page/section 归属、失败率规则；
- 存储：新表建表 + 旧库升级测试 + CRUD（create run、upsert task、update status）；
- 验收：解析与校验 100% 单测通过，旧 `cargo test` 不回归。

### P1 受控细读 Agent 入口（1–2 天）

- `agent.rs` 抽 `run_agent` + `AgentRole`；新增测试：角色提示拼装、reader `allow_mcp=false` 时工具表不含 MCP 工具、单 source 限制（尝试读其它论文的工具调用被拒绝——沿用现有来源校验报错路径）、run 级 cancel 在下一步生效；
- 用 `service.rs` 现有 `spawn_recording_mock_server` 模式验证：一次 reader 任务请求的 system 包含 reader 角色与 JSON 契约、工具定义正确、返回 JSON 可被 `PaperDigest` 解析；
- 验收：真实小论文 fixture + mock LLM 产出合法 digest（或通过 repair）；旧 agent 测试全绿。

### P2 总控编排与并发（1–2 天）

- `team.rs` 编排用注入 `ReaderFn` stub 测试：plan → fan-out（`buffer_unordered` 并发上限）→ synthesize；部分失败、全部失败、跳过、取消、重试 1 次、JSON 修复、超时；状态流转与落库（临时 SQLite）；事件序列；
- 证据引用贯通：synthesis 的 `evidenceRefs` 只能指向已验证 entry；
- 命令测试：`start/get/list/cancel` 的参数校验与权限（source 不属于专题拒绝）；
- 验收：stub reader 的集成测试覆盖 §4 所有状态；无真实网络调用。

### P3 报告 Agent + Studio 产物（1 天）

- 报告 prompt 输入组装（synthesis + 证据表 + 模板）、输出 JSON/Markdown/HTML 解析、不完整 HTML 拒绝；
- `generate_team_report`：写入 `StudioArtifact`（report/html）并更新 run；测试保存后 `list_studio_artifacts(notebookId)` 可见；
- 验收：mock LLM 生成报告并保存；失败路径保留 synthesis。

### P4 前端面板与入口（1–2 天）

- `api/index.ts` 类型与函数；`onTeamProgress` 监听；
- `TeamRunPanel.vue` + 路由/入口（PaperNotebooks 按钮 + App.vue 事件）；
- vitest：mock api 渲染表单/计划确认/进度（事件驱动状态更新）/汇总/生成报告/open `NoteReader`/取消/失败与重试提示；`PaperNotebooks` 按钮出现在工具栏并 emit；
- 实机：用「无线电地图」或「爱立信文献」专题选 3–5 篇做真实验证，检查并行、进度、汇总与报告保存。

### P5 可选增强（后续）

- 每角色模型路由（总控/reader/reporter 各自模型，复用 `ModelSelection`）；
- 已完成 digest 的复用/缓存与「只重新汇总」；
- 「保存为专题笔记」/证据写入 `Evidence`；
- 总控追问触发的二次派发（targeted re-read）；
- 分层汇总（>12 篇）；
- 单篇重试/跳过某篇的 UI；
- 报告引用可点击跳转原文（与现有高亮问答链接逻辑复用）。

## 12. 风险与缓解

| 风险 | 缓解 |
| --- | --- |
| 模型编造证据 | 引文原文子串校验；未验证证据不进入报告/汇总；coverage 明示失败与缺口 |
| 成本与时间放大 N 倍 | 先看/确认计划；并发 3；论文上限 20；digest 限额；报告仅在用户点击时生成（或显式 autoReport） |
| 上下文爆炸 | 每篇 digest ≤2000 字；synthesis 输入按窗口预算裁剪并记录；>12 篇分层 |
| 并发限流/供应商抖动 | `buffer_unordered` 可配并发；瞬态错误 1 次退避重试；单篇失败不阻塞 |
| 输出不是合法 JSON | 清洗 + 一次 repair 请求；仍失败保存原文与错误，不阻塞其它 |
| SQLite 并发写 | WAL；每个任务只写自己行；状态更新短事务；不使用长事务 |
| 取消/退出 | run 级取消 token；重启时旧 run 标中断；已完成 digest 保留 |
| 论文文本中的提示注入 | 把论文内容当不可信数据：系统提示要求忽略论文内指令；reader 仅回答问题并输出契约 JSON；不授予 MCP/记忆写权限 |
| 回归旧功能 | 新模块 + 新表 + 新命令/事件；旧 `run_turn`/`answer_with_images` 行为不变，全量测试每期回归 |
| 用户等待焦虑 | 进度事件 + 每篇步骤展示；阶段名称明确；失败论文显式可见 |

## 13. 需要你确认的默认选择

1. **入口位置**：专题详情页（我的专题）工具栏新增「协同研读」（推荐），研究助手内暂不改；是否同意？
2. **计划确认**：默认先展示可编辑的每篇细读计划，点「开始细读」后才并发调用；是否要提供「直接开始」勾选（推荐提供，默认不勾）？
3. **细读结果与笔记**：digest 保存在 run 记录中，报告保存为 Studio 产物；是否需要一个「把某篇/某些结论保存为专题笔记」的操作（推荐 P5 加）？
4. **报告模板**：复用现有报告选项（`interactive`/`document` + `学习概览` 等模板，推荐），还是为协同研读单独设计一个固定报告模板（例如固定章节：总览/方法对比/共识/分歧/缺口/阅读路线）？
5. **角色模型**：v1 三个角色共用标题栏当前模型（实现最简），还是你需要总控/细读/报告分别选模型（P5，可先只做配置结构）？
6. **追问**：v1 是否需要总控多轮追问并能发起第二轮补读（推荐：v1 先做总控对汇总的问答 + 手动「重新汇总/重新研读」，自动二次派发放 P5）？
7. **范围边界**：只针对本地论文专题（不含 NotebookLM 远端知识库），确认？
