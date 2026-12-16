# 上色批注 + 提问/笔记关联到高亮（2026-12-16）

需求（用户原话）：「选中颜色要能够在论文上上色批注，实现全部功能吧。AI提问和笔记要能关联到具体的功能上去」

## 需求理解

1. 划词弹窗里点颜色，论文上的选区**立刻**变成该颜色（所见即所得）；保存的高亮同色；上次选的颜色沿用（像真的荧光笔）。
2. 「向 AI 提问」的回答、「笔记」都记在**这条高亮**上；点论文上的高亮即打开它的批注卡（提问 + AI 回答 + 笔记），卡上可改颜色。
3. 「高亮与笔记」列表同样显示问答，颜色可改。

## 数据层（已完成，测试通过）

- Rust `app/src-tauri/src/highlight.rs`：`Highlight.answer: String`（serde default）、`MAX_ANSWER_CHARS = 20_000`、`normalize_color`、`set_color`、`checked_answer`、`set_answer`；Markdown 导出加 `- AI 回答：`。
- Rust `app/src-tauri/src/store.rs`：schema v18（`highlights.answer TEXT NOT NULL DEFAULT ''`）、`update_highlight_answer(id, question, answer)`（空问题保留原问题）、`update_highlight_color(id, color)`。
- 命令：`set_highlight_answer(id, question, answer)`、`set_highlight_color(id, color)`；`save_highlight` 多一个 `answer`。
- 前端 `app/src/api/index.ts`：`Highlight.answer`、`setHighlightAnswer`、`setHighlightColor`，`highlightsToMarkdown` 输出 `- 疑问：` / `- AI 回答：`。
- `app/src/stores/highlights.ts`：`setAnswer(id, question, answer)`、`setColor(id, color)`（乐观更新，失败还原）。

## UI 设计（待做，按序，TDD）

1. `SelectionPopover.vue`：`const color = defineModel<HighlightColor>("color", { default: DEFAULT_HIGHLIGHT_COLOR })`；父组件 `v-model:color` 即时得知所选色。
2. `PdfViewer.vue` 即时上色
   - 模块级 `let lastPickColor: HighlightColor = DEFAULT_HIGHLIGHT_COLOR` + `const pickColor = ref(lastPickColor)`，watch 回写。
   - 弹窗可见时（`textSel && actionsVisible`）在页面上叠一个 `.hl.pending` + `` `hl-${pickColor}` ``，按 `activeBox`（px）定位。
   - `.page` 加 `picking` 类，CSS `.picking ::selection { background: transparent; }` 隐藏原生蓝色选区。
   - 弹窗可见时 `markBox` 返回 null，避免蓝色 `.sel-mark` 盖住预览。
3. 点高亮开卡
   - `onTextMouseUp(event: MouseEvent)`：选区折叠时，用点击点（相对 `.textLayer` 归一化）命中 `props.highlights` 的 rect → `openHighlight(h)`。
   - `openHighlight(h)`：`textSel = { text: h.text, rect: h.rect, box, scale: pageScale, left: 0, top: 0, flipped: false }`、`textSelPage = props.page`、`actionsVisible = false`、`noteOpen = true`、`emit("highlightOpen", h)`。
4. 新建 `app/src/components/HighlightColorPicker.vue`：7 个色点，props `color`、`label?`，emit `pick(color)`，`data-role="color-dot"` / `data-color` / aria-checked。批注卡与列表复用。
5. `MarginNote.vue`
   - props：`question?`、`answer?`、`answering?`、`color?: HighlightColor | null`；emit `color(HighlightColor)`。
   - 新增折叠段「提问」：问题 + 回答（`white-space: pre-wrap`），`answering` 时显示「回答中…」；问题变为非空时自动展开。
   - header 下加一行颜色（`color` 非空才显示）。
6. `PdfViewer.vue` 透传：props `question?`、`answer?`、`answering?`、`highlightColor?`；emit `color`、`highlightOpen`；传给 `<MarginNote>`。
7. `NotesPanel.vue`：每条加 `HighlightColorPicker`（emit → `store.setColor`）与问答块（无回答显示「（未记录回答）」）。
8. `App.vue`
   - `onPdfAsk`：记 `const turn = chat.messages.length`；`await chat.send(prompt)` 后取 `chat.messages[turn + 1]`，为 assistant 且非空则 `void highlights.setAnswer(record.id, payload.question, reply.text.trim())`；`pendingAnswerHighlight` ref 用于 `answering`。`chat.streaming` 时仍走 `setDraft`（此时不记回答）。
   - `onHighlightOpen(h)`：设 `activeHighlightId` / `activeSelection`、`closeSelectionReading()`；有译文则 `selectionAnnotation = { status: "ready", … }`，否则 `translationSeq` + `annotateText(h.text)`（loading → ready 并 `highlights.attachAnnotation(h.id, …, h.question ?? "")`；失败 → error）。
   - 计算属性 `selectionQuestion` / `selectionAnswer` / `selectionAnswering` / `selectionColor`（按 `activeHighlightId` 从 `highlights.items` 取，无则 null）。
   - `onHighlightColor(h, color)` → `highlights.setColor(h.id, color)`。
9. 验证：`cd app && npx vitest run && npx vue-tsc --noEmit && npm run build`；`cd app/src-tauri && cargo test && cargo build`；重启 dev app 实测；提交（与音标改动分开）。

## 不做

- 对话消息里反向跳回高亮（需要改聊天消息结构）。
- 提问时对话正忙（进了草稿箱）的回答回填。
