//! Gateway tool search (ADR-0009): in `search` exposure mode, tools/list
//! returns two meta tools instead of the whole catalog, so a large catalog
//! does not fill the agent's context window.
//!
//! - `gateos__search_tools` ranks the caller's catalog lexically and returns
//!   the matches with their full input schemas.
//! - `gateos__call_tool` proxies a call to a catalog tool through the same
//!   tools/call routing as a direct call.

use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::modules::catalog::AggregatedTool;

pub const SEARCH_TOOL: &str = "gateos__search_tools";
pub const CALL_TOOL: &str = "gateos__call_tool";

/// Connection slug reserved so a user connection never shadows the meta tools.
pub const RESERVED_SLUG: &str = "gateos";

pub const DEFAULT_LIMIT: usize = 5;
pub const MAX_LIMIT: usize = 20;

const CATALOG_TTL: Duration = Duration::from_secs(60);
const MAX_CACHED_USERS: usize = 1024;

pub fn is_meta_tool(name: &str) -> bool {
    name == SEARCH_TOOL || name == CALL_TOOL || name == super::codemode::RUN_CODE
}

/// tools/list entries for search mode. `servers` names the caller's enabled
/// connections so the agent knows what is searchable without a catalog fetch.
pub fn meta_tool_entries(servers: &[String]) -> Vec<Value> {
    let catalog_hint = if servers.is_empty() {
        "No connections are enabled yet.".to_string()
    } else {
        format!("Connected servers: {}.", servers.join(", "))
    };
    vec![
        json!({
            "name": SEARCH_TOOL,
            "title": "Search tools",
            "description": format!(
                "Search the tools available through this gateway and get their input schemas. \
                 Use this before calling any tool: only the matches are returned, ranked by \
                 relevance to the query. Use `select:name1,name2` to fetch exact tool names. \
                 Then call a match with {CALL_TOOL}. {catalog_hint}"
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Keywords describing the task, e.g. \"github pull request comment\", or select:name1,name2 for exact names."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_LIMIT,
                        "description": format!("Maximum matches to return (default {DEFAULT_LIMIT}).")
                    }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": CALL_TOOL,
            "title": "Call tool",
            "description": format!(
                "Call a tool found with {SEARCH_TOOL}. Pass its exact name and arguments that \
                 match the inputSchema the search returned."
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Exact tool name from the search results."
                    },
                    "arguments": {
                        "type": "object",
                        "description": "Arguments for the tool, matching its inputSchema."
                    }
                },
                "required": ["name"]
            }
        }),
    ]
}

/// Lowercase alphanumeric terms. `__`, `_`, `-` and spaces all split.
fn terms(input: &str) -> Vec<String> {
    input
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Relevance of one tool to the query terms; 0 means no match.
fn score(tool: &AggregatedTool, query_terms: &[String], query_phrase: &str) -> u32 {
    let name_terms = terms(&tool.gateway_tool_name);
    let name = tool.gateway_tool_name.to_ascii_lowercase();
    let title = tool
        .title
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let description = tool.description.to_ascii_lowercase();
    let connection = format!(
        "{} {}",
        tool.connection_name.to_ascii_lowercase(),
        tool.connection_slug.to_ascii_lowercase()
    );

    let mut total = 0;
    for term in query_terms {
        let mut term_score = 0;
        if name_terms.iter().any(|t| t == term) {
            term_score += 10;
        } else if name.contains(term.as_str()) {
            term_score += 5;
        }
        if title.contains(term.as_str()) {
            term_score += 4;
        }
        if connection.contains(term.as_str()) {
            term_score += 3;
        }
        if description.contains(term.as_str()) {
            term_score += 2;
        }
        total += term_score;
    }
    if total > 0 && query_phrase.len() > 2 && name.contains(query_phrase) {
        total += 8;
    }
    total
}

/// Matches for a query, best first. `select:a,b` returns those exact names
/// in the requested order (unknown names are skipped).
pub fn search<'a>(
    catalog: &'a [AggregatedTool],
    query: &str,
    limit: usize,
) -> (Vec<&'a AggregatedTool>, usize) {
    let query = query.trim();
    if let Some(list) = query.strip_prefix("select:") {
        let picked: Vec<&AggregatedTool> = list
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .filter_map(|n| catalog.iter().find(|t| t.gateway_tool_name == n))
            .collect();
        let total = picked.len();
        return (picked.into_iter().take(limit).collect(), total);
    }

    let query_terms = terms(query);
    let phrase = query_terms.join("_");
    let mut scored: Vec<(u32, &AggregatedTool)> = catalog
        .iter()
        .map(|t| (score(t, &query_terms, &phrase), t))
        .filter(|(s, _)| *s > 0)
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.gateway_tool_name.cmp(&b.1.gateway_tool_name))
    });
    let total = scored.len();
    (
        scored.into_iter().take(limit).map(|(_, t)| t).collect(),
        total,
    )
}

/// The search tool's text result: matches with full input schemas.
pub fn search_result(matches: &[&AggregatedTool], total: usize, servers: &[String]) -> Value {
    let tools: Vec<Value> = matches
        .iter()
        .map(|t| {
            let mut entry = json!({
                "name": t.gateway_tool_name,
                "connection": t.connection_name,
                "description": t.description,
                "inputSchema": t.input_schema,
            });
            if let Some(title) = &t.title {
                entry["title"] = json!(title);
            }
            entry
        })
        .collect();
    let mut body = json!({
        "tools": tools,
        "total_matches": total,
    });
    if matches.is_empty() {
        body["hint"] = json!(format!(
            "No tool matched. Try other keywords. Connected servers: {}.",
            if servers.is_empty() {
                "none".to_string()
            } else {
                servers.join(", ")
            }
        ));
    } else {
        body["hint"] = json!(format!("Call a tool with {CALL_TOOL} {{name, arguments}}."));
    }
    body
}

/// Per-user catalog cache: a search would otherwise rerun live discovery
/// across every connection. Entries live `CATALOG_TTL`.
#[derive(Default)]
pub struct CatalogCache {
    entries: DashMap<Uuid, (Instant, Arc<Vec<AggregatedTool>>)>,
}

impl CatalogCache {
    pub fn get(&self, user_id: Uuid) -> Option<Arc<Vec<AggregatedTool>>> {
        let entry = self.entries.get(&user_id)?;
        (entry.0.elapsed() < CATALOG_TTL).then(|| entry.1.clone())
    }

    pub fn put(&self, user_id: Uuid, tools: Vec<AggregatedTool>) -> Arc<Vec<AggregatedTool>> {
        if self.entries.len() >= MAX_CACHED_USERS {
            self.entries.retain(|_, (at, _)| at.elapsed() < CATALOG_TTL);
            if self.entries.len() >= MAX_CACHED_USERS {
                self.entries.clear();
            }
        }
        let tools = Arc::new(tools);
        self.entries
            .insert(user_id, (Instant::now(), tools.clone()));
        tools
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(slug: &str, name: &str, description: &str) -> AggregatedTool {
        AggregatedTool {
            connection_id: Uuid::nil(),
            connection_slug: slug.into(),
            connection_name: slug.to_uppercase(),
            gateway_tool_name: format!("{slug}__{name}"),
            tool_name: name.into(),
            title: None,
            description: description.into(),
            input_schema: json!({ "type": "object" }),
        }
    }

    fn catalog() -> Vec<AggregatedTool> {
        vec![
            tool(
                "github",
                "add_issue_comment",
                "Add a comment to an issue or pull request",
            ),
            tool("github", "create_pull_request", "Open a new pull request"),
            tool("github", "list_branches", "List branches of a repository"),
            tool("cloudflare", "search", "Search the Cloudflare API spec"),
            tool("jev", "jev_rank", "Rank candidates against a goal"),
        ]
    }

    #[test]
    fn name_terms_outrank_description_mentions() {
        let catalog = catalog();
        let (hits, total) = search(&catalog, "pull request", 5);
        assert_eq!(total, 2);
        assert_eq!(hits[0].gateway_tool_name, "github__create_pull_request");
        assert_eq!(hits[1].gateway_tool_name, "github__add_issue_comment");
    }

    #[test]
    fn connection_name_narrows_results() {
        let catalog = catalog();
        let (hits, _) = search(&catalog, "cloudflare", 5);
        assert_eq!(hits[0].gateway_tool_name, "cloudflare__search");
    }

    #[test]
    fn no_match_returns_empty() {
        let catalog = catalog();
        let (hits, total) = search(&catalog, "kubernetes", 5);
        assert!(hits.is_empty());
        assert_eq!(total, 0);
    }

    #[test]
    fn limit_caps_results_but_total_counts_all() {
        let catalog = catalog();
        let (hits, total) = search(&catalog, "github", 1);
        assert_eq!(hits.len(), 1);
        assert_eq!(total, 3);
    }

    #[test]
    fn select_returns_exact_names_in_order() {
        let catalog = catalog();
        let (hits, total) = search(
            &catalog,
            "select:jev__jev_rank, github__list_branches, nope__x",
            5,
        );
        assert_eq!(total, 2);
        assert_eq!(hits[0].gateway_tool_name, "jev__jev_rank");
        assert_eq!(hits[1].gateway_tool_name, "github__list_branches");
    }

    #[test]
    fn meta_tool_names_are_recognized() {
        assert!(is_meta_tool(SEARCH_TOOL));
        assert!(is_meta_tool(CALL_TOOL));
        assert!(!is_meta_tool("github__list_branches"));
        let entries = meta_tool_entries(&["GitHub".into()]);
        assert_eq!(entries.len(), 2);
        assert!(
            entries[0]["description"]
                .as_str()
                .unwrap()
                .contains("GitHub")
        );
    }
}
