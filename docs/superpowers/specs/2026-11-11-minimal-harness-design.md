# 最小 Harness 架构（多轮 / 记忆 / 检索）— 设计草案

- 日期：2026-11-11
- 状态：**待评审（Draft v2）**，只设计不实现
- 修订：v2 统一推荐；记忆写入时机改为**压缩触发**（按 DSH 实测做法），撤销"会话结束摘要"
- 关联：`2026-08-07-matrix-study-app-design.md`（整体设计）、`2026-08-09-llm-failover-rotation.md`（provider 轮换）
- 一句话：在现有 Rust+Tauri 栈里加一个 **约 950 行的 harness 模块**，不引框架、不加运行时依赖，把问答从"单轮 stateless"升级为"多轮 + 可检索 + 有记忆"。

---

## 1. 现状（已核实）

| 位置 | 现状 |
|---|---|
| `llm.rs:74` | 请求体固定 `"messages": [一条 user]`，**不带历史** |
| `commands.rs:82` | `ChatRequest { question, transcript_context?, images? }` |
| `commands.rs:119` | `ChatEvent = Chunk / Truncated / Switched / Done / Error` |
| `stores/chat.ts` | `messages: ChatMessage[]` 只在内存，**重启即丢** |
| 全仓 | **没有任何检索/索引/记忆代码** |
| 已实测 | 三家 provider（DeepSeek / ark / GLM）均支持 `tools` + `tool_result` 往返 |

## 2. 目标 / 非目标

**目标（本设计范围）**
1. 多轮：同一会话内上下文连续（user/assistant 交替），有预算裁剪
2. 记忆：会话持久化；**压缩摘要**（压力触发）作为会话内长期上下文；跨会话靠检索历史原话；偏好由用户显式设置
3. 检索：对**课程资料**（16 集转写稿 + 课件正文）做本地全文检索，回答带引用
4. 引用可跳转：引用带 `{episodeId, videoStart, pdfPage}`，点击直接跳视频秒数 + PDF 页

**非目标（至少本期不做）**
- ❌ 多 agent / 子 agent 编排、❌ MCP、❌ 联网搜索（P4 再议）
- ❌ 向量检索 / embedding 模型（P4 再议，代价 +500MB 模型）
- ❌ 教材 OCR（扫描版无文本层，检索语料先用转写稿 + 课件正文）
- ❌ 工具写权限（所有工具只读，白名单）
- ❌ 自动事实抽取 / 用户画像（DSH 也不这么做；偏好走设置）

## 2.5 参考实现：DSH 自己是怎么做的（已扒 app.asar 核实）

DSH 的包（`@deepseek-ai/dsh-*`，共 315 个）里对应的四个实现，是我们这个最小版的直接参照：

| DSH 包 | 它解决的问题 | 我们取什么 | 我们不取什么 |
|---|---|---|---|
| `dsh-session-persistence-jsonl` | 会话 = 仅追加 JSONL 事件日志（zstd 帧 + 校验和 + 撕裂尾部恢复），是**唯一权威存储** | "权威日志不可被索引污染"这条原则 | 格式代际迁移、zstd 帧、worker 校验——我们没有历史包袱 |
| `dsh-session-query-sqlite` | 全文搜索是**独立可丢弃的派生索引**（专用 SQLite，schema v8，WAL，搜索时增量对账，游标绑定世代） | 派生索引 + WAL + 字面短语查询（FTS5 语法当数据）+ 重建安全 | 跨进程单写者、世代游标、TEMP 表遮蔽实时会话 |
| `dsh-token-meter` | 单一计量服务：回放持久日志算出确定性 token 压力；有 provider 用量就用它锚定，否则用启发式（约 4 字符/token + 块/角色开销） | "用 provider 返回的 usage 校准估算"这个做法 | O(surface) 投影、路由定价、影子价 |
| `dsh-compaction-basic` | 独立压缩插件：`thresholdRatio 0.8` / `retainRatio 0.16`、**按模型覆盖策略**、先跑工具结果修剪、摘要由 provider 生成、**摘要没变短就拒绝**、start/summary 标记成对提交 | 阈值/保留比例形参、摘要必须收缩的校验、先修剪再摘要的顺序 | 区域事务、热前缀复用、溢出重试编排 |
| `dsh-session-title` | 会话标题是**只进日志、永不进模型输入**的事件；第一条合格用户消息后异步生成，不阻塞回答，新请求取代旧工作 | "辅助状态写成纯日志事件、异步、幂等" | 提供方注册表、投影单元 |
| `dsh-agent-instructions` | 长期指引来自 `AGENTS.md` 文件（用户全局 + 项目级），首次请求加载、有字节预算 | 显式偏好用可编辑文件，而不是自动抽取 | 文件监听、嵌套链解析 |
| `cordis` + 315 包 | 每个能力一个包，靠服务接口（`ctx.tokenMeter`、`ctx.sessionQuery`）组合，配置里 `- name:` 挂载 | "能力 = 可替换的 trait 实现 + 配置开关" | 插件加载器、DI 容器、市场——桌面单机应用不需要 |

一句话总结 DSH 的架构观：**存储权威、索引派生、计量单例、压缩独立、能力插件化**。我们按 1/20 的体量照抄这套形状。

## 3. 设计原则

1. **最小**：harness 是一个模块，不是一个框架；不引第三方 agent 库（理由见 §11）
2. **可退化**：检索挂了 → 退化为无检索回答；工具循环超步数 → 直接收尾
3. **只读工具**：只能读课程数据，不能写文件、不能联网
4. **可测**：上下文裁剪、检索、工具循环都是纯函数 + 注入依赖（沿用现有 `trait` 注入风格）
5. **failover 无感**：切换 provider 时 harness 层不感知，但 history/tools 要保证各 provider 兼容

## 4. 架构总览

> 交互式架构图：[minimal-harness.html](../../../.archify/architecture-minimal-harness-20261111-1030/minimal-harness.html)


```
Vue ChatPanel
   │  chat_v2(request)                          ← Tauri command
   ▼
commands.rs ──────────────────────────────────────────────
   │
   ▼
harness::run(state, request)                 ← 新增模块（唯一的"大脑"）
   ├── meter::measure()      provider usage 校准的 token 估算
   ├── context::build()      历史 + 检索 + 摘要 + 预算裁剪 → messages
   ├── retrieve::search()    FTS5 查询（含跨会话召回）→ 片段 + citation
   ├── compaction::maybe()   压力 ≥0.8 时摘要旧轮次（异步、追加事件）
   ├── title::maybe()        首轮后异步生成会话标题（不进模型输入）
   ├── tools::dispatch()     search_course / get_transcript / open_page（只读）
   └── llm::stream_chat()    复用现有 SSE 客户端 + failover
   │
   ▼  Tauri events: chat://event { Chunk | ToolInvoked | Citation | Switched | Done | Error }
ChatPanel 流式渲染 + 引用 chip（点击 → linkage.jumpTo）

存储（新建 ~/Library/Application Support/com.matrixstudy.app/study.db）
   sessions / messages / compactions / chunks_fts（派生 FTS5）
```

**harness 的边界**：只管"这一轮怎么组织上下文、要不要调工具、调几次、结果怎么回填"。**协议、流式、failover 全部留在现有 `llm.rs` / `service.rs`，不改**。

## 5. 组件设计

### 5.1 存储选型：SQLite（含 FTS5）vs DuckDB

先给结论：**SQLite，一个文件，WAL + FTS5**。DuckDB 在本场景没有立足点。

| 维度 | SQLite（rusqlite 已依赖） | DuckDB | 对本项目的影响 |
|---|---|---|---|
| 新增依赖 | **0**（`rusqlite 0.32 bundled` 已在 Cargo.toml） | `duckdb` crate + 捆绑编译 DuckDB C++ | DuckDB 首次全量编译分钟级，二进制 +30–60MB |
| 全文检索 | **FTS5 已随 bundled 编译开启**（已在 `libsqlite3-sys 0.30.1/build.rs` 核实 `-DSQLITE_ENABLE_FTS5`） | FTS 是**扩展**，要 `INSTALL/LOAD fts`（离线安装场景是风险） | FTS5 零成本 |
| 写入模型 | 单写多读、WAL、逐条小事务都行 | 列存 + 单写者，面向批量分析 | 问答是逐条小写，DuckDB 优势用不上 |
| 数据规模 | 万级消息 + 万级 chunk 轻松 | 亿行级列扫描才需要 | 我们连它的 1/1000 都不到 |
| 桌面打包 | 已随 app 编译进去 | 额外大依赖，Tauri 产物显著变大 | 与"轻量化"直接冲突 |
| 分析查询 | 一般（够用） | 强 | 只有"学习时长统计"这类离线分析才需要，可用脚本导出 CSV 跑 |

**派生索引的落地方式**：DSH 用"JSONL 权威 + 独立 SQLite 派生索引"两套存储，是因为它要扛格式迁移与跨代际读取；我们没有这个负担，所以用**一个 `study.db`**，靠 FTS5 的 external-content 表把"派生"属性做出来：

```sql
PRAGMA journal_mode = WAL;
PRAGMA user_version = 1;

CREATE TABLE sessions (
  id TEXT PRIMARY KEY, title TEXT, episode_id TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);

CREATE TABLE messages (
  id TEXT PRIMARY KEY, session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL, role TEXT NOT NULL,
  content TEXT NOT NULL, images_json TEXT, citations_json TEXT,
  created_at INTEGER NOT NULL
);
CREATE INDEX idx_messages_session ON messages(session_id, seq);

-- 压缩事件：摘要只追加、不删原消息；from_seq/to_seq 标记被摘要的区间
CREATE TABLE compactions (
  id TEXT PRIMARY KEY, session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  from_seq INTEGER NOT NULL, to_seq INTEGER NOT NULL,
  summary TEXT NOT NULL, created_at INTEGER NOT NULL, generation INTEGER NOT NULL
);

-- 派生索引：external-content 表，可随时 INSERT INTO ...('rebuild') 重建，
-- 索引里不存正文副本（content='），不会与源数据不一致
CREATE VIRTUAL TABLE messages_fts USING fts5(
  content, content='messages', content_rowid='rowid', tokenize='unicode61'
);
CREATE VIRTUAL TABLE chunks_fts USING fts5(
  text, tokenize='unicode61'
);  -- 课程语料 chunk：text + 元数据列（episode_id/t_start/pdf_page）

```

- 中文检索沿用 DSH 的做法：**bigram 预切**写库（`分块 块矩 矩阵`），查询也是 bigram OR，不做 FTS5 语法注入（查询文本一律当字面短语处理）
- 一条 `rebuild_index()` 命令：`DELETE FROM chunks_fts; INSERT INTO messages_fts(messages_fts) VALUES('rebuild');` + 重新灌 chunk，索引坏了一眼能修
- 图片写 `app_data_dir/images/<uuid>.png`，DB 只存路径（避免 DB 膨胀）
- 启动恢复最近会话；`PRAGMA user_version` 做迁移版本

### 5.2 上下文构建（预算裁剪 + 校准计量）

借用 `dsh-token-meter` 的做法：**不靠猜，用 provider 返回的 usage 校准**。

```
每条发出去的请求都记下 response.usage.input_tokens（现有 SSE 已解析 message_start）
   → 反推本次 char/token 比，按模型做 EWMA（α=0.3）
   → 下次预算用校准后的比率；没有样本时退化为中文 1.6 字符/token 的启发式
```

上下文组成与配额（总预算按模型可配，默认 24k）：

```
system 固定（助教角色 + 引用格式约定）
  + 记忆块（FTS 命中 top-3，硬上限 300 字）
  + 检索块（top-k 片段，≤ 25%）
  + 历史（最近 N 轮，从新往旧填，≤ 40%）
  + 当前问题 + 转写窗口 + 截图
```

- 超预算顺序：先砍检索 k → 再砍历史 → 最后把更早轮次替换成压缩摘要（见 5.7）
- 纯函数 `build_context(history, retrieved, summary, budget) -> Vec<Message>`，边界可单测
- 按模型区分预算（对应 DSH 的 `modelPolicies`）：ark 类小窗口给 16k，minimax 给 32k

### 5.3 检索（FTS5，中文用 bigram）

- 索引语料两条：
  1. 转写稿：`~/Videos/MatrixTheory-Bilibili/transcripts/*_result.json` 的 segments
  2. 课件正文：`work_dir/vision_timelines/*/blocks.csv`（topic + heading + 页号）
- chunk 结构：`{text, source, episode_id, t_start, t_end, pdf_page}` —— 检索结果天然带跳转信息
- 建表：`chunks_fts(text, tokenize='unicode61')`，写库前把中文按 2-gram 预切（避免额外分词 crate）
- 查询：`MATCH '分块 块矩 矩阵'` 这类 bigram OR 查询，取 top-k（默认 5），按分数 + 时间邻近排序

### 5.4 工具（只读白名单，3 个就够）

| 工具 | 入参 | 返回 | 用途 |
|---|---|---|---|
| `search_course` | `query` | 片段数组（含 citation） | 检索课程内容 |
| `get_transcript` | `episode_id, center_sec, before, after` | 文本 | 取某集某时刻前后转写 |
| `open_page` | `pdf_page` | 该页课件文字（有则返回） | 定位课件页 |

- 全部同步、快速（FTS 查询 <10ms），**不需要异步/沙箱/超时**，实现就是几个纯函数
- 返回结构统一含 `citations: Vec<Citation>`，前端渲染成 chip

### 5.5 循环（agent loop，最多 4 步）

```
loop step in 1..=4:
    events = llm::stream_chat(messages, tools)
    流式 chunk 照常 emit
    if stop_reason != tool_use: break
    for each tool_use:
        emit ToolInvoked(name)
        result = tools::dispatch(name, input)     // 纯本地，无网络
        messages.push(tool_result)
    收集 citations → emit Citation
```

- **无状态工具**：全部同步，不需要取消/超时机制；只有 `stream_chat` 是异步
- 步数上限 4 防止自嗨；超过就带现有上下文收尾
- **P2 之前可先不做循环**：只做"检索注入"（一次检索拼进 prompt），P3 再升级为工具化。两种模式共用同一个 context builder

### 5.6 记忆：照 DSH 分三层，**没有"记忆库"**

DSH 里没有任何 memory 包——它的"记忆"由三层构成，写入时机各不相同。直接照抄：

| 层 | 内容 | 何时写 | DSH 对应 |
|---|---|---|---|
| **1. 工作记忆** | 当前会话的 messages | 每次问答后 | `session-persistence-jsonl`（权威日志） |
| **2. 压缩记忆** | 旧轮次被摘要成一段 `<compacted-summary>` | **token 压力越过阈值 / 手动 `/compact` / 上下文溢出错误时**——不是会话结束 | `compaction-basic`（写成 `compaction/summary` 事件） |
| **3. 跨会话记忆** | 不写任何东西：检索历史会话原话 | 提问时现算（FTS 跨会话召回） | `session-query-sqlite` |
| 辅助：会话标题 | `session/title` 事件，只用于 UI | 第一条合格用户消息后**异步**生成，不阻塞回答；不进模型输入 | `session-title` |
| 辅助：显式偏好 | 设置里的固定字段（目标/习惯/教材偏好） | 用户自己改 | `agent-instructions`（AGENTS.md） |

**为什么"会话结束写记忆"是错的**：
- 桌面应用没有可靠的"会话结束"——用户直接关 app、断电、切走都可能发生；DSH 的做法是**只要发生过就当事件落盘**，不依赖收尾
- 摘要的成本与时机应该由**上下文压力**决定，而不是时间：压力没到就不摘要（省一次模型调用），压力到了不摘要就会溢出
- 摘要必须**真正缩短输入**才被接受（DSH 明确拒绝"没变短"的摘要），否则等于白花钱

**落地规则**（三条硬约束）：
1. 摘要只在三个时刻触发：`context_pressure ≥ 0.8 × 模型窗口`、用户点"压缩这一次"、provider 返回上下文溢出错误后重试一次
2. 摘要写入是**追加事件**（`compaction/summary` + `messages` 里的替换标记），不删除原消息；原消息仍可检索/回看
3. 标题生成与摘要生成都在**后台任务**里跑，绝不阻塞主回答；新请求取代旧任务（用 generation 计数丢弃陈旧结果）

**因此不建**：`memories` 表、事实抽取、"用户画像"自动更新。跨会话记忆 = 检索历史会话原话，可追溯、可引用、不会因为摘要写错而永久污染。若之后确实需要"用户画像"，用设置里的显式字段（对应 AGENTS.md 的角色），不要自动抽取。

### 5.7 可扩展性：5 个 trait seam + 有序流水线

照搬 DSH "能力 = 可替换实现"，但**不引插件系统**：Rust 侧用 trait + 默认实现，在 `harness::Harness` 里组装。加能力 = 加一个 impl + 一个配置项，不动调用方。

| seam | 职责 | 默认实现 | 想换的时候 |
|---|---|---|---|
| `SessionStore` | 会话/消息/压缩事件读写 | `SqliteStore` | JSONL 导出、远程同步 |
| `Meter` | token 估算与校准 | `CalibratedMeter` | 精确 tokenizer |
| `Compactor` | 旧轮次摘要 | `LlmCompactor` | 模板摘要 / 关闭 |
| `Retriever` | 课程片段检索 | `FtsRetriever` | 向量检索（P4） |
| `Tool` | 只读工具 | `SearchCourse` / `GetTranscript` / `OpenPage` | 新工具注册即用 |
| `Summarizer` | 压缩摘要 | `LlmSummarizer` | 模板摘要 / 关闭 |

流水线顺序固定（每步纯函数或 trait 调用，顺序借自 DSH：**先修剪再摘要**）：

```
prune_tool_results → retrieve → build_context
   → [loop: llm → tool_use → tool_result]
   → compact_if_pressure（异步）→ persist
```

- 每步可单测、可关（如 `retrieval=false`）、失败只降级不中断（对应 §3 原则 2）
- **不建**：插件加载器 / DI 容器 / 格式迁移框架 / 跨进程单写者 / 向量库 / MCP

### 5.8 代码量与依赖预算

| 模块 | 预估行数 |
|---|---|
| session store + 迁移 | ~180 |
| meter（校准） | ~80 |
| retriever + bigram 切分 | ~150 |
| context builder | ~120 |
| tools（3 个） | ~150 |
| loop + 事件 | ~120 |
| compaction（摘要 + 触发） | ~120 |
| title（异步生成） | ~40 |
| **合计** | **~960 行**，新增依赖 **0**（rusqlite / reqwest / serde 都已在用） |

对照：引 `rig` 光适配它的 provider/tool 抽象就要 300+ 行胶水，且和现有 failover 重复——这是选自研的量化理由。

## 6. 数据契约变更

```rust
// 新：请求
pub struct ChatRequestV2 {
    pub session_id: Option<String>,     // None = 新建会话
    pub question: String,
    pub transcript_context: Option<String>,
    pub images: Vec<ImageInput>,
    pub use_retrieval: bool,            // 可在 UI 关闭（省 token / 调试）
}

// 新：事件（在现有 4 种后追加，前端旧逻辑不受影响）
enum ChatEvent {
    Chunk { text }, Truncated, Switched { provider_name, model }, Done, Error { message },
    Citation { citations },             // 新增
    ToolInvoked { name, summary },      // 新增
    SessionStarted { session_id },      // 新增
}
```

## 7. 与 failover 的关系（要点）

1. **tools 一致性**：三家都支持 tool use（已实测），但**切换 provider 时 tools 定义必须相同**；harness 只定义一套，failover 前清空 tool 相关临时结构
2. **history 兼容**：切 provider 只影响"谁来答"，不影响 messages；`tool_result` 块格式已实测两家兼容
3. **错误分类**：tool 执行失败 → 作为 `tool_result { is_error: true }` 回给模型，**不触发 provider 切换**；只有 HTTP/流错误才切换
4. 预算按 provider 区分（配置里给每个 endpoint 一个 `context_budget`），默认 24k

## 8. 前端改动

- `stores/chat.ts`：`send()` 带 `session_id`；新增 `loadSession(id)`、`sessions` 列表、`citations`
- `ChatPanel.vue`：引用 chip（`§1.2 · p03 20:05 · p.31`）点击 → `linkage.jumpTo(episodeId, videoStart, pdfPage)`
- 设置页：压缩摘要查看（可删除/重建）、跨会话检索开关、偏好字段、预算与用量显示
- 不改播放器 / PDF / 索引树

## 9. 分阶段与验收

| 阶段 | 内容 | 验收 |
|---|---|---|
| **P1** ✅ 已完成 | 多轮 + SQLite 持久化 + 会话恢复 | 关掉 app 再打开，历史还在；能问"刚才那个例子再讲一遍"并答对（实施记录见文末） |
| **P2** ✅ 已完成 | FTS5 索引（转写稿+课件）+ 检索注入 + 引用 chip | 问"满秩分解怎么求"能命中 §0.2 片段，引用点击跳到对应视频秒数（实施记录见 §14） |
| **P3** ✅ 已完成（偏好设置除外） | 压缩记忆（压力触发摘要）+ 跨会话召回 | 长会话不溢出；新会话里问"上次讲的若当标准形"，能召回上次原话 |
| **P4（可选）** | 工具化 loop + 联网搜索 | 复杂问题模型自己多次检索；联网作为独立开关 |

工时估算：P1 1–2 天、P2 2–3 天、P3 1–2 天、P4 2 天（含测试）。

## 10. 测试策略（沿用 TDD 铁律）

- **纯函数**：`build_context`（预算边界、历史裁剪、记忆/检索拼接顺序、空历史）、`retrieve`（bigram 切分、命中、排序）、`tools::dispatch`（白名单、非法入参、未知工具）
- **存储**：临时目录建 DB，roundtrip（session / messages / compactions）、迁移（user_version）
- **compaction**：压力未达阈值不摘要；达到阈值摘要一次；摘要没变短则拒绝；原消息不丢、可重建
- **loop**：用 mock provider 返回 `tool_use` → 断言恰好调用一次工具、`tool_result` 拼接正确、超过 4 步收尾
- **failover 交互**：第一次 provider 返回 429、第二次成功 → 断言 tools 定义未变、history 未污染
- 不做：真实 API 的 E2E（保留手动验收清单）

## 11. 为什么不引框架（评审重点）

| 候选 | 结论 | 原因 |
|---|---|---|
| `rig`（Rust agent 框架） | 不用 | 它的 agent/tool 抽象与现有 SSE+failover 重复；为 3 个本地只读工具引一层抽象不划算 |
| LangChain / LlamaIndex | 不用 | 需要 Python 运行时 sidecar（+200MB、启动慢、打包复杂），单机自用场景过重 |
| MCP server | 本期不用 | 工具全在进程内、只读、无复用需求；多一层进程只增加故障面 |
| 自研 harness 模块 | **采用** | ~900 行、零新依赖；形状照抄 DSH（存储权威 / 索引派生 / 计量单例 / 压缩独立 / 能力 trait 化），只把它的插件系统换成 6 个 trait |

## 12. 风险与如实声明

1. **上下文膨胀**：多轮 + 检索 + 截图容易超窗；预算裁剪是启发式，不保证不超；不同 provider 窗口差异需实测校准
2. **中文检索精度**：bigram + FTS5 的召回够、语义精度一般（同义改述查不到）；要明显更好得上 embedding（+500MB 模型，另立设计）
3. **摘要正确性**：压缩摘要会写错；原消息永不删除（可回看/可检索），摘要可删除重建，且模型看到的摘要带 `<compacted-summary>` 标记说明它来自压缩
4. **课件语料覆盖**：`work_dir/vision_timelines` 是自动生成、约 40 段/集，不是完整课件正文；检索命中率受限于此，教材正文未 OCR
5. **工具体积**：P3 才上工具循环；P2 只做注入，避免过早引入 agent 复杂度

## 13. 推荐方案（已统一，无待选项）

以下 5 条互不冲突，按此执行即可；有异议再改。

| # | 决策 | 推荐 | 依据 |
|---|---|---|---|
| 1 | P2 形态 | **先做"检索注入"**（一次检索拼进 prompt），P3 再升级为工具化 loop | 注入 1 天可验收；loop 依赖 P2 的检索质量 |
| 2 | 记忆写入时机 | **压缩触发**：压力 ≥ 0.8 窗口 / 手动 / 溢出重试。**不做"会话结束摘要"** | DSH `compaction-basic`；桌面应用没有可靠收尾钩子 |
| 3 | 辅助状态写入 | 标题、摘要一律**异步 + 追加事件 + 陈旧结果丢弃**，不阻塞回答 | DSH `session-title` 的取消/取代语义 |
| 4 | 中文分词 | **bigram 预切**（零依赖） | DSH 用 FTS5 字面短语 + 词级索引；我们中文无空格，bigram 是最小可行 |
| 5 | 压缩阈值 | **照抄 0.8 / 0.16**，用 provider `usage` 校准后按模型覆盖 | DSH 默认值；先别自己调参 |

**仍然开放的只有 P4（可选）**：联网搜索要不要做。建议**先不做**——本地转写稿 + 课件正文已经覆盖课程内容，联网搜索会引入 key 管理、隐私与失败路径；真要做再单独开设计。


## 14. 实施记录

### P1（2026-11-11 完成）

- `src-tauri/src/store.rs`：SQLite 会话存储（`study.db`，WAL，schema v1：sessions / messages / compactions），append-only，单调时间戳保证"最近会话"顺序
- `src-tauri/src/history.rs`：`to_turns` / `trim`（12k 字符预算、40 轮上限、永远保留最新一轮）
- `src-tauri/src/llm.rs`：请求体回放历史（user/assistant 交替，未知角色丢弃，图片只挂最新一条）
- `src-tauri/src/commands.rs`：`chat` 变 `prepare_turn`（建/续会话 → 裁剪历史 → 先落用户消息）+ `persist_answer`（`Done` 前落助手消息）；新命令 `load_latest_session`；新事件 `sessionStarted`
- 前端：`chat` store 增加 `sessionId` / `restore()`；`ChatPanel` 挂载时恢复；`api` 增加 `loadLatestSession`
- 测试：Rust 125 项（新增 24 项：存储 8 / 历史 6 / 请求体 3 / 会话视图 4 / 回合端到端 3）、前端 186 项（新增 5 项）；`tsc` 无错、无 warning
- 实机验收：启动时从 `study.db` 恢复上次对话（已种入一条四轮会话验证，验证后清空）

### 模型目录与动态切换（2026-11-11，独立于 P1）

模型已经多到需要选择，因此把"用哪个模型"从 ccSwitch 独占变成应用内可选：

- `src-tauri/src/catalog.rs`：目录 = ccSwitch `providers` 表（只取 `app_type='claude'`）+ 当前激活 env
  + 手动覆盖 + failover 链；按 (base_url, model) 去重；**剥掉 Claude Code 的 `[1M]` 上下文后缀**
  （端点不认这个后缀，实测 400）
- `settings.ModelSelection`：选择存 `selection.json`（独立文件，不动 ManualOverride 格式）
- `AppState::select_model`：校验目录成员 → 落盘 → 清空失败标记（手动切回的模型要重试）→ 返回新配置；
  解析顺序 **选择 > failover 链 > ccSwitch/手动覆盖**
- `list_models` / `select_model` 命令；`ModelPicker.vue` 标题栏下拉（按 provider 分组、显示视觉能力、
  可"跟随 ccSwitch"）；选择从**下一轮请求生效**，运行中的流不受影响（与 DSH 语义一致）
- 测试：Rust 143 项（目录 10 / provider 列表 3 / 选择集成 5）、前端 191 项（选择器 5）

### P2（2026-11-11 完成）

- `src-tauri/src/retrieval.rs`：分块（360 字 / 45 秒上限）、中文重叠 bigram 切词、FTS5 检索（`bm25` + 覆盖率重排）、可读 snippet
- `src-tauri/src/store.rs` schema v2：`chunks` + `chunks_fts`（external-content，可 rebuild）+ `meta`
- `src-tauri/src/service.rs`：
  - `ensure_course_index()` 用转写稿 mtime/size 签名判断是否需要重建；转写稿 + `app/src/data/courseware.json` 两路语料
  - 启动时后台建索引（4086 个片段 / 16 集），首个问题不必等 35MB 解析
  - **踩坑**：Whisper 的 `_result.json` 里有 Python 写出的裸 `NaN`，serde 直接拒绝整个文件 → 加 `sanitize_python_json` 宽容处理
- `src-tauri/src/llm.rs`：请求体注入 `【课程资料片段】`（`[1] §x.y · p.Z · 第 N 秒`）
- `src-tauri/src/commands.rs`：新事件 `citations`，随答案下发引用（episodeId / tStart / section / pdfPage / snippet）
- 前端：chat store 把 citations 挂到最后一条 assistant 消息；ChatPanel 渲染 `[1] §1.2 · 12:34 · p.31` chip，点击由 App.vue 调 `jumpToLocation` 跳视频+PDF
- 实测检索：`满秩分解` → §0.2 p.17；`若当标准形` → §3.4 p.108；`内积空间` → §2.1 p.67
- 测试：Rust 161 项（新增 18：分块 9 / 索引检索 5 / 服务索引 4），前端 195 项（新增 4：引用事件 2 / chip 2）

### 401 故障排查（2026-11-11）

现象：问答返回 `两个 provider 都不可用: HTTP 401 ... The API key format is incorrect`（方舟 request id）。

根因（三个叠加）：
1. `settings.json` 的手动覆盖是**启用**状态，但 `token` 是空字符串
2. `resolve_provider` 在 override 没 token 时会**借用 ccSwitch 的 token**——而那份 token 属于 MiniMax，
   却被发到方舟端点，于是 401"API key 格式不正确"
3. 即便填对方舟 coding 套餐的 key，`doubao-seed-2.0-lite` 也**不在该套餐内**（实测 404 UnsupportedModel），
   同一 key 用 `ark-code-latest` 正常

修复：
- `resolve_provider`：token 只在与 override **同端点**时复用；不同端点且无 token → 整体忽略 override、回落 ccSwitch
  （附回归测试，旧测试编码的正是 bug 行为，已改写）
- `catalog`：无 token 的手动条目不再出现在模型选择器里（选了必 401）
- 失败信息改为列出**实际尝试过的 provider 与模型**：`回答失败（已尝试 2 个 provider：…）：<原始错误>`
- 清理用户配置：备份 `settings.json.bad-override.bak` 后把 `enabled` 置 false，回落 ccSwitch 当前 MiniMax

### 设置界面与模型名归一化（2026-11-11）

- 新增 `SettingsPanel.vue`：标题栏 ⚙ 打开；可填 baseUrl / model / token / vision / provider 名；
  **保存前校验**（启用覆盖时 url、model、token 缺一不可，空 token 会被直接拦下）、**测试连接**（发一次
  `max_tokens=8` 的请求，把服务端原始错误显示出来）
- `test_llm_connection` 命令：走 `connection_target()`（覆盖配置或当前解析结果），20s 超时
- **模型名归一化**：ccSwitch 写入的 `MiniMax-M3.1-Flash[1M]` 带 Claude Code 的上下文提示后缀，端点直接
  返回 `unknown model`。归一化现在放在 `config::normalize_model`，激活 provider / 手动覆盖 / failover
  三条路径全部经过它（之前只有模型目录剥了后缀，聊天仍会 400）
- 测试：Rust 172 项（+7：校验 4 / 连接目标 2 / 归一化 1）、前端 200 项（+5 设置面板）

### 检索空窗策略（2026-11-11 审定）

按评审决定：**过滤后没有证据就不给模型片段**，不做"覆盖率不足也硬塞 N 条"的降级。
两条约束已用测试锁住：
- `retrieval::search` 在所有命中都被判为噪音时返回空（`returns_nothing_when_every_hit_is_noise`）
- `llm::build_request_body` 在 `retrieved` 为空时不得输出 `【课程资料片段】` 块
  （`omits_the_quotation_block_when_nothing_was_retrieved`）

### P3（2026-11-11 完成，除偏好设置）

- `src-tauri/src/meter.rs`：token 估算（中文 1.6 字/token + 8 开销）、压力 = 估算/预算、阈值 0.8、保留比例 0.16；
  **用 provider `message_start` 里的 `usage.input_tokens` 反向校准**（EWMA，写入 `meta.chars_per_token`），异常样本丢弃
- `src-tauri/src/compaction.rs`：纯规划（折叠最老的一段、至少保留 4 条）与 `<compacted-summary>` 渲染
- `store`：`compactions` 读写、`messages_after(seq)`
- `service`：`compaction_candidate()`（无网络，可测）→ `maybe_compact()`（调 `llm::complete` 摘要，失败只记日志）→
  `apply_compaction()`；`record_usage()` 校准；`prepare_turn` 只回放压缩点之后的消息并带上摘要
- **跨会话召回**：`store.search_message_history()` 在消息表上按查询词项扫描（数量级小，不另建索引），
  命中后自动带出同轮的助手回答；`build_request_body` 渲染 `【之前问过（来自更早的对话，可能不准确）】`
- 触发时机遵循 DSH：**上下文压力触发**（HistOry 预算 7.5k tokens）而不是会话结束；摘要失败不影响回答
- 测试：Rust 200 项（新增 23：meter 6 / compaction 6 / store 3 / service 4 / llm 3 / commands 3 — 含召回配对）

**未做**：偏好设置页（用户画像）——按设计，偏好应由用户显式设置，自动抽取被明确否决；留待需要时再开。

### 视频字幕（2026-11-11）

老师口音导致听不清，加上与播放同步的转写字幕：

- 复用已有 `transcript.rs`（原本供 ±2 分钟上下文用）：新增 `Line`、`lines()`（去空白段、去 Whisper 的片头幻觉句）、
  `find_file()`（优先 `pNN_result.json`，回落 `pNN - 【…】_result.json`）
- 新命令 `load_transcript_lines(episodeId)`；16 集全部可解析，共 **66,233 行字幕**
- 前端 `lib/subtitles.ts`：二分查找"当前行"，行结束后**再停留 2.5 秒**避免字幕闪烁；纯函数，5 项测试
- `SubtitleCaption.vue`：视频底部半透明叠层，显示上一行（暗）+ 当前行（亮）
- 视频工具栏新增「字幕开/关」，选择存 localStorage

### 转写稿术语纠正（2026-11-11）

老师口音 → Whisper 系统性同音错字。做法是**确定性词典**（不调模型），在 `Transcript::from_json` 这一个入口
纠正，于是字幕、检索片段、±2 分钟上下文三处同时变准。

- `src-tauri/src/corrections.rs`
  - 繁体字表 **268 条**（用 opencc 对 16 集语料逐字比对生成，按出现次数排序，如 個1015/這869/們316）
  - 短语表：证据来自对真实语料的统计，每条都带次数注释
    - 举证 351 → 矩阵；主任 445 + 主动 381 → 矩阵；矩正 235 → 矩阵；主政 181 → 矩阵
    - 内极 377 → 内积；相量 347 → 向量；转值 343 → 转置；航向量 → 行向量
    - 共和转值/供额转置/功额转置/额转置 → 共轭转置；供额/功额 → 共轭
    - 若当先举证 → 若当型矩阵；动向式 49 → 多项式；楼上/路当/楼档 → 若当
    - 对角症 89 → 对角阵；相似变化 → 相似变换；方针锁 → 方程组；数于 → 数域 等
  - **不动点迭代**：短规则可能生成更长规则的输入（`转值→转置` 把「功额转值」变成「功额转置」，
    而「功额转置→共轭转置」已经跑过），因此最多迭代 5 轮到稳定 —— 这是本次踩到的真 bug
- Whisper 幻觉过滤：片头口播（请不吝点赞…）、重复串（担担担担/楼档楼档/明镜与点栏目）在解析时直接丢弃，
  字幕与索引都不再出现
- `COURSE_INDEX_VERSION` 进签名：内容管线一变就自动重建索引（当前 v5）
- 效果（真实库）：上述错字在 3839 个片段中全部为 0；`共轭转置` 从 80 → 116，`若当标准形` 命中 §3.4，
  `共轭转置是什么` 命中 §4.2
- 测试：Rust 214 项（corrections 9 + transcript 解析/幻觉过滤）

### 字幕区按视频区域动态定高（2026-11-11）

字幕不再是覆盖层，也不再固定占一条：`lib/subtitles.ts::subtitleRowHeight(stageW, stageH, aspect)`
先算视频按 `object-fit: contain` 渲染后**剩下多少黑边**，字幕行就用这块空间（96–340px，且不超过面板 45%）；
如果画面已经撑满高度（没有黑边），才从视频区切 150px，视频等比缩小——两种情况下都不会压住画面。

- `VideoPlayer` 在 `loadedmetadata` 时上报真实宽高，`App.vue` 用 `ResizeObserver` + `window.resize`
  跟着面板拖拽/窗口缩放重算；开关字幕、换集（宽高比可能变）也会重算
- 测试：`subtitleRowHeight` / `subtitleRowShare` 5 项（有黑边用黑边、无黑边切片、超高封顶、退化输入）
