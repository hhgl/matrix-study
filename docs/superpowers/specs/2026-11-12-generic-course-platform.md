# 通用学习平台改造方案（课程包化）

> 目标：把「工程矩阵理论 + B 站视频 + 指定 PDF」这一套，抽象成**任意课程包**：
> 一本书/一套课 = 一个课程包目录，可添加、切换、删除；问答/检索/字幕/PDF/进度都不再假设教材。

## 1. 现状：哪些地方绑死在这门课

| 位置 | 内容 | 处理 |
|---|---|---|
| `app/src-tauri/src/commands.rs:17` | `DEFAULT_MEDIA_DIR = "/Users/hangl/Videos/MatrixTheory-Bilibili"` | 改为从当前课程包解析 |
| `app/src-tauri/src/commands.rs:753` | `data_dir` 默认指向 crate 内 `../src/data`（打包后是资源） | 改为课程包内 `data/` |
| `app/src/data/index.json` | 章节/小节/集数/页码映射（本课程专属） | 迁到课程包，随课程切换 |
| `app/src/data/courseware.json` | 视觉路线生成的课件话题（本课程专属） | 同上，可选 |
| `service.rs:SYSTEM_PROMPT` | 写死「工程矩阵理论课程助教…东南大学周建华教授」 | 由课程包 `course.json` 的 title/instructor 生成 |
| `service.rs:transcripts_dir()` | `<media>/transcripts` | 课程包可配置 `transcriptDir` |
| `paths.rs:MediaRoots` | 视频/PDF 资源根目录 | 每个课程包一个根 |
| 前端 `stores/index.ts`、`stores/linkage.ts` | 启动即加载唯一 index | 切换课程后重新加载 |
| `scripts/*.py`（抽帧/视觉/写索引） | 参数里含本课程路径/章节号 | 抽成「课程导入」可调用步骤（可选） |

## 2. 目标形态

```
课程包（用户任选一个目录）
├── course.json          # 描述：标题、作者、集数顺序、PDF、页码偏移、转写目录
├── videos/              # *.mp4（或按 course.json 里的 videoFile 引用）
├── book.pdf             # 教材（可选）
├── transcripts/         # pNN_result.json（Whisper 输出，可选；没有就无字幕/无检索）
└── data/
    ├── index.json       # 章节树 + 每集小节映射（可空：只有「集」）
    └── courseware.json  # 课件话题（可选，来自视觉处理）
```

`library.json`（应用数据目录，可写）：

```json
{
  "activeCourseId": "matrix-theory",
  "courses": [
    {
      "id": "matrix-theory",
      "title": "工程矩阵理论",
      "instructor": "周建华",
      "path": "/Users/hangl/Videos/MatrixTheory-Bilibili"
    }
  ]
}
```

**迁移**：首次启动若没有 `library.json`，用现有 `data_dir + media_dir` 自动创建一条记录，
`id` 固定为 `matrix-theory`。行为与现在完全一致，用户无感。

## 3. 分期与验收

### P1 课程模型 + 迁移（后端，测试驱动）
- `courses.rs`：`Course`/`Library` 读写（`library.json`）、`add_course(path)`（校验 `course.json`，缺失时按目录内容生成）、`switch_course`、`remove_course`
- `AppState`：`roots/data_dir/transcripts_dir/courseware_file` 全部改为「当前课程包」派生；保留 `app_data_dir/home` 为全局
- 命令：`list_courses` / `active_course` / `add_course` / `switch_course` / `remove_course`
- 迁移测试：无 `library.json` 时自动生成、旧路径全部可用
- **验收**：cargo test 全绿；现有功能零回归（现有 215+ 测试不改语义）

### P2 前端课程切换（MVP）
- 标题栏加「课程」下拉（与模型选择器同风格），列出课程、当前高亮、支持「添加课程…」
- 添加课程：文件夹选择（`tauri-plugin-dialog`）→ 扫描目录 → 列出识别结果（视频 N 个 / PDF / 转写稿 M 份 / 章节树有/无）→ 确认
- 切换：重新加载 index、清空当前视频、重建字幕/检索索引状态、会话按课程隔离（`session.course_id`）
- 测试：store 切换后状态重置、扫描结果解析、组件交互
- **验收**：能添加第二个课程目录并切换过去，视频/PDF/字幕/问答可用（章节树可为空）

### P3 导入向导（自动生成 index）
- 扫描 `videos/` 排序 → 生成 `index.json`（`episodes` 齐全、`chapters` 为空或按文件名分组）
- 转写稿自动匹配（`pNN_result.json` ↔ 视频文件序号）
- 可选「运行完整数字化」：抽帧 → 视觉时间轴 → 章节映射（复用 `scripts/`，耗时几分钟，需 API key）
- **验收**：拿一套没有 index.json 的课程（例如另一个 B 站课程）能一键生成可用的集列表并问答

### P4 文案与打包
- 系统提示词由课程包生成；「工程矩阵理论 · 学习」标题、空状态文案、README 全部去课程化
- 脚本随包分发；文档写清课程包规范

## 4. 取舍与风险

- **章节树可以没有**：没有 TOC/视觉处理时，界面退化为「集列表 + PDF + 字幕 + 问答」，
  引用仍可用（章节号显示为空，仅集 + 秒数）
- **页码偏移**：不同 PDF 的印刷页/PDF 页差要标定；`course.json` 里 `pageOffset` 可手填，
  P3 可做「跳到印刷页 n，问用户 PDF 第几页」的一次性标定
- **检索索引**依赖转写稿；没有转写稿时检索自动空转（已有策略：无证据不注入）
- **数字化流水线的质量**（视觉识别章节）随课程变化，属于可选增强，不阻塞 P1/P2
- 不做：多用户、云同步、课程市场（超出范围）

## 5. 顺序建议

先做 **P1 + P2**（约 1.5 天），把「可添加/切换课程」跑通；再按需做 P3 的自动索引；
P4 文案最后统一收尾。
