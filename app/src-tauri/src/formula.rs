//! Formula explainer: turn a cropped equation into a structured, teachable
//! explanation (intuition → symbols → derivation → prerequisites → pitfalls).

use serde::{Deserialize, Serialize};

pub const SYSTEM_PROMPT: &str = "\
你是一位擅长给数学基础一般的学生讲课的助教。用户会给你论文里的一个公式截图，\
以及该公式所在页前后的一句话作为上下文。\n\
只解释画面里看得清的内容：看不清的符号写 `?`，并把 confidence 标为 low；绝对不要编造公式。\n\
输出一个 JSON 对象，不要代码块，字段如下：\n\
{\"title\":\"一句话说明这个式子在做什么\",\
\"latex\":\"公式的 LaTeX（可用 \\\\begin{aligned}）\",\
\"intuition\":\"直觉解释，2-4 句，讲清它在干什么、为什么需要它\",\
\"symbols\":[{\"symbol\":\"符号\",\"meaning\":\"含义\",\"kind\":\"类型或取值范围\"}],\
\"steps\":[{\"title\":\"这一步在做什么\",\"latex\":\"这一行公式\",\"why\":\"为什么可以做这一步\"}],\
\"prerequisites\":[{\"concept\":\"概念名\",\"one_liner\":\"一句话大白话定义\",\"why_here\":\"这个公式哪里用到了它\"}],\
\"pitfalls\":[\"一个常见误解\"],\
\"check\":{\"question\":\"检验是否真的懂了的小问题\",\"answer\":\"答案\"},\
\"confidence\":\"high|medium|low\"}\n\
要求：steps 的每一项都必须写 why，不能只是重复原文；\
prerequisites 限 2-3 个，one_liner 与 why_here 必须填且用大白话，不要只给概念名；\
LaTeX 使用 $...$ 或 \\\\begin{aligned}，不要用 document 环境。";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FormulaSymbol {
    #[serde(default)]
    pub symbol: String,
    #[serde(default)]
    pub meaning: String,
    #[serde(default)]
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FormulaStep {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub latex: String,
    #[serde(default)]
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FormulaPrerequisite {
    #[serde(default)]
    pub concept: String,
    #[serde(default, alias = "oneLiner")]
    pub one_liner: String,
    #[serde(default, alias = "whyHere")]
    pub why_here: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FormulaCheck {
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub answer: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FormulaDraft {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub latex: String,
    #[serde(default)]
    pub intuition: String,
    #[serde(default)]
    pub symbols: Vec<FormulaSymbol>,
    #[serde(default)]
    pub steps: Vec<FormulaStep>,
    #[serde(default)]
    pub prerequisites: Vec<FormulaPrerequisite>,
    #[serde(default)]
    pub pitfalls: Vec<String>,
    #[serde(default)]
    pub check: FormulaCheck,
    #[serde(default)]
    pub confidence: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormulaExplanation {
    pub id: String,
    pub course_id: String,
    pub pdf_page: i64,
    pub fingerprint: String,
    pub level: String,
    pub image_path: String,
    pub title: String,
    pub latex: String,
    pub intuition: String,
    #[serde(default)]
    pub symbols: Vec<FormulaSymbol>,
    #[serde(default)]
    pub steps: Vec<FormulaStep>,
    #[serde(default)]
    pub prerequisites: Vec<FormulaPrerequisite>,
    #[serde(default)]
    pub pitfalls: Vec<String>,
    #[serde(default)]
    pub check: FormulaCheck,
    pub confidence: String,
    pub model: String,
    pub created_at: i64,
}

pub const LEVELS: [&str; 3] = ["intuition", "undergraduate", "rigorous"];

/// Unknown levels fall back to the friendliest one.
pub fn normalize_level(level: &str) -> String {
    let level = level.trim().to_ascii_lowercase();
    if LEVELS.contains(&level.as_str()) {
        level
    } else {
        "intuition".to_string()
    }
}

pub fn level_requirements(level: &str) -> &'static str {
    match level {
        "undergraduate" => {
            "本科版：给出 3-6 步推导，每步都要解释为什么；假设条件可以略写，但不能跳过关键不等式。"
        }
        "rigorous" => {
            "严格版：给出完整推导，明确写出所有假设（可测性、独立性、有界性等）、等号/不等号成立条件，\
以及边界情况（m=1、δ→0 等）。可以做 6-10 步。"
        }
        _ => "直觉版：不写推导（steps 返回空数组），用比喻或图像化语言讲清它在做什么、为什么需要它。",
    }
}

/// Prompt for one formula crop. `context` is the surrounding sentence(s).
pub fn explanation_prompt(level: &str, context: &str) -> String {
    let level = normalize_level(level);
    let mut prompt = String::from("请解释这张公式截图。\n");
    prompt.push_str(level_requirements(&level));
    prompt.push_str("\n");
    let context = context.trim();
    if context.is_empty() {
        prompt.push_str("（没有额外的上下文，只依据画面内容。）");
    } else {
        prompt.push_str("公式所在页的上下文：\n\"\"\"\n");
        prompt.push_str(&context.chars().take(600).collect::<String>());
        prompt.push_str("\n\"\"\"");
    }
    prompt
}

const MIN_LATEX_CHARS: usize = 2;

/// Parse the model reply; tolerant of code fences and prose around the JSON.
pub fn parse_explanation(raw: &str) -> Result<FormulaDraft, String> {
    let start = raw.find('{').ok_or_else(|| "回答里没有 JSON".to_string())?;
    let end = raw.rfind('}').ok_or_else(|| "回答里的 JSON 不完整".to_string())?;
    if end <= start {
        return Err("回答里的 JSON 不完整".to_string());
    }
    let mut draft: FormulaDraft = serde_json::from_str(&raw[start..=end])
        .map_err(|e| format!("讲解 JSON 解析失败：{e}"))?;

    draft.title = draft.title.trim().to_string();
    draft.latex = draft.latex.trim().to_string();
    draft.intuition = draft.intuition.trim().to_string();
    draft.confidence = normalize_confidence(&draft.confidence);
    draft.symbols.retain(|s| !s.symbol.trim().is_empty());
    draft.steps.retain(|s| !s.latex.trim().is_empty() || !s.title.trim().is_empty());
    draft.prerequisites.retain(|p| {
        !p.concept.trim().is_empty() && (!p.one_liner.trim().is_empty() || !p.why_here.trim().is_empty())
    });
    draft.pitfalls.retain(|p| !p.trim().is_empty());

    if draft.latex.chars().count() < MIN_LATEX_CHARS && draft.intuition.is_empty() {
        return Err("讲解内容为空".to_string());
    }
    if draft.title.is_empty() {
        draft.title = if draft.latex.is_empty() {
            "公式说明".to_string()
        } else {
            draft.latex.clone()
        };
    }
    Ok(draft)
}

fn normalize_confidence(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "high" => "high".to_string(),
        "low" => "low".to_string(),
        _ => "medium".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "title": "样本估计的误差界",
        "latex": "\\mathbb{E}[|\\hat{R}-R|] \\le \\sqrt{\\frac{\\log(1/\\delta)}{2m}}",
        "intuition": "样本越多，误差按 1/sqrt(m) 下降。",
        "symbols": [
            {"symbol": "m", "meaning": "样本数", "kind": "正整数"},
            {"symbol": "\\delta", "meaning": "置信参数", "kind": "(0,1)"}
        ],
        "steps": [
            {"title": "取期望", "latex": "\\mathbb{E}[|\\hat R-R|]", "why": "先看平均误差"},
            {"title": "用 Hoeffding", "latex": "\\le \\sqrt{\\frac{\\log(1/\\delta)}{2m}}", "why": "有界随机变量适用"}
        ],
        "prerequisites": [{"concept": "期望", "one_liner": "加权平均", "why_here": "误差的长期平均"}],
        "pitfalls": ["δ 越小界越松"],
        "check": {"question": "m 翻 4 倍？", "answer": "约减半"},
        "confidence": "high"
    }"#;

    #[test]
    fn parses_a_complete_explanation() {
        let draft = parse_explanation(SAMPLE).unwrap();
        assert_eq!(draft.title, "样本估计的误差界");
        assert_eq!(draft.symbols.len(), 2);
        assert_eq!(draft.steps.len(), 2);
        assert_eq!(draft.steps[1].why, "有界随机变量适用");
        assert_eq!(draft.confidence, "high");
        assert_eq!(draft.check.answer, "约减半");
    }

    #[test]
    fn tolerates_code_fences_and_prose() {
        let raw = format!("好的，结果如下：\n```json\n{SAMPLE}\n```\n希望有帮助。");
        let draft = parse_explanation(&raw).unwrap();
        assert_eq!(draft.symbols.len(), 2);
    }

    #[test]
    fn fills_defaults_for_missing_optional_fields() {
        let draft = parse_explanation(r#"{"latex":"x=1","intuition":"就是 x 等于 1"}"#).unwrap();
        assert!(draft.symbols.is_empty());
        assert!(draft.steps.is_empty());
        assert_eq!(draft.confidence, "medium");
        assert_eq!(draft.title, "x=1");
    }

    #[test]
    fn rejects_a_reply_without_json() {
        assert!(parse_explanation("抱歉，我看不清这张图").is_err());
    }

    #[test]
    fn rejects_an_empty_explanation() {
        assert!(parse_explanation(r#"{"symbols":[]}"#).is_err());
    }

    #[test]
    fn drops_blank_entries() {
        let raw = r#"{"latex":"a+b","intuition":"求和","symbols":[
            {"symbol":"","meaning":"空"},{"symbol":"a","meaning":"第一项"}],
            "steps":[{"title":"","latex":""},{"title":"合并","latex":"a+b","why":"交换律"}],
            "prerequisites":[{"concept":"","one_liner":"x"}]}"#;
        let draft = parse_explanation(raw).unwrap();
        assert_eq!(draft.symbols.len(), 1);
        assert_eq!(draft.steps.len(), 1);
        assert!(draft.prerequisites.is_empty());
    }

    #[test]
    fn prerequisites_accept_camel_case_and_drop_name_only_entries() {
        let raw = r#"{"latex":"a+b","intuition":"求和","prerequisites":[
            {"concept":"期望","oneLiner":"加权平均","whyHere":"误差的长期平均"},
            {"concept":"只有名字"}]}"#;
        let draft = parse_explanation(raw).unwrap();
        assert_eq!(draft.prerequisites.len(), 1);
        assert_eq!(draft.prerequisites[0].one_liner, "加权平均");
        assert_eq!(draft.prerequisites[0].why_here, "误差的长期平均");
    }

    #[test]
    fn unknown_levels_fall_back_to_intuition() {
        assert_eq!(normalize_level("PhD"), "intuition");
        assert_eq!(normalize_level("RIGOROUS"), "rigorous");
    }

    #[test]
    fn the_prompt_carries_the_level_rule_and_context() {
        let prompt = explanation_prompt("undergraduate", "上一句提到 Hoeffding 不等式。");
        assert!(prompt.contains("本科版"));
        assert!(prompt.contains("Hoeffding 不等式"));
        // The "why" requirement lives in the system prompt; the user prompt carries the level rule.
        assert!(SYSTEM_PROMPT.contains("why"));

        let intuition = explanation_prompt("intuition", "");
        assert!(intuition.contains("直觉版"));
        assert!(intuition.contains("没有额外的上下文"));
    }
}
