// Typed wrappers around the Tauri backend commands. Centralizing invoke()
// calls here keeps stores/components free of command-name strings and makes
// the API surface mockable in tests.

import type { HighlightColor } from "../lib/highlightColors";
import { Channel, invoke, convertFileSrc } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Index } from "../lib/segmentQuery";
import { isOnlineVideo } from "../lib/videoSource";

export type { Index };

export type AssetKind = "pdf" | "video" | "transcript" | "derivation" | "formula" | "spec-media" | "reader";

export interface LlmConfig {
  providerName: string;
  baseUrl: string;
  model: string;
  hasToken: boolean;
  vision: boolean;
}

export interface ManualOverride {
  enabled: boolean;
  baseUrl: string;
  model: string;
  token?: string;
  vision: boolean;
  providerName: string;
}

export interface ChatImage {
  mediaType: string;
  dataBase64: string;
}

export interface ChatRequest {
  question: string;
  /** Quote course material for this turn (default true on the backend). */
  useRetrieval?: boolean;
  /** Conversation to continue; null/undefined starts a new one. */
  sessionId?: string | null;
  transcriptContext?: string | null;
  /** 当前播放点（集数 + 秒）：检索与转写头部跟随正在看的视频 */
  playback?: { episodeId: string; positionSec: number } | null;
  /** 当前论文阅读页：阅读头与页偏置检索跟随正在读的页 */
  paper?: { page: number } | null;
  images?: ChatImage[];
  attachmentRef?: { seq: number; index: number };
}

/** One course package: its own videos, PDF, transcripts and index. */
export interface Course {
  id: string;
  /** "" / "course" for lectures, "paper" for a single paper. */
  kind?: string;
  title: string;
  instructor: string;
  path: string;
  dataDir?: string | null;
  transcriptDir?: string | null;
  pageOffset: number;
  /** Sidebar group name; missing/empty renders under 未分组. */
  group?: string | null;
}

/** A named group of papers in the library. A paper belongs to at most one. */
export interface PaperGroup {
  id: string;
  name: string;
  paperIds: string[];
  /** Icon shared with the topic-notebook entity (分组 = 专题). */
  emoji?: string;
}

/** The persisted list of course packages plus the active one. */
export interface CourseLibrary {
  activeCourseId: string;
  courses: Course[];
  paperGroups?: PaperGroup[];
}

/** What a directory offers, shown before adding it as a course. */
export interface CourseScan {
  path: string;
  title: string;
  videos: string[];
  pdf: string | null;
  transcriptFiles: number;
  hasIndex: boolean;
  hasCourseware: boolean;
}

export function listCourses(): Promise<CourseLibrary> {
  return invoke<CourseLibrary>("list_courses");
}

export function scanCourse(path: string): Promise<CourseScan> {
  return invoke<CourseScan>("scan_course", { path });
}

/** Moves a course into a sidebar group; `null` returns it to 未分组. */
export function setCourseGroup(courseId: string, group: string | null): Promise<Course> {
  return invoke<Course>("set_course_group", { courseId, group });
}

export function addCourse(
  path: string,
  title?: string | null,
  instructor?: string | null,
): Promise<Course> {
  return invoke<Course>("add_course", {
    path,
    title: title ?? null,
    instructor: instructor ?? null,
  });
}

export function switchCourse(id: string): Promise<Course> {
  return invoke<Course>("switch_course", { id });
}

export function removeCourse(id: string): Promise<void> {
  return invoke<void>("remove_course", { id });
}

export function createPaperGroup(name: string): Promise<PaperGroup> {
  return invoke<PaperGroup>("create_paper_group", { name });
}

export function renamePaperGroup(id: string, name: string): Promise<void> {
  return invoke<void>("rename_paper_group", { id, name });
}

export function deletePaperGroup(id: string): Promise<void> {
  return invoke<void>("delete_paper_group", { id });
}

export function setPaperGroup(paperId: string, groupId: string | null): Promise<void> {
  return invoke<void>("set_paper_group", { paperId, groupId });
}

/** What a Bilibili URL offers, shown before downloading it. */
export interface BilibiliEpisode {
  index: number;
  title: string;
  durationSec: number;
}

export interface BilibiliPreview {
  title: string;
  episodes: BilibiliEpisode[];
  /** Video description; authors usually name the textbook here. */
  description: string;
  /** Description lines that look like textbook references. */
  textbookHints: string[];
  /** Links found in the description. */
  links: string[];
  /** Cloud-drive extraction codes mentioned next to those links. */
  accessCodes: string[];
  /** How many comments were scanned for textbook clues. */
  commentsScanned: number;
  /** True when the link points at a multi-part series. */
  series: boolean;
  /** 合集 the video belongs to; importing brings in every episode. */
  season?: {
    id: number;
    title: string;
    episodes: { bvid: string; title: string; durationSec: number }[];
  } | null;
}

/** One row of a B 站 keyword search (the 「探索」page's Bilibili tab). */
export interface BilibiliHit {
  bvid: string;
  title: string;
  author: string;
  /** Total length in seconds. */
  durationSec: number;
  play: number;
  /** Protocol-relative thumbnail, e.g. `//i2.hdslb.com/….jpg`. */
  pic: string;
  /** Unix seconds. */
  pubdate: number;
  description: string;
}

export type BilibiliOrder = "totalrank" | "click" | "pubdate" | "stow";

export const BILIBILI_ORDERS: Array<{ id: BilibiliOrder; label: string }> = [
  { id: "totalrank", label: "综合" },
  { id: "click", label: "最多播放" },
  { id: "stow", label: "最多收藏" },
  { id: "pubdate", label: "最新" },
];

export function searchBilibili(
  keyword: string,
  page = 1,
  order: BilibiliOrder = "totalrank",
): Promise<BilibiliHit[]> {
  return invoke<BilibiliHit[]>("search_bilibili", { keyword, page, order });
}

/**
 * Loads a B 站 cover picture as a `data:` URL. The page origin cannot load
 * `*.hdslb.com` pictures directly, so the backend fetches them.
 */
export function bilibiliThumb(url: string): Promise<string> {
  return invoke<string>("bilibili_thumb", { url });
}

export interface BilibiliProgress {
  stage: "download" | "register";
  percent: number;
  detail: string;
}

export function probeBilibili(url: string): Promise<BilibiliPreview> {
  return invoke<BilibiliPreview>("probe_bilibili", { url });
}

/** Downloads a Bilibili video/collection into `baseDir` and registers it. */
export function importBilibili(
  url: string,
  baseDir?: string | null,
  title?: string | null,
): Promise<Course> {
  return invoke<Course>("import_bilibili", {
    url,
    baseDir: baseDir ?? null,
    title: title ?? null,
  });
}

/**
 * Tries the description links and attaches the first real PDF it finds.
 * Resolves to null when none of them is downloadable without a login.
 */
export async function downloadTextbook(
  courseId: string,
  urls: string[],
): Promise<Course | null> {
  const course = await invoke<Course | null>("download_textbook", { courseId, urls });
  return course ?? null;
}

export interface OcwHandout {
  label: string;
  url: string;
}

export interface OcwLecture {
  title: string;
  pageUrl: string;
}

export interface OcwCourse {
  title: string;
  instructor: string;
  handouts: OcwHandout[];
  lectures: OcwLecture[];
  sourceUrl: string;
}

export interface OcwProgress {
  stage: string;
  done?: number;
  total?: number;
  detail?: string;
}

/** Reads an OCW course page through an optional proxy. */
export async function probeOcw(url: string, proxy?: string): Promise<OcwCourse> {
  return invoke<OcwCourse>("probe_ocw", { url, proxy: proxy?.trim() || null });
}

/** Downloads every handout, merges them into one textbook and adds the course. */
export async function importOcw(
  url: string,
  baseDir?: string | null,
  proxy?: string,
  title?: string | null,
  withVideos?: boolean,
  transcribe?: boolean,
  bilibili?: string | null,
): Promise<Course> {
  return invoke<Course>("import_ocw", {
    url,
    baseDir: baseDir ?? null,
    proxy: proxy?.trim() || null,
    title: title ?? null,
    withVideos: withVideos ?? false,
    transcribe: transcribe ?? false,
    bilibili: bilibili?.trim() || null,
  });
}

/** Listens for `ocw-progress` events during an import. */
export async function onOcwProgress(
  handler: (event: OcwProgress) => void,
): Promise<UnlistenFn> {
  return listen<OcwProgress>("ocw-progress", (event) => handler(event.payload));
}

/** Asks the running long job (course import / transcription) to stop. */
export async function cancelTask(): Promise<void> {
  await invoke("cancel_task");
}

/** Copies a user-picked PDF into the course and makes it the textbook. */
export interface CourseSupplement {
  name: string;
  url: string;
}

export function addCourseSupplement(courseId: string, name: string, url: string): Promise<CourseSupplement[]> {
  return invoke<CourseSupplement[]>("add_course_supplement", { courseId, name, url });
}

export function removeCourseSupplement(courseId: string, index: number): Promise<CourseSupplement[]> {
  return invoke<CourseSupplement[]>("remove_course_supplement", { courseId, index });
}

export function openCourseSupplement(url: string): Promise<void> {
  return invoke("open_course_supplement", { url });
}

export function attachTextbook(courseId: string, pdfPath: string): Promise<Course> {
  return invoke<Course>("attach_textbook", { courseId, pdfPath });
}

export async function onBilibiliProgress(
  handler: (event: BilibiliProgress) => void,
): Promise<UnlistenFn> {
  return listen<BilibiliProgress>("bilibili-progress", (e) => handler(e.payload));
}

/** One switchable model, from the backend catalog (ccSwitch + manual + failover). */
export interface ModelOption {
  id: string;
  providerId: string;
  providerName: string;
  model: string;
  vision: boolean;
  source: "ccswitch" | "manual" | "failover" | string;
  /** Wire protocol the app speaks to this endpoint: "anthropic" | "openai". */
  protocol?: string;
}

/** The user's persisted model choice; null clears it (follow ccSwitch). */
export interface ModelSelection {
  providerId: string;
  model: string;
}

/** One persisted chat attachment; `path` lives under $APPDATA/attachments. */
export interface SessionAttachment {
  mediaType: string;
  path?: string | null;
  assetUrl?: string | null;
}

/** One persisted message, as restored from the SQLite conversation store. */
export interface SessionMessage {
  seq: number;
  role: "user" | "assistant";
  content: string;
  images?: SessionAttachment[];
}

/** What `load_latest_session` returns; `sessionId: null` means "nothing stored". */
export interface SessionView {
  sessionId: string | null;
  title: string;
  messages: SessionMessage[];
}

/** One course passage quoted to the model; clicking it jumps to the source. */
export interface Citation {
  episodeId: string;
  tStart: number;
  section: string | null;
  pdfPage: number | null;
  snippet: string;
}

export type ChatEvent =
  | { type: "chunk"; text: string }
  | { type: "truncated" }
  | { type: "done" }
  | { type: "error"; message: string }
  | { type: "switched"; providerName: string; model: string }
  | { type: "sessionStarted"; sessionId: string; userSeq?: number }
  | { type: "budget"; used: number; inputCap: number; outputCap: number }
  | { type: "citations"; citations: Citation[] }
  // A finished generated image; markdown replaces the pending
  // [[GEN_IMAGE: ...]] marker in the last assistant bubble.
  | { type: "image"; markdown: string };

export function loadIndex(courseId?: string): Promise<Index> {
  return courseId ? invoke<Index>("load_index", { courseId }) : invoke<Index>("load_index");
}

export async function resolveAsset(
  kind: AssetKind,
  filename: string,
): Promise<string> {
  if (kind === "video" && isOnlineVideo(filename)) return filename;
  const resolved = await invoke<string>("resolve_asset", { kind, filename });
  // Videos are served over a loopback HTTP server (WKWebView can't stream
  // large files over the asset:// custom scheme). HTTP URLs are used as-is;
  // filesystem paths are wrapped with convertFileSrc().
  if (/^https?:\/\//i.test(resolved)) return resolved;
  return convertFileSrc(resolved);
}

export function getTranscriptWindow(
  episodeId: string,
  centerSec: number,
  beforeSec: number,
  afterSec: number,
): Promise<string> {
  return invoke<string>("get_transcript_window", {
    episodeId,
    centerSec,
    beforeSec,
    afterSec,
  });
}

export function listModels(): Promise<ModelOption[]> {
  return invoke<ModelOption[]>("list_models");
}

export interface ImageGenConfig {
  baseUrl: string;
  apiKey: string;
  model: string;
  resolution: string;
  /** Aspect ratio ("auto" or "16:9" style). */
  size: string;
  /** low / medium / high / auto. */
  quality: string;
}

export function getImageGenConfig(): Promise<ImageGenConfig> {
  return invoke<ImageGenConfig>("get_image_gen_config");
}

export function saveImageGenConfig(config: ImageGenConfig): Promise<void> {
  return invoke<void>("save_image_gen_config", { config });
}

// ---- MCP (Model Context Protocol) servers ---------------------------------

/** One configured MCP server (a subprocess command plus arguments). */
export interface McpServerConfig {
  name: string;
  command: string;
  args: string[];
  env: Record<string, string>;
  cwd?: string | null;
}

/** `mcp.json` — the server list shown in settings. */
export interface McpConfig {
  servers: McpServerConfig[];
}

/** A tool advertised by a server (`tools/list`). */
export interface McpTool {
  name: string;
  description: string;
  inputSchema: Record<string, unknown>;
}

/** Result of `tools/call`. */
export interface McpToolResult {
  text: string;
  isError: boolean;
}

export function mcpListServers(): Promise<McpConfig> {
  return invoke<McpConfig>("mcp_list_servers");
}

export function mcpUpsertServer(server: McpServerConfig): Promise<McpConfig> {
  return invoke<McpConfig>("mcp_upsert_server", { server });
}

export function mcpRemoveServer(name: string): Promise<McpConfig> {
  return invoke<McpConfig>("mcp_remove_server", { name });
}

export function mcpListTools(name: string): Promise<McpTool[]> {
  return invoke<McpTool[]>("mcp_list_tools", { name });
}

export function mcpCallTool(
  name: string,
  tool: string,
  args: Record<string, unknown> = {},
): Promise<McpToolResult> {
  return invoke<McpToolResult>("mcp_call_tool", { name, tool, args });
}

/**
 * Saves a generated image (local asset path decoded from its markdown URL)
 * to a user-chosen destination via the native save dialog. Resolves with a
 * `path (N bytes)` confirmation string.
 */
export function saveGeneratedImage(srcPath: string): Promise<string> {
  return invoke<string>("save_generated_image", { src: srcPath });
}

export function selectModel(selection: ModelSelection | null): Promise<LlmConfig> {
  return invoke<LlmConfig>("select_model", { selection });
}

/** One registered LLM prompt: effective `value` (override or default). */
export interface PromptView {
  key: string;
  label: string;
  value: string;
  default: string;
  custom: boolean;
}

export function listPrompts(): Promise<PromptView[]> {
  return invoke<PromptView[]>("list_prompts");
}

/** Saves one prompt override; `null` or blank reverts to the built-in default. */
export function savePrompt(key: string, value: string | null): Promise<void> {
  return invoke<void>("save_prompt", { key, value });
}

export function getLlmConfig(): Promise<LlmConfig> {
  return invoke<LlmConfig>("get_llm_config");
}

export function reloadLlmConfig(): Promise<LlmConfig> {
  return invoke<LlmConfig>("reload_llm_config");
}

/** Subtitle line of one episode (Whisper transcript), ready to display. */
export interface SubtitleLine {
  start: number;
  end: number;
  text: string;
}

/** Reads an episode's transcript as subtitle lines (backend filters boilerplate). */
export function loadTranscriptLines(
  episodeId: string,
  lang?: string,
): Promise<SubtitleLine[]> {
  return invoke<SubtitleLine[]>("load_transcript_lines", {
    episodeId,
    lang: lang ?? null,
  });
}

/** Probes an override (or the active provider when null) with a tiny request. */
export function testLlmConnection(
  overrideCfg: ManualOverride | null,
): Promise<string> {
  return invoke<string>("test_llm_connection", { overrideCfg });
}

export function saveManualOverride(
  overrideCfg: ManualOverride,
): Promise<LlmConfig> {
  return invoke<LlmConfig>("save_manual_override", { overrideCfg });
}

export function chat(request: ChatRequest): Promise<void> {
  return invoke<void>("chat", { request });
}

/** Reads the conversation to restore: the given session, else the most recent. */
export function loadLatestSession(sessionId?: string | null): Promise<SessionView> {
  return invoke<SessionView>("load_latest_session", { sessionId: sessionId ?? null });
}

export function toAssetUrl(absolutePath: string): string {
  return convertFileSrc(absolutePath);
}

/**
 * Subscribes to streaming chat events. Returns an unlisten function to call
 * on teardown.
 */
export async function onChatEvent(
  handler: (event: ChatEvent) => void,
): Promise<UnlistenFn> {
  return listen<ChatEvent>("chat://event", (e) => handler(e.payload));
}

/** Progress of the background chapter generator for one course. */
export interface AutoChaptersEvent {
  courseId: string;
  state: "running" | "done" | "failed";
  done?: number;
  total?: number;
  chapters?: number;
  detail?: string;
}

/** Regenerates chapters for a course from its transcripts (manual re-run). */
export function autoChapters(courseId: string): Promise<number> {
  return invoke<number>("auto_chapters", { courseId });
}

/** Subscribes to `auto-chapters` progress events. */
export async function onAutoChapters(
  handler: (event: AutoChaptersEvent) => void,
): Promise<UnlistenFn> {
  return listen<AutoChaptersEvent>("auto-chapters", (e) => handler(e.payload));
}

// ---- captured frames → structured derivations -----------------------------

export interface DerivationStep {
  text: string;
  latex: string;
}

export interface DerivationSymbol {
  name: string;
  meaning: string;
}

export interface Derivation {
  id: string;
  courseId: string;
  episodeId: string;
  videoTime: number;
  section: string | null;
  pdfPage: number | null;
  /** Relative to the course directory: `data/derivations/<id>.png`. */
  imagePath: string;
  imageFingerprint: string;
  title: string;
  summary: string;
  steps: DerivationStep[];
  symbols: DerivationSymbol[];
  result: string;
  confidence: "high" | "medium" | "low";
  model: string;
  createdAt: number;
  /** "derivation" for a video frame, "figure" for a cropped PDF figure. */
  kind?: string;
}

export interface AnalyzeFrameInput {
  courseId: string;
  episodeId: string;
  videoTime: number;
  /** PNG bytes as base64 (no data: prefix). */
  imageBase64: string;
  /**
   * Earlier capture of the same board. When present the model merges both
   * frames into one derivation (later frame wins where they disagree).
   */
  previousImageBase64?: string;
  /** True when the PNG is a crop of the blackboard/slide area only. */
  cropped?: boolean;
}

export function analyzeFrame(input: AnalyzeFrameInput): Promise<Derivation> {
  return invoke<Derivation>("analyze_frame", { ...input });
}

export function listDerivations(
  courseId?: string,
  limit?: number,
): Promise<Derivation[]> {
  return invoke<Derivation[]>("list_derivations", { courseId, limit });
}

export function deleteDerivation(id: string): Promise<void> {
  return invoke<void>("delete_derivation", { id });
}

/** What one course package contains right now (counts are read from disk). */
export interface CourseStatus {
  videos: number;
  transcripts: number;
  episodes: number;
  chapters: number;
  sections: number;
  hasIndex: boolean;
  placeholderIndex: boolean;
  textbook: string | null;
  textbookPages: number | null;
}

export interface CourseStatusRow {
  courseId: string;
  status: CourseStatus;
}

export function courseStatus(courseId?: string | null): Promise<CourseStatus> {
  return invoke<CourseStatus>("course_status", { courseId: courseId ?? null });
}

export function courseStatuses(): Promise<CourseStatusRow[]> {
  return invoke<CourseStatusRow[]>("course_statuses");
}

export interface DubProgress {
  courseId: string;
  episodeId: string;
  state?: "running" | "done" | "failed";
  done?: number;
  total?: number;
  file?: string;
  detail?: string;
}

/** 生成一讲的中文配音版（DeepSeek TTS 翻译 + 合成），返回课程内相对路径。 */
export function dubEpisode(
  courseId: string,
  episodeId: string,
  voice?: string,
  force?: boolean,
): Promise<string> {
  return invoke<string>("dub_episode", {
    courseId,
    episodeId,
    voice: voice ?? null,
    force: force ?? null,
  });
}

export async function onDubProgress(
  handler: (event: DubProgress) => void,
): Promise<UnlistenFn> {
  return listen<DubProgress>("dub-progress", (event) => handler(event.payload));
}

/** 已经生成过中文配音的讲次（持久化在课程目录的 dubbed/ 里）。 */
export function listDubbed(courseId?: string | null): Promise<string[]> {
  return invoke<string[]>("list_dubbed", { courseId: courseId ?? null });
}

/** arXiv paper metadata, shown before importing. */
export interface PaperPreview {
  arxivId: string;
  title: string;
  authors: string[];
  abstract: string;
  year?: number | null;
  venue: string;
  sourceUrl: string;
  hasHtml: boolean;
}

export interface PaperProgress {
  stage: string;
  detail: string;
}

export function probePaper(input: string): Promise<PaperPreview> {
  return invoke<PaperPreview>("probe_paper", { input });
}

export function importPaper(input: string, baseDir?: string): Promise<Course> {
  return invoke<Course>("import_paper", { input, baseDir: baseDir || null });
}

/** A PDF already on disk becomes a paper course (no network needed). */
export function importLocalPaper(pdfPath: string, baseDir?: string): Promise<Course> {
  return invoke<Course>("import_local_paper", { pdfPath, baseDir: baseDir || null });
}

/** One row of the arXiv discovery feed (what the「探索」tab lists). */
export interface FeedPaper {
  arxivId: string;
  version: string;
  title: string;
  authors: string[];
  abstract: string;
  /** `YYYY-MM-DD` submission date. */
  published: string;
  primaryCategory: string;
  categories: string[];
  comment: string;
  journalRef: string;
  doi: string;
}

export interface Feed {
  query: string;
  total: number;
  papers: FeedPaper[];
}

/**
 * Lists papers newest-first: a keyword search, a category listing
 * (`input` empty → `category`, default `cs.LG`) or an author feed (`au:Name`).
 */
export function discoverPapers(input: string, category = "", max = 20): Promise<Feed> {
  return invoke<Feed>("discover_papers", { input: input || null, category: category || null, max });
}

/** AI 资讯日报：把一批 feed 条目交给模型生成中文简报（后端组 prompt，单次调用）。 */
export interface NewsItem {
  kind: "arxiv" | "github" | "hn" | "hf" | "rss";
  title: string;
  url: string;
  date: string;
  extra: string;
  summary: string;
}

export function searchGithub(q: string, max = 10): Promise<NewsItem[]> {
  return invoke("search_github", { q, max });
}

export function searchHn(q: string, max = 10): Promise<NewsItem[]> {
  return invoke("search_hn", { q, max });
}

export function searchHfDaily(max = 20): Promise<NewsItem[]> {
  return invoke("search_hf_daily", { max });
}

export function fetchRadarRss(url: string, keyword = "", max = 20): Promise<NewsItem[]> {
  return invoke("fetch_radar_rss", { url, keyword, max });
}

export function newsDigest(papers: FeedPaper[]): Promise<string> {
  return invoke<string>("news_digest", { papers });
}

export interface PaperTerm {
  term: string;
  meaning: string;
}

export interface PaperSummary {
  tldr: string;
  problem: string;
  method: string;
  results: string[];
  limitations: string[];
  terms: PaperTerm[];
}

/** Structured overview of a paper; cached server-side until `force`. */
export function paperInsights(courseId?: string, force?: boolean): Promise<PaperSummary> {
  return invoke<PaperSummary>("paper_insights", {
    courseId: courseId || null,
    force: force === true,
  });
}

export interface PaperCard {
  markdown: string;
  model: string;
  createdAt: number;
}

/** 16-section reading card of a paper; cached until `force`. */
export function paperCard(courseId?: string, force?: boolean): Promise<PaperCard> {
  return invoke<PaperCard>("paper_card", {
    courseId: courseId || null,
    force: force === true,
  });
}

/** Progress event of [`generateReader`]. */
export interface ReaderEvent {
  stage: string;
  message: string;
  done: number;
  total: number;
  blockId: string;
  text: string;
}

export interface ReaderPaper {
  title: string;
  venue: string;
  source_type: string;
  language: string;
  source_path: string;
}

export interface ReaderBlock {
  id: string;
  page: number;
  type: string;
  order: number;
  original_text: string;
  translation: string;
  bbox: number[];
  confidence: string;
  refs: string[];
  insert_after?: string;
}

export interface ReaderPage {
  page: number;
  block_ids: string[];
}

export interface ReaderFigure {
  id: string;
  page: number;
  caption_id: string;
  image_path?: string;
  bbox: number[];
  placement_hint: string;
  placed_after: string;
  alt_text: string;
}

export interface ReaderEquation {
  id: string;
  page: number;
  equation_number?: string;
  latex: string;
  bbox: number[];
  confidence: string;
  image_path?: string;
}

export interface ReaderGlossary {
  term: string;
  translation: string;
  note: string;
}

export interface ReaderBundle {
  paper: ReaderPaper;
  blocks: ReaderBlock[];
  pages: ReaderPage[];
  figures: ReaderFigure[];
  equations: ReaderEquation[];
  glossary: ReaderGlossary[];
  notes: string;
  model: string;
  generated_at: number;
  draft: boolean;
}

/** Loads the cached whole-paper bilingual reader, if one was generated. */
export function loadReader(courseId?: string): Promise<ReaderBundle | null> {
  return invoke<ReaderBundle | null>("load_reader", { courseId: courseId || null });
}

/**
 * Generates (or reuses) the whole-paper bilingual reader: blocks, captions,
 * equations, embedded images and per-block translations. A complete bundle is
 * returned without touching the model; `force` re-runs the translation.
 */
export function generateReader(
  courseId?: string,
  force?: boolean,
  onEvent?: (event: ReaderEvent) => void,
): Promise<ReaderBundle> {
  return invoke<ReaderBundle>("generate_reader", {
    courseId: courseId || null,
    force: force === true,
    onEvent: new Channel((event: ReaderEvent) => onEvent?.(event)),
  });
}

/** Copies paper.md / source_map.json / translation_notes.md / assets/ to `dir`. */
export function exportReader(dir: string, courseId?: string): Promise<number> {
  return invoke<number>("export_reader", { courseId: courseId || null, dir });
}

/** Interprets a figure cropped out of the paper (or any PDF page). */
export function analyzeFigure(
  courseId: string,
  pdfPage: number,
  imageBase64: string,
): Promise<Derivation> {
  return invoke<Derivation>("analyze_figure", { courseId, pdfPage, imageBase64 });
}

// ── Formula explanations ───────────────────────────────────────────────────

export type FormulaLevel = "intuition" | "undergraduate" | "rigorous";

export interface FormulaSymbol {
  symbol: string;
  meaning: string;
  kind?: string;
}

export interface FormulaStep {
  title: string;
  latex: string;
  why: string;
}

export interface FormulaPrerequisite {
  concept: string;
  oneLiner: string;
  whyHere: string;
}

export interface FormulaCheck {
  question: string;
  answer: string;
}

export interface FormulaExplanation {
  id: string;
  courseId: string;
  pdfPage: number;
  fingerprint: string;
  level: FormulaLevel | string;
  imagePath: string;
  title: string;
  latex: string;
  intuition: string;
  symbols: FormulaSymbol[];
  steps: FormulaStep[];
  prerequisites: FormulaPrerequisite[];
  pitfalls: string[];
  check: FormulaCheck;
  confidence: "high" | "medium" | "low" | string;
  model: string;
  createdAt: number;
}

/** Aborts the in-flight frame/figure/formula analysis on the backend. */
export function cancelAnalysis(): Promise<void> {
  return invoke("cancel_analysis");
}

/** Explains a formula crop; cached per (crop, level) on the backend. */
export function explainFormula(
  courseId: string,
  pdfPage: number,
  imageBase64: string,
  context: string,
  level: string,
  force = false,
): Promise<FormulaExplanation> {
  return invoke<FormulaExplanation>("explain_formula", {
    courseId,
    pdfPage,
    imageBase64,
    contextText: context,
    level,
    force,
  });
}

export function listFormulas(courseId: string, limit = 100): Promise<FormulaExplanation[]> {
  return invoke<FormulaExplanation[]>("list_formulas", { courseId, limit });
}

export function deleteFormula(id: string): Promise<void> {
  return invoke<void>("delete_formula", { id });
}

export function onPaperProgress(
  handler: (event: PaperProgress) => void,
): Promise<UnlistenFn> {
  return listen<PaperProgress>("paper-progress", (event) => handler(event.payload));
}

// ── 3GPP specifications ────────────────────────────────────────────────────

/** The 5G (38 series) specs the discover page offers first. */
export const COMMON_SPECS: ReadonlyArray<readonly [number: string, title: string]> = [
  ["38.300", "NR and NG-RAN overall description; Stage 2"],
  ["38.331", "NR; Radio Resource Control (RRC) protocol specification"],
  ["38.321", "NR; Medium Access Control (MAC) protocol specification"],
  ["38.322", "NR; Radio Link Control (RLC) protocol specification"],
  ["38.323", "NR; Packet Data Convergence Protocol (PDCP) specification"],
  ["38.214", "NR; Physical layer procedures for data"],
  ["38.211", "NR; Physical channels and modulation"],
  ["38.212", "NR; Multiplexing and channel coding"],
  ["38.213", "NR; Physical layer procedures for control"],
  ["38.101", "NR; User Equipment (UE) radio transmission and reception"],
  ["38.104", "NR; Base Station (BS) radio transmission and reception"],
  ["38.401", "NG-RAN; Architecture description"],
];
/** Releases offered in the picker. 16 is the default (per the user's choice). */
export const SPEC_RELEASES: ReadonlyArray<{ release: number; note: string }> = [
  { release: 15, note: "" },
  { release: 16, note: "默认" },
  { release: 17, note: "" },
  { release: 18, note: "最新" },
];
export const DEFAULT_SPEC_RELEASE = 16;

export interface SpecMeta {
  number: string;
  title: string;
  release: number;
  version: string;
  code: string;
  published: string;
  url: string;
}
export interface SpecVersion {
  code: string;
  version: string;
  release: number;
  /** `x.y.0`: approved under change control. Anything else is a draft. */
  frozen: boolean;
  date: string;
  size: string;
}
export interface SpecPreview {
  meta: SpecMeta;
  versions: SpecVersion[];
  recommended: SpecVersion;
}
export interface SpecProgress {
  stage: "metadata" | "download" | "convert" | "index" | "register";
  detail: string;
}

/** Lists every published version of a spec and picks the release's newest frozen one. */
export function probeSpec(input: string, release?: number): Promise<SpecPreview> {
  return invoke<SpecPreview>("probe_spec", { input, release: release ?? null });
}
/** Downloads the chosen version, converts it with pandoc and registers it as a course. */
export function importSpec(
  input: string,
  release?: number,
  version?: string,
  baseDir?: string,
): Promise<Course> {
  return invoke<Course>("import_spec", {
    input,
    release: release ?? null,
    version: version || null,
    baseDir: baseDir || null,
  });
}
export function onSpecProgress(handler: (event: SpecProgress) => void): Promise<UnlistenFn> {
  return listen<SpecProgress>("spec-progress", (event) => handler(event.payload));
}
/** The pandoc HTML of the active spec course (empty when the course is not a spec). */
export function specHtml(): Promise<string> {
  return invoke<string>("spec_html");
}

// ── Highlights & notes ─────────────────────────────────────────────────────

/** Normalized rectangle (0..1) inside the page box. */
export interface HighlightRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface HighlightAttachment {
  translation: string;
  explanation: string;
}

export interface Highlight {
  id: string;
  courseId: string;
  pdfPage: number;
  section?: string | null;
  text: string;
  note: string;
  translation?: string;
  explanation?: string;
  question?: string;
  /** 精读：sentence structure + writing notes, when one was made for this passage. */
  closeReading?: CloseReading | null;
  /** The AI's answer to `question`, filed on the passage ("" when none was asked). */
  answer?: string;
  color: string;
  rect: HighlightRect;
  createdAt: number;
}

export interface SaveHighlightInput {
  courseId: string;
  pdfPage: number;
  text: string;
  rect: HighlightRect;
  section?: string | null;
  color?: string;
  note?: string;
  translation?: string;
  explanation?: string;
  question?: string;
  closeReading?: CloseReading | null;
  answer?: string;
}

export function listHighlights(courseId?: string, page?: number): Promise<Highlight[]> {
  return invoke<Highlight[]>("list_highlights", {
    courseId: courseId || null,
    page: typeof page === "number" ? page : null,
  });
}

export function saveHighlight(input: SaveHighlightInput): Promise<Highlight> {
  return invoke<Highlight>("save_highlight", {
    courseId: input.courseId,
    pdfPage: input.pdfPage,
    text: input.text,
    rect: input.rect,
    section: input.section ?? null,
    note: input.note ?? null,
    translation: input.translation ?? null,
    explanation: input.explanation ?? null,
    question: input.question ?? null,
    closeReading: input.closeReading ?? null,
    color: input.color ?? "yellow",
    answer: input.answer ?? null,
  });
}

/** Files the AI's answer on the highlight it was asked about. */
export function setHighlightAnswer(id: string, question: string, answer: string): Promise<boolean> {
  return invoke<boolean>("set_highlight_answer", { id, question, answer });
}

/** Recolours a highlight; the page redraws it at once. */
export function setHighlightColor(id: string, color: HighlightColor): Promise<boolean> {
  return invoke<boolean>("set_highlight_color", { id, color });
}

/** Saves a close reading on a highlight that already exists (高亮在前、精读在后). */
export function attachCloseReading(id: string, closeReading: CloseReading): Promise<boolean> {
  return invoke<boolean>("attach_close_reading", { id, closeReading });
}

export function attachAnnotation(
  id: string,
  translation: string,
  explanation: string,
  question = "",
): Promise<boolean> {
  return invoke<boolean>("attach_annotation", { id, translation, explanation, question });
}

export function updateHighlightNote(id: string, note: string): Promise<boolean> {
  return invoke<boolean>("update_highlight_note", { id, note });
}

/**
 * Auto-translates a selected passage (划词). Cached on the backend by content
 * hash, so re-selecting the same sentence is free.
 */
export interface TextAnnotation {
  translation: string;
  explanation: string;
}

/** One word or term that made the sentence hard. */
export interface HardWord {
  w: string;
  pos: string;
  meaning: string;
  /** American IPA, as `/…/`; absent on cards saved before phonetics existed. */
  phonetic?: string;
}

/** How the sentence is built and how that construction can be reused. */
export interface WritingNotes {
  technique: string;
  pattern: string;
  rewrite: string;
  tip: string;
}

/** 精读：难句拆解（主干 → 难点 → 译文）+ 论文写法学习。 */
export interface CloseReading {
  /** From the main clause outward, one step per item. */
  structure: string[];
  words: HardWord[];
  translation: string;
  writing: WritingNotes;
}

/** 划词标注：一次调用拿到译文 + 解释（后端按内容指纹缓存）。 */
export function annotateText(text: string): Promise<TextAnnotation> {
  return invoke<TextAnnotation>("annotate_text", { text });
}

/** 精读卡片的来源：哪篇论文、哪一页、哪一节、前后文。 */
export interface ReadingSource {
  courseId: string;
  pdfPage: number;
  section?: string | null;
  context?: string;
}

/** 知识库里的一张精读卡片：一篇论文的一句话 + 精读 + 来源。 */
export interface ReadingCard {
  id: number;
  courseId: string;
  pdfPage: number;
  section: string | null;
  sentence: string;
  context: string;
  pattern: string;
  reading: CloseReading;
  model: string;
  createdAt: number;
  updatedAt: number;
}

/** 导出 Obsidian 文件夹的结果。 */
export interface ObsidianExportReport {
  dir: string;
  files: number;
  sentences: number;
  patterns: number;
  words: number;
}

/**
 * 精读一个难句：拆结构、挑难词、给译文，并讲这句话的写法与可复用句型。
 * `context` 是页面上这句话前后的文字；同一句话按内容指纹缓存。
 * 带 `source` 时精读结果同时存入英语学习知识库。
 */
export function closeReadText(sentence: string, context?: string, source?: ReadingSource): Promise<CloseReading> {
  return invoke<CloseReading>("close_read_text", { sentence, context: context ?? null, source: source ?? null });
}

/** 知识库卡片，最新的在前；`courseId` 只看一篇，`query` 全文检索（原句/译文/术语/句型）。 */
export function listReadings(courseId?: string | null, query?: string | null): Promise<ReadingCard[]> {
  return invoke<ReadingCard[]>("list_readings", { courseId: courseId ?? null, query: query ?? null });
}

export function deleteReading(id: number): Promise<boolean> {
  return invoke<boolean>("delete_reading", { id });
}

/** 导出成 Obsidian 兼容的 Markdown 文件夹（一句型/一词/一句一个文件，`[[双链]]`）。 */
export function exportReadingsObsidian(dir: string, courseId?: string | null): Promise<ObsidianExportReport> {
  return invoke<ObsidianExportReport>("export_readings_obsidian", { dir, courseId: courseId ?? null });
}

export function translateText(text: string): Promise<string> {
  return invoke<string>("translate_text", { text });
}

/** Translates a page of short passages in one request; Chinese/too-short entries come back null. */
export function translateMany(texts: string[]): Promise<Array<string | null>> {
  return invoke<Array<string | null>>("translate_many", { texts });
}

/** A finished line of [`translateDocument`]: `index` into the request's `texts`. */
export interface TranslatedLine {
  index: number;
  text: string;
}

/**
 * Translates a whole document progressively: untranslated passages go out in
 * slices. The callback receives completed lines for this request only.
 * The promise resolves with the complete result, including cached lines.
 */
export function translateDocument(
  texts: string[],
  onLine: (line: TranslatedLine) => void,
): Promise<Array<string | null>> {
  return invoke<Array<string | null>>("translate_document", { texts, onLine: new Channel(onLine) });
}

export function deleteHighlight(id: string): Promise<boolean> {
  return invoke<boolean>("delete_highlight", { id });
}

/** Markdown of all highlights, grouped by page (client-side, no round trip). */
export function highlightsToMarkdown(title: string, highlights: Highlight[]): string {
  const lines: string[] = [`# ${title} · 高亮与笔记`, ""];
  if (!highlights.length) {
    lines.push("（还没有高亮）");
    return lines.join("\n");
  }
  const pages = [...new Set(highlights.map((h) => h.pdfPage))].sort((a, b) => a - b);
  for (const page of pages) {
    lines.push(`## 第 ${page} 页`, "");
    for (const h of highlights.filter((x) => x.pdfPage === page)) {
      lines.push(`> ${h.text.replace(/\n/g, " ")}`, "");
      if (h.section) lines.push(`- 位置：§${h.section} · p.${page}`);
      if (h.question) lines.push(`- 疑问：${h.question.replace(/\n/g, " ")}`);
      if (h.answer) lines.push(`- AI 回答：${h.answer.replace(/\n/g, " ")}`);
      if (h.note) lines.push(`- 笔记：${h.note.replace(/\n/g, " ")}`);
      const reading = h.closeReading;
      if (reading) {
        lines.push("");
        lines.push("### 精读", "");
        if (reading.structure?.length) {
          lines.push("结构拆解：", "");
          for (const step of reading.structure) lines.push(`- ${step}`);
          lines.push("");
        }
        if (reading.words?.length) {
          lines.push("难点：", "");
          for (const w of reading.words) lines.push(`- **${w.w}**${w.pos ? ` ${w.pos}` : ""} — ${w.meaning}`);
          lines.push("");
        }
        if (reading.translation) lines.push(`译文：${reading.translation}`, "");
        const w = reading.writing;
        if (w) {
          lines.push("写法学习：", "");
          if (w.technique) lines.push(`- 手法：${w.technique}`);
          if (w.pattern) lines.push(`- 句型：\`${w.pattern}\``);
          if (w.rewrite) lines.push(`- 仿写：${w.rewrite}`);
          if (w.tip) lines.push(`- 何时用：${w.tip}`);
        }
      }
      lines.push("");
    }
  }
  return lines.join("\n");
}

export interface ResearchCitation {
  label: string;
  sourceId: string;
  title: string;
  page: number | null;
  section: string | null;
  excerpt: string;
}

export type ResearchMode = "general" | "closeReading" | "compare" | "claimCheck" | "reproduction" | "researchGap";

export interface ResearchAnswer {
  provider?: "notebooklm" | null;
  text: string;
  evidence?: ResearchCitation[];
  context?: { documents: number; passages: number; notes: number; memories?: number } | null;
  citations: ResearchCitation[];
  unavailable: string[];
  coverage?: { sourceId: string; title: string; verifiedQuotes: number; directPassages?: number }[];
}

export interface AgentMemory {
  id: string;
  scope: string;
  title: string;
  content: string;
  sourceIds: string[];
  createdAt: number;
  updatedAt: number;
  /** preference | learning | hypothesis | verified（旧库缺省 learning）。 */
  kind?: "preference" | "learning" | "hypothesis" | "verified";
  /** pending | active | paused | invalidated（旧库缺省 active；pending=自动候选待确认）。 */
  state?: "pending" | "active" | "paused" | "invalidated";
  /** 候选的证据摘录（PR6，来自用户问题的原文片段）。 */
  evidenceQuote?: string;
  /** 进入 paused/invalidated 时的原因（纠正历史）。 */
  stateReason?: string;
  pinned?: boolean;
  /** 记忆来源（§7.4）：user_explicit / user_correction / quiz_result / model_candidate。 */
  origin?: string;
}

export function listAgentMemories(scope?: string): Promise<AgentMemory[]> {
  return invoke<AgentMemory[]>("list_agent_memories", { scope: scope ?? null });
}

export function deleteAgentMemory(id: string): Promise<boolean> {
  return invoke<boolean>("delete_agent_memory", { id });
}

export interface SaveAgentMemoryInput {
  scope: string;
  title: string;
  content: string;
  kind: string;
  sourceIds?: string[];
}

export function saveAgentMemory(input: SaveAgentMemoryInput): Promise<AgentMemory> {
  return invoke<AgentMemory>("save_agent_memory", {
    scope: input.scope,
    title: input.title,
    content: input.content,
    kind: input.kind,
    sourceIds: input.sourceIds ?? null,
  });
}

/** 用户级偏好（preferences.json）。缺省全关：跨会话回忆是显式开启的功能。 */
export interface UserPreferences {
  crossSessionRecall: boolean;
  /** 长期记忆总开关（旧配置缺省 true，由后端 serde default 补齐）。 */
  memoriesEnabled?: boolean;
  /** PR6 候选自动提取试点（默认关；关闭时取消排队任务）。 */
  candidateExtractionEnabled: boolean;
}

/** PR6 抽取队列条目（设置调试用；候选本体在 agent_memories 的 pending 组）。 */
export interface MemoryJob {
  id: string;
  sourceType: string;
  sourceId: string;
  turnId: string;
  status: string;
  attempts: number;
  nextAttemptAt: number;
  errorCode: string;
  createdAt: number;
  updatedAt: number;
}

export function getUserPreferences(): Promise<UserPreferences> {
  return invoke<UserPreferences>("get_user_preferences");
}

export function setCrossSessionRecall(enabled: boolean): Promise<UserPreferences> {
  return invoke<UserPreferences>("set_cross_session_recall", { enabled });
}

export function setCandidateExtractionEnabled(enabled: boolean): Promise<UserPreferences> {
  return invoke<UserPreferences>("set_candidate_extraction_enabled", { enabled });
}

export function listMemoryJobs(): Promise<MemoryJob[]> {
  return invoke<MemoryJob[]>("list_memory_jobs");
}

export function retryMemoryJob(id: string): Promise<boolean> {
  return invoke<boolean>("retry_memory_job", { id });
}

export function setAgentMemoryState(
  id: string,
  newState: "active" | "paused" | "invalidated",
  reason = "",
): Promise<AgentMemory> {
  return invoke("set_agent_memory_state", { id, newState, reason });
}

export function setAgentMemoryPinned(id: string, pinned: boolean): Promise<AgentMemory> {
  return invoke("set_agent_memory_pinned", { id, pinned });
}

export interface AgentStep {
  kind: string;
  name: string;
  input: string;
  summary: string;
}

export type ResearchTurnStatus =
  | "running"
  | "completed"
  | "failed"
  | "interrupted";

export interface ResearchTurn extends ResearchAnswer {
  id: string;
  question: string;
  /** Screenshots attached to the question (persisted on disk). */
  images?: SessionAttachment[];
  mode?: ResearchMode;
  sourceIds: string[] | null;
  skill?: string | null;
  /** Skills actually loaded for this turn (picked, auto-preloaded, or pulled by the model). */
  skillsLoaded?: string[];
  steps?: AgentStep[];
  agent?: boolean;
  status?: ResearchTurnStatus;
  error?: string;
  /** Wall-clock creation time in milliseconds (0/absent for legacy turns). */
  createdAt?: number;
  /** Post-answer follow-up questions suggested by the model (may be absent). */
  suggestedQuestions?: string[];
}

export interface ResearchProgress {
  conversationId: string;
  requestId: string;
  step: AgentStep;
}

export interface ResearchConversation {
  id: string;
  title: string;
  notebookId: string | null;
  sourceIds: string[];
  /** Library (paper group) the conversation belongs to; absent = all documents. */
  groupId?: string | null;
  turns: ResearchTurn[];
}

export interface ResearchRequest {
  notebooklm?: { notebookId: string; sources: Record<string, string>; sourceIds?: string[] };
  conversationId: string;
  requestId: string;
  notebookId: string | null;
  question: string;
  /** Screenshots attached to this question (vision models only). */
  images?: ChatImage[];
  mode: ResearchMode;
  sourceIds: string[];
  skill?: string | null;
  agent?: boolean;
  studio?: boolean;
  /** Studio 产物类型（检查点行用它支持重启后重建请求）。 */
  artifactKind?: string;
  /** Library (paper group) the conversation belongs to; null = all documents. */
  groupId?: string | null;
  /** NotebookLM 单次确认：把本地长期记忆（≤3 条、≤1200 字）附到本次提问。 */
  attachMemory?: boolean;
}

/** Studio 生成任务检查点：重启后展示未完成任务并允许手动重试。 */
export interface StudioTask {
  id: string;
  kind: string;
  mode: ResearchMode | string;
  question: string;
  sourceIds: string[];
  notebookId: string;
  status: string;
  error: string;
  createdAt: number;
  updatedAt: number;
}

export function listStudioTasks(): Promise<StudioTask[]> {
  return invoke("list_studio_tasks");
}

export function deleteStudioTask(id: string): Promise<boolean> {
  return invoke("delete_studio_task", { id });
}

export function loadResearchHistory(legacy: unknown[]): Promise<ResearchConversation[]> {
  return invoke("load_research_history", { legacy });
}

export function askResearch(request: ResearchRequest): Promise<ResearchConversation> {
  return invoke("ask_research", { request });
}

export function cancelResearch(): Promise<void> {
  return invoke("cancel_research");
}

export async function onResearchProgress(
  handler: (progress: ResearchProgress) => void,
): Promise<UnlistenFn> {
  return listen<ResearchProgress>("research-progress", (event) => handler(event.payload));
}

export function saveResearchNote(note: {
  conversationId: string;
  turnId: string;
  notebookId: string;
  title: string;
  text: string;
}): Promise<void> {
  return invoke("save_research_note", note);
}

export function saveChatNote(note: {
  notebookId: string;
  notebookTitle: string;
  messageId: string;
  title: string;
  text: string;
}): Promise<void> {
  return invoke("save_chat_note", note);
}

/** Studio artifacts (NotebookLM-style generated outputs). */
export type StudioArtifactKind = "report" | "mindmap" | "flashcards" | "quiz" | "html";

export interface StudioArtifact {
  id: string;
  notebookId: string;
  kind: StudioArtifactKind;
  title: string;
  content: string;
  sourceIds: string[];
  /** The prompt that produced the artifact (shown in the info dialog). */
  prompt?: string;
  createdAt: number;
}

export function saveStudioArtifact(artifact: {
  notebookId: string;
  kind: StudioArtifactKind;
  title: string;
  content: string;
  sourceIds: string[];
  prompt?: string;
}): Promise<StudioArtifact> {
  return invoke("save_studio_artifact", artifact);
}

// ---------------------------------------------------------------------------
// 多智能体协同研读（team）
// ---------------------------------------------------------------------------

export interface TeamTaskSpec {
  paperId: string;
  title: string;
  focus: string;
  questions: string[];
}

export interface TeamSkipped {
  paperId: string;
  reason: string;
}

export interface TeamPlan {
  summary: string;
  tasks: TeamTaskSpec[];
  skipped: TeamSkipped[];
}

export interface TeamEvidence {
  quote: string;
  page?: number | null;
  section?: string | null;
  kind?: string;
  verified: boolean;
}

export interface PaperFinding {
  claim: string;
  evidence: TeamEvidence[];
  confidence?: string;
}

export interface PaperDigest {
  paperId: string;
  title: string;
  oneLine?: string;
  researchQuestion?: string;
  method?: string;
  findings: PaperFinding[];
  assumptions?: string[];
  limitations?: string[];
  unanswered?: string[];
}

export interface AgentStepView {
  kind: string;
  name: string;
  input: string;
  summary: string;
}

export interface TeamTaskView {
  id: string;
  runId: string;
  paperId: string;
  title: string;
  status: "queued" | "running" | "completed" | "failed" | "skipped";
  digest: PaperDigest | null;
  steps: AgentStepView[];
  error: string | null;
  attempts: number;
  startedAt: number | null;
  finishedAt: number | null;
  updatedAt: number;
}

export interface TeamRunRow {
  id: string;
  notebookId: string;
  question: string;
  sourceIds: string[];
  options: TeamOptions;
  status: string;
  plan: TeamPlan | null;
  synthesis: TeamSynthesis | null;
  reportArtifactId: string | null;
  error: string | null;
  createdAt: number;
  updatedAt: number;
}

export interface TeamRunView {
  id: string;
  notebookId: string;
  question: string;
  sourceIds: string[];
  options: TeamOptions;
  status: string;
  plan: TeamPlan | null;
  synthesis: TeamSynthesis | null;
  reportArtifactId: string | null;
  error: string | null;
  createdAt: number;
  updatedAt: number;
  tasks: TeamTaskView[];
  report: StudioArtifact | null;
}

export interface MethodComparisonRow {
  dimension: string;
  values: Record<string, string>;
}

export interface ConsensusPoint {
  point: string;
  paperIds: string[];
  evidenceRefs: string[];
}

export interface ConflictPosition {
  paperIds: string[];
  claim: string;
  evidenceRefs: string[];
}

export interface TeamConflict {
  topic: string;
  positions: ConflictPosition[];
}

export interface ReadingStep {
  paperId: string;
  why: string;
  order: number;
}

export interface SynthesisCoverage {
  total: number;
  completed: number;
  failed: string[];
  skipped: string[];
  truncated: boolean;
}

export interface TeamSynthesis {
  overview: string;
  methodComparison: MethodComparisonRow[];
  consensus: ConsensusPoint[];
  conflicts: TeamConflict[];
  gaps: string[];
  readingPath: ReadingStep[];
  coverage: SynthesisCoverage;
}

export interface TeamOptions {
  autoStart: boolean;
  autoReport: boolean;
  concurrency?: number | null;
  reportFormat?: string | null;
  reportTemplate?: ReportTemplate | null;
}

export interface ReportTemplate {
  name: string;
  description: string;
}

export interface TeamRequest {
  notebookId: string;
  sourceIds: string[];
  question: string;
  mode: ResearchMode;
  options: TeamOptions;
  runId?: string | null;
}

export interface TeamTaskProgress {
  id: string;
  paperId: string;
  title: string;
  status: string;
  step?: AgentStepView | null;
}

export interface TeamProgress {
  runId: string;
  stage: string;
  done: number;
  total: number;
  task?: TeamTaskProgress | null;
  error?: string | null;
}

export function planTeam(request: TeamRequest): Promise<TeamRunView> {
  return invoke("plan_team", { request });
}

export function runTeam(request: TeamRequest): Promise<TeamRunView> {
  return invoke("run_team", { request });
}

export function startTeam(runId: string, options?: TeamOptions | null): Promise<TeamRunView> {
  return invoke("start_team", { runId, options: options ?? null });
}

export function updateTeamPlan(runId: string, plan: TeamPlan): Promise<TeamRunView> {
  return invoke("update_team_plan", { runId, plan });
}

export function getTeamRun(runId: string): Promise<TeamRunView | null> {
  return invoke("get_team_run", { runId });
}

export function listTeamRuns(notebookId?: string): Promise<TeamRunRow[]> {
  return invoke("list_team_runs", { notebookId: notebookId ?? null });
}

export function cancelTeam(runId: string): Promise<TeamRunView> {
  return invoke("cancel_team", { runId });
}

export function reportTeam(
  runId: string,
  options: TeamReportOptions,
): Promise<TeamRunView> {
  return invoke("report_team", { runId, options });
}

export function retryTeamTask(
  runId: string,
  paperId: string,
): Promise<TeamRunView> {
  return invoke("retry_team_task", { runId, paperId });
}

export interface TeamReportOptions {
  format?: string;
  template?: ReportTemplate;
}

export async function onTeamProgress(
  handler: (progress: TeamProgress) => void,
): Promise<UnlistenFn> {
  return listen<TeamProgress>("team-progress", (event) => handler(event.payload));
}

/** Asks the model to rewrite ONE markdown section of an artifact; the
 * original artifact is kept and the revision is returned as a new artifact. */
export function reviseStudioArtifact(
  id: string,
  instruction: string,
  section?: string,
): Promise<StudioArtifact> {
  return invoke("revise_studio_artifact", {
    id,
    instruction,
    section: section?.trim() ? section.trim() : null,
  });
}

export function renameStudioArtifact(id: string, title: string): Promise<string> {
  return invoke("rename_studio_artifact", { id, title });
}

/** Exports a presentation artifact; opens the native save dialog. */
export function exportStudioArtifact(id: string, format: "pdf" | "pptx"): Promise<string> {
  return invoke("export_studio_artifact", { id, format });
}

/** Writes the artifact HTML to a temp file and opens it in the default browser. */
export function openStudioArtifactPage(id: string): Promise<string> {
  return invoke("open_studio_artifact_page", { id });
}

export function listStudioArtifacts(notebookId?: string): Promise<StudioArtifact[]> {
  return invoke("list_studio_artifacts", { notebookId: notebookId ?? null });
}

export function deleteStudioArtifact(id: string): Promise<boolean> {
  return invoke("delete_studio_artifact", { id });
}

export async function loadPaperNotebooks<T>(): Promise<T[]> {
  const key = "matrixstudy.paper-notebooks.v1";
  const legacy = JSON.parse(localStorage.getItem(key) ?? "[]");
  const notebooks = await invoke<T[]>("load_paper_notebooks", { legacy });
  if (legacy.length) localStorage.removeItem(key);
  return notebooks;
}

export interface NotebookPaper {
  arxivId: string;
  title: string;
  error?: string | null;
}

export interface NotebookEvidence {
  id: string;
  sourceId?: string;
  citations?: ResearchCitation[];
  title: string;
  page?: number;
  text: string;
}

export interface PaperNotebook {
  id: string;
  title: string;
  question: string;
  sources: string[];
  notes: NotebookEvidence[];
  pendingPapers?: NotebookPaper[];
  emoji?: string;
  updatedAt?: number;
}

export function deletePaperNotebook(notebookId: string) {
  return invoke<void>("delete_paper_notebook", { id: notebookId });
}

export function queueNotebookPapers(notebookId: string, title: string | null, papers: NotebookPaper[]) {
  return invoke<PaperNotebook>("queue_notebook_papers", { notebookId, title, papers });
}

export function importNotebookPaper(notebookId: string, arxivId: string) {
  return invoke<PaperNotebook>("import_notebook_paper", { notebookId, arxivId });
}

export interface NotebookLmSource {
  id: string;
  title: string;
}

export interface NotebookLmStudioItem {
  id: string;
  kind: string;
  title: string;
  status: string;
  createdAt: string | null;
  sourceCount: number;
  errorReason: string | null;
  artifactUrl: string | null;
}

export interface NotebookLmStudioListing {
  notebookUrl: string | null;
  items: NotebookLmStudioItem[];
}

export type NotebookLmSlideFormat = "detailed_deck" | "presenter_slides";

export interface NotebookLmSlideDeckInput {
  notebookId: string;
  sourceIds: string[];
  slideFormat: NotebookLmSlideFormat;
  slideLength: "short" | "default";
  language: string;
  focusPrompt: string;
}

export interface NotebookLmStudioCreation {
  artifactId: string;
  status: string;
}

export type NotebookLmStudioPreview =
  | "pdf"
  | "image"
  | "audio"
  | "video"
  | "markdown"
  | "html"
  | "mindmap"
  | "code"
  | "unsupported";

export interface NotebookLmStudioDownload {
  artifactId: string;
  kind: string;
  preview: NotebookLmStudioPreview;
  path: string;
  text: string | null;
}

export function listNotebookLmNotebooks(): Promise<{ id: string; title: string }[]> {
  return invoke("list_notebooklm_notebooks");
}

export function listNotebookLmSources(notebookId: string): Promise<NotebookLmSource[]> {
  return invoke("list_notebooklm_sources", { notebookId });
}

export function listNotebookLmStudio(notebookId: string): Promise<NotebookLmStudioListing> {
  return invoke("list_notebooklm_studio", { notebookId });
}

export function createNotebookLmSlideDeck(input: NotebookLmSlideDeckInput): Promise<NotebookLmStudioCreation> {
  return invoke("create_notebooklm_slide_deck", { ...input });
}

export function getNotebookLmStudioItem(notebookId: string, artifactId: string): Promise<NotebookLmStudioItem> {
  return invoke("get_notebooklm_studio_item", { notebookId, artifactId });
}

export function downloadNotebookLmStudioItem(
  notebookId: string,
  artifactId: string,
  kind: string,
): Promise<NotebookLmStudioDownload> {
  return invoke("download_notebooklm_studio_item", { notebookId, artifactId, kind });
}

export function loginNotebookLm(fresh = false): Promise<void> {
  return invoke("login_notebooklm", { fresh });
}


// ---------------------------------------------------------------------------
// Skills (in-app catalog + copied skill files)
// ---------------------------------------------------------------------------

export interface SkillEntry {
  id: string;
  name: string;
  description: string;
  version?: string;
  root: string;
  path: string;
  hasManifest: boolean;
  requiresScripts: boolean;
  loadable: boolean;
  disabled: boolean;
  warnings: string[];
}

export interface SkillIssue {
  id: string;
  message: string;
}

export interface SkillCatalog {
  skills: SkillEntry[];
  issues: SkillIssue[];
  root: string;
  source: string;
}

export interface SkillFileInfo {
  path: string;
  chars: number;
  truncated: boolean;
}

export interface SkillOnDemand {
  condition: string;
  path: string;
}

export interface SkillDigest {
  entry: SkillEntry;
  body: string;
  files: SkillFileInfo[];
  onDemand: SkillOnDemand[];
  text: string;
  warnings: string[];
  budget: number;
}

export interface SkillSyncReport {
  source: string;
  dest: string;
  skills: number;
  files: number;
  bytes: number;
  issues: SkillIssue[];
}

export function listSkills(): Promise<SkillCatalog> {
  return invoke("list_skills");
}

export function previewSkill(
  id: string,
  axes?: Record<string, string[]> | null,
  onDemand?: string[] | null,
): Promise<SkillDigest> {
  return invoke("preview_skill", { id, axes: axes ?? null, onDemand: onDemand ?? null });
}

export function setSkillEnabled(id: string, enabled: boolean): Promise<SkillCatalog> {
  return invoke("set_skill_enabled", { id, enabled });
}

export function setSkillSource(source: string): Promise<SkillCatalog> {
  return invoke("set_skill_source", { source });
}

export function syncSkills(source?: string | null): Promise<SkillSyncReport> {
  return invoke("sync_skills", { source: source ?? null });
}

// --- diary ---------------------------------------------------------------

export interface DiaryDaySummary {
  date: string;
  title: string;
  mood: string | null;
  tags: string[];
  words: number;
}

export interface DiaryDocument {
  date: string;
  mood: string | null;
  tags: string[];
  body: string;
  mtimeNs: number;
}

export function listDiaryMonth(month: string): Promise<DiaryDaySummary[]> {
  return invoke("diary_list_month", { month });
}

export function readDiary(date: string): Promise<DiaryDocument | null> {
  return invoke("diary_read", { date });
}

export interface DiarySaveInput {
  date: string;
  mood: string | null;
  tags: string[];
  body: string;
  baseMtimeNs: number | null;
  force: boolean;
}

export function saveDiary(input: DiarySaveInput): Promise<DiaryDocument> {
  return invoke("diary_save", {
    date: input.date,
    mood: input.mood,
    tags: input.tags,
    body: input.body,
    baseMtimeNs: input.baseMtimeNs,
    force: input.force,
  });
}

export function todayDiaryDraft(today: string, sinceMs: number): Promise<string> {
  return invoke("diary_today_draft", { today, sinceMs });
}

export interface SavedImage {
  /** Markdown reference relative to the diary root, e.g. `assets/2026-12-21-1f2a.png`. */
  relativePath: string;
}

/** Absolute path of the diary `assets/` folder (for building asset:// URLs). */
export function diaryAssetsDir(): Promise<string> {
  return invoke("diary_assets_dir");
}

export function saveDiaryImage(input: {
  date: string;
  imageBase64: string;
  ext: string;
}): Promise<SavedImage> {
  return invoke("diary_save_image", {
    date: input.date,
    imageBase64: input.imageBase64,
    ext: input.ext,
  });
}
// ---------------------------------------------------------------------------
// 通过论文学英语：经典难句挖掘（mine.rs）
// ---------------------------------------------------------------------------

export interface MinedSentence {
  id: string;
  courseId: string;
  page: number;
  sentence: string;
  context: string;
  reason: string;
  stars: number;
  status: string;
  cardId: string | null;
  createdAt: number;
}

/** Mines classic hard sentences for a paper (idempotent per course). */
export function mineSentences(courseId?: string, max = 8): Promise<MinedSentence[]> {
  return invoke<MinedSentence[]>("mine_sentences", {
    courseId: courseId || null,
    max,
  });
}

export function listMinedSentences(courseId?: string): Promise<MinedSentence[]> {
  return invoke<MinedSentence[]>("list_mined_sentences", {
    courseId: courseId || null,
  });
}

export function setMinedStatus(id: string, status: string): Promise<void> {
  return invoke<void>("set_mined_status", { id, status });
}

/** CloseReading shape shared with the selection flow (structure/words/translation/writing). */
/** Reads one mined sentence (close reading; shares the selection cache). */
export function readMinedSentence(id: string): Promise<CloseReading> {
  return invoke<CloseReading>("read_mined_sentence", { id });
}

// ---------------------------------------------------------------------------
// Idea 库：原子化灵感卡片 + 业务痛点清单
// ---------------------------------------------------------------------------

/** 一张 Idea 卡片：只存最反直觉的 1~2 个机制，靠 problem + techTags 碰撞。 */
export interface IdeaCard {
  id: string;
  title: string;
  trick: string;
  transfer: string;
  limits: string;
  problem: string;
  techTags: string[];
  maturity: "green" | "yellow" | "red";
  sourceTitle: string;
  sourceUrl: string;
  /** 作者单位（机构，未知留空）。 */
  affiliation: string;
  /** 行业影响力一句话（引用量 / 工业采用等）。 */
  influence: string;
  /** 热度等级：hot | warm | cold。 */
  heat: "hot" | "warm" | "cold" | string;
  /** 验证状态：已复现 / 工业验证 / 仅论文实验 等。 */
  verified: string;
  /** 开源仓库链接，没有则空串。 */
  openSource: string;
  /** 论文的模型结构信息（骨干/模块/数据流一句话）。 */
  modelStructure: string;
  /** 用到的数学工具及其解决的难题（「工具→难题」）。 */
  mathTools: string;
  /** 来源分类（资讯频道标签，空=未分类）。 */
  topic: string;
  createdAt: number;
}

export interface BusinessProblem {
  code: string;
  name: string;
}

export function listIdeaCards(problem: string | null = null): Promise<IdeaCard[]> {
  return invoke("list_idea_cards", { problem });
}

export function saveIdeaCard(card: IdeaCard): Promise<IdeaCard> {
  return invoke("save_idea_card", { card });
}

export function deleteIdeaCard(id: string): Promise<boolean> {
  return invoke("delete_idea_card", { id });
}

export function listBusinessProblems(): Promise<BusinessProblem[]> {
  return invoke("list_business_problems");
}

export function addBusinessProblem(code: string, name: string): Promise<string> {
  return invoke("add_business_problem", { code, name });
}

export function deleteBusinessProblem(code: string): Promise<boolean> {
  return invoke("delete_business_problem", { code });
}

/** 从论文/资讯提炼一张 Idea 卡片（模型按固定模板输出 JSON，入库后返回）。 */
export function distillIdea(input: {
  title: string;
  sourceText: string;
  sourceTitle?: string;
  url?: string;
  /** 客观信号：HF 赞数 / GitHub 星数 / 摘要中的仓库链接，供模型判断热度与开源。 */
  extraContext?: string;
  /** 来源分类（资讯频道标签，如 无线电地图），灵感库按此二次分类。 */
  topic?: string;
}): Promise<IdeaCard> {
  return invoke("distill_idea", {
    input: {
      title: input.title,
      sourceText: input.sourceText,
      sourceTitle: input.sourceTitle ?? "",
      url: input.url ?? "",
      extraContext: input.extraContext ?? "",
      topic: input.topic ?? "",
    },
  });
}
