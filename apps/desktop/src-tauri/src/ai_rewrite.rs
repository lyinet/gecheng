//! 热搜与提案只改写本地候选的文案。模型回复必须是单个 JSON 对象。
//! 热搜格式为 `{"headlines":[{"template_id":"...","text":"..."}]}`。
//! 提案格式为 `{"template_id":"...","title":"...","background":"...","option_a":"...","option_b":"..."}`。
//! 顶层重复键拒收，未列出的字段忽略。提案背景缺失或仅含空白时取同模板的本地背景。

use std::sync::Arc;

use serde::Serialize;
use serde_json::{json, value::RawValue};
use sim_protocol::AiFallbackReason;
use tokio::time::Instant;

use crate::ai_gateway::{self, Fields};
use crate::ai_secrets::AiSecretsStore;

const HEADLINES_PROMPT: &str = "你是城市热搜编辑。用户 JSON 的 candidates 是本地候选数据。\
    只返回一个 JSON 对象，headlines 数组含两至三条热搜，每条包含原样的 template_id 和改写的 text。\
    不重复选择模板。每条最多六十字。文案不得出现任何数字，包括半角、全角和中文数字。";
const PROPOSAL_PROMPT: &str = "你是城市提案编辑。用户 JSON 的 candidates 是本地候选数据。\
    选择其中一个议题，保持选项原意和顺序。只返回一个 JSON 对象，包含原样的 template_id 和改写的\
    字符串 title、background、option_a、option_b。标题最多二十四字，背景最多一百六十字，\
    每个选项最多八十字。文案不得出现任何数字，包括半角、全角和中文数字。";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Headline {
    pub template_id: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Proposal {
    pub template_id: String,
    pub title: String,
    pub background: String,
    pub option_a: String,
    pub option_b: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RewriteSource {
    /// 至少采用了一条模型文案，热搜中也可能有本地补位。
    Remote,
    Local,
}

#[derive(Debug)]
pub struct RewriteResult<T> {
    pub value: T,
    pub source: RewriteSource,
    pub fallback_reason: Option<AiFallbackReason>,
}

impl<T> RewriteResult<T> {
    fn remote(value: T) -> Self {
        Self {
            value,
            source: RewriteSource::Remote,
            fallback_reason: None,
        }
    }

    fn local(value: T, reason: AiFallbackReason) -> Self {
        Self {
            value,
            source: RewriteSource::Local,
            fallback_reason: Some(reason),
        }
    }
}

pub async fn rewrite_headlines(
    store: Arc<AiSecretsStore>,
    candidates: &[Headline],
    city_id: Option<&str>,
) -> RewriteResult<Vec<Headline>> {
    let start = Instant::now();
    let local = |reason| RewriteResult::local(candidates.iter().take(3).cloned().collect(), reason);
    if candidates.len() < 2 {
        return local(AiFallbackReason::FormatError);
    }
    let user = json!({ "candidates": candidates }).to_string();
    ai_gateway::rewrite(store, start, HEADLINES_PROMPT, &user, city_id, |fields| {
        parse_headlines(fields, candidates)
    })
    .await
    .unwrap_or_else(local)
}

/// 本地选定的模板不在候选列表中时，直接返回本地来源和空值。
pub async fn rewrite_proposal(
    store: Arc<AiSecretsStore>,
    candidates: &[Proposal],
    selected_template_id: &str,
    city_id: Option<&str>,
) -> RewriteResult<Option<Proposal>> {
    let start = Instant::now();
    let Some(selected) = candidates
        .iter()
        .find(|item| item.template_id == selected_template_id)
    else {
        return RewriteResult::local(None, AiFallbackReason::FormatError);
    };
    let user = json!({ "candidates": candidates }).to_string();
    ai_gateway::rewrite(store, start, PROPOSAL_PROMPT, &user, city_id, |fields| {
        parse_proposal(fields, candidates)
    })
    .await
    .unwrap_or_else(|reason| RewriteResult::local(Some(selected.clone()), reason))
}

fn contains_number(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(ch, '0'..='9' | '０'..='９')
            || "零〇一二三四五六七八九十百千万亿两壹贰叁肆伍陆柒捌玖拾佰仟".contains(ch)
    })
}

fn template_id(fields: &Fields<'_>) -> Option<String> {
    let id = serde_json::from_str::<String>(fields.get("template_id")?.get()).ok()?;
    (!id.trim().is_empty()).then_some(id)
}

fn required_text(fields: &Fields<'_>, key: &str) -> Option<String> {
    let text = serde_json::from_str::<String>(fields.get(key)?.get()).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn parse_headlines(
    fields: Fields<'_>,
    candidates: &[Headline],
) -> Result<RewriteResult<Vec<Headline>>, AiFallbackReason> {
    let invalid = AiFallbackReason::FormatError;
    let items: Vec<&RawValue> =
        serde_json::from_str(fields.get("headlines").ok_or(invalid)?.get()).map_err(|_| invalid)?;
    let mut headlines: Vec<Headline> = Vec::with_capacity(3);
    let mut used_remote = false;
    for item in items {
        let Some(entry) = ai_gateway::object(item.get()) else {
            continue;
        };
        let (Some(id), Some(text)) = (template_id(&entry), required_text(&entry, "text")) else {
            continue;
        };
        let Some(local) = candidates.iter().find(|item| item.template_id == id) else {
            continue;
        };
        if headlines.iter().any(|item| item.template_id == id) {
            continue;
        }
        if contains_number(&text) {
            headlines.push(local.clone());
        } else {
            used_remote = true;
            headlines.push(Headline {
                template_id: id,
                text: text.chars().take(60).collect(),
            });
        }
        if headlines.len() == 3 {
            break;
        }
    }
    for local in candidates {
        if headlines.len() >= 2 {
            break;
        }
        if !headlines
            .iter()
            .any(|item| item.template_id == local.template_id)
        {
            headlines.push(local.clone());
        }
    }
    if headlines.len() < 2 {
        return Err(invalid);
    }
    Ok(if used_remote {
        RewriteResult::remote(headlines)
    } else {
        RewriteResult::local(headlines, invalid)
    })
}

fn parse_proposal(
    fields: Fields<'_>,
    candidates: &[Proposal],
) -> Result<RewriteResult<Option<Proposal>>, AiFallbackReason> {
    let invalid = AiFallbackReason::FormatError;
    let id = template_id(&fields).ok_or(invalid)?;
    let local = candidates
        .iter()
        .find(|item| item.template_id == id)
        .ok_or(invalid)?;
    let title = required_text(&fields, "title").ok_or(invalid)?;
    let option_a = required_text(&fields, "option_a").ok_or(invalid)?;
    let option_b = required_text(&fields, "option_b").ok_or(invalid)?;
    let background = fields
        .get("background")
        .map(|raw| serde_json::from_str::<String>(raw.get()))
        .transpose()
        .map_err(|_| invalid)?;
    let background = background
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    // 先检查模型的完整文案，再截断和补入本地背景。
    if contains_number(&title)
        || contains_number(&option_a)
        || contains_number(&option_b)
        || background.is_some_and(contains_number)
    {
        return Ok(RewriteResult::local(Some(local.clone()), invalid));
    }
    Ok(RewriteResult::remote(Some(Proposal {
        template_id: id,
        title: title.chars().take(24).collect(),
        background: background
            .map(|text| text.chars().take(160).collect())
            .unwrap_or_else(|| local.background.clone()),
        option_a: option_a.chars().take(80).collect(),
        option_b: option_b.chars().take(80).collect(),
    })))
}
