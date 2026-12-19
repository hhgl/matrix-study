//! Per-source metadata cards cached for survey answers (D1 in the
//! hybrid-context design). The agent writes back abstracts it reads anyway,
//! so later overview questions get every source's meta without tool calls.

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PaperMeta {
    pub(crate) source_id: String,
    pub(crate) title: String,
    pub(crate) authors: String,
    pub(crate) year: String,
    pub(crate) abstract_text: String,
    pub(crate) updated_at: i64,
}
