# 长期记忆管理 + Studio 产出物 —— 待办

日期：2026-12-22
状态：**待办（用户要求先不落地，需再研究）**

## 背景

研究页两个面板的现状调研结论（2026-12-22）：

**长期记忆已实现约 90%**，链路完整：
- 存储：`agent_memories` 表（`store.rs:346`，schema v20）
- 工具：`save_memory` / `search_memory`（`agent.rs:602`/`agent.rs:614`，工具定义 `agent.rs:835`，内容上限 1200 字）
- 召回：每轮按 `memory.rs:48 scopes()`（conversation → notebook → 每篇 paper）检索注入系统提示（`agent.rs:1497-1501`）
- 写入作用域 `primary_scope`（`memory.rs:71`）：专题 > 单篇 > 会话；同 scope 同标题 upsert（`memory.rs:129`）
- UI：面板列出/删除（`ResearchAssistant.vue:747-763`；`list_agent_memories` / `delete_agent_memory`）

缺口：面板无手动新增/编辑；ark 模型「记住…」→ save_memory 端到端未验证；保存成功无 UI 反馈；无批量清空；无全局作用域。

**Studio 仅占位**：`studioCards` 4 张卡 = 预填 prompt 快捷提问（`ResearchAssistant.vue:637`），右侧列表 = 专题笔记末 8 条；没有 NotebookLM 式产出物持久化。

## 方案 A：长期记忆管理补齐（估 1–2h）

| 能力 | 做法 |
|---|---|
| 手动新增 | 面板输入框（标题+内容）→ 新 `save_agent_memory` 命令 |
| 编辑 | 点条目编辑，复用 `remember()` upsert |
| 按作用域分组 | 面板按 本会话/专题/单篇 分组展示生效范围 |
| 批量清理 | 按 scope 清空 + 一键全清 |
| 容量提示 | 面板头部「N 条」，超阈值提示清理 |
| 保存反馈 | 本轮存了记忆时回答卡片显示「已记住 N 条」徽标（`turn.context.memories` 已有计数） |
| 提示硬规则 | 系统提示加「用户说记住/记下/以后注意 → 必须调用 save_memory」 |
| E2E 验证 | 真实 LLM：说「记住：…」→ 面板出现该条 |

设计决策点：`global:` 全局作用域（跨库生效，如用户偏好）——v1 先不做，等真实使用确认有跨库需求再加。

## 方案 B：Studio 产出物（估 3–4h）

1. 新表 `studio_artifacts`（schema v22 迁移）：kind（report/mindmap/flashcards/quiz）+ title + markdown + source_ids + conversation_id
2. 4 张卡片改「生成即入库」：走现有 research 流程，完成后自动存为对应类型 artifact
3. Studio 面板按类型列出，点击用现有阅读器弹层打开，可删、可转存专题笔记
4. 闪卡/测验 v1 渲染 markdown 即可，不做翻转交互

不推荐：思维导图接外部 mind-map 工作台（跨应用依赖重）、音频概览（无 TTS 管线）。

## 待研究问题（落地前先想清楚）

1. ark/deepseek 模型实际是否可靠触发 `save_memory`（说一句「记住」实测）；不可靠时提示词要改到什么程度
2. 手动新增与模型写入的标题冲突规则（同名覆盖还是允许并存）
3. 记忆条数上限策略：无上限 + 提示清理，还是硬上限（如每 scope 50 条）
4. Studio 卡片生成的 artifact 与「保存到专题」笔记的关系：并存还是 Studio 取代该入口
5. 闪卡/测验是否值得结构化存储（JSON 字段）而非纯 markdown
