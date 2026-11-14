# 课程包格式（Course Package）

一个课程就是**一个目录**：视频、教材 PDF、转写稿、章节索引全在里面。应用只通过
`~/Library/Application Support/com.matrixstudy.app/library.json` 知道有哪些课程、
当前在用哪一门。移动/备份课程 = 移动目录 + 改 `library.json` 里的 `path`。

## 1. 目录结构

```
<课程根目录>/
├── course.json                  # 可选，课程元信息（标题/教师/来源）
├── textbook.pdf                 # 可选，教材；也可以放任意 pdf（取目录里第一个）
├── handouts/                    # 可选，分册讲义（OCW 导入时生成）
│   ├── 01-Syllabus.pdf
│   └── 02-Section 6 The Law of Large Numbers.pdf
├── data/
│   ├── index.json               # 章节索引，缺失则自动生成占位索引
│   ├── courseware.json          # 可选，视觉抽帧得到的「第几页/第几秒讲什么」
│   ├── labels.json              # 可选，讲义标题覆盖表（见 §5）
│   └── derivations/             # 可选，视频截图识别的推导（缓存 + 原图）
├── p01 - 01 概率空间.mp4         # 视频；文件名即 episode 的视频文件
└── transcripts/
    └── p01_result.json          # 可选，与该集同 id 的 Whisper 转写稿
```

约定：

- `data/derivations/` 由「推导」页签写入：每次截图识别生成 `d-<毫秒>.png`（原图）
  和一行 `derivations` 记录（图像指纹、集、秒数、章节、页码、LaTeX 步骤）。
  同一帧再识别会直接命中缓存；删掉这个目录只是丢失历史卡片，不影响其它功能。
- **视频文件名不要求规则**，只要 `index.json` 里的 `videoFile` 与磁盘一致。
- **转写稿文件名 = episode id + `_result.json`**（如 `p01_result.json`），
  内容见 §6。没有转写稿的集，字幕面板显示「本集暂无字幕」，问答仍可用视频帧/讲义。
- `data/` 与 `transcripts/` 的位置可以被 `library.json` 里的 `dataDir` /
  `transcriptDir` 覆盖（用于把数据放在别处，例如当前这台机器上的 `matrix-theory`
  课程就把 `dataDir` 指到了仓库的 `app/src/data`）。

## 2. `library.json`（应用级，不是课程包的一部分）

位置：`~/Library/Application Support/com.matrixstudy.app/library.json`

```json
{
  "activeCourseId": "ocw-apfc091",
  "courses": [
    {
      "id": "ocw-apfc091",
      "title": "通訊高等機率（NYCU OCW）",
      "instructor": "陳伯寧",
      "path": "/Users/hangl/Videos/OCW-通訊高等機率-109",
      "dataDir": null,
      "transcriptDir": null,
      "pageOffset": 0
    }
  ]
}
```

| 字段 | 必填 | 说明 |
|---|---|---|
| `activeCourseId` | 是 | 当前课程 id；必须存在于 `courses` 中 |
| `id` | 是 | 唯一、稳定（用于会话隔离、检索隔离、chunks 的 `course_id`）；建议 `[a-z0-9-]` |
| `title` / `instructor` | 是 / 否 | 显示名与系统提示词里的「授课：」 |
| `path` | 是 | 课程根目录（绝对路径；也可以手写 `~` 外部工具展开后的绝对路径） |
| `dataDir` | 否 | 默认 `<path>/data` |
| `transcriptDir` | 否 | 默认 `<path>/transcripts` |
| `pageOffset` | 否 | **PDF 页码 = 书页码 + pageOffset**，默认 0 |

删除课程只会从 `library.json` 移除条目，**不会删磁盘文件**；当前课程不能删
（后端返回「不能删除当前正在使用的课程」）。

## 3. `data/index.json`

章节树 + 每集视频的时间轴。字段全部 camelCase。

```json
{
  "textbook": {
    "title": "通訊高等機率（NYCU OCW 109 學年度）",
    "author": "陳伯寧",
    "pdfFile": "textbook.pdf",
    "pageOffset": 0
  },
  "chapters": [
    {
      "number": "",
      "title": "課程講義",
      "sections": [
        { "number": "0.1", "title": "Syllabus", "bookPage": 1, "pdfPage": 1 }
      ]
    }
  ],
  "episodes": [
    {
      "id": "p01",
      "title": "Lec01 The Law of Large Numbers",
      "videoFile": "p01 - 01 大数定律.mp4",
      "transcriptFile": "p01_result.json",
      "durationSec": 7673.7,
      "kind": "",
      "segments": [
        {
          "section": "0.2",
          "videoStart": 0.0,
          "videoEnd": 7673.7,
          "bookPage": 4,
          "pdfPage": 4,
          "summary": "",
          "confidence": "auto",
          "evidence": ""
        }
      ]
    }
  ]
}
```

要点：

- `textbook` 是**主教材**（检索、问答引用都用它）；`textbook.pdfFile` 是相对课程根目录的文件名，页面跳转用 `pdfPage`。
- 可选 `textbooks` 数组用于放**多本可切换的读物**（例如讲义 + 参考书）。第一本仍是 `textbook`，
  前端在 PDF 工具栏显示下拉框，切换时各自记住页码；不写这个字段的旧课程行为不变。示例：

```json
{
  "textbook": {
    "title": "EE4-65/EE9-SO27 Wireless Communications — Lecture Notes",
    "author": "Bruno Clerckx (Imperial College London)",
    "pdfFile": "EE4-65-lecture-notes.pdf",
    "pageOffset": 0
  },
  "textbooks": [
    { "title": "…Lecture Notes", "author": "…", "pdfFile": "EE4-65-lecture-notes.pdf", "pageOffset": 0 },
    { "title": "Fundamentals of Wireless Communication (Tse & Viswanath)", "author": "…", "pdfFile": "reference-tse-viswanath.pdf", "pageOffset": 0 }
  ]
}
```
- `chapters[].number` 可以为空字符串：左侧树只显示章节标题，不显示「第 0 章」。
  OCW 导入生成的就是单章「課程講義」。
- 每本读物自己的页码放在 `sections[].pages` / `segments[].pages`（键 = PDF 文件名），例如
  `"pages": { "reference-tse-viswanath.pdf": 26 }`；主教材仍用 `pdfPage`，切换读物时前端按当前书取页。
- `sections[].number` 必须在 `episodes[].segments[].section` 里被引用，
  否则该小节无法跳到视频（前端会退化为「最近的小节」）。
- `segments` 是**时间轴片段**：`videoStart`–`videoEnd` 对应 `section`。
  想让「点讲义即播放对应讲次」，就给该集一条覆盖整集时长的 segment，
  `section` 指向那节讲义（OCW 导入就是这样做的）。
- `kind: "review"` 标记习题课/复习课（不影响播放，前端用来分组）。
- `confidence`：`high`（VLM 高置信）/ `auto`（程序生成）/ `""`。

### 占位索引

目录里没有 `data/index.json` 时，添加课程会**自动生成**一个占位索引：

- 一章「全部视频」，每集一节（`v01`、`v02`…）；
- 每集一条覆盖整集时长的 segment；
- `textbook.pdfFile` = 目录里第一个 PDF（没有则为空字符串，前端显示「该课程没有 PDF 教材」）。

占位索引是「可被覆盖」的：之后跑自动分章（或重新导入）会重写它；
手写的索引不会被自动分章覆盖（后端返回「这门课程已经有章节目录，跳过自动分章」）。

## 4. `course.json`（可选）

只放元信息，随时可删（删了标题退回 `library.json` 的 `title`）：

```json
{
  "title": "通訊高等機率（NYCU OCW 109 學年度）",
  "instructor": "陳伯寧",
  "source": "https://ocw.nycu.edu.tw/?post_type=course_page&p=109147"
}
```

## 5. `data/labels.json`（可选）

讲义标题覆盖表，键是讲义下标（从 0 开始，与 `handouts/` 里的顺序一致），
值是最终显示名。用于课程页没有表格、只能用文件名的情况（`02.pdf` → 想显示
「Section 6 The Law of Large Numbers」）：

```json
{
  "labels": ["Syllabus", "Section 6 The Law of Large Numbers"]
}
```

导入时的取名优先级：**labels.json > 课程页表格里的章节名 > PDF 书签 > 文件名推断**。

## 6. `transcripts/pNN_result.json`（转写稿）

```json
{
  "segments": [
    { "start": 0.0, "end": 4.2, "text": "我們先看一下它的證明" }
  ]
}
```

- `start`/`end` 单位秒，必须递增；空文本会被忽略。
- Whisper 有时产出裸 `NaN`，读取时会被当成 `null` 跳过；整份文件的幻觉句
  （「請不吝點贊」「明鏡與吐司」等）会在解析时丢弃。
- 字幕显示前会做术语纠正（繁体→简体 + 同音错字，见 `corrections.rs`）。

## 7. `data/courseware.json`（可选，视觉索引）

抽帧 + 视觉模型得到的「第几页、讲什么」，用于检索和问答引用：

```json
[
  { "episodeId": "p01", "sec": 754, "pdfPage": 31, "topic": "内积空间的定义", "text": "…" }
]
```

存在时会并入课程检索索引（`chunks`），命中后作为「【课程资料片段】」注入回答，
并生成可点击的引用 chip。

## 8. 手工添加一门课（不通过界面）

1. 建目录，放视频/PDF/`transcripts/`；
2. 写 `data/index.json`（或什么都不写，让应用生成占位索引）；
3. 把课程条目加进 `library.json` 的 `courses`，需要时改 `activeCourseId`；
4. 重启应用（或点课程切换器切换到它）。

`index.json` 写错不会崩：解析失败时左侧树为空并在日志里报
`invalid index.json`，修好文件重开即可。

## 9. 通过 CLI 生成 OCW 课程索引

`app/src-tauri/src/bin/build_ocw_index.rs`（`cargo run --bin build_ocw_index -- <课程目录>`）
复用与界面导入完全相同的 `ocw::build_index_with_episodes`：

- 从 `handouts/*.pdf` 数讲义页数（lopdf）与首页标题；
- 从 `p01 - ….mp4` 用 ffprobe 读时长；
- 可选读 `labels.json` / `titles.json` 覆盖标题；
- 产出单章「課程講義」+ 每集一条覆盖全片长的 segment（讲次 ↔ 讲义页码对齐）。

## 10. 版本与兼容

- `index.json` 的 `kind`、`textbook` 之外的字段都带默认值，旧文件能继续读。
- `library.json` 里缺失 `courses` 时按「单课程旧版」迁移：把旧的媒体目录
  `/Users/hangl/Videos/MatrixTheory-Bilibili` 包成 `matrix-theory` 课程。
- `chunks` 表有 `course_id` 列（schema v4）：不同课程的检索结果互不串味；
  会话也有 `course_id`，切换课程后不会看到另一门课的聊天记录。

## `dubbed/`

中文配音产物，可整目录删除（重新点「中文配音」即可再生成）：

- `pNN_zh.wav`：24 kHz 单声道 16 bit 中文音轨（按原视频时间轴对齐）
- `pNN_zh.mp4`：配音版视频（视频流直接复制，音轨换成 AAC）

中文字幕写在 `transcripts/pNN_zh_result.json`，格式与英文转写稿相同。
生成命令：`cargo run --bin dub_lecture -- <course-id> <episode-id> stella`。
