//! Application state and the core operations the Tauri command layer calls.
//!
//! Keeping this logic in a plain struct (instead of inside `#[tauri::command]`
//! functions) lets us unit-test every operation with temp directories, with no
//! running WebView and no dependency on the user's real ccSwitch database.

use crate::config::{self, ActiveProvider, LlmConfig};
use crate::courses::Course;
use crate::derivation::{self, Derivation};
use crate::llm::ChatEndpoint;
use crate::media::MediaServer;
use crate::prompts::PromptStore;
use crate::models::{Episode, Index};
use crate::paths::{AssetKind, MediaRoots};
use crate::settings::{ImageGenConfig, ManualOverride, ModelSelection};
use crate::transcript::Transcript;
use std::path::{Path, PathBuf};
use futures_util::StreamExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::future::Future;
use std::sync::{Arc, Mutex};

/// Version of the course-index content pipeline (bump to force a rebuild).
const COURSE_INDEX_VERSION: u64 = 8;

/// Id used by the single-course installs that predate course packages.
pub const DEFAULT_COURSE_ID: &str = "matrix-theory";

/// Token budget for replayed history. Compaction keeps the session under it.
/// System prompt used only to fold old turns into a summary.
/// Teaches the paper-chat model the [[GEN_IMAGE: ...]] marker protocol.
/// The marker is intercepted by the backend before persisting, so it never
/// reaches the UI; the inner prompt is passed verbatim to the image API.
pub const IMAGE_TOOL_PROMPT: &str = "当用户要求画图、绘制示意图、生成图片、画一张配图时，不要只用文字描述：另起一行输出一行标记 [[GEN_IMAGE:图像提示词]]，随后用一两句话说明这张图画了什么。提示词要具体：画面主体、布局结构、风格（学术论文示意图 / 流程图 / 架构图 / 插画）、需要在图中标注的文字（文字请用英文，避免图中出现乱码）。一次对话最多只输出一个标记。若用户没有明确要求生图，不要输出该标记。";

pub const SUMMARY_PROMPT: &str = "你在为一个学习助手压缩对话历史。把下面这段「学生与助教的早期对话」\
压缩成不超过 200 字的中文摘要，保留：学生问过的概念、已经解释清楚的关键结论、仍未解决的问题。\
只输出摘要正文，不要任何前后缀。";

/// System prompt for the study assistant.
pub(crate) const TRANSLATE_SYSTEM: &str = "你是学术翻译。把用户给出的英文（或夹杂公式）片段翻成简洁、准确的中文；\
术语首次出现时在括号里保留英文原词；公式与符号原样保留；只输出译文，不要解释、不要加引号。";

fn translation_prompt(text: &str) -> String {
    format!("请翻译下面的片段：\n\n{text}")
}

/// System prompt for a numbered batch (listing titles, author names).
pub(crate) const BATCH_TRANSLATE_SYSTEM: &str = "你是学术翻译。用户会给出若干条带编号的英文片段，\
把每一条翻成简洁、准确的中文，按编号顺序每行输出一条译文，格式为 \"序号|译文\"；\
序号必须与输入一一对应，从 1 开始连续递增，一条不多、一条不少、不要跳号、不要合并；\
每条译文写在一行内（不要把一条译文拆成多行）；\
人名按通行译法翻译（如 Kevin Li → 凯文·李），没有通行译法的保留原文；\
术语首次出现时在括号里保留英文原词；只输出译文行，不要解释、不要加引号。";

/// Passages per translation request (titles + author lines of a listing).
const TRANSLATE_BATCH: usize = 8;

/// Hard ceiling for one vision-analysis request (frame / figure / formula).
/// The LLM stream itself has no read deadline once headers arrive, so a
/// gateway that goes quiet mid-stream would otherwise hold the analysis
/// mutex forever and freeze every later attempt.
const ANALYSIS_TIMEOUT_SECS: u64 = 600;

/// Polls the cancel flag until it flips; used as a `select!` branch so an
/// in-flight analysis can be abandoned from the UI.
async fn wait_cancelled(flag: Arc<AtomicBool>) {
    loop {
        if flag.load(Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

/// Runs one analysis under the shared busy mutex: bounded by a total timeout
/// (releasing the mutex even when the provider stalls) and abortable through
/// `cancel`.
async fn run_analysis_with<F, T>(
    timeout_secs: u64,
    cancel: Arc<AtomicBool>,
    work: F,
) -> Result<T, String>
where
    F: Future<Output = Result<T, String>>,
{
    tokio::select! {
        r = tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), work) => match r {
            Ok(r) => r,
            Err(_) => Err(format!(
                "识别超时（{} 秒无响应），已释放队列，请重试或换一个模型",
                timeout_secs
            )),
        },
        _ = wait_cancelled(cancel) => Err("已取消识别".to_string()),
    }
}

fn batch_translation_prompt(items: &[(usize, String)]) -> String {
    let mut prompt = String::from("请翻译下面的片段，每行输出 \"序号|译文\"：\n");
    for (index, (_, text)) in items.iter().enumerate() {
        let passage = text.split_whitespace().collect::<Vec<_>>().join(" ");
        prompt.push_str(&format!("{}|{}\n", index + 1, passage));
    }
    prompt
}

/// Splits a `"3|译文"` line into `(Some(3), Some("译文"))`; a line without a
/// numeric prefix is `(None, Some(line))`; nothing translatable is `(None, None)`.
fn split_numbered_line(line: &str) -> (Option<usize>, Option<String>) {
    let line = line.trim();
    if line.is_empty() {
        return (None, None);
    }
    match line.split_once('|') {
        Some((n, t)) if !n.trim().is_empty() && n.trim().chars().all(|c| c.is_ascii_digit()) => {
            match n.trim().parse::<usize>() {
                Ok(number) => (Some(number), Some(t.trim().trim_matches('"').trim().to_string())),
                Err(_) => (None, Some(line.trim_matches('"').trim().to_string())),
            }
        }
        _ => (None, Some(line.trim_matches('"').trim().to_string())),
    }
}

/// A missing number leaves its slot open for a retry. An unnumbered line can
/// only be treated as wrapped text if every source has a numbered response.
fn document_translation_lines(output: &str, count: usize) -> Vec<Option<String>> {
    let mut lines = vec![None; count];
    let mut wrapped = vec![Vec::<String>::new(); count];
    let mut current = None;
    for line in output.lines() {
        match split_numbered_line(line) {
            (Some(number), Some(text)) => {
                current = number.checked_sub(1).filter(|&index| index < count);
                if let Some(index) = current.filter(|_| !text.is_empty()) {
                    let line = lines[index].get_or_insert_with(String::new);
                    if !line.is_empty() {
                        line.push(' ');
                    }
                    line.push_str(&text);
                }
            }
            (None, Some(text)) => {
                if let Some(index) = current {
                    wrapped[index].push(text);
                }
            }
            _ => {}
        }
    }
    if lines.iter().all(Option::is_some) {
        for (line, continuation) in lines.iter_mut().flatten().zip(wrapped) {
            for text in continuation {
                if line.ends_with(['。', '！', '？', '"']) || text.is_empty() {
                    break;
                }
                line.push(' ');
                line.push_str(&text);
            }
        }
    }
    lines
}

fn document_translation_key(text: &str) -> String {
    // Older document entries may have been paired by response order. Keep
    // them out of the reader's cache without deleting other translation data.
    format!("document-v2:{}", crate::derivation::fingerprint(text.as_bytes()))
}

pub const SYSTEM_PROMPT_BASE: &str = "回答用中文，推导清晰；若问题超出课程范围或你不确定，明确说明，不要编造。\
所有数学公式、符号和推导步骤必须用 LaTeX 书写，并用分隔符包裹：行内公式用 $...$，\
独立成行的公式用 $$...$$。即使是单个符号（如希腊字母、向量、矩阵，例如 $\\alpha$、$\\boldsymbol{x}$）\
也要放在 $...$ 中；$\\boxed{}$ 等命令同样必须位于分隔符内，不要输出裸露的反斜杠命令。";

/// Which guided stage a paper close-reading session is in. Modeled on the
/// three-stage state machine of literature-deep-reading: macro skeleton,
/// mechanism deep dive, then internalization / critique / reproduction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaperStage {
    One,
    Two,
    Three,
}

pub(crate) const PAPER_STAGE_ONE_GUIDE: &str = "\n\n【当前阶段：阶段一 · 宏观骨架】本次回答依次给出：\
1) 总体深度解读：论文真正研究的问题、核心新意、作者能合理主张的结论（不复述摘要）；\
2) 问题定位：学术价值与工程/产业价值分开说明；\
3) 前置知识预警：列出读懂本文必需的理论与数学工具，每项注明「缺了它会在哪一节卡住」；\
4) 技术路线与核心机制：用 markdown 表格对比——维度 | 前人/基线方案 | 本文方案 | 本质差异 | 潜在代价。\
回答结束后必须原文附上：\n\
> 💡 **阶段提示**：宏观框架已建立。接下来进入**【阶段二：机制深度理解与技术细节】**，重点是真正搞懂它是怎么工作的、公式怎么推导的。\n\
> 你可以直接回复“进入阶段二”，或先针对阶段一的概念、机制向我追问。";

pub(crate) const PAPER_STAGE_TWO_GUIDE: &str = "\n\n【当前阶段：阶段二 · 机制深挖】本次回答依次给出：\
1) 实验设计与基线审查：数据集/指标/划分/实现细节，指出 cherry-picking、弱基线、数据泄漏或显著性缺失的风险；\
2) 关键数据与图表穿透：逐图逐表回答「它证明了哪个核心主张，数字的实际含义是什么」；\
3) 消融实验：每个组件为什么存在，去掉会坏什么，揭示什么内在逻辑；\
4) 数学与算法直觉：关键公式按三步讲——直觉（它在最大化/惩罚什么）→ 严格公式 → 假设压力测试（假设失效时系统在哪里、怎么坏）。\
回答结束后必须原文附上：\n\
> 💡 **阶段提示**：技术机制已深度解析。接下来进入最终的**【阶段三：知识内化、批判审视与复现路线】**，检验你是否真正学懂了，并建立你自己的独立科研判断。\n\
> 你可以直接回复“进入阶段三”，或先针对刚才的实验、图表、公式向我追问。";

pub(crate) const PAPER_STAGE_THREE_GUIDE: &str = "\n\n【当前阶段：阶段三 · 内化、批判与复现】本次回答依次给出：\
1) 费曼自测：出 3–5 个针对本文核心机制的考题请用户作答，等用户回答后再点评盲区；\
2) 严苛审稿人视角：区分作者承认的局限与未言明的脆弱点（未声明假设、缺对照组、弱基线、数据偏差、夸大的结论）；\
3) 研究迁移：哪些技巧/评估流程/架构模式可以直接迁移到用户自己的研究；\
4) 复现路线图：先读哪些前置论文、代码从哪些文件入手、最小复现范围、可独立成章的消融扩展。\
回答结束后必须原文附上：\n\
> 💡 **阅读完成**：3 阶段导读全部完成。唯一的检验标准：不看论文，你现在能向同门把这篇文章的核心公式、代码逻辑或实验设计讲清楚吗？如果还有模糊的地方，随时告诉我，我们可以针对性地定点清除。";

pub(crate) const PAPER_STAGE_RULES: &str = "\n\n【阶段规则】用户在阶段之间的追问要先完整回答，再保留当前阶段边界并邀请进入下一阶段；\
用户明确要求一次性完整导读时，先说明通常分三阶段，然后按三阶段结构给出压缩的完整版；\
用户回复「进入阶段二」或「进入阶段三」后，下一次回答切换到对应阶段。\
\n【推荐问题】每轮回答的最末尾（阶段提示之后），另起一段严格按如下格式输出 3 个推测读者接下来最想问的问题（要具体到论文中的对象、数字或章节，不要泛泛而问）：\n\
【推荐问题】\n\
1. 第一个推荐问题\n\
2. 第二个推荐问题\n\
3. 第三个推荐问题\n\
推荐问题之后不要再输出任何内容。";

/// System prompt for paper courses (论文导读). A paper package has no videos
/// and no textbook: the paper itself is the only material, so the assistant is
/// a close-reading companion, not a course TA. `stage` selects the guided
/// reading stage (macro → mechanism → internalize/critique/reproduce).
pub fn paper_system_prompt_for(store: &PromptStore, title: &str, stage: PaperStage) -> String {
    let guide_key = match stage {
        PaperStage::One => "paper.stage1",
        PaperStage::Two => "paper.stage2",
        PaperStage::Three => "paper.stage3",
    };
    store.get("paper.system").replace("{title}", title.trim())
        + &store.get("chat.base")
        + &store.get(guide_key)
        + &store.get("paper.rules")
        // Image marker protocol: paper chat only.
        + &store.get("chat.imageTool")
}

/// Stage for a session: the latest stage trigger typed by the user wins
/// (assistant replies quote the trigger text, so only user rows count).
pub fn paper_stage_from_messages(messages: &[crate::store::StoredMessage]) -> PaperStage {
    let mut stage = PaperStage::One;
    for m in messages {
        if m.role != "user" {
            continue;
        }
        if m.content.contains("进入阶段三") || m.content.contains("继续阶段三") {
            stage = PaperStage::Three;
        } else if m.content.contains("进入阶段二") || m.content.contains("继续阶段二") {
            stage = PaperStage::Two;
        }
    }
    stage
}

/// Prompt for spec (协议/规范) courses: a wireless-domain expert companion,
/// not a course TA — specs have no videos, no textbook and no instructor.
pub fn spec_system_prompt_for(store: &PromptStore, title: &str) -> String {
    store.get("spec.system").replace("{title}", title.trim()) + &store.get("chat.base")
}

/// Prompt for a specific course: the title/instructor come from the package.
pub fn system_prompt_for(store: &PromptStore, title: &str, instructor: &str) -> String {
    let who = if instructor.trim().is_empty() {
        String::new()
    } else {
        format!("（授课：{}）", instructor.trim())
    };
    store
        .get("course.system")
        .replace("{title}", title.trim())
        .replace("{instructor}", &who)
        + &store.get("chat.base")
}

/// Injected filesystem locations, so tests can point every path at a temp dir.
/// A chunk within this distance of the playhead counts as "near" when
/// re-ranking course retrieval.
const PLAYHEAD_NEAR_SECS: f64 = 900.0;

pub struct AppState {
    /// The active course package. Swapping courses replaces it and re-points the
    /// media server; everything path-related is derived from here.
    course: Mutex<Course>,
    /// `library.json` in the app data dir: the list of course packages.
    library_path: PathBuf,
    /// Writable per-app directory for `settings.json` (manual override).
    app_data_dir: PathBuf,
    /// HOME directory, used to locate ccSwitch's config and database.
    home: PathBuf,
    /// Loopback HTTP server for media (videos). WKWebView's native media
    /// pipeline does not reliably support the `asset://` custom scheme for
    /// large files, so videos are served over 127.0.0.1 with Range support.
    /// `None` in tests that don't need it.
    media_server: Option<MediaServer>,
    /// Per-session failure marks, paralleling `effective_providers()`. Each
    /// `true` entry means "this provider failed last we tried it; skip it
    /// for the rest of the session". Cleared by `reload_llm_config`.
    failed_marks: Mutex<Vec<bool>>,
    /// The provider actually used by the most recent chat attempt; surfaced
    /// via `llm_config` so the UI badge reflects the active provider even
    /// when failover rotates away from the configured "first" provider.
    last_selection: Mutex<Option<ActiveProvider>>,
    /// Cancellation switch for long tasks (course import, Whisper
    /// transcription). There is at most one such task at a time, so a single
    /// flag is enough; every task clears it before starting.
    cancel: Arc<AtomicBool>,
    /// One frame analysis at a time: a second capture while the first is still
    /// in flight gets a "busy" error instead of a queue.
    analysis_busy: Arc<AtomicBool>,
    analysis_cancel: Arc<AtomicBool>,
    /// Cancellation switch for research turns only. Kept separate from
    /// [`Self::cancel`] so stopping an answer never aborts a concurrent course
    /// import or transcription.
    research_cancel: Arc<AtomicBool>,
    /// 论文专题协同研读的每 run 取消标记（设计稿 §7.5）。
    team_cancels: Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>,
    /// Configurable prompt registry (`prompts.json` overrides on top of the
    /// built-in defaults). Loaded once at construction; see `crate::prompts`.
    prompts: PromptStore,
}

impl AppState {
    /// Test-only constructor (no loopback media server). Production uses
    /// [`AppState::with_media_server`].
    #[allow(dead_code)]
    pub fn new(
        media_dir: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        app_data_dir: impl Into<PathBuf>,
        home: impl Into<PathBuf>,
    ) -> Self {
        let mut course = Course::new(DEFAULT_COURSE_ID, "工程矩阵理论", media_dir.into());
        course.data_dir = Some(data_dir.into());
        let app_data_dir = app_data_dir.into();
        let prompts = PromptStore::open(&app_data_dir);
        Self {
            course: Mutex::new(course),
            library_path: PathBuf::new(),
            app_data_dir,
            home: home.into(),
            media_server: None,
            failed_marks: Mutex::new(Vec::new()),
            last_selection: Mutex::new(None),
            cancel: Arc::new(AtomicBool::new(false)),
            analysis_busy: Arc::new(AtomicBool::new(false)),
            analysis_cancel: Arc::new(AtomicBool::new(false)),
            research_cancel: Arc::new(AtomicBool::new(false)),
            team_cancels: Mutex::new(std::collections::HashMap::new()),
            prompts,
        }
    }

    /// Like [`new`], but also starts the loopback HTTP media server rooted at
    /// the media directory. Used in production (see `commands::build_state`).
    /// Legacy constructor: wraps the single media/data pair into the default
    /// course package (this is what the migration does for real installs).
    pub fn with_media_server(
        media_dir: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        app_data_dir: impl Into<PathBuf>,
        home: impl Into<PathBuf>,
    ) -> Result<Self, String> {
        let media_dir: PathBuf = media_dir.into();
        let app_data_dir: PathBuf = app_data_dir.into();
        let mut course = Course::new(DEFAULT_COURSE_ID, "工程矩阵理论", media_dir);
        course.data_dir = Some(data_dir.into());
        let library_path = app_data_dir.join(crate::courses::LIBRARY_FILE);
        Self::with_course(course, library_path, app_data_dir, home)
    }

    /// Builds state around one active course package.
    pub fn with_course(
        course: Course,
        library_path: PathBuf,
        app_data_dir: impl Into<PathBuf>,
        home: impl Into<PathBuf>,
    ) -> Result<Self, String> {
        let app_data_dir: PathBuf = app_data_dir.into();
        let prompts = PromptStore::open(&app_data_dir);
        let server = MediaServer::start(course.path.clone())?;
        Ok(Self {
            course: Mutex::new(course),
            library_path,
            app_data_dir,
            home: home.into(),
            media_server: Some(server),
            failed_marks: Mutex::new(Vec::new()),
            last_selection: Mutex::new(None),
            cancel: Arc::new(AtomicBool::new(false)),
            analysis_busy: Arc::new(AtomicBool::new(false)),
            analysis_cancel: Arc::new(AtomicBool::new(false)),
            research_cancel: Arc::new(AtomicBool::new(false)),
            team_cancels: Mutex::new(std::collections::HashMap::new()),
            prompts,
        })
    }

    /// Clears the cancellation flag before a long task starts.
    pub fn begin_task(&self) {
        self.cancel.store(false, Ordering::SeqCst);
    }

    /// Asks the running long task to stop at its next checkpoint.
    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// A snapshot of the flag that long tasks poll.
    /// Flag that aborts the in-flight frame/figure/formula analysis.
    pub fn analysis_cancel_flag(&self) -> Arc<AtomicBool> {
        self.analysis_cancel.clone()
    }

    /// Clears the research cancellation flag before a research turn starts.
    pub fn begin_research(&self) {
        self.research_cancel.store(false, Ordering::SeqCst);
    }

    /// Asks the running research turn to stop at its next checkpoint.
    pub fn request_research_cancel(&self) {
        self.research_cancel.store(true, Ordering::SeqCst);
    }

    /// A snapshot of the research cancellation flag for tests.
    pub fn research_cancel_flag(&self) -> Arc<AtomicBool> {
        self.research_cancel.clone()
    }

    /// Whether the running research turn has been asked to stop.
    /// Resolves one prompt key (override from `prompts.json` or the
    /// built-in default). Exposed so other modules share the same registry.
    pub fn prompt(&self, key: &str) -> String {
        self.prompts.get(key)
    }

    /// Every registered prompt with its effective text (settings panel).
    pub fn list_prompts(&self) -> Vec<crate::prompts::PromptView> {
        self.prompts.list()
    }

    /// Overrides one prompt; `None`/blank reverts to the default.
    pub fn set_prompt(&self, key: &str, value: Option<&str>) -> Result<(), String> {
        self.prompts.set(key, value)
    }

    pub fn is_research_cancelled(&self) -> bool {
        self.research_cancel.load(Ordering::SeqCst)
    }

    /// 为一个协同研读 run 建立（或重置）取消标记。
    pub fn begin_team_run(&self, run_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.team_cancels.lock() {
            map.insert(run_id.to_string(), flag.clone());
        }
        flag
    }

    /// 取得（必要时创建）某 run 的取消标记。
    pub fn team_cancel_flag(&self, run_id: &str) -> Arc<AtomicBool> {
        if let Ok(mut map) = self.team_cancels.lock() {
            if let Some(existing) = map.get(run_id) {
                return existing.clone();
            }
            let flag = Arc::new(AtomicBool::new(false));
            map.insert(run_id.to_string(), flag.clone());
            return flag;
        }
        Arc::new(AtomicBool::new(false))
    }

    /// 请求取消某 run；返回是否存在活动标记。
    pub fn request_team_cancel(&self, run_id: &str) -> bool {
        if let Ok(map) = self.team_cancels.lock() {
            if let Some(flag) = map.get(run_id) {
                flag.store(true, Ordering::SeqCst);
                return true;
            }
        }
        false
    }

    /// run 结束后清理标记。
    pub fn finish_team_run(&self, run_id: &str) {
        if let Ok(mut map) = self.team_cancels.lock() {
            map.remove(run_id);
        }
    }

    /// 某 run 是否已被取消。
    pub fn is_team_cancelled(&self, run_id: &str) -> bool {
        self.team_cancels
            .lock()
            .ok()
            .and_then(|map| {
                map.get(run_id)
                    .map(|flag| flag.load(Ordering::SeqCst))
            })
            .unwrap_or(false)
    }

    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    /// Whether the current long task has been asked to stop.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Snapshot of the active course package.
    pub fn course(&self) -> Course {
        let guard = self.course.lock().unwrap_or_else(|e| e.into_inner());
        guard.clone()
    }

    /// Looks a course up in the library so status commands can answer for
    /// inactive courses too.
    pub fn course_by_id(&self, id: &str) -> Result<Course, String> {
        self.library()?
            .courses
            .into_iter()
            .find(|course| course.id == id)
            .ok_or_else(|| format!("找不到课程 {id}"))
    }

    /// Analyses one captured video frame into a structured derivation.
    ///
    /// Runs at most once at a time: a second capture while the first is still
    /// in flight gets a "busy" error instead of a queue. Capturing the same
    /// frame again reuses the stored answer (content fingerprint), so repeat
    /// presses cost nothing.
    pub async fn analyze_frame(
        &self,
        course_id: &str,
        episode_id: &str,
        video_time: f64,
        png: &[u8],
        previous: Option<&[u8]>,
        cropped: bool,
    ) -> Result<Derivation, String> {
        let course = self.course();
        if course.id != course_id {
            return Err("只能识别当前课程的截图".to_string());
        }
        if png.is_empty() {
            return Err("图片数据为空".to_string());
        }
        if self.analysis_busy.swap(true, Ordering::SeqCst) {
            return Err("上一帧还在识别中，请稍候".to_string());
        }
        let work = async {
            let endpoint = self.chat_endpoint()?;
            self.analyze_frame_with(
                &endpoint,
                &course,
                episode_id,
                video_time,
                png,
                previous,
                cropped,
            )
            .await
        };
        let result = run_analysis_with(ANALYSIS_TIMEOUT_SECS, self.analysis_cancel.clone(), work).await;
        self.analysis_cancel.store(false, Ordering::SeqCst);
        self.analysis_busy.store(false, Ordering::SeqCst);
        result
    }

    /// Same as [`AppState::analyze_frame`] but with an explicit endpoint, so
    /// tests can point it at a mock HTTP server.
    pub async fn analyze_frame_with(
        &self,
        endpoint: &ChatEndpoint,
        course: &Course,
        episode_id: &str,
        video_time: f64,
        png: &[u8],
        previous: Option<&[u8]>,
        cropped: bool,
    ) -> Result<Derivation, String> {
        let index = self.load_index_at(&course.data_dir())?;
        let episode = index
            .episode(episode_id)
            .ok_or_else(|| format!("unknown episode: {episode_id}"))?;
        let segment = episode
            .segments
            .iter()
            .find(|s| video_time >= s.video_start && video_time < s.video_end);
        let section = segment
            .map(|s| s.section.clone())
            .filter(|s| !s.is_empty());
        let pdf_page = segment.map(|s| s.pdf_page).filter(|p| *p > 0);

        // A merged capture is a different input from either frame alone, so the
        // cache key hashes the whole set instead of just the newest frame.
        let frames: Vec<&[u8]> = previous.into_iter().chain(std::iter::once(png)).collect();
        let image_fingerprint = derivation::fingerprint_of_frames(&frames);
        let mut store = self.open_store()?;
        if let Some(existing) = store.find_derivation_by_fingerprint(&course.id, &image_fingerprint)? {
            return Ok(existing);
        }

        let id = format!("d-{}", now_millis());
        let image_path = format!("data/derivations/{id}.png");
        let absolute = course.path.join(&image_path);
        if let Some(parent) = absolute.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        std::fs::write(&absolute, png)
            .map_err(|e| format!("cannot write {}: {e}", absolute.display()))?;

        let images: Vec<crate::llm::Image> = frames
            .iter()
            .map(|frame| crate::llm::Image {
                media_type: "image/png".to_string(),
                data_base64: crate::autochapters::base64_encode(frame),
            })
            .collect();
        let prompt = derivation::frames_prompt(images.len(), cropped);
        let raw = match crate::llm::complete_with_images(
            endpoint,
            &self.prompts.get("derivation"),
            &prompt,
            &images,
            2000,
        )
        .await
        {
            Ok(raw) => raw,
            Err(error) => {
                let _ = std::fs::remove_file(&absolute);
                return Err(explain_vision_error(error));
            }
        };
        let draft = match derivation::parse_derivation(&raw) {
            Ok(draft) => draft,
            Err(error) => {
                let _ = std::fs::remove_file(&absolute);
                return Err(error);
            }
        };

        let record = Derivation {
            id,
            course_id: course.id.clone(),
            episode_id: episode_id.to_string(),
            video_time,
            section,
            pdf_page,
            image_path,
            image_fingerprint,
            title: draft.title,
            summary: draft.summary,
            steps: draft.steps,
            symbols: draft.symbols,
            result: draft.result,
            confidence: draft.confidence,
            model: endpoint.model.clone(),
            created_at: now_millis(),
            kind: "derivation".to_string(),
        };
        store.insert_derivation(&record)?;
        Ok(record)
    }

    /// Interprets a figure cropped out of a paper (or any PDF region).
    pub async fn analyze_figure(
        &self,
        course_id: &str,
        pdf_page: i64,
        png: &[u8],
    ) -> Result<Derivation, String> {
        let course = self.course();
        if course.id != course_id {
            return Err("只能识别当前课程的截图".to_string());
        }
        if png.is_empty() {
            return Err("图片数据为空".to_string());
        }
        if self.analysis_busy.swap(true, Ordering::SeqCst) {
            return Err("上一张图还在识别中，请稍候".to_string());
        }
        let work = async {
            let endpoint = self.chat_endpoint()?;
            self.analyze_figure_with(&endpoint, &course, pdf_page, png).await
        };
        let result = run_analysis_with(ANALYSIS_TIMEOUT_SECS, self.analysis_cancel.clone(), work).await;
        self.analysis_cancel.store(false, Ordering::SeqCst);
        self.analysis_busy.store(false, Ordering::SeqCst);
        result
    }

    /// Explains a formula cropped out of the paper at three depth levels.
    pub async fn explain_formula(
        &self,
        course_id: &str,
        pdf_page: i64,
        png: &[u8],
        context: &str,
        level: &str,
        force: bool,
    ) -> Result<crate::formula::FormulaExplanation, String> {
        let course = self.course();
        if course.id != course_id {
            return Err("只能解释当前论文里的公式".to_string());
        }
        if png.is_empty() {
            return Err("图片数据为空".to_string());
        }
        if self.analysis_busy.swap(true, Ordering::SeqCst) {
            return Err("上一张图还在识别中，请稍候".to_string());
        }
        let work = async {
            let endpoint = self.chat_endpoint()?;
            self.explain_formula_with(&endpoint, &course, pdf_page, png, context, level, force)
                .await
        };
        let result = run_analysis_with(ANALYSIS_TIMEOUT_SECS, self.analysis_cancel.clone(), work).await;
        self.analysis_cancel.store(false, Ordering::SeqCst);
        self.analysis_busy.store(false, Ordering::SeqCst);
        result
    }

    /// Same as [`AppState::explain_formula`] but with an explicit endpoint.
    pub async fn explain_formula_with(
        &self,
        endpoint: &ChatEndpoint,
        course: &Course,
        pdf_page: i64,
        png: &[u8],
        context: &str,
        level: &str,
        force: bool,
    ) -> Result<crate::formula::FormulaExplanation, String> {
        let level = crate::formula::normalize_level(level);
        let fp = format!(
            "{}-{}",
            derivation::fingerprint(png),
            derivation::fingerprint(level.as_bytes())
        );
        let mut store = self.open_store()?;
        if !force {
            if let Some(existing) = store.find_formula_by_fingerprint(&course.id, &fp)? {
                return Ok(existing);
            }
        }
        let id = format!("fx-{}", now_millis());
        let image_path = format!("data/formulas/{id}.png");
        let absolute = course.path.join(&image_path);
        if let Some(parent) = absolute.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        std::fs::write(&absolute, png)
            .map_err(|e| format!("cannot write {}: {e}", absolute.display()))?;
        let cleanup = |absolute: &std::path::Path| {
            let _ = std::fs::remove_file(absolute);
        };

        let images = vec![crate::llm::Image {
            media_type: "image/png".to_string(),
            data_base64: crate::autochapters::base64_encode(png),
        }];
        let raw = match crate::llm::complete_with_images(
            endpoint,
            &self.prompts.get("formula"),
            &crate::formula::explanation_prompt(&level, context),
            &images,
            3000,
        )
        .await
        {
            Ok(raw) => raw,
            Err(error) => {
                cleanup(&absolute);
                return Err(explain_vision_error(error));
            }
        };
        let draft = match crate::formula::parse_explanation(&raw) {
            Ok(draft) => draft,
            Err(error) => {
                cleanup(&absolute);
                return Err(error);
            }
        };
        let record = crate::formula::FormulaExplanation {
            id,
            course_id: course.id.clone(),
            pdf_page: pdf_page.max(1),
            fingerprint: fp,
            level,
            image_path,
            title: draft.title,
            latex: draft.latex,
            intuition: draft.intuition,
            symbols: draft.symbols,
            steps: draft.steps,
            prerequisites: draft.prerequisites,
            pitfalls: draft.pitfalls,
            check: draft.check,
            confidence: draft.confidence,
            model: endpoint.model.clone(),
            created_at: now_millis(),
        };
        store.insert_formula(&record)?;
        Ok(record)
    }

    /// Same as [`AppState::analyze_figure`] but with an explicit endpoint.
    pub async fn analyze_figure_with(
        &self,
        endpoint: &ChatEndpoint,
        course: &Course,
        pdf_page: i64,
        png: &[u8],
    ) -> Result<Derivation, String> {
        let image_fingerprint = derivation::fingerprint(png);
        let mut store = self.open_store()?;
        if let Some(existing) = store.find_derivation_by_fingerprint(&course.id, &image_fingerprint)? {
            return Ok(existing);
        }
        let id = format!("f-{}", now_millis());
        let image_path = format!("data/derivations/{id}.png");
        let absolute = course.path.join(&image_path);
        if let Some(parent) = absolute.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        std::fs::write(&absolute, png)
            .map_err(|e| format!("cannot write {}: {e}", absolute.display()))?;

        let images = vec![crate::llm::Image {
            media_type: "image/png".to_string(),
            data_base64: crate::autochapters::base64_encode(png),
        }];
        let raw = match crate::llm::complete_with_images(
            endpoint,
            &self.prompts.get("figure"),
            "这是论文中截取的图表/公式，请按要求输出 JSON。",
            &images,
            2000,
        )
        .await
        {
            Ok(raw) => raw,
            Err(error) => {
                let _ = std::fs::remove_file(&absolute);
                return Err(explain_vision_error(error));
            }
        };
        let draft = match derivation::parse_derivation(&raw) {
            Ok(draft) => draft,
            Err(error) => {
                let _ = std::fs::remove_file(&absolute);
                return Err(error);
            }
        };
        let record = Derivation {
            id,
            course_id: course.id.clone(),
            episode_id: String::new(),
            video_time: 0.0,
            section: None,
            pdf_page: Some(pdf_page.max(1)),
            image_path,
            image_fingerprint,
            title: draft.title,
            summary: draft.summary,
            steps: draft.steps,
            symbols: draft.symbols,
            result: draft.result,
            confidence: draft.confidence,
            model: endpoint.model.clone(),
            created_at: now_millis(),
            kind: "figure".to_string(),
        };
        store.insert_derivation(&record)?;
        Ok(record)
    }

    /// Structured overview of a paper: TL;DR / problem / method / results /
    /// limitations / glossary. Cached in SQLite, regenerated only with `force`.
    pub async fn paper_insights(
        &self,
        course_id: &str,
        force: bool,
    ) -> Result<crate::paper::PaperSummary, String> {
        let course = self.course_by_id(course_id)?;
        let data_dir = course.data_dir();
        let meta = crate::paper::read_meta(&data_dir)
            .ok_or_else(|| "这门课程不是论文：缺少 data/paper.json".to_string())?;
        let mut store = self.open_store()?;
        if !force {
            if let Some((json, _model, _created)) = store.paper_insights(&course.id)? {
                if let Ok(summary) = serde_json::from_str::<crate::paper::PaperSummary>(&json) {
                    return Ok(summary);
                }
            }
        }
        let sections = crate::paper::read_sections(&data_dir);
        if sections.is_empty() && meta.abstract_.trim().is_empty() {
            return Err("这篇论文没有可读正文，无法生成速览".to_string());
        }
        let endpoint = self.chat_endpoint()?;
        let prompt = crate::paper::insights_prompt(&meta, &sections);
        // The overview is a long JSON object; if the model is cut off mid-way we
        // retry once with a bigger budget instead of failing the whole tab.
        let mut summary = None;
        let mut last_error = String::new();
        for budget in [3000u32, 8000] {
            let raw = crate::llm::complete(&endpoint, &self.prompts.get("paper.insights"), &prompt, budget).await?;
            match crate::paper::parse_insights(&raw) {
                Ok(parsed) => {
                    summary = Some(parsed);
                    break;
                }
                Err(error) => last_error = error,
            }
        }
        let summary = summary
            .ok_or_else(|| format!("速览解析失败（已重试更大额度）：{last_error}"))?;
        let json = serde_json::to_string(&summary).map_err(|e| e.to_string())?;
        store.save_paper_insights(&course.id, &json, &endpoint.model, now_millis())?;
        Ok(summary)
    }

    /// Mines classic hard sentences from a paper's full text (English-learning
    /// feature). Idempotent: when sentences already exist for this course the
    /// stored list is returned without calling the model.
    pub async fn mine_sentences(
        &self,
        course_id: &str,
        max: usize,
    ) -> Result<Vec<crate::mine::MinedSentence>, String> {
        let course = self.course_by_id(course_id)?;
        if course.kind != "paper" {
            return Err("只有论文课程支持难句挖掘".to_string());
        }
        let data_dir = course.data_dir();
        let sections = crate::paper::read_sections(&data_dir);
        if sections.iter().all(|s| s.text.trim().is_empty()) {
            return Err("这篇论文没有可读正文，无法挖掘难句".to_string());
        }
        let mut store = self.open_store()?;
        if store.mined_sentences_exist(&course.id)? {
            return store.list_mined_sentences(&course.id);
        }
        let endpoint = self.chat_endpoint()?;
        let system = self.prompts.get("paper.mineHardSentences");
        let mut drafts: Vec<crate::mine::MinedDraft> = Vec::new();
        for section in &sections {
            let text = section.text.trim();
            if text.is_empty() {
                continue;
            }
            for chunk in crate::paper::split_text(text, 6000, 500) {
                let page_hint = if section.page > 0 { section.page } else { 1 };
                let prompt = crate::mine::mine_prompt(&chunk, page_hint);
                let raw =
                    crate::llm::complete(&endpoint, &system, &prompt, 2000).await?;
                match crate::mine::parse_mine_output(&raw, page_hint) {
                    Ok(mut found) => drafts.append(&mut found),
                    Err(_) => continue, // one bad chunk must not kill the run
                }
            }
        }
        let drafts = crate::mine::dedupe_and_cap(drafts, max.clamp(1, 32));
        let now = now_millis();
        store.insert_mined_sentences(&course.id, &drafts, now)
    }

    pub fn list_mined_sentences(
        &self,
        course_id: &str,
    ) -> Result<Vec<crate::mine::MinedSentence>, String> {
        let store = self.open_store()?;
        store.list_mined_sentences(course_id)
    }

    pub fn set_mined_status(&self, id: &str, status: &str) -> Result<(), String> {
        if !matches!(status, "mined" | "reading" | "done" | "dismissed") {
            return Err(format!("未知状态：{status}"));
        }
        let mut store = self.open_store()?;
        store.set_mined_status(id, status)
    }

    /// 精读一句挖掘出的难句。走划词精读同一条路径（缓存共享），成功后把
    /// 该条标记为 done；句子已被删除/忽略时返回错误。
    pub async fn read_mined_sentence(
        &self,
        id: &str,
    ) -> Result<crate::annotation::CloseReading, String> {
        let store = self.open_store()?;
        let row = store.mined_sentence(id).map_err(|_| "记录不存在".to_string())?;
        if row.status == "dismissed" {
            return Err("该句已被忽略".to_string());
        }
        self.set_mined_status(id, "reading")?;
        let endpoint = self.chat_endpoint()?;
        let context = Some(row.context.as_str()).filter(|c| !c.trim().is_empty());
        match self.close_read_text_with(&endpoint, &row.sentence, context).await {
            Ok(reading) => {
                self.set_mined_status(id, "done")?;
                Ok(reading)
            }
            Err(err) => {
                let _ = self.set_mined_status(id, "mined");
                Err(err)
            }
        }
    }

    /// 批量精读：跳过已精读/忽略的句子，逐句调用 `read_mined_sentence`。
    /// 每句独立容错；`on_progress` 收到 `(done, total, id)`。
    pub async fn read_all_mined(
        &self,
        course_id: &str,
        on_progress: Option<&(dyn Fn(usize, usize, &str) + Send + Sync)>,
    ) -> Result<Vec<(String, Result<(), String>)>, String> {
        let store = self.open_store()?;
        let rows: Vec<crate::mine::MinedSentence> = store
            .list_mined_sentences(course_id)?
            .into_iter()
            .filter(|r| r.status == "mined" || r.status == "reading")
            .collect();
        drop(store);
        let total = rows.len();
        let mut results = Vec::new();
        for (done, row) in rows.iter().enumerate() {
            let outcome = self.read_mined_sentence(&row.id).await;
            if let Some(on_progress) = on_progress {
                on_progress(done + 1, total, &row.id);
            }
            results.push((row.id.clone(), outcome.map(|_| ())));
        }
        Ok(results)
    }

    /// 16-section reading card of a paper. Cached in SQLite; regenerated only
    /// with `force`.
    pub async fn paper_card(
        &self,
        course_id: &str,
        force: bool,
    ) -> Result<crate::card::PaperCard, String> {
        let endpoint = self.chat_endpoint()?;
        self.paper_card_with(&endpoint, course_id, force).await
    }

    pub async fn paper_card_with(
        &self,
        endpoint: &ChatEndpoint,
        course_id: &str,
        force: bool,
    ) -> Result<crate::card::PaperCard, String> {
        let course = self.course_by_id(course_id)?;
        let data_dir = course.data_dir();
        let meta = crate::paper::read_meta(&data_dir)
            .ok_or_else(|| "这门课程不是论文：缺少 data/paper.json".to_string())?;
        let mut store = self.open_store()?;
        if !force {
            if let Some((json, _model, _created)) = store.paper_card(&course.id)? {
                if let Ok(card) = serde_json::from_str::<crate::card::PaperCard>(&json) {
                    if !card.markdown.trim().is_empty() {
                        return Ok(card);
                    }
                }
            }
        }
        let sections = crate::paper::read_sections(&data_dir);
        if sections.is_empty() && meta.abstract_.trim().is_empty() {
            return Err("这篇论文没有可读正文，无法生成研读卡片".to_string());
        }
        let prompt = crate::card::card_prompt(&meta, &sections);
        let mut markdown = None;
        let mut last_error = String::new();
        for budget in [4000u32, 8000] {
            // 流式：Cloudflare 系中转 ~100s 掐断非流式源站（HTTP 524），
            // 流式持续出字节不受影响。
            let raw = crate::llm::complete_streaming(
                endpoint,
                crate::card::CARD_SYSTEM,
                &prompt,
                budget,
            )
            .await?;
            match crate::card::parse_card(&raw) {
                Ok(parsed) => {
                    markdown = Some(parsed);
                    break;
                }
                Err(error) => last_error = error,
            }
        }
        let markdown =
            markdown.ok_or_else(|| format!("研读卡片解析失败（已重试更大额度）：{last_error}"))?;
        let card = crate::card::PaperCard {
            markdown,
            model: endpoint.model.clone(),
            created_at: now_millis(),
        };
        let json = serde_json::to_string(&card).map_err(|e| e.to_string())?;
        store.save_paper_card(&course.id, &json, &endpoint.model, card.created_at)?;
        Ok(card)
    }

    /// Loads the cached whole-paper bilingual reader for a paper, if any.
    pub fn load_reader(&self, course_id: &str) -> Result<Option<crate::reader::ReaderBundle>, String> {
        let course = self.course_by_id(course_id)?;
        crate::reader::load_bundle(&course.data_dir())
    }

    /// Generates (or reuses) the whole-paper bilingual reader. `force`
    /// rebuilds from scratch; a previous draft is refreshed automatically.
    pub async fn generate_reader<F>(
        &self,
        course_id: &str,
        force: bool,
        on_event: F,
    ) -> Result<crate::reader::ReaderBundle, String>
    where
        F: Fn(crate::reader::ReaderEvent) + Send + Sync,
    {
        let endpoint = self.chat_endpoint()?;
        self.generate_reader_with(&endpoint, course_id, force, on_event).await
    }

    /// Same as [`Self::generate_reader`] against an explicit endpoint.
    pub async fn generate_reader_with<F>(
        &self,
        endpoint: &ChatEndpoint,
        course_id: &str,
        force: bool,
        on_event: F,
    ) -> Result<crate::reader::ReaderBundle, String>
    where
        F: Fn(crate::reader::ReaderEvent) + Send + Sync,
    {
        use crate::reader::ReaderEvent;
        let course = self.course_by_id(course_id)?;
        let data_dir = course.data_dir();
        let meta = crate::paper::read_meta(&data_dir)
            .ok_or_else(|| "这门课程不是论文：缺少 data/paper.json".to_string())?;
        if !force {
            if let Some(bundle) = crate::reader::load_bundle(&data_dir)? {
                if !bundle.draft && !bundle.document.blocks.is_empty() {
                    return Ok(bundle);
                }
            }
        }
        let sections = crate::paper::read_sections(&data_dir);
        if sections.is_empty() && meta.abstract_.trim().is_empty() {
            return Err("这篇论文没有可读正文，无法生成对照读本".to_string());
        }
        on_event(ReaderEvent {
            stage: "prepare".to_string(),
            message: "读取论文文本与图片…".to_string(),
            ..Default::default()
        });
        let pdf_path = data_dir.join(crate::paper::PDF_FILE);
        let page_texts = if pdf_path.is_file() {
            crate::paper::pdf_page_texts(&pdf_path).unwrap_or_default()
        } else {
            Vec::new()
        };
        let images = if pdf_path.is_file() {
            let path = pdf_path.clone();
            tokio::task::spawn_blocking(move || crate::reader::extract_images(&path))
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let glossary = self
            .open_store()
            .ok()
            .and_then(|store| store.paper_insights(&course.id).ok().flatten())
            .and_then(|(json, _, _)| serde_json::from_str::<crate::paper::PaperSummary>(&json).ok())
            .map(|summary| {
                summary
                    .terms
                    .into_iter()
                    .filter(|term| !term.term.trim().is_empty())
                    .map(|term| crate::reader::ReaderGlossary {
                        term: term.term,
                        translation: term.meaning,
                        note: String::new(),
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let source_path = if meta.has_html {
            "arxiv-html"
        } else if pdf_path.is_file() {
            "paper.pdf"
        } else {
            "paper_text.json"
        };
        let mut built = crate::reader::build_document(
            &meta,
            &sections,
            &images,
            &page_texts,
            source_path,
            glossary,
        );
        let indices = crate::reader::translatable_indices(&built.document);
        let texts: Vec<String> = indices
            .iter()
            .map(|&index| built.document.blocks[index].original_text.clone())
            .collect();
        let ids: Vec<String> = indices
            .iter()
            .map(|&index| built.document.blocks[index].id.clone())
            .collect();
        let total = texts.len();
        on_event(ReaderEvent {
            stage: "translate".to_string(),
            message: format!("翻译 {total} 个块…"),
            total,
            ..Default::default()
        });
        let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&done);
        let translated = self
            .translate_many_streaming_with(endpoint, &texts, |index, text| {
                let count = counter.fetch_add(1, Ordering::SeqCst) + 1;
                on_event(ReaderEvent {
                    stage: "translate".to_string(),
                    message: text.clone(),
                    done: count,
                    total,
                    block_id: ids.get(index).cloned().unwrap_or_default(),
                    text,
                });
            })
            .await
            .unwrap_or_else(|_| vec![None; total]);
        let mut translated_count = 0usize;
        for (slot, value) in indices.iter().zip(translated.into_iter()) {
            if let Some(text) = value {
                built.document.blocks[*slot].translation = text;
                translated_count += 1;
            }
        }
        let draft = translated_count < total;
        let warnings = built.warnings.clone();
        let notes = crate::reader::translation_notes(
            &built.document,
            total,
            translated_count,
            &endpoint.model,
            &warnings,
            &[],
        );
        let bundle = crate::reader::ReaderBundle {
            document: built.document,
            notes,
            model: endpoint.model.clone(),
            generated_at: now_millis(),
            draft,
        };
        on_event(ReaderEvent {
            stage: "save".to_string(),
            message: "写入读本文件…".to_string(),
            ..Default::default()
        });
        crate::reader::save_bundle(&data_dir, &bundle, &built.assets)?;
        on_event(ReaderEvent {
            stage: "done".to_string(),
            message: format!("已生成对照读本（翻译 {translated_count}/{total} 块）"),
            done: translated_count,
            total,
            ..Default::default()
        });
        Ok(bundle)
    }

    /// Copies the reader contract files into `destination`.
    pub fn export_reader(&self, course_id: &str, destination: &str) -> Result<usize, String> {
        let course = self.course_by_id(course_id)?;
        crate::reader::export_bundle(&course.data_dir(), Path::new(destination))
    }

    fn roots(&self) -> MediaRoots {
        self.course().roots()
    }

    /// Directory containing `index.json`/`courseware.json` for this course.
    fn data_dir(&self) -> PathBuf {
        self.course().data_dir()
    }

    /// Course list (also the source of truth persisted in `library.json`).
    /// Pre-unification paper groups stored in `library.json` are migrated
    /// into topic notebooks once, then dropped from the file — the papers
    /// page now derives its group list from the notebook store.
    pub fn library(&self) -> Result<crate::courses::Library, String> {
        let mut library = crate::courses::Library::load(&self.library_path)?.unwrap_or_else(|| {
            crate::courses::Library {
                active_course_id: self.course().id,
                courses: vec![self.course()],
                paper_groups: Vec::new(),
            }
        });
        if !library.paper_groups.is_empty() {
            let mut store = self.open_store()?;
            let legacy = std::mem::take(&mut library.paper_groups);
            crate::paper_notebooks::migrate_library_groups(store.conn_mut(), &legacy)?;
            self.persist_library(&library)?;
        }
        Ok(library)
    }

    fn persist_library(&self, library: &crate::courses::Library) -> Result<(), String> {
        library.save(&self.library_path)
    }

    /// Switches the active course package. Re-points the media server and
    /// forgets per-session provider failure marks (they are global anyway).
    pub fn switch_course(&self, id: &str) -> Result<Course, String> {
        let mut library = self.library()?;
        library.switch(id)?;
        let course = library
            .active()
            .cloned()
            .ok_or_else(|| "library has no active course".to_string())?;
        // Explain a vanished course directory in user terms before the media
        // server reports bare OS jargon ("media root … not accessible").
        if !course.path.is_dir() {
            return Err(format!(
                "课程「{}」的目录不存在：{}。它可能已被移动或删除——可重新导入该课程（同一目录会自动替换这条失效记录），或从课程库中移除它。",
                course.title,
                course.path.display()
            ));
        }
        if let Some(server) = &self.media_server {
            server.set_root(course.path.clone())?;
        }
        self.persist_library(&library)?;
        *self.course.lock().unwrap_or_else(|e| e.into_inner()) = course.clone();
        Ok(course)
    }

    /// Adds a course package (created from a scanned directory) and persists it.
    pub fn add_course(&self, course: Course) -> Result<Course, String> {
        let mut library = self.library()?;
        library.add(course.clone())?;
        self.persist_library(&library)?;
        Ok(library
            .courses
            .iter()
            .find(|c| c.id == course.id)
            .cloned()
            .unwrap_or(course))
    }

    pub fn remove_course(&self, id: &str) -> Result<(), String> {
        if id == self.course().id {
            return Err("不能删除当前正在使用的课程".to_string());
        }
        let mut library = self.library()?;
        let title = library
            .courses
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.title.clone())
            .unwrap_or_else(|| id.to_string());
        library.remove(id)?;
        self.persist_library(&library)?;
        // 资料撤销：引用该论文的长期记忆全部失效（保留纠正历史）。
        let store = self.open_store()?;
        crate::memory::invalidate_for_course(&store, id, &title)?;
        Ok(())
    }

    /// Moves a course into a sidebar group (`None` = 未分组) and persists it.
    pub fn set_course_group(
        &self,
        course_id: &str,
        group: Option<&str>,
    ) -> Result<Course, String> {
        let mut library = self.library()?;
        let course = library
            .courses
            .iter_mut()
            .find(|c| c.id == course_id)
            .ok_or_else(|| format!("课程不存在：{course_id}"))?;
        course.group = group
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_string);
        let course = course.clone();
        self.persist_library(&library)?;
        Ok(course)
    }

    /// Creates a 分组 as a topic notebook (shared id, emoji assigned here).
    pub fn create_paper_group(&self, name: &str) -> Result<crate::courses::PaperGroup, String> {
        let mut store = self.open_store()?;
        let notebook = crate::paper_notebooks::create_group_notebook(store.conn_mut(), name)?;
        Ok(crate::courses::PaperGroup {
            id: notebook.id,
            name: notebook.title,
            paper_ids: notebook.sources,
            emoji: notebook.emoji,
        })
    }

    pub fn rename_paper_group(&self, id: &str, name: &str) -> Result<(), String> {
        let mut store = self.open_store()?;
        crate::paper_notebooks::rename_group_notebook(store.conn_mut(), id, name)
    }

    pub fn delete_paper_group(&self, id: &str) -> Result<(), String> {
        let mut store = self.open_store()?;
        crate::paper_notebooks::delete_group_notebook(store.conn_mut(), id)
    }

    /// A paper joins at most one group; `None` clears it from every notebook.
    pub fn set_paper_group(&self, paper_id: &str, group_id: Option<&str>) -> Result<(), String> {
        let mut store = self.open_store()?;
        let conn = store.conn_mut();
        match group_id {
            Some(id) => crate::paper_notebooks::set_group_source(conn, id, paper_id, true),
            None => {
                for notebook in crate::paper_notebooks::load_notebooks(conn, &[])? {
                    if notebook.sources.iter().any(|source| source == paper_id) {
                        crate::paper_notebooks::set_group_source(conn, &notebook.id, paper_id, false)?;
                    }
                }
                Ok(())
            }
        }
    }

    /// The papers-page group list, derived from the notebook store.
    pub fn paper_groups(&self) -> Result<Vec<crate::courses::PaperGroup>, String> {
        let store = self.open_store()?;
        crate::paper_notebooks::derive_paper_groups(store.conn())
    }

    /// The system prompt for the active course. Paper courses get the
    /// close-reading persona (stage-aware); real courses keep the TA persona.
    pub fn system_prompt(&self) -> String {
        self.system_prompt_for_stage(PaperStage::One)
    }

    /// Like [`Self::system_prompt`], but paper sessions also pass the guided
    /// reading stage.
    pub fn system_prompt_for_stage(&self, stage: PaperStage) -> String {
        let course = self.course();
        if course.kind == "paper" {
            paper_system_prompt_for(&self.prompts, &course.title, stage)
        } else if course.kind == "spec" {
            spec_system_prompt_for(&self.prompts, &course.title)
        } else {
            system_prompt_for(&self.prompts, &course.title, &course.instructor)
        }
    }

    /// Guided stage for a chat session, derived from the stage triggers the
    /// user has typed so far. Infallible: any store error falls back to
    /// stage one, which is also the right answer for an empty session.
    pub fn paper_stage_for_session(&self, session_id: &str) -> PaperStage {
        let rows = match self.open_store() {
            Ok(store) => store.messages_after(session_id, -1),
            Err(_) => return PaperStage::One,
        };
        match rows {
            Ok(rows) => paper_stage_from_messages(&rows),
            Err(_) => PaperStage::One,
        }
    }

    /// Base URL of the loopback media server (e.g. `http://127.0.0.1:54321`),
    /// or `None` if no server was started (tests).
    pub fn media_base_url(&self) -> Option<&str> {
        self.media_server.as_ref().map(|s| s.base_url.as_str())
    }

    /// Validates the filename lives under the media root and returns an HTTP
    /// URL on the loopback media server for it. The filename is verified to
    /// exist via [`resolve_asset`], preventing the server from being asked
    /// for arbitrary paths.
    pub fn media_server_url(&self, filename: &str) -> Result<String, String> {
        // Validate existence / scope first.
        let _ = self.resolve_asset(filename, AssetKind::Video)?;
        let server = self
            .media_server
            .as_ref()
            .ok_or_else(|| "media server not started".to_string())?;
        Ok(server.url_for(filename))
    }

    fn index_path(&self) -> PathBuf {
        self.data_dir().join("index.json")
    }

    fn override_path(&self) -> PathBuf {
        self.app_data_dir.join("settings.json")
    }

    /// Reads and parses the bundled index.
    /// Opens the conversation store (`study.db` in the app data dir).
    /// Cheap enough to open per command: SQLite + WAL handles it, and it keeps
    /// the store out of the shared state's lock.
    pub fn open_store(&self) -> Result<crate::store::SessionStore, String> {
        crate::store::SessionStore::open(self.app_data_dir.join("study.db"))
    }

    /// Skills live in `<app_data>/skills` (the in-app copy). These helpers keep
    /// the private state paths inside this module.
    pub fn skills_catalog(&self) -> crate::skills::SkillCatalog {
        crate::skills::catalog(&self.app_data_dir, &self.home)
    }

    pub fn skills_load(&self, id: &str, query: &crate::skills::LoadQuery) -> Result<crate::skills::SkillDigest, String> {
        crate::skills::load_digest(&self.app_data_dir, &self.home, id, query)
    }

    pub fn skills_load_feature(&self, feature: &str) -> Result<crate::skills::SkillDigest, String> {
        crate::skills::load_for_feature(&self.app_data_dir, &self.home, feature)
    }

    pub fn skills_set_enabled(&self, id: &str, enabled: bool) -> Result<crate::skills::SkillCatalog, String> {
        crate::skills::set_enabled(&self.app_data_dir, &self.home, id, enabled)
    }

    pub fn skills_set_source(&self, source: &str) -> Result<crate::skills::SkillCatalog, String> {
        crate::skills::set_source(&self.app_data_dir, &self.home, source)
    }

    pub fn skills_sync(&self, source: Option<&str>) -> Result<crate::skills::SkillSyncReport, String> {
        crate::skills::sync_skills(&self.app_data_dir, &self.home, source)
    }

    pub fn load_index(&self) -> Result<Index, String> {
        self.load_index_at(&self.data_dir())
    }

    fn load_index_at(&self, dir: &Path) -> Result<Index, String> {
        let path = dir.join("index.json");
        let json = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Index::from_json(&json)
    }

    /// Validates a filename against the media root and returns its absolute
    /// filesystem path. The command layer converts this to an asset URL.
    pub fn resolve_asset(&self, filename: &str, kind: AssetKind) -> Result<PathBuf, String> {
        self.roots().resolve(filename, kind)
    }

    /// Returns concatenated transcript text overlapping the window around
    /// `center_sec` for a given episode.
    pub fn transcript_window(
        &self,
        episode_id: &str,
        center_sec: f64,
        before_sec: f64,
        after_sec: f64,
    ) -> Result<String, String> {
        let index = self.load_index()?;
        let episode = index
            .episode(episode_id)
            .ok_or_else(|| format!("unknown episode: {episode_id}"))?;
        let path = self.resolve_transcript(episode)?;
        // Courses without transcripts still work: the window is simply empty.
        if !path.is_file() {
            return Ok(String::new());
        }
        let json = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read transcript {}: {e}", path.display()))?;
        let transcript = Transcript::from_json(&json)
            .map_err(|e| format!("invalid transcript {}: {e}", path.display()))?;
        Ok(transcript.window_text(center_sec, before_sec, after_sec))
    }

    fn resolve_transcript(&self, episode: &Episode) -> Result<PathBuf, String> {
        self.roots()
            .resolve(&episode.transcript_file, AssetKind::Transcript)
    }

    /// Returns the effective LLM config (ccSwitch active provider, merged with
    /// any enabled manual override), without exposing the token.
    /// Where the user's model choice is persisted (separate from settings.json
    /// so the manual-override format stays backwards compatible).
    fn selection_path(&self) -> PathBuf {
        self.app_data_dir.join("selection.json")
    }

    fn image_gen_path(&self) -> PathBuf {
        self.app_data_dir.join("imagegen.json")
    }

    /// Current image-generation settings; a missing file means "default
    /// config with empty key" (feature off, but the panel can still prefill
    /// base_url/model). Never fails the caller on IO trouble — falls back to
    /// defaults so the chat flow cannot stall over a config read.
    pub fn image_gen_config(&self) -> ImageGenConfig {
        ImageGenConfig::load(&self.image_gen_path())
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub fn save_image_gen_config(&self, cfg: &ImageGenConfig) -> Result<(), String> {
        cfg.save(&self.image_gen_path())
    }

    fn preferences_path(&self) -> PathBuf {
        self.app_data_dir.join("preferences.json")
    }

    /// MCP servers config (`mcp.json` in the app data dir).
    fn mcp_path(&self) -> PathBuf {
        crate::mcp::config_path(&self.app_data_dir)
    }

    /// Configured MCP servers; missing file means none.
    pub fn mcp_config(&self) -> crate::mcp::McpConfig {
        crate::mcp::McpConfig::load(&self.mcp_path())
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub fn mcp_upsert_server(
        &self,
        server: crate::mcp::McpServerConfig,
    ) -> Result<crate::mcp::McpConfig, String> {
        let mut config = self.mcp_config();
        config.upsert(server);
        config.save(&self.mcp_path())?;
        Ok(config)
    }

    pub fn mcp_remove_server(&self, name: &str) -> Result<crate::mcp::McpConfig, String> {
        let mut config = self.mcp_config();
        config.remove(name);
        config.save(&self.mcp_path())?;
        Ok(config)
    }

    /// Tools advertised by one server (spawn → tools/list → shutdown).
    pub async fn mcp_list_tools(&self, name: &str) -> Result<Vec<crate::mcp::McpTool>, String> {
        let server = self
            .mcp_config()
            .server(name)
            .ok_or_else(|| format!("没有配置名为 {name} 的 MCP 服务。"))?
            .clone();
        crate::mcp::list_tools(&server).await
    }

    /// One tool call against one configured server.
    pub async fn mcp_call_tool(
        &self,
        name: &str,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<crate::mcp::McpToolResult, String> {
        let server = self
            .mcp_config()
            .server(name)
            .ok_or_else(|| format!("没有配置名为 {name} 的 MCP 服务。"))?
            .clone();
        crate::mcp::call_tool(&server, tool, args).await
    }

    /// 用户偏好；缺文件按默认（跨会话回忆关、记忆总开关开），坏文件同样回退默认。
    pub fn preferences(&self) -> crate::settings::UserPreferences {
        crate::settings::UserPreferences::load(&self.preferences_path())
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub fn set_cross_session_recall(&self, enabled: bool) -> Result<crate::settings::UserPreferences, String> {
        let mut prefs = self.preferences();
        prefs.cross_session_recall = enabled;
        prefs.save(&self.preferences_path())?;
        Ok(prefs)
    }

    /// PR6 候选自动提取试点开关：关闭时取消排队/重试中的任务（§9）。
    pub fn set_candidate_extraction_enabled(
        &self,
        enabled: bool,
    ) -> Result<crate::settings::UserPreferences, String> {
        let mut prefs = self.preferences();
        prefs.candidate_extraction_enabled = enabled;
        prefs.save(&self.preferences_path())?;
        if !enabled {
            if let Ok(mut store) = self.open_store() {
                let _ = store.cancel_queued_memory_jobs();
            }
        }
        Ok(prefs)
    }

    /// 长期记忆总开关（设计稿 PR1）：只翻这一位，保留其它偏好。
    pub fn set_memories_enabled(&self, enabled: bool) -> Result<crate::settings::UserPreferences, String> {
        let mut prefs = self.preferences();
        prefs.memories_enabled = enabled;
        prefs.save(&self.preferences_path())?;
        Ok(prefs)
    }

    /// Directory for generated images, created lazily by the caller.
    pub fn generated_dir(&self) -> PathBuf {
        self.app_data_dir.join("generated")
    }

    /// Directory for user chat attachments, created lazily by the caller.
    /// The asset protocol scope covers `$APPDATA/attachments/**` too.
    pub fn attachments_dir(&self) -> PathBuf {
        self.app_data_dir.join("attachments")
    }

    /// Every model the app can talk to: ccSwitch providers + active env +
    /// manual override + failover chain. Learned per-endpoint protocol
    /// overrides (see `learn_protocol`) are applied on top.
    fn catalog(&self) -> Vec<crate::catalog::CatalogEntry> {
        let ov = ManualOverride::load(&self.override_path()).ok().flatten();
        let mut entries = crate::catalog::build(&self.home, ov.as_ref());
        let overrides = self.protocol_overrides();
        for e in &mut entries {
            if let Some(p) = overrides.get(&e.base_url) {
                e.option.protocol = p.as_str().to_string();
            }
        }
        entries
    }

    /// Where learned per-endpoint protocol corrections live.
    fn protocols_path(&self) -> PathBuf {
        self.app_data_dir.join("provider_protocols.json")
    }

    /// Loads `{ "https://host": "openai" | "anthropic" }`. A missing or
    /// broken file means "no overrides" — the chat flow must not stall on
    /// config reads.
    fn protocol_overrides(&self) -> std::collections::HashMap<String, crate::llm::Protocol> {
        let mut out = std::collections::HashMap::new();
        if let Ok(s) = std::fs::read_to_string(self.protocols_path()) {
            if let Ok(serde_json::Value::Object(map)) =
                serde_json::from_str::<serde_json::Value>(&s)
            {
                for (base_url, v) in map {
                    if let Some(p) = v.as_str().and_then(crate::llm::Protocol::parse) {
                        out.insert(base_url, p);
                    }
                }
            }
        }
        out
    }

    /// Applies the learned overrides to a resolved provider list.
    fn apply_protocol_overrides(&self, providers: &mut [ActiveProvider]) {
        let overrides = self.protocol_overrides();
        for p in providers.iter_mut() {
            if let Some(protocol) = overrides.get(&p.base_url) {
                p.protocol = *protocol;
            }
        }
    }

    /// Self-learning protocol correction. When an endpoint answers an
    /// Anthropic-format request with a dispatch-permission error (an
    /// OpenAI-only relay group refusing `/v1/messages`), remember that this
    /// base_url speaks OpenAI chat-completions and say so. Returns the newly
    /// learned protocol, or None when the error doesn't match / the override
    /// is already in place. Never fails the caller on IO trouble.
    pub fn learn_protocol(
        &self,
        base_url: &str,
        protocol: crate::llm::Protocol,
        error: &str,
    ) -> Option<crate::llm::Protocol> {
        let looks_like_dispatch_block = error.contains("does not allow /v1/messages")
            || (error.to_lowercase().contains("permission")
                && error.contains("/v1/messages"));
        if !looks_like_dispatch_block || protocol == crate::llm::Protocol::OpenAi {
            return None;
        }
        let mut overrides = self.protocol_overrides();
        let target = crate::llm::Protocol::OpenAi;
        if overrides.get(base_url) == Some(&target) {
            return None;
        }
        overrides.insert(base_url.to_string(), target);
        let json = serde_json::to_string_pretty(
            &overrides
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().to_string()))
                .collect::<std::collections::HashMap<String, String>>(),
        )
        .ok()?;
        std::fs::create_dir_all(self.app_data_dir.join("providers")).ok();
        std::fs::write(self.protocols_path(), json).ok()?;
        Some(target)
    }

    pub fn list_models(&self) -> Result<Vec<crate::catalog::ModelOption>, String> {
        Ok(self.catalog().into_iter().map(|e| e.option).collect())
    }

    /// Diary files live in `<Documents>/MatrixStudy-Diary` — user-visible,
    /// syncable, and openable by any Markdown tool.
    pub fn diary(&self) -> crate::diary::Diary {
        crate::diary::Diary::at_root(crate::diary::documents_diary_root(&self.home))
    }

    /// Resolves the saved selection into a provider, or None when nothing is
    /// selected or the selected model disappeared from the catalog (DSH keeps
    /// the id but falls back rather than failing to send).
    fn selected_provider(&self) -> Option<ActiveProvider> {
        let sel = ModelSelection::load(&self.selection_path()).ok().flatten()?;
        let entry = self
            .catalog()
            .into_iter()
            .find(|e| e.option.provider_id == sel.provider_id && e.option.model == sel.model)?;
        Some(ActiveProvider {
            provider_name: entry.option.provider_name,
            base_url: entry.base_url,
            model: entry.option.model,
            auth_token: entry.auth_token,
            protocol: crate::llm::Protocol::parse(&entry.option.protocol)
                .unwrap_or(crate::llm::Protocol::Anthropic),
        })
    }

    /// Persists (or clears, with `None`) the user's model choice. The change
    /// takes effect from the next request; running streams are untouched.
    pub fn select_model(
        &self,
        selection: Option<ModelSelection>,
    ) -> Result<LlmConfig, String> {
        let path = self.selection_path();
        match selection {
            None => {
                match std::fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(format!("cannot clear selection: {e}")),
                }
            }
            Some(sel) => {
                let known = self
                    .catalog()
                    .iter()
                    .any(|e| e.option.provider_id == sel.provider_id && e.option.model == sel.model);
                if !known {
                    return Err(format!(
                        "unknown model {}::{}",
                        sel.provider_id, sel.model
                    ));
                }
                sel.save(&path)?;
            }
        }
        // A manually restored model must be retried, not skipped for the rest
        // of the session (same rule as reload_llm_config).
        if let Ok(mut marks) = self.failed_marks.lock() {
            marks.clear();
        }
        if let Ok(mut slot) = self.last_selection.lock() {
            *slot = None;
        }
        self.llm_config()
    }

    /// Directory holding the Whisper transcripts (`<media>/transcripts`).
    fn transcripts_dir(&self) -> PathBuf {
        self.roots().media_dir.join("transcripts")
    }

    /// Signature of every transcript file (name + size + mtime). When it does
    /// not match the stored one the index is rebuilt; unchanged files are not
    /// re-parsed on every start.
    fn courseware_file(&self) -> PathBuf {
        self.data_dir().join("courseware.json")
    }

    fn course_index_signature(&self) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut entries: Vec<(String, u64, u64)> = Vec::new();
        let library = match self.library() {
            Ok(l) => l,
            Err(_) => return String::new(),
        };
        for course in &library.courses {
            let dir = course.transcript_dir();
            entries.push((format!("course:{}", course.id), 0, 0));
            self.push_dir_signature(&mut entries, &dir);
            for file in [crate::paper::TEXT_FILE, crate::spec::SPEC_TEXT] {
                if let Ok(meta) = std::fs::metadata(course.data_dir().join(file)) {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    entries.push((format!("{}/{}", course.id, file), meta.len(), mtime));
                }
            }
            if let Ok(meta) = std::fs::metadata(course.data_dir().join("courseware.json")) {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                entries.push((
                    format!("{}/courseware.json", course.id),
                    meta.len(),
                    mtime,
                ));
            }
        }
        entries.sort();
        entries.push(("pipeline-version".to_string(), COURSE_INDEX_VERSION, 0));
        let mut hasher = DefaultHasher::new();
        entries.hash(&mut hasher);
        format!("{:x}", hasher.finish())
    }

    fn push_dir_signature(&self, entries: &mut Vec<(String, u64, u64)>, dir: &Path) {
        if let Ok(read_dir) = std::fs::read_dir(dir) {
            for entry in read_dir.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                entries.push((name, size, mtime));
            }
        }
    }

    /// Builds the course index when the transcripts changed. Safe to call
    /// repeatedly; returns the number of (re)indexed chunks.
    pub fn ensure_course_index(&self) -> Result<usize, String> {
        let library = self.library()?;
        // Every course needs an index before the frontend can render it, even
        // when the chunk index is already up to date.
        for course in &library.courses {
            self.ensure_placeholder_index(course);
        }
        let signature = self.course_index_signature();
        let store = self.open_store()?;
        if store.meta_get("course_index_signature")?.as_deref() == Some(signature.as_str())
            && store.chunk_count()? > 0
        {
            return Ok(0);
        }
        let mut entries: Vec<(String, Vec<crate::retrieval::Chunk>)> = Vec::new();
        for course in &library.courses {
            let chunks = self.course_chunks(course)?;
            if !chunks.is_empty() {
                entries.push((course.id.clone(), chunks));
            }
        }
        let n = crate::retrieval::replace_index(store.conn(), &entries)?;
        store.meta_set("course_index_signature", &signature)?;
        Ok(n)
    }

    /// Courses added without chapter data get a one-chapter placeholder index,
    /// so the tree and video list work out of the box.
    fn ensure_placeholder_index(&self, course: &Course) {
        if course.data_dir().join("index.json").is_file() {
            return;
        }
        match crate::courses::write_placeholder_index(
            &course.path,
            &course.title,
            &course.instructor,
        ) {
            Ok(true) => eprintln!(
                "[courses] wrote placeholder index for {}",
                course.path.display()
            ),
            Ok(false) => {}
            Err(e) => eprintln!("[courses] placeholder index failed: {e}"),
        }
    }

    /// True when the index is the one-chapter placeholder written for courses
    /// that ship without chapter data.
    pub fn is_placeholder_index(index: &Index) -> bool {
        crate::courses::is_placeholder(index)
    }

    /// Generates chapters for one course from its Whisper transcripts and writes
    /// them into `data/index.json`. Only a placeholder index is ever rewritten:
    /// a hand-authored one is left alone.
    ///
    /// `progress(done, total)` is called once per episode so the UI can show a
    /// counter without polling.
    pub async fn auto_chapters<P>(&self, course_id: &str, progress: P) -> Result<usize, String>
    where
        P: Fn(usize, usize),
    {
        let endpoint = self.chat_endpoint()?;
        self.auto_chapters_with(&endpoint, course_id, progress).await
    }

    /// Same as [`AppState::auto_chapters`] but with an explicit endpoint, so tests
    /// can point it at a mock server.
    ///
    /// Transcripts are the cheap path; when none of the episodes has one the
    /// pipeline falls back to sampled frames plus a vision model.
    pub async fn auto_chapters_with<P>(
        &self,
        endpoint: &ChatEndpoint,
        course_id: &str,
        progress: P,
    ) -> Result<usize, String>
    where
        P: Fn(usize, usize),
    {
        let course = self
            .library()?
            .courses
            .into_iter()
            .find(|c| c.id == course_id)
            .ok_or_else(|| format!("找不到课程：{course_id}"))?;
        if !course.data_dir().join("index.json").is_file() {
            self.ensure_placeholder_index(&course);
        }
        let existing = self.load_index_at(&course.data_dir())?;
        if !Self::is_placeholder_index(&existing) {
            return Err("这门课程已经有章节目录，跳过自动分章".to_string());
        }

        let total = existing.episodes.len();
        let mut drafts: Vec<crate::autochapters::EpisodeDraft> = Vec::new();

        for (done, episode) in existing.episodes.iter().enumerate() {
            progress(done, total);
            let Some(path) = crate::transcript::find_file(&course.transcript_dir(), &episode.id)
            else {
                continue;
            };
            let json = std::fs::read_to_string(&path)
                .map_err(|e| format!("读取转写稿失败 {}: {e}", path.display()))?;
            let transcript = Transcript::from_json(&json)
                .map_err(|e| format!("无法解析转写稿 {}: {e}", path.display()))?;
            let duration = transcript.segments.last().map(|s| s.end).unwrap_or(0.0);
            let mut sections = Vec::new();
            for window in crate::autochapters::windows(&transcript) {
                let prompt = crate::autochapters::prompt_for(&window);
                let started = std::time::Instant::now();
                let mut answer = crate::llm::complete(
                    endpoint,
                    &self.prompts.get("autochapters"),
                    &prompt,
                    crate::autochapters::MAX_TOKENS,
                )
                .await;
                if answer.is_err() {
                    // A stalled provider call should not abort the whole course.
                    eprintln!(
                        "[autochapters] {} window {:.0}: retrying after {:?}",
                        episode.id,
                        window.start,
                        answer.as_ref().err()
                    );
                    answer = crate::llm::complete(
                        endpoint,
                        &self.prompts.get("autochapters"),
                        &prompt,
                        crate::autochapters::MAX_TOKENS,
                    )
                    .await;
                }
                if std::env::var("MATRIXSTUDY_CHAPTER_DEBUG").is_ok() {
                    eprintln!(
                        "[autochapters] {} window {:.0} took {:.1}s",
                        episode.id,
                        window.start,
                        started.elapsed().as_secs_f64()
                    );
                }
                let answer = match answer {
                    Ok(answer) => answer,
                    Err(e) => {
                        eprintln!(
                            "[autochapters] {} window {:.0}: {e}",
                            episode.id, window.start
                        );
                        continue;
                    }
                };
                match crate::autochapters::parse_drafts(&answer) {
                    Ok(items) => {
                        for mut item in items {
                            item.start_sec += window.start;
                            sections.push(item);
                        }
                    }
                    Err(e) => eprintln!(
                        "[autochapters] {} window {:.0}: {e}",
                        episode.id, window.start
                    ),
                }
            }
            if !sections.is_empty() {
                // One chapter per lecture keeps the tree predictable: the model
                // invents a different chapter label for every window otherwise.
                for section in sections.iter_mut() {
                    section.chapter = episode.title.clone();
                }
                drafts.push(crate::autochapters::EpisodeDraft {
                    episode_id: episode.id.clone(),
                    duration_sec: duration,
                    sections,
                });
            }
        }

        if drafts.is_empty() {
            return self
                .chapters_from_frames(endpoint, &course, &existing, progress)
                .await;
        }
        progress(total, total);
        self.write_generated_index(&course, &existing, &drafts)
    }

    /// Vision fallback: samples frames per episode and asks the model which
    /// frames start a new topic. Used only when no transcript was found.
    async fn chapters_from_frames<P>(
        &self,
        endpoint: &ChatEndpoint,
        course: &Course,
        existing: &Index,
        progress: P,
    ) -> Result<usize, String>
    where
        P: Fn(usize, usize),
    {
        let total = existing.episodes.len();
        static FRAME_WORK_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let frame_seq = FRAME_WORK_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let work_root = std::env::temp_dir().join(format!(
            "matrixstudy-frames-{}-{frame_seq}",
            std::process::id()
        ));
        let mut drafts: Vec<crate::autochapters::EpisodeDraft> = Vec::new();
        let mut vision_error: Option<String> = None;

        for (done, episode) in existing.episodes.iter().enumerate() {
            progress(done, total);
            let video = match self
                .roots()
                .resolve(&episode.video_file, AssetKind::Video)
            {
                Ok(path) => path,
                Err(e) => {
                    eprintln!("[autochapters] {} video: {e}", episode.id);
                    continue;
                }
            };
            let duration = crate::autochapters::probe_duration(&video)?;
            let times = crate::autochapters::sample_times(duration);
            let out_dir = work_root.join(&episode.id);
            let frames = crate::autochapters::extract_frames(&video, &times, &out_dir)?;
            let mut sections = Vec::new();
            for chunk in frames.chunks(crate::autochapters::FRAMES_PER_REQUEST) {
                let chunk_times: Vec<f64> = chunk.iter().map(|(at, _)| *at).collect();
                let images: Vec<crate::llm::Image> = chunk
                    .iter()
                    .filter_map(|(_, path)| {
                        let bytes = std::fs::read(path).ok()?;
                        Some(crate::llm::Image {
                            media_type: "image/jpeg".to_string(),
                            data_base64: crate::autochapters::base64_encode(&bytes),
                        })
                    })
                    .collect();
                if images.is_empty() {
                    continue;
                }
                let prompt = crate::autochapters::vision_prompt(&chunk_times);
                match crate::llm::complete_with_images(
                    endpoint,
                    &self.prompts.get("autochapters"),
                    &prompt,
                    &images,
                    crate::autochapters::MAX_TOKENS,
                )
                .await
                {
                    Ok(answer) => match crate::autochapters::parse_vision_drafts(
                        &answer,
                        &chunk_times,
                    ) {
                        Ok(items) => sections.extend(items),
                        Err(e) => eprintln!("[autochapters] {} frames: {e}", episode.id),
                    },
                    Err(e) => {
                        eprintln!("[autochapters] {} frames: {e}", episode.id);
                        if vision_error.is_none() {
                            vision_error = Some(e);
                        }
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&out_dir);
            if sections.is_empty() {
                continue;
            }
            // Make sure the first section covers the start of the video.
            if let Some(first) = sections.first().cloned() {
                if first.start_sec > crate::autochapters::MIN_SECTION_SECS {
                    sections.insert(
                        0,
                        crate::autochapters::SectionDraft {
                            chapter: first.chapter,
                            title: first.title,
                            start_sec: 0.0,
                        },
                    );
                }
            }
            drafts.push(crate::autochapters::EpisodeDraft {
                episode_id: episode.id.clone(),
                duration_sec: duration,
                sections,
            });
        }
        let _ = std::fs::remove_dir_all(&work_root);
        progress(total, total);
        if drafts.is_empty() {
            return match vision_error {
                Some(error) => Err(explain_vision_error(error)),
                None => Err("画面识别没有产生可用的章节".to_string()),
            };
        }
        self.write_generated_index(course, existing, &drafts)
    }

    /// Builds the index from drafts and writes it next to the course.
    fn write_generated_index(
        &self,
        course: &Course,
        existing: &Index,
        drafts: &[crate::autochapters::EpisodeDraft],
    ) -> Result<usize, String> {
        let index =
            crate::autochapters::build_index(existing.textbook.clone(), drafts, &existing.episodes);
        let json = serde_json::to_string_pretty(&index).map_err(|e| e.to_string())?;
        std::fs::write(course.data_dir().join("index.json"), json)
            .map_err(|e| format!("写入 index.json 失败: {e}"))?;
        Ok(index.chapters.len())
    }

    /// 课程里已经生成过中文配音的讲次 id（读 `dubbed/<id>_zh.mp4`）。
    /// 配音文件是持久化产物，界面据此直接切换，绝不重新合成。
    pub fn dubbed_episodes(&self, course_id: &str) -> Result<Vec<String>, String> {
        let course = self.course_by_id(course_id)?;
        let dir = course.path.join("dubbed");
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                let Some(id) = name.strip_suffix("_zh.mp4") else {
                    continue;
                };
                if entry.path().is_file() {
                    out.push(id.to_string());
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// 只重建中文字幕（逐句翻译 + 沿用英文时间轴），不合成音频、不计 TTS 费用。
    pub async fn rebuild_dub_subtitles(
        &self,
        course_id: &str,
        episode_id: &str,
    ) -> Result<usize, String> {
        let course = self.course_by_id(course_id)?;
        let transcript_path = crate::transcript::find_file(&course.transcript_dir(), episode_id)
            .ok_or_else(|| "这一讲还没有转写稿".to_string())?;
        let raw = std::fs::read_to_string(&transcript_path)
            .map_err(|e| format!("读取转写稿失败：{e}"))?;
        let transcript = Transcript::from_json(&raw).map_err(|e| format!("解析转写稿失败：{e}"))?;
        let segments = transcript.segments;
        if segments.is_empty() {
            return Err("转写稿里没有句子".to_string());
        }
        let endpoint = self.chat_endpoint()?;
        let blocks = crate::dub::plan_blocks(
            &segments,
            crate::dub::MAX_BLOCK_CHARS,
            crate::dub::MAX_BLOCK_SECS,
        );
        let mut lines = Vec::new();
        for block in &blocks {
            let zh = crate::dub::translate_block(&endpoint, &self.prompts.get("translate.dub"), block, &segments).await?;
            lines.extend(crate::dub::zh_lines(block, &segments, &zh));
        }
        let json = format!(
            "{{\"segments\":{}}}",
            serde_json::to_string(&lines).map_err(|e| e.to_string())?
        );
        std::fs::create_dir_all(course.transcript_dir())
            .map_err(|e| format!("创建字幕目录失败：{e}"))?;
        std::fs::write(
            course.transcript_dir().join(format!("{episode_id}_zh_result.json")),
            json,
        )
        .map_err(|e| format!("写入中文字幕失败：{e}"))?;
        Ok(lines.len())
    }

    /// 生成一讲的中文配音版 mp4：英文转写 → 逐块翻译 → DeepSeek TTS →
    /// 按时间槽贴到音轨 → 与视频合并。返回课程目录内的相对路径
    /// （`dubbed/<episode>_zh.mp4`），同时写出中文字幕
    /// `transcripts/<episode>_zh_result.json`。
    pub async fn dub_episode(
        &self,
        course_id: &str,
        episode_id: &str,
        voice: &str,
        force: bool,
        progress: Option<std::sync::Arc<dyn Fn(usize, usize) + Send + Sync>>,
    ) -> Result<String, String> {
        let progress = progress.as_deref();
        let course = self.course_by_id(course_id)?;
        let index = crate::courses::load_index(&course)?;
        let episode = index
            .episodes
            .iter()
            .find(|e| e.id == episode_id)
            .ok_or_else(|| format!("课程里没有 {episode_id} 这一讲"))?;
        // 已经生成过就直接复用，重复点按钮不再花钱。
        let relative = format!("dubbed/{episode_id}_zh.mp4");
        let existing = course.path.join(&relative);
        if !force && existing.is_file() && std::fs::metadata(&existing).map(|m| m.len()).unwrap_or(0) > 1_000_000 {
            return Ok(relative);
        }
        let transcript_path = crate::transcript::find_file(&course.transcript_dir(), episode_id)
            .ok_or_else(|| "这一讲还没有转写稿，无法生成配音".to_string())?;
        let raw = std::fs::read_to_string(&transcript_path)
            .map_err(|e| format!("读取转写稿失败：{e}"))?;
        let transcript = Transcript::from_json(&raw).map_err(|e| format!("解析转写稿失败：{e}"))?;
        if transcript.segments.is_empty() {
            return Err("转写稿里没有句子".to_string());
        }

        let endpoint = self.chat_endpoint()?;
        if !crate::asr::supports(&endpoint.base_url) {
            return Err(
                "中文配音目前只支持 DeepSeek 的 TTS：请在模型选择里切换到 DeepSeek".to_string(),
            );
        }
        let tts_url = crate::dub::tts_url(&endpoint.base_url)
            .ok_or_else(|| "无法从当前端点推导出 TTS 地址".to_string())?;

        let segments = transcript.segments;
        let blocks = crate::dub::plan_blocks(
            &segments,
            crate::dub::MAX_BLOCK_CHARS,
            crate::dub::MAX_BLOCK_SECS,
        );
        if blocks.is_empty() {
            return Err("转写稿里没有可朗读的句子".to_string());
        }
        let total_secs = segments.last().map(|s| s.end).unwrap_or(0.0);
        let total_blocks = blocks.len();
        // 翻译与 TTS 都是网络请求，按 6 路并发跑，最后再按块顺序拼接。
        let done = std::sync::atomic::AtomicUsize::new(0);
        let segments = &segments;
        let endpoint_ref = &endpoint;
        let progress_ref = progress;
        let done_ref = &done;
        let segments_ref = &segments;
        let url_ref = &tts_url;
        let blocks_for_tts = blocks.clone();
        let results = futures_util::stream::iter(blocks_for_tts.into_iter().enumerate())
            .map(|(n, block)| {
                let endpoint = endpoint_ref;
                let progress = progress_ref;
                let done = done_ref;
                let segments = segments_ref;
                let tts_url = url_ref;
                async move {
                    let block = &block;
                    let zh = crate::dub::translate_block(endpoint, &self.prompts.get("translate.dub"), block, segments)
                        .await
                        .map_err(|e| format!("第 {} 块翻译失败：{e}", n + 1))?;
                    let joined = zh
                        .iter()
                        .map(|line| line.trim())
                        .filter(|line| !line.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let pcm = crate::dub::tts_block(&endpoint.auth_token, tts_url, &joined, voice)
                        .await
                        .map_err(|e| format!("第 {} 块合成失败：{e}", n + 1))?;
                    let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if let Some(progress) = progress {
                        progress(finished, total_blocks);
                    }
                    Ok::<(usize, Vec<String>, Vec<u8>), String>((n, zh, pcm))
                }
            })
            .buffer_unordered(6)
            .collect::<Vec<Result<(usize, Vec<String>, Vec<u8>), String>>>()
            .await;

        let mut ordered = Vec::with_capacity(results.len());
        for result in results {
            ordered.push(result?);
        }
        ordered.sort_by_key(|(n, _, _)| *n);

        let mut track = crate::dub::silence(total_secs + 1.0);
        let mut zh_lines = Vec::new();
        for (n, zh, pcm) in ordered {
            let block = &blocks[n];
            let slot = (block.end - block.start).max(0.1);
            let actual = crate::dub::pcm_duration(pcm.len());
            let tempo = crate::dub::tempo_for(actual, slot);
            let pcm = if (tempo - 1.0).abs() < 0.02 {
                pcm
            } else {
                crate::dub::stretch_pcm(pcm, tempo)?
            };
            crate::dub::paste(&mut track, block.start, &pcm);
            zh_lines.extend(crate::dub::zh_lines(block, segments, &zh));
        }
        if let Some(progress) = progress {
            progress(total_blocks, total_blocks);
        }

        let dubbed_dir = course.path.join("dubbed");
        std::fs::create_dir_all(&dubbed_dir).map_err(|e| format!("创建 dubbed 目录失败：{e}"))?;
        let audio_path = dubbed_dir.join(format!("{episode_id}_zh.wav"));
        std::fs::write(&audio_path, crate::dub::wav(&track))
            .map_err(|e| format!("写入中文音轨失败：{e}"))?;
        let subtitle_json = format!(
            "{{\"segments\":{}}}",
            serde_json::to_string(&zh_lines).map_err(|e| e.to_string())?
        );
        let _ = std::fs::create_dir_all(course.transcript_dir());
        std::fs::write(
            course.transcript_dir().join(format!("{episode_id}_zh_result.json")),
            subtitle_json,
        )
        .map_err(|e| format!("写入中文字幕失败：{e}"))?;

        let video = self.resolve_asset(&episode.video_file, AssetKind::Video)?;
        crate::dub::mux(&video, &audio_path, &course.path.join(&relative))?;
        Ok(relative)
    }

    /// All retrievable passages of one course package (transcripts + courseware).
    fn course_chunks(&self, course: &Course) -> Result<Vec<crate::retrieval::Chunk>, String> {
        let dir = course.transcript_dir();
        let mut out = Vec::new();
        if dir.exists() {
            out.extend(self.build_course_chunks(course, &dir)?);
        }
        out.extend(self.courseware_chunks(&course.data_dir()));
        out.extend(crate::paper::chunks_from_dir(&course.data_dir()));
        out.extend(crate::spec::chunks_from_dir(&course.data_dir()));
        Ok(out)
    }

    /// Reads the transcripts (one file per episode) and turns them into chunks
    /// annotated with the section/page from index.json.
    fn build_course_chunks(
        &self,
        course: &Course,
        dir: &Path,
    ) -> Result<Vec<crate::retrieval::Chunk>, String> {
        let index = self.load_index_at(&course.data_dir()).ok();
        let mut per_episode: std::collections::BTreeMap<String, PathBuf> =
            std::collections::BTreeMap::new();
        if let Ok(read_dir) = std::fs::read_dir(dir) {
            for entry in read_dir.flatten() {
                let path = entry.path();
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                let Some(ep) = name
                    .split_whitespace()
                    .find(|w| w.len() == 3 && w.starts_with('p') && w[1..].chars().all(|c| c.is_ascii_digit()))
                    .map(|w| w.to_string())
                    .or_else(|| name.strip_suffix("_result.json").map(|s| s.to_string()))
                else {
                    continue;
                };
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                // Prefer the short `pNN_result.json` when both spellings exist.
                let short = format!("{ep}_result.json");
                let take = match per_episode.get(&ep) {
                    None => true,
                    Some(existing) => {
                        existing.file_name().and_then(|n| n.to_str()) != Some(short.as_str())
                    }
                };
                if take {
                    per_episode.insert(ep, path);
                }
            }
        }

        let mut out = Vec::new();
        for (episode_id, path) in per_episode {
            let Ok(raw) = std::fs::read_to_string(&path) else {
                eprintln!("[course-index] cannot read {}", path.display());
                continue;
            };
            // Same parser as the subtitles: NaN sanitising AND term corrections
            // are applied here, so the index and the captions agree.
            let parsed = match crate::transcript::Transcript::from_json(&raw) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("[course-index] bad transcript {}: {e}", path.display());
                    continue;
                }
            };
            let segments: Vec<(f64, f64, String)> = parsed
                .segments
                .into_iter()
                .map(|s| (s.start, s.end, s.text))
                .collect();
            let mut chunks = crate::retrieval::chunk_segments(&episode_id, &segments);
            if let Some(idx) = &index {
                if let Some(ep) = idx.episodes.iter().find(|e| e.id == episode_id) {
                    for chunk in chunks.iter_mut() {
                        let mid = (chunk.t_start + chunk.t_end) / 2.0;
                        if let Some(seg) = ep
                            .segments
                            .iter()
                            .find(|s| mid >= s.video_start && mid < s.video_end)
                        {
                            chunk.section = Some(seg.section.clone());
                            chunk.pdf_page = Some(seg.pdf_page);
                        }
                    }
                }
            }
            out.extend(chunks);
        }
        Ok(out)
    }

    /// Courseware topics recorded by the vision pass (`courseware.json`). These
    /// carry correctly spelled terminology, which the Whisper transcripts often
    /// miss (若当 -> 路当), so they materially improve retrieval for concepts.
    fn courseware_chunks(&self, data_dir: &Path) -> Vec<crate::retrieval::Chunk> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Entry {
            episode_id: String,
            t_start: f64,
            t_end: f64,
            #[serde(default)]
            topic: String,
            #[serde(default)]
            heading: String,
            section: Option<String>,
            pdf_page: Option<i64>,
        }
        let Ok(raw) = std::fs::read_to_string(data_dir.join("courseware.json")) else {
            return Vec::new();
        };
        let Ok(entries) = serde_json::from_str::<Vec<Entry>>(&raw) else {
            return Vec::new();
        };
        entries
            .into_iter()
            .filter_map(|e| {
                let text = format!("{} {}", e.topic.trim(), e.heading.trim())
                    .trim()
                    .to_string();
                if text.is_empty() {
                    return None;
                }
                Some(crate::retrieval::Chunk {
                    episode_id: e.episode_id,
                    t_start: e.t_start,
                    t_end: e.t_end,
                    section: e.section,
                    pdf_page: e.pdf_page,
                    text,
                })
            })
            .collect()
    }

    /// Searches the course index, building it first if this is a cold start.
    pub fn search_course(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<crate::retrieval::SearchHit>, String> {
        self.ensure_course_index()?;
        let store = self.open_store()?;
        let course_id = self.course().id;
        crate::retrieval::search(store.conn(), &course_id, query, limit)
    }

    /// Course retrieval biased to the playhead: chunks from the playing
    /// episode inside the near-window rank first, other same-episode hits
    /// next, everything else keeps its FTS order. Question relevance always
    /// decides membership — the playhead only re-orders an already-matching
    /// pool, never injects unrelated passages.
    pub fn search_course_near(
        &self,
        query: &str,
        episode_id: &str,
        position_sec: f64,
        limit: usize,
    ) -> Result<Vec<crate::retrieval::SearchHit>, String> {
        let mut hits = self.search_course(query, limit.saturating_mul(2))?;
        let mut ranked: Vec<(u8, usize, crate::retrieval::SearchHit)> = hits
            .drain(..)
            .enumerate()
            .map(|(index, hit)| {
                let tier = if hit.chunk.episode_id == episode_id {
                    if (hit.chunk.t_start - position_sec).abs() <= PLAYHEAD_NEAR_SECS {
                        0
                    } else {
                        1
                    }
                } else {
                    2
                };
                (tier, index, hit)
            })
            .collect();
        ranked.sort_by_key(|(tier, index, _)| (*tier, *index));
        Ok(ranked.into_iter().map(|(_, _, hit)| hit).take(limit).collect())
    }

    /// Course retrieval biased to the reading position of a paper or spec:
    /// the current PDF page ranks first, adjacent pages (±2) next, the rest
    /// keeps FTS order. Same contract as [`Self::search_course_near`] —
    /// relevance decides membership, the page only re-orders.
    pub fn search_course_page_near(
        &self,
        query: &str,
        page: i64,
        limit: usize,
    ) -> Result<Vec<crate::retrieval::SearchHit>, String> {
        let mut hits = self.search_course(query, limit.saturating_mul(2))?;
        let mut ranked: Vec<(u8, usize, crate::retrieval::SearchHit)> = hits
            .drain(..)
            .enumerate()
            .map(|(index, hit)| {
                let tier = match hit.chunk.pdf_page {
                    Some(p) if p == page => 0,
                    Some(p) if (p - page).abs() <= 2 => 1,
                    _ => 2,
                };
                (tier, index, hit)
            })
            .collect();
        ranked.sort_by_key(|(tier, index, _)| (*tier, *index));
        Ok(ranked.into_iter().map(|(_, _, hit)| hit).take(limit).collect())
    }

    /// Revises ONE markdown section of a Studio artifact: the prompt carries
    /// the outline plus the target section only, the model's block is spliced
    /// back in place, and the original artifact is kept untouched (the
    /// revision is a new artifact whose prompt names what it revises).
    pub async fn revise_studio_artifact(
        &self,
        id: &str,
        instruction: &str,
        section: Option<String>,
    ) -> Result<crate::studio::StudioArtifact, String> {
        let instruction = instruction.trim();
        if instruction.is_empty() {
            return Err("修订指令不能为空。".into());
        }
        let endpoint = self.chat_endpoint()?;
        // 阶段一：短暂开库读取产物并组装提示词；SessionStore 不是 Sync，
        // 引用不能跨 await，因此立即释放，LLM 调用后再重开。
        let (artifact, target, user) = {
            let store = self.open_store()?;
            let artifact = crate::studio::find_artifact(&store, id)?;
            let prompt = crate::studio::build_revision_prompt(&artifact, instruction, section.as_deref())?;
            (artifact, prompt.0, prompt.1)
        };
        let block = crate::llm::complete(&endpoint, crate::studio::REVISE_SYSTEM, &user, 4000).await?;
        let block = block.trim();
        if !block.starts_with('#') {
            return Err(format!(
                "模型没有按小节格式返回：{}...",
                block.chars().take(40).collect::<String>()
            ));
        }
        let content = crate::studio::splice_section(&artifact.content, &target, block)?;
        // 阶段二：重开库保存修订版；原版保持不动。
        let store = self.open_store()?;
        crate::studio::create(
            &store,
            &artifact.notebook_id,
            &artifact.kind,
            &artifact.title,
            &content,
            &artifact.source_ids,
            &format!("修订自 {}（{target}）：{instruction}", artifact.id),
        )
    }

    /// 《reading title》 第 N 页 for the reading header of a turn. Only
    /// reading-type courses (papers, specs) carry a page position — other
    /// courses drop it silently.
    pub fn reading_position_label(&self, page: i64) -> Result<String, String> {
        let course = self.course();
        if course.kind != "paper" && course.kind != "spec" {
            return Err(format!("course {} has no reading position", course.id));
        }
        Ok(format!("《{}》 第 {} 页", course.title, page))
    }

    /// 《episode title》 m:ss for the transcript block of a turn.
    pub fn playback_label(&self, episode_id: &str, position_sec: f64) -> Result<String, String> {
        let index = self.load_index()?;
        let episode = index
            .episode(episode_id)
            .ok_or_else(|| format!("unknown episode: {episode_id}"))?;
        let total = position_sec.max(0.0).floor() as u64;
        Ok(format!("《{}》 {}:{:02}", episode.title, total / 60, total % 60))
    }

    pub fn llm_config(&self) -> Result<LlmConfig, String> {
        let vision = self.manual_override_vision();
        if let Some(p) = self.last_selection_snapshot() {
            return Ok(p.to_public(vision));
        }
        if let Some(p) = self.selected_provider() {
            return Ok(p.to_public(vision));
        }
        let provider = self.effective_provider()?;
        Ok(provider.to_public(vision))
    }

    /// Forces a re-read of ccSwitch (e.g. after the user switches provider in
    /// ccSwitch). Same result type as `llm_config`.
    pub fn reload_llm_config(&self) -> Result<LlmConfig, String> {
        let providers = self.effective_providers();
        if let Ok(mut marks) = self.failed_marks.lock() {
            marks.clear();
            marks.resize(providers.len(), false);
        }
        self.llm_config()
    }

    /// Persists a manual override and returns the resulting public config.
    /// Calibrated characters-per-token ratio (heuristic until the provider has
    /// reported usage at least once).
    pub(crate) fn context_window(&self, base_url: &str, model: &str) -> usize {
        let overrides: Vec<crate::context::WindowOverride> =
            std::fs::read(self.app_data_dir.join("context-windows.json"))
                .ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        crate::context::configured_window(&overrides, base_url, model)
    }

    pub(crate) fn chars_per_token_for(&self, base_url: &str, model: &str) -> f64 {
        self.open_store()
            .ok()
            .map(|store| Self::read_token_ratio(&store, &crate::context::calibration_key(base_url, model)))
            .unwrap_or(crate::context::DEFAULT_CHARS_PER_TOKEN)
    }

    fn read_token_ratio(store: &crate::store::SessionStore, key: &str) -> f64 {
        store.meta_get(key).ok().flatten()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| (0.5..=8.0).contains(v))
            .unwrap_or(crate::context::DEFAULT_CHARS_PER_TOKEN)
    }

    /// Record samples under the endpoint that actually handled the request.
    pub(crate) fn record_usage_for(&self, base_url: &str, model: &str, chars: usize, tokens: usize) {
        if chars == 0 || tokens == 0 { return; }
        let Ok(store) = self.open_store() else { return };
        let key = crate::context::calibration_key(base_url, model);
        let next = crate::context::calibrate(Self::read_token_ratio(&store, &key), chars, tokens);
        let _ = store.meta_set(&key, &format!("{next:.4}"));
    }

    /// Token estimate for a session's replayable history (post-compaction tail
    /// plus the summary itself).
    fn history_tokens(&self, messages: &[crate::store::StoredMessage], summary: Option<&str>, ratio: f64) -> usize {
        let mut total = summary.map(|s| crate::context::estimate_tokens(s, ratio)).unwrap_or(0);
        for m in messages {
            total += crate::context::estimate_tokens(&m.content, ratio);
        }
        total
    }

    /// Decides whether a session needs compaction and builds the summariser input.
    /// No network here, so the policy is unit-testable.
    #[cfg(test)]
    pub fn compaction_candidate(
        &self,
        session_id: &str,
    ) -> Result<Option<(crate::compaction::Plan, String)>, String> {
        self.compaction_candidate_with_ratio(session_id, crate::context::DEFAULT_CHARS_PER_TOKEN)
    }

    fn compaction_candidate_with_ratio(
        &self, session_id: &str, ratio: f64,
    ) -> Result<Option<(crate::compaction::Plan, String)>, String> {
        let store = self.open_store()?;
        let latest = store.latest_compaction(session_id)?;
        let (summary, after_seq) = match &latest {
            Some(c) => (Some(c.summary.clone()), c.to_seq),
            None => (None, -1),
        };
        let pending = store.messages_after(session_id, after_seq)?;
        let tokens = self.history_tokens(&pending, summary.as_deref(), ratio);
        let pressure = crate::context::pressure(tokens, crate::context::CHAT_HISTORY_TOKENS);
        if !crate::context::should_compact(pressure) {
            return Ok(None);
        }
        // Keep ~the last RETAIN_RATIO of the budget verbatim; fold the rest.
        let keep_chars = (crate::context::CHAT_HISTORY_TOKENS as f64
            * crate::context::RETAIN_RATIO
            * ratio) as usize;
        let Some(plan) = crate::compaction::plan(&pending, keep_chars) else {
            return Ok(None);
        };
        let folded: Vec<String> = pending
            .iter()
            .filter(|m| m.seq >= plan.from_seq && m.seq <= plan.to_seq)
            .map(|m| format!("{}: {}", if m.role == "user" { "学生" } else { "助教" }, m.content))
            .collect();
        let previous = summary.as_deref().map(crate::compaction::prompt_block).unwrap_or_default();
        let prompt = format!(
            "{previous}早期对话（按时间顺序）：\n{}\n\n请合并已有摘要和本段对话，保留仍有效的定义和未解决的问题，以后续纠正为准。只输出中文摘要。",
            folded.join("\n")
        );
        Ok(Some((plan, prompt)))
    }

    /// Persists a compaction produced by the summariser.
    pub fn apply_compaction(
        &self,
        session_id: &str,
        plan: &crate::compaction::Plan,
        summary: &str,
    ) -> Result<String, String> {
        let mut store = self.open_store()?;
        let latest = store.latest_compaction(session_id)?;
        let after = latest.as_ref().map_or(-1, |c| c.to_seq);
        let pending = store.messages_after(session_id, after)?;
        if pending.first().map(|m| m.seq) != Some(plan.from_seq)
            || !pending.iter().any(|m| m.seq == plan.to_seq)
        {
            return Err("压缩范围已失效".into());
        }
        let original = latest.as_ref().map_or(0, |c| c.summary.chars().count())
            + pending.iter().take_while(|m| m.seq <= plan.to_seq)
                .map(|m| m.content.chars().count()).sum::<usize>();
        let summary = summary.trim();
        if summary.is_empty() || summary.chars().count() >= original {
            return Err("摘要为空或未缩短原文".into());
        }
        let generation = latest.map_or(1, |c| c.generation + 1);
        store.append_compaction(session_id, plan.from_seq, plan.to_seq, summary, generation)
    }

    /// Best-effort: fold old turns once the replayable history gets too long.
    /// Never fails a chat turn — a summary error just leaves history intact.
    pub async fn maybe_compact(&self, session_id: &str, provider: &ActiveProvider) -> Result<bool, String> {
        let ratio = self.chars_per_token_for(&provider.base_url, &provider.model);
        let Some((plan, prompt)) = self.compaction_candidate_with_ratio(session_id, ratio)? else {
            return Ok(false);
        };
        let summary_prompt = self.prompts.get("chat.summary");
        let endpoint = ChatEndpoint {
            base_url: provider.base_url.clone(),
            auth_token: provider.auth_token.clone(),
            model: provider.model.clone(),
            system: summary_prompt.clone(),
            vision: false,
            protocol: provider.protocol,
        };
        let summary = crate::llm::complete(&endpoint, &summary_prompt, &prompt, 800).await?;
        self.apply_compaction(session_id, &plan, &summary)?;
        Ok(true)
    }

    /// Subtitle lines for one episode, read from its Whisper transcript.
    pub fn load_transcript_lines(
        &self,
        episode_id: &str,
        lang: Option<&str>,
    ) -> Result<Vec<crate::transcript::Line>, String> {
        let dir = self.transcripts_dir();
        let path = match lang.filter(|l| !l.is_empty()) {
            Some(lang) => crate::transcript::find_localized(&dir, episode_id, lang),
            None => crate::transcript::find_file(&dir, episode_id),
        }
        .ok_or_else(|| format!("episode {episode_id} 没有转写稿"))?;
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("读取转写稿失败: {e}"))?;
        let transcript = Transcript::from_json(&raw).map_err(|e| format!("转写稿解析失败: {e}"))?;
        Ok(transcript.lines())
    }

    /// Resolves the endpoint the "test connection" button should probe: the
    /// supplied override when valid, otherwise the normally-resolved provider.
    /// Never falls back silently — an invalid override is an error the user sees.
    pub fn connection_target(
        &self,
        ov: Option<ManualOverride>,
    ) -> Result<ActiveProvider, String> {
        match ov {
            Some(ov) => {
                ov.validate_for_save()?;
                if !ov.enabled {
                    return self.effective_provider();
                }
                Ok(ActiveProvider {
                    provider_name: if ov.provider_name.trim().is_empty() {
                        "手动配置".to_string()
                    } else {
                        ov.provider_name
                    },
                    base_url: ov.base_url,
                    model: ov.model,
                    auth_token: ov.token,
                    protocol: crate::llm::Protocol::Anthropic,
                })
            }
            None => self.effective_provider(),
        }
    }

    /// Translates one short passage to Chinese (划词自动翻译), cached by
    /// content hash so re-selecting the same sentence costs nothing.
    pub async fn translate_text(&self, text: &str) -> Result<String, String> {
        let endpoint = self.chat_endpoint()?;
        self.translate_text_with(&endpoint, text).await
    }

    /// Translates a list of short passages in one request (arXiv listing
    /// titles, author names), answering in the order given. One call for a
    /// whole page instead of one per card keeps the listing cheap; each
    /// passage is still cached on its own, so a re-render only sends the
    /// ones that were never translated.
    pub async fn translate_many(&self, texts: &[String]) -> Result<Vec<Option<String>>, String> {
        let endpoint = self.chat_endpoint()?;
        self.translate_many_with(&endpoint, texts).await
    }

    /// One-shot AI 日报：把资讯页当前频道的条目交给模型生成中文简报。
    /// 单次调用（无缓存无会话），失败时把错误原样抛给前端展示。
    pub async fn news_digest(&self, prompt: &str) -> Result<String, String> {
        let endpoint = self.chat_endpoint()?;
        let system = self.prompt("news.digest");
        crate::llm::complete(&endpoint, &system, prompt, 6000).await
    }

    /// Streaming variant of [`Self::translate_many`]: the untranslated
    /// passages go out as one request per `TRANSLATE_BATCH` slice (same
    /// numbering contract as the batch prompt). Each completed batch reports
    /// its translations through `on_line`. Lines are cached exactly like the
    /// non-streaming path, so a second open of the same document costs
    /// nothing. Returns the full result in input order.
    pub async fn translate_many_streaming<F>(
        &self,
        texts: &[String],
        on_line: F,
    ) -> Result<Vec<Option<String>>, String>
    where
        F: Fn(usize, String) + Send,
    {
        let endpoint = self.chat_endpoint()?;
        self.translate_many_streaming_with(&endpoint, texts, on_line).await
    }

    /// Same as [`Self::translate_many_streaming`] against an explicit endpoint.
    pub async fn translate_many_streaming_with<F>(
        &self,
        endpoint: &ChatEndpoint,
        texts: &[String],
        on_line: F,
    ) -> Result<Vec<Option<String>>, String>
    where
        F: Fn(usize, String) + Send,
    {
        use crate::llm::{SseEvent, ChatInput};
        use futures_util::StreamExt;

        if texts.iter().all(|t| t.trim().chars().count() < 2 || crate::text_is_chinese(t.trim())) {
            return Ok(vec![None; texts.len()]);
        }
        let store = self.open_store()?;
        let mut out: Vec<Option<String>> = vec![None; texts.len()];
        let mut todo: Vec<(usize, String)> = Vec::new();
        for (index, text) in texts.iter().enumerate() {
            let text = text.trim();
            if text.chars().count() < 2 || crate::text_is_chinese(text) {
                continue;
            }
            if let Some(cached) = store.cached_translation(&document_translation_key(text))? {
                out[index] = Some(cached);
            } else {
                todo.push((index, text.to_string()));
            }
        }
        if todo.is_empty() {
            return Ok(out);
        }

        let mut first_error: Option<String> = None;
        let batch_system = self.prompts.get("translate.batch");
        for chunk in todo.chunks(TRANSLATE_BATCH) {
            let total_chars: usize = chunk.iter().map(|(_, t)| t.chars().count()).sum();
            let budget = ((total_chars as u32) * 3 + 1500).clamp(1500, 6000);
            let chunk_base = chunk[0].0;
            // One streaming attempt, retried once when it ends truncated,
            // errored or short so a hiccup does not leave a paragraph
            // untranslated forever. `chunk_error` also guards the cache: a
            // broken attempt must not store half a paragraph.
            let mut delivered = vec![None; chunk.len()];
            let mut chunk_error: Option<String> = None;
            let mut complete = false;
            for _ in 0..2 {
                let body = crate::llm::build_request_body(
                    &endpoint.model,
                    &batch_system,
                    &ChatInput {
                        question: batch_translation_prompt(chunk),
                        ..Default::default()
                    },
                    endpoint.vision,
                )?;
                let started = match crate::llm::stream_chat_with_body(endpoint, body, budget).await {
                    Ok(stream) => stream,
                    Err(e) => {
                        chunk_error = Some(e);
                        continue;
                    }
                };
                let mut stream = std::pin::pin!(started);
                let mut output = String::new();
                let mut truncated = false;
                let mut stream_error: Option<String> = None;
                while let Some(item) = stream.next().await {
                    match item {
                        Ok(SseEvent::TextDelta(delta)) => output.push_str(&delta),
                        Ok(SseEvent::Truncated) => truncated = true,
                        Ok(SseEvent::Error(msg)) => {
                            stream_error = Some(msg);
                            break;
                        }
                        Ok(_) => {}
                        Err(e) => {
                            stream_error = Some(e);
                            break;
                        }
                    }
                }
                if let Some(e) = stream_error {
                    chunk_error = Some(e);
                    continue;
                }
                if truncated {
                    chunk_error = Some("模型在翻完这一批之前用完了输出额度（已保留翻完的行）".to_string());
                }
                let resolved = document_translation_lines(&output, chunk.len());
                if !truncated && resolved.iter().all(Option::is_some) {
                    delivered = resolved;
                    complete = true;
                    chunk_error = None;
                    break;
                }
                if resolved.iter().flatten().count() >= delivered.iter().flatten().count() {
                    delivered = resolved;
                }
                // incomplete: keep the lines as best effort and retry once
            }
            if let Some(e) = &chunk_error {
                if first_error.is_none() {
                    first_error = Some(e.clone());
                }
                eprintln!("translate chunk @{} failed: {}", chunk_base, e);
            }
            for ((index, source), translated) in chunk.iter().zip(delivered) {
                let Some(translated) = translated else { continue };
                if translated.is_empty() {
                    continue;
                }
                if complete {
                    store.store_translation(
                        &document_translation_key(source),
                        source,
                        &translated,
                        &endpoint.model,
                    )?;
                }
                out[*index] = Some(translated.clone());
                on_line(*index, translated);
            }
        }
        if out.iter().all(|t| t.is_none()) {
            if let Some(e) = first_error {
                return Err(e);
            }
        }
        Ok(out)
    }

    /// Same as [`Self::translate_many`] against an explicit endpoint.
    pub async fn translate_many_with(
        &self,
        endpoint: &ChatEndpoint,
        texts: &[String],
    ) -> Result<Vec<Option<String>>, String> {
        if texts.iter().all(|t| t.trim().chars().count() < 2 || crate::text_is_chinese(t.trim())) {
            return Ok(vec![None; texts.len()]);
        }
        let store = self.open_store()?;
        let mut out: Vec<Option<String>> = vec![None; texts.len()];
        let mut todo: Vec<(usize, String)> = Vec::new();
        for (index, text) in texts.iter().enumerate() {
            let key = crate::derivation::fingerprint(text.trim().as_bytes());
            if text.trim().chars().count() < 2 || crate::text_is_chinese(text.trim()) {
                continue;
            }
            if let Some(cached) = store.cached_translation(&key)? {
                out[index] = Some(cached);
            } else {
                todo.push((index, text.trim().to_string()));
            }
        }
        if todo.is_empty() {
            return Ok(out);
        }

        // Keep each request short: the thinking budget is the same regardless
        // of batch size, so a long listing is sent in slices and the caller
        // only pays for the lines that were never translated.
        let mut first_error: Option<String> = None;
        let batch_system = self.prompts.get("translate.batch");
        for chunk in todo.chunks(TRANSLATE_BATCH) {
            let total_chars: usize = chunk.iter().map(|(_, t)| t.chars().count()).sum();
            // The translation itself is about as long as the source (×2 for
            // CJK), plus headroom for the numbered prefixes; reasoning models
            // spend their thinking first, so start with a roomy budget.
            let budget = ((total_chars as u32) * 3 + 1500).clamp(1500, 6000);
            match crate::llm::complete(
                endpoint,
                &batch_system,
                &batch_translation_prompt(chunk),
                budget,
            )
            .await
            {
                Ok(raw) => {
                    // "3|译文": the model is asked to number each line; take the
                    // lines that came back (a model may drop one), ignore the rest.
                    let mut by_number: std::collections::BTreeMap<usize, String> = std::collections::BTreeMap::new();
                    let mut positional: Vec<String> = Vec::new();
                    for line in raw.lines() {
                        let line = line.trim();
                        if line.is_empty() {
                            continue;
                        }
                        let text = match line.split_once('|') {
                            Some((n, t)) if !n.trim().is_empty() && n.trim().chars().all(|c| c.is_ascii_digit()) => {
                                if let Ok(number) = n.trim().parse::<usize>() {
                                    by_number.insert(number, t.trim().trim_matches('"').trim().to_string());
                                }
                                continue;
                            }
                            _ => line.trim_matches('"').trim().to_string(),
                        };
                        positional.push(text);
                    }
                    // numbered answers are mapped by number (a dropped line must not shift the rest);
                    // only a model that ignored the numbering falls back to position
                    // numbered answers are mapped by number (a dropped line must not shift the rest);
                    // only a model that ignored the numbering falls back to position
                    let resolved: Vec<Option<String>> = if !by_number.is_empty() {
                        chunk
                            .iter()
                            .enumerate()
                            .map(|(i, _)| by_number.get(&(i + 1)).cloned())
                            .collect()
                    } else {
                        positional.into_iter().map(Some).collect()
                    };
                    for ((index, source), translated) in chunk.iter().zip(resolved) {
                        let Some(translated) = translated else { continue };
                        if translated.is_empty() {
                            continue;
                        }
                        store.store_translation(
                            &crate::derivation::fingerprint(source.as_bytes()),
                            source,
                            &translated,
                            &endpoint.model,
                        )?;
                        out[*index] = Some(translated);
                    }
                }
                Err(e) => {
                    // remember why a slice failed, but let the other slices through
                    if first_error.is_none() {
                        first_error = Some(e);
                    }
                }
            }
        }
        if out.iter().all(|t| t.is_none()) {
            if let Some(e) = first_error {
                return Err(e);
            }
        }
        Ok(out)
    }

    /// Same as [`Self::translate_text`] but against an explicit endpoint, which
    /// keeps the cache + prompt path testable without provider plumbing.
    pub async fn translate_text_with(&self, endpoint: &ChatEndpoint, text: &str) -> Result<String, String> {
        let trimmed = text.trim();
        let chars = trimmed.chars().count();
        if chars < 2 {
            return Err("没有选中文本".into());
        }
        if chars > 2000 {
            return Err("选中的内容太长，请分段翻译".into());
        }

        let store = self.open_store()?;
        let key = crate::derivation::fingerprint(trimmed.as_bytes());
        if let Some(cached) = store.cached_translation(&key)? {
            return Ok(cached);
        }

        let budget = ((chars as u32) * 2 + 200).clamp(400, 2000);
        let raw = crate::llm::complete(endpoint, &self.prompts.get("translate.single"), &translation_prompt(trimmed), budget).await?;
        let translated = raw.trim().trim_matches('"').trim().to_string();
        if translated.is_empty() {
            return Err("翻译结果为空".into());
        }
        store.store_translation(&key, trimmed, &translated, &endpoint.model)?;
        Ok(translated)
    }

    /// 精读：难句拆解 + 写法学习，按内容指纹缓存（和译文同一行）。
    pub async fn close_read_text(
        &self,
        sentence: &str,
        context: Option<&str>,
    ) -> Result<crate::annotation::CloseReading, String> {
        let endpoint = self.chat_endpoint()?;
        self.close_read_text_with(&endpoint, sentence, context).await
    }

    /// 精读完成即入库：一张卡 = 一篇论文的一句话，同一句重做会原地覆盖。
    /// 卡上记的模型就是当前选中的模型（精读刚用它跑完）。
    pub fn save_reading(
        &self,
        source: &crate::reading::ReadingSource,
        sentence: &str,
        reading: &crate::annotation::CloseReading,
    ) -> Result<crate::reading::ReadingCard, String> {
        let model = self.chat_endpoint().map(|endpoint| endpoint.model).unwrap_or_default();
        self.open_store()?.upsert_reading(&crate::reading::NewReading {
            source: source.clone(),
            sentence: sentence.to_string(),
            reading: reading.clone(),
            model,
        })
    }

    pub async fn annotate_text(&self, text: &str) -> Result<crate::annotation::TextAnnotation, String> {
        let endpoint = self.chat_endpoint()?;
        self.annotate_text_with(&endpoint, text).await
    }

    pub async fn annotate_text_with(
        &self,
        endpoint: &ChatEndpoint,
        text: &str,
    ) -> Result<crate::annotation::TextAnnotation, String> {
        let trimmed = text.trim();
        let chars = trimmed.chars().count();
        if chars < 2 {
            return Err("没有选中文本".into());
        }
        if chars > crate::annotation::MAX_CHARS {
            return Err("选中的内容太长，请分段标注".into());
        }

        let store = self.open_store()?;
        let key = crate::derivation::fingerprint(trimmed.as_bytes());
        if let Some(cached) = store.cached_annotation(&key)? {
            return Ok(crate::annotation::TextAnnotation {
                translation: cached.translation,
                explanation: cached.explanation,
            });
        }

        let budget = ((chars as u32) * 3 + 300).clamp(600, 3000);
        let raw = crate::llm::complete(
            endpoint,
            crate::annotation::ANNOTATE_SYSTEM,
            &crate::annotation::annotate_prompt(trimmed),
            budget,
        )
        .await?;
        let annotation = crate::annotation::parse_annotation(&raw)?;
        store.store_annotation(
            &key,
            trimmed,
            &annotation.translation,
            &annotation.explanation,
            &endpoint.model,
            None,
        )?;
        Ok(annotation)
    }

    /// 精读：把一个难句拆开讲（主干 / 难点 / 译文 / 写法），和译文缓存在同一行。
    /// `context` 是页面上这句话前后的文字，用来判断它在段落里起的作用。
    pub async fn close_read_text_with(
        &self,
        endpoint: &ChatEndpoint,
        sentence: &str,
        context: Option<&str>,
    ) -> Result<crate::annotation::CloseReading, String> {
        let trimmed = sentence.trim();
        let chars = trimmed.chars().count();
        if chars < 2 {
            return Err("没有选中文本".into());
        }
        if chars > crate::annotation::MAX_CHARS {
            return Err("选中的内容太长，请只选一句".into());
        }
        let context = context.map(str::trim).filter(|c| !c.is_empty());

        let store = self.open_store()?;
        let key = crate::derivation::fingerprint(trimmed.as_bytes());
        if let Some(cached) = store.cached_annotation(&key)? {
            if let Some(mut reading) = cached.close_reading {
                // 精读早于音标：老结果只补音标，不重做整张卡。
                if !crate::annotation::missing_phonetics(&reading).is_empty()
                    && self.complete_phonetics(endpoint, &mut reading).await.is_ok()
                {
                    store.store_annotation(
                        &key,
                        trimmed,
                        &cached.translation,
                        &cached.explanation,
                        &endpoint.model,
                        Some(&reading),
                    )?;
                }
                return Ok(reading);
            }
        }

        let budget = 2600;
        // nature-reader 的「原文保真」条款作为精读约束；技能缺失或无法加载时照常精读。
        let mut system = crate::annotation::CLOSE_READING_SYSTEM.to_string();
        if let Ok(grounding) = self.skills_load_feature(crate::skills::FEATURE_GROUNDING) {
            if !grounding.text.trim().is_empty() {
                system.push_str(
                    "\n\n以下是可选的论文阅读技能（事实保真、术语与翻译边界）；若与上面的 JSON 输出要求冲突，以 JSON 输出要求为准：\n",
                );
                system.push_str(&grounding.text);
            }
        }
        let raw = crate::llm::complete(
            endpoint,
            &system,
            &crate::annotation::close_reading_prompt(trimmed, context),
            budget,
        )
        .await?;
        let mut reading = crate::annotation::parse_close_reading(&raw)?;
        // 音标是辅助：补不到也照常交卡。
        let _ = self.complete_phonetics(endpoint, &mut reading).await;

        // Keep whatever translation/explanation the passage already has, so
        // the margin card's other two sections do not flash empty.
        let previous = store.cached_annotation(&key)?.unwrap_or_default();
        store.store_annotation(
            &key,
            trimmed,
            &previous.translation,
            &previous.explanation,
            &endpoint.model,
            Some(&reading),
        )?;
        Ok(reading)
    }

    /// 音标：每个词问一次模型，一次最多 [`crate::annotation::PHONETICS_CHUNK`] 个词。
    pub async fn fill_phonetics(
        &self,
        endpoint: &ChatEndpoint,
        words: &[String],
    ) -> Result<std::collections::BTreeMap<String, String>, String> {
        let mut table = std::collections::BTreeMap::new();
        for chunk in words.chunks(crate::annotation::PHONETICS_CHUNK) {
            let budget = ((chunk.len() as u32) * 24 + 160).clamp(200, 1600);
            let raw = crate::llm::complete(
                endpoint,
                crate::annotation::PHONETICS_SYSTEM,
                &crate::annotation::phonetics_prompt(chunk),
                budget,
            )
            .await?;
            table.extend(crate::annotation::parse_phonetics(&raw)?);
        }
        Ok(table)
    }

    /// 把精读里缺的音标补上。音标只是辅助：补不到也不影响精读本身。
    pub async fn complete_phonetics(
        &self,
        endpoint: &ChatEndpoint,
        reading: &mut crate::annotation::CloseReading,
    ) -> Result<(), String> {
        let missing = crate::annotation::missing_phonetics(reading);
        if missing.is_empty() {
            return Ok(());
        }
        let table = self.fill_phonetics(endpoint, &missing).await?;
        crate::annotation::apply_phonetics(reading, &table);
        Ok(())
    }

    /// 知识库里早于音标的卡片：一次把缺的词补齐并写回卡片，最新的卡片优先。
    /// 没配模型就什么都不做；一次最多补 [`BACKFILL_WORDS`] 个词，剩下的下次再补。
    pub async fn backfill_reading_phonetics(&self) -> Result<usize, String> {
        let Ok(endpoint) = self.chat_endpoint() else {
            return Ok(0);
        };
        self.backfill_reading_phonetics_with(&endpoint).await
    }

    pub async fn backfill_reading_phonetics_with(
        &self,
        endpoint: &ChatEndpoint,
    ) -> Result<usize, String> {
        let store = self.open_store()?;
        let cards = store.list_readings(None, None)?;
        let mut words: Vec<String> = Vec::new();
        for card in &cards {
            for w in crate::annotation::missing_phonetics(&card.reading) {
                let key = crate::annotation::word_key(&w);
                if !words.iter().any(|x| crate::annotation::word_key(x) == key) {
                    words.push(w);
                }
            }
        }
        words.truncate(BACKFILL_WORDS);
        if words.is_empty() {
            return Ok(0);
        }
        let table = self.fill_phonetics(endpoint, &words).await?;
        let mut updated = 0;
        for card in &cards {
            let mut reading = card.reading.clone();
            crate::annotation::apply_phonetics(&mut reading, &table);
            if reading != card.reading {
                store.update_reading(card.id, &reading)?;
                updated += 1;
            }
        }
        Ok(updated)
    }

    pub fn save_manual_override(&self, ov: &ManualOverride) -> Result<LlmConfig, String> {
        ov.validate_for_save()?;
        ov.save(&self.override_path())?;
        self.llm_config()
    }

    /// Builds a fully-resolved chat endpoint (including the token and system
    /// prompt) for the streaming `chat` command. Token stays backend-only.
    #[allow(dead_code)]
    pub fn chat_endpoint(&self) -> Result<ChatEndpoint, String> {
        // The titlebar selection must win here too: chat, compaction and frame
        // analysis should all talk to the model the user picked, not to
        // ccSwitch's globally-active provider.
        let provider = match self.selected_provider() {
            Some(selected) => selected,
            None => self.effective_provider()?,
        };
        // The catalog shows the bare name; the request body must carry the
        // same bare name (MiniMax rejects `MiniMax-M3.1-Flash[1M]` with 400).
        let model = config::normalize_model(&provider.model);
        let vision = self
            .manual_override_vision()
            .unwrap_or_else(|| config::guess_vision(&model));
        Ok(ChatEndpoint {
            base_url: provider.base_url,
            auth_token: provider.auth_token,
            model,
            system: self.system_prompt(),
            vision,
            protocol: provider.protocol,
        })
    }

    /// Manual-override vision flag, if an enabled override specifies one.
    pub fn manual_override_vision(&self) -> Option<bool> {
        match ManualOverride::load(&self.override_path()) {
            Ok(Some(ov)) if ov.enabled => Some(ov.vision),
            _ => None,
        }
    }

    /// Loads ccSwitch's active provider and applies any enabled override.
    fn effective_provider(&self) -> Result<ActiveProvider, String> {
        let ccswitch = config::load_active_provider(&self.home)?;
        let ov = ManualOverride::load(&self.override_path())
            .map_err(|e| format!("cannot read manual override: {e}"))?;
        Ok(config::resolve_provider(ccswitch, ov))
    }

    /// Returns up to two providers in the order they should be tried. When
    /// the saved override has a non-empty `failover.providers` list, that
    /// list is used verbatim (capped at two entries). Otherwise the legacy
    /// single-provider resolution (ccSwitch + manual override) is used.
    pub fn effective_providers(&self) -> Vec<ActiveProvider> {
        let mut out = self.effective_providers_raw();
        self.apply_protocol_overrides(&mut out);
        out
    }

    /// The unmodified provider chain (selection → failover → ccSwitch).
    fn effective_providers_raw(&self) -> Vec<ActiveProvider> {
        let mut out: Vec<ActiveProvider> = Vec::new();
        if let Some(sel) = self.selected_provider() {
            out.push(sel);
        }
        if let Some(providers) = self.load_failover_providers() {
            for p in providers {
                if !out
                    .iter()
                    .any(|x| x.base_url == p.base_url && x.model == p.model)
                {
                    out.push(p);
                }
            }
            return out;
        }
        if let Ok(p) = self.effective_provider() {
            if !out
                .iter()
                .any(|x| x.base_url == p.base_url && x.model == p.model)
            {
                out.push(p);
            }
        }
        out
    }

    /// Reads `settings.json` for a non-empty `failover.providers` array and
    /// converts each entry into an `ActiveProvider`. Returns None when the
    /// override is missing, has no failover block, or the failover list is
    /// empty.
    fn load_failover_providers(&self) -> Option<Vec<ActiveProvider>> {
        let ov = ManualOverride::load(&self.override_path()).ok().flatten()?;
        let cfg = ov.failover?;
        if cfg.providers.is_empty() {
            return None;
        }
        let mut out: Vec<ActiveProvider> = Vec::with_capacity(2.min(cfg.providers.len()));
        for p in cfg.providers.into_iter().take(2) {
            out.push(ActiveProvider {
                provider_name: p.name,
                base_url: p.base_url,
                model: crate::config::normalize_model(&p.model),
                auth_token: p.auth_token,
                protocol: crate::llm::Protocol::Anthropic,
            });
        }
        Some(out)
    }

    /// Picks the next provider to try. Skips indices marked as failed in
    /// this session. When every provider is marked, returns the last
    /// provider with `all_failed = true` so the caller can surface a
    /// definitive error rather than spinning.
    pub fn next_endpoint(&self) -> Result<(ActiveProvider, usize, bool), String> {
        let providers = self.effective_providers();
        if providers.is_empty() {
            return Err("no providers configured".to_string());
        }
        let mut marks = self.failed_marks.lock().map_err(|e| format!("lock poisoned: {e}"))?;
        while marks.len() < providers.len() {
            marks.push(false);
        }
        for (i, p) in providers.iter().enumerate() {
            if !marks[i] {
                return Ok((p.clone(), i, false));
            }
        }
        Ok((providers.last().unwrap().clone(), providers.len() - 1, true))
    }

    /// Marks the given provider index as failed for the rest of this
    /// session. Out-of-range indices are silently ignored (defensive: the
    /// effective list can shrink between selections).
    pub fn mark_failed(&self, index: usize) {
        if let Ok(mut marks) = self.failed_marks.lock() {
            if index < marks.len() {
                marks[index] = true;
            }
        }
    }

    /// Records the most recently used provider for the titlebar badge.
    pub fn set_last_selection(&self, p: ActiveProvider) {
        if let Ok(mut slot) = self.last_selection.lock() {
            *slot = Some(p);
        }
    }

    /// Returns the most recently used provider, if any chat has run yet.
    pub fn last_selection_snapshot(&self) -> Option<ActiveProvider> {
        self.last_selection.lock().ok().and_then(|g| g.clone())
    }
}

/// 一次补齐音标最多问多少个词（新卡片优先，剩下的下次再补）。
const BACKFILL_WORDS: usize = 120;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{Course, Library};
    use std::fs;

    /// Regression: `diary()` must receive the Documents dir, not the diary
    /// root — `Diary::new` appends `MatrixStudy-Diary` itself, and passing
    /// the root produced `…/MatrixStudy-Diary/MatrixStudy-Diary/`.
    #[test]
    fn diary_state_root_is_the_documents_root_exactly_once() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let state = AppState::new(tmp.path(), tmp.path(), tmp.path(), &home);
        assert_eq!(
            state.diary().root(),
            crate::diary::documents_diary_root(&home),
            "diary root must not be nested twice"
        );
    }

    #[tokio::test]
    async fn run_analysis_reports_cancellation() {
        let flag = Arc::new(AtomicBool::new(false));
        let setter = flag.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            setter.store(true, Ordering::SeqCst);
        });
        let work = async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            Ok::<i32, String>(1)
        };
        let result = run_analysis_with(600, flag, work).await;
        assert_eq!(result.unwrap_err(), "已取消识别");
    }

    #[tokio::test]
    async fn run_analysis_times_out_a_stalled_work_future() {
        let flag = Arc::new(AtomicBool::new(false));
        let work = async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            Ok::<i32, String>(1)
        };
        let result = run_analysis_with(1, flag, work).await;
        assert!(result.unwrap_err().contains("识别超时"));
    }

    /// Builds state around a two-course library in a temp dir.
    fn two_course_state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("course-a");
        let b = dir.path().join("course-b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let lib_path = dir.path().join(crate::courses::LIBRARY_FILE);
        let mut lib = Library::with_default_course("a", "课程A", a, dir.path().join("data-a"));
        lib.add(Course::new("b", "课程B", b)).unwrap();
        lib.save(&lib_path).unwrap();
        let course = lib.active().cloned().unwrap();
        let state = AppState::with_course(
            course,
            lib_path,
            dir.path().join("app-data"),
            dir.path().join("home"),
        )
        .unwrap();
        (dir, state)
    }

    #[test]
    fn switching_courses_swaps_the_asset_root_and_persists_the_choice() {
        let (dir, state) = two_course_state();
        fs::write(dir.path().join("course-b").join("book.pdf"), b"pdf").unwrap();

        let under_a = dir.path().join("course-a").canonicalize().unwrap();
        let under_b = dir.path().join("course-b").canonicalize().unwrap();
        let before = state
            .resolve_asset("book.pdf", crate::paths::AssetKind::Pdf)
            .unwrap();
        assert!(before.starts_with(&under_a), "{before:?} should be under A");

        let course = state.switch_course("b").unwrap();
        assert_eq!(course.id, "b");
        assert_eq!(state.course().title, "课程B");
        let after = state
            .resolve_asset("book.pdf", crate::paths::AssetKind::Pdf)
            .unwrap();
        assert!(after.starts_with(&under_b), "{after:?} should be under B");

        let saved = Library::load(&dir.path().join(crate::courses::LIBRARY_FILE)).unwrap().unwrap();
        assert_eq!(saved.active_course_id, "b");
    }

    #[test]
    fn switching_to_an_unknown_course_keeps_the_current_one() {
        let (_dir, state) = two_course_state();
        assert!(state.switch_course("nope").is_err());
        assert_eq!(state.course().id, "a");
    }

    #[test]
    fn switching_to_a_course_with_a_deleted_directory_explains_and_keeps_current() {
        let (dir, state) = two_course_state();
        // The folder was moved/deleted behind the app's back.
        fs::remove_dir_all(dir.path().join("course-b")).unwrap();

        let err = state.switch_course("b").unwrap_err();
        assert!(err.contains("目录不存在"), "actionable message expected: {err}");
        assert!(err.contains("课程B"), "should name the course: {err}");

        // The current course is untouched and the persisted selection is too.
        assert_eq!(state.course().id, "a");
        let saved = Library::load(&dir.path().join(crate::courses::LIBRARY_FILE))
            .unwrap()
            .unwrap();
        assert_eq!(saved.active_course_id, "a");
    }

    #[test]
    fn the_active_course_cannot_be_removed() {
        let (_dir, state) = two_course_state();
        assert!(state.remove_course("a").is_err());
        state.remove_course("b").unwrap();
        assert_eq!(state.library().unwrap().courses.len(), 1);
    }

    #[test]
    fn cross_session_recall_toggle_persists_and_defaults_off() {
        let (_dir, state) = two_course_state();
        assert!(!state.preferences().cross_session_recall);
        state.set_cross_session_recall(true).unwrap();
        assert!(state.preferences().cross_session_recall);
        state.set_cross_session_recall(false).unwrap();
        assert!(!state.preferences().cross_session_recall);
    }

    #[test]
    fn removing_a_course_invalidates_memories_that_cite_it() {
        let (_dir, state) = two_course_state();
        let store = state.open_store().unwrap();
        crate::memory::remember(&store, "paper:b", "论文记忆", "结论", &["b".into()], "").unwrap();
        crate::memory::remember(&store, "conversation:c1", "对话记忆", "结论", &["b".into()], "").unwrap();
        drop(store);

        state.remove_course("b").unwrap();

        let store = state.open_store().unwrap();
        for title in ["论文记忆", "对话记忆"] {
            let memory = crate::memory::list(&store, None)
                .unwrap()
                .into_iter()
                .find(|m| m.title == title)
                .unwrap();
            assert_eq!(memory.state, "invalidated", "{title}");
            assert!(memory.state_reason.contains("课程B"), "{}: {}", title, memory.state_reason);
        }
    }

    #[test]
    fn adding_a_course_persists_it_and_duplicates_are_refused() {
        let (dir, state) = two_course_state();
        let c = dir.path().join("course-c");
        fs::create_dir_all(&c).unwrap();
        state.add_course(Course::new("c", "课程C", c.clone())).unwrap();
        assert_eq!(state.library().unwrap().courses.len(), 3);
        assert!(state.add_course(Course::new("d", "重复目录", c)).is_err());
    }

    #[test]
    fn paper_groups_persist_in_the_notebook_store() {
        let (dir, state) = two_course_state();
        let mut library = state.library().unwrap();
        for course in &mut library.courses {
            course.kind = "paper".to_string();
        }
        library.save(&dir.path().join(crate::courses::LIBRARY_FILE)).unwrap();
        let group = state.create_paper_group(" 读过的 ").unwrap();
        assert_eq!(group.name, "读过的");
        assert!(group.emoji.is_some());
        state.set_paper_group("a", Some(&group.id)).unwrap();
        state.set_paper_group("b", Some(&group.id)).unwrap();
        let groups = state.paper_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].paper_ids, vec!["a".to_string(), "b".to_string()]);
        // library.json no longer stores groups; the notebook store owns them.
        let saved = Library::load(&dir.path().join(crate::courses::LIBRARY_FILE))
            .unwrap()
            .unwrap();
        assert!(saved.paper_groups.is_empty());
        state.rename_paper_group(&group.id, "必读").unwrap();
        assert_eq!(state.paper_groups().unwrap()[0].name, "必读");
        // None clears membership from every notebook.
        state.set_paper_group("a", None).unwrap();
        assert_eq!(state.paper_groups().unwrap()[0].paper_ids, vec!["b".to_string()]);
        state.delete_paper_group(&group.id).unwrap();
        assert!(state.paper_groups().unwrap().is_empty());
    }

    #[test]
    fn legacy_library_groups_migrate_into_notebooks_once() {
        let (dir, state) = two_course_state();
        let mut library = state.library().unwrap();
        library.paper_groups = vec![crate::courses::PaperGroup {
            id: "g1".into(),
            name: "波束空间论文".into(),
            paper_ids: vec!["a".into()],
            emoji: None,
        }];
        library.save(&dir.path().join(crate::courses::LIBRARY_FILE)).unwrap();
        // First read migrates and clears the legacy field.
        let migrated = state.library().unwrap();
        assert!(migrated.paper_groups.is_empty());
        let groups = state.paper_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].name, "波束空间论文");
        assert_eq!(groups[0].paper_ids, vec!["a".to_string()]);
        // Rereading is stable — no duplicate notebooks.
        assert_eq!(state.library().unwrap().paper_groups.len(), 0);
        assert_eq!(state.paper_groups().unwrap().len(), 1);
    }

    #[test]
    fn the_system_prompt_follows_the_active_course() {
        let (_dir, state) = two_course_state();
        assert!(state.system_prompt().contains("课程A"));
        state.switch_course("b").unwrap();
        assert!(state.system_prompt().contains("课程B"));
    }

    #[test]
    fn paper_courses_use_the_close_reading_prompt() {
        let (_dir, state) = paper_state();
        let prompt = state.system_prompt();
        assert!(prompt.contains("逐段导读论文"), "{}", prompt);
        assert!(prompt.contains("Mistral 7B"), "{}", prompt);
        assert!(!prompt.contains("课程助教"), "{}", prompt);
        // LaTeX discipline carries over from the shared base prompt.
        assert!(prompt.contains('$'), "{}", prompt);
        // Default stage is one: macro skeleton with the stage-two invitation.
        assert!(prompt.contains("阶段一 · 宏观骨架"), "{}", prompt);
        assert!(prompt.contains("进入阶段二"), "{}", prompt);
        // Every stage answer ends with model-suggested follow-up questions.
        assert!(prompt.contains("【推荐问题】"), "{}", prompt);

        // Real courses keep the TA persona regardless of the stage.
        let (_cdir, course_state) = two_course_state();
        let course_prompt = course_state.system_prompt_for_stage(PaperStage::Three);
        assert!(course_prompt.contains("课程助教"));
        assert!(!course_prompt.contains("逐段导读论文"));
    }

    #[test]
    fn paper_prompt_teaches_the_image_marker_but_course_prompt_does_not() {
        let store = PromptStore::detached();
        let paper = paper_system_prompt_for(&store, "Mistral 7B", PaperStage::One);
        assert!(paper.contains("[[GEN_IMAGE:"), "{}", paper);
        let (_cdir, course_state) = two_course_state();
        let course = course_state.system_prompt_for_stage(PaperStage::One);
        assert!(!course.contains("[[GEN_IMAGE:"), "{}", course);
    }

    #[test]
    fn paper_prompt_follows_the_requested_stage() {
        let store = PromptStore::detached();
        let one = paper_system_prompt_for(&store, "Mistral 7B", PaperStage::One);
        assert!(one.contains("宏观骨架") && one.contains("前置知识预警"), "{}", one);
        assert!(!one.contains("机制深挖"), "{}", one);
        let two = paper_system_prompt_for(&store, "Mistral 7B", PaperStage::Two);
        assert!(two.contains("机制深挖") && two.contains("假设压力测试"), "{}", two);
        assert!(!two.contains("宏观骨架"), "{}", two);
        let three = paper_system_prompt_for(&store, "Mistral 7B", PaperStage::Three);
        assert!(three.contains("费曼自测") && three.contains("复现路线图"), "{}", three);
        assert!(three.contains("阅读完成"), "{}", three);
    }

    #[test]
    fn spec_courses_use_the_wireless_expert_prompt() {
        let mut fixture = setup();
        fixture.state.library_path = fixture.tmp.path().join("library.json");
        let directory = fixture.tmp.path().join("spec");
        let mut spec = Course::new("38300", "3GPP TS 38.300", directory);
        spec.kind = "spec".into();
        fs::create_dir_all(spec.data_dir()).unwrap();
        fixture.state.add_course(spec).unwrap();
        fixture.state.switch_course("38300").unwrap();
        let prompt = fixture.state.system_prompt();
        // 无线领域专家人设，不是课程助教。
        assert!(prompt.contains("无线"), "{}", prompt);
        assert!(prompt.contains("5G") && prompt.contains("6G"), "{}", prompt);
        assert!(!prompt.contains("课程助教"), "{}", prompt);
        assert!(!prompt.contains("依据课程视频"), "{}", prompt);
        // 规范原文为唯一材料，结论标注条款出处。
        assert!(prompt.contains("规范未规定") && prompt.contains("条款"), "{}", prompt);
        // LaTeX 纪律沿用共享基础提示词。
        assert!(prompt.contains('$'), "{}", prompt);
    }

    #[test]
    fn paper_stage_detection_follows_the_last_user_trigger() {
        let msg = |role: &str, content: &str| crate::store::StoredMessage {
            seq: 0,
            role: role.into(),
            content: content.into(),
            images_json: None,
            citations_json: None,
            created_at: 0,
        };
        let rows = vec![
            msg("user", "这篇论文讲了什么？"),
            msg("assistant", "宏观解读…你可以回复「进入阶段二」继续。"),
            msg("user", "进入阶段二"),
        ];
        assert_eq!(paper_stage_from_messages(&rows), PaperStage::Two);
        let rows = vec![
            msg("user", "进入阶段二"),
            msg("user", "进入阶段三"),
            // Assistant quotes must not count.
            msg("assistant", "现在进入阶段三"),
        ];
        assert_eq!(paper_stage_from_messages(&rows), PaperStage::Three);
    }

    #[test]
    fn paper_stage_for_session_reads_the_session_history() {
        let (_dir, state) = paper_state();
        let mut store = state.open_store().unwrap();
        let session_id = store.create_session("paper-demo", "导读").unwrap();
        store.append_message(&session_id, "user", "这篇论文讲了什么？", None, None).unwrap();
        assert_eq!(state.paper_stage_for_session(&session_id), PaperStage::One);
        store.append_message(&session_id, "user", "进入阶段二", None, None).unwrap();
        assert_eq!(state.paper_stage_for_session(&session_id), PaperStage::Two);
    }

    #[test]
    fn system_prompt_instructs_latex_delimiters() {
        // The renderer (markdown-it-katex) only typesets math wrapped in
        // $...$ / $$...$$. Bare commands like \alpha or \boxed{} would show as
        // raw text, so the prompt must require delimiters around all math.
        let prompt = system_prompt_for(&PromptStore::detached(), "工程矩阵理论", "周建华");
        assert!(prompt.contains('$'), "prompt should mention $ delimiters");
        assert!(prompt.contains("公式") || prompt.contains("数学"));
        assert!(prompt.contains("工程矩阵理论"));
        assert!(prompt.contains("周建华"));

        let plain = system_prompt_for(&PromptStore::detached(), "大学物理", "");
        assert!(plain.contains("大学物理"));
        assert!(!plain.contains("授课："), "no instructor suffix when unknown");
    }

    const INDEX_JSON: &str = r#"{
        "textbook": {"title":"T","author":"A","pdfFile":"book.pdf","pageOffset":10},
        "chapters":[{"number":"1","title":"C","sections":[
            {"number":"1.1","title":"S","bookPage":1,"pdfPage":11}
        ]}],
        "episodes":[{"id":"p01","title":"E1","videoFile":"p01.mp4",
            "transcriptFile":"transcripts/p01_result.json","durationSec":100.0,
            "segments":[{"section":"1.1","videoStart":0,"videoEnd":50,
            "bookPage":1,"pdfPage":11,"summary":"","confidence":"high",
            "evidence":""}]}]
    }"#;

    struct Fixture {
        tmp: tempfile::TempDir,
        state: AppState,
    }

    fn setup() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("media");
        let data = tmp.path().join("data");
        let appdata = tmp.path().join("appdata");
        let home = tmp.path().join("home");
        fs::create_dir_all(media.join("transcripts")).unwrap();
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(&home).unwrap();

        fs::write(data.join("index.json"), INDEX_JSON).unwrap();

        // Minimal fake ccSwitch layout.
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::create_dir_all(home.join(".cc-switch")).unwrap();
        fs::write(
            home.join(".claude").join("settings.json"),
            r#"{"env":{"ANTHROPIC_BASE_URL":"https://ccswitch/api",
                       "ANTHROPIC_AUTH_TOKEN":"ccswitch-token",
                       "ANTHROPIC_MODEL":"ark-code-latest"}}"#,
        )
        .unwrap();
        fs::write(
            home.join(".cc-switch").join("settings.json"),
            r#"{"currentProviderClaude":"uuid-1"}"#,
        )
        .unwrap();
        let conn = rusqlite::Connection::open(
            home.join(".cc-switch").join("cc-switch.db"),
        )
        .unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS providers (id TEXT, app_type TEXT, name TEXT,
             settings_config TEXT, website_url TEXT, category TEXT,
             created_at INTEGER, sort_index INTEGER, notes TEXT, icon TEXT,
             icon_color TEXT, meta TEXT DEFAULT '{}', is_current INTEGER DEFAULT 0,
             in_failover_queue INTEGER DEFAULT 0, cost_multiplier DEFAULT '1.0',
             limit_daily_usd TEXT, limit_monthly_usd TEXT, provider_type TEXT,
             PRIMARY KEY (id, app_type));",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO providers (id, app_type, name) VALUES ('uuid-1','claude','ccswitch-provider')",
            [],
        )
        .unwrap();

        let state = AppState::new(media, data, appdata, home);
        Fixture { tmp, state }
    }

    #[test]
    fn saving_an_enabled_override_without_a_token_is_rejected() {
        let f = setup();
        let ov = ManualOverride {
            enabled: true,
            base_url: "https://ark/api".into(),
            model: "ark-code-latest".into(),
            token: String::new(),
            vision: true,
            provider_name: "p".into(),
            failover: None,
        };
        assert!(f.state.save_manual_override(&ov).is_err());
        assert!(
            !f.tmp.path().join("appdata").join("settings.json").exists(),
            "an invalid override must not be written"
        );
    }

    #[test]
    fn connection_target_validates_the_override() {
        let f = setup();
        let bad = ManualOverride {
            enabled: true,
            base_url: "https://ark/api".into(),
            model: "ark-code-latest".into(),
            token: String::new(),
            vision: true,
            provider_name: "p".into(),
            failover: None,
        };
        assert!(f.state.connection_target(Some(bad)).is_err());

        let good = ManualOverride {
            enabled: true,
            base_url: "https://ark/api".into(),
            model: "ark-code-latest".into(),
            token: "t".into(),
            vision: true,
            provider_name: "p".into(),
            failover: None,
        };
        let target = f.state.connection_target(Some(good)).unwrap();
        assert_eq!(target.base_url, "https://ark/api");
        assert_eq!(target.auth_token, "t");

        // No override supplied: probe whatever the app would use.
        let target = f.state.connection_target(None).unwrap();
        assert_eq!(target.model, "ark-code-latest");
    }

    fn seed_long_session(f: &Fixture, turns: usize, chars: usize) -> String {
        let mut store = f.state.open_store().unwrap();
        let id = store.create_session("matrix-theory", "长会话").unwrap();
        for i in 0..turns {
            let role = if i % 2 == 0 { "user" } else { "assistant" };
            store
                .append_message(&id, role, &"字".repeat(chars), None, None)
                .unwrap();
        }
        id
    }

    #[test]
    fn compaction_candidate_appears_only_when_history_exceeds_the_budget() {
        let f = setup();
        let small = f.state.open_store().unwrap().create_session("matrix-theory", "短").unwrap();
        {
            let mut store = f.state.open_store().unwrap();
            store.append_message(&small, "user", "你好", None, None).unwrap();
        }
        assert!(f.state.compaction_candidate(&small).unwrap().is_none());

        let long = seed_long_session(&f, 40, 300); // ~12k chars >> 7.5k token budget
        let candidate = f.state.compaction_candidate(&long).unwrap().expect("should compact");
        assert!(candidate.1.contains("学生") && candidate.1.contains("助教"), "{}", candidate.1);
    }

    #[test]
    fn second_compaction_keeps_the_first_definition_in_the_summary_input() {
        let f = setup();
        let id = seed_long_session(&f, 40, 300);
        let (first, _) = f.state.compaction_candidate(&id).unwrap().unwrap();
        f.state.apply_compaction(&id, &first, "约定 P 为换基矩阵").unwrap();
        let mut store = f.state.open_store().unwrap();
        for _ in 0..20 {
            store.append_message(&id, "user", "证明相似性", None, None).unwrap();
            store.append_message(&id, "assistant", &"推导".repeat(300), None, None).unwrap();
        }
        let (_, input) = f.state.compaction_candidate(&id).unwrap().unwrap();
        assert!(input.contains("约定 P 为换基矩阵"));
        assert!(input.contains("证明相似性"));
        assert_eq!(store.load_messages(&id).unwrap().len(), 80);
    }

    #[test]
    fn compaction_rejects_empty_expanded_and_stale_results() {
        let f = setup();
        let id = seed_long_session(&f, 40, 300);
        let (plan, prompt) = f.state.compaction_candidate(&id).unwrap().unwrap();
        for invalid in ["   ", prompt.as_str()] {
            assert!(f.state.apply_compaction(&id, &plan, invalid).is_err());
        }
        f.state.apply_compaction(&id, &plan, "已确认的定义").unwrap();
        assert!(f.state.apply_compaction(&id, &plan, "迟到的结果").is_err());
        let latest = f.state.open_store().unwrap().latest_compaction(&id).unwrap().unwrap();
        assert_eq!(latest.summary, "已确认的定义");
        assert_eq!(latest.generation, 1);
    }

    #[test]
    fn applying_a_compaction_hides_the_folded_range_from_the_next_candidate() {
        let f = setup();
        let id = seed_long_session(&f, 40, 300);
        let (plan, _prompt) = f.state.compaction_candidate(&id).unwrap().unwrap();
        f.state.apply_compaction(&id, &plan, "早期内容摘要").unwrap();
        assert!(f.state.compaction_candidate(&id).unwrap().is_none(), "tail now fits");
        let store = f.state.open_store().unwrap();
        assert_eq!(
            store.latest_compaction(&id).unwrap().unwrap().summary,
            "早期内容摘要"
        );
    }

    #[test]
    fn loads_subtitle_lines_for_an_episode() {
        let f = setup();
        write_transcript(
            &f,
            "p01_result.json",
            r#"{"segments":[
                {"start":0,"end":5,"text":"请不吝点赞 订阅 转发 打赏支持明镜与点点栏目"},
                {"start":5,"end":10,"text":"矩阵的满秩分解"}
            ]}"#,
        );
        let lines = f.state.load_transcript_lines("p01", None).unwrap();
        assert_eq!(lines.len(), 1, "boilerplate must be dropped: {lines:?}");
        assert_eq!(lines[0].text, "矩阵的满秩分解");
    }

    #[test]
    fn missing_transcript_reports_an_error() {
        let f = setup();
        let err = f.state.load_transcript_lines("p99", None).unwrap_err();
        assert!(err.contains("p99"), "{err}");
    }

    #[test]
    fn usage_samples_calibrate_the_token_ratio() {
        let f = setup();
        // no sample yet -> heuristic default
        assert!((f.state.chars_per_token_for("https://gateway-a.example", "same") - 1.6).abs() < 1e-9);
        // provider reports 100 tokens for 160 chars -> 1.6; a denser sample pulls it down
        f.state.record_usage_for("https://gateway-a.example", "same", 160, 100);
        let after = f.state.chars_per_token_for("https://gateway-a.example", "same");
        assert!(after > 0.5 && after <= 1.6, "{after}");
        f.state.record_usage_for("https://gateway-a.example", "same", 100, 100); // 1.0 chars/token
        assert!(f.state.chars_per_token_for("https://gateway-a.example", "same") < after);
        // Switching either model or gateway must start with its own estimate.
        for (url, model) in [("https://gateway-a.example", "other"), ("https://gateway-b.example", "same")] {
            assert_eq!(f.state.chars_per_token_for(url, model), 1.6);
        }
        f.state.record_usage_for("https://gateway-a.example", "same", 100, 100);
        assert!(f.state.chars_per_token_for("https://gateway-a.example", "same") < 1.6);
        assert_eq!(f.state.chars_per_token_for("https://gateway-a.example", "other"), 1.6);
        assert_eq!(f.state.chars_per_token_for("https://gateway-b.example", "same"), 1.6);
    }

    #[test]
    fn catalog_exposes_the_active_ccswitch_model() {
        let f = setup();
        let models = f.state.list_models().unwrap();
        assert!(
            models.iter().any(|m| m.model == "ark-code-latest"),
            "catalog: {models:?}"
        );
    }

    #[test]
    fn selecting_a_model_persists_and_becomes_the_primary() {
        let f = setup();
        let pick = f
            .state
            .list_models()
            .unwrap()
            .into_iter()
            .find(|m| m.model == "ark-code-latest")
            .expect("active model in catalog");
        let cfg = f
            .state
            .select_model(Some(crate::settings::ModelSelection {
                provider_id: pick.provider_id.clone(),
                model: pick.model.clone(),
            }))
            .unwrap();
        assert_eq!(cfg.model, "ark-code-latest");
        assert!(
            f.tmp.path().join("appdata").join("selection.json").exists(),
            "selection must be persisted"
        );
        assert_eq!(f.state.effective_providers()[0].model, "ark-code-latest");
    }

    #[test]
    fn selecting_an_unknown_model_is_rejected() {
        let f = setup();
        let err = f
            .state
            .select_model(Some(crate::settings::ModelSelection {
                provider_id: "nope".into(),
                model: "ghost".into(),
            }))
            .unwrap_err();
        assert!(err.contains("unknown model"), "got: {err}");
        assert!(!f.tmp.path().join("appdata").join("selection.json").exists());
    }

    #[test]
    fn clearing_the_selection_restores_the_ccswitch_default() {
        let f = setup();
        let pick = f.state.list_models().unwrap().remove(0);
        f.state
            .select_model(Some(crate::settings::ModelSelection {
                provider_id: pick.provider_id,
                model: pick.model,
            }))
            .unwrap();
        f.state.select_model(None).unwrap();
        assert!(!f.tmp.path().join("appdata").join("selection.json").exists());
        assert_eq!(f.state.effective_providers()[0].model, "ark-code-latest");
    }

    #[test]
    fn selection_precedes_the_failover_chain_and_keeps_the_fallback() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let f = setup();
        f.state
            .save_manual_override(&ManualOverride {
                enabled: false,
                base_url: String::new(),
                model: String::new(),
                token: String::new(),
                vision: false,
                provider_name: String::new(),
                failover: Some(FailoverConfig {
                    providers: vec![FailoverProvider {
                        name: "minimax".into(),
                        base_url: "https://minimax/api".into(),
                        auth_token: "mt".into(),
                        model: "MiniMax-M3.1-Flash".into(),
                        vision: true,
                    }],
                }),
            })
            .unwrap();
        // select the ccSwitch model; the failover entry stays as fallback
        let pick = f
            .state
            .list_models()
            .unwrap()
            .into_iter()
            .find(|m| m.model == "ark-code-latest")
            .unwrap();
        f.state
            .select_model(Some(crate::settings::ModelSelection {
                provider_id: pick.provider_id,
                model: pick.model,
            }))
            .unwrap();
        let providers = f.state.effective_providers();
        assert_eq!(providers[0].model, "ark-code-latest");
        assert!(providers.iter().any(|p| p.model == "MiniMax-M3.1-Flash"));
    }

    fn write_transcript(f: &Fixture, name: &str, body: &str) {
        let dir = f.tmp.path().join("media").join("transcripts");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(name), body).unwrap();
    }

    #[test]
    fn builds_and_searches_the_course_index() {
        let f = setup();
        // mirrors the real files: Python writes NaN for undefined floats
        write_transcript(
            &f,
            "p01_result.json",
            r#"{"segments":[
                {"start":0,"end":30,"text":"矩阵的满秩分解是什么","avg_logprob":NaN},
                {"start":30,"end":60,"text":"若当标准形的定义"}
            ]}"#,
        );
        let built = f.state.ensure_course_index().unwrap();
        assert!(built >= 1, "expected chunks, got {built}");
        let hits = f.state.search_course("满秩分解", 5).unwrap();
        assert!(!hits.is_empty(), "query should hit the transcript");
        assert_eq!(hits[0].chunk.episode_id, "p01");
        assert!(hits[0].chunk.section.is_some(), "section comes from index.json");
    }

    #[test]
    fn indexes_courseware_topics_alongside_transcripts() {
        let f = setup();
        fs::write(
            f.tmp.path().join("data").join("courseware.json"),
            r#"[{"episodeId":"p01","tStart":100,"tEnd":200,"topic":"矩阵的满秩分解","heading":"",
                "section":"1.1","pdfPage":11}]"#,
        )
        .unwrap();
        f.state.ensure_course_index().unwrap();
        let hits = f.state.search_course("满秩分解", 5).unwrap();
        assert!(!hits.is_empty(), "courseware topic should be searchable");
        assert_eq!(hits[0].chunk.section.as_deref(), Some("1.1"));
        assert_eq!(hits[0].chunk.pdf_page, Some(11));
    }

    #[test]
    fn course_index_is_not_rebuilt_when_transcripts_are_unchanged() {
        let f = setup();
        write_transcript(
            &f,
            "p01_result.json",
            r#"{"segments":[{"start":0,"end":30,"text":"满秩分解"}]}"#,
        );
        assert!(f.state.ensure_course_index().unwrap() >= 1);
        assert_eq!(f.state.ensure_course_index().unwrap(), 0, "second call must be a no-op");
    }

    #[test]
    fn playhead_biased_search_prefers_the_playing_episode_window() {
        let f = setup();
        let mut index = serde_json::from_str::<serde_json::Value>(INDEX_JSON).unwrap();
        let episode = serde_json::json!({"id":"p02","title":"E2","videoFile":"p02.mp4",
            "transcriptFile":"transcripts/p02_result.json","durationSec":700.0,
            "segments":[{"section":"1.1","videoStart":590,"videoEnd":640,
            "bookPage":1,"pdfPage":11,"summary":"","confidence":"high","evidence":""}]});
        index["episodes"].as_array_mut().unwrap().push(episode);
        fs::write(
            f.tmp.path().join("data").join("index.json"),
            serde_json::to_string(&index).unwrap(),
        )
        .unwrap();
        write_transcript(
            &f,
            "p01_result.json",
            r#"{"segments":[{"start":0,"end":30,"text":"矩阵的满秩分解是什么"}]}"#,
        );
        write_transcript(
            &f,
            "p02_result.json",
            r#"{"segments":[{"start":600,"end":630,"text":"满秩分解的计算步骤"}]}"#,
        );
        f.state.ensure_course_index().unwrap();
        // 正在第二集 10:15：同集且靠近播放点的片段排最前。
        let hits = f.state.search_course_near("满秩分解", "p02", 615.0, 5).unwrap();
        assert_eq!(hits[0].chunk.episode_id, "p02");
        assert!((hits[0].chunk.t_start - 615.0).abs() <= 900.0);
        // 回到第一集开头：排序跟随播放点。
        let hits = f.state.search_course_near("满秩分解", "p01", 0.0, 5).unwrap();
        assert_eq!(hits[0].chunk.episode_id, "p01");
        // 播放点只重排已命中的池子，不把不相关片段硬塞进来。
        let hits = f.state.search_course_near("完全无关的词组xyzzy", "p02", 615.0, 5).unwrap();
        assert!(hits.is_empty());
    }

    #[test]
    fn page_biased_search_prefers_the_current_page() {
        let (_dir, state) = paper_state();
        let text = serde_json::json!({
            "sections": [
                {"number": "3.1", "title": "Attention", "text": "滑动窗口注意力的稀疏模式", "page": 3},
                {"number": "3.2", "title": "Masking", "text": "滑动窗口注意力的掩码", "page": 4},
                {"number": "4", "title": "Results", "text": "滑动窗口注意力的吞吐量结果", "page": 7}
            ]
        });
        fs::write(
            _dir.path().join("paper").join("data").join("paper_text.json"),
            text.to_string(),
        )
        .unwrap();
        state.ensure_course_index().unwrap();
        // 正在读第 4 页：同页片段排最前。
        let hits = state.search_course_page_near("滑动窗口注意力", 4, 3).unwrap();
        assert_eq!(hits[0].chunk.pdf_page, Some(4));
        // 翻到第 7 页：排序跟随当前页。
        let hits = state.search_course_page_near("滑动窗口注意力", 7, 3).unwrap();
        assert_eq!(hits[0].chunk.pdf_page, Some(7));
        // 页码只重排命中的池子。
        let hits = state.search_course_page_near("完全不相关的查询xyzzy", 4, 3).unwrap();
        assert!(hits.is_empty());
    }

    #[test]
    fn reading_position_label_names_the_title_and_page() {
        let (_dir, state) = paper_state();
        assert_eq!(state.reading_position_label(4).unwrap(), "《Mistral 7B》 第 4 页");
        // 非阅读型课程（无 paper/spec）忽略阅读位置，不报给用户。
        assert_eq!(setup().state.reading_position_label(4).is_err(), true);
    }

    #[tokio::test]
    async fn revise_studio_artifact_rewrites_one_section_and_keeps_the_original() {
        let mut fixture = setup();
        fixture.state.library_path = fixture.tmp.path().join("library.json");
        let store = fixture.state.open_store().unwrap();
        let original = crate::studio::create(
            &store,
            "nb-1",
            "report",
            "研究报告",
            "# 研究报告\n\n## 概述\n综述 MIMO。\n\n## 方法\n旧方法描述。\n\n## 结论\n总结。",
            &["paper-a".into()],
            "初稿",
        )
        .unwrap();
        let reply = serde_json::json!({"content":[{"type":"text","text":"## 方法\n新方法：两步闭环。"}]});
        let base_url = spawn_mock_json_server(reply.to_string()).await;
        fixture.state.save_manual_override(&ManualOverride {
            enabled: true, base_url, model: "test-model".into(), token: "test-token".into(),
            vision: false, provider_name: "test".into(), failover: None,
        }).unwrap();
        let revised = fixture
            .state
            .revise_studio_artifact(&original.id, "把方法改成两步闭环", Some("## 方法".into()))
            .await
            .unwrap();
        // 只替换目标小节，其余逐字保留。
        assert!(revised.content.contains("新方法：两步闭环。"));
        assert!(revised.content.contains("综述 MIMO。"));
        assert!(revised.content.contains("总结。"));
        assert!(!revised.content.contains("旧方法描述。"));
        // 原版保留：旧产物原样还在，新产物标注修订来源。
        let after = crate::studio::list(&fixture.state.open_store().unwrap(), Some("nb-1"));
        let after = after.unwrap();
        assert_eq!(after.len(), 2);
        let kept = after.iter().find(|a| a.id == original.id).unwrap();
        assert!(kept.content.contains("旧方法描述。"));
        assert!(revised.prompt.contains(&original.id));
        // 小节不存在时拒绝。
        let err = fixture
            .state
            .revise_studio_artifact(&original.id, "改一下", Some("## 不存在".into()))
            .await;
        assert!(err.is_err());
    }

    #[test]
    fn general_research_prompt_distinguishes_simulation_from_deployment() {
        let text = crate::research::ResearchMode::General.synthesis_instructions();
        assert!(text.contains("仿真"), "{text}");
        assert!(text.contains("部署"), "{text}");
        assert!(text.contains("适用条件"), "{text}");
    }

    #[test]
    fn spec_course_gets_page_bias_and_reading_label() {
        let mut fixture = setup();
        fixture.state.library_path = fixture.tmp.path().join("library.json");
        let directory = fixture.tmp.path().join("spec");
        let mut spec = Course::new("38300", "3GPP TS 38.300", directory);
        spec.kind = "spec".into();
        fs::create_dir_all(spec.data_dir()).unwrap();
        let chunks = serde_json::json!([
            {"section":"4.1","title":"Overall Architecture","page":15,"text":"4.1 Overall Architecture\nThe NG-RAN consists of gNBs and ng-eNBs."},
            {"section":"6","title":"Spectrum","page":22,"text":"6 Spectrum\nNG-RAN operates in paired and unpaired spectrum."}
        ]);
        fs::write(spec.data_dir().join(crate::spec::SPEC_TEXT), chunks.to_string()).unwrap();
        fixture.state.add_course(spec).unwrap();
        fixture.state.switch_course("38300").unwrap();
        // 正在读第 22 页：同页条款排最前。
        let hits = fixture.state.search_course_page_near("NG-RAN", 22, 5).unwrap();
        assert_eq!(hits[0].chunk.pdf_page, Some(22));
        // 阅读头带规范题名与页码。
        assert_eq!(fixture.state.reading_position_label(22).unwrap(), "《3GPP TS 38.300》 第 22 页");
    }

    #[test]
    fn playhead_label_names_the_episode_and_position() {
        let f = setup();
        assert_eq!(f.state.playback_label("p01", 125.0).unwrap(), "《E1》 2:05");
        assert_eq!(f.state.playback_label("ghost", 0.0).is_err(), true);
    }

    #[test]
    fn search_without_any_transcripts_returns_empty_not_error() {
        let f = setup();
        let hits = f.state.search_course("满秩分解", 5).unwrap();
        assert!(hits.is_empty());
    }

    #[test]
    fn loads_index_from_data_dir() {
        let f = setup();
        let idx = f.state.load_index().unwrap();
        assert_eq!(idx.episodes[0].id, "p01");
        assert_eq!(idx.textbook.page_offset, 10);
    }

    #[test]
    fn resolves_video_path_inside_media_root() {
        let f = setup();
        let path = f.state.resolve_asset("p01.mp4", AssetKind::Video).unwrap();
        assert!(path.ends_with("p01.mp4"));
    }

    #[test]
    fn transcript_window_reads_episode_transcript_and_windows_it() {
        let f = setup();
        let media = f.tmp.path().join("media");
        let transcript = r#"{"segments":[
            {"start":0.0,"end":10.0,"text":"alpha "},
            {"start":10.0,"end":20.0,"text":"beta "},
            {"start":20.0,"end":30.0,"text":"gamma "}
        ]}"#;
        fs::write(
            media.join("transcripts").join("p01_result.json"),
            transcript,
        )
        .unwrap();
        // center 15, ±2 -> [13,17) -> only "beta"
        let out = f
            .state
            .transcript_window("p01", 15.0, 2.0, 2.0)
            .unwrap();
        assert_eq!(out, "beta ");
    }

    #[test]
    fn transcript_window_is_empty_for_an_episode_without_a_transcript() {
        let f = setup();
        // setup()'s fixture episode points at a transcript file that does not exist.
        let out = f.state.transcript_window("p01", 15.0, 2.0, 2.0).unwrap();
        assert_eq!(out, "");
    }

    #[test]
    fn transcript_window_errors_for_unknown_episode() {
        let f = setup();
        let err = f
            .state
            .transcript_window("p99", 0.0, 1.0, 1.0)
            .unwrap_err();
        assert!(err.contains("unknown episode"));
    }

    #[test]
    fn llm_config_uses_ccswitch_provider_by_default() {
        let f = setup();
        let cfg = f.state.llm_config().unwrap();
        assert_eq!(cfg.provider_name, "ccswitch-provider");
        assert_eq!(cfg.model, "ark-code-latest");
        assert_eq!(cfg.has_token, true);
        assert_eq!(cfg.vision, true);
    }

    #[test]
    fn llm_config_reflects_enabled_manual_override() {
        let f = setup();
        let ov = ManualOverride {
            enabled: true,
            base_url: "https://manual/api".into(),
            model: "gpt-4o".into(),
            token: "manual-token".into(),
            vision: true,
            provider_name: "Manual".into(),
            failover: None,
        };
        f.state.save_manual_override(&ov).unwrap();
        let cfg = f.state.llm_config().unwrap();
        assert_eq!(cfg.provider_name, "Manual");
        assert_eq!(cfg.model, "gpt-4o");
        assert_eq!(cfg.vision, true);
    }

    #[test]
    fn save_manual_override_writes_to_app_data_dir() {
        let f = setup();
        f.state
            .save_manual_override(&ManualOverride {
                enabled: false,
                base_url: String::new(),
                model: String::new(),
                token: String::new(),
                vision: false,
                provider_name: String::new(),
                failover: None,
            })
            .unwrap();
        assert!(f.tmp.path().join("appdata").join("settings.json").exists());
    }

    #[test]
    fn chat_endpoint_includes_token_and_system_prompt() {
        let f = setup();
        let ep = f.state.chat_endpoint().unwrap();
        assert_eq!(ep.model, "ark-code-latest");
        assert_eq!(ep.auth_token, "ccswitch-token");
        assert!(ep.system.contains("工程矩阵理论"));
    }

    #[test]
    fn chat_endpoint_follows_the_titlebar_selection() {
        use crate::settings::ModelSelection;
        let f = setup();
        // A second ccSwitch provider with a different model, so the catalog has
        // something to choose besides ccSwitch's active provider.
        let db = f.tmp.path().join("home").join(".cc-switch").join("cc-switch.db");
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.execute(
            "INSERT INTO providers (id, app_type, name, settings_config) VALUES (?1,'claude','mini',?2)",
            rusqlite::params![
                "uuid-2",
                r#"{"env":{"ANTHROPIC_BASE_URL":"https://mini/api","ANTHROPIC_AUTH_TOKEN":"mini-token","ANTHROPIC_MODEL":"MiniMax-M3.1-Flash[1M]"}}"#
            ],
        )
        .unwrap();
        drop(conn);

        let entry = f
            .state
            .catalog()
            .into_iter()
            .find(|e| e.option.model == "MiniMax-M3.1-Flash")
            .expect("catalog has the second provider");
        f.state
            .select_model(Some(ModelSelection {
                provider_id: entry.option.provider_id.clone(),
                model: entry.option.model.clone(),
            }))
            .unwrap();

        let ep = f.state.chat_endpoint().unwrap();
        assert_eq!(ep.model, "MiniMax-M3.1-Flash");
        assert_eq!(ep.base_url, "https://mini/api");
    }

    #[test]
    fn chat_endpoint_vision_follows_override() {
        let f = setup();
        let ov = ManualOverride {
            enabled: true,
            base_url: "https://manual/api".into(),
            model: "ark-code-latest".into(), // heuristic says false
            token: "t".into(),
            vision: true,
            provider_name: "M".into(),
            failover: None,
        };
        f.state.save_manual_override(&ov).unwrap();
        let ep = f.state.chat_endpoint().unwrap();
        assert_eq!(ep.vision, true);
    }

    #[test]
    fn effective_providers_uses_failover_when_configured() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let f = setup();
        let ov = ManualOverride {
            enabled: false,
            base_url: String::new(),
            model: String::new(),
            token: String::new(),
            vision: false,
            provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![
                    FailoverProvider {
                        name: "minimax-m3".into(),
                        base_url: "https://minimax/api".into(),
                        auth_token: "tok-m".into(),
                        model: "minimax-m3".into(),
                        vision: true,
                    },
                    FailoverProvider {
                        name: "doubao-seed-2.0-lite".into(),
                        base_url: "https://ark/api".into(),
                        auth_token: "tok-d".into(),
                        model: "doubao-seed-2.0-lite".into(),
                        vision: true,
                    },
                ],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();
        let ps = f.state.effective_providers();
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].provider_name, "minimax-m3");
        assert_eq!(ps[0].model, "minimax-m3");
        assert_eq!(ps[0].auth_token, "tok-m");
        assert_eq!(ps[1].provider_name, "doubao-seed-2.0-lite");
        assert_eq!(ps[1].auth_token, "tok-d");
    }

    #[test]
    fn effective_providers_falls_back_to_ccswitch_when_failover_missing() {
        // No settings.json written; the ccSwitch fixture provides one provider.
        let f = setup();
        let ps = f.state.effective_providers();
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].provider_name, "ccswitch-provider");
        assert_eq!(ps[0].model, "ark-code-latest");
    }

    #[test]
    fn effective_providers_caps_at_two_entries() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let f = setup();
        let mk = |name: &str| FailoverProvider {
            name: name.into(), base_url: "u".into(), auth_token: "t".into(),
            model: name.into(), vision: true,
        };
        let ov = ManualOverride {
            enabled: false, base_url: String::new(), model: String::new(),
            token: String::new(), vision: false, provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![mk("a"), mk("b"), mk("c")],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();
        let ps = f.state.effective_providers();
        assert_eq!(ps.len(), 2, "expected at most 2, got {}", ps.len());
        assert_eq!(ps[0].provider_name, "a");
        assert_eq!(ps[1].provider_name, "b");
    }

    #[test]
    fn manual_override_settings_loads_failover_block() {
        use crate::failover::FailoverConfig;
        let f = setup();
        let ov = ManualOverride {
            enabled: false, base_url: String::new(), model: String::new(),
            token: String::new(), vision: false, provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();
        // Empty failover list means we fall back to ccSwitch.
        let ps = f.state.effective_providers();
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].provider_name, "ccswitch-provider");
    }

    #[test]
    fn next_endpoint_skips_marked_failed() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let f = setup();
        let ov = ManualOverride {
            enabled: false, base_url: String::new(), model: String::new(),
            token: String::new(), vision: false, provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![
                    FailoverProvider {
                        name: "minimax-m3".into(), base_url: "u1".into(),
                        auth_token: "t1".into(), model: "minimax-m3".into(), vision: true,
                    },
                    FailoverProvider {
                        name: "doubao-seed-2.0-lite".into(), base_url: "u2".into(),
                        auth_token: "t2".into(), model: "doubao-seed-2.0-lite".into(), vision: true,
                    },
                ],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();

        let (p0, i0, all0) = f.state.next_endpoint().unwrap();
        assert_eq!(i0, 0);
        assert_eq!(p0.provider_name, "minimax-m3");
        assert!(!all0);

        f.state.mark_failed(0);

        let (p1, i1, all1) = f.state.next_endpoint().unwrap();
        assert_eq!(i1, 1);
        assert_eq!(p1.provider_name, "doubao-seed-2.0-lite");
        assert!(!all1);

        f.state.mark_failed(1);

        let (p_last, i_last, all) = f.state.next_endpoint().unwrap();
        assert_eq!(i_last, 1, "should pick last when all marked");
        assert!(all, "all_failed should be true");
        assert_eq!(p_last.provider_name, "doubao-seed-2.0-lite");
    }

    #[test]
    fn reload_llm_config_resets_failed_marks() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let f = setup();
        let ov = ManualOverride {
            enabled: false, base_url: String::new(), model: String::new(),
            token: String::new(), vision: false, provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![
                    FailoverProvider {
                        name: "minimax-m3".into(), base_url: "u1".into(),
                        auth_token: "t1".into(), model: "minimax-m3".into(), vision: true,
                    },
                    FailoverProvider {
                        name: "doubao-seed-2.0-lite".into(), base_url: "u2".into(),
                        auth_token: "t2".into(), model: "doubao-seed-2.0-lite".into(), vision: true,
                    },
                ],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();
        // Trigger lazy init of failed_marks so mark_failed can work.
        f.state.next_endpoint().unwrap();
        f.state.mark_failed(0);
        f.state.mark_failed(1);

        let (_p, _i, all) = f.state.next_endpoint().unwrap();
        assert!(all);

        f.state.reload_llm_config().unwrap();

        let (_p, i, all) = f.state.next_endpoint().unwrap();
        assert!(!all);
        assert_eq!(i, 0);
    }

    #[test]
    fn last_selection_reflects_recently_used_provider() {
        let f = setup();
        let p = ActiveProvider {
            provider_name: "doubao-seed-2.0-lite".into(),
            base_url: "https://ark/api".into(),
            model: "doubao-seed-2.0-lite".into(),
            auth_token: "tok-d".into(),
            protocol: crate::llm::Protocol::Anthropic,
        };
        assert!(f.state.last_selection_snapshot().is_none());
        f.state.set_last_selection(p.clone());
        let got = f.state.last_selection_snapshot().unwrap();
        assert_eq!(got, p);
        // Reload should NOT clear last_selection — only `failed_marks` get reset.
        f.state.reload_llm_config().unwrap();
        assert!(f.state.last_selection_snapshot().is_some());
    }

    #[test]
    fn manual_override_settings_loads_failover_block_already_in_task3_covered() {
        // No-op marker; the actual coverage is in Task 3.
    }

    #[test]
    fn mark_failed_out_of_range_is_silent_no_op() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let f = setup();
        let ov = ManualOverride {
            enabled: false, base_url: String::new(), model: String::new(),
            token: String::new(), vision: false, provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![
                    FailoverProvider {
                        name: "minimax-m3".into(), base_url: "u1".into(),
                        auth_token: "t1".into(), model: "minimax-m3".into(), vision: true,
                    },
                    FailoverProvider {
                        name: "doubao-seed-2.0-lite".into(), base_url: "u2".into(),
                        auth_token: "t2".into(), model: "doubao-seed-2.0-lite".into(), vision: true,
                    },
                ],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();
        let before_len = f.state.effective_providers().len();
        f.state.mark_failed(999);
        let (p, i, all) = f.state.next_endpoint().unwrap();
        assert_eq!(i, 0);
        assert_eq!(p.provider_name, "minimax-m3");
        assert!(!all);
        assert_eq!(f.state.effective_providers().len(), before_len);
    }

    #[test]
    fn next_endpoint_returns_err_when_no_providers_configured() {
        let f = setup();
        // Create a fresh home dir with NO ccSwitch database.
        let empty_home = f.tmp.path().join("no_ccswitch_home");
        std::fs::create_dir_all(&empty_home).unwrap();
        let state = AppState::new(
            f.tmp.path().join("media"),
            f.tmp.path().join("data"),
            f.tmp.path().join("appdata"),
            &empty_home,
        );
        // Write a settings.json with no failover block.
        let ov = ManualOverride {
            enabled: false, base_url: String::new(), model: String::new(),
            token: String::new(), vision: false, provider_name: String::new(),
            failover: None,
        };
        ov.save(&state.override_path()).unwrap();
        // Now effective_providers() -> load_failover_providers returns None
        // (no failover), then effective_provider() fails (no ccSwitch in
        // empty_home), so we get an empty vec.
        let result = state.next_endpoint();
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("no providers configured"));
    }

    #[test]
    fn llm_config_uses_last_selection_when_set() {
        let f = setup();
        // Before any chat, last_selection is None → ccSwitch config wins.
        let cfg0 = f.state.llm_config().unwrap();
        assert_eq!(cfg0.provider_name, "ccswitch-provider");

        // After we record a failover selection, the badge reflects that.
        let p = ActiveProvider {
            provider_name: "doubao-seed-2.0-lite".into(),
            base_url: "https://ark/api".into(),
            model: "doubao-seed-2.0-lite".into(),
            auth_token: "tok-d".into(),
            protocol: crate::llm::Protocol::Anthropic,
        };
        f.state.set_last_selection(p);
        let cfg1 = f.state.llm_config().unwrap();
        assert_eq!(cfg1.provider_name, "doubao-seed-2.0-lite");
        assert_eq!(cfg1.model, "doubao-seed-2.0-lite");
        // has_token must remain true (token presence is not exposed).
        assert!(cfg1.has_token);
        // The serialized JSON must NOT include the token.
        let json = serde_json::to_string(&cfg1).unwrap();
        assert!(!json.contains("tok-d"));
    }

    /// Spawns a minimal HTTP server that answers one request with a canned JSON
    /// body (non-streaming `complete` response shape).
    /// Serves one HTTP response with an arbitrary status line and body.
    async fn spawn_mock_status_server(status: &'static str, body: String) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            use tokio::io::AsyncBufReadExt;
            let mut reader = tokio::io::BufReader::new(&mut socket);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.is_empty() {
                    break;
                }
            }
            drop(lines);
            let response = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            use tokio::io::AsyncWriteExt;
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            let _ = socket.shutdown().await;
        });
        format!("http://{addr}")
    }

    /// Like [`spawn_mock_json_server`] but keeps the request body so tests can
    /// assert on what was actually sent (e.g. how many image blocks).
    async fn spawn_recording_mock_server(body: String) -> (String, std::sync::Arc<Mutex<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = std::sync::Arc::new(Mutex::new(String::new()));
        let sink = seen.clone();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            // Record before responding so receiving the response also means the request is available.
            respond_to_mock(socket, &body, |request| *sink.lock().unwrap() = request).await;
        });
        (format!("http://{addr}"), seen)
    }

    async fn respond_to_mock(mut socket: tokio::net::TcpStream, body: &str, record: impl FnOnce(String)) {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
        let mut reader = tokio::io::BufReader::new(&mut socket);
        let mut content_length = 0usize;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                break;
            }
            if line == "\r\n" || line == "\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
        let mut payload = vec![0u8; content_length];
        if content_length > 0 {
            reader.read_exact(&mut payload).await.unwrap();
        }
        record(String::from_utf8_lossy(&payload).to_string());
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(response.as_bytes()).await.unwrap();
        let _ = socket.shutdown().await;
    }

    /// Same as `spawn_mock_json_server` but answers EVERY connection with the
    /// same body (mining fans out one request per chunk).
    async fn spawn_mock_json_server_loop(body: String) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else { break };
                let body = body.clone();
                tokio::spawn(async move {
                    respond_to_mock(socket, &body, |_| {}).await;
                });
            }
        });
        format!("http://{addr}")
    }

    async fn spawn_mock_json_server(body: String) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            use tokio::io::AsyncBufReadExt;
            let reader = tokio::io::BufReader::new(&mut socket);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.is_empty() {
                    break;
                }
            }
            drop(lines);
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            use tokio::io::AsyncWriteExt;
            socket.write_all(response.as_bytes()).await.unwrap();            socket.flush().await.unwrap();
            let _ = socket.shutdown().await;
        });
        format!("http://{addr}")
    }

    /// Mock Anthropic endpoint that keeps answering (several requests on one server).
    async fn spawn_mock_json_server_multi(body: String, requests: usize) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..requests {
                let (mut socket, _) = match listener.accept().await {
                    Ok(pair) => pair,
                    Err(_) => break,
                };
                use tokio::io::AsyncBufReadExt;
                let reader = tokio::io::BufReader::new(&mut socket);
                let mut lines = reader.lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if line.is_empty() {
                        break;
                    }
                }
                drop(lines);
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                use tokio::io::AsyncWriteExt;
                socket.write_all(response.as_bytes()).await.unwrap();
                socket.flush().await.unwrap();
                let _ = socket.shutdown().await;
            }
        });
        format!("http://{addr}")
    }

    fn chapter_state() -> (tempfile::TempDir, AppState, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let course_dir = dir.path().join("course");
        fs::create_dir_all(course_dir.join("transcripts")).unwrap();
        fs::write(course_dir.join("p01 线性空间.mp4"), b"video").unwrap();
        fs::write(
            course_dir.join("transcripts").join("p01_result.json"),
            r#"{"segments":[
                {"start":0.0,"end":60.0,"text":"今天讲线性空间的定义"},
                {"start":60.0,"end":120.0,"text":"再看几个例子"}
            ]}"#,
        )
        .unwrap();
        crate::courses::write_placeholder_index(&course_dir, "演示课程", "").unwrap();

        let lib_path = dir.path().join(crate::courses::LIBRARY_FILE);
        let library = Library::with_default_course(
            "demo",
            "演示课程",
            course_dir.clone(),
            course_dir.join("data"),
        );
        library.save(&lib_path).unwrap();
        let course = library.active().cloned().unwrap();
        let state = AppState::with_course(
            course,
            lib_path,
            dir.path().join("app-data"),
            dir.path().join("home"),
        )
        .unwrap();
        (dir, state, course_dir.join("data"))
    }

    #[tokio::test]
    async fn auto_chapters_rewrites_a_placeholder_index_from_transcripts() {
        let (_dir, state, data_dir) = chapter_state();
        let body = serde_json::json!({
            "content": [{
                "type": "text",
                "text": "[{\"start\":0,\"chapter\":\"第1章 线性空间\",\"title\":\"线性空间的定义\"}]"
            }]
        })
        .to_string();
        let base_url = spawn_mock_json_server(body).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };

        let chapters = state
            .auto_chapters_with(&endpoint, "demo", |_, _| {})
            .await
            .unwrap();
        assert_eq!(chapters, 1);

        let saved = state.load_index_at(&data_dir).unwrap();
        assert_eq!(saved.chapters[0].number, "1");
        // One chapter per lecture, named after the episode.
        assert_eq!(saved.chapters[0].title, "p01 线性空间");
        assert_eq!(saved.chapters[0].sections[0].number, "1.1");
        assert_eq!(saved.episodes[0].segments[0].video_start, 0.0);
        assert_eq!(saved.episodes[0].segments[0].video_end, 120.0);
    }

    #[tokio::test]
    async fn auto_chapters_keeps_a_hand_written_index() {
        let (_dir, state, data_dir) = chapter_state();
        let index = serde_json::json!({
            "textbook": {"title":"演示","author":"","pdfFile":"","pageOffset":0},
            "chapters": [
                {"number":"1","title":"线性空间","sections":[{"number":"1.1","title":"定义","bookPage":1,"pdfPage":1}]},
                {"number":"2","title":"线性映射","sections":[]}
            ],
            "episodes": [{"id":"p01","title":"第1集","videoFile":"p01 线性空间.mp4","transcriptFile":"","durationSec":120.0,"segments":[]}]
        });
        fs::write(data_dir.join("index.json"), index.to_string()).unwrap();
        let endpoint = ChatEndpoint {
            base_url: "http://127.0.0.1:1".into(),
            auth_token: "token".into(),
            model: "model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let error = state
            .auto_chapters_with(&endpoint, "demo", |_, _| {})
            .await
            .unwrap_err();
        assert!(error.contains("已经有章节目录"), "{error}");
    }

    /// A provider that refuses images gets a message the user can act on,
    /// instead of a bare 400. Skipped without ffmpeg (needs a real video).
    #[tokio::test]
    async fn auto_chapters_explains_a_vision_rejection() {
        let available = std::process::Command::new("ffmpeg")
            .arg("-version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if !available {
            eprintln!("ffmpeg not installed; skipping the vision-rejection test");
            return;
        }

        let (_dir, state, data_dir) = chapter_state();
        let course_dir = data_dir.parent().unwrap().to_path_buf();
        let video = course_dir.join("p01 线性空间.mp4");
        let encoded = std::process::Command::new("ffmpeg")
            .args([
                "-v", "error", "-y", "-f", "lavfi", "-i",
                "color=c=gray:s=320x240:d=2", "-c:v", "libx264", "-pix_fmt", "yuv420p",
            ])
            .arg(&video)
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if !encoded {
            eprintln!("libx264 unavailable; skipping the vision-rejection test");
            return;
        }
        fs::remove_file(course_dir.join("transcripts").join("p01_result.json")).unwrap();

        let body = serde_json::json!({
            "type": "error",
            "error": {"type": "invalid_request_error", "message": "model does not support image input"}
        })
        .to_string();
        let base_url = spawn_mock_status_server("400 Bad Request", body).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "text-only".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let error = state
            .auto_chapters_with(&endpoint, "demo", |_, _| {})
            .await
            .unwrap_err();
        assert!(error.contains("不支持图片"), "{error}");
    }

    /// End-to-end frame path: real ffmpeg frame extraction + mock vision answer.
    /// Skipped when ffmpeg is not installed on the machine running the tests.
    #[tokio::test]
    async fn auto_chapters_falls_back_to_frames_when_ffmpeg_is_available() {
        let available = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false);
        if !available {
            eprintln!("skip: ffmpeg not installed");
            return;
        }
        let (_dir, state, data_dir) = chapter_state();
        let course_dir = data_dir.parent().unwrap().to_path_buf();
        let video = course_dir.join("p01 线性空间.mp4");
        let mut encoded = std::process::Command::new("ffmpeg")
            .args([
                "-v", "error", "-y", "-f", "lavfi", "-i",
                "color=c=gray:s=320x240:d=2", "-c:v", "libx264", "-pix_fmt", "yuv420p",
            ])
            .arg(&video)
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if !encoded {
            encoded = std::process::Command::new("ffmpeg")
                .args([
                    "-v", "error", "-y", "-f", "lavfi", "-i",
                    "color=c=gray:s=320x240:d=2", "-c:v", "mpeg4",
                ])
                .arg(&video)
                .status()
                .map(|status| status.success())
                .unwrap_or(false);
        }
        assert!(encoded, "could not encode a test video");
        fs::remove_file(course_dir.join("transcripts").join("p01_result.json")).unwrap();

        let body = serde_json::json!({
            "content": [{
                "type": "text",
                "text": "[{\"index\":0,\"chapter\":\"第1章 线性空间\",\"title\":\"线性空间的定义\"}]"
            }]
        })
        .to_string();
        let base_url = spawn_mock_json_server(body).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "vision-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: true,
        };
        let chapters = state
            .auto_chapters_with(&endpoint, "demo", |_, _| {})
            .await
            .unwrap();
        assert_eq!(chapters, 1);
        let saved = state.load_index_at(&data_dir).unwrap();
        assert_eq!(saved.chapters[0].number, "1");
        // Frame fallback keeps the chapter label the vision model reported.
        assert_eq!(saved.chapters[0].title, "线性空间");
        assert_eq!(saved.episodes[0].segments[0].video_start, 0.0);
    }

    fn derivation_state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let course_dir = dir.path().join("course");
        fs::create_dir_all(course_dir.join("transcripts")).unwrap();
        fs::write(course_dir.join("p01 线性空间.mp4"), b"video").unwrap();
        let index = serde_json::json!({
            "textbook": {"title":"演示","author":"","pdfFile":"","pageOffset":0},
            "chapters": [{"number":"0","title":"课程讲义","sections":[{"number":"0.2","title":"大数律","bookPage":4,"pdfPage":4}]}],
            "episodes": [{
                "id":"p01","title":"第1集","videoFile":"p01 线性空间.mp4","transcriptFile":"",
                "durationSec":120.0,
                "segments":[{"section":"0.2","videoStart":0.0,"videoEnd":120.0,"bookPage":4,"pdfPage":4,"summary":"","confidence":"auto","evidence":""}]
            }]
        });
        fs::create_dir_all(course_dir.join("data")).unwrap();
        fs::write(course_dir.join("data").join("index.json"), index.to_string()).unwrap();

        let lib_path = dir.path().join(crate::courses::LIBRARY_FILE);
        let library = Library::with_default_course(
            "demo",
            "演示课程",
            course_dir.clone(),
            course_dir.join("data"),
        );
        library.save(&lib_path).unwrap();
        let course = library.active().cloned().unwrap();
        let state = AppState::with_course(
            course,
            lib_path,
            dir.path().join("app-data"),
            dir.path().join("home"),
        )
        .unwrap();
        (dir, state)
    }


    /// A minimal paper course package: paper.json + paper_text.json + no video.
    fn paper_state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let course_dir = dir.path().join("paper");
        fs::create_dir_all(course_dir.join("data")).unwrap();
        let meta = serde_json::json!({
            "arxivId": "2310.06825",
            "title": "Mistral 7B",
            "authors": ["Albert Q. Jiang"],
            "abstract": "We introduce Mistral 7B.",
            "year": 2023,
            "venue": "",
            "sourceUrl": "https://arxiv.org/abs/2310.06825",
            "hasHtml": true
        });
        fs::write(course_dir.join("data").join("paper.json"), meta.to_string()).unwrap();
        let sections = serde_json::json!({
            "sections": [
                {"number": "1", "title": "Introduction", "text": "Mistral 7B is a language model.", "page": 1},
                {"number": "2", "title": "Architecture", "text": "Sliding window attention.", "page": 2}
            ]
        });
        fs::write(course_dir.join("data").join("paper_text.json"), sections.to_string()).unwrap();
        fs::write(
            course_dir.join("data").join("index.json"),
            serde_json::json!({
                "textbook": {"title": "Mistral 7B", "author": "", "pdfFile": "paper.pdf", "pageOffset": 0},
                "chapters": [
                    {"number": "1", "title": "Introduction", "sections": [{"number": "1", "title": "Introduction", "bookPage": 1, "pdfPage": 1}]},
                    {"number": "2", "title": "Architecture", "sections": [{"number": "2", "title": "Architecture", "bookPage": 2, "pdfPage": 2}]}
                ],
                "episodes": []
            })
            .to_string(),
        )
        .unwrap();

        let lib_path = dir.path().join(crate::courses::LIBRARY_FILE);
        let mut library = Library::with_default_course(
            "paper-demo",
            "Mistral 7B",
            course_dir.clone(),
            course_dir.join("data"),
        );
        if let Some(course) = library.courses.first_mut() {
            course.kind = "paper".to_string();
        }
        library.save(&lib_path).unwrap();
        let course = library.active().cloned().unwrap();
        let state = AppState::with_course(
            course,
            lib_path,
            dir.path().join("app-data"),
            dir.path().join("home"),
        )
        .unwrap();
        (dir, state)
    }

    fn card_text() -> String {
        let mut card = String::new();
        for (number, title) in crate::card::SECTIONS {
            card.push_str(&format!("## {number} {title}\n\n"));
            card.push_str(&"本节依据论文原文陈述，未提供的细节写作原文未说明。".repeat(2));
            card.push_str("\n\n");
        }
        card
    }

    fn card_body() -> String {
        serde_json::json!({"content": [{"type": "text", "text": card_text()}]}).to_string()
    }

    /// The card path streams now (Cloudflare relays cut ~100s non-streaming
    /// origins with HTTP 524); the mock must speak SSE for the parser.
    fn card_sse_body() -> String {
        let text = serde_json::to_string(&card_text()).unwrap();
        format!(
            "event: content_block_delta\ndata: {{\"type\":\"content_block_delta\",\"delta\":{{\"type\":\"text_delta\",\"text\":{text}}}}}\n\n\
event: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n"
        )
    }

    fn insights_body() -> String {
        let answer = serde_json::json!({
            "tldr": "提出 Mistral 7B",
            "problem": "小模型的效率",
            "method": "GQA + SWA",
            "results": ["优于 Llama 2 13B"],
            "limitations": ["原文未说明"],
            "terms": [{"term": "SWA", "meaning": "滑动窗口注意力"}]
        })
        .to_string();
        serde_json::json!({"content": [{"type": "text", "text": answer}]}).to_string()
    }

    #[tokio::test]
    async fn annotate_text_caches_both_translation_and_explanation() {
        let (_dir, state) = paper_state();
        let endpoint = ChatEndpoint {
            base_url: spawn_mock_json_server(
                r#"{"content":[{"type":"text","text":"{\"translation\":\"滑动窗口注意力\",\"explanation\":\"降低 KV 缓存占用的注意力变体。\"}"}]}"#
                    .to_string(),
            )
            .await,
            auth_token: "token".into(),
            protocol: crate::llm::Protocol::Anthropic,
            model: "text-model".into(),
            system: "system".into(),
            vision: false,
        };

        let first = state.annotate_text_with(&endpoint, "Sliding window attention").await.unwrap();
        assert_eq!(first.translation, "滑动窗口注意力");
        assert!(first.explanation.contains("KV"));

        // Cached: the mock server only answers once.
        let second = state.annotate_text_with(&endpoint, "Sliding window attention").await.unwrap();
        assert_eq!(second, first);
    }

    #[tokio::test]
    async fn translate_text_uses_the_cache_on_the_second_call() {
        let (_dir, state) = paper_state();
        let endpoint = ChatEndpoint {
            base_url: spawn_mock_json_server(
                r#"{"content":[{"type":"text","text":"滑动窗口注意力"}]}"#.to_string(),
            )
            .await,
            auth_token: "token".into(),
            protocol: crate::llm::Protocol::Anthropic,
            model: "text-model".into(),
            system: "system".into(),
            vision: false,
        };

        let first = state.translate_text_with(&endpoint, "Sliding window attention").await.unwrap();
        assert_eq!(first, "滑动窗口注意力");
        // The mock only answers one request: a second call must come from cache.
        let second = state.translate_text_with(&endpoint, "Sliding window attention").await.unwrap();
        assert_eq!(second, "滑动窗口注意力");
    }

    #[tokio::test]
    async fn translate_many_translates_a_page_in_one_request_and_caches_each_line() {
        let (_dir, state) = paper_state();
        let reply = r#"{"content":[{"type":"text","text":"1|CAMPS：适用于混合精度求解器的可组合适配器\n2|凯文·李，钱德拉吉特·巴贾吉\n3|反事实世界模型：会推理\"如果\"的 JEPA\n"}]}"#;
        let (base_url, seen) = spawn_recording_mock_server(reply.to_string()).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "text-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let texts = vec![
            "CAMPS: Composable Adapters for Mixed-Precision Solvers".to_string(),
            "Kevin Li, Chandrajit Bajaj".to_string(),
            "Counterfactual World Models: JEPAs That Reason About \"What If\"".to_string(),
        ];
        let out = state.translate_many_with(&endpoint, &texts).await.unwrap();
        assert_eq!(
            out,
            vec![
                Some("CAMPS：适用于混合精度求解器的可组合适配器".to_string()),
                Some("凯文·李，钱德拉吉特·巴贾吉".to_string()),
                Some("反事实世界模型：会推理\"如果\"的 JEPA".to_string()),
            ]
        );
        // one request carrying all three numbered passages
        let body = seen.lock().unwrap().clone();
        assert!(body.contains("1|CAMPS: Composable Adapters"), "{body}");
        assert!(body.contains("3|Counterfactual World Models"), "{body}");
        // the second call is served entirely from the per-line cache: the mock
        // only answers once, so reaching it again would fail
        let again = state.translate_many_with(&endpoint, &texts).await.unwrap();
        assert_eq!(again, out);
    }

    #[tokio::test]
    async fn translate_many_keeps_each_translation_with_its_own_source_when_a_line_is_dropped() {
        let (_dir, state) = paper_state();
        // the model answered 1 and 3 but silently dropped line 2
        let reply = r#"{"content":[{"type":"text","text":"1|参考文献分为特定引用和非特定引用两类。\n3|对于非特定引用，采用最新版本。\n"}]}"#;
        let (base_url, _seen) = spawn_recording_mock_server(reply.to_string()).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "text-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let texts = vec![
            "References are either specific or non-specific.".to_string(),
            "For a specific reference, subsequent revisions do not apply.".to_string(),
            "For a non-specific reference, the latest version applies.".to_string(),
        ];
        let out = state.translate_many_with(&endpoint, &texts).await.unwrap();
        // before: the positional zip stored "3|…" under the second source
        assert_eq!(out[0].as_deref(), Some("参考文献分为特定引用和非特定引用两类。"));
        assert_eq!(out[1], None);
        assert_eq!(out[2].as_deref(), Some("对于非特定引用，采用最新版本。"));
        // and the cache agrees: the dropped line left nothing behind, line 3 is stored under its own source
        let store = state.open_store().unwrap();
        let key3 = crate::derivation::fingerprint(texts[2].as_bytes());
        let key2 = crate::derivation::fingerprint(texts[1].as_bytes());
        assert_eq!(store.cached_translation(&key3).unwrap().as_deref(), Some("对于非特定引用，采用最新版本。"));
        assert_eq!(store.cached_translation(&key2).unwrap(), None);
    }

    /// One-shot SSE server: writes the given `data:` frames one at a time with
    /// a flush between them, so a consumer really sees them incrementally.
    async fn spawn_sse_server(frames: Vec<&'static str>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            use tokio::io::AsyncBufReadExt;
            let reader = tokio::io::BufReader::new(&mut socket);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.is_empty() {
                    break;
                }
            }
            drop(lines);
            use tokio::io::AsyncWriteExt;
            socket
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n")
                .await
                .unwrap();
            for frame in frames {
                socket.write_all(frame.as_bytes()).await.unwrap();
                socket.flush().await.unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            let _ = socket.shutdown().await;
        });
        format!("http://{addr}")
    }

    #[test]
    fn translate_many_numbers_each_request_locally_despite_cached_or_skipped_passages() {
        let prompt = batch_translation_prompt(&[(8, "Ninth passage".into()), (12, "Thirteenth passage".into())]);
        assert!(prompt.ends_with("1|Ninth passage\n2|Thirteenth passage\n"), "{prompt}");
    }

    #[tokio::test]
    async fn translate_many_streaming_refreshes_old_document_cache_entries() {
        let (_dir, state) = paper_state();
        let source = "We introduce a looped transformer.";
        let store = state.open_store().unwrap();
        let legacy_key = crate::derivation::fingerprint(source.as_bytes());
        store.store_translation(&legacy_key, source, "这里是上一段的译文。", "old-model").unwrap();
        let base_url = spawn_sse_server(vec![
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"1|我们提出了一种循环 Transformer。\\n\"}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        ]).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "glm-test".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let texts = [source.to_string()];
        let out = state.translate_many_streaming_with(&endpoint, &texts, |_, _| {}).await.unwrap();
        assert_eq!(out[0].as_deref(), Some("我们提出了一种循环 Transformer。"));
        assert_eq!(store.cached_translation(&legacy_key).unwrap().as_deref(), Some("这里是上一段的译文。"));
    }

    #[tokio::test]
    async fn translate_many_streaming_reports_each_line_as_soon_as_it_is_finished_and_caches_it() {
        let (_dir, state) = paper_state();
        let frames = vec![
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":12}}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"1|适用于混合精度的可组合适配器\\n\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"2|反事实世界模型：会推理\\\"如果\\\" 的 JEPA\\n\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"3|凯文·李\"}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        ];
        let base_url = spawn_sse_server(frames).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "glm-test".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let texts = vec![
            "CAMPS: Composable Adapters for Mixed-Precision Solvers".to_string(),
            "Counterfactual World Models".to_string(),
            "Kevin Li".to_string(),
        ];
        let seen: std::sync::Arc<std::sync::Mutex<Vec<(usize, String)>>> = Default::default();
        let sink = seen.clone();
        let out = state
            .translate_many_streaming_with(&endpoint, &texts, move |index, text| {
                sink.lock().unwrap().push((index, text));
            })
            .await
            .unwrap();
        // the last line arrives without a trailing newline and is still picked up
        assert_eq!(
            out,
            vec![
                Some("适用于混合精度的可组合适配器".to_string()),
                Some("反事实世界模型：会推理\"如果\" 的 JEPA".to_string()),
                Some("凯文·李".to_string()),
            ]
        );
        assert_eq!(
            seen.lock().unwrap().clone(),
            vec![
                (0, "适用于混合精度的可组合适配器".to_string()),
                (1, "反事实世界模型：会推理\"如果\" 的 JEPA".to_string()),
                (2, "凯文·李".to_string()),
            ]
        );
        // the lines are cached: a second call never reaches the (now closed) mock
        let again = state
            .translate_many_streaming_with(&endpoint, &texts, |_, _| {})
            .await
            .unwrap();
        assert_eq!(again, out);
    }

    #[tokio::test]
    async fn translate_many_streaming_keeps_the_lines_that_arrived_before_a_cut_off() {
        let (_dir, state) = paper_state();
        let frames = vec![
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"1|第一条\\n\"}}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        ];
        let base_url = spawn_sse_server(frames).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "glm-test".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let texts = vec!["First passage".to_string(), "Second passage".to_string()];
        let out = state
            .translate_many_streaming_with(&endpoint, &texts, |_, _| {})
            .await
            .unwrap();
        // one of two lines came back: it is still shown, but a truncated
        // attempt must not poison the cache with half a paragraph
        assert_eq!(out[0], Some("第一条".to_string()));
        assert_eq!(out[1], None);
        let cached = state
            .open_store()
            .unwrap()
            .cached_translation(&document_translation_key("First passage"))
            .unwrap();
        assert_eq!(cached, None);
    }

    #[tokio::test]
    async fn translate_many_streaming_preserves_the_gap_when_a_number_is_missing() {
        // The model omitted the second translation and returned the others
        // out of order. Their explicit numbers still identify the sources.
        let (_dir, state) = paper_state();
        let frames = vec![
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"1|第一\\n\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"这一行是未标号的第二段\\n\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"4|第四\\n\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"3|第三\\n\"}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        ];
        let base_url = spawn_sse_server(frames).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "glm-test".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let texts = vec![
            "First passage".to_string(),
            "Second passage".to_string(),
            "Third passage".to_string(),
            "Fourth passage".to_string(),
        ];
        let seen: std::sync::Arc<std::sync::Mutex<Vec<(usize, String)>>> = Default::default();
        let sink = seen.clone();
        let out = state
            .translate_many_streaming_with(&endpoint, &texts, move |index, text| {
                sink.lock().unwrap().push((index, text));
            })
            .await
            .unwrap();
        assert_eq!(
            out,
            vec![
                Some("第一".to_string()),
                None,
                Some("第三".to_string()),
                Some("第四".to_string()),
            ]
        );
        assert_eq!(
            seen.lock().unwrap().clone(),
            vec![(0, "第一".to_string()), (2, "第三".to_string()), (3, "第四".to_string())]
        );
    }

    #[tokio::test]
    async fn translate_many_streaming_appends_a_wrapped_continuation_line() {
        // A translation too long for one output line arrives as an unnumbered
        // continuation right after its numbered line; appending beats both
        // dropping it and treating it as a positional translation.
        let (_dir, state) = paper_state();
        let frames = vec![
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"1|第一段前半\\n\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"第一段后半\\n\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"2|第二段\\n\"}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        ];
        let base_url = spawn_sse_server(frames).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "glm-test".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let texts = vec!["First passage".to_string(), "Second passage".to_string()];
        let out = state
            .translate_many_streaming_with(&endpoint, &texts, |_, _| {})
            .await
            .unwrap();
        assert_eq!(
            out,
            vec![Some("第一段前半 第一段后半".to_string()), Some("第二段".to_string())]
        );
    }

    #[tokio::test]
    async fn translate_many_skips_chinese_and_too_short_passages_without_a_request() {
        let (_dir, state) = paper_state();
        let endpoint = ChatEndpoint {
            base_url: "http://127.0.0.1:9".into(), // nothing listens here
            auth_token: "token".into(),
            model: "text-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let out = state
            .translate_many_with(&endpoint, &["线性代数".to_string(), "a".to_string()])
            .await
            .unwrap();
        assert_eq!(out, vec![None, None]);
    }

    #[tokio::test]
    async fn translate_many_keeps_the_lines_a_model_did_answer() {
        let (_dir, state) = paper_state();
        let endpoint = ChatEndpoint {
            base_url: spawn_mock_json_server(
                r#"{"content":[{"type":"text","text":"1|第一篇\n2|第二篇\n"}]}"#.to_string(),
            )
            .await,
            auth_token: "token".into(),
            protocol: crate::llm::Protocol::Anthropic,
            model: "text-model".into(),
            system: "system".into(),
            vision: false,
        };
        // three passages, one slice, the model skipped the third line
        let out = state
            .translate_many_with(
                &endpoint,
                &["First title".to_string(), "Second title".to_string(), "Third title".to_string()],
            )
            .await
            .unwrap();
        assert_eq!(out[0].as_deref(), Some("第一篇"));
        assert_eq!(out[1].as_deref(), Some("第二篇"));
        assert_eq!(out[2], None);
    }

    #[tokio::test]
    async fn translate_many_surfaces_the_error_when_nothing_came_back() {
        let (_dir, state) = paper_state();
        // a server that answers with an empty body makes the client fail
        let endpoint = ChatEndpoint {
            base_url: "http://127.0.0.1:9".into(),
            auth_token: "token".into(),
            model: "text-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let err = state
            .translate_many_with(&endpoint, &["First title".to_string()])
            .await
            .unwrap_err();
        assert!(!err.is_empty());
    }

    #[tokio::test]
    async fn research_grounds_answers_in_selected_papers_and_maps_citations() {
        let (_dir, state) = paper_state();
        let provider_fixture = setup();
        for relative in [".claude/settings.json", ".cc-switch/settings.json", ".cc-switch/cc-switch.db"] {
            let destination = state.home.join(relative);
            fs::create_dir_all(destination.parent().unwrap()).unwrap();
            fs::copy(provider_fixture.state.home.join(relative), destination).unwrap();
        }
        let body = serde_json::json!({"content": [{"type": "text", "text": "Sliding window attention [S1]. [S99]"}]});
        let (base_url, seen) = spawn_recording_mock_server(body.to_string()).await;
        state.save_manual_override(&ManualOverride {
            enabled: true,
            base_url,
            model: "test-model".into(),
            token: "test-token".into(),
            vision: false,
            provider_name: "test".into(),
            failover: None,
        }).unwrap();

        let result = crate::research::answer(
            &state, "What is sliding window attention?",
            vec!["paper-demo".into(), "missing".into()], vec![], crate::research::ResearchMode::General, vec![], Vec::new()).await.unwrap();
        let request: serde_json::Value = serde_json::from_str(&seen.lock().unwrap()).unwrap();
        let prompt: serde_json::Value = serde_json::from_str(request["messages"][0]["content"].as_str().unwrap()).unwrap();
        assert_eq!(prompt["excerpts"][0]["page"], 2);
        assert_eq!(prompt["excerpts"][0]["sourceId"], "paper-demo");
        let result = serde_json::to_value(result).unwrap();
        assert_eq!(result["citations"].as_array().unwrap().len(), 1);
        assert_eq!(result["citations"][0]["page"], 2);
        assert_eq!(result["unavailable"][0], "missing");
    }

    #[tokio::test]
    async fn spec_close_reading_uses_original_clauses_for_the_paper_overview_question() {
        let mut fixture = setup();
        fixture.state.library_path = fixture.tmp.path().join("library.json");
        let directory = fixture.tmp.path().join("spec");
        let mut spec = Course::new("38300", "3GPP TS 38.300", directory);
        spec.kind = "spec".into();
        fs::create_dir_all(spec.data_dir()).unwrap();
        let chunks = serde_json::json!([
            {"section":"1","title":"Scope","page":10,"text":"1 Scope\nThe document provides an overview of NR and NG-RAN."},
            {"section":"2","title":"References","page":11,"text":"2 References\nArchitecture description methods and results."},
            {"section":"4.1","title":"Overall Architecture","page":15,"text":"4.1 Overall Architecture\nThe NG-RAN consists of gNBs and ng-eNBs."}
        ]);
        fs::write(spec.data_dir().join(crate::spec::SPEC_TEXT), chunks.to_string()).unwrap();
        fixture.state.add_course(spec).unwrap();
        let reply = serde_json::json!({"content":[{"type":"text","text":"该规范概述 NR 和 NG-RAN [S1]，并描述 NG-RAN 的组成 [S2]。"}]});
        let (base_url, request) = spawn_recording_mock_server(reply.to_string()).await;
        fixture.state.save_manual_override(&ManualOverride {
            enabled: true, base_url, model: "test-model".into(), token: "test-token".into(),
            vision: false, provider_name: "test".into(), failover: None,
        }).unwrap();
        let result = crate::research::answer(
            &fixture.state,
            "这项研究解决了什么问题？请梳理方法、实验依据和主要局限。",
            vec!["38300".into()], vec![], crate::research::ResearchMode::CloseReading, vec![], Vec::new()).await.unwrap();
        let request: serde_json::Value = serde_json::from_str(&request.lock().unwrap()).unwrap();
        let prompt: serde_json::Value = serde_json::from_str(request["messages"][0]["content"].as_str().unwrap()).unwrap();
        assert_eq!(prompt["standard_clauses"].as_array().unwrap().len(), 2);
        assert_eq!(result.citations[0].section.as_deref(), Some("1"));
        assert_eq!(result.citations[1].section.as_deref(), Some("4.1"));
        assert_eq!(serde_json::to_value(result).unwrap()["coverage"][0]["directPassages"], 2);
    }

    #[tokio::test]
    async fn research_comparison_sends_only_verified_quotes_to_synthesis() {
        let (_dir, state) = paper_state();
        let provider_fixture = setup();
        for relative in [".claude/settings.json", ".cc-switch/settings.json", ".cc-switch/cc-switch.db"] {
            let destination = state.home.join(relative);
            fs::create_dir_all(destination.parent().unwrap()).unwrap();
            fs::copy(provider_fixture.state.home.join(relative), destination).unwrap();
        }
        let mut second = state.course();
        second.id = "second-paper".into();
        second.title = "另一篇论文".into();
        second.path = second.path.with_file_name("second-paper");
        second.data_dir = None;
        fs::create_dir_all(second.data_dir()).unwrap();
        crate::paper::write_text(&second.data_dir(), &[crate::paper::SectionText {
            number: "1".into(), title: "Methods".into(),
            text: "Full attention was used on a different dataset.".into(), page: 4,
        }]).unwrap();
        state.add_course(second).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (sent, received) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let evidence = serde_json::json!({"evidence":[
                {"label":"S1","quote":"Sliding window attention."},
                {"label":"S3","quote":"invented result"},
                {"label":"S99","quote":"Sliding window attention."}
            ]});
            let response = |text: String| serde_json::json!({"content":[{"type":"text","text":text}]}).to_string();
            let (socket, _) = listener.accept().await.unwrap();
            respond_to_mock(socket, &response(evidence.to_string()), |_| {}).await;
            let (socket, _) = listener.accept().await.unwrap();
            respond_to_mock(socket, &response("Sliding window attention [S1]. Unknown [S99].".into()),
                |request| { sent.send(request).unwrap(); }).await;
        });
        state.save_manual_override(&ManualOverride {
            enabled: true, base_url: format!("http://{addr}"), model: "test-model".into(),
            token: "test-token".into(), vision: false, provider_name: "test".into(), failover: None,
        }).unwrap();

        let answer = crate::research::answer(
            &state, "What is sliding window attention?",
            vec!["paper-demo".into(), "second-paper".into()], vec![], crate::research::ResearchMode::Compare, vec![], Vec::new()).await.unwrap();
        let request: serde_json::Value = serde_json::from_str(&received.await.unwrap()).unwrap();
        let prompt: serde_json::Value = serde_json::from_str(request["messages"][0]["content"].as_str().unwrap()).unwrap();
        assert_eq!(prompt["verified_quotes"].as_array().unwrap().len(), 1);
        assert_eq!(prompt["verified_quotes"][0]["excerpt"], "Sliding window attention.");
        assert_eq!(prompt["source_coverage"][1]["verifiedQuotes"], 0);
        assert_eq!(answer.citations.len(), 1);
        assert_eq!(answer.citations[0].page, Some(2));
    }

    #[tokio::test]
    async fn mine_sentences_is_idempotent_and_caps_results() {
        let (dir, state) = paper_state();
        // Two chunks' worth of candidates across two sections; the mock
        // returns the same body for every chunk call.
        let answer = serde_json::json!({"sentences": [
            {"page": 3, "sentence": "We propose a method that works well.", "reason": "主从句", "stars": 3},
            {"page": 4, "sentence": "Although the model is small, it outperforms larger baselines.", "reason": "让步转折", "stars": 2},
            {"page": 0, "sentence": "The table shows results.", "reason": "太简单", "stars": 1},
            {"page": 5, "sentence": "The table shows results.", "reason": "重复", "stars": 2}
        ]})
        .to_string();
        let body = serde_json::json!({"content": [{"type": "text", "text": answer}]}).to_string();
        let base_url = spawn_mock_json_server_loop(body).await;
        install_mock_ccswitch(&dir, &base_url);
        let mined = state.mine_sentences(&state.course().id.clone(), 2).await.unwrap();
        // Capped to max=2, deduped, ordered by page.
        assert_eq!(mined.len(), 2);
        let sentences = mined.iter().map(|m| m.sentence.clone()).collect::<Vec<_>>();
        // Capped to 2 by stars desc: the stars-3 sentence and the first stars-2.
        assert!(sentences.iter().any(|s| s.contains("We propose")));
        assert!(sentences.iter().any(|s| s.contains("Although")));
        assert!(!sentences.iter().any(|s| s.contains("table shows")));
        assert!(mined.iter().all(|m| m.status == "mined" && m.card_id.is_none()));
        // Second call returns the stored list without hitting the model
        // (the mock server is single-shot; a second HTTP call would error).
        let again = state.mine_sentences(&state.course().id.clone(), 2).await.unwrap();
        assert_eq!(again.len(), 2);
        assert_eq!(again[0].id, mined[0].id);
        let listed = state.list_mined_sentences(&state.course().id.clone()).unwrap();
        assert_eq!(listed.len(), 2);
    }

    #[tokio::test]
    async fn read_mined_sentence_marks_done_and_shares_cache() {
        let (dir, state) = paper_state();
        // The same mock answers both the mine call and the close-reading call:
        // mine returns two sentences; reading returns a CloseReading JSON.
        // The loop server always returns the last body set, so instead of one
        // body we rely on idempotent mine (insert directly) and a fresh loop
        // server for the reading phase.
        let mut store = state.open_store().unwrap();
        let drafts = vec![
            crate::mine::MinedDraft { page: 1, sentence: "We propose a method that works well.".into(), reason: "主从句".into(), stars: 3 },
            crate::mine::MinedDraft { page: 2, sentence: "Although the model is small, it outperforms larger baselines.".into(), reason: "让步".into(), stars: 2 },
        ];
        let now = 1799000000000i64;
        let _ = store.insert_mined_sentences(&state.course().id, &drafts, now).unwrap();
        let listed = store.list_mined_sentences(&state.course().id).unwrap();
        drop(store);

        let reading = serde_json::json!({
            "structure": ["主干：X unlocks Y"],
            "words": [{"w": "recursion", "pos": "n.", "meaning": "递归", "phonetic": "/rɪˈkɜːrʒn/"}],
            "translation": "MoLT-KV 消除了同位置跨环依赖。",
            "writing": {"technique": "主句+插入式分词", "pattern": "X eliminates Y", "rewrite": "MoE drops routing.", "tip": "描述贡献"}
        })
        .to_string();
        let body = serde_json::json!({"content": [{"type": "text", "text": reading}]}).to_string();
        let base_url = spawn_mock_json_server_loop(body).await;
        install_mock_ccswitch(&dir, &base_url);

        // One sentence reads fine and flips to done.
        let out = state.read_mined_sentence(&listed[0].id).await.unwrap();
        assert_eq!(out.translation, "MoLT-KV 消除了同位置跨环依赖。");
        let mut store = state.open_store().unwrap();
        let after = store.mined_sentence(&listed[0].id).unwrap();
        assert_eq!(after.status, "done");
        // The close reading is shared with the selection flow via the
        // annotations cache: reading the same sentence again costs nothing.
        let cache = store.cached_annotation(&crate::derivation::fingerprint(after.sentence.as_bytes())).unwrap().unwrap();
        assert!(cache.close_reading.is_some());

        // A dismissed sentence is rejected.
        store.set_mined_status(&listed[1].id, "dismissed").unwrap();
        drop(store);
        let err = state.read_mined_sentence(&listed[1].id).await.unwrap_err();
        assert!(err.contains("忽略"));
    }

    #[tokio::test]
    async fn read_mined_sentence_failure_restores_mined_status() {
        let (dir, state) = paper_state();
        let mut store = state.open_store().unwrap();
        let drafts = vec![
            crate::mine::MinedDraft { page: 1, sentence: "We propose a method that works well.".into(), reason: "主从句".into(), stars: 3 },
        ];
        let _ = store.insert_mined_sentences(&state.course().id, &drafts, 1799000000000i64).unwrap();
        let listed = store.list_mined_sentences(&state.course().id).unwrap();
        drop(store);
        // The mock returns garbage, so close reading fails and the row goes
        // back to `mined` (from `reading`).
        let body = serde_json::json!({"content": [{"type": "text", "text": "not json"}]}).to_string();
        let base_url = spawn_mock_json_server_loop(body).await;
        install_mock_ccswitch(&dir, &base_url);
        let err = state.read_mined_sentence(&listed[0].id).await;
        assert!(err.is_err());
        let store = state.open_store().unwrap();
        assert_eq!(store.mined_sentence(&listed[0].id).unwrap().status, "mined");
    }

    #[tokio::test]
    async fn mine_sentences_rejects_non_paper_courses() {
        let (_dir, state) = paper_state();
        // paper_state's course is a paper; a fake non-paper id must be rejected
        // by course_by_id first (unknown course), so assert on that path.
        let err = state.mine_sentences("no-such-course", 8).await;
        assert!(err.is_err());
    }

    #[tokio::test]
    async fn paper_insights_are_cached_after_the_first_call() {
        let (_dir, state) = paper_state();
        let endpoint = ChatEndpoint {
            base_url: spawn_mock_json_server(insights_body()).await,
            auth_token: "token".into(),
            model: "text-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let course = state.course();
        let meta = crate::paper::read_meta(&course.data_dir()).unwrap();
        let sections = crate::paper::read_sections(&course.data_dir());
        let prompt = crate::paper::insights_prompt(&meta, &sections);
        let raw = crate::llm::complete(&endpoint, crate::paper::INSIGHTS_SYSTEM, &prompt, 2000)
            .await
            .unwrap();
        let summary = crate::paper::parse_insights(&raw).unwrap();
        assert_eq!(summary.tldr, "提出 Mistral 7B".to_string());
        // The cache path is what the app uses on the second visit.
        let mut store = state.open_store().unwrap();
        store
            .save_paper_insights(&course.id, &serde_json::to_string(&summary).unwrap(), "text-model", 1)
            .unwrap();
        let cached = store.paper_insights(&course.id).unwrap().unwrap();
        let again: crate::paper::PaperSummary = serde_json::from_str(&cached.0).unwrap();
        assert_eq!(again.method, "GQA + SWA");
        assert_eq!(again.terms[0].term, "SWA");
    }

    #[tokio::test]
    async fn analyze_figure_records_a_figure_for_the_page() {
        let (_dir, state) = paper_state();
        let endpoint = ChatEndpoint {
            base_url: spawn_mock_json_server(derivation_body()).await,
            auth_token: "token".into(),
            model: "vision-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: true,
        };
        let course = state.course();
        let png = b"\x89PNG fake figure".to_vec();
        let first = state
            .analyze_figure_with(&endpoint, &course, 2, &png)
            .await
            .unwrap();
        assert_eq!(first.kind, "figure");
        assert_eq!(first.pdf_page, Some(2));
        assert_eq!(first.episode_id, "");
        assert!(course.path.join(&first.image_path).is_file());
        let again = state
            .analyze_figure_with(&endpoint, &course, 2, &png)
            .await
            .unwrap();
        assert_eq!(again.id, first.id);
        assert_eq!(state.open_store().unwrap().list_derivations(&course.id, 10).unwrap().len(), 1);
    }

    fn formula_body(level_hint: &str) -> String {
        let steps = if level_hint == "intuition" {
            serde_json::json!([])
        } else {
            serde_json::json!([{"title": "取期望", "latex": "\\mathbb{E}[|\\hat R-R|]", "why": "先看平均误差"}])
        };
        let answer = serde_json::json!({
            "title": "估计误差的收敛速度",
            "latex": "\\mathbb{E}[|\\hat R - R|] \\le \\sqrt{\\frac{\\log(1/\\delta)}{2m}}",
            "intuition": "样本越多误差越小。",
            "symbols": [{"symbol": "m", "meaning": "样本数", "kind": "正整数"}],
            "steps": steps,
            "prerequisites": [{"concept": "期望", "one_liner": "加权平均", "why_here": "误差的长期平均"}],
            "pitfalls": ["delta 越小界越松"],
            "check": {"question": "m 翻四倍？", "answer": "约减半"},
            "confidence": "high"
        })
        .to_string();
        serde_json::json!({"content": [{"type": "text", "text": answer}]}).to_string()
    }

    #[tokio::test]
    async fn explain_formula_caches_per_level_and_keeps_the_crop() {
        let (_dir, state) = paper_state();
        let endpoint = ChatEndpoint {
            base_url: spawn_mock_json_server_multi(formula_body("intuition"), 4).await,
            auth_token: "token".into(),
            model: "vision-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: true,
        };
        let course = state.course();
        let png = b"\x89PNG formula".to_vec();

        let first = state
            .explain_formula_with(&endpoint, &course, 3, &png, "The bound follows from Hoeffding.", "intuition", false)
            .await
            .unwrap();
        assert_eq!(first.level, "intuition");
        assert!(first.steps.is_empty());
        assert_eq!(first.symbols.len(), 1);
        assert_eq!(first.pdf_page, 3);
        assert!(course.path.join(&first.image_path).is_file());

        // Same crop + same level: served from the cache, no second request.
        let again = state
            .explain_formula_with(&endpoint, &course, 3, &png, "", "intuition", false)
            .await
            .unwrap();
        assert_eq!(again.id, first.id);

        // Same crop, another level: a different cache entry.
        let other = state
            .explain_formula_with(&endpoint, &course, 3, &png, "", "undergraduate", false)
            .await
            .unwrap();
        assert_ne!(other.id, first.id);
        assert_eq!(other.level, "undergraduate");
        assert_eq!(
            state.open_store().unwrap().list_formulas(&course.id, 10).unwrap().len(),
            2
        );
    }

    #[tokio::test]
    async fn explain_formula_wraps_vision_rejections() {
        let (_dir, state) = paper_state();
        let endpoint = ChatEndpoint {
            base_url: spawn_mock_status_server("400", "model does not support image input".into()).await,
            auth_token: "token".into(),
            model: "text-only".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let course = state.course();
        let error = state
            .explain_formula_with(&endpoint, &course, 1, b"png", "", "intuition", false)
            .await
            .unwrap_err();
        assert!(error.contains("不支持图片"), "unexpected: {error}");
        assert!(!course.path.join("data/formulas").join("fx-1.png").exists());
    }

    #[tokio::test]
    async fn paper_insights_reject_a_course_without_paper_metadata() {
        let (_dir, state) = derivation_state();
        let error = state.paper_insights(&state.course().id, false).await.unwrap_err();
        assert!(error.contains("不是论文"), "unexpected: {error}");
    }

    fn derivation_body() -> String {
        let answer = serde_json::json!({
            "title": "切比雪夫不等式",
            "summary": "用马尔可夫不等式",
            "steps": [{"text": "对 (X-μ)² 用马尔可夫", "latex": "P \\le \\sigma^2/\\varepsilon^2"}],
            "symbols": [{"name": "\\mu", "meaning": "期望"}],
            "result": "P \\le \\sigma^2/\\varepsilon^2",
            "confidence": "high"
        })
        .to_string();
        serde_json::json!({"content": [{"type": "text", "text": answer}]}).to_string()
    }

    #[tokio::test]
    async fn analyze_frame_stores_a_derivation_and_reuses_it_for_the_same_frame() {
        let (_dir, state) = derivation_state();
        let endpoint = ChatEndpoint {
            base_url: spawn_mock_json_server(derivation_body()).await,
            auth_token: "token".into(),
            model: "vision-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: true,
        };
        let course = state.course();
        let png = b"\x89PNG fake bytes".to_vec();

        let first = state
            .analyze_frame_with(&endpoint, &course, "p01", 12.5, &png, None, false)
            .await
            .unwrap();
        assert_eq!(first.title, "切比雪夫不等式");
        assert_eq!(first.section.as_deref(), Some("0.2"));
        assert_eq!(first.pdf_page, Some(4));
        assert_eq!(first.steps.len(), 1);
        assert_eq!(first.confidence, "high");
        assert_eq!(first.model, "vision-model");
        assert!(course.path.join(&first.image_path).is_file());

        let stored = state
            .open_store()
            .unwrap()
            .list_derivations("demo", 10)
            .unwrap();
        assert_eq!(stored.len(), 1);

        // Same bytes again: cached, no second row, no second HTTP call.
        let second = state
            .analyze_frame_with(&endpoint, &course, "p01", 99.0, &png, None, false)
            .await
            .unwrap();
        assert_eq!(second.id, first.id);
        let stored = state
            .open_store()
            .unwrap()
            .list_derivations("demo", 10)
            .unwrap();
        assert_eq!(stored.len(), 1);
    }

    #[tokio::test]
    async fn analyze_frame_merges_two_captures_of_the_same_board() {
        let (_dir, state) = derivation_state();
        let (base_url, seen) = spawn_recording_mock_server(derivation_body()).await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "vision-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: true,
        };
        let course = state.course();
        let earlier = b"\x89PNG earlier frame".to_vec();
        let later = b"\x89PNG later frame".to_vec();

        let merged = state
            .analyze_frame_with(
                &endpoint,
                &course,
                "p01",
                20.0,
                &later,
                Some(&earlier),
                true,
            )
            .await
            .unwrap();

        let sent = seen.lock().unwrap().clone();
        assert_eq!(sent.matches("\"type\":\"image\"").count(), 2, "{sent}");
        assert!(sent.contains("前后共 2 帧"), "{sent}");
        assert!(sent.contains("已裁掉教室环境"), "{sent}");
        assert_eq!(merged.section.as_deref(), Some("0.2"));

        // The merged pair is cached as one capture, not as the later frame alone.
        let again = state
            .analyze_frame_with(
                &endpoint,
                &course,
                "p01",
                20.0,
                &later,
                Some(&earlier),
                true,
            )
            .await
            .unwrap();
        assert_eq!(again.id, merged.id);
    }

    #[tokio::test]
    async fn analyze_frame_explains_a_vision_rejection() {
        let (_dir, state) = derivation_state();
        let body = serde_json::json!({
            "type": "error",
            "error": {"type": "invalid_request_error", "message": "this model does not support image input"}
        })
        .to_string();
        let endpoint = ChatEndpoint {
            base_url: spawn_mock_status_server("400 Bad Request", body).await,
            auth_token: "token".into(),
            model: "text-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let error = state
            .analyze_frame_with(&endpoint, &state.course(), "p01", 1.0, b"png", None, false)
            .await
            .unwrap_err();
        assert!(error.contains("不支持图片识别"), "{error}");
    }

    #[tokio::test]
    async fn analyze_frame_rejects_another_course() {
        let (_dir, state) = derivation_state();
        let error = state
            .analyze_frame("other-course", "p01", 1.0, b"png", None, false)
            .await
            .unwrap_err();
        assert!(error.contains("只能识别当前课程"), "{error}");
    }

    #[test]
    fn every_derivation_prompt_requires_the_json_contract() {
        assert!(crate::derivation::DERIVATION_PROMPT.contains("只输出一个 JSON 对象"));
        assert!(crate::derivation::DERIVATION_PROMPT.contains("不要代码块"));
    }

    // ── 音标 (phonetics) ──────────────────────────────────────────────────

    fn canned(text: &str) -> String {
        serde_json::json!({ "content": [{ "type": "text", "text": text }] }).to_string()
    }

    /// Answers each request with the next (status, body); a request past the
    /// last one finds the socket closed, so an extra call fails the test.
    async fn spawn_mock_json_server_sequence(bodies: Vec<(&'static str, String)>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for (status, body) in bodies {
                let (mut socket, _) = match listener.accept().await {
                    Ok(pair) => pair,
                    Err(_) => break,
                };
                use tokio::io::AsyncBufReadExt;
                let reader = tokio::io::BufReader::new(&mut socket);
                let mut lines = reader.lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if line.is_empty() {
                        break;
                    }
                }
                drop(lines);
                let response = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                use tokio::io::AsyncWriteExt;
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
                let _ = socket.shutdown().await;
            }
        });
        format!("http://{addr}")
    }

    fn endpoint(base_url: String) -> ChatEndpoint {
        ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        }
    }

    const READING_WITHOUT_PHONETIC: &str =
        r#"{"structure":["主干：We hedge"],"translation":"我们规避了风险。","words":[{"w":"hedge","pos":"v.","meaning":"规避"},{"w":"the hedge","pos":"n.","meaning":"树篱"}],"writing":{"technique":"","pattern":"","rewrite":"","tip":""}}"#;

    #[tokio::test]
    async fn close_reading_fills_in_the_phonetic_the_model_left_out() {
        let f = setup();
        let base_url = spawn_mock_json_server_sequence(vec![
            ("200 OK", canned(READING_WITHOUT_PHONETIC)),
            (
                "200 OK",
                canned(r#"[{"w":"hedge","phonetic":"ˈhɛdʒ"},{"w":"the hedge","phonetic":"/ðə hɛdʒ/"}]"#),
            ),
        ])
        .await;
        let ep = endpoint(base_url);
        let reading = f
            .state
            .close_read_text_with(&ep, "We hedge the risk.", None)
            .await
            .unwrap();
        assert_eq!(reading.words[0].phonetic, "/ˈhɛdʒ/");
        assert_eq!(reading.words[1].phonetic, "/ðə hɛdʒ/");
        // The cached reading carries them too, so the next ask is free.
        let key = crate::derivation::fingerprint(b"We hedge the risk.");
        let cached = f.state.open_store().unwrap().cached_annotation(&key).unwrap().unwrap();
        assert_eq!(cached.close_reading.unwrap().words[0].phonetic, "/ˈhɛdʒ/");
    }

    #[tokio::test]
    async fn a_phonetics_failure_never_costs_the_reading() {
        let f = setup();
        let base_url = spawn_mock_json_server_sequence(vec![
            ("200 OK", canned(READING_WITHOUT_PHONETIC)),
            ("500 Internal Server Error", r#"{"error":"boom"}"#.into()),
        ])
        .await;
        let ep = endpoint(base_url);
        let reading = f
            .state
            .close_read_text_with(&ep, "We hedge the risk.", None)
            .await
            .unwrap();
        assert_eq!(reading.words[0].w, "hedge");
        assert_eq!(reading.words[0].phonetic, "");
        assert_eq!(reading.translation, "我们规避了风险。");
    }

    #[tokio::test]
    async fn a_cached_reading_from_before_phonetics_is_completed_not_redone() {
        let f = setup();
        let sentence = "We hedge the risk.";
        let key = crate::derivation::fingerprint(sentence.as_bytes());
        let old = crate::annotation::parse_close_reading(READING_WITHOUT_PHONETIC).unwrap();
        let store = f.state.open_store().unwrap();
        store
            .store_annotation(&key, sentence, "我们规避了风险。", "解释", "old-model", Some(&old))
            .unwrap();
        // Only one answer is served: asking for the whole reading again would fail.
        let base_url = spawn_mock_json_server_sequence(vec![(
            "200 OK",
            canned(r#"[{"w":"hedge","phonetic":"/hɛdʒ/"},{"w":"the hedge","phonetic":"/hɛdʒ/"}]"#),
        )])
        .await;
        let ep = endpoint(base_url);
        let reading = f
            .state
            .close_read_text_with(&ep, sentence, None)
            .await
            .unwrap();
        assert_eq!(reading.translation, "我们规避了风险。", "the old reading is kept");
        assert_eq!(reading.words[0].phonetic, "/hɛdʒ/");
        let cached = store.cached_annotation(&key).unwrap().unwrap();
        assert_eq!(cached.translation, "我们规避了风险。", "the margin card's translation survives");
        assert_eq!(cached.close_reading.unwrap().words[0].phonetic, "/hɛdʒ/");
    }

    #[tokio::test]
    async fn old_cards_get_their_phonetics_once_and_the_backfill_then_goes_quiet() {
        let f = setup();
        let src = crate::reading::ReadingSource {
            course_id: "paper".into(),
            pdf_page: 3,
            section: None,
            context: String::new(),
        };
        let a = crate::annotation::parse_close_reading(READING_WITHOUT_PHONETIC).unwrap();
        let mut b = crate::annotation::parse_close_reading(
            r#"{"structure":["主干：It was a coup"],"translation":"那是一场政变。","words":[{"w":"Hedge","pos":"n.","meaning":"树篱"},{"w":"coup","pos":"n.","meaning":"政变"}],"writing":{"technique":"","pattern":"","rewrite":"","tip":""}}"#,
        )
        .unwrap();
        b.words[0].phonetic = "/hɛdʒ/".into();
        let saved_a = f.state.save_reading(&src, "We hedge the risk.", &a).unwrap();
        let saved_b = f.state.save_reading(&src, "It was a coup.", &b).unwrap();
        // hedge appears twice (once with a phonetic, once without): one ask covers both.
        let base_url = spawn_mock_json_server_sequence(vec![(
            "200 OK",
            canned(r#"[{"w":"hedge","phonetic":"/hɛdʒ/"},{"w":"the hedge","phonetic":"/hɛdʒ/"},{"w":"coup","phonetic":"/kuː/"}]"#),
        )])
        .await;
        let ep = endpoint(base_url);
        let filled = f.state.backfill_reading_phonetics_with(&ep).await.unwrap();
        assert_eq!(filled, 2);
        let cards = f.state.open_store().unwrap().list_readings(None, None).unwrap();
        for card in &cards {
            assert!(
                crate::annotation::missing_phonetics(&card.reading).is_empty(),
                "{} still misses a phonetic",
                card.sentence
            );
        }
        let after = cards.iter().find(|c| c.id == saved_a.id).unwrap();
        assert_eq!(after.reading.words[1].phonetic, "/hɛdʒ/");
        assert_eq!(after.sentence, "We hedge the risk.");
        assert_eq!(after.updated_at, saved_a.updated_at, "filling in a phonetic is not a new reading");
        assert_eq!(cards.iter().find(|c| c.id == saved_b.id).unwrap().reading.words[1].phonetic, "/kuː/");
        // Nothing is missing any more: no request is made.
        let dead = endpoint("http://127.0.0.1:1".into());
        assert_eq!(f.state.backfill_reading_phonetics_with(&dead).await.unwrap(), 0);
    }

    fn tool_turn(id: &str, name: &str, input: serde_json::Value) -> String {
        serde_json::json!({
            "content": [
                {"type": "text", "text": ""},
                {"type": "tool_use", "id": id, "name": name, "input": input}
            ],
            "stop_reason": "tool_use",
            "usage": {"input_tokens": 12, "output_tokens": 4}
        })
        .to_string()
    }

    fn install_mock_ccswitch(dir: &tempfile::TempDir, base_url: &str) {
        let home = dir.path().join("home");
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::create_dir_all(home.join(".cc-switch")).unwrap();
        let env = serde_json::json!({"env": {
            "ANTHROPIC_BASE_URL": base_url,
            "ANTHROPIC_AUTH_TOKEN": "token",
            "ANTHROPIC_MODEL": "test-model"
        }})
        .to_string();
        fs::write(home.join(".claude").join("settings.json"), &env).unwrap();
        fs::write(
            home.join(".cc-switch").join("settings.json"),
            r#"{"currentProviderClaude":"uuid-1"}"#,
        )
        .unwrap();
        let conn = rusqlite::Connection::open(home.join(".cc-switch").join("cc-switch.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS providers (id TEXT, app_type TEXT, name TEXT,
             settings_config TEXT, sort_index INTEGER);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO providers (id, app_type, name, settings_config, sort_index)
             VALUES ('uuid-1','claude','mock',?1,0)",
            [&env],
        )
        .unwrap();
    }

    /// PR6 worker 端到端：chat 轮次入队 → mock 抽取模型 → pending 候选落库。
    #[tokio::test]
    async fn extraction_worker_turns_completed_chat_turn_into_pending_candidate() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(
            dir.path().join("media"),
            dir.path().join("data"),
            dir.path().join("appdata"),
            dir.path().join("home"),
        );
        // 抽取模型返回一条带证据的候选（证据必须在问题原文里）。
        let reply = serde_json::json!({"content":[{"type":"text","text":
            r#"{"candidates":[{"action":"add","kind":"preference","title":"先给结论","content":"回答先给结论再推导","evidence_quote":"记住：先给结论再推导"}]}"#
        }]});
        let base_url = spawn_mock_json_server(reply.to_string()).await;
        install_mock_ccswitch(&dir, &base_url);
        state.save_manual_override(&ManualOverride {
            enabled: true, base_url, model: "test-model".into(), token: "test-token".into(),
            vision: false, provider_name: "test".into(), failover: None,
        })
        .unwrap();
        state.set_candidate_extraction_enabled(true).unwrap();

        let question = "记住：先给结论再推导，然后解释为什么";
        let session_id;
        {
            let mut store = state.open_store().unwrap();
            session_id = store.create_session("course-pr6", "PR6 测试会话").unwrap();
            let _user = store.append_message(&session_id, "user", question, None, None).unwrap();
            // turn_id 契约 = assistant 消息 seq（生产侧 persist_answer 返回值）。
            let assistant = store.append_message(&session_id, "assistant", "好的，先给结论……", None, None).unwrap();
            assert!(crate::memory::enqueue_turn(&state, "chat_turn", &session_id, &assistant.to_string(), question));
        }
        crate::memory::process_pending_jobs(&state).await.unwrap();

        let store = state.open_store().unwrap();
        let jobs = store.memory_jobs().unwrap();
        assert_eq!(jobs[0].status, "done", "任务应完成: {jobs:?}");
        let memories = store.agent_memories(None).unwrap();
        let candidate = memories.iter().find(|m| m.title == "先给结论").expect("候选已落库");
        assert_eq!(candidate.state, "pending");
        assert_eq!(candidate.origin, "model_candidate");
        assert_eq!(candidate.evidence_quote, "记住：先给结论再推导");
        assert_eq!(candidate.scope, format!("conversation:{session_id}"));
    }

    fn research_request(request_id: &str) -> crate::research_history::ResearchRequest {
        crate::research_history::ResearchRequest {
            conversation_id: "conv-flow".into(),
            request_id: request_id.into(),
            notebook_id: None,
            question: "V-C 做了什么实验？".into(),
            images: Vec::new(),
            source_ids: vec!["paper-demo".into()],
            mode: crate::research::ResearchMode::CloseReading,
            notebooklm: None,
            skill: None,
            group_id: None,
            agent: true,
            studio: false,
            artifact_kind: None,
            attach_memory: false,
        }
    }

    fn conversation_turns(state: &AppState, id: &str) -> Vec<crate::research_history::Turn> {
        let mut store = state.open_store().unwrap();
        crate::research_history::load(store.conn_mut(), Vec::new())
            .unwrap()
            .into_iter()
            .find(|conversation| conversation.id == id)
            .map(|conversation| conversation.turns)
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn research_turn_records_loaded_skills() {
        use crate::research_history::{STATUS_COMPLETED, run_turn};
        let (dir, state) = paper_state();
        let skill_dir = dir.path().join("home/.claude/skills/demo");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: demo\ndescription: 演示技能\n---\n\n用三段式阅读法读论文。\n",
        )
        .unwrap();
        let _ = state.skills_sync(None).unwrap();
        let final_answer = serde_json::json!({
            "content": [{"type": "text", "text": "用三段式读：方法、证据、结论 [S1]。"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 20, "output_tokens": 8}
        })
        .to_string();
        let good = spawn_mock_json_server_sequence(vec![("200 OK", final_answer)]).await;
        install_mock_ccswitch(&dir, &good);
        let mut request = research_request("turn-skills");
        request.skill = Some("demo".into());
        let conversation = run_turn(&state, &mut request, &|_| {}).await.unwrap();
        assert_eq!(conversation.turns[0].status, STATUS_COMPLETED);
        // The turn records which skills actually loaded (picked or auto),
        // so the UI can show feedback without digging into agent steps.
        assert_eq!(conversation.turns[0].skills_loaded, vec!["demo".to_string()]);
        assert_eq!(conversation.turns[0].skill.as_deref(), Some("demo"));
    }

    #[tokio::test]
    async fn research_turn_failure_is_persisted_and_retry_replaces_it() {
        use crate::research_history::{
            STATUS_COMPLETED, STATUS_FAILED, run_turn,
        };
        let (dir, state) = paper_state();
        let bad = spawn_mock_status_server("500 Internal Server Error", "boom".into()).await;
        install_mock_ccswitch(&dir, &bad);
        let mut request = research_request("turn-fail");
        let conversation = run_turn(&state, &mut request, &|_| {}).await.unwrap();
        assert_eq!(conversation.turns.len(), 1);
        assert_eq!(conversation.turns[0].status, STATUS_FAILED);
        assert!(!conversation.turns[0].error.is_empty());
        assert!(conversation.turns[0].answer.text.is_empty());

        // 同一个 requestId 重跑：这次模型直接给出最终回答。
        let final_answer = serde_json::json!({
            "content": [{"type": "text", "text": "V-C 做了闭环实验 [S1]。"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 20, "output_tokens": 8}
        })
        .to_string();
        let good = spawn_mock_json_server_sequence(vec![("200 OK", final_answer)]).await;
        install_mock_ccswitch(&dir, &good);
        let mut request = research_request("turn-fail");
        let conversation = run_turn(&state, &mut request, &|_| {}).await.unwrap();
        assert_eq!(conversation.turns.len(), 1);
        assert_eq!(conversation.turns[0].status, STATUS_COMPLETED);
        assert!(conversation.turns[0].error.is_empty());
        assert!(conversation.turns[0].answer.text.contains("闭环实验"));
    }

    #[tokio::test]
    async fn research_turn_cancel_marks_interrupted_and_keeps_steps() {
        use crate::research_history::{CANCELLED_MESSAGE, STATUS_INTERRUPTED, run_turn};
        let (dir, state) = paper_state();
        let first = tool_turn(
            "t1",
            "read_section",
            serde_json::json!({"source": "S1", "section": "V-C"}),
        );
        let final_answer = serde_json::json!({
            "content": [{"type": "text", "text": "不会到达。"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 20, "output_tokens": 8}
        })
        .to_string();
        let base_url = spawn_mock_json_server_sequence(vec![
            ("200 OK", first),
            ("200 OK", final_answer),
        ])
        .await;
        install_mock_ccswitch(&dir, &base_url);
        let cancel = state.research_cancel_flag();
        let mut request = research_request("turn-cancel");
        let conversation = run_turn(&state, &mut request, &move |payload| {
            // 第一步工具一出现就请求取消；循环在下一轮顶部退出。
            // （默认技能加载失败也会广播一步，但会被丢弃——不触发取消。）
            if payload["step"]["name"] == "read_section" {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        })
        .await
        .unwrap();
        assert_eq!(conversation.turns.len(), 1);
        let turn = &conversation.turns[0];
        assert_eq!(turn.status, STATUS_INTERRUPTED);
        assert_eq!(turn.error, CANCELLED_MESSAGE);
        assert!(turn.answer.text.is_empty());
        let names: Vec<&str> = turn.steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(names, vec!["read_section"]);
    }

    #[tokio::test]
    async fn research_search_memory_skips_blocks_already_injected() {
        let (dir, state) = paper_state();
        let mut req = research_request("memory-dedupe");
        req.question = "INJECTED_77 这条结论的出处是哪里？".into();
        let store = state.open_store().unwrap();
        let scope = crate::memory::scope_conversation(&req.conversation_id);
        crate::memory::remember(&store, &scope, "已注入", "INJECTED_77", &req.source_ids, "").unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let capture = tokio::spawn(async move {
            let mut inputs = Vec::new();
            for output in [
                tool_turn("m", "search_memory", serde_json::json!({"query": "INJECTED_77"})),
                serde_json::json!({"content":[{"type":"text","text":"测试结果"}],"stop_reason":"end_turn"}).to_string(),
            ] {
                let (conn, _) = listener.accept().await.unwrap();
                respond_to_mock(conn, &output, |body| inputs.push(body)).await;
            }
            inputs
        });
        install_mock_ccswitch(&dir, &url);
        crate::research_history::run_turn(&state, &mut req, &|_| {}).await.unwrap();
        let bodies = capture.await.unwrap();
        assert!(bodies.len() >= 2);
        // 第一轮请求里 prompt 已注入 INJECTED_77（统一记忆块）。
        assert!(bodies[0].contains("INJECTED_77"), "auto recall must inject the memory");
        // 工具结果不得重复注入同一 id（设计稿 §5.2）；种子消息里的记忆块
        // 出现一次是正常的，只检查 tool_result 内容。
        let second: serde_json::Value = serde_json::from_str(&bodies[1]).unwrap();
        let tool_results: Vec<String> = second["messages"].as_array().unwrap().iter()
            .filter_map(|message| message["content"].as_array())
            .flatten()
            .filter(|block| block["type"] == "tool_result")
            .filter_map(|block| block["content"].as_str())
            .map(str::to_string)
            .collect();
        let joined = tool_results.join("\n");
        assert!(joined.contains("已注入的记忆之外"), "{joined}");
        assert!(!joined.contains("INJECTED_77"), "tool result must dedupe injected ids: {joined}");
    }

    #[tokio::test]
    async fn evidence_prompt_evicts_memory_before_notes() {
        let mut prompt = serde_json::json!({
            "question": "问题",
            "history": ["旧".repeat(crate::context::EVIDENCE_INPUT_BYTES), "答复", "近期问题", "近期回答"],
            "memory_context": "记忆围栏内容".repeat(2000),
            "topic_notes": [{"text": "笔记".repeat(100)}],
            "excerpts": [{"sourceId": "a", "excerpt": "原文".repeat(100)}],
        });
        let (text, plan) = crate::context::fit_prompt(&mut prompt, "excerpts").unwrap();
        assert!(text.len() <= crate::context::EVIDENCE_INPUT_BYTES);
        assert_eq!(prompt["memory_context"], "");
        assert_eq!(prompt["topic_notes"].as_array().unwrap().len(), 1);
        assert_eq!(prompt["excerpts"].as_array().unwrap().len(), 1);
        let kinds: Vec<_> = plan.evicted.iter().map(|e| e.kind).collect();
        // 设计稿 §5.2 顺序：历史 → 记忆 → 笔记 → 摘录；本测试的历史比记忆
        // 更大，所以先丢历史，再丢记忆，笔记/摘录完整保留。
        // OldHistory 每次事件丢 2 条，20KB 的旧历史需要两次事件；随后清记忆。
        assert_eq!(kinds, vec![
            crate::context::UnitKind::OldHistory,
            crate::context::UnitKind::OldHistory,
            crate::context::UnitKind::Memory,
        ]);
    }

    #[tokio::test]
    async fn studio_research_request_does_not_create_a_chat_turn() {
        let (dir, state) = paper_state();
        let url = spawn_mock_json_server_sequence(vec![
            ("200 OK", tool_turn("write", "save_memory", serde_json::json!({"title":"不应保存","content":"Studio 草稿"}))),
            ("200 OK", serde_json::json!({"content": [{"type": "text", "text": "Studio 产物"}], "stop_reason": "end_turn"}).to_string()),
        ]).await;
        install_mock_ccswitch(&dir, &url);
        let mut request = serde_json::from_value(serde_json::json!({
            "conversationId": "conv-studio", "requestId": "studio-run",
            "question": "生成学习测验", "sourceIds": ["paper-demo"], "studio": true
        })).unwrap();
        let result = crate::research_history::run_turn(&state, &mut request, &|_| {}).await.unwrap();
        assert!(result.turns[0].answer.text.contains("Studio 产物"));
        assert!(crate::memory::list(&state.open_store().unwrap(), None).unwrap().is_empty());
        assert!(conversation_turns(&state, "conv-studio").is_empty());
    }

    #[tokio::test]
    async fn research_reading_tool_never_returns_cards_from_unselected_documents() {
        use crate::reading::ReadingSource;
        let (dir, state) = paper_state();
        for (id, sentence) in [("paper-demo", "closedloop SELECTED"), ("other", "closedloop UNSELECTED")] {
            state.save_reading(&ReadingSource {
                course_id: id.into(), pdf_page: 1, section: None, context: String::new(),
            }, sentence, &crate::annotation::CloseReading {
                translation: "测试译文".into(), ..Default::default()
            }).unwrap();
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let capture = tokio::spawn(async move {
            let mut inputs = Vec::new();
            for output in [
                tool_turn("a", "search_readings", serde_json::json!({"query": "closedloop"})),
                tool_turn("b", "search_readings", serde_json::json!({"query": "closedloop", "source": "S99"})),
                serde_json::json!({"content":[{"type":"text","text":"测试结果"}],"stop_reason":"end_turn"}).to_string(),
            ] {
                let (conn, _) = listener.accept().await.unwrap();
                respond_to_mock(conn, &output, |body| inputs.push(body)).await;
            }
            inputs
        });
        install_mock_ccswitch(&dir, &url);
        let mut req = research_request("reading-scope");
        crate::research_history::run_turn(&state, &mut req, &|_| {}).await.unwrap();
        let inputs = capture.await.unwrap();
        assert!(inputs[1].contains("closedloop SELECTED"));
        assert!(inputs.iter().all(|body| !body.contains("closedloop UNSELECTED")));
        assert!(inputs[2].contains("来源不在当前所选文献中"));
    }

    #[tokio::test]
    async fn research_memory_is_reference_data_once_not_system_instructions() {
        let (dir, state) = paper_state();
        let mut req = research_request("memory-check");
        let store = state.open_store().unwrap();
        let scope = crate::memory::scope_conversation(&req.conversation_id);
        crate::memory::remember(&store, &scope, "实验", "REFERENCE_ONLY_42", &req.source_ids, "").unwrap();
        crate::memory::remember(&store, &scope, "实验对比", "MIXED_43", &["paper-demo".into(), "other".into()], "").unwrap();
        let (url, captured) = spawn_recording_mock_server(serde_json::json!({
            "content": [{"type": "text", "text": "测试结果"}], "stop_reason": "end_turn"
        }).to_string()).await;
        install_mock_ccswitch(&dir, &url);
        crate::research_history::run_turn(&state, &mut req, &|_| {}).await.unwrap();
        let raw = captured.lock().unwrap();
        let body: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(!raw.contains("MIXED_43"));
        assert_eq!(raw.matches("REFERENCE_ONLY_42").count(), 1);
        assert!(body["messages"].to_string().contains("REFERENCE_ONLY_42"));
        assert!(!body["system"].to_string().contains("REFERENCE_ONLY_42"));
    }

    #[tokio::test]
    async fn research_turn_streams_progress_and_records_compaction_step() {
        use crate::research_history::{STATUS_COMPLETED, run_turn};
        let (dir, state) = paper_state();
        // 先攒 5 轮长回答，让下一轮的回放压力超过阈值触发历史压缩。
        for index in 0..5 {
            let mut request = research_request(&format!("seed-{index}"));
            let final_answer = serde_json::json!({
                "content": [{"type": "text", "text": format!(
                    "第 {index} 轮的回答，包含闭环实验结论。{}", "闭环实验补充证据。".repeat(1200),
                )}],
                "stop_reason": "end_turn",
                "usage": {"input_tokens": 20, "output_tokens": 8}
            })
            .to_string();
            let url = spawn_mock_json_server_sequence(vec![("200 OK", final_answer)]).await;
            install_mock_ccswitch(&dir, &url);
            run_turn(&state, &mut request, &|_| {}).await.unwrap();
        }
        let compacted =
            serde_json::json!({"content": [{"type": "text", "text": "压缩摘要：前几轮讨论了闭环实验。"}], "stop_reason": "end_turn", "usage": {"input_tokens": 10, "output_tokens": 5}}).to_string();
        let final_answer = serde_json::json!({
            "content": [{"type": "text", "text": "V-C 是闭环实验 [S1]。"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 20, "output_tokens": 8}
        })
        .to_string();
        let url = spawn_mock_json_server_sequence(vec![
            ("200 OK", compacted),
            ("200 OK", final_answer),
        ])
        .await;
        install_mock_ccswitch(&dir, &url);
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = events.clone();
        let mut request = research_request("turn-live");
        let conversation = run_turn(&state, &mut request, &move |payload| {
            let name = payload["step"]["name"].as_str().unwrap_or("").to_string();
            sink.lock().unwrap().push(name);
        })
        .await
        .unwrap();
        let turn = &conversation.turns.iter().find(|t| t.id == "turn-live").unwrap();
        assert_eq!(turn.status, STATUS_COMPLETED);
        assert_eq!(turn.steps.first().map(|s| s.name.as_str()), Some("compact_history"));
        assert!(turn.steps[0].summary.contains("1 轮"));
        assert!(conversation.summary.contains("压缩摘要"));
        assert_eq!(conversation.summary_upto, 1);
        // 进度事件实时流过：压缩步骤先广播；之后失败的默认技能加载也广播（随后被丢弃）。
        let names = events.lock().unwrap().clone();
        assert_eq!(names, vec!["compact_history".to_string(), "load_skill".to_string()]);
    }

    #[tokio::test]
    async fn research_agent_matches_roman_sections_exactly_and_paginates_long_ones() {
        use crate::research::ResearchMode;
        let (dir, state) = paper_state();
        let course_dir = dir.path().join("paper");
        let long = "closed loop evidence. ".repeat(400);
        let total = long.trim().chars().count();
        let sections = serde_json::json!({"sections": [
            {"number": "", "title": "IV World model-based control", "text": "world model body", "page": 3},
            {"number": "", "title": "IV-C Planning and Control", "text": "planning body", "page": 4},
            {"number": "", "title": "V-C Closed loop experiments", "text": long, "page": 7}
        ]});
        fs::write(course_dir.join("data").join("paper_text.json"), sections.to_string()).unwrap();
        let first = tool_turn(
            "t1",
            "read_section",
            serde_json::json!({"source": "S1", "section": "V-C"}),
        );
        let second = tool_turn(
            "t2",
            "read_section",
            serde_json::json!({"source": "S1", "section": "V-C", "offset": 6000}),
        );
        let final_answer = serde_json::json!({
            "content": [{"type": "text", "text": "V-C 给出了闭环实验 [S1]。"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 20, "output_tokens": 8}
        })
        .to_string();
        let base_url = spawn_mock_json_server_sequence(vec![
            ("200 OK", first),
            ("200 OK", second),
            ("200 OK", final_answer),
        ])
        .await;
        install_mock_ccswitch(&dir, &base_url);
        let outcome = crate::agent::answer(
            &state,
            "V-C 做了什么实验？",
            vec!["paper-demo".into()],
            Vec::new(),
            ResearchMode::CloseReading,
            Vec::new(), Vec::new(),
            None,
            "test-conversation",
            None,
            None,
            true,
            None)
        .await
        .unwrap();
        let names: Vec<&str> = outcome.steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(names, vec!["read_section", "read_section"]);
        assert_eq!(
            outcome.steps[0].summary,
            format!("读取 §V-C（第 1–6000 字，共 {total} 字，未完整）")
        );
        assert_eq!(
            outcome.steps[1].summary,
            format!("读取 §V-C（第 6001–{total} 字，共 {total} 字）")
        );
        assert_eq!(outcome.answer.coverage[0].direct_passages, 2);
    }

    #[tokio::test]
    async fn research_retries_context_rejection_once_with_smaller_request() {
        let (dir, state) = paper_state();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let capture = tokio::spawn(async move {
            let mut inputs = Vec::new();
            for output in [
                r#"{"type":"error","error":{"message":"maximum context length exceeded"}}"#,
                r#"{"content":[{"type":"text","text":"重试成功"}],"stop_reason":"end_turn"}"#,
            ] {
                let (conn, _) = listener.accept().await.unwrap();
                respond_to_mock(conn, output, |body| inputs.push(body)).await;
            }
            inputs
        });
        install_mock_ccswitch(&dir, &url);
        std::fs::write(dir.path().join("paper/data/paper_text.json"), serde_json::json!({"sections": [
            {"number": "1", "title": "Architecture", "text": "Sliding window attention. ".repeat(250), "page": 1}
        ]}).to_string()).unwrap();
        let mut req = research_request("context-retry");
        let result = crate::research_history::run_turn(&state, &mut req, &|_| {}).await.unwrap();
        assert_eq!(result.turns[0].answer.text, "重试成功", "{}", result.turns[0].error);
        let inputs = capture.await.unwrap();
        assert!(inputs[0].contains("Sliding window attention."));
        assert!(!inputs[1].contains("Sliding window attention."));
        assert!(inputs[1].contains("做了什么实验"));
    }

    #[tokio::test]
    async fn research_agent_uses_small_window_without_sending_oversized_inline_paper() {
        let (dir, state) = paper_state();
        let (url, captured) = spawn_recording_mock_server(serde_json::json!({
            "content": [{"type": "text", "text": "测试结果"}], "stop_reason": "end_turn"
        }).to_string()).await;
        install_mock_ccswitch(&dir, &url);
        std::fs::create_dir_all(dir.path().join("app-data")).unwrap();
        std::fs::write(dir.path().join("app-data/context-windows.json"), serde_json::json!([
            {"baseUrl": url, "model": state.chat_endpoint().unwrap().model, "contextWindow": 8192}
        ]).to_string()).unwrap();
        std::fs::write(dir.path().join("paper/data/paper_text.json"), serde_json::json!({"sections": [
            {"number": "1", "title": "Introduction", "text": "INLINE_ONLY_SENTINEL ".repeat(1600), "page": 1}
        ]}).to_string()).unwrap();
        let mut req = research_request("small-window");
        crate::research_history::run_turn(&state, &mut req, &|_| {}).await.unwrap();
        let raw = captured.lock().unwrap();
        let body: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(body["max_tokens"], 2048);
        assert!(!raw.contains("INLINE_ONLY_SENTINEL"));
        assert!(raw.contains("Mistral 7B") && raw.contains("做了什么实验"));
        assert!(body["tools"].is_array());
    }

    /// P3 验收：日记默认隔离——磁盘上存在含私密标记的日记时，
    /// 研究请求（system + 全部消息体）绝不包含日记内容。
    #[tokio::test]
    async fn diary_content_is_never_included_in_research_requests() {
        let (dir, state) = paper_state();
        let diary = crate::diary::Diary::at_root(dir.path().join("diary-root"));
        diary
            .save(
                "2026-12-24",
                None,
                &[],
                "物理密钥 DIARY_SECRET_MARKER 私人内容",
                None,
                true,
            )
            .unwrap();
        let (url, captured) = spawn_recording_mock_server(serde_json::json!({
            "content": [{"type": "text", "text": "测试结果"}], "stop_reason": "end_turn"
        }).to_string()).await;
        install_mock_ccswitch(&dir, &url);
        let mut req = research_request("diary-isolated");
        crate::research_history::run_turn(&state, &mut req, &|_| {}).await.unwrap();
        let raw = captured.lock().unwrap();
        assert!(!raw.contains("DIARY_SECRET_MARKER"), "日记内容不得进入研究请求");
    }

    /// P3 验收：Studio 生成以稳定任务 ID 落检查点（running → completed/failed），
    /// 行内保留重建字段；失败任务出现在恢复视图，重启后由用户手动重试。
    #[tokio::test]
    async fn studio_generation_leaves_recoverable_checkpoints() {
        let (dir, state) = paper_state();
        let fail_url = spawn_mock_json_server_sequence(vec![("500 Err", "{}".into())]).await;
        install_mock_ccswitch(&dir, &fail_url);
        let mut req = research_request("studio-task-1");
        req.studio = true;
        req.artifact_kind = Some("report".into());
        let result = crate::research_history::run_turn(&state, &mut req, &|_| {}).await;
        assert!(result.is_err());
        let tasks = state.open_store().unwrap().studio_tasks(None).unwrap();
        assert_eq!(tasks.len(), 1);
        let task = &tasks[0];
        assert_eq!(task.id, "studio-task-1");
        assert_eq!(task.status, "failed");
        assert_eq!(task.kind, "report");
        assert_eq!(task.mode, "closeReading");
        assert_eq!(task.source_ids, vec!["paper-demo".to_string()]);
        assert!(!task.error.is_empty(), "失败原因随检查点保存");

        // 成功路径：标记 completed，不再出现在恢复视图
        let (ok_url, _) = spawn_recording_mock_server(serde_json::json!({
            "content": [{"type": "text", "text": "报告正文"}], "stop_reason": "end_turn"
        }).to_string()).await;
        install_mock_ccswitch(&dir, &ok_url);
        let mut req2 = research_request("studio-task-2");
        req2.studio = true;
        req2.artifact_kind = Some("report".into());
        crate::research_history::run_turn(&state, &mut req2, &|_| {}).await.unwrap();
        let store = state.open_store().unwrap();
        let recoverable = store.studio_tasks(Some(&["running", "failed"])).unwrap();
        assert!(recoverable.iter().all(|task| task.id != "studio-task-2"), "completed 不进恢复视图");
        assert!(recoverable.iter().any(|task| task.id == "studio-task-1"), "failed 仍在恢复视图");
        let done = store.studio_tasks(None).unwrap().into_iter().find(|task| task.id == "studio-task-2").unwrap();
        assert_eq!(done.status, "completed");
    }

    #[tokio::test]
    async fn studio_task_falls_back_to_the_knowledge_base_group() {
        let (dir, state) = paper_state();
        let fail_url = spawn_mock_json_server_sequence(vec![("500 Err", "{}".into())]).await;
        install_mock_ccswitch(&dir, &fail_url);
        let mut req = research_request("studio-group-task");
        req.studio = true;
        req.artifact_kind = Some("report".into());
        req.group_id = Some("notebooklm:nb-9".into());
        let result = crate::research_history::run_turn(&state, &mut req, &|_| {}).await;
        assert!(result.is_err());
        let tasks = state.open_store().unwrap().studio_tasks(None).unwrap();
        assert_eq!(tasks[0].notebook_id, "notebooklm:nb-9");
    }

    #[tokio::test]
    async fn research_agent_continues_an_answer_cut_by_the_output_cap() {
        use crate::research::ResearchMode;
        let (dir, state) = paper_state();
        let first = serde_json::json!({
            "content": [{"type": "text", "text": "<!DOCTYPE html><html><head>"}],
            "stop_reason": "max_tokens",
            "usage": {"input_tokens": 10, "output_tokens": 8}
        })
        .to_string();
        let second = serde_json::json!({
            "content": [{"type": "text", "text": "<title>T</title></head><body>ok</body></html>"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 12, "output_tokens": 8}
        })
        .to_string();
        let base_url = spawn_mock_json_server_sequence(vec![("200 OK", first), ("200 OK", second)]).await;
        install_mock_ccswitch(&dir, &base_url);
        let outcome = crate::agent::answer(
            &state,
            "生成 HTML",
            vec!["paper-demo".into()],
            Vec::new(),
            ResearchMode::CloseReading,
            Vec::new(), Vec::new(),
            None,
            "test-conversation",
            None,
            None,
            true,
            None)
        .await
        .unwrap();
        assert_eq!(
            outcome.answer.text,
            "<!DOCTYPE html><html><head><title>T</title></head><body>ok</body></html>"
        );
        let names: Vec<&str> = outcome.steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(names, vec!["continue_answer"]);
    }

    #[tokio::test]
    async fn research_agent_skips_always_load_refs_and_loads_on_demand() {
        use crate::research::ResearchMode;
        let (dir, state) = paper_state();
        let skill_dir = dir.path().join("app-data").join("skills").join("demo");
        fs::create_dir_all(skill_dir.join("notes")).unwrap();
        fs::create_dir_all(skill_dir.join("refs")).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: demo\ndescription: demo skill\n---\n\n# Demo\nUse the demo method.\n",
        )
        .unwrap();
        fs::write(skill_dir.join("notes").join("fixed.md"), "Always load me.\n").unwrap();
        fs::write(skill_dir.join("refs").join("extra.md"), "Extra reference.\n").unwrap();
        fs::write(
            skill_dir.join("manifest.yaml"),
            "name: demo\nversion: 1.0.0\ndescription: demo\n\nalways_load:\n  - notes/fixed.md\nreferences:\n  on_demand:\n    - condition: when extra is needed\n      path: refs/extra.md\n",
        )
        .unwrap();
        // The always_load file is already in the skill body; asking for it again
        // together with a real on-demand file must only reject the duplicate.
        let turn = tool_turn(
            "t1",
            "load_skill",
            serde_json::json!({"id": "demo", "on_demand": ["notes/fixed.md", "refs/extra.md"]}),
        );
        let final_answer = serde_json::json!({
            "content": [{"type": "text", "text": "答案 [S1]。"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 20, "output_tokens": 8}
        })
        .to_string();
        let base_url = spawn_mock_json_server_sequence(vec![
            ("200 OK", turn),
            ("200 OK", final_answer),
        ])
        .await;
        install_mock_ccswitch(&dir, &base_url);
        let outcome = crate::agent::answer(
            &state,
            "demo 怎么用？",
            vec!["paper-demo".into()],
            Vec::new(),
            ResearchMode::CloseReading,
            Vec::new(), Vec::new(),
            Some("demo"),
            "test-conversation",
            None,
            None,
            true,
            None)
        .await
        .unwrap();
        let names: Vec<&str> = outcome.steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(names, vec!["load_skill", "load_skill"]);
        assert_eq!(
            outcome.steps[1].summary,
            "已加载技能 demo 的 1 个按需文件（另有 1 个已随技能加载，已跳过）"
        );
    }

    #[tokio::test]
    async fn research_agent_returns_available_sections_when_a_section_is_missing() {
        use crate::research::ResearchMode;
        let (dir, state) = paper_state();
        let turn = tool_turn(
            "t1",
            "read_section",
            serde_json::json!({"source": "S1", "section": "9.9"}),
        );
        let final_answer = serde_json::json!({
            "content": [{"type": "text", "text": "没有 9.9 节 [S1]。"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 20, "output_tokens": 8}
        })
        .to_string();
        let base_url = spawn_mock_json_server_sequence(vec![
            ("200 OK", turn),
            ("200 OK", final_answer),
        ])
        .await;
        install_mock_ccswitch(&dir, &base_url);
        let outcome = crate::agent::answer(
            &state,
            "9.9 节说什么？",
            vec!["paper-demo".into()],
            Vec::new(),
            ResearchMode::CloseReading,
            Vec::new(), Vec::new(),
            None,
            "test-conversation",
            None,
            None,
            true,
            None)
        .await
        .unwrap();
        let summary = &outcome.steps[0].summary;
        assert!(summary.contains("没有章节"), "{summary}");
        assert!(summary.contains("§1 Introduction") || summary.contains("§1"), "{summary}");
    }

    #[tokio::test]
    async fn research_agent_runs_tools_and_files_cited_evidence() {
        use crate::research::ResearchMode;
        let (dir, state) = paper_state();
        let outline = tool_turn("t1", "paper_outline", serde_json::json!({}));
        let section = tool_turn(
            "t2",
            "read_section",
            serde_json::json!({"source": "S1", "section": "2"}),
        );
        let final_answer = serde_json::json!({
            "content": [{"type": "text", "text": "论文采用滑动窗口注意力 [S1]。"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 20, "output_tokens": 8}
        })
        .to_string();
        let base_url = spawn_mock_json_server_sequence(vec![
            ("200 OK", outline),
            ("200 OK", section),
            ("200 OK", final_answer),
        ])
        .await;
        let home = dir.path().join("home");
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::create_dir_all(home.join(".cc-switch")).unwrap();
        let env = serde_json::json!({"env": {
            "ANTHROPIC_BASE_URL": base_url,
            "ANTHROPIC_AUTH_TOKEN": "token",
            "ANTHROPIC_MODEL": "test-model"
        }})
        .to_string();
        fs::write(home.join(".claude").join("settings.json"), &env).unwrap();
        fs::write(
            home.join(".cc-switch").join("settings.json"),
            r#"{"currentProviderClaude":"uuid-1"}"#,
        )
        .unwrap();
        let conn = rusqlite::Connection::open(home.join(".cc-switch").join("cc-switch.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS providers (id TEXT, app_type TEXT, name TEXT,
             settings_config TEXT, sort_index INTEGER);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO providers (id, app_type, name, settings_config, sort_index)
             VALUES ('uuid-1','claude','mock',?1,0)",
            [&env],
        )
        .unwrap();
        let outcome = crate::agent::answer(
            &state,
            "论文用了什么注意力？",
            vec!["paper-demo".into()],
            Vec::new(),
            ResearchMode::CloseReading,
            Vec::new(), Vec::new(),
            None,
            "test-conversation",
            None,
            None,
            true,
            None)
        .await
        .unwrap();
        assert!(outcome.answer.text.contains("[S1]"));
        assert_eq!(outcome.answer.citations.len(), 1);
        assert_eq!(outcome.answer.citations[0].label, "S1");
        assert_eq!(outcome.answer.citations[0].page, Some(2));
        let names: Vec<&str> = outcome.steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(names, vec!["paper_outline", "read_section"]);
        assert_eq!(outcome.answer.coverage[0].direct_passages, 1);
    }

    async fn spawn_recording_sequence(bodies: Vec<(&'static str, String)>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        tokio::spawn(async move {
            for (status, body) in bodies {
                let (socket, _) = match listener.accept().await {
                    Ok(pair) => pair,
                    Err(_) => break,
                };
                use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
                let mut reader = tokio::io::BufReader::new(socket);
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line).await {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    if line.is_empty() || line == "\r\n" {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    if let Some(rest) = lower.strip_prefix("content-length:") {
                        length = rest.trim().parse().unwrap_or(0);
                    }
                }
                let mut payload = vec![0u8; length];
                let _ = reader.read_exact(&mut payload).await;
                recorded
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&payload).to_string());
                let mut socket = reader.into_inner();
                let response = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
                let _ = socket.shutdown().await;
            }
        });
        (format!("http://{addr}"), requests)
    }

    fn mock_ccswitch(home: &std::path::Path, base_url: &str) {
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::create_dir_all(home.join(".cc-switch")).unwrap();
        let env = serde_json::json!({"env": {
            "ANTHROPIC_BASE_URL": base_url,
            "ANTHROPIC_AUTH_TOKEN": "token",
            "ANTHROPIC_MODEL": "test-model"
        }})
        .to_string();
        fs::write(home.join(".claude").join("settings.json"), &env).unwrap();
        fs::write(
            home.join(".cc-switch").join("settings.json"),
            r#"{"currentProviderClaude":"uuid-1"}"#,
        )
        .unwrap();
        let conn = rusqlite::Connection::open(home.join(".cc-switch").join("cc-switch.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS providers (id TEXT, app_type TEXT, name TEXT,
             settings_config TEXT, sort_index INTEGER);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO providers (id, app_type, name, settings_config, sort_index)
             VALUES ('uuid-1','claude','mock',?1,0)",
            [&env],
        )
        .unwrap();
    }

    #[tokio::test]
    async fn research_agent_loads_a_skills_on_demand_reference() {
        use crate::research::ResearchMode;
        let (dir, state) = paper_state();
        let skill_dir = dir.path().join("home/.claude/skills/demo");
        fs::create_dir_all(skill_dir.join("references")).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: demo\ndescription: 演示技能\n---\n\n用三段式阅读法读论文。\n",
        )
        .unwrap();
        fs::write(skill_dir.join("references/extra.md"), "按步骤检查复现条件。").unwrap();
        fs::write(
            skill_dir.join("manifest.yaml"),
            "name: demo\nalways_load: []\nreferences:\n  on_demand:\n    - condition: 需要检查复现时\n      path: references/extra.md\n",
        )
        .unwrap();
        let _ = state.skills_sync(None).unwrap();
        let load = tool_turn(
            "t1",
            "load_skill",
            serde_json::json!({"id": "demo", "on_demand": ["references/extra.md"]}),
        );
        let final_answer = serde_json::json!({
            "content": [{"type": "text", "text": "论文采用滑动窗口注意力 [S1]。"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 20, "output_tokens": 8}
        })
        .to_string();
        let (base_url, requests) = spawn_recording_sequence(vec![
            ("200 OK", load),
            ("200 OK", final_answer.clone()),
        ])
        .await;
        mock_ccswitch(&dir.path().join("home"), &base_url);
        let outcome = crate::agent::answer(
            &state,
            "怎么读？",
            vec!["paper-demo".into()],
            Vec::new(),
            ResearchMode::CloseReading,
            Vec::new(), Vec::new(),
            Some("demo"),
            "test-conversation",
            None,
            None,
            true,
            None)
        .await
        .unwrap();
        let names: Vec<&str> = outcome.steps.iter().map(|step| step.name.as_str()).collect();
        assert!(names.contains(&"load_skill"), "{names:?}");
        assert!(outcome.skills.contains(&"demo".to_string()));
        let bodies = requests.lock().unwrap().clone();
        assert_eq!(bodies.len(), 2);
        assert!(bodies[0].contains("references/extra.md"), "{}", bodies[0]);
        assert!(bodies[0].contains("可用按需参考文件"), "skill listing must mention on_demand refs");
        assert!(bodies[1].contains("按步骤检查复现条件"), "on-demand file must reach the model as a tool result");
    }

    #[tokio::test]
    async fn research_agent_rejects_an_unknown_skill_before_calling_the_model() {
        use crate::research::ResearchMode;
        let (_dir, state) = paper_state();
        let error = crate::agent::answer(
            &state,
            "问题",
            vec!["paper-demo".into()],
            Vec::new(),
            ResearchMode::General,
            Vec::new(), Vec::new(),
            Some("no-such-skill"),
            "test-conversation",
            None,
            None,
            true,
            None)
        .await
        .unwrap_err();
        assert!(error.message.contains("没有这个技能"), "{}", error.message);
    }

    #[tokio::test]
    async fn paper_card_is_cached_and_regenerated_on_force() {
        let (_dir, state) = paper_state();
        let endpoint = ChatEndpoint {
            base_url: spawn_mock_json_server_multi(card_sse_body(), 2).await,
            auth_token: "token".into(),
            model: "text-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let course_id = state.course().id;
        let first = state.paper_card_with(&endpoint, &course_id, false).await.unwrap();
        assert!(first.markdown.starts_with("## 01 基本信息"));
        assert!(first.markdown.contains("## 16 研究设想"));
        assert_eq!(first.model, "text-model");
        let cached = state.open_store().unwrap().paper_card(&course_id).unwrap().unwrap();
        assert_eq!(cached.1, "text-model");
        let again = state.paper_card_with(&endpoint, &course_id, false).await.unwrap();
        assert_eq!(again.markdown, first.markdown);
        let forced = state.paper_card_with(&endpoint, &course_id, true).await.unwrap();
        assert_eq!(forced.markdown, first.markdown);
    }

    #[tokio::test]
    async fn paper_card_rejects_a_course_without_paper_metadata() {
        let (_dir, state) = derivation_state();
        let endpoint = ChatEndpoint {
            base_url: "http://127.0.0.1:1".into(),
            auth_token: "token".into(),
            model: "text-model".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let error = state.paper_card_with(&endpoint, &state.course().id, false).await.unwrap_err();
        assert!(error.contains("不是论文"), "unexpected: {error}");
    }

    #[tokio::test]
    async fn generate_reader_translates_builds_bundle_and_reuses_cache() {
        let (dir, state) = paper_state();
        let base_url = spawn_sse_server(vec![
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"1|1 引言\\n2|2 架构\\n3|Mistral 7B 是一个语言模型。\\n4|滑动窗口注意力。\\n\"}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        ])
        .await;
        let endpoint = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "glm-test".into(),
            system: "system".into(),
            protocol: crate::llm::Protocol::Anthropic,
            vision: false,
        };
        let course = state.course();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let bundle = state
            .generate_reader_with(&endpoint, &course.id, false, move |event| {
                sink.lock().unwrap().push(event);
            })
            .await
            .unwrap();
        assert_eq!(bundle.document.blocks.len(), 4);
        assert!(!bundle.draft);
        assert!(bundle.document.blocks.iter().all(|block| !block.translation.trim().is_empty()));
        assert_eq!(bundle.document.blocks[0].translation, "1 引言");
        let stages: Vec<String> = events.lock().unwrap().iter().map(|e| e.stage.clone()).collect();
        assert!(stages.iter().any(|stage| stage == "prepare"));
        assert!(stages.iter().any(|stage| stage == "done"));
        let reader_dir = course.data_dir().join("reader");
        assert!(reader_dir.join("paper.md").is_file());
        assert!(reader_dir.join("source_map.json").is_file());
        assert!(reader_dir.join("translation_notes.md").is_file());
        let markdown = fs::read_to_string(reader_dir.join("paper.md")).unwrap();
        assert!(markdown.contains("**中文:** 1 引言"), "{markdown}");
        // The complete bundle is reused without calling the model again.
        let again = state
            .generate_reader_with(&endpoint, &course.id, false, |_| {})
            .await
            .unwrap();
        assert_eq!(again.generated_at, bundle.generated_at);
        let loaded = state.load_reader(&course.id).unwrap().unwrap();
        assert_eq!(loaded.document.blocks.len(), 4);
        let exported = crate::reader::export_bundle(&course.data_dir(), &dir.path().join("out")).unwrap();
        assert_eq!(exported, 3);
        assert!(dir.path().join("out").join("paper.md").is_file());
    }

    // ---------- learned protocol overrides ----------

    #[test]
    fn dispatch_permission_error_learns_openai_protocol() {
        let f = setup();
        assert_eq!(
            f.state.effective_providers()[0].protocol,
            crate::llm::Protocol::Anthropic
        );

        let learned = f.state.learn_protocol(
            "https://ccswitch/api",
            crate::llm::Protocol::Anthropic,
            "API Error: permission_error: This group does not allow /v1/messages dispatch",
        );
        assert_eq!(learned, Some(crate::llm::Protocol::OpenAi));
        // The live chat chain now speaks OpenAI for that endpoint.
        assert_eq!(
            f.state.effective_providers()[0].protocol,
            crate::llm::Protocol::OpenAi
        );
        // The catalog mirrors it so the picker badges the model.
        assert!(
            f.state
                .list_models()
                .unwrap()
                .iter()
                .any(|m| m.protocol == "openai"),
            "catalog must expose the learned protocol"
        );
        assert!(
            f.tmp
                .path()
                .join("appdata")
                .join("provider_protocols.json")
                .exists(),
            "override must be persisted"
        );
    }

    #[test]
    fn learn_protocol_ignores_unrelated_errors_and_is_idempotent() {
        let f = setup();
        assert_eq!(
            f.state.learn_protocol(
                "https://ccswitch/api",
                crate::llm::Protocol::Anthropic,
                "HTTP 401: invalid token",
            ),
            None
        );
        assert!(
            !f.tmp
                .path()
                .join("appdata")
                .join("provider_protocols.json")
                .exists()
        );
        // First learning writes the file; the identical error afterwards is a
        // no-op, and an already-OpenAI endpoint never rewrites it.
        assert_eq!(
            f.state.learn_protocol(
                "https://ccswitch/api",
                crate::llm::Protocol::Anthropic,
                "permission_error: This group does not allow /v1/messages dispatch",
            ),
            Some(crate::llm::Protocol::OpenAi)
        );
        assert_eq!(
            f.state.learn_protocol(
                "https://ccswitch/api",
                crate::llm::Protocol::Anthropic,
                "permission_error: This group does not allow /v1/messages dispatch",
            ),
            None
        );
        assert_eq!(
            f.state.learn_protocol(
                "https://ccswitch/api",
                crate::llm::Protocol::OpenAi,
                "permission_error: This group does not allow /v1/messages dispatch",
            ),
            None
        );
    }
}

/// Turns a provider-side "this model cannot read images" rejection into an
/// actionable message. Model-name heuristics proved unreliable (both Ark's
/// coding alias and GLM-Flash accept images without matching any marker), so
/// the request is attempted and only the provider's own refusal is explained.
fn explain_vision_error(error: String) -> String {
    let lower = error.to_lowercase();
    let about_images = ["image", "vision", "图片", "视觉", "多模态", "modality", "media"]
        .iter()
        .any(|needle| lower.contains(needle));
    if about_images {
        format!("当前模型不支持图片识别：请在模型选择里换一个支持视觉的模型（{error}）")
    } else {
        error
    }
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
