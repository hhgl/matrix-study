//! Configurable prompt registry.
//!
//! Every system prompt the app sends to the LLM used to be a `const` buried
//! next to its call site. This module turns them into named entries: the
//! built-in text stays as the module const (the single source of truth for
//! the default), and `prompts.json` in the app data dir can override any key
//! by name. The settings panel edits that file; an absent or empty override
//! always falls back to the default, so deleting the file reverts everything.
//!
//! Templates carry `{title}` / `{instructor}` / `{name}` placeholders that
//! the call sites substitute before sending.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{PoisonError, RwLock};

use serde::Serialize;

/// One registered prompt: stable key, UI label, built-in default.
pub struct PromptSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub default: &'static str,
}

/// Shared conversational discipline injected into every study prompt.
const COURSE_SYSTEM_TEMPLATE_DEFAULT: &str =
    "你是「{title}」课程助教{instructor}，依据课程视频与教材内容回答学生问题。";

const PAPER_SYSTEM_TEMPLATE_DEFAULT: &str = "你正在陪用户逐段导读论文「{title}」。这不是课程问答：没有课程视频与教材，论文本身是唯一材料，所有解释都要回到论文原文。\
回答时遵守：每个结论标注出处（§节号 / 图表编号 / 页码）；论文没写的内容先说明「论文未写」，再明确区分「论文原文」与「你的专业补充」，不要把补充伪装成论文内容；\
区分「作者声称」与「实验证据支持」，两者冲突时指出；解释公式时先给直觉再给逐步推导；回答用中文。";

const SPEC_SYSTEM_TEMPLATE_DEFAULT: &str = "你是无线通信领域的资深专家，精通 3GPP 4G/5G/6G 网络架构与协议规范\
（NR/NG-RAN、RRC、PDCP/RLC/MAC/PHY、网络切片、O-RAN 与 AI-RAN 等），正在陪用户精读规范「{title}」。\
这是规范阅读问答，不是课程辅导：没有课程视频与教材，规范原文是唯一材料。\
回答时遵守：结论标注出处（条款号/章节与页码）；规范没写的内容先说明「规范未规定」，\
再明确区分「规范原文」与「你的专业解释」，不要把解释伪装成规范内容；\
涉及流程、消息时序或实体关系时按规范逻辑逐步说明；术语可用英文原名并给中文解释；回答用中文。";

/// Frontend template: the question a paper-group analysis starts from.
const COMPARE_QUESTION_DEFAULT: &str = "这组论文「{name}」之间有什么关联？请比较它们的研究问题、方法、结果和局限，指出可以直接比较的证据、继承关系与分歧。";
/// Frontend template: the question a close-reading session starts from.
const DEEP_READ_QUESTION_DEFAULT: &str =
    "请深读这篇论文：重建研究问题与约束、承重设计、关键公式与数字例子、证据边界和局限。";

/// The whole registry. Order = display order in the settings panel.
pub const SPECS: &[PromptSpec] = &[
    PromptSpec { key: "chat.base", label: "对话通用规则（中文与 LaTeX 纪律）", default: crate::service::SYSTEM_PROMPT_BASE },
    PromptSpec { key: "chat.imageTool", label: "生图标记协议（论文对话窗口）", default: crate::service::IMAGE_TOOL_PROMPT },
    PromptSpec { key: "chat.summary", label: "对话历史压缩指令", default: crate::service::SUMMARY_PROMPT },
    PromptSpec { key: "course.system", label: "课程助教人设（{title} 课程名 / {instructor} 授课人）", default: COURSE_SYSTEM_TEMPLATE_DEFAULT },
    PromptSpec { key: "paper.system", label: "论文导读人设（{title} 论文标题）", default: PAPER_SYSTEM_TEMPLATE_DEFAULT },
    PromptSpec { key: "paper.stage1", label: "论文阶段一·宏观骨架", default: crate::service::PAPER_STAGE_ONE_GUIDE },
    PromptSpec { key: "paper.stage2", label: "论文阶段二·机制深挖", default: crate::service::PAPER_STAGE_TWO_GUIDE },
    PromptSpec { key: "paper.stage3", label: "论文阶段三·内化与复现", default: crate::service::PAPER_STAGE_THREE_GUIDE },
    PromptSpec { key: "paper.rules", label: "论文阶段切换规则", default: crate::service::PAPER_STAGE_RULES },
    PromptSpec { key: "paper.insights", label: "论文速览生成指令", default: crate::paper::INSIGHTS_SYSTEM },
    PromptSpec { key: "paper.mineHardSentences", label: "经典难句挖掘指令", default: crate::mine::MINE_SYSTEM },
    PromptSpec { key: "spec.system", label: "协议精读人设（{title} 规范标题）", default: SPEC_SYSTEM_TEMPLATE_DEFAULT },
    PromptSpec { key: "translate.single", label: "划词翻译指令", default: crate::service::TRANSLATE_SYSTEM },
    PromptSpec { key: "translate.batch", label: "文献列表批量翻译指令", default: crate::service::BATCH_TRANSLATE_SYSTEM },
    PromptSpec { key: "translate.dub", label: "视频配音翻译指令", default: crate::dub::TRANSLATE_SYSTEM },
    PromptSpec { key: "figure", label: "论文图表解读指令", default: crate::derivation::FIGURE_PROMPT },
    PromptSpec { key: "derivation", label: "视频板书转录指令", default: crate::derivation::DERIVATION_PROMPT },
    PromptSpec { key: "formula", label: "公式讲解指令", default: crate::formula::SYSTEM_PROMPT },
    PromptSpec { key: "research.system", label: "研究助手系统提示词", default: crate::research::SYSTEM },
    PromptSpec { key: "research.extract", label: "研究证据提取指令", default: crate::research::EXTRACT },
    PromptSpec { key: "research.compareQuestion", label: "分组关联分析提问模板（{name} 分组名）", default: COMPARE_QUESTION_DEFAULT },
    PromptSpec { key: "research.deepReadQuestion", label: "论文深读提问模板", default: DEEP_READ_QUESTION_DEFAULT },
    PromptSpec { key: "news.digest", label: "AI 资讯日报指令", default: crate::news::NEWS_SYSTEM },
];

fn default_for(key: &str) -> Option<&'static str> {
    SPECS.iter().find(|spec| spec.key == key).map(|spec| spec.default)
}

/// One prompt as surfaced to the settings panel.
#[derive(Debug, Clone, Serialize)]
pub struct PromptView {
    pub key: String,
    pub label: String,
    /// Effective text sent to the LLM (override if set, else default).
    pub value: String,
    pub default: String,
    pub custom: bool,
}

/// Overrides for one app profile, persisted as `prompts.json`.
pub struct PromptStore {
    path: PathBuf,
    overrides: RwLock<HashMap<String, String>>,
}

impl PromptStore {
    /// Loads `prompts.json` from the app data dir; a missing or invalid file
    /// simply means "no overrides".
    pub fn open(app_data_dir: impl AsRef<std::path::Path>) -> Self {
        let path = app_data_dir.as_ref().join("prompts.json");
        let overrides = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<HashMap<String, String>>(&text).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, value)| !value.trim().is_empty())
            .collect();
        Self { path, overrides: RwLock::new(overrides) }
    }

    /// A store with no overrides that never reads or writes a file. Tests use
    /// this to exercise the default texts without touching the filesystem.
    pub fn detached() -> Self {
        Self { path: PathBuf::new(), overrides: RwLock::new(HashMap::new()) }
    }

    /// The text to send for `key`: the override when present, else the
    /// built-in default. Unknown keys yield an empty string (callers only use
    /// registered keys).
    pub fn get(&self, key: &str) -> String {
        let overrides = self.overrides.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(value) = overrides.get(key) {
            return value.clone();
        }
        default_for(key).unwrap_or("").to_string()
    }

    /// Every registered prompt with its effective value.
    pub fn list(&self) -> Vec<PromptView> {
        SPECS
            .iter()
            .map(|spec| {
                let value = self.get(spec.key);
                let custom = value != spec.default;
                PromptView {
                    key: spec.key.to_string(),
                    label: spec.label.to_string(),
                    value,
                    default: spec.default.to_string(),
                    custom,
                }
            })
            .collect()
    }

    /// Sets or clears one override and persists the file. `None` or blank
    /// clears the override (back to default); unknown keys are rejected so a
    /// typo cannot silently store an unused entry.
    pub fn set(&self, key: &str, value: Option<&str>) -> Result<(), String> {
        if default_for(key).is_none() {
            return Err(format!("未知的提示词：{key}"));
        }
        {
            let mut overrides = self.overrides.write().unwrap_or_else(PoisonError::into_inner);
            match value.map(str::trim) {
                None | Some("") => {
                    overrides.remove(key);
                }
                Some(text) => {
                    overrides.insert(key.to_string(), text.to_string());
                }
            }
        }
        self.persist()
    }

    /// Writes the non-empty overrides to `prompts.json`. A store with no
    /// target path (tests) silently skips persistence.
    fn persist(&self) -> Result<(), String> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        let overrides = self.overrides.read().unwrap_or_else(PoisonError::into_inner);
        if overrides.is_empty() {
            // All defaults again: remove the file instead of storing `{}`.
            match std::fs::remove_file(&self.path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("删除 {}: {e}", self.path.display())),
            }
        } else {
            let json = serde_json::to_string_pretty(&*overrides)
                .map_err(|e| format!("序列化提示词配置失败：{e}"))?;
            if let Some(parent) = self.path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("创建 {}: {e}", parent.display()))?;
            }
            std::fs::write(&self.path, json)
                .map_err(|e| format!("写入 {}: {e}", self.path.display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_keys_are_unique_and_defaults_present() {
        let mut seen = std::collections::HashSet::new();
        for spec in SPECS {
            assert!(seen.insert(spec.key), "duplicate key {}", spec.key);
            assert!(!spec.default.trim().is_empty(), "{} has an empty default", spec.key);
            assert!(!spec.label.trim().is_empty(), "{} has no label", spec.key);
        }
        assert!(SPECS.len() >= 20, "expected the full registry, got {}", SPECS.len());
    }

    #[test]
    fn get_without_override_returns_the_default() {
        let store = PromptStore::detached();
        assert_eq!(store.get("translate.single"), crate::service::TRANSLATE_SYSTEM);
        assert_eq!(store.get("chat.base"), crate::service::SYSTEM_PROMPT_BASE);
        assert_eq!(store.get("no.such.key"), "");
    }

    #[test]
    fn list_marks_only_overridden_entries_custom() {
        let dir = tempfile::tempdir().unwrap();
        let store = PromptStore::open(dir.path());
        assert!(store.list().iter().all(|row| !row.custom));
        store.set("figure", Some("只列图表元素。")).unwrap();
        let rows = store.list();
        let figure = rows.iter().find(|row| row.key == "figure").unwrap();
        assert!(figure.custom);
        assert_eq!(figure.value, "只列图表元素。");
        let others = rows.iter().filter(|row| row.key != "figure").all(|row| !row.custom);
        assert!(others);
    }

    #[test]
    fn overrides_survive_a_reload_and_blank_values_revert() {
        let dir = tempfile::tempdir().unwrap();
        {
            let store = PromptStore::open(dir.path());
            store.set("translate.dub", Some("口语化翻译。")).unwrap();
            store.set("formula", Some("  逐符号讲解。  ")).unwrap();
        }
        let store = PromptStore::open(dir.path());
        assert_eq!(store.get("translate.dub"), "口语化翻译。");
        assert_eq!(store.get("formula"), "逐符号讲解。");

        store.set("formula", None).unwrap();
        assert_eq!(store.get("formula"), crate::formula::SYSTEM_PROMPT);
        // Blank text counts as "revert" too.
        store.set("translate.dub", Some("   ")).unwrap();
        assert_eq!(store.get("translate.dub"), crate::dub::TRANSLATE_SYSTEM);
        // Every override gone: the file is removed, not left as `{}`.
        assert!(!dir.path().join("prompts.json").exists());
    }

    #[test]
    fn set_rejects_unknown_keys() {
        let store = PromptStore::detached();
        assert!(store.set("not.a.prompt", Some("x")).is_err());
        // …and nothing was stored.
        assert_eq!(store.get("not.a.prompt"), "");
    }

    #[test]
    fn detached_store_never_writes_a_file() {
        let store = PromptStore::detached();
        store.set("chat.summary", Some("只保留结论。")).unwrap();
        assert_eq!(store.get("chat.summary"), "只保留结论。");
    }

    #[test]
    fn template_defaults_carry_placeholders() {
        assert!(SPECS.iter().find(|s| s.key == "course.system").unwrap().default.contains("{title}"));
        assert!(SPECS.iter().find(|s| s.key == "course.system").unwrap().default.contains("{instructor}"));
        assert!(SPECS.iter().find(|s| s.key == "paper.system").unwrap().default.contains("{title}"));
        assert!(SPECS.iter().find(|s| s.key == "spec.system").unwrap().default.contains("{title}"));
        assert!(SPECS.iter().find(|s| s.key == "research.compareQuestion").unwrap().default.contains("{name}"));
    }
}
