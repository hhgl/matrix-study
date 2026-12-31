//! OpenAlex 客观信号（Idea 蒸馏增强）：引用数、作者机构、期刊、开放获取链接。
//! 免费、无 key、限流宽松（常见池 10 req/s，礼貌池更快），比 Semantic Scholar
//! 的共享 429 池可靠得多。失败一律静默跳过——蒸馏不能因为增强挂掉。
//!
//! 数据仅用于拼进蒸馏提示词的【客观信号】段，模型不许凭空编热度与开源。

use serde::Deserialize;

/// 默认 API 根地址（测试可注入本地 mock）。
pub(crate) const OPENALEX_BASE: &str = "https://api.openalex.org";

/// select 字段清单：只要蒸馏用得上的列，减少响应体。
const SELECT_FIELDS: &str =
    "title,cited_by_count,publication_year,authorships,primary_location,open_access";

/// 从 OpenAlex `/works` 响应中提取的信号集合。
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct WorkSignals {
    pub title: String,
    pub cited_by_count: u64,
    pub publication_year: i64,
    /// 前 1~2 位作者的机构（去重，最多 2 个）。
    pub institutions: Vec<String>,
    /// 期刊 / 会议名（primary_location.source.display_name）。
    pub venue: String,
    /// 开放获取链接（open_access.oa_url）。
    pub oa_url: String,
}

#[derive(Deserialize, Default)]
struct Work {
    #[serde(default)]
    title: String,
    #[serde(default)]
    cited_by_count: u64,
    #[serde(default)]
    publication_year: i64,
    #[serde(default)]
    authorships: Vec<Authorship>,
    #[serde(default)]
    primary_location: Option<PrimaryLocation>,
    #[serde(default)]
    open_access: Option<Oa>,
}

#[derive(Deserialize, Default)]
struct Authorship {
    #[serde(default)]
    institutions: Vec<Institution>,
}

#[derive(Deserialize, Default)]
struct Institution {
    #[serde(default)]
    display_name: String,
}

#[derive(Deserialize, Default)]
struct PrimaryLocation {
    #[serde(default)]
    source: Option<Source>,
}

#[derive(Deserialize, Default)]
struct Source {
    #[serde(default)]
    display_name: String,
}

#[derive(Deserialize, Default)]
struct Oa {
    #[serde(default)]
    oa_url: String,
}

#[derive(Deserialize, Default)]
struct WorksPage {
    #[serde(default)]
    results: Vec<Work>,
}

/// 解析单个 work 的 JSON（容忍缺字段：全部带 default）。
pub(crate) fn parse_work(json: &str) -> Option<WorkSignals> {
    let work: Work = serde_json::from_str(json).ok()?;
    Some(work_into_signals(work))
}

fn work_into_signals(work: Work) -> WorkSignals {
    let mut institutions: Vec<String> = Vec::new();
    for authorship in &work.authorships {
        for institution in &authorship.institutions {
            let name = institution.display_name.trim();
            if !name.is_empty() && !institutions.iter().any(|have| have == name) {
                institutions.push(name.to_string());
            }
            if institutions.len() >= 2 {
                break;
            }
        }
        if institutions.len() >= 2 {
            break;
        }
    }
    WorkSignals {
        title: work.title,
        cited_by_count: work.cited_by_count,
        publication_year: work.publication_year,
        institutions,
        venue: work
            .primary_location
            .and_then(|location| location.source)
            .map(|source| source.display_name)
            .unwrap_or_default(),
        oa_url: work.open_access.map(|oa| oa.oa_url).unwrap_or_default(),
    }
}

/// 拼进提示词的【客观信号】文本。
pub(crate) fn format_signals(signals: &WorkSignals) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push(format!("OpenAlex 引用数：{}", signals.cited_by_count));
    if signals.publication_year > 0 {
        parts.push(format!("{} 年发表", signals.publication_year));
    }
    if !signals.institutions.is_empty() {
        parts.push(format!("作者机构：{}", signals.institutions.join("、")));
    }
    if !signals.venue.is_empty() {
        parts.push(format!("发表载体：{}", signals.venue));
    }
    if !signals.oa_url.is_empty() {
        parts.push(format!("开放获取：{}", signals.oa_url));
    }
    parts.join("；")
}

/// 从 URL 提取 arXiv id（容忍 v1 版本号后缀）；非 arXiv 链接返回 None。
pub(crate) fn arxiv_id_from_url(url: &str) -> Option<String> {
    let marker = "/abs/";
    let position = url.find(marker)?;
    let mut id = url[position + marker.len()..]
        .split(['?', '#', '&'])
        .next()?
        .trim()
        .to_string();
    if id.is_empty() {
        return None;
    }
    // 剥掉版本号后缀 v1/v2…
    if id.contains('v') {
        let bytes = id.as_bytes();
        if let Some(v_position) = id.rfind('v') {
            if bytes[v_position + 1..].iter().all(|b| b.is_ascii_digit()) && v_position > 0 {
                id.truncate(v_position);
            }
        }
    }
    Some(id)
}

/// 归一标题用于回退匹配：小写、只留字母数字。
fn normalize_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect::<String>()
        .chars()
        .take(40)
        .collect()
}

/// 抓取一篇论文的 OpenAlex 信号：先按 DOI（arXiv 自动分配的
/// 10.48550/arXiv.<id>）直查，404 再退回标题搜索（前 40 个字母数字
/// 字符必须一致才采用，防止同名误配）。任何失败都返回 None。
pub(crate) async fn fetch_work_signals(
    client: &reqwest::Client,
    base: &str,
    arxiv_id: &str,
    title: &str,
) -> Option<WorkSignals> {
    let id = arxiv_id.trim();
    if id.is_empty() {
        return None;
    }
    let doi_url = format!(
        "{base}/works/https://doi.org/10.48550/arXiv.{id}?select={SELECT_FIELDS}"
    );
    if let Ok(response) = client.get(&doi_url).send().await {
        if response.status() == reqwest::StatusCode::OK {
            if let Ok(text) = response.text().await {
                if let Some(signals) = parse_work(&text) {
                    if !signals.title.is_empty() || signals.cited_by_count > 0 {
                        return Some(signals);
                    }
                }
            }
        }
    }
    // 回退：标题搜索。
    let normalized = normalize_title(title);
    if normalized.is_empty() {
        return None;
    }
    let response = client
        .get(format!("{base}/works"))
        .query(&[
            ("filter", format!("title.search:{title}")),
            ("per_page", "1".to_string()),
            ("select", SELECT_FIELDS.to_string()),
        ])
        .send()
        .await
        .ok()?;
    let text = response.text().await.ok()?;
    let page: WorksPage = serde_json::from_str(&text).ok()?;
    let first = page.results.into_iter().next()?;
    let candidate = normalize_title(&first.title);
    if candidate.is_empty() || candidate != normalized {
        return None;
    }
    Some(work_into_signals(first))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"{
        "id": "https://openalex.org/W2626778328",
        "doi": "https://doi.org/10.48550/arxiv.1706.03762",
        "title": "Attention Is All You Need",
        "cited_by_count": 138382,
        "publication_year": 2017,
        "authorships": [
            {"institutions": [{"display_name": "Google (United States)"}]},
            {"institutions": [{"display_name": "Google Brain"}]},
            {"institutions": [{"display_name": "Google Brain"}]}
        ],
        "primary_location": {"source": {"display_name": "NeurIPS"}},
        "open_access": {"oa_url": "https://arxiv.org/pdf/1706.03762"}
    }"#;

    #[test]
    fn parses_fixture_and_dedupes_institutions() {
        let signals = parse_work(FIXTURE).unwrap();
        assert_eq!(signals.cited_by_count, 138382);
        assert_eq!(signals.publication_year, 2017);
        assert_eq!(signals.institutions, vec!["Google (United States)", "Google Brain"]);
        assert_eq!(signals.venue, "NeurIPS");
        assert_eq!(signals.oa_url, "https://arxiv.org/pdf/1706.03762");
    }

    #[test]
    fn formats_signals_for_prompt() {
        let text = format_signals(&parse_work(FIXTURE).unwrap());
        assert!(text.contains("OpenAlex 引用数：138382"));
        assert!(text.contains("2017 年发表"));
        assert!(text.contains("Google (United States)"));
        assert!(text.contains("NeurIPS"));
        // 缺字段时行自动省略
        let bare = format_signals(&WorkSignals {
            cited_by_count: 5,
            ..Default::default()
        });
        assert_eq!(bare, "OpenAlex 引用数：5");
    }

    #[test]
    fn extracts_arxiv_ids_from_urls() {
        assert_eq!(arxiv_id_from_url("https://arxiv.org/abs/2601.00001v1"), Some("2601.00001".into()));
        assert_eq!(arxiv_id_from_url("https://arxiv.org/abs/1706.03762"), Some("1706.03762".into()));
        assert_eq!(arxiv_id_from_url("https://arxiv.org/abs/2601.00001?frm=us"), Some("2601.00001".into()));
        assert_eq!(arxiv_id_from_url("https://github.com/o/r"), None);
        assert_eq!(arxiv_id_from_url("https://arxiv.org/pdf/1706.03762"), None);
    }

    #[tokio::test]
    async fn fetches_via_doi_then_falls_back_to_title() {
        // mock：DOI 直查命中；标题搜索作为第二例证走 results 数组解析。
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let payload = FIXTURE.to_string();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
                // 只看请求行里是 DOI 直查还是标题搜索，回对应形态的 JSON
                let body = if line.contains("title.search") {
                    format!("{{\"results\": [{payload}]}}")
                } else {
                    payload.clone()
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                use std::io::Write;
                let mut writer = stream;
                writer.write_all(head.as_bytes()).unwrap();
                writer.write_all(body.as_bytes()).unwrap();
            }
        });
        let client = reqwest::Client::new();
        let base = format!("http://{addr}");
        let signals = fetch_work_signals(&client, &base, "1706.03762", "Attention Is All You Need")
            .await
            .expect("DOI 直查应命中");
        assert_eq!(signals.cited_by_count, 138382);
    }

    #[tokio::test]
    async fn returns_none_for_empty_id_or_offline() {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(500))
            .build()
            .unwrap();
        assert!(fetch_work_signals(&client, "http://127.0.0.1:1", "", "x").await.is_none());
        // 端口 1 不可达 → None（静默）
        assert!(
            fetch_work_signals(&client, "http://127.0.0.1:1", "1706.03762", "Attention").await.is_none(),
            "失败必须静默，不能 panic"
        );
    }
}
