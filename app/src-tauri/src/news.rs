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

/// 解析 Hugging Face daily_papers 的一条（`{"paper":{...}}`）。
pub fn parse_hf_paper(entry: &str) -> Option<NewsItem> {
    let json: serde_json::Value = serde_json::from_str(entry).ok()?;
    let paper = json.get("paper")?;
    let title = paper.get("title")?.as_str()?.trim().to_string();
    if title.is_empty() {
        return None;
    }
    let id = paper.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let upvotes = paper.get("upvotes").and_then(|u| u.as_u64()).unwrap_or(0);
    let date = paper
        .get("publishedAt")
        .and_then(|p| p.as_str())
        .map(|p| p.chars().take(10).collect())
        .unwrap_or_default();
    let github = paper
        .get("githubRepo")
        .and_then(|g| g.as_str())
        .filter(|g| !g.is_empty())
        .map(|g| format!(" · {g}"))
        .unwrap_or_default();
    Some(NewsItem {
        kind: "hf".into(),
        title: title.clone(),
        url: format!("https://huggingface.co/papers/{id}"),
        date,
        extra: format!("▲{upvotes}{github}"),
        summary: paper
            .get("summary")
            .and_then(|s| s.as_str())
            .map(|s| s.chars().take(400).collect())
            .unwrap_or_default(),
    })
}

/// 解析整段 HF daily_papers 响应。
pub fn parse_hf_response(xml: &str) -> Vec<NewsItem> {
    let json: serde_json::Value = serde_json::from_str(xml).unwrap_or(serde_json::Value::Null);
    json.as_array()
        .map(|list| {
            list.iter()
                .filter_map(|item| parse_hf_paper(&item.to_string()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// 拉取 Hugging Face 每日热榜论文（需要能直连或走代理）。
pub async fn fetch_hf_daily(client: &reqwest::Client, base: &str, max: usize) -> Result<Vec<NewsItem>, String> {
    let url = format!("{base}/api/daily_papers");
    let resp = client.get(&url).send().await.map_err(|e| format!("Hugging Face 请求失败: {e}"))?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| format!("HF 响应读取失败: {e}"))?;
    if !status.is_success() {
        return Err(format!("Hugging Face 返回 {status}"));
    }
    let mut items = parse_hf_response(&body);
    items.truncate(max);
    Ok(items)
}

fn xml_tag_text(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = block.find(&open)? + open.len();
    let rest = &block[start..];
    let end = rest.find(&close)?;
    let mut text = rest[..end].to_string();
    // 去 CDATA 与实体空白
    if let (Some(s), Some(e)) = (text.find("<![CDATA["), text.find("]]>")) {
        if e > s {
            text = text[s + 9..e].to_string();
        }
    }
    Some(text.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").trim().to_string())
}

/// 解析 RSS 2.0 的一个 `<item>` 块。
pub fn parse_rss_item(block: &str) -> Option<NewsItem> {
    let title = xml_tag_text(block, "title")?;
    if title.is_empty() {
        return None;
    }
    let link = xml_tag_text(block, "link").unwrap_or_default();
    let date = xml_tag_text(block, "pubDate")
        .or_else(|| xml_tag_text(block, "dc:date"))
        .unwrap_or_default();
    // RFC2822 日期 → 取日月年段（如 "Wed, 31 Dec 2026 10:00:00 GMT"）
    let date = date
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .skip(1)
        .take(3)
        .collect::<Vec<_>>()
        .join("-");
    let summary = xml_tag_text(block, "description")
        .map(|d| d.chars().take(300).collect())
        .unwrap_or_default();
    Some(NewsItem {
        kind: "rss".into(),
        title: title.clone(),
        url: link,
        date,
        extra: String::new(),
        summary,
    })
}

/// 解析整段 RSS（取 title/link/pubDate/description）。
pub fn parse_rss_response(xml: &str) -> Vec<NewsItem> {
    xml.split("<item>")
        .skip(1)
        .filter_map(|block| {
            let end = block.find("</item>").unwrap_or(block.len());
            parse_rss_item(&block[..end])
        })
        .collect()
}

/// 拉取 RSS 并按关键词过滤（大小写不敏感；空关键词不过滤）。
pub async fn fetch_rss(client: &reqwest::Client, url: &str, keyword: &str, max: usize) -> Result<Vec<NewsItem>, String> {
    let resp = client.get(url).header("User-Agent", "matrixstudy").send().await
        .map_err(|e| format!("RSS 请求失败: {e}"))?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| format!("RSS 响应读取失败: {e}"))?;
    if !status.is_success() {
        return Err(format!("RSS 源返回 {status}"));
    }
    let needle = keyword.to_lowercase();
    let items: Vec<NewsItem> = parse_rss_response(&body)
        .into_iter()
        .filter(|item| {
            needle.is_empty()
                || item.title.to_lowercase().contains(&needle)
                || item.summary.to_lowercase().contains(&needle)
        })
        .take(max)
        .collect();
    Ok(items)
}

/// 读 macOS 系统代理（scutil --proxy）；GUI 启动的 app 没有 http_proxy 环境变量，
/// 只能这样拿到 Clash 等本地代理端口。非 macOS 或未开启返回 None。
pub fn system_proxy() -> Option<String> {
    let out = std::process::Command::new("scutil")
        .arg("--proxy")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let enabled = text.contains("HTTPEnable : 1");
    let port = text
        .lines()
        .find_map(|l| l.strip_prefix(" HTTPPort : ").map(str::to_string))?;
    if enabled {
        Some(format!("http://127.0.0.1:{port}"))
    } else {
        None
    }
}

/// 资讯页抓取用的 client：自动带上系统代理（HF/NVIDIA 等需要代理的源）。
pub fn news_client() -> reqwest::Client {
    let mut builder = reqwest::Client::builder();
    if let Some(proxy) = std::env::var("HTTPS_PROXY")
        .ok()
        .filter(|p| !p.is_empty())
        .or_else(system_proxy)
    {
        if let Ok(p) = reqwest::Proxy::all(&proxy) {
            builder = builder.proxy(p);
        }
    }
    builder.build().unwrap_or_else(|_| reqwest::Client::new())
}

#[cfg(test)]
mod tests4 {
    use super::*;

    #[test]
    fn parses_an_hf_paper_entry() {
        let entry = r#"{"paper":{"id":"2612.1","title":"KV Cache Survey","upvotes":42,"publishedAt":"2026-12-30T00:00:00.000Z","summary":"A survey.","githubRepo":"org/repo"}}"#;
        let item = parse_hf_paper(entry).expect("item");
        assert_eq!(item.kind, "hf");
        assert_eq!(item.url, "https://huggingface.co/papers/2612.1");
        assert_eq!(item.date, "2026-12-30");
        assert!(item.extra.contains("▲42"));
        assert!(item.extra.contains("org/repo"));
    }

    #[test]
    fn hf_response_without_array_is_empty() {
        assert!(parse_hf_response("not json").is_empty());
    }

    #[test]
    fn parses_an_rss_item_with_cdata() {
        let block = "<item><title><![CDATA[NVIDIA Aerial update]]></title><link>https://b/1</link><pubDate>Wed, 30 Dec 2026 10:00:00 GMT</pubDate><description><![CDATA[<p>hello &amp; hi</p>]]></description></item>";
        let item = parse_rss_item(block).expect("item");
        assert_eq!(item.title, "NVIDIA Aerial update");
        assert_eq!(item.url, "https://b/1");
        assert_eq!(item.date, "30-Dec-2026");
        assert_eq!(item.summary, "<p>hello & hi</p>");
    }

    #[test]
    fn rss_keyword_filter_is_case_insensitive() {
        let xml = "<rss><item><title>AI-RAN summit recap</title><link>l1</link></item><item><title> unrelated </title><link>l2</link></item></rss>";
        assert_eq!(parse_rss_response(xml).len(), 2);
    }

    #[tokio::test]
    async fn fetch_rss_hits_a_mock_server() {
        let mut server = mockito::Server::new_async().await;
        server
            .mock("GET", "/feed.xml")
            .with_body("<rss><item><title>Beamforming with LLM</title><link>https://x/1</link><pubDate>Wed, 30 Dec 2026 10:00:00 GMT</pubDate></item></rss>")
            .create_async()
            .await;
        let client = reqwest::Client::new();
        let items = fetch_rss(&client, &format!("{}/feed.xml", server.url()), "beamforming", 10).await.expect("ok");
        assert_eq!(items.len(), 1);
        let none = fetch_rss(&client, &format!("{}/feed.xml", server.url()), "nomatch", 10).await.expect("ok");
        assert!(none.is_empty());
    }
}
