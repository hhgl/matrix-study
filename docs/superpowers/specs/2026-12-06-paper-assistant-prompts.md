# alphaXiv 功能观察、公开提示词与开源参考

核验日期 2026-12-06。本文记录公开页面、用户提供的界面截图、官方文档与 GitHub 源码。

## alphaXiv 可观察功能

| 场景 | 可核验行为 | 证据 |
| --- | --- | --- |
| 首页发现 | 访客输入区有附件按钮，示例引导包括阅读推荐、寻找研究者和基于来源的文献综述。 | REA `ev_2d3cca685c2520636ccffa036aecbbeaa2966d7e207e458519ab5a5411b26c5a` · [公开首页](https://www.alphaxiv.org/) |
| 阅读时提问 | 点击论文页的助手按钮会展开同页面板。输入提示说明可针对当前论文提问、选中文本作为引用、输入 `@` 带入其他论文。面板还提供附件、Smart 模式入口和预设问题。 | REA `ev_e1ee573794d4dd52116b73a28d5f07db832f79475b41b0b7ca0191f70c565bfa` · [观察的公开论文](https://www.alphaxiv.org/abs/2612.06223) |
| 模型与搜索设置 | 展开 Smart 菜单后可见 Smart、Pro、自定义模型、独立模型、Web Search 和 Style。观察会话中 Web Search 开关显示开启。 | REA `ev_3ed6a9eadf3a9ad3651e7faab0c6205bbc7ec5014297fd2b7dc704e155432ae2` · [观察的公开论文](https://www.alphaxiv.org/abs/2612.06223) |
| 文献库整理 | 截图里有标题搜索、文献封面卡、上传入口、待读／在读／已读书架。官方 MCP 支持列出文件夹、保存论文及跨文件夹移动。 | 用户截图 · [官方 MCP 文档](https://www.alphaxiv.org/docs/mcp) |
| 文献综述 | 官方 MCP 工作流先寻找论文，再读取正文或报告，并按论文批量提取带页码的支持片段，最后综合结果。 | [官方 MCP 工作流](https://www.alphaxiv.org/docs/mcp#common-use-cases) |

## 提示词记录

### alphaXiv 页面上的用户提问模板

论文页展开助手后观察到四个快捷按钮。以下为中文意译，保留各自研究意图。

1. 将这篇论文与最有竞争力的方法比较。
2. 从直觉讲到伪代码，解释论文中最难理解的部分。
3. 这些作者在发表本文之后做了哪些研究？
4. 离开本文的基准测试设定，哪些假设可能失效？

访客首页还给出了三个提问方向。寻找值得阅读的论文、追踪一个方向上的研究者、生成有来源依据的文献综述。用户截图里的快捷示例另有强化学习微调进展与并行图算法相关工作。来源为上表的两次 REA 观察及用户截图。

网页研究助手实际发给模型的系统提示词、工具路由和请求拼装方式尚未确认。alphaXiv 公开了另一个项目 OpenResearch 的系统提示词，覆盖项目状态、文献工具、实验及产物工作流，并要求以代码文件或运行结果支持结论。这个文件对应 OpenResearch 研究代理，网页版助手是否共用该文件仍未知。[OpenResearch 系统提示词](https://github.com/alphaXiv/OpenResearch/blob/main/SYSTEM_PROMPT.md)

## GitHub 项目与可借鉴实现

| 项目 | 公开源码或文档 | 对 MatrixStudy 的用途 |
| --- | --- | --- |
| PaperQA2 | 公开提示文件包含片段摘要、相关性评分与回答模板。片段阶段先产出证据，具体数字、公式和引文可随摘要保留。 | 将现在的直接问答拆为「提取证据 → 综合回答」，并用自己的页码或条款定位。 [提示词源码](https://github.com/Future-House/paper-qa/blob/main/src/paperqa/prompts.py) |
| Open Notebook | 提示目录覆盖单来源对话、专题对话、检索和转换。可控制单个来源的上下文级别，且能把回答存为笔记。其引用主要指向整个资料项。 | 借鉴专题资料选择和问答转笔记，保留 MatrixStudy 的页级回跳。 [提示目录](https://github.com/lfnovo/open-notebook/tree/main/prompts) · [引用说明](https://github.com/lfnovo/open-notebook/blob/main/docs/3-USER-GUIDE/citations.md) |
| ChatPaper | 代码将概览、方法和后续评价拆成独立生成步骤，可处理 arXiv 或本地 PDF。 | 做单篇精读卡和批量导读。 [提示与流程源码](https://github.com/kaixindelele/ChatPaper/blob/main/chat_paper.py) |
| GROBID | 可将科学论文解析成 TEI，并为受支持的段落、公式、图表等结构返回 PDF 坐标。 | 在现有 PDF 页码基础上评估段落和图表级定位，先用双栏论文验证。 [PDF 坐标文档](https://github.com/grobidOrg/grobid/blob/master/doc/Coordinates-in-PDF.md) |

## MatrixStudy 可试用的原创模板

这些模板用于后续实现与验收，可以手动粘贴到当前研究助手。

### 单篇精读

```text
围绕我指定的研究问题，梳理论文的核心主张、方法、实验设计和局限。
每个需要核验的判断附本轮来源编号。保留指标、单位、数据集和比较基线。
区分论文直接报告的结果与作者解释。缺少证据的项目写“当前摘录未覆盖”。
```

### 专题比较

```text
只比较选中的文献。用表格归纳研究对象、方法、数据、指标和已报告结果。
逐行附来源编号。对齐实验条件后再比较指标；条件不同则列出差异。
最后列出共识、分歧和最值得补读的证据。
```

### 片段证据提取

```text
给定问题和带来源编号的摘录，抽取能够直接支撑或质疑该问题的证据。
每条返回 sourceLabel、原文短摘录、关联主张、实验条件和证据缺口。
仅保留摘录实际包含的信息；保留数字、单位与符号，不推断未见数据。
```

### 局限与复现

```text
说明哪些假设在不同数据或部署条件下可能失效。
每条分为已证实的局限、基于证据的推断，或需要验证的假设。
对每项给出来源编号，以及验证它所需的最小对照实验。
```

## 对照当前实现

当前研究助手已具备单篇和专题文献选择、目录页内入口、局部段落检索及原文回跳。优先值得验证的是可见的证据抽取阶段、跨论文比较表，以及将带引用的回答保存回专题。若要支持作者后续工作，应为检索到的外部资料显示来源与可核验范围，和本地资料范围一并展示。[现有实现记录](2026-12-06-alphaxiv-reference.md)

## 问题研究助手实现

MatrixStudy 现可从专题带入已保存的研究问题和所选文献。选择问题模板时，已有问题会保留，由所选模式决定如何找证据、怎样组织回答。普通问答仍可在未选文献时使用。

| 问题模式 | 证据重点 | 输出 |
| --- | --- | --- |
| 文献精读 | 方法定义、输入输出、实验依据和局限 | 直接回答问题，再解释方法和假设 |
| 跨文献比较 | 数据、条件、基线、指标和结果 | 可追溯的比较表，标明不可直接比较的条件 |
| 结论核验 | 正反证据、限定条件和不确定性 | 逐条标为支持、部分支持、矛盾或证据不足 |
| 复现检查 | 数据、代码、参数、依赖、划分与评估 | 复现清单，区分原文报告与建议 |
| 研究缺口 | 作者明示的局限、失败案例及争议证据 | 可检验的问题、假设和建议验证方式 |

借鉴 PaperQA2 的片段证据与综合分步处理、ChatPaper 的按研究任务组织输出、Open Notebook 的来源范围控制。MatrixStudy 使用原创提示词，先核验摘录确实来自原文，再进入回答阶段。模式进入对话历史，引用仍可回到 PDF 页或协议条款。[PaperQA2](https://github.com/Future-House/paper-qa/blob/main/src/paperqa/prompts.py) · [ChatPaper](https://github.com/kaixindelele/ChatPaper/blob/main/chat_paper.py) · [Open Notebook](https://github.com/lfnovo/open-notebook/tree/main/prompts)
