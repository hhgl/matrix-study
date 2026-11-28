# 论文里的公式详解与前置知识补课（P1 设计稿）

- 日期：2026-11-28
- 状态：已确认要做（用户选择「先写设计稿再做 P1」）
- 默认难度档：**直觉版**（可切到本科版 / 严格版）
- 关联：`docs/superpowers/specs/2026-11-22-paper-reader.md`

## 1. 要解决的问题

读者数学基础一般，读论文时：

1. **看不懂单个公式**——不知道每个符号是什么、这一步为什么成立；
2. **不知道缺什么前置知识**——例如读到 concentration inequality，不知道要补期望/方差/马尔可夫不等式；
3. 划词翻译只能给译文，不解释逻辑，也不能"从零讲"。

目标：把公式当课文讲，输出 **直觉 → 符号 → 推导 → 前置知识 → 易错点/自测** 五段结构，可折叠、可分档、可追问。

## 2. 用户流程

```
读论文 → 点工具栏「公式解释」→ 在 PDF 上框住公式（可留一点边距）
      → 中间栏切「公式」页签，出现骨架卡（缩略图 + 页码）
      → 8–15 秒返回卡片：
         [直觉]  [符号表]  [推导步骤]  [前置知识]  [易错点 · 自测]
      → 每段可折叠；顶部可切「直觉 / 本科 / 严格」
      → 每步「追问这一步」→ 自动把该步 + 上下文填进问答框
      → 底部：复制 LaTeX / 存为笔记 / 跳回页面
```

缓存：同一公式（同页、同区域、同图）再次打开**不发请求**，直接读库。

## 3. 为什么用图像而不是文本

PDF 文本层抽出的公式会丢结构（`\sum`、上下标、分式变平排），不可靠。框选成 PNG 交给视觉模型，识别与讲解一体；同时把**该页公式前后的句子**作为文本上下文一并传入，帮助模型判断"这个式子在这里干什么"。

## 4. 数据模型

SQLite `SCHEMA_VERSION = 12`，新增：

```sql
CREATE TABLE formula_explanations (
  id TEXT PRIMARY KEY,
  course_id TEXT NOT NULL,
  pdf_page INTEGER NOT NULL,
  fingerprint TEXT NOT NULL,          -- FNV-1a(image bytes + level)
  level TEXT NOT NULL,                -- intuition | undergraduate | rigorous
  latex TEXT NOT NULL,
  title TEXT NOT NULL,
  payload_json TEXT NOT NULL,         -- 结构化讲解（见 §5）
  image_path TEXT NOT NULL,           -- data/formulas/<id>.png
  confidence TEXT NOT NULL,           -- high | medium | low
  model TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX idx_formula_course ON formula_explanations(course_id, created_at DESC);
CREATE INDEX idx_formula_fingerprint ON formula_explanations(course_id, fingerprint);
```

缓存键：`fingerprint = FNV1a(image_bytes || level)`——不同难度档分别缓存（讲解内容不同）。

图片落盘：`<course>/data/formulas/f-<millis>.png`，课程包自包含，可随时删除。

## 5. 讲解 JSON 契约

模型只输出一个 JSON 对象（无代码块）：

```json
{
  "title": "估计误差随样本数的收敛速度",
  "latex": "\\mathbb{E}[|\\hat{R}(h) - R(h)|] \\le \\sqrt{\\frac{\\log(1/\\delta)}{2m}}",
  "intuition": "样本越多，估计误差以 1/√m 的速度下降；δ 是允许失败的置信概率。",
  "symbols": [
    {"symbol": "m", "meaning": "样本数", "type": "正整数"},
    {"symbol": "\\delta", "meaning": "置信参数，失败概率上界", "type": "(0,1)"}
  ],
  "steps": [
    {"title": "从期望误差出发", "latex": "\\mathbb{E}[|\\hat R - R|]", "why": "先看绝对误差的期望，后面才能用集中不等式。"}
  ],
  "prerequisites": [
    {"concept": "期望", "one_liner": "随机变量的加权平均", "why_here": "误差的期望就是长期平均误差"}
  ],
  "pitfalls": ["δ 越小界越松，不是越精确", "这里只给了期望界，不是每条样本都成立"],
  "check": {"question": "样本数翻 4 倍，误差上界大约变成多少？", "answer": "约一半（1/√4）"}
}
```

约束（写进 prompt）：

- 只解释**画面里看得清**的内容；看不清的符号写 `?` 并降低 `confidence`，禁止编造
- `steps` 每步必须给 `why`（为什么可以这一步），不能只抄原文
- `prerequisites` 限 2–3 个，`one_liner` 必须是初学也能懂的一句话
- LaTeX 只用 `$...$` / `\\begin{aligned}` 合法语法，不使用 `\\begin{document}`
- 难度档决定内容：`intuition` 不写推导（steps 为空）；`undergraduate` 给 3–6 步；`rigorous` 需指出假设与边界情况

## 6. 后端接口

```
explain_formula(course_id, pdf_page, image_base64, context_text, level?, force?) -> FormulaExplanation
list_formula_explanations(course_id, limit?) -> FormulaExplanation[]
delete_formula_explanation(id) -> bool
```

- 非论文/课程不匹配 → `只能解释当前论文里的公式`
- 空图 → `图片数据为空`
- 并发互斥（沿用 `analysis_busy`）：`上一张还在识别中，请稍候`
- 模型不支持图片 → 由 `explain_vision_error` 包装成「当前模型不支持图片识别…」
- 事件 `formula-progress`：`{state:"running"|"done"|"failed", detail}`

## 7. 前端

- `PdfViewer`：新增 `formulaMode`，复用已有框选层（`select-layer`），框选完成 emit `formula-select(rect)`，由 App 裁图
- 中间栏页签（论文模式）：`论文 | 速览 | 公式 | 笔记`；「公式」显示最近一条 + 历史列表
- `FormulaCard.vue`：
  - 顶部：标题 + 难度切换（直觉/本科/严格）+ 页码角标 + 置信度
  - 五段可折叠（默认展开「直觉」「符号表」；推导、前置、易错默认折叠）
  - 步骤用 KaTeX 渲染，每步右侧「追问这一步」
  - 底部：复制 LaTeX / 复制讲解（Markdown）/ 存为笔记 / 重新生成（Shift）
- 骨架屏 + 错误横幅（可重试）

## 8. 测试计划（TDD）

Rust（`formula.rs` + service + store）：

1. `parse_explanation`：完整 JSON / 代码围栏 + 前后废话 / 缺字段给默认 / 无 JSON 报错 / 空 steps 合法
2. `explanation_prompt`：包含难度档要求、上下文句子、看不清写 `?` 的约束
3. service：mock 服务返回 → 写库 + 图片落盘；同图第二次直接命中（不请求）；level 不同不命中
4. service：非视觉模型 400 → `explain_vision_error` 包装
5. store：schema v12 迁移、按 course 列表、删除
6. 注册守卫测试自动覆盖新命令

前端：

1. `FormulaCard.test.ts`：五段渲染、折叠交互、难度切换 emit、追问 emit、复制 Markdown 含 LaTeX
2. `formulas` store：analyze 插到最前、缓存命中不重复、错误进 error
3. `pdfFormula.test.ts`：PdfViewer 有公式模式与 emit 接口

## 9. 分期

- **P1（本稿）**：公式详解卡 + 三档 + 缓存 + 追问这一步 + 存为笔记
- **P2**：论文导入时生成「前置知识」清单（`data/math_prereqs.json`），速览页可点开概念讲解（跨论文复用）
- **P3**：自测判分、复习队列、公式笔记导出 Markdown 汇总

## 10. 风险与对策

| 风险 | 对策 |
|---|---|
| 多行/矩阵公式识别错 | 卡片始终显示原图缩略；低置信度提示「识别存疑，请对照原图」；看不清写 `?` 不编造 |
| 讲解"看起来对但错的数学" | 步骤必须给 why；提供「追问这一步」让用户就地质疑；严格档要求列假设 |
| 成本 | 单公式 $0.01–0.03，按 (课程,页,图,难度) 缓存；一篇 20–40 公式约 $0.3–1 |
| 速度 | 首次 8–15 秒，骨架屏 + 历史列表可先读缓存 |
| 前置知识判断不准 | 只给 2–3 个候选，标注"如果已掌握可忽略" |

## 11. 验收标准

1. 框选一个公式 → 10 秒内出现卡片，五段齐全，公式用 KaTeX 正确渲染
2. 同一公式再次打开 → 200ms 内从缓存返回，不发网络请求
3. 切到「本科版」→ 有步骤；切回「直觉版」→ 无步骤，内容来自缓存
4. 「追问这一步」把该步 LaTeX + 上下文填进问答框
5. 非视觉模型时报错文案准确，不静默失败
6. `cargo test` / `vitest` / `npm run build` 全绿
