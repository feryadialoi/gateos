//! Cross-tenant security tests (QA-001, PLAN §18) — RELEASE-BLOCKING.
//!
//! Alice and Bob are distinct users; every access pattern below must be
//! impossible across the boundary, both at the application-service layer and
//! via gateway-tool resolution.

use gateos_server::platform::db;

use crate::common::{app_state, connection_input, provision_user, test_database_url, unique};
use gateos_server::modules::connections::domain::ConnectionError;

#[tokio::test]
async fn alice_is_isolated_from_bobs_connections() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let state = app_state(&db_url).await;
    let tag = unique();

    let alice = provision_user(&state.pool, &format!("alice-{tag}@test.local")).await;
    let bob = provision_user(&state.pool, &format!("bob-{tag}@test.local")).await;

    // Bob creates a connection.
    let bob_input = connection_input("Bob Notion", "https://mcp.notion.example/mcp", "none", None);
    let bob_connection = state
        .connections
        .create(bob, bob_input)
        .await
        .expect("bob create");
    let bob_id = bob_connection["id"].as_str().expect("id").to_string();

    // 1) Alice's listing does not include Bob's connection.
    let alice_list = state.connections.list(alice).await.expect("list");
    assert!(
        !alice_list
            .iter()
            .any(|c| c["id"].as_str() == Some(bob_id.as_str())),
        "alice must not see bob's connection in her list"
    );

    // 2) Direct reads of Bob's id resolve to not-found for Alice.
    let bob_uuid = uuid::Uuid::parse_str(&bob_id).unwrap();
    let read = state.connections.get(alice, bob_uuid).await;
    assert!(
        matches!(read, Err(ConnectionError::NotFound)),
        "cross-user read must 404"
    );

    // 3) Updates are impossible.
    let update = state
        .connections
        .update(
            alice,
            bob_uuid,
            connection_input("Hacked", "https://mcp.notion.example/mcp", "none", None),
        )
        .await;
    assert!(
        matches!(update, Err(ConnectionError::NotFound)),
        "cross-user update must 404"
    );

    // 4) Deletes are impossible.
    let delete = state
        .connections
        .delete(alice, bob_uuid)
        .await
        .expect("delete call");
    assert!(!delete, "cross-user delete must not delete");

    // 5) Enable/disable are impossible (no owned row found).
    let enable = state.connections.set_enabled(alice, bob_uuid, true).await;
    assert!(
        matches!(&enable, Ok(None)) || enable.is_err(),
        "cross-user enable must be a no-op, got: {enable:?}"
    );

    // 6) Gateway tool resolution must not find Bob's namespace for Alice.
    let resolved = state
        .connections
        .resolve_gateway_tool(alice, "bob-notion__anything")
        .await
        .expect("resolution runs");
    assert!(resolved.is_none(), "alice must not resolve bob's tools");

    // Bob still resolves his own.
    let resolved_bob = state
        .connections
        .resolve_gateway_tool(bob, "bob-notion__anything")
        .await
        .expect("resolution runs");
    assert!(resolved_bob.is_some(), "bob resolves his own tools");
}

#[tokio::test]
async fn alice_cannot_access_bobs_gateway_credentials() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let state = app_state(&db_url).await;
    let tag = unique();

    let alice = provision_user(&state.pool, &format!("alice-{tag}@test.local")).await;
    let bob = provision_user(&state.pool, &format!("bob-{tag}@test.local")).await;

    // Bob creates a gateway credential.
    let (bob_credential, bob_token) = state
        .gateway_credentials
        .create(bob, "bob key", None)
        .await
        .expect("bob credential creation");
    assert!(bob_token.starts_with("go_"));

    // Alice's listing excludes Bob's credential.
    let alice_credentials = state
        .gateway_credentials
        .list_for_owner(alice)
        .await
        .expect("list");
    assert!(
        alice_credentials.iter().all(|c| c.id != bob_credential.id),
        "alice's listing must not include bob's credential"
    );

    // Alice cannot revoke Bob's credential.
    let revoked = state
        .gateway_credentials
        .revoke(alice, bob_credential.id)
        .await
        .expect("revoke call");
    assert!(!revoked, "cross-user revocation must not succeed");

    // Bob's token still verifies as Bob's.
    let verified = state
        .gateway_credentials
        .verify(&bob_token)
        .await
        .expect("verify");
    let verified = verified.expect("live token");
    assert_eq!(verified.owner_user_id, bob);
}

#[tokio::test]
async fn gateway_credentials_verify_and_revoke() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let state = app_state(&db_url).await;
    let tag = unique();
    let owner = provision_user(&state.pool, &format!("vc-{tag}@test.local")).await;

    let (credential, token) = state
        .gateway_credentials
        .create(owner, "verify-test", None)
        .await
        .expect("create");
    let verified = state
        .gateway_credentials
        .verify(&token)
        .await
        .expect("verify")
        .expect("live");
    assert_eq!(verified.id, credential.id);

    // Revoked tokens stop verifying.
    assert!(
        state
            .gateway_credentials
            .revoke(owner, credential.id)
            .await
            .expect("revoke")
    );
    let after = state
        .gateway_credentials
        .verify(&token)
        .await
        .expect("verify");
    assert!(after.is_none(), "revoked credential must not verify");

    // Garbage tokens never verify.
    let garbage = state
        .gateway_credentials
        .verify("go_totally-fictional-token")
        .await
        .expect("verify");
    assert!(garbage.is_none());
}

#[tokio::test]
async fn provider_credentials_are_encrypted_at_rest() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let state = app_state(&db_url).await;
    let tag = unique();
    let owner = provision_user(&state.pool, &format!("enc-{tag}@test.local")).await;

    const SECRET: &str = "super-secret-provider-token-1234567890";
    let created = state
        .connections
        .create(
            owner,
            connection_input(
                "Enc Test",
                "https://api.githubcopilot.example/mcp",
                "bearer",
                Some(SECRET),
            ),
        )
        .await
        .expect("create with secret");

    assert_eq!(created["has_credential"], serde_json::Value::Bool(true));
    assert!(
        !serde_json::to_string(&created).unwrap().contains(SECRET),
        "secret must never appear in serialized connection data"
    );

    // Raw ciphertext in the DB must not contain the plaintext.
    let id = uuid::Uuid::parse_str(created["id"].as_str().unwrap()).unwrap();
    let (ciphertext, _key): (String, String) = db::query_as(
        "SELECT ciphertext, key_id FROM connection_credentials WHERE connection_id = $1",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await
    .expect("credential row");
    assert!(!ciphertext.contains(SECRET), "plaintext must not be stored");
    assert!(ciphertext.starts_with("v1:test-key:"));

    // The service decrypts the stored envelope for upstream use (owner-scoped).
    let entity = gateos_server::modules::connections::infrastructure::entity_for_owner(
        &state.pool,
        owner,
        id,
    )
    .await
    .expect("entity row")
    .expect("connection exists");
    let bearer = state
        .connections
        .load_bearer(&entity)
        .await
        .expect("bearer load");
    assert_eq!(bearer.as_deref(), Some(SECRET), "decrypted secret matches");
}
