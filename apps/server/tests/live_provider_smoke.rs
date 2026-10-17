//! Live smoke (network): provider discovery + dynamic client registration
//! against the real Notion MCP server. Uses the test database; no secrets, no
//! consent involved — generates a real authorization URL and prints it.

mod common;

use common::{app_state, connection_input, provision_user, test_database_url, unique};

#[tokio::test]
async fn live_notion_discovery_and_dcr() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: STEIN_GATE_TEST_DATABASE_URL not set");
        return;
    };
    let state = app_state(&db_url).await;
    let tag = unique();
    let owner = provision_user(&state.pool, &format!("live-{tag}@test.local")).await;

    let created = state
        .connections
        .create(
            owner,
            connection_input("Notion Live", "https://mcp.notion.com/mcp", "oauth", None),
        )
        .await
        .expect("create oauth connection");
    let id = uuid::Uuid::parse_str(created["id"].as_str().unwrap()).unwrap();

    let started = state
        .connections
        .start_authorization(owner, id)
        .await
        .expect("live discovery + dynamic registration + authorization url");

    let url = started["authorization_url"]
        .as_str()
        .expect("authorization_url");
    println!("LIVE authorization URL: {url}");
    assert!(url.contains("https://mcp.notion.com/authorize"), "{url}");
    assert!(url.contains("code_challenge_method=S256"));
    assert!(
        started["provider"]
            .as_str()
            .expect("provider")
            .contains("mcp.notion.com")
    );
}
