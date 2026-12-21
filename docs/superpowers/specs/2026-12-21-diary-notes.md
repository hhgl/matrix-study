# 日记笔记功能设计（借鉴 Quiet 的文件哲学，而非嵌入 Quiet）

日期：2026-12-21
状态：提案（待用户确认后排期）
参考：https://github.com/s1dashu/quiet-md（Quiet，MIT，Rust + GPUI 原生笔记应用，4.4k★）

## 0. 结论先行

**"集成 Quiet 源码/界面"不可行，也不必要；可行且推荐的集成方式是文件层对齐。**

| 路线 | 判定 | 理由 |
|---|---|---|
| A. 把 Quiet 嵌进 MatrixStudy | ❌ 不可行 | Quiet 整个 UI 用 GPUI 在 GPU 上原生绘制，无 WebView、无组件库；MatrixStudy 是 Tauri 2 + Vue 3（WebView 渲染），两者的 UI 层无法互嵌 |
| B. vendoring Quiet 的部分 Rust crates | ❌ 无收益 | 可复用的只有其 markdown/DocxXML 引擎，但日记用不到百万字符编辑器和富文档格式；引入 GPUI 依赖树只为读文件得不偿失 |
| C. **文件层集成（推荐）** | ✅ | Quiet 的核心承诺是"你的笔记就是磁盘上的普通 .md 文件，任何文件夹都能直接加入它的侧栏"。MatrixStudy 把日记也写成这种形态 → 用户装了 Quiet 就把日记文件夹拖进去双端互编辑；没装也完全独立。零依赖、零锁定，MIT 无许可障碍 |
| D. 通过 `quiet` CLI 深度集成 | ⏸ 暂不做 | CLI 面向外部 agent，MatrixStudy 自己的 Rust 后端读写文件即可；硬依赖 Quiet 安装状态得不偿失（其 CLI 也在 beta） |

## 1. 需求

在 MatrixStudy 左侧栏新增「日记」：每天一篇的随笔/学习日志，与课程笔记（NotesPanel）、专题文献库（PaperNotebooks）并存但相互独立——课程笔记是"关于某门课/论文的结构化沉淀"，日记是"按日期的自由书写"。

## 2. 存储设计（文件层，Quiet 兼容形态）

```
~/Documents/MatrixStudy-Diary/          ← 与 MatrixStudy-Papers 并列，用户可见可同步
  2026-12-21.md                          ← 一天一篇，文件名即日期
  2026-12-20.md
  assets/                                ← 粘贴的图片等附件
```

单个文件形态（front-matter 让 Quiet/Obsidian 等任何 Markdown 工具都能读）：

```markdown
---
date: 2026-12-21
mood: good
tags: [V2X, 强化学习]
---

正文，标准 Markdown，支持 LaTeX（前端已有 KaTeX 渲染管线 renderMathText）。
```

写入规则：
- 后端原子写（tmp + rename），写前记录 mtime 快照；保存时若磁盘 mtime ≠ 快照 → 返回冲突，前端提示"文件被外部修改（可能是在 Quiet/Obsidian 里改的）"，提供"刷新 / 强制覆盖"
- 读取时以磁盘为准（derived index 思路：SQLite 只做索引缓存，永不作为数据源）

## 3. Rust 后端（新模块 `app/src-tauri/src/diary.rs`，约 300 行）

Tauri commands（挂进 lib.rs invoke_handler）：

| command | 语义 |
|---|---|
| `diary_list_month(yyyy_mm)` | 返回当月每日摘要 `{date, title(首行), mood, tags, words, exists}`，供月历渲染；扫描目录文件名即可，不读内容 |
| `diary_read(date)` | 读全文；返回 `{content, mtime}`，mtime 作为编辑会话的冲突基线 |
| `diary_save(date, content, base_mtime)` | 冲突检测 + 原子写 + 更新 FTS 索引 |
| `diary_today_draft()` | **MatrixStudy 独有优势**：从 study.db 汇总"今天读了哪篇论文（readings）、听了哪节课（episodes）、问了多少问题（messages）、存了哪些笔记"，拼成一则日记初稿（Markdown 引用块），前端一键插入 |
| `diary_search(query)` | SQLite FTS5 表 `diary_index(path, content)` 增量重建（沿用 P2 检索的 FTS5 设施），返回命中文件 + 片段 |

不做的事：不引入富文本/白板；不做云同步（用户用 iCloud/Git 同步这个文件夹，与 Quiet 用户习惯一致）；不做对 quiet CLI 的调用。

## 4. 前端（`DiaryView.vue`，约 400 行 + 测试）

- 左侧栏「日记」入口（置于「专题文献库」之后）
- 视图：左侧月历（格子标记已写/连续天数 streak）+ 右侧编辑器
- 编辑器第一版用 CodeMirror 6 markdown 模式（或先 textarea + 已有 markdown/KaTeX 渲染预览），刻意不引重型编辑器——日记的写作体验靠"打开即写"，不靠富文本
- 「插入今日回顾」按钮 → `diary_today_draft()`
- ⌘⇧D 打开今天；日期切换自动保存草稿

## 5. 与 Quiet 的衔接（用户侧零配置成本）

装了 Quiet 的用户：Quiet → File → Add Folder → 选 `~/Documents/MatrixStudy-Diary`。此后：
- 在 Quiet 里写（含模板、版本历史、白板）↔ MatrixStudy 日历同步可见（mtime 冲突检测保证互不覆盖）
- Quiet 的 Obsidian 式 `[[wikilinks]]`、标签在纯 .md 上天然存在；MatrixStudy 读写正文文本层，不解析这些扩展，互不破坏

设置页加一行说明文案即可，不做 API 对接。

## 6. 排期

| 阶段 | 内容 | 预估 |
|---|---|---|
| P1 | diary.rs CRUD + front-matter 解析 + DiaryView 月历/编辑器 + 冲突检测 + 单测（Rust+vitest，TDD） | ~1 天 |
| P2 | diary_today_draft 学习回顾生成 + FTS5 搜索 + 图片粘贴入 assets/ | ~1 天 |
| P3 | streak 统计、模板（周回顾）、导出（md/pdf 走现有管线） | 按需 |

## 7. 风险与开放问题

- 用户已有大量日记想导入：Obsidian/Typora 的日期笔记目录结构不一，P2 可加"导入文件夹（按文件名日期归位）"，暂不承诺
- 敏感日记加密：Quiet 有文档锁；MatrixStudy 可后置为可选 AES（存 keychain）——待用户提出再做
- Windows 路径分隔符/中文文件名：文件名固定 `yyyy-mm-dd.md` 纯 ASCII，无风险
