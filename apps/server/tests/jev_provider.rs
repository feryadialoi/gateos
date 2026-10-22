//! Builtin jev tools against a stubbed System One provider. The stub asserts
//! the wire shapes from the API reference (choice criteria as an object,
//! named questions, verbatim state) and the tool-level normalization rules
//! (thresholds, score mapping, stable ranking) through the provider's real
//! HTTP path.

use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use serde_json::{Value, json};

use gateos_server::modules::jev::{BuiltinOutcome, JevProvider};

struct Stub {
    /// Request bodies received so far; index 0 is the first HTTP attempt.
    received: Mutex<Vec<Value>>,
    /// Reply policy: (status, body) for attempt N (1-based).
    reply: Box<dyn Fn(usize) -> (StatusCode, String) + Send + Sync>,
}

impl Stub {
    fn systemone_response(&self, count: usize) -> (StatusCode, String) {
        (self.reply)(count)
    }

    /// Snapshot of the requests answered so far.
    fn requests(&self) -> Vec<Value> {
        self.received.lock().unwrap().clone()
    }
}

/// Fixed canned reply for the whole call.
fn fixed(
    status: StatusCode,
    body: Value,
) -> Box<dyn Fn(usize) -> (StatusCode, String) + Send + Sync> {
    let body = body.to_string();
    Box::new(move |_| (status, body.clone()))
}

/// Spawns a stub provider on an ephemeral port; returns (base_url, stub).
async fn stub(
    reply: Box<dyn Fn(usize) -> (StatusCode, String) + Send + Sync>,
) -> (String, Arc<Stub>) {
    let shared = Arc::new(Stub {
        received: Mutex::new(Vec::new()),
        reply,
    });
    let state = shared.clone();
    let app = axum::Router::new()
        .route(
            "/v1/systemone",
            post(|State(state): State<Arc<Stub>>, body: String| async move {
                let request: Value = serde_json::from_str(&body).expect("stub parses request");
                state.received.lock().unwrap().push(request);
                let count = state.received.lock().unwrap().len();
                state.systemone_response(count)
            }),
        )
        .route("/v1/models", get(|| async { StatusCode::OK }))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve stub");
    });
    (format!("http://{addr}"), shared)
}

#[tokio::test]
async fn classify_sends_name_keyed_choice_criteria_and_normalizes() {
    let answer = choice_answer(
        "COMPLEX",
        json!({"SIMPLE": 0.05, "MODERATE": 0.04, "COMPLEX": 0.91}),
        0.91,
    );
    let (url, server) = stub(fixed(StatusCode::OK, answer)).await;

    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "key",
            "jev_classify",
            Some(&tool_args([
                ("text", json!("Refactor the authentication service")),
                ("categories", json!(["SIMPLE", "MODERATE", "COMPLEX"])),
                ("context", json!("Backend software engineering")),
            ])),
        )
        .await;

    let request = &server.requests()[0];
    let question = &request["questions"]["text"];
    assert_eq!(question["type"], "choice");
    // The API documents choice criteria as an object keyed by name; the
    // reference client's array form is rejected with 422 by the real API.
    assert_eq!(
        question["criteria"],
        json!({"SIMPLE": null, "MODERATE": null, "COMPLEX": null})
    );
    assert_eq!(
        question["instructions"]["item"]["text"],
        "Refactor the authentication service"
    );
    assert_eq!(
        request["state"],
        json!({"context": "Backend software engineering", "items": [{"id": "text", "text": "Refactor the authentication service"}]})
    );

    let BuiltinOutcome::Ok(output) = outcome else {
        panic!("classify should succeed, got {outcome:?}");
    };
    assert_eq!(output["category"], "COMPLEX");
    assert_eq!(output["probability"], 0.91);
    assert_eq!(output["margin"], 0.86); // 0.91 - 0.05
    assert_eq!(output["decision"], "auto"); // 0.91 >= 0.85 and margin >= 0.5
    assert_eq!(output["model"], "jev-1.14.0");
}

#[tokio::test]
async fn classify_flags_low_margin_for_review() {
    let answer = choice_answer("A", json!({"A": 0.60, "B": 0.40}), 0.6);
    let (url, _received) = stub(fixed(StatusCode::OK, answer)).await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "k",
            "jev_classify",
            Some(&tool_args([
                ("text", json!("x")),
                ("categories", json!(["A", "B"])),
            ])),
        )
        .await;
    let BuiltinOutcome::Ok(output) = outcome else {
        panic!("classify should succeed");
    };
    assert_eq!(output["decision"], "review");
}

#[tokio::test]
async fn classify_requires_two_categories() {
    let (url, server) = stub(counted_reply()).await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "k",
            "jev_classify",
            Some(&tool_args([
                ("text", json!("x")),
                ("categories", json!(["only"])),
            ])),
        )
        .await;
    let BuiltinOutcome::Failed(message) = outcome else {
        panic!("one category must fail");
    };
    assert!(message.contains("at least 2"), "message: {message}");
    assert!(server.requests().is_empty(), "no provider call");
}

#[tokio::test]
async fn classify_reports_refusal_in_band() {
    // Missing choice + probabilities: a "refused" answer is an in-band tool
    // error, not a protocol crash.
    let (url, _received) = stub(fixed(StatusCode::OK, noul_answer("text", None))).await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "k",
            "jev_classify",
            Some(&tool_args([
                ("text", json!("x")),
                ("categories", json!(["A", "B"])),
            ])),
        )
        .await;
    let BuiltinOutcome::Failed(message) = outcome else {
        panic!("refusal must surface in band");
    };
    assert!(message.contains("refused") || !message.is_empty());
}

// ---------------------------------------------------------------------------
// jev_check
// ---------------------------------------------------------------------------

#[tokio::test]
async fn check_applies_the_yes_threshold_to_the_boolean() {
    for (probability, expected) in [(0.9, true), (0.5, false), (0.1, false)] {
        let (url, server) = stub(fixed(
            StatusCode::OK,
            noul_answer("condition", Some(probability)),
        ))
        .await;
        let provider = JevProvider::new(&url, "jev-latest");
        let outcome = provider
            .call(
                "k",
                "jev_check",
                Some(&tool_args([
                    ("text", json!("rm -rf /var/lib/postgresql")),
                    ("condition", json!("Is this destructive?")),
                ])),
            )
            .await;
        let BuiltinOutcome::Ok(output) = outcome else {
            panic!("check should succeed at p={probability}");
        };
        assert_eq!(output["result"], expected);
        assert_eq!(output["probability"], probability);
        assert_eq!(output["model"], "jev-1.14.0");

        let request = &server.requests()[0];
        assert_eq!(request["questions"]["condition"]["type"], "noul");
        let instructions = request["questions"]["condition"]["instructions"]
            .as_str()
            .unwrap();
        assert!(
            instructions.contains(
                "Does `text` satisfy the condition? The condition is: Is this destructive?"
            )
        );
        assert_eq!(
            request["state"],
            json!({"text": "rm -rf /var/lib/postgresql"})
        );
    }
}

// ---------------------------------------------------------------------------
// jev_score
// ---------------------------------------------------------------------------

#[tokio::test]
async fn score_maps_level_space_onto_the_numeric_range_exactly_for_small_ranges() {
    // A range of exactly 10 integers (0..=9 = 10 described levels) resolves
    // to the identity mapping.
    let (url, server) = stub(fixed(StatusCode::OK, score_answer(8.0, 0.82))).await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "k",
            "jev_score",
            Some(&tool_args([
                ("text", json!("a database migration")),
                ("criterion", json!("risk")),
                ("min_score", json!(0)),
                ("max_score", json!(9)),
            ])),
        )
        .await;
    let BuiltinOutcome::Ok(output) = outcome else {
        panic!("score should succeed");
    };
    assert_eq!(output["score"], 8.0);
    assert_eq!(output["level"], 8);
    assert_eq!(output["min_score"], 0);
    assert_eq!(output["max_score"], 9);
    assert!(
        output["level_label"]
            .as_str()
            .unwrap_or_default()
            .contains("risk")
    );
    assert_eq!(output["confidence"], 0.82);

    let request = &server.requests()[0];
    assert_eq!(request["questions"]["text"]["type"], "score");
    assert_eq!(
        request["questions"]["text"]["criteria"]
            .as_array()
            .unwrap()
            .len(),
        10
    );
}

#[tokio::test]
async fn score_expands_compressed_buckets_linearly_for_wide_ranges() {
    // Raw level 9 of 10 buckets over [0..100]: step = 100/9, so 9 → 100.
    let (url, _server) = stub(fixed(StatusCode::OK, score_answer(9.0, 0.5))).await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "k",
            "jev_score",
            Some(&tool_args([
                ("text", json!("x")),
                ("criterion", json!("risk")),
                ("max_score", json!(100)),
            ])),
        )
        .await;
    let BuiltinOutcome::Ok(output) = outcome else {
        panic!("score should succeed");
    };
    let score = output["score"].as_f64().expect("numeric score");
    assert!((score - 100.0).abs() < 0.01, "score={score}");
}

// ---------------------------------------------------------------------------
// jev_rank
// ---------------------------------------------------------------------------

#[tokio::test]
async fn rank_orders_candidates_by_relevance_and_never_reorders_ties() {
    let (url, _server) = stub(fixed(
        StatusCode::OK,
        rank_answer([
            ("item-0", 0.94),
            ("item-1", 0.06),
            ("item-2", 0.55),
            ("any_relevant", 0.96),
        ]),
    ))
    .await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "k",
            "jev_rank",
            Some(&tool_args([
                ("items", json!(["PostgreSQL", "Redis", "MongoDB"])),
                ("criterion", json!("financial ledger storage")),
            ])),
        )
        .await;
    let BuiltinOutcome::Ok(output) = outcome else {
        panic!("rank should succeed");
    };
    assert_eq!(output["ranking"], json!(["PostgreSQL", "MongoDB", "Redis"]));
    assert_eq!(output["items"][0]["item"], "PostgreSQL");
    assert_eq!(output["items"][0]["rank"], 1);
    assert_eq!(output["items"][2]["relevant"], false); // 0.06 < 0.5
    assert_eq!(output["any_relevant"], 0.96);

    // Ties keep the original order even though answers come back unordered.
    let (url, _received) = stub(fixed(
        StatusCode::OK,
        rank_answer([
            ("item-0", 0.5),
            ("item-1", 0.5),
            ("item-2", 0.5),
            ("any_relevant", 1.0),
        ]),
    ))
    .await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "k",
            "jev_rank",
            Some(&tool_args([
                ("items", json!(["a", "b", "c"])),
                ("criterion", json!("q")),
            ])),
        )
        .await;
    let BuiltinOutcome::Ok(output) = outcome else {
        panic!("tie rank should succeed");
    };
    assert_eq!(output["ranking"], json!(["a", "b", "c"]));
}

// ---------------------------------------------------------------------------
// jev_ask
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ask_forwards_the_question_verbatim_and_echoes_the_raw_answer() {
    let (url, server) = stub(fixed(StatusCode::OK, noul_answer("question", Some(0.8)))).await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "k",
            "jev_ask",
            Some(&tool_args([
                ("question", json!("Is this state concerning?")),
                ("context", json!({"subject": "Duplicate charge"})),
            ])),
        )
        .await;
    let BuiltinOutcome::Ok(output) = outcome else {
        panic!("ask should succeed");
    };
    assert_eq!(output["probability"], 0.8);
    assert_eq!(output["raw_answer"]["noul"], 0.8);
    assert_eq!(output["raw_answer"]["type"], "noul");
    assert_eq!(output["model"], "jev-1.14.0");

    let request = &server.requests()[0];
    assert_eq!(request["questions"]["question"]["type"], "noul");
    assert_eq!(
        request["questions"]["question"]["instructions"],
        "Is this state concerning?"
    );
    // Context is forwarded verbatim as the state.
    assert_eq!(request["state"], json!({"subject": "Duplicate charge"}));
}

// ---------------------------------------------------------------------------
// transport behavior
// ---------------------------------------------------------------------------

#[tokio::test]
async fn rate_limited_first_attempt_is_retried_and_then_succeeds() {
    // Attempt 1 hits 429 (with Retry-After: 0), attempt 2 answers 200.
    let reply: Box<dyn Fn(usize) -> (StatusCode, String) + Send + Sync> =
        Box::new(|count| match count {
            1 => (
                StatusCode::from_u16(429).unwrap(),
                r#"{"detail":"slow down"}"#.into(),
            ),
            _ => (
                StatusCode::OK,
                noul_answer("condition", Some(0.9)).to_string(),
            ),
        });
    let (url, server) = stub(reply).await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "k",
            "jev_check",
            Some(&tool_args([
                ("text", json!("x")),
                ("condition", json!("safe?")),
            ])),
        )
        .await;
    let BuiltinOutcome::Ok(_) = outcome else {
        panic!("429 Retry-After must be retried");
    };
    assert_eq!(server.requests().len(), 2, "exactly one retry");
}

#[tokio::test]
async fn validation_errors_surface_immediately_without_retry() {
    let (url, server) = stub(fixed(
        StatusCode::from_u16(422).unwrap(),
        json!({"detail": []}),
    ))
    .await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider
        .call(
            "k",
            "jev_check",
            Some(&tool_args([
                ("text", json!("x")),
                ("condition", json!("safe?")),
            ])),
        )
        .await;
    let BuiltinOutcome::Failed(message) = outcome else {
        panic!("422 must fail in band");
    };
    assert!(message.contains("422"), "message: {message}");
    assert_eq!(server.requests().len(), 1, "no retry on validation error");
}

#[tokio::test]
async fn health_echoes_configuration_without_any_provider_call() {
    let (url, server) = stub(fixed(StatusCode::OK, noul_answer("text", None))).await;
    let provider = JevProvider::new(&url, "jev-latest");
    let outcome = provider.call("k", "jev_health", None).await;
    let BuiltinOutcome::Ok(output) = outcome else {
        panic!("health always succeeds");
    };
    assert_eq!(output["status"], "ok");
    assert_eq!(output["provider"], "typesafe");
    assert_eq!(output["configured"], true);
    assert_eq!(output["transport"], "builtin");
    assert_eq!(output["model"], "jev-latest");
    assert!(
        server.requests().is_empty(),
        "health never contacts the provider"
    );
}

// ---------------------------------------------------------------------------
// stub plumbing
// ---------------------------------------------------------------------------

fn counted_reply() -> Box<dyn Fn(usize) -> (StatusCode, String) + Send + Sync> {
    fixed(StatusCode::OK, noul_answer("text", None))
}

fn tool_args<'a>(
    pairs: impl IntoIterator<Item = (&'a str, Value)>,
) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    for (key, value) in pairs {
        map.insert(key.to_owned(), value);
    }
    map
}

fn choice_answer(choice: &str, probabilities: Value, confidence: f64) -> Value {
    json!({
        "model": "jev-1.14.0",
        "answers": {"text": {"type": "choice", "choice": choice, "probabilities": probabilities, "confidence": confidence}}
    })
}

fn score_answer(score: f64, confidence: f64) -> Value {
    let probabilities: serde_json::Map<String, Value> = (0..10)
        .map(|level| (level.to_string(), json!(0.1)))
        .collect();
    json!({
        "model": "jev-1.14.0",
        "answers": {"text": {"type": "score", "score": score, "confidence": confidence, "probabilities": probabilities}}
    })
}

fn rank_answer<'a>(judgments: impl IntoIterator<Item = (&'a str, f64)>) -> Value {
    let answers: serde_json::Map<String, Value> = judgments
        .into_iter()
        .map(|(name, noul)| (name.to_owned(), json!({"type": "noul", "noul": noul})))
        .collect();
    json!({ "model": "jev-1.14.0", "answers": answers })
}

fn noul_answer(question: &str, noul: Option<f64>) -> Value {
    let answer = match noul {
        Some(n) => json!({"type": "noul", "noul": n}),
        None => json!({"type": "noul"}),
    };
    json!({ "model": "jev-1.14.0", "answers": { question: answer } })
}
