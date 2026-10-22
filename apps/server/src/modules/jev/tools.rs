//! The six builtin jev tools: classification, binary checks, scores,
//! ranking, raw questions, and a health echo. Tool semantics, thresholds,
//! and question construction port the jev-mcp reference client; only the
//! choice criteria follow the API reference (object form, name → optional
//! description) instead of the reference's array form, which the live API
//! rejects with 422.

use serde_json::{Map, Value, json};

use super::client::{self, EvaluateRequest, Question, QuestionKind};

/// One entry of the builtin tool catalog, shaped for the gateway's
/// tools/list flow (no separate title: the reference tools declare none).
pub struct BuiltinTool {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
}

/// Thresholds and decision rules ported from the jev-mcp reference.
const AUTO_ACCEPT: f64 = 0.85;
const MIN_MARGIN: f64 = 0.50;
const YES_AT: f64 = 0.75;
const RELEVANT_AT: f64 = 0.50;

/// Input bounds; the API allows 255 choice options and 10 score levels.
const MAX_CATEGORIES: usize = 250;
const MAX_RANK_ITEMS: usize = 250;
const MAX_SCORE_LEVELS: usize = 10;
const MAX_TEXT_CHARS: usize = 4000;
const SCORE_RANGE_LIMIT: i64 = 1_000_000;

/// The full catalog, fixed at compile time.
pub fn tool_catalog() -> Vec<BuiltinTool> {
    vec![
        BuiltinTool {
            name: "jev_classify",
            description: "Classify text into exactly one of the given categories using TypeSafe's Jev decision model. Returns the category, its probability distribution, and model confidence. Categories need at least two entries.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "the text to classify" },
                    "categories": { "type": "array", "items": { "type": "string" }, "description": "two or more category names to choose from" },
                    "context": { "type": "string", "description": "optional background the classification is judged against" }
                },
                "required": ["text", "categories"]
            }),
        },
        BuiltinTool {
            name: "jev_check",
            description: "Evaluate a binary (yes/no) condition against text using TypeSafe's Jev decision model. Returns a boolean result with the underlying yes-probability.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "the text to evaluate" },
                    "condition": { "type": "string", "description": "the yes/no question to evaluate against the text" },
                    "context": { "type": "string", "description": "optional background" }
                },
                "required": ["text", "condition"]
            }),
        },
        BuiltinTool {
            name: "jev_score",
            description: "Score text against a criterion on a numeric scale using TypeSafe's Jev Score primitive. Scores are probability-weighted positions over descriptive levels mapped onto [min_score, max_score].",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "the text to score" },
                    "criterion": { "type": "string", "description": "what the score measures" },
                    "min_score": { "type": "integer", "description": "lower bound of the scale, default 0" },
                    "max_score": { "type": "integer", "description": "upper bound of the scale, default 10" },
                    "context": { "type": "string", "description": "optional background" }
                },
                "required": ["text", "criterion"]
            }),
        },
        BuiltinTool {
            name: "jev_rank",
            description: "Rank candidate items by relevance to a criterion using TypeSafe's Jev decision model. Each candidate gets an independent relevance judgment in one batched request; results are sorted by relevance with the model's own any_relevant check.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "items": { "type": "array", "items": { "type": "string" }, "description": "candidate items to rank" },
                    "criterion": { "type": "string", "description": "what candidates are ranked against" },
                    "context": { "type": "string", "description": "optional background" }
                },
                "required": ["items", "criterion"]
            }),
        },
        BuiltinTool {
            name: "jev_ask",
            description: "Send a raw yes/no (noul) question with optional context to TypeSafe's Jev decision model and return the native typed answer with provider metadata.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string", "description": "the yes/no question to ask" },
                    "context": { "description": "optional context: text or a JSON object" }
                },
                "required": ["question"]
            }),
        },
        BuiltinTool {
            name: "jev_health",
            description: "Report server readiness and configuration status. Local only: never contacts the TypeSafe API and never returns credentials.",
            input_schema: json!({ "type": "object" }),
        },
    ]
}

// ---------------------------------------------------------------------------
// jev_classify — one Choice question over state {"context"?, "items"}
// ---------------------------------------------------------------------------

pub async fn classify(
    client: &client::SystemOneClient,
    api_key: &str,
    model: &str,
    args: Map<String, Value>,
) -> Result<Value, String> {
    let text = required_str(&args, "text", "jev_classify")?;
    let categories: Vec<String> = args
        .get("categories")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .ok_or_else(|| "jev_classify: categories must be an array of strings".to_owned())?;
    if categories.len() < 2 {
        return Err("jev_classify: categories needs at least 2 entries".into());
    }
    if categories.len() > MAX_CATEGORIES {
        return Err(format!(
            "jev_classify: too many categories ({}); max {}",
            categories.len(),
            MAX_CATEGORIES
        ));
    }
    let truncated = truncate(&text);
    let context = optional_str(&args, "context");

    // Choice options ride as an object keyed by category name; this build
    // sends name-only options (null descriptions), which the API interprets
    // "by its name alone".
    let mut criteria = Map::new();
    for category in &categories {
        criteria.insert(category.clone(), Value::Null);
    }
    let questions = vec![(
        "text".to_owned(),
        Question {
            kind: QuestionKind::Choice,
            instructions: json!({
                "item": { "id": "text", "text": truncated },
                "instructions": "Classify `item.text` into exactly one of the `criteria` options.",
            }),
            criteria: Some(Value::Object(criteria)),
        },
    )];
    let mut state = Map::new();
    if let Some(context) = context {
        state.insert("context".into(), json!(context));
    }
    state.insert("items".into(), json!([{ "id": "text", "text": truncated }]));

    let response = client
        .evaluate(
            api_key,
            EvaluateRequest {
                state: Value::Object(state),
                model: model.to_owned(),
                questions,
            },
        )
        .await
        .map_err(|e| format!("jev_classify: {e}"))?;
    let answer = client::single_answer(&response, "text")?;

    let choice = answer
        .choice
        .as_deref()
        .ok_or_else(|| "the model did not choose one of the `criteria` options".to_owned())?;
    let probabilities = answer
        .probabilities
        .clone()
        .ok_or_else(|| "the answer carries no probability distribution".to_owned())?;
    let probability = *probabilities.get(choice).unwrap_or(&0.0);
    let runner_up = probabilities
        .iter()
        .filter(|(label, _)| label.as_str() != choice)
        .map(|(_, p)| *p)
        .fold(0.0_f64, f64::max);
    let margin = probability - runner_up;
    let decision = if probability >= AUTO_ACCEPT && margin >= MIN_MARGIN {
        "auto"
    } else {
        "review"
    };
    Ok(json!({
        "category": choice,
        "confidence": answer.confidence,
        "probability": probability,
        "probabilities": probabilities,
        "margin": margin,
        "decision": decision,
        "model": response.model,
    }))
}

// ---------------------------------------------------------------------------
// jev_check — one Noul question over state {"text", "context"?}
// ---------------------------------------------------------------------------

pub async fn check(
    client: &client::SystemOneClient,
    api_key: &str,
    model: &str,
    args: Map<String, Value>,
) -> Result<Value, String> {
    let text = required_str(&args, "text", "jev_check")?;
    let condition = args
        .get("condition")
        .and_then(Value::as_str)
        .unwrap_or_default() // schema-required; a missing field means an empty cond
        .to_owned();
    let truncated = truncate(&text);
    let mut state = Map::new();
    state.insert("text".into(), json!(truncated));
    if let Some(context) = optional_str(&args, "context") {
        state.insert("context".into(), json!(context));
    }

    let questions = vec![(
        "condition".to_owned(),
        Question {
            kind: QuestionKind::Noul,
            instructions: json!(format!(
                "Does `text` satisfy the condition? The condition is: {condition}"
            )),
            criteria: None,
        },
    )];
    let response = client
        .evaluate(
            api_key,
            EvaluateRequest {
                state: Value::Object(state),
                model: model.to_owned(),
                questions,
            },
        )
        .await
        .map_err(|e| format!("jev_check: {e}"))?;
    let answer = client::single_answer(&response, "condition")?;

    let probability = answer
        .noul
        .ok_or_else(|| "the model did not answer the question (refused)".to_owned())?;
    // The boolean applies the yes_at threshold to the raw probability.
    Ok(json!({
        "result": probability >= YES_AT,
        "probability": probability,
        "model": response.model,
    }))
}

// ---------------------------------------------------------------------------
// jev_score — one Score question over a synthesized uniform rubric
// ---------------------------------------------------------------------------

pub async fn score(
    client: &client::SystemOneClient,
    api_key: &str,
    model: &str,
    args: Map<String, Value>,
) -> Result<Value, String> {
    let text = required_str(&args, "text", "jev_score")?;
    let criterion = args
        .get("criterion")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let min_score = args.get("min_score").and_then(Value::as_i64).unwrap_or(0);
    let max_score = args.get("max_score").and_then(Value::as_i64).unwrap_or(10);
    if max_score <= min_score {
        return Err("jev_score: max_score must be greater than min_score".into());
    }
    if max_score - min_score > SCORE_RANGE_LIMIT {
        return Err("jev_score: score range too wide".into());
    }

    let truncated = truncate(&text);
    let levels = score_levels(&criterion, min_score, max_score);
    let questions = vec![(
        "text".to_owned(),
        Question {
            kind: QuestionKind::Score,
            instructions: json!({
                "question": "Rate `item.text` against the ordered `criteria` levels; level 0 is the lowest.",
                "item": { "id": "text", "text": truncated },
            }),
            criteria: Some(json!(levels)),
        },
    )];
    let state = json!({ "items": [{ "id": "text", "text": truncated }] });

    let response = client
        .evaluate(
            api_key,
            EvaluateRequest {
                state,
                model: model.to_owned(),
                questions,
            },
        )
        .await
        .map_err(|e| format!("jev_score: {e}"))?;
    let answer = client::single_answer(&response, "text")?;

    let raw = answer
        .score
        .ok_or_else(|| "the model refused to score the text".to_owned())?;
    answer
        .probabilities
        .as_ref()
        .ok_or_else(|| "the score answer carries no level probabilities".to_owned())?;
    let level = nearest_level(raw, levels.len().saturating_sub(1) as i64) as usize;
    let step = (max_score - min_score) as f64 / (levels.len() - 1) as f64;
    let mapped = if max_score - min_score + 1 == levels.len() as i64 {
        raw + min_score as f64
    } else {
        min_score as f64 + raw * step
    };
    let level_label = levels[level].clone();
    Ok(json!({
        "score": mapped,
        "min_score": min_score,
        "max_score": max_score,
        "level": level,
        "level_label": level_label,
        "confidence": answer.confidence,
        "probabilities": answer.probabilities,
        "model": response.model,
    }))
}

/// The uniform intensity rubric: the API's Score primitive needs described
/// levels; wide numeric ranges compress to MaxScoreLevels buckets and are
/// linearly re-expanded by the caller (precision (max-min)/9, documented).
fn score_levels(criterion: &str, min_score: i64, max_score: i64) -> Vec<String> {
    let count = ((max_score - min_score + 1) as usize).min(MAX_SCORE_LEVELS);
    let of = count - 1;
    (0..=of)
        .map(|i| {
            let score = min_score + (max_score - min_score) * i as i64 / of as i64;
            format!(
                "{criterion} applies at intensity level {i} of {of} to the text (score {score} of [{min_score}..{max_score}])"
            )
        })
        .collect()
}

/// Clamps to [0, max_level] and rounds half-up to the nearest level.
fn nearest_level(value: f64, max_level: i64) -> i64 {
    match value {
        v if v < 0.0 => 0,
        v if v > max_level as f64 => max_level,
        v => (v + 0.5) as i64,
    }
}

// ---------------------------------------------------------------------------
// jev_rank — one Noul per candidate plus an any_relevant check, batched
// ---------------------------------------------------------------------------

pub async fn rank(
    client: &client::SystemOneClient,
    api_key: &str,
    model: &str,
    args: Map<String, Value>,
) -> Result<Value, String> {
    let items: Vec<String> = args
        .get("items")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .ok_or_else(|| "jev_rank: items must be an array of strings".to_owned())?;
    if items.is_empty() {
        return Err("jev_rank: items must not be empty".into());
    }
    if items.len() > MAX_RANK_ITEMS {
        return Err(format!(
            "jev_rank: too many items ({}); max {}",
            items.len(),
            MAX_RANK_ITEMS
        ));
    }
    let criterion = args
        .get("criterion")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();

    // One request: a relevance Noul per candidate plus the model's own
    // any_relevant check. Ties keep input order (stable sort, descending).
    let mut questions = Vec::with_capacity(items.len() + 1);
    let mut candidates = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let truncated = truncate(item);
        questions.push((
            format!("item-{index}"),
            Question {
                kind: QuestionKind::Noul,
                instructions: json!({
                    "question": "Is `candidate.text` relevant to the query?",
                    "query": criterion,
                }),
                criteria: None,
            },
        ));
        candidates.push(json!({ "id": format!("item-{index}"), "text": truncated }));
    }
    questions.push((
        "any_relevant".to_owned(),
        Question {
            kind: QuestionKind::Noul,
            instructions: json!(
                "Does `candidates` contain at least one candidate relevant to `query`?"
            ),
            criteria: None,
        },
    ));
    let state = json!({ "candidates": candidates, "query": criterion });

    let response = client
        .evaluate(
            api_key,
            EvaluateRequest {
                state,
                model: model.to_owned(),
                questions,
            },
        )
        .await
        .map_err(|e| format!("jev_rank: {e}"))?;

    let any_relevant = response
        .answers
        .get("any_relevant")
        .and_then(|answer| answer.noul)
        .ok_or_else(|| "the model did not produce the any_relevant check (refused)".to_owned())?;

    let mut ranked: Vec<(usize, f64)> = Vec::with_capacity(items.len());
    for (index, _item) in items.iter().enumerate() {
        let answer = response
            .answers
            .get(&format!("item-{index}"))
            .ok_or_else(|| format!("the model did not judge item-{index} (refused)"))?;
        if let Some(relevance) = answer.noul {
            ranked.push((index, relevance));
        }
        // A refused judgment drops the item from the ranking.
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

    let ranking: Vec<Value> = ranked
        .iter()
        .map(|(index, _)| json!(items[*index]))
        .collect();
    let judged: Vec<Value> = ranked
        .iter()
        .enumerate()
        .map(|(position, (index, relevance))| {
            json!({
                "rank": position + 1,
                "item": items[*index],
                "relevance": relevance,
                "relevant": *relevance >= RELEVANT_AT,
            })
        })
        .collect();
    Ok(json!({
        "ranking": ranking,
        "items": judged,
        "any_relevant": any_relevant,
        "model": response.model,
    }))
}

// ---------------------------------------------------------------------------
// jev_ask — raw noul question with verbatim context state
// ---------------------------------------------------------------------------

pub async fn ask(
    client: &client::SystemOneClient,
    api_key: &str,
    model: &str,
    args: Map<String, Value>,
) -> Result<Value, String> {
    let question = required_str(&args, "question", "jev_ask")?;
    // Context arrives decoded: text or structured JSON, forwarded verbatim;
    // an absent context sends an empty object.
    let state = match args.get("context") {
        None => json!({}),
        Some(context) => match context {
            Value::String(_) | Value::Object(_) | Value::Array(_) => context.clone(),
            other => {
                return Err(format!(
                    "jev_ask: context must be a string, object, or array; got {other:?}"
                ));
            }
        },
    };

    let questions = vec![(
        "question".to_owned(),
        Question {
            kind: QuestionKind::Noul,
            instructions: json!(question),
            criteria: None,
        },
    )];
    let response = client
        .evaluate(
            api_key,
            EvaluateRequest {
                state,
                model: model.to_owned(),
                questions,
            },
        )
        .await
        .map_err(|e| format!("jev_ask: {e}"))?;
    let answer = client::single_answer(&response, "question")?;

    let probability = answer
        .noul
        .ok_or_else(|| "the model did not answer the question (refused)".to_owned())?;
    let raw: Value = serde_json::to_value(answer).expect("answer serializes");
    Ok(json!({
        "question": question,
        "probability": probability,
        "raw_answer": raw,
        "model": response.model,
    }))
}

// ---------------------------------------------------------------------------
// jev_health — local echo, never contacts the provider
// ---------------------------------------------------------------------------

pub fn health(api_key: &str, model: &str) -> Value {
    json!({
        "status": "ok",
        "provider": "typesafe",
        "configured": !api_key.is_empty(),
        "transport": "builtin",
        "model": model,
        "version": env!("CARGO_PKG_VERSION"),
    })
}

// ---------------------------------------------------------------------------
// shared argument helpers
// ---------------------------------------------------------------------------

fn required_str(args: &Map<String, Value>, field: &str, tool: &str) -> Result<String, String> {
    args.get(field)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("{tool}: {field} must be a string"))
}

fn optional_str(args: &Map<String, Value>, field: &str) -> Option<String> {
    args.get(field)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

/// Documented input bound for state text: characters, not bytes, so a
/// multi-byte suffix is not split.
fn truncate(text: &str) -> String {
    if text.chars().count() <= MAX_TEXT_CHARS {
        text.to_owned()
    } else {
        text.chars().take(MAX_TEXT_CHARS).collect()
    }
}
