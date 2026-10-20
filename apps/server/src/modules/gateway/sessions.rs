//! In-memory MCP protocol session registry.
//!
//! These are *protocol* sessions (Mcp-Session-Id over /mcp), independent of
//! browser sessions and gateway credentials (PLAN §4). Ephemeral by design:
//! 24h TTL, bounded count, Process Memory. Horizontal scaling would swap this
//! for a PostgreSQL-backed or Redis-backed registry (documented in BLOCKERS).

use std::time::{Duration, Instant};

use dashmap::DashMap;

pub const SESSION_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_SESSIONS: usize = 1024;

#[derive(Debug, Clone)]
pub struct McpSession {
    pub owner_user_id: uuid::Uuid,
    /// Virtual-server scope the session was created under (ADR-0007).
    /// A scoped session can only be continued by an equally-scoped caller;
    /// global callers and differently-scoped callers are rejected at the
    /// same owner/scope check. `None` = legacy global access.
    pub virtual_server: Option<uuid::Uuid>,
    pub protocol_version: String,
    pub created_at: Instant,
    pub expires_at: Instant,
}

impl McpSession {
    fn new(
        owner_user_id: uuid::Uuid,
        virtual_server: Option<uuid::Uuid>,
        protocol_version: String,
    ) -> Self {
        Self {
            owner_user_id,
            virtual_server,
            protocol_version,
            created_at: Instant::now(),
            expires_at: Instant::now() + SESSION_TTL,
        }
    }
}

#[derive(Debug, Default)]
pub struct SessionRegistry {
    sessions: DashMap<String, McpSession>,
}

fn new_session_id() -> String {
    // 128-bit CSPRNG hex id crafted so that knowledge of it alone is not an
    // authentication primitive (bearer tokens are re-checked per request).
    crate::platform::crypto::generate_token("")
        .get(1..33)
        .unwrap_or_default()
        .to_string()
}

impl SessionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a session and returns its id. Sweeps expired entries first and
    /// enforces the session cap by evicting the soonest-to-expire entries.
    pub fn create(
        &self,
        owner_user_id: uuid::Uuid,
        virtual_server: Option<uuid::Uuid>,
        protocol_version: String,
    ) -> String {
        self.sweep();
        while self.sessions.len() >= MAX_SESSIONS {
            let evict = self
                .sessions
                .iter()
                .min_by_key(|entry| entry.value().created_at)
                .map(|entry| entry.key().clone());
            match evict {
                Some(id) => {
                    self.sessions.remove(&id);
                }
                None => break,
            }
        }
        let id = new_session_id();
        self.sessions.insert(
            id.clone(),
            McpSession::new(owner_user_id, virtual_server, protocol_version),
        );
        id
    }

    /// Only returns live sessions.
    pub fn get(&self, session_id: &str) -> Option<McpSession> {
        let session = self.sessions.get(session_id)?;
        if session.expires_at <= Instant::now() {
            drop(session);
            self.sessions.remove(session_id);
            return None;
        }
        Some(session.value().clone())
    }

    pub fn remove(&self, session_id: &str) -> bool {
        self.sessions.remove(session_id).is_some()
    }

    fn sweep(&self) {
        let now = Instant::now();
        self.sessions.retain(|_, v| v.expires_at > now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn create_get_remove_roundtrip() {
        let registry = SessionRegistry::new();
        let owner = Uuid::new_v4();
        let id = registry.create(owner, None, "2025-11-25".into());
        let session = registry.get(&id).expect("session should exist");
        assert_eq!(session.owner_user_id, owner);
        assert_eq!(session.virtual_server, None);
        assert_eq!(session.protocol_version, "2025-11-25");
        assert!(registry.remove(&id));
        assert!(registry.get(&id).is_none());
    }

    #[test]
    fn scoped_sessions_keep_their_scope() {
        let registry = SessionRegistry::new();
        let owner = Uuid::new_v4();
        let scope = Uuid::new_v4();
        let id = registry.create(owner, Some(scope), "2025-11-25".into());
        let session = registry.get(&id).expect("session should exist");
        assert_eq!(session.virtual_server, Some(scope));
        assert!(registry.remove(&id));
        assert!(registry.get(&id).is_none());
    }

    #[test]
    fn unknown_ids_are_rejected() {
        let registry = SessionRegistry::new();
        assert!(
            !registry.remove("missing"),
            "removing unknown id must report false"
        );
        assert!(registry.get("missing").is_none());
    }

    #[test]
    fn ids_are_distinct_and_sized() {
        let registry = SessionRegistry::new();
        let owner = Uuid::new_v4();
        let a = registry.create(owner, None, "x".into());
        let b = registry.create(owner, None, "x".into());
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
    }

    #[test]
    fn sessions_are_capped() {
        let registry = SessionRegistry::new();
        let owner = Uuid::new_v4();
        for _ in 0..(MAX_SESSIONS + 10) {
            registry.create(owner, None, "x".into());
        }
        assert!(registry.sessions.len() <= MAX_SESSIONS);
    }
}
