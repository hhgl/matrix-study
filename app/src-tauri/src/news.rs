//! AI 资讯页的日报：把当前频道的一批 arXiv 条目压成一份中文简报。
//!
//! 数据抓取复用 [`crate::paper`] 的 arXiv API 设施（`discover_papers`
//! 命令），这里只负责「一次 LLM 调用生成日报」的提示词与装配。

use crate::paper::FeedPaper;

/// 单条摘要进入提示词前的长度上限：日报要的是信号，不是全文。
const ABSTRACT_HEAD_CHARS: usize = 400;

/// 默认收进日报的条数上限。
pub const DIGEST_MAX_PAPERS: usize = 15;

/// 日报系统提示词（settings 面板可覆盖：`news.digest`）。
pub const NEWS_SYSTEM: &str = "你是通信 AI 与大模型方向的资深研究助理。用户给你一批最新 arXiv 论文的标题、日期与摘要，请写一份中文日报：\n\
1. 按「一句话总览」开头，概括这批论文的整体动向（1-2 句）。\n\
2. 然后逐条列出值得关注的论文：**标题**（中文意译）＋ 2-3 句中文要点：解决了什么问题、方法核心、对 AI-RAN / Agentic AI / 推理系统从业者的启示。按重要性排序，最重要的放最前。\n\
3. 最后用一段「趋势观察」收尾（可选，只有当确有共性趋势时才写）。\n\
纪律：只依据给出的摘要，不要编造数字与结论；摘要信息不足时如实说“摘要未展开”；不要输出英文长段。";

/// 截断到 `max` 字符并保证落在字符边界上。
pub(crate) fn head_chars(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{cut}…")
}

/// 组装日报的用户消息：编号列表，每条 = 日期 · 标题 · 摘要头。
pub fn build_digest_prompt(papers: &[FeedPaper], max: usize) -> String {
    let mut out = String::from("以下是今天的候选论文，请生成日报：\n");
    for (index, paper) in papers.iter().take(max.max(1)).enumerate() {
        let date = if paper.published.is_empty() { "日期不详" } else { &paper.published };
        out.push_str(&format!(
            "{}. [{date}] {}\n摘要：{}\n\n",
            index + 1,
            paper.title,
            head_chars(&paper.abstract_, ABSTRACT_HEAD_CHARS),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(title: &str, abstract_: &str) -> FeedPaper {
        FeedPaper {
            arxiv_id: "2601.00001".into(),
            title: title.into(),
            authors: vec!["A".into()],
            abstract_: abstract_.into(),
            published: "2026-12-31".into(),
            primary_category: "cs.LG".into(),
            categories: vec![],
            comment: String::new(),
            journal_ref: String::new(),
            doi: String::new(),
            version: "2601.00001".into(),
        }
    }

    #[test]
    fn prompt_lists_titles_dates_and_truncated_abstracts() {
        let long = "x".repeat(900);
        let papers = vec![paper("MoL Transformer", &long), paper("Second", "短摘要")];
        let prompt = build_digest_prompt(&papers, 15);
        assert!(prompt.contains("1. [2026-12-31] MoL Transformer"));
        assert!(prompt.contains("摘要："));
        // 400 chars + ellipsis: the 900-char abstract is truncated
        assert!(prompt.contains(&format!("摘要：{}…", "x".repeat(ABSTRACT_HEAD_CHARS))));
        assert!(prompt.contains("2. [2026-12-31] Second"));
    }

    #[test]
    fn prompt_respects_the_cap_and_missing_dates() {
        let papers: Vec<_> = (0..20).map(|i| paper(&format!("T{i}"), "a")).collect();
        let prompt = build_digest_prompt(&papers, 5);
        assert!(prompt.contains("5. [2026-12-31] T4"));
        assert!(!prompt.contains("6. ["));
        let mut no_date = paper("NoDate", "a");
        no_date.published = String::new();
        assert!(build_digest_prompt(&[no_date], 5).contains("[日期不详] NoDate"));
    }

    #[test]
    fn head_chars_stays_on_a_char_boundary() {
        assert_eq!(head_chars("  hello  ", 100), "hello");
        assert_eq!(head_chars("你好世界", 2), "你好…");
    }
}

/// 统一的资讯条目：arXiv 论文、GitHub 仓库、Hacker News 故事都归一成这个
/// 结构给前端列表。`kind` 区分来源；`extra` 放一行元信息（分类/星数/得分）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NewsItem {
    pub kind: String, // "arxiv" | "github" | "hn"
    pub title: String,
    pub url: String,
    pub date: String, // YYYY-MM-DD 或空
    pub extra: String,
    pub summary: String,
}

/// 解析 GitHub 搜索 API 的一个 repo 条目。
pub fn parse_github_repo(entry: &str) -> Option<NewsItem> {
    let json: serde_json::Value = serde_json::from_str(entry).ok()?;
    let full_name = json.get("full_name")?.as_str()?.to_string();
    let title = json
        .get("description")
        .and_then(|d| d.as_str())
        .filter(|d| !d.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| full_name.clone());
    let stars = json.get("stargazers_count").and_then(|s| s.as_u64()).unwrap_or(0);
    let language = json.get("language").and_then(|l| l.as_str()).unwrap_or("");
    let pushed = json
        .get("pushed_at")
        .and_then(|p| p.as_str())
        .map(|p| p.chars().take(10).collect::<String>())
        .unwrap_or_default();
    let html_url = json.get("html_url").and_then(|u| u.as_str()).unwrap_or("").to_string();
    Some(NewsItem {
        kind: "github".into(),
        title: title.clone(),
        url: html_url,
        date: pushed,
        extra: format!("{full_name} · ★{stars} · {language}"),
        summary: title,
    })
}

/// 解析整段 GitHub API 响应（items 数组）。
pub fn parse_github_response(xml: &str) -> Vec<NewsItem> {
    let json: serde_json::Value = serde_json::from_str(xml).unwrap_or(serde_json::Value::Null);
    json.get("items")
        .and_then(|items| items.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| parse_github_repo(&item.to_string()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// 解析 Hacker News Algolia API 的一条命中。
pub fn parse_hn_hit(entry: &str) -> Option<NewsItem> {
    let json: serde_json::Value = serde_json::from_str(entry).ok()?;
    let title = json.get("title").and_then(|t| t.as_str())?.to_string();
    let url = json
        .get("url")
        .and_then(|u| u.as_str())
        .unwrap_or("")
        .to_string();
    let object_id = json.get("objectID").and_then(|o| o.as_str()).unwrap_or("").to_string();
    let link = if url.is_empty() {
        format!("https://news.ycombinator.com/item?id={object_id}")
    } else {
        url
    };
    let created = json
        .get("created_at_i")
        .and_then(|c| c.as_i64())
        .map(|secs| {
            // days since epoch → YYYY-MM-DD（UTC，列表排序够用）
            let days = secs / 86400;
            let mut year = 1970i64;
            let mut rest = days;
            loop {
                let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
                let len = if leap { 366 } else { 365 };
                if rest < len { break; }
                rest -= len;
                year += 1;
            }
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            let months = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            let mut month = 0usize;
            while rest >= months[month] {
                rest -= months[month];
                month += 1;
            }
            format!("{year:04}-{month:02}-{rest:02}", month = month + 1, rest = rest + 1)
        })
        .unwrap_or_default();
    let points = json.get("points").and_then(|p| p.as_u64()).unwrap_or(0);
    let comments = json.get("num_comments").and_then(|c| c.as_u64()).unwrap_or(0);
    let summary = json
        .get("story_text")
        .and_then(|s| s.as_str())
        .map(|s| s.chars().take(300).collect::<String>())
        .unwrap_or_default();
    Some(NewsItem {
        kind: "hn".into(),
        title,
        url: link,
        date: created,
        extra: format!("{points} points · {comments} comments"),
        summary,
    })
}

/// 解析整段 HN Algolia 响应（hits 数组）。
pub fn parse_hn_response(xml: &str) -> Vec<NewsItem> {
    let json: serde_json::Value = serde_json::from_str(xml).unwrap_or(serde_json::Value::Null);
    json.get("hits")
        .and_then(|hits| hits.as_array())
        .map(|hits| {
            hits.iter()
                .filter_map(|hit| parse_hn_hit(&hit.to_string()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// arXiv 论文转统一条目（列表混排时用）。
pub fn arxiv_item(paper: &crate::paper::FeedPaper) -> NewsItem {
    NewsItem {
        kind: "arxiv".into(),
        title: paper.title.clone(),
        url: format!("{}{}", crate::paper::ABS_URL, paper.version),
        date: paper.published.clone(),
        extra: format!("{} · {}", paper.published, paper.primary_category),
        summary: paper.abstract_.chars().take(400).collect(),
    }
}

#[cfg(test)]
mod tests2 {
    use super::*;

    #[test]
    fn parses_a_github_repo_entry() {
        let entry = r#"{"full_name":"org/ai-ran","description":"AI-RAN stack","stargazers_count":123,"language":"Rust","pushed_at":"2026-12-30T10:00:00Z","html_url":"https://github.com/org/ai-ran"}"#;
        let item = parse_github_repo(entry).expect("repo");
        assert_eq!(item.kind, "github");
        assert_eq!(item.title, "AI-RAN stack");
        assert!(item.extra.contains("★123"));
        assert!(item.extra.contains("Rust"));
        assert_eq!(item.date, "2026-12-30");
    }

    #[test]
    fn github_response_without_items_is_empty() {
        assert!(parse_github_response(r#"{"items":[]}"#).is_empty());
        assert!(parse_github_response("not json").is_empty());
    }

    #[test]
    fn parses_an_hn_hit_with_epoch_date() {
        // 2026-12-31 00:00:00 UTC = 1798675200
        let entry = r#"{"objectID":"123","title":"LLM serving","url":"https://example.com","created_at_i":1798675200,"points":42,"num_comments":7}"#;
        let item = parse_hn_hit(entry).expect("hit");
        assert_eq!(item.kind, "hn");
        assert_eq!(item.date, "2026-12-31");
        assert!(item.extra.contains("42 points"));
        assert_eq!(item.url, "https://example.com");
    }

    #[test]
    fn hn_hit_without_url_falls_back_to_the_item_page() {
        let entry = r#"{"objectID":"99","title":"Ask HN: agent memory?","created_at_i":1796323200,"points":1,"num_comments":0}"#;
        let item = parse_hn_hit(entry).expect("hit");
        assert_eq!(item.url, "https://news.ycombinator.com/item?id=99");
    }

    #[test]
    fn arxiv_item_carries_the_abs_link() {
        let paper = crate::paper::FeedPaper {
            arxiv_id: "2601.1".into(),
            version: "2601.1".into(),
            title: "T".into(),
            authors: vec![],
            abstract_: "A".into(),
            published: "2026-12-31".into(),
            primary_category: "cs.LG".into(),
            categories: vec![],
            comment: String::new(),
            journal_ref: String::new(),
            doi: String::new(),
        };
        let item = arxiv_item(&paper);
        assert_eq!(item.url, "https://arxiv.org/abs/2601.1");
        assert_eq!(item.kind, "arxiv");
    }
}

/// GitHub 仓库搜索：`q` 为完整 GitHub search query（如 `AI-RAN created:>2026-12-01`），
/// 按最佳匹配排序取前 `max` 条。
pub async fn fetch_github(client: &reqwest::Client, base: &str, q: &str, max: usize) -> Result<Vec<NewsItem>, String> {
    let url = format!("{base}/search/repositories?q={}&per_page={max}", urlencode(q));
    let resp = client
        .get(&url)
        .header("User-Agent", "matrixstudy")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("GitHub 请求失败: {e}"))?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| format!("GitHub 响应读取失败: {e}"))?;
    if !status.is_success() {
        return Err(format!("GitHub 返回 {status}"));
    }
    Ok(parse_github_response(&body))
}

/// Hacker News 按时间搜索：`q` 为关键词，取最近 `max` 条。
pub async fn fetch_hn(client: &reqwest::Client, base: &str, q: &str, max: usize) -> Result<Vec<NewsItem>, String> {
    let url = format!("{base}/search_by_date?query={}&tags=story&hitsPerPage={max}", urlencode(q));
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Hacker News 请求失败: {e}"))?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| format!("Hacker News 响应读取失败: {e}"))?;
    if !status.is_success() {
        return Err(format!("Hacker News 返回 {status}"));
    }
    Ok(parse_hn_response(&body))
}

/// 最小 query 编码：空格与保留字符转 %XX（查询词都是 ASCII 安全为主）。
fn urlencode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests3 {
    use super::*;

    #[tokio::test]
    async fn fetch_github_hits_a_mock_server() {
        let mut server = mockito::Server::new_async().await;
        let body = r#"{"items":[{"full_name":"o/r","description":"d","stargazers_count":5,"language":"Rust","pushed_at":"2026-12-30T00:00:00Z","html_url":"https://github.com/o/r"}]}"#;
        server
            .mock("GET", "/search/repositories")
            .match_query(mockito::Matcher::Any)
            .with_body(body)
            .create_async()
            .await;
        let client = reqwest::Client::new();
        let items = fetch_github(&client, &server.url(), "AI-RAN", 10).await.expect("ok");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].extra, "o/r · ★5 · Rust");
    }

    #[tokio::test]
    async fn fetch_hn_hits_a_mock_server() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("GET", "/search_by_date")
            .match_query(mockito::Matcher::Any)
            .with_body(r#"{"hits":[{"objectID":"1","title":"t","created_at_i":1798675200,"points":2,"num_comments":1}]}"#)
            .create_async()
            .await;
        let client = reqwest::Client::new();
        let items = fetch_hn(&client, &server.url(), "LLM", 5).await.expect("ok");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].date, "2026-12-31");
    }

    #[test]
    fn urlencode_escapes_spaces_and_quotes() {
        assert_eq!(urlencode("a b\"c"), "a%20b%22c");
    }
}
