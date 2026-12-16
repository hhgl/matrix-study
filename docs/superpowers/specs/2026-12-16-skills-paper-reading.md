# 技能加载（Skills）与论文阅读增强设计

日期：2026-12-16
状态：设计草案（待确认后实施）

目标（用户 m19322）：

> 首先设计加载skills的功能，其次加载natureskills，并基于它强化实现论文阅读功能，先看一下已有的能力好好的设计一下

---

## 1. 已有能力盘点（设计的地基）

| 功能 | 位置 | 现状 | 与技能的关系 |
| --- | --- | --- | --- |
| 论文速览 | `paper.rs` `INSIGHTS_SYSTEM`/`insights_prompt` + `service.rs::paper_insights` + `PaperInsightsPanel.vue` | 结构化 JSON：tldr/problem/method/results/limitations/terms；正文预算 6000 字，缓存 SQLite `paper_insights` | 保留，属于"快速概览"，不替换 |
| 句子精读 | `annotation.rs` `CLOSE_READING_SYSTEM` + `commands.rs::close_read_text` + `ReadingPanel.vue` | 句子级**英语学习**：翻译/结构/术语音标/写法，入库 `readings` | 保留，属于语言学习，不是 nature-reader |
| 划词批注 | `annotation.rs::ANNOTATE_SYSTEM` + `PdfViewer.vue` + MarginNote | 翻译 / AI 解释 / 问 AI / 笔记 / 高亮颜色 / 读音 | 可选接入 reader 的 grounding-rules |
| 研究助手 | `research.rs` + `research_history.rs` + `ResearchAssistant.vue` | 6 种模式（general/closeReading/compare/claimCheck/reproduction/researchGap）；≤8 篇；`rank_chunks` 每源取 4 段；`INPUT_BYTES=20_000`；非 general 走"摘录(EXTRACT) → 引文逐字校验 → 综合"；`[S#]` 引文点击跳页；历史存 SQLite | **主要集成点**：加技能选择，把技能作为方法指导注入系统提示 |
| 专题文献库 | `PaperNotebooks.vue` + `paper_notebooks` 表 | 论文分组专题 + 笔记，可发起研究 | 复用（专题提问可带技能） |
| 论文分组 | `LibraryPanel.vue`（`e8d913d`） | 分组 + 关联分析 → `openResearch(groupIds)` | 复用 |
| 设置 | `SettingsPanel.vue` + `settings.rs`（`settings.json`/`selection.json`） | 手动模型覆盖、失败转移、配色 | 新增「技能库」区与 `skills.json` |
| 主视图 | `App.vue`: `mainView: reader/papers/topics/research`，`openResearch(sourceIds?, notebookId?, question?)`，`researchRef.setSources()` | 研究助手常驻 | 增加带技能和模式的快捷入口 |

现状结论：

1. 应用里没有任何"技能（skill）"概念；所有提示词都硬编码在 Rust 里。
2. 研究助手的检索预算（20KB、每源 4 段）与输出预算（综合 3000 tokens）适合问答，不足以支撑"整篇深读"。
3. `PaperInsightsPanel` 只给速览；缺少长文研读产出与"实际读到的范围"声明。
4. 后端无 YAML 依赖；crates.io 可用（`serde_norway = 0.9.42`、`serde_yaml_ng = 0.10.0` 均可）。
5. 本机 `~/.claude/skills/` 有 36 个目录、23 个 `nature-*` 技能；格式统一为 `SKILL.md`（YAML frontmatter `name`/`description`）+ 可选 `manifest.yaml`（`always_load` / `axes` / `references.on_demand` / `quality_tools`）。
6. 应用不执行 Python；部分 nature 技能声明了必须运行的脚本（如 `nature-paper-card` 的 `scripts/prepare_paper.py`、`audit_paper_card.py`）。

---

## 2. 设计原则

1. **技能是"方法说明文本"，不是插件**：只读取、解析、注入提示词，不执行脚本、不获得文件写权限、不改变工具权限。
2. **渐进披露**：发现时只读 frontmatter（名称+描述）；用户预览时才读 SKILL.md 正文与 manifest 工具；真正运行时才加载 always_load / 选定轴 / 按需参考文件，并受字符预算约束。
3. **应用规则优先**：技能指导注入在系统提示中，但应用的硬约束（只用给定材料、`[S#]` 引文格式、引文逐字核验、缺信息写"原文未说明"）始终在最后，冲突时以应用规则为准。
4. **确定性加载**：由功能映射决定加载哪些文件（不做"让模型先选技能再加载"的额外 LLM 轮次）；技能选择由用户显式决定或由快捷入口预设。
5. **只读外部技能目录**：默认直接扫描 `~/.claude/skills`，不复制、不改写、不执行；路径必须留在技能根目录内（允许 `../nature-shared/...` 这种同根引用）。
6. **最小改动**：不新增数据库表；研究历史 JSON 加字段；设置新增一个小 JSON；UI 只加一个选择器和一个设置分区。

---

## 3. 技能加载子系统

### 3.1 目录与设置

- 默认根目录：`~/.claude/skills`（展开 `~` 为家目录）。支持多个根目录，按顺序优先，同名技能先到先得。
- 设置文件：应用数据目录 `skills.json`：

```json
{
  "roots": ["/Users/hangl/.claude/skills"],
  "disabled": []
}
```

- 缺失时使用默认值；根目录不存在不报错，只在发现结果的 `issues` 里提示。
- 候选技能：`<root>/<dir>/SKILL.md`，以及平铺的 `<root>/<name>.md`（与 DSH 约定一致，后者可选支持）。

### 3.2 格式解析

`SKILL.md`：

```markdown
---
name: nature-paper-xray
description: >-
  Read one supplied paper closely ...
---

# Nature Paper X-Ray
...
```

- 用 `serde_norway` 解析 frontmatter 到 `SkillFront { name, description, metadata }`；`description` 支持 `>`/`>-`/`|` 折叠写法。
- `name` 与 `description` 必填；缺失或 YAML 解析失败 → 该目录记入 `issues`（含路径与原因），不影响其他技能。
- 正文是 `---` 之后的内容；读取时保留原文。
- `manifest.yaml`（可选）映射到：

```rust
struct SkillManifest {
    name: Option<String>,
    version: Option<String>,
    description: Option<String>,
    #[serde(default)] always_load: Vec<String>,
    #[serde(default)] axes: BTreeMap<String, SkillAxis>,          // values, default, multi, detect
    #[serde(default)] references: SkillReferences,                // on_demand: [{condition, path}]
    #[serde(default)] quality_tools: Option<serde_json::Value>,   // 存在即标记 requires_scripts
}
```

- 脚本检测：`manifest.quality_tools` 存在且包含脚本项，或技能目录存在 `scripts/*.py` 且 manifest 声明必须运行 → `requires_scripts = true`，该技能在 v1 标记为**不可运行**（仍可预览说明），提示"需要运行本地 Python 脚本，应用不执行脚本"。

### 3.3 数据结构（Rust → 前端）

```rust
// app/src-tauri/src/skills.rs
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillEntry {
    pub id: String,              // 目录名（去重键）
    pub name: String,            // frontmatter name
    pub description: String,
    pub version: Option<String>,
    pub root: String,
    pub path: String,
    pub has_manifest: bool,
    pub requires_scripts: bool,  // v1 不可运行
    pub loadable: bool,          // !requires_scripts && frontmatter ok
    pub warnings: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillIssue { pub path: String, pub message: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillCatalog { pub skills: Vec<SkillEntry>, pub issues: Vec<SkillIssue> }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillFileInfo { pub path: String, pub chars: usize, pub truncated: bool }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDigest {
    pub entry: SkillEntry,
    pub body: String,                 // SKILL.md 正文
    pub files: Vec<SkillFileInfo>,    // 正文 + 已加载文件（顺序即拼接顺序）
    pub text: String,                 // 拼接后的完整提示块内容
    pub warnings: Vec<String>,
}
```

### 3.4 加载算法

```text
load_skill(root, id, query) -> SkillDigest
  dir = root/id
  body = SKILL.md 正文
  manifest = 可选 manifest.yaml
  paths = []
  // 1) always_load，按 manifest 顺序
  paths += manifest.always_load
  // 2) 轴：对每个请求的轴值（如 source_format=pdf-text, paper_type=methods）
  //    取 manifest.axes[name].values[value] 对应文件；未指定轴用 default；multi 可多值
  // 3) 按需参考：由功能映射显式给出的路径（如 references/grounding-rules.md）
  //    v1 不根据 condition 让模型自行挑选
  去重后逐个读取：
    path = normalize(dir.join(rel))
    要求 canonical(path) 在 canonical(root) 之下，否则报错「技能文件越出了技能根目录」
    只允许 .md/.yaml/.yml/.json/.txt，单文件上限 64_000 字节
    写入 SkillFileInfo；累计文字达到预算（SKILL_BUDGET_CHARS = 32_000）后截断并标记 truncated
  缺失 always_load / 指定轴 / 指定参考文件 → 返回 Err（明确缺哪个文件）
  拼接 text：`<skill name="...">` + 正文 + 各文件分节（文件名标题） + `</skill>`
```

- 预算：默认 32_000 字符（约 8k–10k tokens）。`nature-paper-xray` 实际约 10KB 字节，远低于上限；`nature-reader` 全量约 23KB，也低于上限。
- 读取失败、越界、截断都写入 `warnings`；运行时 warning 随结果返回，UI 可展示。

### 3.5 命令与前端

新增 Tauri 命令（`lib.rs` 注册）：

- `list_skills(state) -> SkillCatalog`
- `preview_skill(state, id: String) -> SkillDigest`（按「默认轴 + always_load」加载用于预览，不调模型）
- `set_skill_enabled(state, id: String, enabled: bool) -> SkillCatalog`（写 `skills.json` 的 `disabled`）
- `set_skill_roots(state, roots: Vec<String>) -> SkillCatalog`

前端：

- `app/src/api/index.ts`：`SkillEntry/SkillCatalog/SkillDigest` 类型 + `listSkills/previewSkill/setSkillEnabled/setSkillRoots`。
- 新 store `app/src/stores/skills.ts`（Pinia setup store）：`items, issues, loaded, loading, error, preview, load(), toggle(id), preview(id)`。
- 新组件 `app/src/components/SkillPicker.vue`：props `modelValue: string | null`、`options?: "all" | "readable"`；emit `update:modelValue`；选项「不使用技能」+ 可用技能；不可运行（needs scripts）项禁用并显示原因；选中后下方小字显示技能 description。用于 `ResearchAssistant.vue` 工具条。
- `SettingsPanel.vue` 新增「技能库（Skills）」分区（可拆成 `SkillsSettings.vue`）：根目录列表 + 刷新、技能列表（名称/描述/版本/来源/启用开关/预览）、issues 列表。预览弹层显示 `SkillDigest.files`（加载了哪些文件、字符数、是否截断）与 `warnings`。
- 无数据库表；不引入后台 watcher，`list_skills` 每次实时扫描（36 个目录开销可忽略）。

### 3.6 安全与失败处理

- 只读、不执行、不写回技能目录。
- 路径规范化后做前缀校验，防 `../` 越界与符号链接逃逸；只读白名单扩展名；单文件与总预算上限。
- 技能内容视为"用户安装的方法文本"：包装在 `<skill>` 标记内，系统提示明确"技能与应用规则冲突时以应用规则为准；技能要求未提供的材料或脚本时不得假装完成，需注明"。
- 失败可见：frontmatter 坏 → 技能列表 issue；运行时缺文件 → 命令返回错误，研究助手显示错误气泡，不静默降级。

---

## 4. nature-skills 接入

- **不复制进仓库**：直接扫描 `~/.claude/skills`，用户可随时更新 nature-* 版本；仓库只保留一份"功能映射表"。
- 映射表（代码常量 `SKILL_PRESETS`，`skills.rs`）：

| 功能槽位 | 技能 | 轴 | 按需参考（v1） |
| --- | --- | --- | --- |
| `deep_reading`（论文深读） | `nature-paper-xray` | 无（默认） | 无（evidence-boundary / paper-type-taxonomy 留 P2） |
| `grounding`（基于出处的问答） | `nature-reader` | `source_format = pdf-text`（论文文本来自 `paper_text.json`） | `references/grounding-rules.md` |
| `paper_card`（P2） | `nature-paper-card` | `paper_type = methods` | 依赖脚本，v1 不运行 |
| `reader`（P2，全文中英对照） | `nature-reader` | `source_format = pdf-text` | `references/output-spec.md` |

- 界面文案：技能列表里 nature-* 与普通技能一视同仁；`requires_scripts` 的显示「需运行本地脚本，暂不可用」。
- 因为 manifest 可读，23 个 nature 技能中 `xray`、`reader`（及大多数 only-Markdown 的）无需任何改动即可加载。

---

## 5. 论文阅读增强（P1 范围）

### 5.1 研究助手支持技能

- 请求与历史字段：

```rust
// research_history.rs ResearchRequest / Turn / commands args
#[serde(default)] skill: Option<String>,   // 技能 id；None = 不用技能
```

`Turn` 序列化时保留 `skill`，旧数据缺省 `None`（`#[serde(default)]` 兼容）。前端历史类型加 `skill?: string | null`。

- `research::answer` 增加参数 `skill: Option<&SkillDigest>`：
  - `uses_extraction = mode != General || skill.is_some()`；因此带技能时即使选 general 也走摘录+核验+综合，保证引文可核验。
  - 系统提示拼接顺序：
    1. 现有 `SYSTEM`（[S#] 引用、结论/推断/缺口区分）；
    2. 本轮模式说明 + `evidence_focus`/`retrieval_cues`/`synthesis_instructions`；
    3. 技能块：`"以下 <skill> 块是本地技能提供的阅读方法指导……以应用规则为准"` + `SkillDigest.text`；
    4. 末尾硬约束：只用给定片段、引文逐字核验、缺信息写「原文未说明」、末尾说明实际读到的范围。
  - 上下文预算，技能运行时调整：
    - `SKILL_INPUT_BYTES = 40_000`（vs 普通 20_000）；
    - 每源片段 `SKILL_CHUNKS_PER_SOURCE = 10`（vs 4）；
    - `SKILL_SYNTHESIS_TOKENS = 6000`（vs 3000；extraction 仍 4000）；
    - 仍复用 `fit_prompt` 裁剪，超预算时按 history → notes → passages 顺序裁剪。
  - 论文类来源额外插入「章节目录」片段（来自 `paper::read_sections` 的 section number/title/page，最多 60 条，标为 `[S#] 目录`），让模型知道全文结构并在末尾声明覆盖范围。
  - 结果元数据：`ResearchAnswer` 里增加/沿用 `coverage`，并在 `unavailable` 里标注被裁掉的来源；`Turn.skill` 用于 UI 徽标「技能：nature-paper-xray」。
- `commands.rs` 的 `ask_research`（位于 `research_history.rs`）在加载模型前调用 `skills::load_for_feature`；技能不存在/被禁用/不可加载/缺文件 → 返回明确错误，不调用模型。

### 5.2 界面入口

1. `ResearchAssistant.vue` 工具条新增「阅读技能」下拉（`SkillPicker`，默认「不使用」；`v-model` 绑定 `skill`；`setSources(ids, topicId?, initialQuestion?, initialMode?, initialSkill?)` 第五个参数用于快捷入口预设）。
   - 选择 `nature-paper-xray` 时，若当前模式是 `general` 自动切到 `closeReading`（可再手动改）。
   - 发送请求带 `skill`；历史重放时显示相同徽标；错误气泡沿用现有机制。
2. 论文阅读页（`App.vue`，论文为当前课程时）在「问这篇文献」旁加「深读这篇论文」按钮：
   - `openResearch([active.id], undefined, undefined, "closeReading", "nature-paper-xray")`；
   - 若本地没装该技能 → 提示「未找到技能 nature-paper-xray（可在 设置 → 技能库 查看）」并退回普通「问这篇文献」流程。
3. `PaperInsightsPanel.vue` 底部加一行链接「用 X-Ray 深读整篇 →」做同样跳转；速览条目不变。
4. 结果展示：仍是 ResearchAssistant 的 Markdown 长文（现有渲染器）+ `[S1]` 引文芯片可点击跳页；正文较长时可滚动，无新增存储表。

### 5.3 明确不做（P1）

- 不替换句子精读（`ReadingPanel` 的英文学习）与论文速览（`paper_insights`）。
- 不执行技能里的 Python 脚本；`nature-paper-card` / `statistics` / `reviewer` 等工作流若依赖脚本标记为不可运行。
- 不做自动技能路由（不额外调用 LLM 判断"该用哪个技能"）。
- 不生成 `paper.md` / `source_map.json` / `reader.html` 这些 reader 产物（P2 再议）。
- 不支持技能写文件、联网检索或工具调用。

---

## 6. 数据流（P1）

```text
用户选择技能 + 问题
   │
   ▼
ask_research(request{conversationId, requestId, sourceIds, mode, skill, question})
   │
   ├─ skills::load_for_feature(root, "deep_reading") → SkillDigest（读取 SKILL.md + always_load）
   │     └─ 失败：错误气泡
   ├─ research::answer(..., skill)
   │     ├─ rank_chunks (每源 10 段) + 论文目录片段 → fit_prompt（40KB）
   │     ├─ llm::complete(EXTRACT) → evidence JSON → verify_quotes
   │     ├─ system = SYSTEM + 模式说明 + skill 块 + 应用硬约束
   │     └─ llm::complete(SYNTHESIS, 6000 tokens) → 长文 + [S#]
   ├─ 保存 Turn{... skill} 到 research_conversations
   └─ 返回 ResearchAnswer
```

---

## 7. 阶段划分

**P1（本次实施）**
- `skills.rs`（解析/扫描/加载/预算/路径校验/预设映射）+ 单元测试
- `skills.json` 读写（复用 settings 的风格）
- 命令 `list_skills` / `preview_skill` / `set_skill_enabled` / `set_skill_roots`
- `research_history.rs` + `research.rs` 支持 `skill` 字段与提示拼接、预算调整、目录片段
- 前端：`api` 类型与命令、`stores/skills.ts`、`SkillPicker.vue`、`SettingsPanel.vue` 技能库分区、`ResearchAssistant.vue` 选择器与 `setSources` 预设、`App.vue`「深读这篇论文」入口 + `PaperInsightsPanel.vue` 链接
- 测试：Rust 单测 + mock LLM 的 ask_research 测试 + 前端 store/组件测试 + `npx vitest run` / `vue-tsc` / `cargo test` / `npm run build`
- 用真实 `~/.claude/skills/nature-paper-xray` 对一篇论文手动验证长文效果

**P2（下一阶段，按需）**
- `ResearchAssistant` 增加 compare/reviewer/statistics 类技能映射；`nature-reader` 全文对照产物（`paper.md`/`source_map.json` 存到论文数据目录）
- `nature-paper-card` 16 节卡片：应用用自有解析替代 `prepare_paper.py`/`audit_paper_card.py`，或在用户明确同意时运行外部脚本
- 技能按需参考文件的自动选择（基于 condition 或模型判定）
- `evidence-boundary` / `paper-type-taxonomy` 按论文类型加载

**P3**
- 技能热更新 watcher、用户自定义技能根编辑 UI、技能评分/版本比较、导出 Markdown 研读报告

---

## 8. 测试计划

Rust（`skills.rs`）：
1. frontmatter 解析：折叠 description、缺失 name/description 进 issues、坏 YAML 跳过。
2. manifest 解析：`always_load` 顺序、axes 默认值/多选、on_demand 列表、`quality_tools` 标记 `requires_scripts`。
3. 路径安全：`../nature-shared/...` 同根允许；`../../outside` 拒绝；绝对路径拒绝；符号链接逃逸拒绝。
4. 预算：超 `SKILL_BUDGET_CHARS` 截断并标记；单文件超限拒绝/截断。
5. 多根优先级与去重；`disabled` 列表生效；缺失 always_load 文件报错。
6. `load_for_feature`：`deep_reading` 加载 xray 的 SKILL.md + deep-reading-protocol；`grounding` 加载 reader 的成组文件。

Rust（集成，mock LLM）：
7. `ask_research` 带 `skill` 时：请求体 system 含技能文本与应用硬约束、含论文目录片段、每源片段数=10、max_tokens=6000；不带技能时行为不变。
8. 技能不存在/不可加载 → 错误且不发起网络请求。
9. 历史 Round-trip：旧 JSON 无 `skill` 可反序列化；新 Turn 带 `skill` 保存后可重载。

前端：
10. `stores/skills.test.ts`：load/toggle/preview 状态。
11. `SkillPicker.test.ts`：默认不使用、列出可运行技能、禁用需脚本项、选择后 emit。
12. `ResearchAssistant` 请求带 `skill`；`setSources` 预设技能并切模式。
13. `SettingsPanel` 技能库列表与 issue 展示。
14. `App.vue` 深读按钮：技能存在时带参跳转，不存在时提示。

人工验证：
15. 在真实论文上运行「深读这篇论文」，检查：回答结构符合 X-Ray（研究路径/承重设计/公式小例子/证据边界/覆盖范围）、`[S#]` 可跳页、无虚构页码。

---

## 9. 待确认事项

1. 技能根目录：默认只扫描 `~/.claude/skills`（只读），是否需要应用数据目录 `skills/` 作为可写技能副本？——建议 v1 只用 `~/.claude/skills`。
2. P1 只接 `nature-paper-xray`（深读）+ 研究助手技能选择；reader 对照、paper-card、统计/审稿放 P2？
3. 脚本类技能（需要 Python 的）在 v1 一律标记不可运行，是否接受？
4. 默认上限：技能块 32_000 字符、研究输入 40_000 字节、综合输出 6000 tokens，是否需要调小/调大？
