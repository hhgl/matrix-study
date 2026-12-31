# 通过论文学英语（经典难句精读）设计

状态：设计稿（2026-12-31），待评审；本文不含实现承诺。
范围：本地「论文专题」阅读场景（`PdfViewer.vue` 划词精读已有单句能力；本设计补**整篇级**难句识别与学习闭环）。
相关设计：[多智能体协同研读](2026-12-28-multi-agent-paper-reading-design.md)、[统一上下文内核](2026-12-24-context-refactor.md)。

## 1. 目标与边界

**要解决的事**：论文里长句、难句密集（多重从句嵌套、分词悬垂、名词化堆叠），逐句读太慢，跳过又丢信息。现有划词精读（`annotation.rs` 的 `CloseReading`：structure / words+phonetic / translation / writing{technique, pattern, rewrite, tip}）解决了"读不懂的句子"，但没有回答"**哪些句子值得精读**"和"**读过的句子怎么变成英语能力**"。

**本设计补两件事**：

1. **难句识别（mine）**：整篇扫描，自动挑出 K 句"经典难句"——语法结构典型、句型可复用、术语密度合适——按难度分级，一键批量精读。
2. **学习闭环（learn）**：精读卡片自动派生复习材料（句型仿写、词汇卡、遮盖回忆），接入现有闪卡设施，按间隔复习。

**明确不做（v1）**：
- 不做全文逐句精读（成本失控，且大部分句子不值得）；
- 不做通用英语课程/语法教学（只服务论文阅读场景）；
- 不做发音跟读评分（无音频基建）；
- 不重复造闪卡轮子（复用 Studio flashcards 与 DeckDialog）。

**硬约束**（沿用项目规则）：Rust/Tauri/Vue、SQLite 权威数据、`#[serde(default)]` 向后兼容、新命令独立旧路径、TDD 先行、中文界面。

## 2. 核心概念：什么算"经典难句"

模型按四条标准挑选（写入 prompt，附理由供用户核对）：

| 维度 | 标准 | 例 |
| --- | --- | --- |
| 结构典型 | 含 2 层以上从句嵌套、非谓语链、插入语等论文常见结构 | "We propose X, which…, where…" |
| 句型可复用 | 能提炼出 X/Y/Z 骨架，换个领域还能写 | 让步-转折、方法-结果-含义三段式 |
| 术语密度 | 术语 1–4 个（太少是普通句，太多是列表句） | — |
| 长度适中 | 25–70 词（太短没有结构，太长多为公式/引用堆砌） | — |

**难度分级**（写入卡片，复习排序用）：
- **★★★ 复杂**：3 层以上嵌套或多重非谓语；**★★ 中等**：2 层结构；**★ 简单**：单层修饰。
- 每篇默认挑 8 句（4–16 可调），分布尽量覆盖不同章节（引言/方法/讨论的句型不同）。

## 3. 数据模型

新表 `mined_sentences`（SQLite，权威数据；`SCHEMA_VERSION+1`）：

```sql
CREATE TABLE mined_sentences (
  id TEXT PRIMARY KEY,            -- mine-{ts}-{n}
  course_id TEXT NOT NULL,        -- 论文课程 id
  page INTEGER NOT NULL,          -- 所在页码（跳转原文用）
  sentence TEXT NOT NULL,         -- 原句
  context TEXT NOT NULL DEFAULT '',
  reason TEXT NOT NULL DEFAULT '',   -- 为什么经典（模型理由，用户可核对）
  stars INTEGER NOT NULL DEFAULT 2,  -- 难度 1-3
  status TEXT NOT NULL DEFAULT 'mined', -- mined|reading|done|dismissed
  card_id TEXT,                   -- 关联 highlights 表的精读卡片 id（精读后回填）
  created_at INTEGER NOT NULL
);
CREATE INDEX idx_mined_course ON mined_sentences(course_id, status, stars);
```

精读结果不新表，复用 `highlights.close_reading`（`annotation::CloseReading` 原样）——单句划词精读与批量精读产出同一结构，UI 渲染逻辑共享。

## 4. 流水线（mine → read → learn）

### 4.1 难句识别（mine）

- **输入**：`paper::read_sections` 的全文分节文本（已在，无需新解析）。
- **分组调用**：每 6000 字一组（`paper::split_chunks` 已有句界切分），LLM 返回 JSON 数组 `[{"page":3,"sentence":"…","reason":"…","stars":2}]`。页码由 chunk 起始页推算。
- **收敛规则**：跨组去重（句子前 60 字归一化比较）；超预算时按 stars 降序、章节覆盖优先截断到 K；每章节至多 K/2。
- **成本**：一篇 1.5 万词论文约 3–4 次调用（与速览同级），识别 prompt 不带精读解析，输出很小。

### 4.2 批量精读（read）

- 逐句复用现有精读路径：`annotation::close_reading_prompt` + `CLOSE_READING_SYSTEM` + `parse_close_reading`，结果写 `highlights` 并回填 `mined_sentences.card_id`。
- **并发 3、可取消**（复用协同研读的 `run_step_budget` / cancel 模式）；每句失败重试 1 次，单句失败不阻塞整批（状态留 mined，错误记入 run 日志）。
- 进度事件 `mine-progress {done,total,sentence}` 推前端，复用 TeamPanel 式进度条。

### 4.3 学习闭环（learn）

精读卡片已有 pattern/rewrite，派生三种练习（复用 Studio flashcards 管道生成）：

1. **句型仿写**：给 pattern + 中文提示，用户写英文 → 对照原句 rewrite（LLM 简评一句）。
2. **遮盖回忆**：原句遮住从句/术语（按 structure 分块），看主干补全。
3. **词汇卡**：`words[]` 直接生成中译英卡（含 phonetic）。

复习调度 v1 从简：**不引 SRS 算法**，列表按 `stars DESC, status` 排序，用户手动标记 done/dismissed；后续如需再加间隔。

## 5. UI

**入口**：PaperInsightsPanel 加「学英语」按钮（与速览/深读并列）。

**难句列表**（新组件 `EnglishMiningPanel.vue`，嵌入现有论文侧栏 tab）：
- 按星级分组；每条显示原句节选（首 60 字）、理由一行、状态徽章；
- 点击条目 → PDF 跳页高亮 + 右侧精读卡（复用 MarginNote 精读渲染）；
- 顶部「批量精读」/「生成复习卡」按钮；筛选：星级/状态。

**复习视图**：复用 FlashcardView，卡面新增 `writing.pattern` 型模板（正反面对象已有）。

## 6. Rust 命令（增量，全部独立新路径）

```
mine_sentences(course_id, max) -> Vec<MinedSentence>     // 识别+入库（幂等：已有 done/mined 不重复挖）
list_mined_sentences(course_id, filter) -> Vec<MinedSentence>
read_mined_sentence(id) -> CloseReading                  // 单句精读（内部走划词精读同路径）
read_all_mined(course_id) -> runId                       // 批量精读（事件 mine-progress）
dismiss_mined_sentence(id) / mark_mined_done(id)
```

`mine_sentences` 内部先查已有 highlights.close_reading 的句子避免重复（同一句划词精读过就直接回填 card_id）。

## 7. 测试要点（TDD）

- mine：mock LLM 返回越界页码/重复句/超预算 → 收敛规则；幂等（二次调用不重复）。
- read：单句失败不阻塞；cancel 后状态一致；回填 card_id。
- 派生：words→词汇卡字段映射；pattern 空时跳过仿写卡。
- 前端：列表筛选、跳页高亮联动、批量进度条。

## 8. 实施切片

1. **P0**（~1 天）：mine_sentences + 表 + 列表 UI（只识别，不精读）。
2. **P1**（~1 天）：批量精读 + 进度 + 跳页联动。
3. **P2**（~0.5 天）：复习卡派生 + FlashcardView 模板。
4. **P3**（可选）：专题级跨论文句型汇总（"这 10 篇论文最常用的 20 个句型"——报告智能体模式复用）。
