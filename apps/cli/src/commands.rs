//! `gateos connections` and `gateos activity`: what the terminal UI shows, as
//! lines for a person or as JSON for another program. They never sign in by
//! themselves, because nobody may be there to do it.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use serde::Serialize;

use crate::api::{AuditEvent, Client, Connection, TestResult};

#[derive(Subcommand)]
pub enum Action {
    /// Connect to the server of a connection now and say whether it works.
    Test { connection: String },
    /// Offer the tools of a connection again.
    Enable { connection: String },
    /// Keep a connection, without its tools.
    Disable { connection: String },
    /// Open the page of a connection in the browser, to sign in or edit it.
    Open { connection: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Ok,
    /// The last test failed.
    Failed,
    /// Somebody has to sign in to the provider, for the first time or again.
    SignIn,
    Off,
    Untested,
}

/// As the web UI judges it.
fn state(connection: &Connection) -> State {
    let signs_in = connection.auth_type == "oauth";
    match connection.last_test_ok {
        _ if !connection.enabled => State::Off,
        _ if signs_in && !connection.has_credential => State::SignIn,
        Some(true) => State::Ok,
        Some(false) if signs_in => State::SignIn,
        Some(false) => State::Failed,
        None => State::Untested,
    }
}

#[derive(Serialize)]
struct Listed<'a> {
    id: &'a str,
    slug: &'a str,
    name: &'a str,
    state: State,
    last_test_at: Option<&'a str>,
}

fn listed(connection: &Connection) -> Listed<'_> {
    Listed {
        id: &connection.id,
        slug: &connection.slug,
        name: &connection.display_name,
        state: state(connection),
        last_test_at: connection.last_test_at.as_deref(),
    }
}

/// The connection with this slug or id.
fn find<'a>(all: &'a [Connection], wanted: &str) -> Result<&'a Connection> {
    let found = all.iter().find(|c| c.slug == wanted || c.id == wanted);
    found.with_context(|| {
        let slugs: Vec<&str> = all.iter().map(|c| c.slug.as_str()).collect();
        format!("no connection {wanted:?}; there are: {}", slugs.join(", "))
    })
}

fn why(result: &TestResult) -> String {
    match &result.error {
        Some(error) => format!("{}: {}", error.code, error.message),
        None => "the test failed".into(),
    }
}

fn print(value: &impl Serialize) -> Result<()> {
    println!("{}", serde_json::to_string(value)?);
    Ok(())
}

pub async fn connections(client: &Client, action: Option<Action>, json: bool) -> Result<()> {
    let all = client.connections().await?;
    let Some(action) = action else {
        if json {
            return print(&all.iter().map(listed).collect::<Vec<_>>());
        }
        if all.is_empty() {
            println!(
                "No connections yet. Add one at {}connections",
                client.base()
            );
        }
        let width = all.iter().map(|c| c.slug.chars().count()).max();
        for connection in &all {
            let state = match state(connection) {
                State::Ok => "ok",
                State::Failed => "failed",
                State::SignIn => "needs a sign-in",
                State::Off => "off",
                State::Untested => "not tested",
            };
            let slug = &connection.slug;
            println!("{slug:<0$}  {state}", width.unwrap_or(0));
        }
        return Ok(());
    };
    match action {
        Action::Test { connection } => {
            let connection = find(&all, &connection)?;
            let result = client.test_connection(&connection.id).await?;
            if json {
                return print(&serde_json::json!({
                    "slug": connection.slug, "ok": result.ok,
                    "latency_ms": result.latency_ms,
                    "error": (!result.ok).then(|| why(&result)),
                }));
            }
            if !result.ok {
                bail!("{}: {}", connection.slug, why(&result));
            }
            let took = result.latency_ms.map(|ms| format!(", {ms} ms"));
            println!("{}: ok{}", connection.slug, took.unwrap_or_default());
        }
        Action::Enable { connection } => {
            switch(client, find(&all, &connection)?, true, json).await?;
        }
        Action::Disable { connection } => {
            switch(client, find(&all, &connection)?, false, json).await?;
        }
        Action::Open { connection } => {
            let connection = find(&all, &connection)?;
            let page = client.base().join("connections/")?.join(&connection.id)?;
            open::that(page.as_str()).context("open a browser")?;
            if json {
                return print(&serde_json::json!({ "slug": connection.slug, "url": page }));
            }
            println!("Opened {page}");
        }
    }
    Ok(())
}

async fn switch(client: &Client, connection: &Connection, on: bool, json: bool) -> Result<()> {
    let now = client.set_enabled(&connection.id, on).await?;
    if json {
        return print(&listed(&now));
    }
    println!("{}: {}", now.slug, if now.enabled { "on" } else { "off" });
    Ok(())
}

#[derive(Debug, PartialEq, Serialize)]
struct Call {
    /// `None` for a connection that is gone.
    connection: Option<String>,
    tool: String,
    ok: bool,
    /// Which client made it.
    via: serde_json::Value,
    at: String,
}

fn calls(events: Vec<AuditEvent>, all: &[Connection]) -> Vec<Call> {
    let slugs: BTreeMap<&str, &str> = all.iter().map(|c| (&*c.id, &*c.slug)).collect();
    let events = events.into_iter();
    let made = events.filter(|event| event.action == "gateway.tool_executed");
    made.map(|event| {
        let slug = event.resource_id.as_deref().and_then(|id| slugs.get(id));
        Call {
            connection: slug.map(|slug| (*slug).to_owned()),
            tool: event.detail["tool"].as_str().unwrap_or("?").to_owned(),
            ok: event.detail["ok"] == true,
            via: event.detail["via"].clone(),
            at: event.created_at,
        }
    })
    .collect()
}

/// The latest calls of tools, newest first.
pub async fn activity(client: &Client, limit: usize, json: bool) -> Result<()> {
    // Other events stand between them, so ask for as many as there can be.
    let (events, all) = tokio::join!(client.activity(100), client.connections());
    let mut calls = calls(events?, &all?);
    calls.truncate(limit);
    if json {
        return print(&calls);
    }
    if calls.is_empty() {
        println!("No calls yet.");
    }
    for call in calls {
        let from = call.connection.as_deref().unwrap_or("(removed)");
        let how = if call.ok { "ok" } else { "failed" };
        println!("{}  {from}: {}  {how}", call.at, call.tool);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn connection(more: serde_json::Value) -> Connection {
        let mut fields = json!({
            "id": "1", "display_name": "Notion", "server_url": "https://x.test",
            "transport_type": "streamable_http", "auth_type": "none", "enabled": true,
            "slug": "notion", "has_credential": false,
        });
        for (key, value) in more.as_object().unwrap() {
            fields[key] = value.clone();
        }
        serde_json::from_value(fields).unwrap()
    }

    #[test]
    fn a_connection_says_what_it_needs() {
        let of = |more| state(&connection(more));
        assert_eq!(of(json!({})), State::Untested);
        assert_eq!(of(json!({ "last_test_ok": true })), State::Ok);
        assert_eq!(of(json!({ "last_test_ok": false })), State::Failed);
        assert_eq!(of(json!({ "auth_type": "oauth" })), State::SignIn);
        let mut signed_in = json!({ "auth_type": "oauth", "has_credential": true });
        assert_eq!(of(signed_in.clone()), State::Untested);
        signed_in["last_test_ok"] = false.into();
        assert_eq!(of(signed_in), State::SignIn);
        let off = json!({ "enabled": false, "last_test_ok": false });
        assert_eq!(of(off), State::Off);
        let all = [connection(json!({}))];
        assert!(find(&all, "notion").is_ok() && find(&all, "1").is_ok());
        let missing = find(&all, "linear").unwrap_err().to_string();
        assert!(missing.contains("there are: notion"), "{missing}");
    }

    #[test]
    fn only_calls_of_tools_are_listed_with_their_connection() {
        let event = |action: &str, resource: &str| {
            serde_json::from_value::<AuditEvent>(json!({
                "action": action, "resource_id": resource, "created_at": "2026-12-29T10:00:00Z",
                "detail": { "tool": "search", "ok": true, "via": "credential" },
            }))
            .unwrap()
        };
        let events = vec![
            event("gateway.tool_executed", "1"),
            event("connection.enabled", "1"),
            event("gateway.tool_executed", "2"),
        ];
        let calls = calls(events, &[connection(json!({}))]);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].connection.as_deref(), Some("notion"));
        assert!(calls[0].ok && calls[0].tool == "search");
        assert_eq!(calls[1].connection, None);
    }
}
