//! Application state and event handling. API calls run on tokio tasks and
//! report back through the same channel as key events, so the UI never blocks.

use std::collections::HashMap;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::{ListState, TableState};
use tokio::sync::mpsc::UnboundedSender;

use crate::api::{
    ApiError, ApiResult, AuditEvent, CapabilitySnapshot, Client, Connection, GatewayCredential,
    GatewayCredentialCreated, GatewaySettings, NamespacedTool, TestResult, User,
};

/// How often the Dashboard and Activity tabs re-poll the activity feed.
pub const ACTIVITY_POLL: std::time::Duration = std::time::Duration::from_secs(5);
const ACTIVITY_LIMIT: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Dashboard,
    Connections,
    Explorer,
    Gateway,
    Activity,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Dashboard,
        Tab::Connections,
        Tab::Explorer,
        Tab::Gateway,
        Tab::Activity,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Dashboard => "Dashboard",
            Tab::Connections => "Connections",
            Tab::Explorer => "Explorer",
            Tab::Gateway => "Gateway",
            Tab::Activity => "Activity",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }
}

pub enum Loadable<T> {
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Loadable<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Loadable::Ready(v) => Some(v),
            _ => None,
        }
    }

    fn from_result(result: ApiResult<T>) -> Self {
        match result {
            Ok(v) => Loadable::Ready(v),
            Err(e) => Loadable::Failed(e.to_string()),
        }
    }
}

pub enum Modal {
    NewCredential { name: String },
    ConfirmRevoke { id: String, name: String },
    Token { name: String, token: String },
    Help,
}

pub enum Msg {
    Key(KeyEvent),
    Resize,
    Tick,
    Api(Box<Reply>),
}

pub enum Reply {
    Me(ApiResult<User>),
    Connections(ApiResult<Vec<Connection>>),
    Tools(ApiResult<Vec<NamespacedTool>>),
    Credentials(ApiResult<Vec<GatewayCredential>>),
    Activity(ApiResult<Vec<AuditEvent>>),
    Capabilities(String, ApiResult<CapabilitySnapshot>),
    Toggled(ApiResult<Connection>),
    Tested(String, String, ApiResult<TestResult>),
    Refreshed(String, ApiResult<CapabilitySnapshot>),
    Created(ApiResult<GatewayCredentialCreated>),
    Revoked(String, ApiResult<()>),
    Settings(ApiResult<GatewaySettings>),
    SettingsSaved(ApiResult<GatewaySettings>),
}

pub struct Status {
    pub text: String,
    pub error: bool,
}

pub struct App {
    client: Client,
    tx: UnboundedSender<Msg>,
    pub tab: Tab,
    pub user: Option<User>,
    pub connections: Loadable<Vec<Connection>>,
    pub connection_state: TableState,
    pub capabilities: HashMap<String, Loadable<CapabilitySnapshot>>,
    pub last_test: HashMap<String, TestResult>,
    pub tools: Loadable<Vec<NamespacedTool>>,
    pub tool_state: ListState,
    pub filter: String,
    pub filtering: bool,
    pub detail_scroll: u16,
    pub credentials: Loadable<Vec<GatewayCredential>>,
    pub credential_state: TableState,
    /// `full`, `search` (ADR-0009) or `code` (ADR-0010) once loaded.
    pub tool_exposure: Option<String>,
    pub activity: Loadable<Vec<AuditEvent>>,
    pub activity_state: TableState,
    activity_in_flight: bool,
    pub status: Option<Status>,
    pub pending: usize,
    pub modal: Option<Modal>,
    pub session_lost: bool,
    pub should_quit: bool,
}

impl App {
    pub fn new(client: Client, tx: UnboundedSender<Msg>) -> Self {
        let mut app = Self {
            client,
            tx,
            tab: Tab::Dashboard,
            user: None,
            connections: Loadable::Loading,
            connection_state: TableState::default(),
            capabilities: HashMap::new(),
            last_test: HashMap::new(),
            tools: Loadable::Loading,
            tool_state: ListState::default(),
            filter: String::new(),
            filtering: false,
            detail_scroll: 0,
            credentials: Loadable::Loading,
            credential_state: TableState::default(),
            tool_exposure: None,
            activity: Loadable::Loading,
            activity_state: TableState::default(),
            activity_in_flight: false,
            status: None,
            pending: 0,
            modal: None,
            session_lost: false,
            should_quit: false,
        };
        app.spawn(|c| async move { Reply::Me(c.me().await) });
        app.load_connections();
        app.load_tools();
        app.load_credentials();
        app.load_activity();
        app
    }

    pub fn server(&self) -> &url::Url {
        self.client.base()
    }

    /// Runs one API call on a task; its reply comes back as `Msg::Api`.
    fn spawn<F, Fut>(&mut self, call: F)
    where
        F: FnOnce(Client) -> Fut,
        Fut: std::future::Future<Output = Reply> + Send + 'static,
    {
        self.pending += 1;
        let tx = self.tx.clone();
        let fut = call(self.client.clone());
        tokio::spawn(async move {
            let _ = tx.send(Msg::Api(Box::new(fut.await)));
        });
    }

    fn load_connections(&mut self) {
        self.spawn(|c| async move { Reply::Connections(c.connections().await) });
    }

    fn load_tools(&mut self) {
        self.spawn(|c| async move { Reply::Tools(c.tools().await) });
    }

    fn load_credentials(&mut self) {
        self.spawn(|c| async move { Reply::Credentials(c.credentials().await) });
        self.spawn(|c| async move { Reply::Settings(c.gateway_settings().await) });
    }

    /// Cycles tool exposure: `full`, then `search`, then `code`.
    fn toggle_tool_exposure(&mut self) {
        let next = match self.tool_exposure.as_deref() {
            Some("full") => "search",
            Some("search") => "code",
            Some("code") => "full",
            _ => return,
        };
        self.spawn(move |c| async move { Reply::SettingsSaved(c.set_tool_exposure(next).await) });
    }

    fn load_activity(&mut self) {
        if self.activity_in_flight {
            return;
        }
        self.activity_in_flight = true;
        self.spawn(|c| async move { Reply::Activity(c.activity(ACTIVITY_LIMIT).await) });
    }

    fn info(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            error: false,
        });
    }

    fn fail(&mut self, err: &ApiError) {
        if matches!(err, ApiError::Unauthorized) {
            self.session_lost = true;
        }
        self.status = Some(Status {
            text: err.to_string(),
            error: true,
        });
    }

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Key(key) if key.kind == KeyEventKind::Press => self.on_key(key),
            Msg::Key(_) | Msg::Resize => {}
            Msg::Tick => {
                if matches!(self.tab, Tab::Dashboard | Tab::Activity) {
                    self.load_activity();
                }
            }
            Msg::Api(reply) => {
                self.pending = self.pending.saturating_sub(1);
                self.on_reply(*reply);
            }
        }
    }

    fn on_reply(&mut self, reply: Reply) {
        match reply {
            Reply::Me(result) => match result {
                Ok(user) => self.user = Some(user),
                Err(e) => self.fail(&e),
            },
            Reply::Connections(result) => {
                if let Err(e) = &result {
                    self.fail(e);
                }
                self.connections = Loadable::from_result(result);
                let len = self.connection_count();
                self.connection_state
                    .select(clamped(len, self.connection_state.selected()));
                self.ensure_capabilities();
            }
            Reply::Tools(result) => {
                if let Err(e) = &result {
                    self.fail(e);
                }
                self.tools = Loadable::from_result(result);
                let len = self.filtered_tools().len();
                self.tool_state
                    .select(clamped(len, self.tool_state.selected()));
            }
            Reply::Credentials(result) => {
                if let Err(e) = &result {
                    self.fail(e);
                }
                self.credentials = Loadable::from_result(result);
                let len = self.credential_count();
                self.credential_state
                    .select(clamped(len, self.credential_state.selected()));
            }
            Reply::Settings(result) => match result {
                Ok(settings) => self.tool_exposure = Some(settings.tool_exposure),
                Err(e) => self.fail(&e),
            },
            Reply::SettingsSaved(result) => match result {
                Ok(settings) => {
                    self.info(format!(
                        "Tool exposure: {}. Reconnect MCP clients to reload the tool list.",
                        settings.tool_exposure
                    ));
                    self.tool_exposure = Some(settings.tool_exposure);
                }
                Err(e) => self.fail(&e),
            },
            Reply::Activity(result) => {
                self.activity_in_flight = false;
                match result {
                    Ok(events) => {
                        self.activity = Loadable::Ready(events);
                        let len = self.activity_count();
                        self.activity_state
                            .select(clamped(len, self.activity_state.selected()));
                    }
                    // Keep showing the last good feed if one poll fails.
                    Err(e) => {
                        self.fail(&e);
                        if self.activity.ready().is_none() {
                            self.activity = Loadable::Failed(e.to_string());
                        }
                    }
                }
            }
            Reply::Capabilities(id, result) => {
                self.capabilities.insert(id, Loadable::from_result(result));
            }
            Reply::Toggled(result) => match result {
                Ok(conn) => {
                    let state = if conn.enabled { "enabled" } else { "disabled" };
                    self.info(format!("{} {state}", conn.display_name));
                    self.load_connections();
                    self.load_tools();
                }
                Err(e) => self.fail(&e),
            },
            Reply::Tested(id, name, result) => match result {
                Ok(test) => {
                    if test.ok {
                        let latency = test
                            .latency_ms
                            .map(|ms| format!(" in {ms} ms"))
                            .unwrap_or_default();
                        self.info(format!("{name}: test passed{latency}"));
                    } else {
                        let why = test
                            .error
                            .as_ref()
                            .map(|e| format!("{}: {}", e.code, e.message))
                            .unwrap_or_else(|| "unknown error".into());
                        self.status = Some(Status {
                            text: format!("{name}: test failed ({why})"),
                            error: true,
                        });
                    }
                    self.last_test.insert(id, test);
                    self.load_connections();
                }
                Err(e) => self.fail(&e),
            },
            Reply::Refreshed(id, result) => match result {
                Ok(snapshot) => {
                    self.info(format!("Discovered {} tools", snapshot.tools.len()));
                    self.capabilities.insert(id, Loadable::Ready(snapshot));
                    self.load_tools();
                }
                Err(e) => self.fail(&e),
            },
            Reply::Created(result) => match result {
                Ok(created) => {
                    self.modal = Some(Modal::Token {
                        name: created.credential.name.clone(),
                        token: created.token,
                    });
                    self.load_credentials();
                }
                Err(e) => self.fail(&e),
            },
            Reply::Revoked(name, result) => match result {
                Ok(()) => {
                    self.info(format!("Revoked {name}"));
                    self.load_credentials();
                }
                Err(e) => self.fail(&e),
            },
        }
    }

    // -----------------------------------------------------------------------
    // Keys
    // -----------------------------------------------------------------------

    fn on_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return;
        }
        if self.modal.is_some() {
            self.on_modal_key(key);
            return;
        }
        if self.filtering {
            self.on_filter_key(key);
            return;
        }

        match key.code {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('?') => self.modal = Some(Modal::Help),
            KeyCode::Char(c @ '1'..='5') => {
                self.switch_tab(Tab::ALL[(c as usize) - ('1' as usize)]);
            }
            KeyCode::Tab => self.switch_tab(Tab::ALL[(self.tab.index() + 1) % Tab::ALL.len()]),
            KeyCode::BackTab => {
                self.switch_tab(Tab::ALL[(self.tab.index() + Tab::ALL.len() - 1) % Tab::ALL.len()])
            }
            KeyCode::Char('r') => self.reload_tab(),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Home | KeyCode::Char('g') => self.move_selection(i64::MIN),
            KeyCode::End | KeyCode::Char('G') => self.move_selection(i64::MAX),
            _ => self.on_tab_key(key),
        }
    }

    fn on_tab_key(&mut self, key: KeyEvent) {
        match (self.tab, key.code) {
            (Tab::Connections, KeyCode::Char(' ') | KeyCode::Char('e')) => self.toggle_selected(),
            (Tab::Connections, KeyCode::Char('t')) => self.test_selected(),
            (Tab::Connections, KeyCode::Char('R')) => self.refresh_selected(),
            (Tab::Explorer, KeyCode::Char('/')) => {
                self.filtering = true;
            }
            (Tab::Explorer, KeyCode::Esc) => {
                self.filter.clear();
                self.reset_tool_selection();
            }
            (Tab::Explorer, KeyCode::Char('J') | KeyCode::PageDown) => {
                self.detail_scroll = self.detail_scroll.saturating_add(5);
            }
            (Tab::Explorer, KeyCode::Char('K') | KeyCode::PageUp) => {
                self.detail_scroll = self.detail_scroll.saturating_sub(5);
            }
            (Tab::Gateway, KeyCode::Char('n')) => {
                self.modal = Some(Modal::NewCredential {
                    name: String::new(),
                });
            }
            (Tab::Gateway, KeyCode::Char('m')) => self.toggle_tool_exposure(),
            (Tab::Gateway, KeyCode::Char('x') | KeyCode::Delete) => {
                if let Some(cred) = self.selected_credential().filter(|c| !c.revoked) {
                    self.modal = Some(Modal::ConfirmRevoke {
                        id: cred.id.clone(),
                        name: cred.name.clone(),
                    });
                }
            }
            _ => {}
        }
    }

    fn on_filter_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Enter => self.filtering = false,
            KeyCode::Esc => {
                self.filtering = false;
                self.filter.clear();
            }
            KeyCode::Backspace => {
                self.filter.pop();
            }
            KeyCode::Char(c) => self.filter.push(c),
            KeyCode::Down => {
                self.move_selection(1);
                return;
            }
            KeyCode::Up => {
                self.move_selection(-1);
                return;
            }
            _ => return,
        }
        self.reset_tool_selection();
    }

    fn on_modal_key(&mut self, key: KeyEvent) {
        let Some(modal) = self.modal.take() else {
            return;
        };
        match modal {
            Modal::Help => {}
            Modal::NewCredential { mut name } => match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => {
                    let name = name.trim().to_string();
                    if name.is_empty() {
                        self.modal = Some(Modal::NewCredential { name });
                    } else {
                        self.spawn(
                            |c| async move { Reply::Created(c.create_credential(&name).await) },
                        );
                    }
                }
                KeyCode::Backspace => {
                    name.pop();
                    self.modal = Some(Modal::NewCredential { name });
                }
                KeyCode::Char(ch) => {
                    if name.chars().count() < 100 {
                        name.push(ch);
                    }
                    self.modal = Some(Modal::NewCredential { name });
                }
                _ => self.modal = Some(Modal::NewCredential { name }),
            },
            Modal::ConfirmRevoke { id, name } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.spawn(|c| async move {
                        let result = c.revoke_credential(&id).await;
                        Reply::Revoked(name, result)
                    });
                }
                KeyCode::Char('n') | KeyCode::Esc => {}
                _ => self.modal = Some(Modal::ConfirmRevoke { id, name }),
            },
            Modal::Token { name, token } => match key.code {
                KeyCode::Char('c') => {
                    match copy_to_clipboard(&token) {
                        Ok(how) => self.info(format!("Token for {name} copied ({how})")),
                        Err(e) => {
                            self.status = Some(Status {
                                text: format!("copy failed: {e}"),
                                error: true,
                            })
                        }
                    }
                    self.modal = Some(Modal::Token { name, token });
                }
                KeyCode::Enter | KeyCode::Esc => {}
                _ => self.modal = Some(Modal::Token { name, token }),
            },
        }
    }

    fn switch_tab(&mut self, tab: Tab) {
        self.tab = tab;
        if matches!(tab, Tab::Dashboard | Tab::Activity) {
            self.load_activity();
        }
        if tab == Tab::Connections {
            self.ensure_capabilities();
        }
    }

    fn reload_tab(&mut self) {
        match self.tab {
            Tab::Dashboard => {
                self.load_connections();
                self.load_tools();
                self.load_credentials();
                self.load_activity();
            }
            Tab::Connections => {
                if let Some(id) = self.selected_connection().map(|c| c.id.clone()) {
                    self.capabilities.remove(&id);
                }
                self.load_connections();
            }
            Tab::Explorer => self.load_tools(),
            Tab::Gateway => self.load_credentials(),
            Tab::Activity => self.load_activity(),
        }
        self.info("Reloading");
    }

    fn move_selection(&mut self, delta: i64) {
        let (len, current) = match self.tab {
            Tab::Dashboard => return,
            Tab::Connections => (self.connection_count(), self.connection_state.selected()),
            Tab::Explorer => (self.filtered_tools().len(), self.tool_state.selected()),
            Tab::Gateway => (self.credential_count(), self.credential_state.selected()),
            Tab::Activity => (self.activity_count(), self.activity_state.selected()),
        };
        if len == 0 {
            return;
        }
        let next = match delta {
            i64::MIN => 0,
            i64::MAX => len - 1,
            d => (current.unwrap_or(0) as i64 + d).clamp(0, len as i64 - 1) as usize,
        };
        match self.tab {
            Tab::Dashboard => {}
            Tab::Connections => {
                self.connection_state.select(Some(next));
                self.ensure_capabilities();
            }
            Tab::Explorer => {
                self.tool_state.select(Some(next));
                self.detail_scroll = 0;
            }
            Tab::Gateway => self.credential_state.select(Some(next)),
            Tab::Activity => self.activity_state.select(Some(next)),
        }
    }

    fn reset_tool_selection(&mut self) {
        let len = self.filtered_tools().len();
        self.tool_state
            .select(if len == 0 { None } else { Some(0) });
        self.detail_scroll = 0;
    }

    // -----------------------------------------------------------------------
    // Connection actions
    // -----------------------------------------------------------------------

    fn ensure_capabilities(&mut self) {
        if self.tab != Tab::Connections {
            return;
        }
        let Some(id) = self.selected_connection().map(|c| c.id.clone()) else {
            return;
        };
        if self.capabilities.contains_key(&id) {
            return;
        }
        self.capabilities.insert(id.clone(), Loadable::Loading);
        self.spawn(|c| async move {
            let result = c.capabilities(&id).await;
            Reply::Capabilities(id, result)
        });
    }

    fn toggle_selected(&mut self) {
        let Some(conn) = self.selected_connection().cloned() else {
            return;
        };
        let enable = !conn.enabled;
        self.info(format!(
            "{} {}...",
            if enable { "Enabling" } else { "Disabling" },
            conn.display_name
        ));
        self.spawn(|c| async move { Reply::Toggled(c.set_enabled(&conn.id, enable).await) });
    }

    fn test_selected(&mut self) {
        let Some(conn) = self.selected_connection().cloned() else {
            return;
        };
        self.info(format!("Testing {}...", conn.display_name));
        self.spawn(|c| async move {
            let result = c.test_connection(&conn.id).await;
            Reply::Tested(conn.id, conn.display_name, result)
        });
    }

    fn refresh_selected(&mut self) {
        let Some(conn) = self.selected_connection().cloned() else {
            return;
        };
        self.info(format!("Discovering tools on {}...", conn.display_name));
        self.capabilities.insert(conn.id.clone(), Loadable::Loading);
        self.spawn(|c| async move {
            let result = c.refresh_connection(&conn.id).await;
            Reply::Refreshed(conn.id, result)
        });
    }

    // -----------------------------------------------------------------------
    // Selectors used by the UI
    // -----------------------------------------------------------------------

    fn connection_count(&self) -> usize {
        self.connections.ready().map_or(0, Vec::len)
    }

    fn credential_count(&self) -> usize {
        self.credentials.ready().map_or(0, Vec::len)
    }

    fn activity_count(&self) -> usize {
        self.activity.ready().map_or(0, Vec::len)
    }

    pub fn selected_connection(&self) -> Option<&Connection> {
        let list = self.connections.ready()?;
        list.get(self.connection_state.selected()?)
    }

    pub fn selected_credential(&self) -> Option<&GatewayCredential> {
        let list = self.credentials.ready()?;
        list.get(self.credential_state.selected()?)
    }

    pub fn filtered_tools(&self) -> Vec<&NamespacedTool> {
        let Some(tools) = self.tools.ready() else {
            return Vec::new();
        };
        let needle = self.filter.to_lowercase();
        tools
            .iter()
            .filter(|t| {
                needle.is_empty()
                    || t.gateway_tool_name.to_lowercase().contains(&needle)
                    || t.description.to_lowercase().contains(&needle)
            })
            .collect()
    }

    pub fn selected_tool(&self) -> Option<&NamespacedTool> {
        self.filtered_tools()
            .get(self.tool_state.selected()?)
            .copied()
    }
}

/// Keeps a selection inside a list that just changed length.
fn clamped(len: usize, selected: Option<usize>) -> Option<usize> {
    match (len, selected) {
        (0, _) => None,
        (n, Some(i)) => Some(i.min(n - 1)),
        (_, None) => Some(0),
    }
}

/// Copies text with the first available system tool, falling back to the
/// OSC 52 terminal escape (supported by iTerm2, kitty, WezTerm, tmux, ...).
fn copy_to_clipboard(text: &str) -> Result<&'static str, String> {
    use std::io::Write;
    for (program, args) in [
        ("pbcopy", &[][..]),
        ("wl-copy", &[][..]),
        ("xclip", &["-selection", "clipboard"][..]),
    ] {
        let child = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            if let Some(stdin) = child.stdin.as_mut() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if child.wait().map(|s| s.success()).unwrap_or(false) {
                return Ok(program);
            }
        }
    }
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(text);
    let mut out = std::io::stdout();
    write!(out, "\x1b]52;c;{encoded}\x07")
        .and_then(|()| out.flush())
        .map_err(|e| e.to_string())?;
    Ok("OSC 52")
}
