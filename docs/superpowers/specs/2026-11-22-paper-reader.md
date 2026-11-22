# 读论文功能设计（参考 alphaXiv）

日期：2026-11-22
状态：设计稿，待确认

## 1. alphaXiv 值得借鉴的部分

alphaXiv 的核心是「论文不再是 PDF，而是一个可对话、可锚定的对象」。拆开看是五件事：

| 能力 | alphaXiv 的做法 | 我们是否要 |
|---|---|---|
| 论文入库 | arXiv 自动抓取元数据 + 正文 | ✅ 核心 |
| 结构化速览 | AI 生成的 TL;DR / 方法 / 结果 / 局限 | ✅ 核心 |
| 页面锚定问答 | 回答带页码引用，可跳回原文 | ✅ 核心（我们已有 citation 机制） |
| 选中即问 | 划词 → 解释 / 追问 | ✅ 核心 |
| 图表解读 | 图表抽取 + 视觉模型解释 | ✅（复用已有推导卡架构） |
| 社区讨论 / feed / 研究者主页 | 社交图谱 | ❌ 不做（本地单机、无账号，成本高收益低） |

## 2. 形态选择：论文 = 一种课程类型

**决定：新增 `kind: "paper"` 的课程类型，而不是独立模块。**

理由（逐条对应现有代码）：

1. `courses.rs` 的课程包（`course.json` + `data/index.json` + `textbook.pdf`）天然能装一篇论文：论文就是「只有教材、没有视频」的课程
2. `retrieval.rs` 的 chunks 已按 `course_id` 隔离 → 论文问答直接复用，无需新检索层
3. `sessions.course_id` 已实现会话/记忆按课程隔离 → 每篇论文一个独立对话
4. 前端 `PdfViewer` 已有翻页、框选、resize 自适应；`App.vue` 已有「教材 / 推导」页签、多读物切换
5. 课程切换器、课程状态统计、导入对话框、后台任务取消、事件进度 —— 全部可复用

需要新增的只有三样：**论文元数据**、**不带视频的布局**、**速览/选区交互**。

## 3. 导入链路

```
arXiv ID / URL / 本地 PDF
        │
        ├─ 元数据：抓 https://arxiv.org/abs/<id>（标题/作者/摘要/日期/category）
        │          （export.arxiv.org API 在部分网络下不可达，abs 页面更稳）
        │
        ├─ 正文：优先 https://arxiv.org/html/<id>vN（LaTeXML，标题层级 + LaTeX 公式保留）
        │        没有 HTML（老论文/非 arXiv）→ 回退 PDF 文本（前端 PDF.js 逐页抽取）
        │
        ├─ PDF：保存为 <course>/paper.pdf，用于阅读与图表截图
        │
        └─ 建索引：
             data/index.json          chapters = 论文章节，sections = 小节 + pdfPage
             chunks（SQLite）         每个 chunk 带 {section, page, text}，入库供检索
             course.json              {kind:"paper", arxivId, title, authors, abstract, year, venue}
```

### 章节与页码怎么对齐（难点）

HTML 没有页码，PDF 有页码但顺序是版面流。方案：

1. **PDF 自带书签**（老论文常见）：直接用书签树 → 章/节 + 精确页码
2. **有 HTML 无书签**：取 HTML 的 section 标题列表 → 在 PDF 逐页文本里模糊匹配标题（归一化空白、去编号）→ 命中页即锚点；未命中的节按相邻锚点线性插值
3. **都没有**：按 PDF 页数均分成 N 节（退化为「第 N 节」），至少保证翻页可用

精度预期：**节级准确，页可能差 1–2 页**（和现在参考书「章级精确 + 讲内估算」保持同样的诚实标注）。

## 4. 阅读界面

论文课程激活时，布局自动切到「论文模式」：

```
┌──────────┬────────────────────────────┬──────────────────┐
│ 章节树   │  PDF 阅读器                │  论文速览        │
│ 1 引言   │  ┌──────────────────────┐  │  TL;DR           │
│ 2 相关工作│  │                      │  │  要解决的问题    │
│ 3 方法    │  │      正文            │  │  方法要点        │
│  3.1 ...  │  │                      │  │  主要结果        │
│  3.2 ...  │  └──────────────────────┘  │  局限 / 疑点     │
│ 4 实验    │  工具栏：页码 / 框选 / 缩放 │  术语表          │
├──────────┴────────────────────────────┴──────────────────┤
│ 对话：问论文（检索本论文，回答带 §3.2 · p.7 引用 chip）    │
└──────────────────────────────────────────────────────────┘
```

- 中间栏页签变成「论文 / 速览」（类似现在的「教材 / 推导」）
- 论文模式隐藏视频栏与字幕面板，把宽度让给 PDF + 速览
- 左侧树显示章节，点击 = 跳页
- 课程切换器里论文带 📄 标识；「＋ 添加」增加「论文」入口

### 必做的三个交互

1. **选中文本 → 浮动操作条**：`解释` / `翻译` / `追问`。文本 + 页码 + 小节号作为引用塞进提问框（复用 `chat.setDraft` 与 citation 机制）
2. **框选图表 → 解读卡**：走视觉模型，输出「这张图在说什么 / 坐标与变量 / 结论」，复用 `derivations` 表加 `kind` 字段（`derivation` | `figure`），不新建管线
3. **速览卡**：首次打开自动生成并缓存；按钮「重新生成」；内容用 KaTeX 渲染

## 5. 检索与问答（复用 + 小改）

现有 `retrieval.rs` 已做中文 bigram + FTS5 + bm25 + 覆盖率重排。论文需要两处增强：

1. **chunk 粒度**：按小节切（目标 400–800 字），chunk 元数据加 `section`（如 `3.2`）与 `page`
2. **引用格式**：`[1] §3.2 · p.7`，点击跳 PDF 页（已有 chip 组件，改 label 即可）

额外注入（提升「读懂整篇」的能力）：

- **论文级速览摘要** 作为 system 上下文的一部分（类似 compaction summary 的做法），让回答不必每次重读全文
- **相邻 chunk 扩展**：命中 chunk 的前后各一块一起塞入，避免断章取义

## 6. 数据模型变更

```rust
// courses.rs
pub struct Course {
    ...
    #[serde(default)]
    pub kind: String,          // "" | "course" | "paper"（默认空 = course，向后兼容）
}

// 新增 case：论文专用
// data/paper.json（课程包自包含，可随目录拷贝/删除）
pub struct PaperMeta {
    arxiv_id: String,
    title: String,
    authors: Vec<String>,
    abstract_: String,
    year: Option<u32>,
    venue: Option<String>,
    source_url: String,
}

// SQLite：速览缓存（可重建，不入课程包）
CREATE TABLE paper_insights (
    course_id TEXT PRIMARY KEY,
    summary_json TEXT NOT NULL,   // {tldr, problem, method, results, limits, terms}
    model TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
```

`index.json` 复用现有结构：`episodes: []`，`chapters[].sections[]` 带 `pdfPage`；`textbook.pdfFile = "paper.pdf"`。

## 7. 命令（Tauri）

| 命令 | 作用 |
|---|---|
| `probe_paper(url_or_id) -> PaperPreview` | 解析 arXiv ID、抓元数据、判断是否有 HTML |
| `import_paper(app, state, url_or_id, base_dir?) -> Course` | 下载 PDF/HTML → 建索引 → 注册课程 → 后台建 chunks，事件 `paper-progress` |
| `paper_insights(state, course_id, force?) -> PaperInsights` | 生成/读取速览（缓存） |
| `list_papers(state)` | 课程库里筛出 `kind == "paper"`（可选，前端也能从 list_courses 过滤） |

问答不需要新命令：`chat` 已按当前课程检索，论文课程天然生效。

## 8. 分期与工作量

### P1 核心闭环（约 1.5 天）
- [ ] `Course.kind` + 论文模式布局（隐藏视频栏、左树章节、右速览占位）
- [ ] `probe_paper` / `import_paper`：元数据 + PDF + HTML 正文 + 章节页码对齐
- [ ] chunks 带 section/page，问答引用 `§x.y · p.N` 可跳页
- [ ] 课程切换器 📄 标识 + 添加论文入口（arXiv ID / URL / 本地 PDF）
- [ ] 测试：arXiv abs 页解析、HTML 章节抽取、标题→页码匹配、页码范围断言、导入端到端（本地 mock 站点）

验收：粘贴 `2310.06825` → 几秒后出现论文课程 → 左树章节可跳页 → 问「这篇的贡献是什么」回答带页码引用。

### P2 阅读增强（约 1.5 天）
- [ ] 速览卡（首次自动生成 + 缓存 + 重生成）
- [ ] 选中文本浮动条：解释 / 翻译 / 追问（带页码引用）
- [ ] 框选图表 → 解读卡（`derivations.kind = "figure"`）
- [ ] 术语表（速览的一部分，点击术语可在原文中跳转）

### P3 论文库（约 2 天，可选）
- [ ] 高亮与笔记持久化（`paper_annotations` 表），导出 Markdown
- [ ] 引用与相关论文（arXiv 参考文献解析；Semantic Scholar 需要代理，做成可开关）
- [ ] 多论文对比（选 2–3 篇，生成对比表）
- [ ] 批量导入 arXiv 列表 / 关注作者新论文（需网络，暂缓）

## 9. 风险与对策

| 风险 | 对策 |
|---|---|
| 页锚点不准 | 节级精确即可；UI 标注「页码为定位估算」；有书签则直接用书签 |
| 数学公式在纯文本里乱 | 优先 arXiv HTML（LaTeXML，公式保留 LaTeX alttext）；PDF 文本只用于页码匹配 |
| 扫描版 PDF 无文本 | P1 只支持可选中文本的 PDF；扫描件走「框选 + 视觉模型」，或 P3 加 OCR |
| arXiv 网络不稳 | 导入失败可重试；只有 PDF 也能用（退化为 PDF 文本） |
| 版权 | 只下载 arXiv（作者授权公开）；商业期刊论文需用户自备 PDF |
| 成本 | 速览 1 次调用/篇（约 $0.01–0.03），问答走现有检索；不自动批量生成 |

## 10. 与现有课程功能的边界

- 论文没有视频/字幕/推导帧 → 视频工具栏、字幕面板、ASR 全部不出现
- 论文仍支持：多读物切换（正文 + 附录 PDF）、框选截图、导出、模型切换
- 课程状态统计增加 `pages` 字段（论文显示「37 页 · 12 节」而不是「0 集」）
