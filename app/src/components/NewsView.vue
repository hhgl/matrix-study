<script setup lang="ts">
// AI 资讯页：三大方向的 arXiv 高信噪比频道 + AI 日报。
// 数据抓取复用「探索」页的 arXiv API 命令（discoverPapers），日报是
// 一次性 LLM 调用（newsDigest，后端组装提示词）。本页不落库：刷新即最新。
import { computed, ref, watch } from "vue";
import { distillContext } from "../lib/distill";
import {
  discoverPapers,
  distillIdea,
  fetchRadarRss,
  importPaper,
  listIdeaCards,
  newsDigest,
  searchGithub,
  searchHfDaily,
  searchHn,
  translateMany,
  type Course,
  type FeedPaper,
  type NewsItem,
} from "../api";

const emit = defineEmits<{
  (event: "close"): void;
  (event: "imported", course: Course): void;
}>();

/** One preset channel: a direction the user cares about, backed by one arXiv query. */
interface Channel {
  id: string;
  label: string;
  hint: string;
  /** arXiv `search_query` with an explicit prefix so the backend passes it through verbatim. */
  query: string;
}

const CHANNELS: Channel[] = [
  {
    id: "comm",
    label: "通信 AI / AI-RAN",
    hint: "空口智能、波束空间、信道孪生、语义通信",
    query:
      'cat:eess.SP OR cat:cs.NI OR cat:cs.IT AND (abs:"AI-RAN" OR abs:"AI-native RAN" OR abs:"Agentic RAN" OR abs:"beamspace" OR abs:"CSI feedback" OR abs:"channel digital twin" OR abs:"semantic communication" OR abs:"RAN intelligence" OR abs:"autonomous network")',
  },
  {
    id: "agentic",
    label: "Agentic AI",
    hint: "智能体规划、工具调用、MCP、多智能体编排",
    query:
      'cat:cs.AI OR cat:cs.MA AND (abs:"agentic" OR abs:"multi-agent" OR abs:"tool use" OR abs:"agent-native" OR abs:"MCP" OR abs:"root cause analysis" OR abs:"telecom")',
  },
  {
    id: "llm",
    label: "大模型架构 / 推理系统",
    hint: "KV cache、PD 分离、MoE、端边推理",
    query:
      'cat:cs.LG OR cat:cs.DC OR cat:cs.AR AND (abs:"KV cache" OR abs:"PD disaggregation" OR abs:"LLM serving" OR abs:"mixture-of-experts" OR abs:"speculative decoding" OR abs:"edge inference")',
  },
  {
    id: "radiomap",
    label: "无线电地图",
    hint: "信道知识地图、无线环境重建、环境感知通信",
    query:
      'cat:eess.SP OR cat:cs.NI OR cat:cs.IT AND (abs:"radio map" OR abs:"channel knowledge map" OR abs:"radio imaging" OR abs:"environment-aware" OR abs:"site-specific" OR abs:"sensing-assisted" OR abs:"ray tracing" OR abs:"channel prediction")',
  },
  {
    id: "worldmodel",
    label: "通信世界模型",
    hint: "信道生成模型、神经信道仿真、信道基础模型",
    query:
      'cat:eess.SP OR cat:cs.NI OR cat:cs.LG AND (abs:"world model" OR abs:"channel foundation model" OR abs:"generative channel" OR abs:"channel generation" OR abs:"neural channel" OR abs:"wireless world model" OR abs:"channel simulator" OR abs:"diffusion channel")',
  },
];

const PAGE = 20;
const QUERY_KEY = "news.queries.v2";

const activeId = ref<string>(localStorage.getItem("news.channel") || CHANNELS[0].id);
const queries = ref<Record<string, string>>(readQueries());
const papers = ref<FeedPaper[]>([]);
const items = ref<NewsItem[]>([]);
const source = ref<"arxiv" | "github" | "hn" | "hf">("arxiv");
/** 风向标 RSS 拉取结果（优先显示；null=显示常规源列表）。 */
const radarItems = ref<{ label: string; items: NewsItem[] } | null>(null);
const loading = ref(false);
const error = ref("");
const loadedAt = ref("");
const queryDraft = ref("");
const editing = ref(false);
/** arxivId → 中文（标题/摘要头），标题缺失视为英文原文未译出。 */
const zh = ref<Record<string, { title: string; abstract: string }>>({});
const translateOn = ref(localStorage.getItem("news.translate") !== "0");
const expanded = ref<string>("");

const active = computed(() => CHANNELS.find((c) => c.id === activeId.value) ?? CHANNELS[0]);

function readQueries(): Record<string, string> {
  try {
    const raw = JSON.parse(localStorage.getItem(QUERY_KEY) || "{}");
    const out: Record<string, string> = {};
    for (const channel of CHANNELS) {
      const value = typeof raw[channel.id] === "string" ? raw[channel.id].trim() : "";
      out[channel.id] = value || channel.query;
    }
    return out;
  } catch {
    return Object.fromEntries(CHANNELS.map((c) => [c.id, c.query]));
  }
}

function saveQueries() {
  localStorage.setItem(QUERY_KEY, JSON.stringify(queries.value));
}

function switchTo(id: string) {
  if (editing.value) return; // 编辑中切换会丢草稿：先完成或取消
  activeId.value = id;
  localStorage.setItem("news.channel", id);
}

watch(activeId, () => {
  expanded.value = "";
  void load();
}, { immediate: true });

/** 从频道检索式里提取 abs 短语（GitHub/HN 逐个短语尝试，空了才换下一个）。 */
function sourcePhrases(): string[] {
  const raw = queries.value[activeId.value] || active.value.query;
  const phrases = raw.match(/abs:"([^"]+)"/g)?.map((s) => s.replace(/abs:"|"/g, "")) ?? [];
  return phrases.length ? phrases.slice(0, 4) : [raw.replace(/cat:\S+/g, "").trim()].filter(Boolean);
}

async function load() {
  const request = `${activeId.value}:${source.value}`;
  loading.value = true;
  error.value = "";
  papers.value = [];
  items.value = [];
  try {
    if (source.value === "arxiv") {
      const feed = await discoverPapers(queries.value[activeId.value] || active.value.query, "", PAGE);
      if (request !== `${activeId.value}:${source.value}`) return;
      // arXiv API 自带排序，但多关键词检索可能交叉返回；统一按提交日期倒序，最新在前。
      papers.value = [...feed.papers].sort((a, b) => (b.published || "").localeCompare(a.published || ""));
      if (translateOn.value) void translateListing(papers.value);
      enqueueAutoDistill(papers.value);
    } else {
      // GitHub/HN 的多词查询是 AND 语义，太严容易空：逐个短语（带引号）回退。
      let list: NewsItem[] = [];
      for (const phrase of sourcePhrases()) {
        list = source.value === "github"
          ? await searchGithub(`"${phrase}" pushed:>2026-06-01`, PAGE)
          : source.value === "hn"
            ? await searchHn(`"${phrase}"`, PAGE)
            : await searchHfDaily(PAGE);
        if (list.length) break;
      }
      if (request !== `${activeId.value}:${source.value}`) return;
      items.value = list;
    }
    loadedAt.value = new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
  } catch (e) {
    if (request === `${activeId.value}:${source.value}`) error.value = e instanceof Error ? e.message : String(e);
  } finally {
    if (request === `${activeId.value}:${source.value}`) loading.value = false;
  }
}

function switchSource(kind: "arxiv" | "github" | "hn" | "hf") {
  radarItems.value = null;
  if (source.value === kind) return;
  source.value = kind;
  expanded.value = "";
  void load();
}

function isChinese(text: string) {
  return /[\u3400-\u9fff]/.test(text);
}

/** 批量翻译标题与摘要头；失败的条目留英文，不打断列表。 */
async function translateListing(list: FeedPaper[]) {
  const titles = list.filter((p) => !isChinese(p.title)).map((p) => p.title);
  const heads = list.map((p) => p.abstract.slice(0, 220));
  const texts = [...titles, ...heads];
  if (!texts.length) return;
  try {
    const results = await translateMany(texts);
    results.forEach((text, i) => {
      if (!text) return;
      if (i < titles.length) {
        const paper = list.find((p) => p.title === titles[i]);
        if (paper) {
          zh.value[paper.arxivId] = { ...(zh.value[paper.arxivId] ?? { abstract: "" }), title: text.trim() };
        }
      } else {
        const paper = list[i - titles.length];
        if (paper && text.trim() && text.trim() !== paper.abstract.slice(0, 220).trim()) {
          zh.value[paper.arxivId] = { ...(zh.value[paper.arxivId] ?? { title: "" }), abstract: text.trim() };
        }
      }
    });
  } catch {
    // 翻译失败保持英文展示
  }
}

function toggleTranslate() {
  translateOn.value = !translateOn.value;
  localStorage.setItem("news.translate", translateOn.value ? "1" : "0");
  if (translateOn.value) void translateListing(papers.value);
}

function startEdit() {
  queryDraft.value = queries.value[activeId.value] ?? "";
  editing.value = true;
}

function applyEdit() {
  const value = queryDraft.value.trim();
  if (value) {
    queries.value = { ...queries.value, [activeId.value]: value };
    saveQueries();
  }
  editing.value = false;
  void load();
}

function resetQuery() {
  queries.value = { ...queries.value, [activeId.value]: active.value.query };
  saveQueries();
  editing.value = false;
  void load();
}

const importingId = ref("");
const importNote = ref("");

// —— Idea 提炼：论文 / 资讯条目一键拆卡入库（灵感库）——
const distillingId = ref("");
const distilledIds = ref(new Set<string>());

// —— 刷新后自动提炼：把最近一个月未入库的论文逐篇拆卡入库（灵感库按 problem 归类 P1–P4）——
const AUTO_DISTILL_KEY = "news.autodistill";
/** 回看窗口：自动提炼最近一个月（用户 m55276）。 */
const AUTO_DISTILL_WINDOW_DAYS = 30;
/** 窗口池抓取上限：按日期倒序取前 100 篇再过滤。 */
const AUTO_DISTILL_FETCH = 100;
/** 单轮安全上限，防检索式意外过宽时失控。 */
const AUTO_DISTILL_LIMIT = 100;
const autoDistill = ref(localStorage.getItem(AUTO_DISTILL_KEY) !== "0");
const autoBusy = ref(false);
/** 自动提炼任务串行队列：切换频道时旧任务在下一步中断，新频道排队执行。 */
let autoQueue: Promise<void> = Promise.resolve();

/** arXiv 链接归一成不带版本号的 id，用于和已入库卡片的 sourceUrl 比对。 */
function arxivKey(url: string): string {
  const match = url.match(/arxiv\.org\/abs\/([^?#]+)/i);
  return match ? match[1].replace(/v\d+$/i, "").toLowerCase() : url.trim().toLowerCase();
}

function toggleAutoDistill() {
  autoDistill.value = !autoDistill.value;
  localStorage.setItem(AUTO_DISTILL_KEY, autoDistill.value ? "1" : "0");
}

/**
 * 刷新完成后：先按库里已有卡片的 sourceUrl 标「✓ 已入库」，
 * 再把最近 AUTO_DISTILL_WINDOW_DAYS 天内没入库的新论文逐篇自动提炼
 * （按日期倒序、串行避免压垮模型；单篇失败跳过不打断；用户切走频道即停）。
 * 卡片由蒸馏提示词按业务痛点分类（P1–P4），灵感库侧栏的分组即是归类结果。
 */
function enqueueAutoDistill(feedPapers: FeedPaper[]) {
  autoQueue = autoQueue.then(() => autoDistillPapers(feedPapers)).catch(() => {});
}

async function autoDistillPapers(feedPapers: FeedPaper[]) {
  let existingTitles: string[] = [];
  let seen: Set<string>;
  try {
    const cards = await listIdeaCards(null);
    seen = new Set(cards.map((card) => arxivKey(card.sourceUrl)));
    existingTitles = cards.map((card) => card.title);
  } catch {
    return; // 库都读不到，别谈自动提炼
  }
  // 无论开关与否，先把已入库的标记出来（按钮显示 ✓ 已入库）
  for (const feedPaper of feedPapers) {
    const id = feedPaper.version || feedPaper.arxivId;
    if (seen.has(arxivKey(`https://arxiv.org/abs/${id}`)) || existingTitles.includes(feedPaper.title)) {
      distilledIds.value = new Set([...distilledIds.value, id]);
    }
  }
  if (!autoDistill.value || distillingId.value) return;
  // 窗口池：光靠当前列表（20 条）覆盖不了一个月，单独按同一检索式多拉一批。
  const cutoff = new Date(Date.now() - AUTO_DISTILL_WINDOW_DAYS * 86400000).toISOString().slice(0, 10);
  let pool = feedPapers;
  try {
    const feed = await discoverPapers(queries.value[activeId.value] || active.value.query, "", AUTO_DISTILL_FETCH);
    pool = [...feed.papers].sort((a, b) => (b.published || "").localeCompare(a.published || ""));
  } catch {
    // 拉窗口池失败就退回当前列表，聊胜于无
  }
  const runChannel = activeId.value;
  const fresh = pool
    .filter((feedPaper) => {
      const id = feedPaper.version || feedPaper.arxivId;
      return (
        feedPaper.published >= cutoff &&
        !distilledIds.value.has(id) &&
        !seen.has(arxivKey(`https://arxiv.org/abs/${id}`))
      );
    })
    .slice(0, AUTO_DISTILL_LIMIT);
  if (!fresh.length) return;
  autoBusy.value = true;
  try {
    const tally: Record<string, number> = {};
    let failed = 0;
    for (let index = 0; index < fresh.length; index++) {
      // 用户切到别的频道：本轮立即让位（新频道的任务已在队列里）
      if (activeId.value !== runChannel) return;
      const feedPaper = fresh[index];
      const id = feedPaper.version || feedPaper.arxivId;
      const url = `https://arxiv.org/abs/${id}`;
      importNote.value = `自动提炼 ${index + 1}/${fresh.length}（近${AUTO_DISTILL_WINDOW_DAYS}天）：${feedPaper.title.slice(0, 18)}…`;
      try {
        const context = distillContext("arxiv", feedPaper.comment, url, feedPaper.abstract);
        const card = await distillIdea({
          title: feedPaper.title,
          sourceText: feedPaper.abstract,
          sourceTitle: feedPaper.title,
          url,
          extraContext: context,
          topic: active.value.label,
        });
        distilledIds.value = new Set([...distilledIds.value, id]);
        tally[card.problem] = (tally[card.problem] || 0) + 1;
      } catch {
        failed += 1;
      }
    }
    const summary = Object.entries(tally)
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([problem, count]) => `${problem}×${count}`)
      .join(" ");
    importNote.value = `自动提炼完成（近${AUTO_DISTILL_WINDOW_DAYS}天）：入库 ${fresh.length - failed} 篇${failed ? `，失败 ${failed} 篇` : ""}${summary ? `（${summary}）` : ""}`;
  } finally {
    autoBusy.value = false;
  }
}

/** 从摘要文本提取 GitHub 仓库链接、组装蒸馏客观信号——见 lib/distill.ts。 */

async function distillOne(key: string, title: string, sourceText: string, url: string, extraContext = "") {
  if (distillingId.value) return;
  distillingId.value = key;
  try {
    const card = await distillIdea({ title, sourceText, sourceTitle: title, url, extraContext, topic: active.value.label });
    distilledIds.value = new Set([...distilledIds.value, key]);
    importNote.value = `已提炼灵感卡片《${card.title.slice(0, 24)}》`;
  } catch (e) {
    importNote.value = e instanceof Error ? e.message : String(e);
  } finally {
    distillingId.value = "";
  }
}

function distillPaper(paper: FeedPaper) {
  const id = paper.version || paper.arxivId;
  const context = distillContext("arxiv", paper.comment, `https://arxiv.org/abs/${id}`, paper.abstract);
  void distillOne(id, paper.title, paper.abstract, `https://arxiv.org/abs/${id}`, context);
}

function distillItem(item: NewsItem) {
  const key = `rss:${item.url || item.title}`;
  const context = distillContext(item.kind, item.extra, item.url, item.summary);
  void distillOne(key, item.title, item.summary || item.title, item.url, context);
}

function distilledLabel(key: string): string {
  return distilledIds.value.has(key) ? "✓ 已入库" : "✦ 提炼";
}

async function importOne(paper: FeedPaper) {
  const id = paper.version || paper.arxivId;
  importingId.value = id;
  importNote.value = "";
  try {
    const course = await importPaper(id);
    emit("imported", course);
    importNote.value = `已导入《${course.title}》`;
  } catch (e) {
    importNote.value = e instanceof Error ? e.message : String(e);
  } finally {
    importingId.value = "";
  }
}

/** 各频道的会议与联盟风向标（静态精选，来自追踪清单）。 */
const RADAR: Record<string, { label: string; url: string; note?: string; rss?: { url: string; keyword?: string } }[]> = {
  comm: [
    { label: "AI-RAN Alliance", url: "https://ai-ran.org", note: "三大工作组白皮书与 AI-RAN Summit" },
    { label: "3GPP", url: "https://www.3gpp.org", note: "Rel-19/20 AI/ML 空口增强 (SA2/RAN1/RAN3)" },
    { label: "O-RAN Alliance", url: "https://o-ran-sc.org", note: "WG2 / nGRG，RIC 与 Agent 协同" },
    { label: "TM Forum 自智网络", url: "https://www.tmforum.org", note: "L4/L5 自治等级与 AI-Native 标准" },
    { label: "Ericsson Research", url: "https://www.ericsson.com/en/research", note: "AI-native RAN 演进系列" },
    { label: "NVIDIA 博客", url: "https://blogs.nvidia.com", note: "Aerial / AI-RAN 动态（点「拉取」读 RSS）", rss: { url: "https://blogs.nvidia.com/feed/", keyword: "AI" } },
  ],
  agentic: [
    { label: "Hugging Face 热榜", url: "https://huggingface.co/papers", note: "每日社区高赞论文（切「HF 热榜」源）" },
    { label: "AGNTCon + MCPCon", url: "https://agntcon.com", note: "Linux Foundation，MCP 标准；SF 04-28/29、伦敦 09-15/16" },
    { label: "AI Engineer World's Fair", url: "https://ai.engineer", note: "2027-06-29~07-01 旧金山" },
    { label: "Berkeley Agentic AI Summit", url: "https://rdi.berkeley.edu", note: "2027-08-20~21，前沿与安全" },
    { label: "LangChain Interrupt", url: "https://langchain.com/interrupt", note: "2027-03-24~25，长程 Agent 实践" },
  ],
  llm: [
    { label: "MLSys", url: "https://mlsys.org", note: "PD 分离 / KV cache / 调度首选" },
    { label: "OSDI / SOSP / ASPLOS", url: "https://www.usenix.org/conference/osdi", note: "系统与硬件协同" },
    { label: "CVPR", url: "https://www.thecvf.com", note: "多模态与世界模型（2027-06 西雅图）" },
  ],
  radiomap: [
    { label: "DeepMIMO", url: "https://deepmimo.net", note: "标准信道/射线数据集，CKM 与波束空间研究基座" },
    { label: "NVIDIA Sionna", url: "https://developer.nvidia.com/sionna", note: "可微射线追踪 (Sionna RT)，环境重建首选工具" },
    { label: "IEEE ComSoc", url: "https://www.comsoc.org", note: "通信学会期刊与白皮书动态" },
    { label: "ITU-R", url: "https://www.itu.int/en/ITU-R", note: "频谱与传播建议书（P 系列传播模型）" },
  ],
  worldmodel: [
    { label: "NVIDIA Sionna", url: "https://developer.nvidia.com/sionna", note: "神经信道仿真 / 可微射线追踪" },
    { label: "DeepMIMO", url: "https://deepmimo.net", note: "生成式信道数据集与场景库" },
    { label: "IEEE TWC / TCOM", url: "https://www.comsoc.org/publications/journals", note: "信道建模与生成模型主刊" },
    { label: "ITU IMT-2030 (6G)", url: "https://www.itu.int/en/ITU-R/studygroups/r5/Pages/IMT-2030.aspx", note: "6G 愿景与信道数字孪生议题" },
  ],
};

const digestOpen = ref(false);
const digestText = ref("");
const digestBusy = ref(false);
const digestError = ref("");

async function makeDigest() {
  if (!hasContent.value || digestBusy.value) return;
  digestBusy.value = true;
  digestError.value = "";
  digestText.value = "";
  digestOpen.value = true;
  try {
    const feed: FeedPaper[] = source.value === "arxiv" && !radarItems.value
      ? papers.value
      : (radarItems.value?.items ?? items.value).map((it) => ({
          arxivId: it.url, version: it.url, title: it.title, authors: [],
          abstract: it.summary || it.extra, published: it.date,
          primaryCategory: it.kind, categories: [], comment: "", journalRef: "", doi: "",
        }));
    digestText.value = await newsDigest(feed);
  } catch (e) {
    digestError.value = e instanceof Error ? e.message : String(e);
  } finally {
    digestBusy.value = false;
  }
}

function titleOf(paper: FeedPaper) {
  const translated = zh.value[paper.arxivId]?.title;
  return translated || paper.title;
}

function abstractOf(paper: FeedPaper) {
  return zh.value[paper.arxivId]?.abstract || paper.abstract;
}

function openAbs(paper: FeedPaper) {
  window.open(`https://arxiv.org/abs/${paper.version || paper.arxivId}`, "_blank");
}
const hasContent = computed(() => radarItems.value
  ? radarItems.value.items.length > 0
  : source.value === "arxiv" ? papers.value.length > 0 : items.value.length > 0);

async function pullRadar(radar: { label: string; rss?: { url: string; keyword?: string } }) {
  if (!radar.rss) return;
  loading.value = true;
  error.value = "";
  try {
    const list = await fetchRadarRss(radar.rss.url, radar.rss.keyword ?? "", PAGE);
    radarItems.value = { label: radar.label, items: list };
    loadedAt.value = new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
  } catch (e) {
    error.value = e instanceof Error ? e.message : String(e);
  } finally {
    loading.value = false;
  }
}

function itemUrl(item: NewsItem) {
  return item.url;
}

function openItem(item: NewsItem) {
  if (item.url) window.open(item.url, "_blank");
}
</script>

<template>
  <section class="news" data-role="news-view">
    <header class="news-head">
      <div class="news-tabs" role="tablist">
        <button
          v-for="channel in CHANNELS"
          :key="channel.id"
          type="button"
          role="tab"
          class="news-tab"
          :class="{ on: channel.id === activeId }"
          :aria-selected="channel.id === activeId"
          :data-channel="channel.id"
          :title="channel.hint"
          @click="switchTo(channel.id)"
        >
          {{ channel.label }}
        </button>
      </div>
      <div class="news-tools">
        <button
          type="button"
          class="ghost"
          :class="{ on: translateOn }"
          data-action="news-translate"
          @click="toggleTranslate"
        >双语</button>
        <button
          type="button"
          class="ghost"
          :class="{ on: autoDistill }"
          :title="autoDistill ? '刷新后自动提炼新论文（每轮最多 8 篇）' : '已关闭：只手动提炼'"
          data-action="news-autodistill"
          @click="toggleAutoDistill"
        >{{ autoDistill ? "自动提炼·开" : "自动提炼·关" }}</button>
        <button type="button" class="ghost" data-action="news-refresh" @click="load">刷新</button>
        <button
          type="button"
          class="primary"
          data-action="news-digest"
          :disabled="digestBusy || !papers.length"
          @click="makeDigest"
        >{{ digestBusy ? "生成中…" : "AI 日报" }}</button>
        <button type="button" class="ghost" title="返回" data-action="news-close" @click="emit('close')">✕</button>
      </div>
    </header>

    <div class="news-sources" role="tablist" aria-label="资讯源">
      <button
        v-for="s in (['arxiv','github','hn','hf'] as const)"
        :key="s"
        type="button"
        role="tab"
        class="source-tab"
        :class="{ on: source === s }"
        :aria-selected="source === s"
        :data-source="s"
        @click="switchSource(s)"
      >{{ s === "arxiv" ? "论文" : s === "github" ? "GitHub" : s === "hn" ? "Hacker News" : "HF 热榜" }}</button>
    </div>

    <div class="news-query">
      <template v-if="editing">
        <input
          v-model="queryDraft"
          class="query-input"
          data-role="news-query-input"
          placeholder="arXiv 检索式，例如 cat:eess.SP AND abs:&quot;AI-RAN&quot;"
          @keydown.enter="applyEdit"
          @keydown.esc="editing = false"
        />
        <button type="button" class="primary" data-action="news-query-apply" @click="applyEdit">应用</button>
        <button type="button" class="ghost" data-action="news-query-reset" @click="resetQuery">恢复默认</button>
      </template>
      <template v-else>
        <code class="query-text" :title="queries[activeId]">{{ queries[activeId] }}</code>
        <button type="button" class="ghost" data-action="news-query-edit" @click="startEdit">编辑</button>
      </template>
    </div>

    <details v-if="RADAR[active.id]?.length" class="radar" data-role="news-radar">
      <summary>会议 / 联盟风向标（{{ active.label }}）</summary>
      <div class="radar-list">
        <component
          v-for="r in RADAR[active.id]"
          :key="r.url"
          :is="r.rss ? 'button' : 'a'"
          class="radar-item"
          :href="r.rss ? undefined : r.url"
          :target="r.rss ? undefined : '_blank'"
          :rel="r.rss ? undefined : 'noopener'"
          :data-radar-pull="r.rss ? r.label : undefined"
          @click="r.rss ? pullRadar(r) : undefined"
        >
          <span class="radar-name">{{ r.label }}<template v-if="r.rss"> ⤓</template></span>
          <span v-if="r.note" class="radar-note">{{ r.note }}</span>
        </component>
      </div>
    </details>

    <p v-if="importNote" class="news-note" data-role="news-import-note">{{ importNote }}</p>
    <p v-if="error" class="news-error" data-role="news-error">{{ error }}</p>
    <p v-if="loading" class="news-loading" data-role="news-loading">正在拉取 arXiv…</p>
    <p v-else-if="!hasContent && !error" class="news-loading">这个频道暂时没有结果，换个源或检索式试试。</p>
    <p v-else-if="loadedAt" class="news-meta">共 {{ radarItems ? radarItems.items.length : source === "arxiv" ? papers.length : items.length }} 条 · 更新于 {{ loadedAt }}</p>

    <div v-if="radarItems" class="radar-banner">
      来自「{{ radarItems.label }}」· {{ radarItems.items.length }} 条
      <button type="button" class="ghost" data-action="radar-back" @click="radarItems = null">返回</button>
    </div>

    <ul v-if="radarItems" class="news-list" data-role="radar-items">
      <li v-for="item in radarItems.items" :key="item.url + item.title" class="news-item">
        <div class="item-main" @click="openItem(item)">
          <div class="item-title"><span class="item-title-en">{{ item.title }}</span></div>
          <div class="item-line">
            <span class="item-date">{{ item.date }}</span>
            <span class="item-cat">{{ item.extra }}</span>
          </div>
          <p v-if="item.summary" class="item-abstract">{{ item.summary }}</p>
        </div>
        <div class="item-side">
          <button
            type="button"
            class="ghost"
            :disabled="distillingId === `rss:${item.url || item.title}`"
            :data-action="'news-distill'"
            @click="distillItem(item)"
          >{{ distillingId === `rss:${item.url || item.title}` ? "提炼中…" : distilledLabel(`rss:${item.url || item.title}`) }}</button>
          <a class="ghost" :href="itemUrl(item)" target="_blank" rel="noopener">打开</a>
        </div>
      </li>
    </ul>

    <ul v-else-if="source !== 'arxiv'" class="news-list" data-role="news-items">
      <li v-for="item in items" :key="item.url + item.title" class="news-item" :data-news-item="item.kind">
        <div class="item-main" @click="openItem(item)">
          <div class="item-title"><span class="item-title-en">{{ item.title }}</span></div>
          <div class="item-line">
            <span class="item-date">{{ item.date }}</span>
            <span class="item-cat">{{ item.extra }}</span>
          </div>
          <p v-if="item.summary" class="item-abstract">{{ item.summary }}</p>
        </div>
        <div class="item-side">
          <button
            type="button"
            class="ghost"
            :disabled="distillingId === `rss:${item.url || item.title}` || (!distillingId && false)"
            :data-action="'news-distill'"
            @click="distillItem(item)"
          >{{ distillingId === `rss:${item.url || item.title}` ? "提炼中…" : distilledLabel(`rss:${item.url || item.title}`) }}</button>
          <a class="ghost" :href="itemUrl(item)" target="_blank" rel="noopener">打开</a>
        </div>
      </li>
    </ul>

    <ul v-else class="news-list" data-role="news-list">
      <li
        v-for="paper in papers"
        :key="paper.arxivId"
        class="news-item"
        :data-arxiv-id="paper.arxivId"
      >
        <div class="item-main" @click="openAbs(paper)">
          <div class="item-title">
            <span class="item-title-en">{{ paper.title }}</span>
            <span v-if="titleOf(paper) !== paper.title" class="item-title-zh">{{ titleOf(paper) }}</span>
          </div>
          <div class="item-line">
            <span class="item-date">{{ paper.published }}</span>
            <span class="item-cat">{{ paper.primaryCategory }}</span>
            <span class="item-authors">{{ paper.authors.slice(0, 3).join(", ") }}<template v-if="paper.authors.length > 3"> et al.</template></span>
          </div>
          <p
            class="item-abstract"
            :class="{ open: expanded === paper.arxivId }"
            @click.stop="expanded = expanded === paper.arxivId ? '' : paper.arxivId"
          >{{ abstractOf(paper) }}</p>
        </div>
        <div class="item-side">
          <button
            type="button"
            class="ghost"
            :disabled="importingId === (paper.version || paper.arxivId)"
            :data-action="'news-import'"
            @click="importOne(paper)"
          >{{ importingId === (paper.version || paper.arxivId) ? "导入中…" : "导入" }}</button>
          <button
            type="button"
            class="ghost"
            :disabled="distillingId === (paper.version || paper.arxivId)"
            :data-action="'news-distill'"
            @click="distillPaper(paper)"
          >{{ distillingId === (paper.version || paper.arxivId) ? "提炼中…" : distilledLabel(paper.version || paper.arxivId) }}</button>
        </div>
      </li>
    </ul>

    <div v-if="digestOpen" class="digest-mask" data-role="news-digest-mask" @click.self="digestOpen = false">
      <div class="digest" data-role="news-digest">
        <header class="digest-head">
          <span>AI 日报 · {{ active.label }}</span>
          <button type="button" class="ghost" data-action="news-digest-close" @click="digestOpen = false">✕</button>
        </header>
        <div class="digest-body" data-role="news-digest-body">
          <p v-if="digestError" class="news-error">{{ digestError }}</p>
          <p v-else-if="digestBusy" class="news-loading">正在阅读 {{ papers.length }} 条摘要…</p>
          <pre v-else class="digest-text">{{ digestText }}</pre>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.news { display: flex; flex-direction: column; flex: 1; min-height: 0; padding: 12px 18px 20px; gap: 10px; }
.news-head { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.news-tabs { display: flex; gap: 6px; flex-wrap: wrap; }
.news-tab {
  padding: 7px 14px; border: 1px solid var(--line); border-radius: 999px;
  background: var(--panel); color: var(--fg-dim); cursor: pointer; font-size: 13px;
}
.news-tab.on { background: var(--accent-soft); color: var(--fg); border-color: var(--accent); }
.news-tab:hover { color: var(--fg); }
.news-tools { display: flex; gap: 8px; align-items: center; }
.news-query { display: flex; align-items: flex-start; gap: 8px; min-height: 30px; }
.query-text {
  font-size: 12px; color: var(--fg-dim); line-height: 1.5;
  white-space: normal; word-break: break-all; overflow-wrap: anywhere;
  flex: 1; min-width: 0;
}
.query-input { flex: 1; padding: 6px 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--panel); color: var(--fg); font-size: 12px; }
.news-meta { margin: 0; font-size: 12px; color: var(--fg-dim); }
.radar { font-size: 12px; color: var(--fg-dim); }
.radar summary { cursor: pointer; user-select: none; }
.radar-list { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 8px; }
.radar-item {
  display: flex; flex-direction: column; gap: 1px; padding: 6px 10px;
  border: 1px solid var(--line); border-radius: 8px; text-decoration: none;
}
.radar-name { color: var(--accent); font-weight: 600; }
.radar-note { color: var(--fg-dim); font-size: 11px; }
.radar-banner { display: flex; align-items: center; gap: 10px; font-size: 12px; color: var(--fg-dim); }
button.radar-item { text-align: left; cursor: pointer; background: var(--panel); }
.news-note { margin: 0; font-size: 12px; color: var(--accent); }
.news-error { margin: 0; font-size: 12px; color: #d33; }
.news-loading { margin: 0; font-size: 12px; color: var(--fg-dim); }
.news-list { list-style: none; margin: 0; padding: 0; overflow-y: auto; flex: 1; min-height: 0; display: flex; flex-direction: column; gap: 10px; }
.news-item {
  display: flex; gap: 12px; padding: 12px 14px; border: 1px solid var(--line);
  border-radius: 12px; background: var(--panel);
}
.item-main { flex: 1; min-width: 0; cursor: pointer; }
.item-title { display: flex; flex-direction: column; gap: 2px; }
.item-title-en { font-weight: 600; font-size: 14px; color: var(--fg); }
.item-title-zh { font-size: 13px; color: var(--fg-dim); }
.item-line { display: flex; gap: 10px; margin-top: 4px; font-size: 12px; color: var(--fg-dim); flex-wrap: wrap; }
.item-date { font-variant-numeric: tabular-nums; }
.item-cat { background: var(--bg-hover); border-radius: 4px; padding: 0 6px; }
.item-authors { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 50%; }
.item-abstract {
  margin: 6px 0 0; font-size: 12.5px; line-height: 1.55; color: var(--fg-dim);
  display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; cursor: pointer;
}
.item-abstract.open { -webkit-line-clamp: unset; }
.news-sources { display: flex; gap: 6px; }
.source-tab {
  padding: 4px 12px; border: 1px solid var(--line); border-radius: 999px;
  background: transparent; color: var(--fg-dim); cursor: pointer; font-size: 12px;
}
.source-tab.on { background: var(--bg-hover); color: var(--fg); border-color: var(--accent); }
.item-side { display: flex; align-items: flex-start; gap: 6px; flex-wrap: wrap; justify-content: flex-end; }
.digest-mask {
  position: fixed; inset: 0; background: rgba(0, 0, 0, 0.4); z-index: 60;
  display: flex; align-items: center; justify-content: center;
}
.digest {
  width: min(720px, 86vw); max-height: 80vh; display: flex; flex-direction: column;
  background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 14px 16px;
}
.digest-head { display: flex; justify-content: space-between; align-items: center; font-weight: 600; margin-bottom: 10px; }
.digest-body { overflow-y: auto; min-height: 120px; }
.digest-text { margin: 0; white-space: pre-wrap; font-size: 13px; line-height: 1.7; font-family: inherit; color: var(--fg); }
.ghost {
  padding: 5px 12px; border: 1px solid var(--line); border-radius: 8px;
  background: transparent; color: var(--fg-dim); cursor: pointer; font-size: 12px;
}
.ghost:hover { color: var(--fg); }
.ghost.on { color: var(--accent); border-color: var(--accent); }
.ghost:disabled { opacity: 0.5; cursor: default; }
.primary {
  padding: 5px 12px; border: 0; border-radius: 8px;
  background: var(--accent); color: var(--on-accent); cursor: pointer; font-size: 12px;
}
.primary:disabled { opacity: 0.5; cursor: default; }
</style>
