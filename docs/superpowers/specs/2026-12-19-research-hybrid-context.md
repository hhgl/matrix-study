# 研究助手上下文引擎重构设计（NotebookLM 式混合机制）

日期：2026-12-19
状态：**已实现（P1+P2），lib 604 tests 全绿**
参考：NotebookLM 工程机制分析（统一切片索引 + 按总量动态组合 RAG/长上下文 + 强约束 grounding）

## 1. 现状对照

| NotebookLM 机制 | MatrixStudy 现状 | 判定 |
| --- | --- | --- |
| 统一切片索引（一次建库、带来源标识） | `paper::chunks_from_dir` 每回合从磁盘读 chunk；检索 = 内存关键词打分（`agent.rs:741 passage_score`），非 FTS | 部分具备；检索质量弱但小库够用 |
| 按资料总量动态切换 RAG ↔ 长上下文 | 无。agent 路径永远工具循环检索；research 路径永远 FTS 摘录 | **缺失（核心）** |
| 全量盘点类问题的元数据层 | 仅有 `source_catalog_line`（作者 + arXiv 号）提示；摘要 floor 靠每回合 tool call 现读 | 缺失（每回合重复劳动） |
| 不同任务走不同数据链路 | `ResearchMode` 枚举存在，但装配几乎不分（只有 `breadth_note`，agent.rs:1086） | 缺失 |
| 强约束 grounding + 编号引用 | research：EXTRACT + verified quotes + coverage；agent：`cited_labels` + pool 回填 | 已具备，保留 |
| 勾选来源缩小候选池 | `source_ids` 过滤 | 已具备 |
| 术语别名/多查询召回 | agent 可多次 search 但无引导 | 小缺口 |
| NotebookLM 外接后端 | `notebooklm.rs` binding 已存在（可选外部引擎） | 保留不动 |

结论：grounding 和来源过滤已经是 NLM 级别；缺的是**动态上下文策略**、**元数据缓存层**、**模式化装配**。

## 2. 设计

### D1 元数据卡层（对应“预处理”）

- 新表 `paper_meta(source_id TEXT PK, title, authors, year, abstract, keywords, updated_at)`。
- **lazy 填充**：agent 摘要 floor 现读到的 abstract 顺手回写；下次 survey 直接命中缓存，不再花 tool call。不增加 ingest 成本。
- `source_catalog_line` 优先读 meta 表，miss 才 fallback 现有 hint。
- 总览/对比模式的 seed prompt 注入全量 meta 卡（每篇 ~300 chars，9 篇 ≈ 2.7K），保证“列全”不依赖检索命中。

### D2 动态上下文策略（核心）

`agent::answer` seed 阶段量 corpus：`total_chars = Σ ToolSource.chunks 文本长度`。

| total_chars | 模式 | 行为 |
| --- | --- | --- |
| ≤ 48_000（可配） | 长上下文直读 | 全部 chunks 内联进 seed prompt（按来源分节、带 [S#]），检索工具降级为可选 |
| 48_000 ~ 96_000 | 骨架内联 | 每篇 Abstract + Intro + Conclusion 内联，正文细节仍检索 |
| > 96_000 | 现状 RAG 循环 | meta 卡 + breadth_note + 工具检索 |

阈值放 settings（`research.longctx_chars`），默认 48_000 chars（≈ 24K tokens，保守值，适配 flash 档 128K 窗口）。

### D3 模式化装配

集中在 `agent::answer` seed 阶段：

- General / Compare（总览）→ D1 meta 卡 + 摘要 floor（缓存优先）+ 检索
- CloseReading → D2 直读该篇（单篇几乎总在阈值内）
- ClaimCheck / Reproduction → 现状定向检索 + section 精读

工具集不裁剪（`read_section` 保留供追问），只改 seed 内容与 SYSTEM 引导。

### D4 检索增强（小步）

- SYSTEM 引导多查询：同义词/缩写各查一次（对应 NLM 分析里“术语不统一降低召回”）。
- FTS 化论文检索、向量 embedding、rerank：**暂缓**——库 <100 篇，内存打分无瓶颈；YAGNI。

## 3. 影响面

- `store.rs`：新表 + 迁移（约 80 行）
- `agent.rs`：seed 装配 + meta 读写 + 阈值分支（约 150 行）
- `research.rs`：catalog 复用 meta（约 20 行）
- 测试：约 150 行（meta 回写、阈值分支、骨架内联、模式装配）
- 前端、协议、notebooklm.rs：零改动

## 4. 分期与实现记录

- **P1** ✅：`paper_meta.rs` + store v21（`paper_meta` 表、`paper_meta_list` 按调用序批量读）；agent 摘要现读回写（`capture_abstract`，§Abstract 读取时触发，<60 字拒存）；survey seed 注入 meta 卡（`meta_cards_block`，按目录标签序，摘要截 240 字）；`breadth_note(count, cached)` 全缓存时免读摘要。
- **P2** ✅：`SeedMode::{Full, Skeleton, Retrieval}`；`inline_mode` 按语料总量三档（General/Compare/ResearchGap：≤48K 全文直读 → ≤96K 骨架内联（摘要+末节，总预算 20K）→ 检索；CloseReading 深预算 80K，超了直接检索；ClaimCheck/Reproduction 恒检索）；`inline_text` 贪心整篇内联、放不下的篇目列skip清单；seed 消息永不被折叠（tool_rounds 只折工具轮），预算 ≈24K/40K tokens，占 64K 窗口 37%/62%。
- **P3** 未做（SYSTEM 查询扩展引导一句话，需要时再加）。

### 与原设计的偏差

1. survey 模式含 ResearchGap（跨文献空白分析同样受益于 meta 卡）。
2. **research.rs 非 agent 回退路径未改**：其 20K excerpt 预算会被 meta 卡挤占，且回退路径非 UI 默认；agent 路径才是主链路。
3. 阈值用常量（`INLINE_CHARS_LIMIT=48_000` / `INLINE_CHARS_LIMIT_DEEP=80_000` / `SKELETON_CHARS_LIMIT=96_000` / `SKELETON_SEED_CHARS=20_000`），未做 settings 可配——等真有调节需求再加。

## 5. 不做

向量检索、rerank 模型、逐篇预处理深分析（NLM 也不这么做）；PaperQA 式 per-paper 报告管线。
