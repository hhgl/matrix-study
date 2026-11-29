# 读 3GPP 协议（像读论文一样）

状态：设计已确认，P1 施工中  ·  2026-11-29  ·  需求来自用户：「像读论文一样增加一个读协议的内容，读 3gpp 的协议。搜索页打开 3gpp 的网站下载，缺省是 5G。」

## 1. 目标

在现有「论文」阅读体验（章节树、PDF 阅读、划词翻译/批注、公式解读、速览、笔记、按课程隔离的会话与检索）之上，增加 **3GPP 规范** 作为一种可阅读的材料：

- 搜索/探索页能直接 **打开 3GPP 网站列出并下载** 某个 TS/TR 的指定版本；
- **默认 5G**：打开就看到 38 系列（NR）的常用规范，Rel 默认取最新；
- 下载后的规范出现在左侧「论文」栏（或独立「协议」分组），点开即像论文一样阅读。

不在本期范围：跨规范引用解析（`see TS 38.331` 跳转）、CR（Change Requests）浏览、Work Item。

## 2. 事实核查（2026-11-29 实测）

| 项目 | 结果 |
|---|---|
| 规范归档目录 | `https://www.3gpp.org/ftp/Specs/archive/<series>_series/<spec>/<spec-no-dot>-<ver>.zip` 直连 **200**，例 `38_series/38.331/38331-j40.zip` |
| 目录页格式 | Apache 式表格：每行 `[图标, 图标, 文件名, 日期, 大小]`，无版本号/Rel 列；按文件名升序，最新在最后 |
| 版本号编码 | 两位：`<major><editorial>`，`major` 1→9,a→10,b→11,…,j→18；`j40` = **V18.4.0**（Rel-18）；`f50` = V15.5.0 |
| 一个 zip 的内容 | **只有一个 .docx**（`38331-j40.docx`，4.6 MB，解压后 `document.xml` 54 MB） |
| DynaReport / 门户 | `www.3gpp.org/DynaReport/38331.htm` → 302 到 `portal.3gpp.org`，门户直连与代理均 **不可达**（000）→ 不依赖 |
| `latest/Rel-18/38_series/` | 200，但目录页不带版本信息；本期用 archive 目录自己算 |
| docx 结构 | `Heading1..6` 共 1501 个；**条款号直接在标题文本里**（`5.8.10.5Sidelink measurement reporting`，数字与标题粘连）；`–XXX-Message` 形式的 ASN.1 消息定义 767 个（无编号）；TOC 条目 1508 条 **自带打印页码**（`3.1Definitions32`） |
| 分页 | docx 没有可靠分页（`lastRenderedPageBreak` 只有 1 个，显式分页 6 个）→ **页码用 TOC 的打印页码**，与纸质/官方 PDF 一致，正好适合引用 |
| 可读性 | pandoc 3.11 本机可用：docx → HTML 14 秒，保留 h1–h4、886 张表、22 处 MathML；本机 **无 LibreOffice / LaTeX**，但 Chrome 可用（HTML → PDF 可行但 1900 页太大） |

**结论**：规范不走 PDF，而是 **docx → HTML 直接在阅读器里渲染**（和论文共用同一套页签/批注/检索），引用锚点用 `§条款号 · p.打印页`。

## 3. 模型：规范是一种 `kind: "spec"` 的课程

复用课程包，不新建模块：

```
<课程目录>/
├── course.json          { title, instructor:"3GPP", source, kind:"spec" }
├── data/
│   ├── spec.json        元数据：spec 号、标题、类型 TS/TR、版本、Rel、发布日期、zip 来源
│   ├── spec.html        pandoc 产出的正文（章节 h1–h6、表格、MathML）
│   ├── index.json       chapters = 规范顶层条款，sections 带 number/title/page
│   └── spec_text.json   分节纯文本（供检索分块，含条款号）
└── source/38331-j40.docx 原件（可删，节省空间）
```

- `Course.kind = "spec"`：前端 `isSpec` 与 `isPaper` 共用「文档模式」布局（隐藏视频栏，中间栏「规范 | 速览 | 笔记」）。
- 页签文案：`规范`（替代「论文」）、`速览`、`公式`、`笔记`。
- 左侧栏：`LibraryFocus` 增加 `"spec"`，图标栏「📄 论文」保留，「📐 协议」新增第三项；或并入论文栏加徽章（见 §7 待决）。

## 4. 后端

### 4.1 `app/src-tauri/src/spec.rs`

```rust
pub struct SpecMeta { spec:"38.331", title, kind:"TS"|"TR", series:38, version:"18.4.0", raw_version:"j40",
                      release:18, published:"2026-09-27", zip_url, docx_name, page_count:i64 }

pub fn parse_spec_id(input:&str) -> Option<(u32,u32)>     // "38.331" / "ts 38.331" / URL 含 38331 → (38,331)
pub fn version_code(v:&str) -> Option<String>             // "18.4.0" → "j40"; "15.5.0" → "f50"
pub fn decode_version(code:&str) -> Option<(String,u8)>   // "j40" → ("18.4.0",18)
pub fn parse_archive(html:&str) -> Vec<ArchiveEntry>       // 文件名 + 日期 + 大小 → 版本列表（去 zip 后缀）
pub fn latest_released(entries) -> Option<&ArchiveEntry>  // 最新 major 的最高 editorial（过滤 drafts 0.0.x？保留但标 draft）
pub fn archive_url(spec:(u32,u32)) -> String
pub fn toc_pages(html:&str) -> Vec<(String,i64)>          // 从 pandoc HTML 的 TOC 段读「标题 → 打印页码」
pub fn sectionize(html:&str) -> (Vec<Section>, Vec<SectionText>)  // 按 h1–h6 切节，页码来自 toc_pages，编号从标题文本剥离
pub fn build_index(meta,&[Section]) -> Index              // chapters = h1（含 Annex），sections = h2..h6，pdf_page=打印页
pub async fn download_zip(client,url,dest,proxy) ; pub fn unzip_docx(zip,dir) -> PathBuf
pub fn run_pandoc(docx, out_html) -> Result<(),String>    // `pandoc <docx> -t html5 --wrap=none -o out`
```

分块：`SectionText` 复用 `paper::chunks_from_sections`（CHUNK 320–900 字），`Chunk.section = 条款号`、`pdf_page = 打印页`。

### 4.2 命令

- `probe_spec(input) -> SpecPreview{spec,title,versions:Vec<{version,code,date,size}>,default:version}`：解析 id → 拉 archive 目录 → 列版本；标题从 zip 内 docx 首个 Heading/`Foreword` 前的标题段取（需要先下载？→ **先只给 spec 号 + 系列 + 版本列表**，标题在下载后补）。
- `import_spec(app,state,input,version?,base_dir?) -> Course`：事件 `spec-progress{stage:"download"|"convert"|"index"|"register",detail}`；流程：定位 zip → 下载 → 解压 docx → pandoc 转 HTML → `sectionize` → 写 `spec.json/index.json/spec_text.json` → `register_course(...,"spec")`。
- `spec_html(course_id) -> String`：读 `data/spec.html` 返回给前端渲染（走 asset 协议亦可：`AssetKind::Spec`）。
- 检索：`service::course_chunks` 增加 `spec::chunks_from_dir`；`course_index_signature` 加 `spec_text.json`。

### 4.3 pandoc 依赖

`pandoc` 是外部可执行文件（本机 `/opt/homebrew/bin/pandoc`）。缺失时：`import_spec` 明确报错「转换规范需要 pandoc：brew install pandoc」，README/DEPENDENCIES 补充；探测顺序 `PANDOC` 环境变量 → PATH。

## 5. 前端

### 5.1 探索页「3GPP」模式

`DiscoverView` 的 `MODES` 增加 `spec`（与「最新 / 搜索 / 作者」并列，或在顶部加「arXiv | 3GPP」分段）。**进入 3GPP 模式默认 5G**：

```
探索 3GPP                      [系列: 5G NR (38) ▾] [Rel: 最新 ▾]
┌ 常用 ─────────────────────────────────────────────┐
│ 38.300 NR 总体描述   38.331 NR RRC   38.321 MAC    │
│ 38.322 RLC   38.323 PDCP   38.214 物理层过程       │
│ 38.211/212/213 物理层   38.101/104 射频   38.401 架构│
└────────────────────────────────────────────────────┘
[ 输入规范号 38.331            ] (查看版本)
版本列表：V18.4.0 (j40) 2026-09-27 · V18.3.1 … · V17.6.0 …
[ 导入并阅读 ]
```

- 系列下拉：`5G NR (38)` 默认、`LTE (36)`、`SA (22/23)`、`GSM (45)`…（本期只需 38 + 手输任意 spec）。
- Rel 下拉：从版本列表推导（`major` 分组），默认「最新」= 最高 Rel 的最高版本。

### 5.2 阅读

- `SpecReader.vue`：渲染 `spec.html`（v-html，套 KaTeX/表格样式），右侧栏章节树点击 → `scrollIntoView` 到对应 `h*`（pandoc 会给标题生成 id）；顶部工具栏：条款号输入框跳转（`5.8.10.5`）、「速览」「笔记」页签。
- 划词/批注/公式：复用 PDF 那套逻辑但事件源是 HTML 选区（`window.getSelection()`）；本期先做**划词翻译/批注**（纯文本，最容易），公式解读对 MathML 可右键「解读这个公式」→ 转 LaTeX（pandoc 可输出 `--to html5 --mathml`，或同时产出 `--to latex` 的片段映射）。
- 速览：`paper_insights` 泛化为 `document_insights`，prompt 相同，输入换成分节文本。

## 6. 分期

| 期 | 内容 | 工作量 |
|---|---|---|
| **P1** | `spec.rs`（解析/下载/解压/pandoc/分节/页码/索引/分块）+ `probe_spec`/`import_spec` 命令 + 探索页 3GPP 模式（默认 5G 常用表 + 版本列表）+ `SpecReader`（HTML 阅读 + 章节树跳转 + 条款号跳转）+ 检索与引用 `§5.8.10.5 · p.1284` | 1.5 天 |
| **P2** | 划词翻译/批注（HTML 选区）、速览、笔记页签复用、公式解读（MathML→LaTeX） | 1 天 |
| **P3** | 跨规范引用识别（`TS 38.331` 文本 → 若已导入则可点跳转）、多版本对照、Rel 切换重新导入 | 1.5 天 |

## 7. 已定（用户 m09123 确认）

1. **侧边栏**：A —— 图标栏新增独立一项「📐 协议」，自己的列表栏只列规范，不与论文混排。
2. **默认版本：按中国移动 / 中国电信的商用版本**。依据：中国信通院与中国移动设计院的公开资料——**5G 核心网现网商用基于 R15**（2018-06 冻结），R16（2020-07）面向 URLLC/行业逐步引入，R17（2022-06）面向 RedCap/物联网，R18 仍在演进（来源：[电信科学 2021《5G核心网面向3GPP R16演进》](https://www.telecomsci.com/zh/article/doi/10.11959/j.issn.1000-0801.2021133/)、[中国信通院 2021](https://www.cs.com.cn/xwzx/hg/202103/t20210324_6149702.html)）。
   → 产品规则（用户 2026-11-29 定稿：**缺省用 R16**）：**默认 Rel-16 的最新冻结版**（`major=16`、取该 Rel 内 editorial 最高的 `x.y.0`；38.331 当前为 `gm0` = V16.22.0，2026-06），Rel 下拉另给 R15 / R17 / 最新(R18) 三档，R16 标注「默认」。上面的商用基线调研保留为背景：若以后要按运营商现网切回 R15，只改 `DEFAULT_SPEC_RELEASE` 与 `spec::DEFAULT_RELEASE` 两处常量。
   注意：`x.y.0` 为冻结版，`x.y.z (z>0)` 是编辑草案（如 `i51` = V18.5.1），**默认永远取 `.0`**。
3. **常用表只放 5G（38 系列）**；其它系列手输 spec 号即可。
4. **保留 docx 原件**：落 `source/<spec>-<ver>.docx`，方便以后换转换器或重新分节。

## 8. 风险

- **pandoc 外部依赖**：缺失时给出安装指引；转换 14 秒/份，首次导入略慢，用进度事件覆盖。
- **页码**：来自 TOC 打印页码，与官方 PDF 一致，但 pandoc HTML 无分页 → 「页」只用于引用显示与定位到条款，不做按页滚动。
- **大文件**：`document.xml` 54 MB，HTML 6 MB；渲染用 `content-visibility:auto` + 懒加载表格图片；检索分块约 1500 节 × 若干块，FTS 建索引 1–2 秒。
- **门户不可达**：不依赖 DynaReport/portal，只用 `ftp/Specs/archive`（直连可达）。
