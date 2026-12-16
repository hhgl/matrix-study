//! Skills library: scans `SKILL.md` (+ optional `manifest.yaml`) folders, keeps an
//! in-app text copy, and loads guidance files under a character budget.
//!
//! The parser only understands the YAML subset the skill files use: block
//! mappings/sequences, quoted/plain scalars, flow lists and `|`/`>` block
//! scalars — enough for frontmatter and manifests without adding a dependency.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub const SKILLS_CONFIG_FILE: &str = "skills.json";
pub const SKILLS_DIR_NAME: &str = "skills";
pub const DEFAULT_BUDGET_CHARS: usize = 32_000;
pub const MAX_FILE_CHARS: usize = 64_000;
const MAX_SYNC_FILE_BYTES: u64 = 256 * 1024;
const TEXT_EXTS: &[&str] = &["md", "markdown", "yaml", "yml", "json", "txt"];

/// Feature slots the app knows how to fill with a skill digest.
pub const FEATURE_DEEP_READING: &str = "deep_reading";
pub const FEATURE_GROUNDING: &str = "grounding";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillsConfig {
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub disabled: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub root: String,
    pub path: String,
    pub has_manifest: bool,
    pub requires_scripts: bool,
    pub loadable: bool,
    pub disabled: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillIssue {
    pub id: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillCatalog {
    pub skills: Vec<SkillEntry>,
    pub issues: Vec<SkillIssue>,
    pub root: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillFileInfo {
    pub path: String,
    pub chars: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillOnDemand {
    pub condition: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDigest {
    pub entry: SkillEntry,
    pub body: String,
    pub files: Vec<SkillFileInfo>,
    /// Declared on-demand reference files (condition + relative path).
    pub on_demand: Vec<SkillOnDemand>,
    pub text: String,
    pub warnings: Vec<String>,
    pub budget: usize,
    /// Loaded content per file (path, text), for callers that need individual
    /// reference files (the agent's `load_skill` with `on_demand`).
    #[serde(skip)]
    pub file_texts: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSyncReport {
    pub source: String,
    pub dest: String,
    pub skills: usize,
    pub files: usize,
    pub bytes: u64,
    pub issues: Vec<SkillIssue>,
}

#[derive(Debug, Clone, Default)]
pub struct LoadQuery {
    pub axes: BTreeMap<String, Vec<String>>,
    pub on_demand: Vec<String>,
    pub budget: usize,
}

// ---------------------------------------------------------------------------
// Minimal YAML subset
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Yaml {
    Null,
    Scalar(String),
    Map(BTreeMap<String, Yaml>),
    Seq(Vec<Yaml>),
}

impl Yaml {
    fn as_str(&self) -> Option<&str> {
        match self {
            Yaml::Scalar(s) => Some(s),
            _ => None,
        }
    }
    fn as_map(&self) -> Option<&BTreeMap<String, Yaml>> {
        match self {
            Yaml::Map(m) => Some(m),
            _ => None,
        }
    }
    fn get(&self, key: &str) -> Option<&Yaml> {
        self.as_map()?.get(key)
    }
    fn keys(&self) -> Vec<&str> {
        self.as_map().map(|m| m.keys().map(|k| k.as_str()).collect()).unwrap_or_default()
    }
}

struct YamlLines<'a> {
    lines: Vec<&'a str>,
    pos: usize,
}

impl<'a> YamlLines<'a> {
    fn new(text: &'a str) -> Self {
        Self { lines: text.lines().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect(), pos: 0 }
    }

    fn skip_blank(&mut self) {
        while self.pos < self.lines.len() {
            let trimmed = self.lines[self.pos].trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn indent_of(line: &str) -> Result<usize, String> {
        let mut count = 0;
        for ch in line.chars() {
            match ch {
                ' ' => count += 1,
                '\t' => return Err("YAML 缩进不能使用制表符".to_string()),
                _ => break,
            }
        }
        Ok(count)
    }

    fn peek(&mut self) -> Option<(usize, usize)> {
        self.skip_blank();
        let line = self.lines.get(self.pos)?;
        let indent = Self::indent_of(line).unwrap_or(0);
        Some((self.pos, indent))
    }

    fn parse_block(&mut self, min_indent: usize) -> Result<Yaml, String> {
        let Some((_, indent)) = self.peek() else { return Ok(Yaml::Null) };
        if indent < min_indent {
            return Ok(Yaml::Null);
        }
        let trimmed = self.lines[self.pos].trim_start();
        if trimmed == "-" || trimmed.starts_with("- ") {
            self.parse_seq(indent)
        } else if trimmed.contains(": ") || trimmed.ends_with(':') {
            Ok(Yaml::Map(self.parse_map(indent)?))
        } else {
            self.pos += 1;
            Ok(Yaml::Scalar(parse_scalar(trimmed)))
        }
    }

    fn parse_map(&mut self, indent: usize) -> Result<BTreeMap<String, Yaml>, String> {
        let mut map = BTreeMap::new();
        loop {
            let Some((line_idx, line_indent)) = self.peek() else { break };
            if line_indent != indent {
                break;
            }
            let line = self.lines[line_idx];
            let trimmed = line.trim_start();
            if trimmed == "-" || trimmed.starts_with("- ") {
                break;
            }
            let Some(colon) = find_key_colon(trimmed) else {
                return Err(format!("YAML 第 {} 行缺少冒号：{}", line_idx + 1, trimmed));
            };
            let key = unquote_key(trimmed[..colon].trim());
            let rest = trimmed[colon + 1..].trim();
            self.pos += 1;
            let value = self.parse_value(indent, rest)?;
            map.insert(key, value);
        }
        Ok(map)
    }

    fn parse_value(&mut self, parent_indent: usize, rest: &str) -> Result<Yaml, String> {
        let rest = strip_inline_comment(rest);
        if let Some((indicator, chomp)) = block_scalar_indicator(&rest) {
            return Ok(Yaml::Scalar(self.parse_block_scalar(parent_indent, indicator, chomp)));
        }
        if rest.is_empty() {
            if let Some((_, next_indent)) = self.peek() {
                let next_trimmed = self.lines[self.pos].trim_start();
                let is_seq_same = next_indent == parent_indent && (next_trimmed == "-" || next_trimmed.starts_with("- "));
                if next_indent > parent_indent || is_seq_same {
                    return self.parse_block(next_indent);
                }
            }
            return Ok(Yaml::Null);
        }
        if rest == "[]" {
            return Ok(Yaml::Seq(Vec::new()));
        }
        if rest == "{}" {
            return Ok(Yaml::Map(BTreeMap::new()));
        }
        if rest.starts_with('[') && rest.ends_with(']') {
            let inner = &rest[1..rest.len() - 1];
            let items = split_flow(inner).into_iter().map(|s| Yaml::Scalar(parse_scalar(s.trim()))).collect();
            return Ok(Yaml::Seq(items));
        }
        Ok(Yaml::Scalar(parse_scalar(&rest)))
    }

    fn parse_block_scalar(&mut self, parent_indent: usize, indicator: char, chomp: char) -> String {
        let mut collected: Vec<&str> = Vec::new();
        let mut block_indent: Option<usize> = None;
        while self.pos < self.lines.len() {
            let line = self.lines[self.pos];
            if line.trim().is_empty() {
                collected.push("");
                self.pos += 1;
                continue;
            }
            let indent = Self::indent_of(line).unwrap_or(0);
            if indent <= parent_indent {
                break;
            }
            if block_indent.is_none() || indent < block_indent.unwrap() {
                block_indent = Some(indent);
            }
            collected.push(line);
            self.pos += 1;
        }
        // Drop trailing blank lines; chomping decides the ending newline.
        while collected.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
            collected.pop();
        }
        let base = block_indent.unwrap_or(parent_indent + 2);
        let stripped: Vec<String> = collected
            .iter()
            .map(|line| {
                if line.trim().is_empty() {
                    String::new()
                } else if line.len() >= base {
                    line[base..].to_string()
                } else {
                    line.trim_start().to_string()
                }
            })
            .collect();
        let mut out = String::new();
        if indicator == '|' {
            out.push_str(&stripped.join("\n"));
        } else {
            // Folded style: join adjacent non-empty lines with a space, keep blank lines as newlines.
            let mut prev_empty = true;
            for line in &stripped {
                if line.is_empty() {
                    out.push('\n');
                    prev_empty = true;
                } else {
                    if !prev_empty && !out.is_empty() && !out.ends_with('\n') {
                        out.push(' ');
                    }
                    out.push_str(line);
                    prev_empty = false;
                }
            }
        }
        match chomp {
            '-' => out,
            '+' => {
                out.push('\n');
                out
            }
            _ => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out
            }
        }
    }

    fn parse_seq(&mut self, indent: usize) -> Result<Yaml, String> {
        let mut items = Vec::new();
        loop {
            let Some((line_idx, line_indent)) = self.peek() else { break };
            if line_indent != indent {
                break;
            }
            let line = self.lines[line_idx];
            let trimmed = line.trim_start();
            if !(trimmed == "-" || trimmed.starts_with("- ")) {
                break;
            }
            let item_text = trimmed[1..].trim();
            self.pos += 1;
            if item_text.is_empty() {
                let value = if let Some((_, next_indent)) = self.peek() {
                    if next_indent > indent {
                        self.parse_block(next_indent)?
                    } else {
                        Yaml::Null
                    }
                } else {
                    Yaml::Null
                };
                items.push(value);
                continue;
            }
            // A sequence item can start an inline mapping: `- key: value`.
            if let Some(colon) = find_key_colon(item_text) {
                let key = unquote_key(item_text[..colon].trim());
                let rest = item_text[colon + 1..].trim();
                let mut map = BTreeMap::new();
                let value = self.parse_value(indent, rest)?;
                map.insert(key, value);
                // Continuation keys of the same item.
                if let Some((_, next_indent)) = self.peek() {
                    if next_indent > indent {
                        if let Yaml::Map(more) = self.parse_block(next_indent)? {
                            for (k, v) in more {
                                map.insert(k, v);
                            }
                        }
                    }
                }
                items.push(Yaml::Map(map));
                continue;
            }
            items.push(Yaml::Scalar(parse_scalar(item_text)));
        }
        Ok(Yaml::Seq(items))
    }
}

fn find_key_colon(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut quote: Option<u8> = None;
    for (i, &b) in bytes.iter().enumerate() {
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => {
                if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b':' && (i + 1 == bytes.len() || bytes[i + 1] == b' ' || bytes[i + 1] == b'\t') {
                    return Some(i);
                }
            }
        }
    }
    None
}

fn unquote_key(key: &str) -> String {
    if key.len() >= 2 && ((key.starts_with('"') && key.ends_with('"')) || (key.starts_with('\'') && key.ends_with('\''))) {
        key[1..key.len() - 1].to_string()
    } else {
        key.to_string()
    }
}

fn strip_inline_comment(rest: &str) -> String {
    let bytes = rest.as_bytes();
    let mut quote: Option<u8> = None;
    let mut out = String::new();
    let mut chars = rest.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        match quote {
            Some(q) => {
                out.push(ch);
                if ch as u8 == q {
                    quote = None;
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch as u8);
                    out.push(ch);
                } else if ch == '#' && i > 0 && (bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
                    break;
                } else {
                    out.push(ch);
                }
            }
        }
    }
    out.trim_end().to_string()
}

fn block_scalar_indicator(rest: &str) -> Option<(char, char)> {
    let mut chars = rest.chars();
    let first = chars.next()?;
    if first != '|' && first != '>' {
        return None;
    }
    let tail: String = chars.collect();
    let chomp = match tail.as_str() {
        "" => ' ',
        "-" => '-',
        "+" => '+',
        _ => return None,
    };
    Some((first, chomp))
}

fn parse_scalar(raw: &str) -> String {
    let raw = raw.trim();
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        return inner.replace("\\\"", "\"").replace("\\n", "\n").replace("\\t", "\t").replace("\\\\", "\\");
    }
    if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        return raw[1..raw.len() - 1].replace("''", "'");
    }
    raw.to_string()
}

fn split_flow(inner: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in inner.chars() {
        match quote {
            Some(q) => {
                current.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None => {
                if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    current.push(ch);
                } else if ch == ',' {
                    parts.push(current.trim().to_string());
                    current.clear();
                } else {
                    current.push(ch);
                }
            }
        }
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }
    parts
}

pub fn parse_yaml(text: &str) -> Result<Yaml, String> {
    let mut lines = YamlLines::new(text);
    let Some((_, indent)) = lines.peek() else { return Ok(Yaml::Null) };
    let root = lines.parse_block(indent)?;
    lines.skip_blank();
    if lines.pos < lines.lines.len() {
        return Err(format!("YAML 第 {} 行无法解析：{}", lines.pos + 1, lines.lines[lines.pos].trim()));
    }
    Ok(root)
}

/// Split a SKILL.md into (frontmatter, body). Errors when the frontmatter is missing or unclosed.
fn split_frontmatter(text: &str) -> Result<(String, String), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized = text.replace("\r\n", "\n");
    let Some(rest) = normalized.strip_prefix("---\n") else {
        return Err("缺少 frontmatter（文件应以 --- 开头）".to_string());
    };
    if let Some((front, body)) = rest.split_once("\n---\n") {
        return Ok((front.to_string(), body.to_string()));
    }
    if let Some(front) = rest.strip_suffix("\n---") {
        return Ok((front.to_string(), String::new()));
    }
    Err("frontmatter 没有结束行 ---".to_string())
}

// ---------------------------------------------------------------------------
// Skill metadata
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct Axis {
    pub values: BTreeMap<String, String>,
    pub default: Option<String>,
    pub multi: bool,
}

#[derive(Debug, Clone, Default)]
pub struct OnDemand {
    pub condition: String,
    pub path: String,
}

#[derive(Debug, Clone, Default)]
pub struct Manifest {
    pub always_load: Vec<String>,
    pub axes: BTreeMap<String, Axis>,
    pub on_demand: Vec<OnDemand>,
    pub requires_scripts: bool,
}

fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let yaml = parse_yaml(text)?;
    let mut manifest = Manifest::default();
    if let Some(list) = yaml.get("always_load").and_then(|v| match v {
        Yaml::Seq(items) => Some(items.iter().filter_map(|i| i.as_str().map(|s| s.to_string())).collect::<Vec<_>>()),
        _ => None,
    }) {
        manifest.always_load = list;
    }
    if let Some(axes) = yaml.get("axes").and_then(|v| v.as_map()) {
        for (name, value) in axes {
            let mut axis = Axis::default();
            if let Some(values) = value.get("values").and_then(|v| v.as_map()) {
                for (k, v) in values {
                    if let Some(s) = v.as_str() {
                        axis.values.insert(k.clone(), s.to_string());
                    }
                }
            }
            axis.default = value.get("default").and_then(|v| v.as_str()).map(|s| s.to_string());
            axis.multi = value.get("multi").and_then(|v| v.as_str()) == Some("true");
            manifest.axes.insert(name.clone(), axis);
        }
    }
    if let Some(references) = yaml.get("references").and_then(|v| v.as_map()) {
        if let Some(list) = references.get("on_demand") {
            if let Yaml::Seq(items) = list {
                for item in items {
                    let mut entry = OnDemand::default();
                    for (k, v) in item.as_map().into_iter().flatten() {
                        match (k.as_str(), v.as_str()) {
                            ("condition", Some(s)) => entry.condition = s.to_string(),
                            ("path", Some(s)) => entry.path = s.to_string(),
                            _ => {}
                        }
                    }
                    if !entry.path.is_empty() {
                        manifest.on_demand.push(entry);
                    }
                }
            }
        }
    }
    let keys = yaml.keys();
    manifest.requires_scripts = keys.contains(&"quality_tools") || keys.contains(&"scripts");
    Ok(manifest)
}

#[derive(Debug)]
struct SkillPaths {
    id: String,
    name: String,
    description: String,
    version: Option<String>,
    root: PathBuf,
    skill_md: PathBuf,
}

fn read_skill(id: &str, root: &Path, skill_md: &Path) -> Result<SkillPaths, String> {
    let text = std::fs::read_to_string(skill_md).map_err(|e| format!("读取 {skill_md:?} 失败：{e}"))?;
    let (front, _body) = split_frontmatter(&text)?;
    let yaml = parse_yaml(&front).map_err(|e| format!("frontmatter 解析失败：{e}"))?;
    let name = yaml
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "frontmatter 缺少 name".to_string())?;
    let description = yaml
        .get("description")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "frontmatter 缺少 description".to_string())?;
    let version = yaml
        .get("metadata")
        .and_then(|m| m.get("version"))
        .and_then(|v| v.as_str())
        .or_else(|| yaml.get("version").and_then(|v| v.as_str()))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Ok(SkillPaths {
        id: id.to_string(),
        name: name.clone(),
        description,
        version,
        root: root.to_path_buf(),
        skill_md: skill_md.to_path_buf(),
    })
}

fn manifest_path(dir: &Path) -> Option<PathBuf> {
    for name in ["manifest.yaml", "manifest.yml"] {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Config and paths
// ---------------------------------------------------------------------------

fn config_path(app_data: &Path) -> PathBuf {
    app_data.join(SKILLS_CONFIG_FILE)
}

pub fn load_config(app_data: &Path) -> SkillsConfig {
    let path = config_path(app_data);
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_config(app_data: &Path, config: &SkillsConfig) -> Result<(), String> {
    std::fs::create_dir_all(app_data).map_err(|e| format!("创建应用数据目录失败：{e}"))?;
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(config_path(app_data), text).map_err(|e| format!("保存 skills.json 失败：{e}"))
}

fn expand_path(raw: &str, home: &Path) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home.join(rest);
    }
    let p = PathBuf::from(trimmed);
    if p.is_relative() {
        home.join(p)
    } else {
        p
    }
}

pub fn skills_root(app_data: &Path) -> PathBuf {
    app_data.join(SKILLS_DIR_NAME)
}

pub fn source_root(app_data: &Path, home: &Path) -> PathBuf {
    let config = load_config(app_data);
    match config.source.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => expand_path(raw, home),
        None => home.join(".claude").join("skills"),
    }
}

// ---------------------------------------------------------------------------
// Sync (in-app copy)
// ---------------------------------------------------------------------------

fn is_text_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            let lower = e.to_ascii_lowercase();
            TEXT_EXTS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

fn copy_text_files(source: &Path, dest: &Path, issues: &mut Vec<SkillIssue>, id: &str) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut stack = vec![source.to_path_buf()];
    if let Err(e) = std::fs::create_dir_all(dest) {
        issues.push(SkillIssue { id: id.to_string(), message: format!("创建目录失败：{e}") });
        return (0, 0);
    }
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            issues.push(SkillIssue { id: id.to_string(), message: format!("无法读取目录：{}", dir.display()) });
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
            if meta.file_type().is_symlink() {
                continue;
            }
            let rel = match path.strip_prefix(source) {
                Ok(r) => r.to_path_buf(),
                Err(_) => continue,
            };
            if meta.is_dir() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name.starts_with('.') {
                    continue;
                }
                stack.push(path);
                continue;
            }
            if !meta.is_file() || !is_text_file(&path) {
                continue;
            }
            if meta.len() > MAX_SYNC_FILE_BYTES {
                issues.push(SkillIssue {
                    id: id.to_string(),
                    message: format!("跳过过大的文本文件：{}（{} 字节）", rel.display(), meta.len()),
                });
                continue;
            }
            let target = dest.join(&rel);
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::copy(&path, &target) {
                Ok(n) => {
                    files += 1;
                    bytes += n;
                }
                Err(e) => issues.push(SkillIssue { id: id.to_string(), message: format!("复制 {} 失败：{e}", rel.display()) }),
            }
        }
    }
    (files, bytes)
}

/// Copy the text files of every skill (directories holding SKILL.md) from the source
/// folder into the app data copy. Scripts, binaries and big assets are skipped.
pub fn sync_skills(app_data: &Path, home: &Path, source_override: Option<&str>) -> Result<SkillSyncReport, String> {
    let source = match source_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => expand_path(raw, home),
        None => source_root(app_data, home),
    };
    if !source.is_dir() {
        return Err(format!("技能源目录不存在：{}", source.display()));
    }
    let dest = skills_root(app_data);
    std::fs::create_dir_all(&dest).map_err(|e| format!("创建技能副本目录失败：{e}"))?;
    let mut entries: Vec<_> = std::fs::read_dir(&source)
        .map_err(|e| format!("无法读取技能源目录：{e}"))?
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    let mut issues = Vec::new();
    let mut skills = 0usize;
    let mut files = 0usize;
    let mut bytes = 0u64;
    for dir in entries {
        let name = match dir.file_name().and_then(|n| n.to_str()) {
            Some(n) if !n.starts_with('.') => n.to_string(),
            _ => continue,
        };
        if !dir.is_dir() || !dir.join("SKILL.md").is_file() {
            continue;
        }
        let target = dest.join(&name);
        if target.exists() {
            std::fs::remove_dir_all(&target).map_err(|e| format!("清理旧副本 {name} 失败：{e}"))?;
        }
        let (f, b) = copy_text_files(&dir, &target, &mut issues, &name);
        skills += 1;
        files += f;
        bytes += b;
    }
    if skills == 0 {
        return Err(format!("源目录里没有找到技能（需要含 SKILL.md 的子目录）：{}", source.display()));
    }
    // Persist the source so later scans and the UI know where the copy came from.
    let mut config = load_config(app_data);
    config.source = Some(source.to_string_lossy().to_string());
    save_config(app_data, &config)?;
    Ok(SkillSyncReport {
        source: source.to_string_lossy().to_string(),
        dest: dest.to_string_lossy().to_string(),
        skills,
        files,
        bytes,
        issues,
    })
}

// ---------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------

fn scan_root(root: &Path, disabled: &[String], skills: &mut Vec<SkillEntry>, issues: &mut Vec<SkillIssue>, seen: &mut HashSet<String>) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        if name.starts_with('.') {
            continue;
        }
        let (id, skill_md, dir_root) = if path.is_dir() {
            let skill_md = path.join("SKILL.md");
            if !skill_md.is_file() {
                continue;
            }
            (name.clone(), skill_md, path.clone())
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            (name.trim_end_matches(".md").to_string(), path.clone(), root.to_path_buf())
        } else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        match read_skill(&id, root, &skill_md) {
            Ok(parsed) => {
                let manifest = manifest_path(&dir_root).and_then(|p| {
                    match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| parse_manifest(&t)) {
                        Ok(m) => Some(Ok(m)),
                        Err(e) => {
                            issues.push(SkillIssue {
                                id: id.clone(),
                                message: format!("manifest 解析失败：{e}"),
                            });
                            Some(Err(()))
                        }
                    }
                });
                let (has_manifest, requires_scripts, manifest_ok) = match manifest {
                    Some(Ok(m)) => (true, m.requires_scripts, true),
                    Some(Err(())) => (true, false, false),
                    None => (false, false, true),
                };
                let mut warnings = Vec::new();
                if requires_scripts {
                    warnings.push("需要运行本地脚本，应用内暂不可加载".to_string());
                }
                if !manifest_ok {
                    warnings.push("manifest 无法解析".to_string());
                }
                skills.push(SkillEntry {
                    id,
                    name: parsed.name,
                    description: parsed.description,
                    version: parsed.version,
                    root: parsed.root.to_string_lossy().to_string(),
                    path: parsed.skill_md.to_string_lossy().to_string(),
                    has_manifest,
                    requires_scripts,
                    loadable: manifest_ok && !requires_scripts,
                    disabled: disabled.contains(&parsed.id),
                    warnings,
                });
            }
            Err(e) => issues.push(SkillIssue { id, message: e }),
        }
    }
}

/// Scan the in-app copy (`<app_data>/skills`). On the very first run the copy is
/// populated from the configured source folder automatically.
pub fn catalog(app_data: &Path, home: &Path) -> SkillCatalog {
    let root = skills_root(app_data);
    if !root.exists() || !has_any_skill(&root) {
        let source = source_root(app_data, home);
        if source.is_dir() {
            let _ = sync_skills(app_data, home, None);
        }
    }
    let config = load_config(app_data);
    let mut skills = Vec::new();
    let mut issues = Vec::new();
    let mut seen = HashSet::new();
    scan_root(&root, &config.disabled, &mut skills, &mut issues, &mut seen);
    skills.sort_by(|a, b| a.id.cmp(&b.id));
    SkillCatalog {
        skills,
        issues,
        root: root.to_string_lossy().to_string(),
        source: source_root(app_data, home).to_string_lossy().to_string(),
    }
}

fn has_any_skill(root: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(root) else { return false };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && path.join("SKILL.md").is_file() {
            return true;
        }
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("md") {
            return true;
        }
    }
    false
}

pub fn set_enabled(app_data: &Path, home: &Path, id: &str, enabled: bool) -> Result<SkillCatalog, String> {
    let root = skills_root(app_data);
    if !root.join(id).join("SKILL.md").is_file() && !root.join(format!("{id}.md")).is_file() {
        return Err(format!("没有名为「{id}」的技能"));
    }
    let mut config = load_config(app_data);
    config.disabled.retain(|d| d != id);
    if !enabled {
        config.disabled.push(id.to_string());
    }
    save_config(app_data, &config)?;
    Ok(catalog(app_data, home))
}

pub fn set_source(app_data: &Path, home: &Path, source: &str) -> Result<SkillCatalog, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("技能源目录不能为空".to_string());
    }
    let path = expand_path(trimmed, home);
    if !path.is_dir() {
        return Err(format!("技能源目录不存在：{}", path.display()));
    }
    let mut config = load_config(app_data);
    config.source = Some(path.to_string_lossy().to_string());
    save_config(app_data, &config)?;
    Ok(catalog(app_data, home))
}

// ---------------------------------------------------------------------------
// Digest loading
// ---------------------------------------------------------------------------

fn safe_join(root: &Path, base: &Path, rel: &str) -> Result<PathBuf, String> {
    let canonical_root = std::fs::canonicalize(root).map_err(|e| format!("技能根目录无法解析：{e}"))?;
    let candidate = base.join(rel);
    let canonical = std::fs::canonicalize(&candidate).map_err(|_| format!("技能文件缺失：{rel}"))?;
    if !canonical.starts_with(&canonical_root) {
        return Err(format!("技能文件越出技能目录：{rel}"));
    }
    if !canonical.is_file() {
        return Err(format!("技能文件不是普通文件：{rel}"));
    }
    Ok(canonical)
}

pub(crate) fn normalize_rel(rel: &str) -> String {
    let slashed = rel.trim().replace('\\', "/");
    slashed.trim_start_matches("./").to_string()
}

fn read_limited(path: &Path, rel: &str, warnings: &mut Vec<String>) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).to_string());
    let count = text.chars().count();
    if count > MAX_FILE_CHARS {
        warnings.push(format!("文件 {rel} 超过 {MAX_FILE_CHARS} 字符，已截断"));
        text.chars().take(MAX_FILE_CHARS).collect()
    } else {
        text
    }
}

fn entry_by_id(app_data: &Path, home: &Path, id: &str) -> Result<SkillEntry, String> {
    let cat = catalog(app_data, home);
    cat.skills
        .into_iter()
        .find(|s| s.id == id || s.name == id)
        .ok_or_else(|| format!("没有名为「{id}」的技能"))
}

/// Load a skill digest with the given axis values and on-demand files.
pub fn load_digest(app_data: &Path, home: &Path, id: &str, query: &LoadQuery) -> Result<SkillDigest, String> {
    let entry = entry_by_id(app_data, home, id)?;
    if entry.disabled {
        return Err(format!("技能「{}」已停用", entry.id));
    }
    if entry.requires_scripts {
        return Err(format!("技能「{}」需要运行本地脚本，应用内暂不支持", entry.id));
    }
    if !entry.loadable {
        return Err(format!("技能「{}」当前无法加载：{}", entry.id, entry.warnings.join("；")));
    }
    let root = PathBuf::from(&entry.root);
    let skill_md = PathBuf::from(&entry.path);
    let is_flat = skill_md.parent() == Some(root.as_path());
    let base = if is_flat { root.clone() } else { skill_md.parent().unwrap_or(&root).to_path_buf() };
    let text = std::fs::read_to_string(&skill_md).map_err(|e| format!("读取技能文件失败：{e}"))?;
    let (_, body_raw) = split_frontmatter(&text)?;
    let manifest = if is_flat {
        Manifest::default()
    } else {
        match manifest_path(&base) {
            Some(p) => {
                let raw = std::fs::read_to_string(&p).map_err(|e| format!("读取 manifest 失败：{e}"))?;
                parse_manifest(&raw)?
            }
            None => Manifest::default(),
        }
    };

    let mut paths: Vec<String> = Vec::new();
    for rel in &manifest.always_load {
        paths.push(normalize_rel(rel));
    }
    for (name, axis) in &manifest.axes {
        let requested: Vec<String> = query
            .axes
            .get(name)
            .map(|v| v.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        let chosen: Vec<String> = if requested.is_empty() {
            axis.default.iter().cloned().collect()
        } else {
            requested
        };
        for value in chosen {
            match axis.values.get(&value) {
                Some(rel) => paths.push(normalize_rel(rel)),
                None => return Err(format!("技能「{}」的轴 {name} 没有取值「{value}」", entry.id)),
            }
        }
    }
    for rel in &query.on_demand {
        let rel = normalize_rel(rel);
        let declared = manifest.on_demand.iter().any(|d| normalize_rel(&d.path) == rel);
        if !declared {
            let available: Vec<String> = manifest
                .on_demand
                .iter()
                .map(|d| normalize_rel(&d.path))
                .collect();
            return Err(format!(
                "技能「{}」没有声明按需文件「{rel}」。可用的按需文件：{}；always_load 的文件已随技能加载，不需要再传。",
                entry.id,
                if available.is_empty() {
                    "（无）".to_string()
                } else {
                    available.join("、")
                }
            ));
        }
        paths.push(rel);
    }
    let mut seen = HashSet::new();
    paths.retain(|p| seen.insert(p.clone()));

    let budget = if query.budget == 0 { DEFAULT_BUDGET_CHARS } else { query.budget };
    let mut warnings: Vec<String> = Vec::new();
    let mut remaining = budget;
    let mut files: Vec<SkillFileInfo> = Vec::new();

    let body_full = if body_raw.chars().count() > MAX_FILE_CHARS {
        warnings.push(format!("文件 SKILL.md 超过 {MAX_FILE_CHARS} 字符，已截断"));
        body_raw.chars().take(MAX_FILE_CHARS).collect()
    } else {
        body_raw
    };
    let body_chars = body_full.chars().count();
    let body_loaded: String = body_full.chars().take(remaining).collect();
    let body_used = body_loaded.chars().count();
    let body_truncated = body_used < body_chars;
    if body_truncated {
        warnings.push(format!("技能正文超过预算，已截断到 {body_used} 字符"));
    }
    remaining -= body_used;
    files.push(SkillFileInfo { path: "SKILL.md".to_string(), chars: body_used, truncated: body_truncated });

    let mut text = format!("<skill name=\"{}\">\n{}\n", entry.id, body_loaded.trim_end());
    let mut file_texts: Vec<(String, String)> = Vec::new();
    for rel in paths {
        if remaining == 0 {
            warnings.push("技能内容达到字符预算，后续文件未加载".to_string());
            break;
        }
        let resolved = safe_join(&root, &base, &rel)?;
        let content = read_limited(&resolved, &rel, &mut warnings);
        let total = content.chars().count();
        let loaded: String = content.chars().take(remaining).collect();
        let used = loaded.chars().count();
        let truncated = used < total;
        if truncated {
            warnings.push(format!("文件 {rel} 受预算限制截断"));
        }
        remaining -= used;
        files.push(SkillFileInfo { path: rel.clone(), chars: used, truncated });
        file_texts.push((rel.clone(), loaded.trim_end().to_string()));
        text.push_str(&format!("\n## {rel}\n{content_trim}\n", content_trim = loaded.trim_end()));
    }
    text.push_str("</skill>");
    let on_demand = manifest
        .on_demand
        .iter()
        .map(|d| SkillOnDemand { condition: d.condition.clone(), path: d.path.clone() })
        .collect();
    Ok(SkillDigest {
        entry,
        body: body_loaded,
        files,
        on_demand,
        text,
        warnings,
        budget,
        file_texts,
    })
}

/// Load a skill with default axis values (no on-demand files).
pub fn load_skill(app_data: &Path, home: &Path, id: &str) -> Result<SkillDigest, String> {
    load_digest(app_data, home, id, &LoadQuery::default())
}

/// Load the digest needed by an app feature slot.
pub fn load_for_feature(app_data: &Path, home: &Path, feature: &str) -> Result<SkillDigest, String> {
    match feature {
        FEATURE_DEEP_READING => load_skill(app_data, home, "nature-paper-xray"),
        FEATURE_GROUNDING => {
            let query = LoadQuery {
                axes: BTreeMap::from([("source_format".to_string(), vec!["pdf-text".to_string()])]),
                on_demand: vec!["references/grounding-rules.md".to_string()],
                budget: 0,
            };
            load_digest(app_data, home, "nature-reader", &query)
        }
        other => Err(format!("未知的技能槽位：{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }

    fn fake_skill(root: &Path, id: &str, manifest: Option<&str>, body: &str) {
        write(
            &root.join(id).join("SKILL.md"),
            &format!("---\nname: {id}\ndescription: >\n  hello {id}\n  second line\n---\n\n{body}"),
        );
        if let Some(m) = manifest {
            write(&root.join(id).join("manifest.yaml"), m);
        }
    }

    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let app_data = tmp.path().join("appdata");
        let home = tmp.path().join("home");
        std::fs::create_dir_all(&app_data).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        (tmp, app_data, home)
    }

    #[test]
    fn yaml_handles_folded_scalars_and_nested_lists() {
        let yaml = parse_yaml(
            "name: demo\nversion: 1.0.0\ndescription: >-\n  line one\n  line two\nmetadata:\n  version: \"2\"\n  tags: [a, b]\nalways_load:\n  - one.md\n  - two.md\naxes:\n  fmt:\n    values:\n      a: a.md\n      b: b.md\n    default: a\n    multi: true\nreferences:\n  on_demand:\n    - condition: when x\n      path: x.md\n    - condition: when y\n      path: y.md\n",
        )
        .unwrap();
        assert_eq!(yaml.get("description").and_then(|v| v.as_str()), Some("line one line two"));
        assert_eq!(yaml.get("metadata").and_then(|m| m.get("version")).and_then(|v| v.as_str()), Some("2"));
        let tags = yaml.get("metadata").and_then(|m| m.get("tags")).unwrap();
        assert_eq!(matches!(tags, Yaml::Seq(v) if v.len() == 2), true);
        let always = yaml.get("always_load").unwrap();
        assert_eq!(matches!(always, Yaml::Seq(v) if v.len() == 2), true);
        let manifest = parse_manifest(
            "always_load:\n  - a.md\naxes:\n  fmt:\n    values:\n      a: a.md\n    default: a\nreferences:\n  on_demand:\n    - condition: c\n      path: x.md\n",
        )
        .unwrap();
        assert_eq!(manifest.always_load, vec!["a.md".to_string()]);
        assert_eq!(manifest.axes["fmt"].default.as_deref(), Some("a"));
        assert_eq!(manifest.on_demand[0].path, "x.md");
        assert!(!manifest.requires_scripts);
    }

    #[test]
    fn frontmatter_requires_name_and_description() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        write(&root.join("bad/SKILL.md"), "---\nname: bad\n---\nbody");
        let err = read_skill("bad", root, &root.join("bad/SKILL.md")).unwrap_err();
        assert!(err.contains("description"), "{err}");
        write(&root.join("ok/SKILL.md"), "---\nname: ok\ndescription: |\n  first\n  second\n---\nbody");
        let parsed = read_skill("ok", root, &root.join("ok/SKILL.md")).unwrap();
        assert_eq!(parsed.description, "first\nsecond");
    }

    #[test]
    fn catalog_scans_copies_and_flags_script_skills() {
        let (_tmp, app_data, home) = fixture();
        let src = home.join(".claude/skills");
        fake_skill(&src, "plain", None, "# plain body\n");
        fake_skill(
            &src,
            "scripted",
            Some("name: scripted\nquality_tools:\n  prepare_script: scripts/prepare.py\n"),
            "# scripted body\n",
        );
        write(&src.join("scripted/scripts/prepare.py"), "print('hi')");
        write(&src.join("not-a-skill/readme.txt"), "x");

        let cat = catalog(&app_data, &home);
        assert_eq!(cat.skills.len(), 2, "issues: {:?}", cat.issues);
        let plain = cat.skills.iter().find(|s| s.id == "plain").unwrap();
        assert_eq!(plain.name, "plain");
        assert!(plain.description.contains("hello plain"));
        assert!(plain.loadable);
        let scripted = cat.skills.iter().find(|s| s.id == "scripted").unwrap();
        assert!(scripted.requires_scripts);
        assert!(!scripted.loadable);
        // Only text files were copied; the script did not land in the in-app copy.
        assert!(app_data.join("skills/plain/SKILL.md").is_file());
        assert!(!app_data.join("skills/scripted/scripts/prepare.py").exists());
        assert!(!app_data.join("skills/not-a-skill").exists());
    }

    #[test]
    fn digest_loads_always_and_on_demand_files_within_budget() {
        let (_tmp, app_data, home) = fixture();
        let src = home.join(".claude/skills");
        fake_skill(
            &src,
            "reader",
            Some(
                "name: reader\nalways_load:\n  - ../shared/core.md\n  - core.md\naxes:\n  fmt:\n    values:\n      a: a.md\n    default: a\nreferences:\n  on_demand:\n    - condition: c\n      path: extra.md\n",
            ),
            "# reader body\n",
        );
        write(&src.join("shared/core.md"), "shared rules");
        fake_skill(&src, "shared", None, "# shared body\n");
        write(&src.join("reader/core.md"), "core rules");
        write(&src.join("reader/a.md"), "axis a");
        write(&src.join("reader/extra.md"), "extra detail");
        let cat = catalog(&app_data, &home);
        assert!(cat.skills.iter().any(|s| s.id == "reader"));
        let digest = load_skill(&app_data, &home, "reader").unwrap();
        assert!(digest.text.contains("# reader body"));
        assert!(digest.text.contains("shared rules"));
        assert!(digest.text.contains("core rules"));
        assert!(digest.text.contains("axis a"));
        assert!(!digest.text.contains("extra detail"));
        let query = LoadQuery { axes: BTreeMap::new(), on_demand: vec!["extra.md".to_string()], budget: 0 };
        let digest = load_digest(&app_data, &home, "reader", &query).unwrap();
        assert!(digest.text.contains("extra detail"));
        let small = load_digest(&app_data, &home, "reader", &LoadQuery { budget: 20, ..Default::default() }).unwrap();
        assert!(small.warnings.iter().any(|w| w.contains("预算")), "{:?}", small.warnings);
        assert!(small.text.chars().count() < digest.text.chars().count());
    }

    #[test]
    fn digest_refuses_escapes_unknown_axes_and_disabled_skills() {
        let (_tmp, app_data, home) = fixture();
        let src = home.join(".claude/skills");
        fake_skill(
            &src,
            "tight",
            Some("always_load:\n  - ../../outside.md\n"),
            "body",
        );
        let cat = catalog(&app_data, &home);
        assert_eq!(cat.skills.len(), 1);
        write(&app_data.join("outside.md"), "secret");
        let err = load_skill(&app_data, &home, "tight").unwrap_err();
        assert!(err.contains("越出"), "{err}");
        let query = LoadQuery { on_demand: vec!["nope.md".to_string()], ..Default::default() };
        let err = load_digest(&app_data, &home, "tight", &query).unwrap_err();
        assert!(err.contains("没有声明"), "{err}");
        let cat = set_enabled(&app_data, &home, "tight", false).unwrap();
        assert!(cat.skills[0].disabled);
        let err = load_skill(&app_data, &home, "tight").unwrap_err();
        assert!(err.contains("停用"), "{err}");
    }

    #[test]
    fn escaped_parent_inside_shared_folder_is_allowed() {
        let (_tmp, app_data, home) = fixture();
        let src = home.join(".claude/skills");
        fake_skill(&src, "xray", Some("always_load:\n  - ../nature-shared/core/paper-type-taxonomy.md\n"), "body");
        write(&src.join("nature-shared/core/paper-type-taxonomy.md"), "taxonomy");
        write(&src.join("nature-shared/SKILL.md"), "---\nname: nature-shared\ndescription: shared\n---\nshared");
        let cat = catalog(&app_data, &home);
        assert!(cat.skills.iter().any(|s| s.id == "xray"), "{:?}", cat.issues);
        let digest = load_skill(&app_data, &home, "xray").unwrap();
        assert!(digest.text.contains("taxonomy"));
    }

    #[test]
    fn sync_reports_counts_and_keeps_source() {
        let (_tmp, app_data, home) = fixture();
        let src = home.join("custom-skills");
        fake_skill(&src, "one", None, "body one");
        write(&src.join("one/extra.md"), "extra");
        write(&src.join("one/img.png"), "binary");
        let report = sync_skills(&app_data, &home, Some(src.to_string_lossy().as_ref())).unwrap();
        assert_eq!(report.skills, 1);
        assert_eq!(report.files, 2);
        assert!(app_data.join("skills/one/extra.md").is_file());
        assert!(!app_data.join("skills/one/img.png").exists());
        assert_eq!(load_config(&app_data).source.as_deref(), Some(src.to_string_lossy().as_ref()));
        assert!(sync_skills(&app_data, &home, Some("/no/such/dir")).is_err());
    }
}
