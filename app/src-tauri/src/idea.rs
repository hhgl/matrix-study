// app/src-tauri/src/idea.rs
//! Idea 库：原子化灵感卡片 + 业务痛点清单（用户 2026-12-31 方案落地）。
//!
//! 三层结构：信息源（资讯页/论文）→ Idea 卡片 → 业务问题（P1~P4）。
//! 卡片只存「最反直觉的 1~2 个机制」，靠 `problem` + `techTags` 做多维碰撞；
//! 「提炼」命令让模型按固定模板输出 JSON，入库后可在灵感页筛选检索。

use crate::llm;
use crate::service::AppState;
use crate::team::{now_ms, parse_contract};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

/// 成熟度三档（用户方案：🟢 工程可落地 / 🟡 需算法验证 / 🔴 纯理论前沿）。
pub(crate) const MATURITIES: [&str; 3] = ["green", "yellow", "red"];

/// 一张 Idea 卡片。字段对齐用户模板的六项 + 「局限与前提」。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IdeaCard {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub trick: String,
    #[serde(default)]
    pub transfer: String,
    #[serde(default)]
    pub limits: String,
    /// 业务问题代号（P1~P4…），多对多靠标签而非外键。
    #[serde(default)]
    pub problem: String,
    #[serde(default)]
    pub tech_tags: Vec<String>,
    /// green | yellow | red
    #[serde(default)]
    pub maturity: String,
    #[serde(default)]
    pub source_title: String,
    #[serde(default)]
    pub source_url: String,
    /// 作者单位（机构，未知留空）。
    #[serde(default)]
    pub affiliation: String,
    /// 行业影响力一句话（引用量 / 工业采用等）。
    #[serde(default)]
    pub influence: String,
    /// 热度等级：hot | warm | cold（模型结合客观信号判断）。
    #[serde(default)]
    pub heat: String,
    /// 验证状态：已复现 / 工业验证 / 仅论文实验 等。
    #[serde(default)]
    pub verified: String,
    /// 开源仓库链接，没有则空串。
    #[serde(default)]
    pub open_source: String,
    /// 论文的模型结构信息（骨干/模块/数据流一句话）。
    #[serde(default)]
    pub model_structure: String,
    /// 用到的数学工具及其解决的难题（如「分数阶傅里叶变换→远场稀疏波束聚焦」）。
    #[serde(default)]
    pub math_tools: String,
    /// 来源分类（资讯频道标签，如 无线电地图；空=未分类）。
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub created_at: i64,
}

/// 业务痛点清单条目（Problem Index）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BusinessProblem {
    pub code: String,
    pub name: String,
}

/// 模型可能用 emoji / 中文 / 单字母表示成熟度；全部归一到三档常量。
/// 归一热度等级：hot | warm | cold（容忍中文与大小写）；认不出时归 warm
/// （能被订阅源推到用户面前本身就说明有一定热度，别把 moderate 写成 cold）。
pub(crate) fn normalize_heat(raw: &str) -> &'static str {
    let lowered = raw.trim().to_lowercase();
    if lowered.contains("hot") || lowered.contains("高热") || lowered.contains("热议") {
        "hot"
    } else if lowered.contains("cold") || lowered.contains("冷门") || lowered.contains("人问津") {
        "cold"
    } else {
        "warm"
    }
}

pub(crate) fn normalize_maturity(raw: &str) -> &'static str {
    let value = raw.trim();
    let lower = value.to_lowercase();
    let green = lower == "green"
        || lower == "g"
        || value.contains('🟢')
        || value.contains('绿')
        || value.contains("落地");
    let red = lower == "red"
        || lower == "r"
        || value.contains('🔴')
        || value.contains('红')
        || value.contains("理论");
    if green {
        "green"
    } else if red {
        "red"
    } else {
        "yellow"
    }
}

/// 问题代号归一：`p2`/` P2 ` → `P2`。
pub(crate) fn normalize_problem(raw: &str) -> String {
    let code = raw.trim().to_ascii_uppercase();
    if code.is_empty() {
        String::new()
    } else {
        code
    }
}

// ---------------------------------------------------------------------------
// CRUD（SQL 留在本模块，store.rs 保持精简）
// ---------------------------------------------------------------------------

fn card_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<IdeaCard> {
    let tech_tags: String = row.get(6)?;
    Ok(IdeaCard {
        id: row.get(0)?,
        title: row.get(1)?,
        trick: row.get(2)?,
        transfer: row.get(3)?,
        limits: row.get(4)?,
        problem: row.get(5)?,
        tech_tags: serde_json::from_str(&tech_tags).unwrap_or_default(),
        maturity: row.get(7)?,
        source_title: row.get(8)?,
        source_url: row.get(9)?,
        affiliation: row.get(10)?,
        influence: row.get(11)?,
        heat: row.get(12)?,
        verified: row.get(13)?,
        open_source: row.get(14)?,
        model_structure: row.get(15)?,
        math_tools: row.get(16)?,
        topic: row.get(17)?,
        created_at: row.get(18)?,
    })
}

pub(crate) fn load_idea_cards(
    conn: &Connection,
    problem: Option<&str>,
) -> Result<Vec<IdeaCard>, String> {
    let code = problem
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(normalize_problem);
    let sql = if code.is_some() {
        "SELECT id, title, trick, transfer, limits, problem, tech_tags, maturity, \
         source_title, source_url, affiliation, influence, heat, verified, open_source, \
         model_structure, math_tools, topic, \
         created_at FROM idea_cards \
         WHERE problem = ?1 ORDER BY created_at DESC, id DESC"
    } else {
        "SELECT id, title, trick, transfer, limits, problem, tech_tags, maturity, \
         source_title, source_url, affiliation, influence, heat, verified, open_source, \
         model_structure, math_tools, topic, \
         created_at FROM idea_cards \
         ORDER BY created_at DESC, id DESC"
    };
    let mut statement = conn.prepare(sql).map_err(|error| error.to_string())?;
    let read_rows = |statement: &mut rusqlite::Statement<'_>, code: Option<&str>| -> Result<Vec<IdeaCard>, String> {
        let mapped = match code {
            Some(code) => statement.query_map([code], card_from_row),
            None => statement.query_map([], card_from_row),
        }
        .map_err(|error| error.to_string())?;
        mapped
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    };
    read_rows(&mut statement, code.as_deref())
}

pub(crate) fn upsert_idea_card(conn: &Connection, card: &IdeaCard) -> Result<(), String> {
    let maturity = normalize_maturity(&card.maturity);
    let problem = normalize_problem(&card.problem);
    let tags = serde_json::to_string(
        &card
            .tech_tags
            .iter()
            .map(|tag| tag.trim())
            .filter(|tag| !tag.is_empty())
            .collect::<Vec<_>>(),
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "INSERT INTO idea_cards(id, title, trick, transfer, limits, problem, tech_tags, \
         maturity, source_title, source_url, affiliation, influence, heat, verified, \
         open_source, model_structure, math_tools, topic, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
         ON CONFLICT(id) DO UPDATE SET
           title=excluded.title, trick=excluded.trick, transfer=excluded.transfer,
           limits=excluded.limits, problem=excluded.problem, tech_tags=excluded.tech_tags,
           maturity=excluded.maturity, source_title=excluded.source_title,
           source_url=excluded.source_url, affiliation=excluded.affiliation,
           influence=excluded.influence, heat=excluded.heat, verified=excluded.verified,
           open_source=excluded.open_source, model_structure=excluded.model_structure,
           math_tools=excluded.math_tools, topic=excluded.topic",
        rusqlite::params![
            card.id,
            card.title,
            card.trick,
            card.transfer,
            card.limits,
            problem,
            tags,
            maturity,
            card.source_title,
            card.source_url,
            card.affiliation,
            card.influence,
            normalize_heat(&card.heat),
            card.verified,
            card.open_source,
            card.model_structure,
            card.math_tools,
            card.topic,
            card.created_at,
        ],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn remove_idea_card(conn: &Connection, id: &str) -> Result<bool, String> {
    let deleted = conn
        .execute("DELETE FROM idea_cards WHERE id = ?1", [id.trim()])
        .map_err(|error| error.to_string())?;
    Ok(deleted > 0)
}

pub(crate) fn load_business_problems(conn: &Connection) -> Result<Vec<BusinessProblem>, String> {
    let mut statement = conn
        .prepare("SELECT code, name FROM business_problems ORDER BY code ASC")
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok(BusinessProblem {
                code: row.get(0)?,
                name: row.get(1)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(rows)
}

pub(crate) fn upsert_business_problem(
    conn: &Connection,
    code: &str,
    name: &str,
) -> Result<String, String> {
    let code = normalize_problem(code);
    let name = name.trim();
    if code.is_empty() || name.is_empty() {
        return Err("问题代号与名称都不能为空。".into());
    }
    conn.execute(
        "INSERT INTO business_problems(code, name) VALUES (?1, ?2)
         ON CONFLICT(code) DO UPDATE SET name=excluded.name",
        [code.as_str(), name],
    )
    .map_err(|error| error.to_string())?;
    Ok(code)
}

pub(crate) fn remove_business_problem(conn: &Connection, code: &str) -> Result<bool, String> {
    let deleted = conn
        .execute(
            "DELETE FROM business_problems WHERE code = ?1",
            [code.trim()],
        )
        .map_err(|error| error.to_string())?;
    Ok(deleted > 0)
}

// ---------------------------------------------------------------------------
// 蒸馏：论文/资讯 → Idea 卡片
// ---------------------------------------------------------------------------

pub(crate) const DISTILL_SYSTEM: &str = "你是一位资深的无线通信与 AI 架构师，擅长把论文和资讯拆解成可复用的原子化 Idea 卡片。你只提炼最反直觉、最具启发性的 1~2 个核心机制，绝不做全文摘要；评估迁移潜力时紧扣用户的业务问题清单。输出严格为一个 JSON 对象，不要任何解释文字。";

/// 组装蒸馏提示词：带上业务问题清单，让模型必须选一个代号。
pub(crate) fn build_distill_prompt(
    title: &str,
    source_text: &str,
    problems: &[BusinessProblem],
    extra_context: &str,
) -> String {
    let mut prompt = String::new();
    prompt.push_str(&format!("【标题】\n{}\n\n【原文 / 摘要】\n{}\n\n", title, source_text));
    let extra = extra_context.trim();
    if extra.is_empty() {
        prompt.push_str("【客观信号】\n（无：热度与开源字段按你的知识判断，不确定就写保守值）\n\n");
    } else {
        prompt.push_str(&format!("【客观信号】\n{extra}\n\n"));
    }
    if problems.is_empty() {
        prompt.push_str("【我的业务问题清单】\n（暂无，problem 留空即可）\n\n");
    } else {
        prompt.push_str("【我的业务问题清单】\n");
        for problem in problems {
            prompt.push_str(&format!("{}：{}\n", problem.code, problem.name));
        }
        prompt.push('\n');
    }
    prompt.push_str(
        "请从中只提炼 1~2 个最反直觉、最具启发性的核心 Idea，严格输出一个 JSON 对象：\n\
         {\"title\":\"一句话钩子：它打破了什么常规\",\"trick\":\"核心机制：用什么巧妙的架构/公式/算法解决（可含两句话，覆盖最多两个 Idea 的共性）\",\"transfer\":\"业务迁移联想：把这个思想迁移到清单中的业务问题会产生什么新方案\",\"limits\":\"局限与前提：在什么场景会失效（算力、数据标注、信噪比等隐藏假设）\",\"problem\":\"最相关的业务问题代号（从清单中选，如 P2）\",\"techTags\":[\"3 个技术机制标签，如 动态门控、状态解耦、跨层联合优化\"],\"maturity\":\"green|yellow|red（green=工程可落地，yellow=需算法验证，red=纯理论前沿）\",\"affiliation\":\"作者单位（机构名，未知写 未知）\",\"influence\":\"行业影响力一句话（引用量、工业采用、标准跟进等；未知写 暂无公开数据）\",\"heat\":\"hot|warm|cold（hot=领域热议/大厂跟进，warm=有引用有讨论，cold=少人问津）\",\"verified\":\"验证状态：已复现 / 工业验证 / 仅论文实验\",\"openSource\":\"开源代码仓库链接，没有则空字符串\",\"modelStructure\":\"论文的模型结构信息一句话：骨干网络、关键模块与数据流（摘要没写就写 摘要未披露）\",\"mathTools\":\"用到的数学工具及它解决的难题，格式「数学工具→所解难题」（如 分数阶傅里叶变换→远场角度-距离联合聚焦；没有明显数学工具写 无）\"}\n\
         只输出 JSON。",
    );
    prompt
}

/// 解析模型输出为卡片（容忍代码围栏与前后说明文字）。
pub(crate) fn parse_idea_card(raw: &str) -> Result<IdeaCard, String> {
    let mut card: IdeaCard = parse_contract(raw)?;
    card.title = card.title.trim().to_string();
    card.trick = card.trick.trim().to_string();
    card.transfer = card.transfer.trim().to_string();
    card.limits = card.limits.trim().to_string();
    card.problem = normalize_problem(&card.problem);
    card.maturity = normalize_maturity(&card.maturity).to_string();
    card.affiliation = card.affiliation.trim().to_string();
    card.influence = card.influence.trim().to_string();
    card.heat = normalize_heat(&card.heat).to_string();
    card.verified = card.verified.trim().to_string();
    card.open_source = card.open_source.trim().to_string();
    card.model_structure = card.model_structure.trim().to_string();
    card.math_tools = card.math_tools.trim().to_string();
    card.topic = card.topic.trim().to_string();
    if card.title.is_empty() && card.trick.is_empty() {
        return Err("模型输出的 Idea 卡片缺少标题与核心机制。".into());
    }
    if card.title.is_empty() {
        card.title = card.trick.chars().take(40).collect();
    }
    Ok(card)
}

/// 蒸馏入口（commands 调用）：模型生成 → 解析 → 落库 → 返回卡片。
pub(crate) async fn distill(
    state: &AppState,
    input: &DistillInput,
) -> Result<IdeaCard, String> {
    let title = input.title.trim();
    if title.is_empty() {
        return Err("缺少标题，无法提炼。".into());
    }
    let source_text = input.source_text.trim();
    if source_text.is_empty() {
        return Err("缺少原文或摘要，无法提炼。".into());
    }
    let (problems, endpoint) = {
        let store = state.open_store()?;
        let problems = load_business_problems(store.conn())?;
        let endpoint = state.chat_endpoint()?;
        (problems, endpoint)
    };
    // OpenAlex 客观信号：arXiv 论文按 DOI 直查引用数/机构/期刊/OA 链接，
    // 失败静默跳过（蒸馏不因增强挂掉）。见 openalex.rs。
    let mut extra_context = input.extra_context.trim().to_string();
    if let Some(arxiv_id) = crate::openalex::arxiv_id_from_url(&input.url) {
        if let Ok(client) = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(3))
            .timeout(std::time::Duration::from_secs(8))
            .build()
        {
            if let Some(signals) = crate::openalex::fetch_work_signals(
                &client,
                crate::openalex::OPENALEX_BASE,
                &arxiv_id,
                title,
            )
            .await
            {
                let text = crate::openalex::format_signals(&signals);
                extra_context = if extra_context.is_empty() {
                    text
                } else {
                    format!("{extra_context}；{text}")
                };
            }
        }
    }
    let prompt = build_distill_prompt(title, source_text, &problems, &extra_context);
    let raw = llm::complete_streaming(&endpoint, DISTILL_SYSTEM, &prompt, 2000).await?;
    let mut card = parse_idea_card(&raw)?;
    // id 用毫秒 + 纳秒尾数，单机单用户下不会撞；created_at 单独取毫秒。
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos())
        .unwrap_or(0);
    card.id = format!("idea-{}-{:x}", now_ms(), nanos);
    card.created_at = now_ms();
    card.source_title = if input.source_title.trim().is_empty() {
        title.to_string()
    } else {
        input.source_title.trim().to_string()
    };
    card.source_url = input.url.trim().to_string();
    card.topic = input.topic.trim().to_string();
    let store = state.open_store()?;
    upsert_idea_card(store.conn(), &card)?;
    Ok(card)
}

/// `distill_idea` 命令入参（camelCase 由 tauri 自动映射）。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DistillInput {
    pub title: String,
    /// 论文摘要 / 资讯正文，蒸馏的原材料。
    pub source_text: String,
    #[serde(default)]
    pub source_title: String,
    #[serde(default)]
    pub url: String,
    /// 客观信号（前端拼好）：HF 赞数 / GitHub 星数 / 摘要中的仓库链接等，
    /// 模型据此判断热度与开源字段，不许凭空编。
    #[serde(default)]
    pub extra_context: String,
    /// 来源分类（资讯频道标签，如 无线电地图；空=未分类）。
    #[serde(default)]
    pub topic: String,
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub(crate) fn list_idea_cards(
    state: tauri::State<'_, AppState>,
    problem: Option<String>,
) -> Result<Vec<IdeaCard>, String> {
    let store = state.open_store()?;
    load_idea_cards(store.conn(), problem.as_deref())
}

#[tauri::command]
pub(crate) fn save_idea_card(
    state: tauri::State<'_, AppState>,
    card: IdeaCard,
) -> Result<IdeaCard, String> {
    let trimmed = card.title.trim().to_string();
    if trimmed.is_empty() {
        return Err("标题不能为空。".into());
    }
    let mut card = card;
    card.title = trimmed.chars().take(200).collect();
    if card.id.trim().is_empty() {
        card.id = format!("idea-{}", now_ms());
    }
    if card.created_at <= 0 {
        card.created_at = now_ms();
    }
    let store = state.open_store()?;
    upsert_idea_card(store.conn(), &card)?;
    Ok(card)
}

#[tauri::command]
pub(crate) fn delete_idea_card(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    let store = state.open_store()?;
    remove_idea_card(store.conn(), id.trim())
}

#[tauri::command]
pub(crate) fn list_business_problems(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<BusinessProblem>, String> {
    let store = state.open_store()?;
    load_business_problems(store.conn())
}

#[tauri::command]
pub(crate) fn add_business_problem(
    state: tauri::State<'_, AppState>,
    code: String,
    name: String,
) -> Result<String, String> {
    let store = state.open_store()?;
    upsert_business_problem(store.conn(), &code, &name)
}

#[tauri::command]
pub(crate) fn delete_business_problem(
    state: tauri::State<'_, AppState>,
    code: String,
) -> Result<bool, String> {
    let store = state.open_store()?;
    remove_business_problem(store.conn(), &code)
}

#[tauri::command]
pub(crate) async fn distill_idea(
    state: tauri::State<'_, AppState>,
    input: DistillInput,
) -> Result<IdeaCard, String> {
    distill(state.inner(), &input).await
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::SessionStore;

    fn store() -> (tempfile::TempDir, SessionStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = SessionStore::open(dir.path().join("study.db")).unwrap();
        (dir, s)
    }

    #[test]
    fn normalizes_maturity_from_emoji_chinese_and_letters() {
        assert_eq!(normalize_maturity("🟢"), "green");
        assert_eq!(normalize_maturity("工程可落地"), "green");
        assert_eq!(normalize_maturity("Red"), "red");
        assert_eq!(normalize_maturity("纯理论前沿"), "red");
        assert_eq!(normalize_maturity("y"), "yellow");
        assert_eq!(normalize_maturity("需算法验证"), "yellow");
        assert_eq!(normalize_maturity("胡说八道"), "yellow");
        assert_eq!(normalize_maturity(""), "yellow");
    }

    #[test]
    fn parses_fenced_json_with_defaults() {
        let raw = "好的，这是卡片：\n```json\n{\"title\":\"用小模型闭环，大模型兜底\",\"trick\":\"置信度门控：残差超阈值才触发 LLM\",\"transfer\":\"质差根因分析的高频回路\",\"limits\":\"阈值需在线标定\",\"problem\":\"p1\",\"techTags\":[\"动态门控\",\"状态解耦\",\"跨层联合优化\"],\"maturity\":\"🟢\"}\n```";
        let card = parse_idea_card(raw).unwrap();
        assert_eq!(card.title, "用小模型闭环，大模型兜底");
        assert_eq!(card.problem, "P1");
        assert_eq!(card.maturity, "green");
        assert_eq!(card.tech_tags.len(), 3);
    }

    #[test]
    fn parse_rejects_output_without_json() {
        let error = parse_idea_card("我觉得这篇论文挺好的，推荐阅读。").unwrap_err();
        assert!(error.contains("JSON"), "{error}");
    }

    #[test]
    fn parse_falls_back_to_trick_when_title_missing() {
        let raw = "{\"trick\":\"残差门控按需触发大模型重规划\",\"maturity\":\"red\"}";
        let card = parse_idea_card(raw).unwrap();
        assert_eq!(card.title, "残差门控按需触发大模型重规划");
        assert_eq!(card.maturity, "red");
    }

    #[test]
    fn crud_roundtrips_and_filters_by_problem() {
        let (_dir, s) = store();
        let conn = s.conn();
        let mut a = IdeaCard {
            title: "标题 A".into(),
            trick: "机制 A".into(),
            problem: "P2".into(),
            maturity: "green".into(),
            tech_tags: vec!["动态门控".into()],
            ..Default::default()
        };
        a.id = "idea-1".into();
        a.created_at = 100;
        let mut b = a.clone();
        b.id = "idea-2".into();
        b.title = "标题 B".into();
        b.problem = "p3".into();
        b.created_at = 200;
        upsert_idea_card(conn, &a).unwrap();
        upsert_idea_card(conn, &b).unwrap();

        let all = load_idea_cards(conn, None).unwrap();
        assert_eq!(all.len(), 2);
        // newest first
        assert_eq!(all[0].id, "idea-2");
        assert_eq!(all[0].problem, "P3");
        let p2 = load_idea_cards(conn, Some("P2")).unwrap();
        assert_eq!(p2.len(), 1);
        assert_eq!(p2[0].id, "idea-1");
        assert_eq!(p2[0].tech_tags, vec!["动态门控".to_string()]);

        assert!(remove_idea_card(conn, "idea-1").unwrap());
        assert!(!remove_idea_card(conn, "idea-1").unwrap());
        assert_eq!(load_idea_cards(conn, None).unwrap().len(), 1);
    }

    #[test]
    fn seeds_four_business_problems_and_manages_them() {
        let (_dir, s) = store();
        let conn = s.conn();
        let problems = load_business_problems(conn).unwrap();
        let codes: Vec<_> = problems.iter().map(|p| p.code.as_str()).collect();
        assert_eq!(codes, vec!["P1", "P2", "P3", "P4"]);
        assert!(problems[1].name.contains("端边侧"));

        let code = upsert_business_problem(conn, "p5", "车联网高动态拓扑下的协同感知").unwrap();
        assert_eq!(code, "P5");
        // upsert renames
        upsert_business_problem(conn, "P5", "改名后的问题").unwrap();
        let problems = load_business_problems(conn).unwrap();
        assert_eq!(problems.len(), 5);
        assert_eq!(problems[4].name, "改名后的问题");
        assert!(remove_business_problem(conn, "P5").unwrap());
        assert!(!remove_business_problem(conn, "P5").unwrap());
    }

    #[test]
    fn distill_prompt_carries_problem_list_and_contract() {
        let problems = vec![
            BusinessProblem {
                code: "P2".into(),
                name: "端边侧算力约束".into(),
            },
            BusinessProblem {
                code: "P4".into(),
                name: "世界模型反事实推演".into(),
            },
        ];
        let prompt = build_distill_prompt("论文 X", "摘要内容", &problems, "");
        assert!(prompt.contains("【标题】\n论文 X"));
        assert!(prompt.contains("P2：端边侧算力约束"));
        assert!(prompt.contains("\"problem\""));
        assert!(prompt.contains("techTags"));
        assert!(prompt.contains("\"affiliation\""));
        assert!(prompt.contains("\"heat\""));
        assert!(prompt.contains("\"openSource\""));
        // 无客观信号时提示模型保守判断
        assert!(prompt.contains("客观信号"));
        // 带客观信号（HF 赞数 / GitHub 星数 / 摘要内仓库链接）时注入提示词
        let hinted = build_distill_prompt(
            "论文 X",
            "摘要内容",
            &problems,
            "HuggingFace 赞数：42；开源仓库：https://github.com/foo/bar（★5.2k）",
        );
        assert!(hinted.contains("github.com/foo/bar"));
        assert!(hinted.contains("42"));
        let empty = build_distill_prompt("论文 Y", "摘要", &[], "");
        assert!(empty.contains("暂无"));
    }

    #[test]
    fn upsert_normalizes_and_persists() {
        let (_dir, s) = store();
        let conn = s.conn();
        let card = IdeaCard {
            id: "idea-9".into(),
            title: "  标题  ".into(),
            trick: "机制".into(),
            problem: "p4".into(),
            maturity: "Green".into(),
            created_at: 42,
            ..Default::default()
        };
        upsert_idea_card(conn, &card).unwrap();
        let stored = &load_idea_cards(conn, None).unwrap()[0];
        assert_eq!(stored.id, "idea-9");
        assert_eq!(stored.title, "  标题  ");
        assert_eq!(stored.problem, "P4");
        assert_eq!(stored.maturity, "green");
        assert_eq!(stored.created_at, 42);
    }

    #[test]
    fn provenance_fields_roundtrip_through_db() {
        let (_dir, s) = store();
        let conn = s.conn();
        let card = IdeaCard {
            id: "idea-prov".into(),
            title: "五元组".into(),
            trick: "机制".into(),
            affiliation: "东南大学".into(),
            influence: "引用 1200+，被 3GPP 标准草案引用".into(),
            heat: "Hot".into(),
            verified: "工业验证".into(),
            open_source: "https://github.com/foo/bar".into(),
            model_structure: "轻量复值输入层 + 通道注意力".into(),
            math_tools: "复数反向传播→不展开复数卷积的梯度推导".into(),
            topic: "无线电地图".into(),
            created_at: 7,
            ..Default::default()
        };
        upsert_idea_card(conn, &card).unwrap();
        let stored = &load_idea_cards(conn, None).unwrap()[0];
        assert_eq!(stored.affiliation, "东南大学");
        assert_eq!(stored.influence, "引用 1200+，被 3GPP 标准草案引用");
        assert_eq!(stored.heat, "hot");
        assert_eq!(stored.verified, "工业验证");
        assert_eq!(stored.open_source, "https://github.com/foo/bar");
        assert_eq!(stored.model_structure, "轻量复值输入层 + 通道注意力");
        assert_eq!(stored.math_tools, "复数反向传播→不展开复数卷积的梯度推导");
        assert_eq!(stored.topic, "无线电地图");
    }

    #[test]
    fn parse_extracts_provenance_and_normalizes_heat() {
        let raw = "```json\n{\"title\":\"钩子\",\"trick\":\"机制\",\"transfer\":\"联想\",\"limits\":\"局限\",\"problem\":\"P1\",\"techTags\":[\"a\",\"b\",\"c\"],\"maturity\":\"yellow\",\"affiliation\":\" 清华大学 \",\"influence\":\"引用 800\",\"heat\":\"领域热议，大厂跟进\",\"verified\":\"仅论文实验\",\"openSource\":\" https://github.com/x/y \",\"modelStructure\":\" 复值 CNN + 注意力 \",\"mathTools\":\" 复数域反向传播→复数卷积梯度 \"}\n```";
        let card = parse_idea_card(raw).unwrap();
        assert_eq!(card.affiliation, "清华大学");
        assert_eq!(card.influence, "引用 800");
        assert_eq!(card.heat, "hot");
        assert_eq!(card.verified, "仅论文实验");
        assert_eq!(card.open_source, "https://github.com/x/y");
        assert_eq!(card.model_structure, "复值 CNN + 注意力");
        assert_eq!(card.math_tools, "复数域反向传播→复数卷积梯度");
        // 缺省：旧格式输出没有这些字段 → 空 + warm 默认
        let legacy = parse_idea_card(
            "{\"title\":\"t\",\"trick\":\"m\",\"transfer\":\"\",\"limits\":\"\",\"problem\":\"\",\"techTags\":[],\"maturity\":\"red\"}",
        )
        .unwrap();
        assert_eq!(legacy.affiliation, "");
        assert_eq!(legacy.heat, "warm");
        assert_eq!(legacy.open_source, "");
        assert_eq!(legacy.model_structure, "");
        assert_eq!(legacy.math_tools, "");
    }

    #[test]
    fn normalize_heat_maps_signals() {
        assert_eq!(normalize_heat("hot"), "hot");
        assert_eq!(normalize_heat("热议"), "hot");
        assert_eq!(normalize_heat("冷门"), "cold");
        assert_eq!(normalize_heat("少人问津"), "cold");
        assert_eq!(normalize_heat("未知"), "warm");
        assert_eq!(normalize_heat(""), "warm");
    }
}
