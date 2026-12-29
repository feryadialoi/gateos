//! Rendering. Pure functions of `App`; no state changes here except the
//! stateful widgets' scroll offsets.

use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Cell, Clear, List, ListItem, Paragraph, Row, Table, Tabs, Wrap,
};

use crate::app::{App, Loadable, Modal, Tab};

const ACCENT: Color = Color::Cyan;
const OK: Color = Color::Green;
const BAD: Color = Color::Red;
const DIM: Color = Color::DarkGray;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(2),
    ])
    .areas(frame.area());

    draw_header(frame, app, header);
    match app.tab {
        Tab::Dashboard => draw_dashboard(frame, app, body),
        Tab::Connections => draw_connections(frame, app, body),
        Tab::Explorer => draw_explorer(frame, app, body),
        Tab::Gateway => draw_gateway(frame, app, body),
        Tab::Activity => draw_activity(frame, app, body),
    }
    draw_footer(frame, app, footer);

    if let Some(modal) = &app.modal {
        draw_modal(frame, modal);
    }
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let who = match &app.user {
        Some(u) if u.standalone => format!("{} · {} ", u.display_name, server_label(app)),
        Some(u) => format!("{} · {} ", u.email, server_label(app)),
        None => format!("{} ", server_label(app)),
    };
    let [tabs_area, who_area] = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(who.chars().count() as u16),
    ])
    .areas(area);

    let titles = Tab::ALL
        .iter()
        .enumerate()
        .map(|(i, t)| format!("{} {}", i + 1, t.title()));
    let tabs = Tabs::new(titles)
        .select(app.tab.index())
        .style(Style::new().fg(DIM))
        .highlight_style(Style::new().fg(ACCENT).add_modifier(Modifier::BOLD))
        .divider("│");
    frame.render_widget(tabs, tabs_area);
    frame.render_widget(Paragraph::new(who).fg(DIM).right_aligned(), who_area);
}

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    let [status_area, keys_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);

    let busy = if app.pending > 0 { "● " } else { "  " };
    let status = match &app.status {
        Some(s) if s.error => Line::from(vec![Span::raw(busy), Span::raw(s.text.clone()).fg(BAD)]),
        Some(s) => Line::from(vec![Span::raw(busy).fg(ACCENT), Span::raw(s.text.clone())]),
        None => Line::from(Span::raw(busy).fg(ACCENT)),
    };
    let status = if app.session_lost {
        Line::from("  Session expired or revoked. Quit with q and run `gateos login`.").fg(BAD)
    } else {
        status
    };
    frame.render_widget(Paragraph::new(status), status_area);

    let keys: &[(&str, &str)] = match app.tab {
        Tab::Dashboard => &[("r", "reload")],
        Tab::Connections => &[
            ("j/k", "move"),
            ("space", "enable/disable"),
            ("t", "test"),
            ("R", "discover tools"),
            ("r", "reload"),
        ],
        Tab::Explorer if app.filtering => {
            &[("type", "filter"), ("enter", "done"), ("esc", "clear")]
        }
        Tab::Explorer => &[
            ("j/k", "move"),
            ("/", "filter"),
            ("J/K", "scroll detail"),
            ("r", "reload"),
        ],
        Tab::Gateway => &[
            ("j/k", "move"),
            ("n", "new credential"),
            ("x", "revoke"),
            ("m", "tool mode"),
            ("r", "reload"),
        ],
        Tab::Activity => &[("j/k", "move"), ("r", "reload")],
    };
    let mut spans = Vec::new();
    for (key, what) in keys
        .iter()
        .chain(&[("1-5/tab", "switch"), ("?", "help"), ("q", "quit")])
    {
        spans.push(Span::raw(format!(" {key} ")).fg(ACCENT).bold());
        spans.push(Span::raw(format!("{what} ")).fg(DIM));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), keys_area);
}

fn panel(title: &str) -> Block<'_> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(DIM))
        .title(Span::raw(format!(" {title} ")).fg(ACCENT).bold())
}

fn placeholder<T>(frame: &mut Frame, area: Rect, block: Block, state: &Loadable<T>) -> bool {
    let text = match state {
        Loadable::Loading => Line::from("Loading...").fg(DIM),
        Loadable::Failed(e) => Line::from(e.clone()).fg(BAD),
        Loadable::Ready(_) => return false,
    };
    frame.render_widget(
        Paragraph::new(text).block(block).wrap(Wrap { trim: true }),
        area,
    );
    true
}

/// `2026-11-08T09:41:07.123Z` → `2026-11-08 09:41`.
fn short_time(ts: &str) -> String {
    ts.get(..16).unwrap_or(ts).replace('T', " ")
}

fn health(enabled: bool, last_test_ok: Option<bool>) -> Span<'static> {
    match (enabled, last_test_ok) {
        (false, _) => Span::raw("○ disabled").fg(DIM),
        (true, Some(true)) => Span::raw("● healthy").fg(OK),
        (true, Some(false)) => Span::raw("● failing").fg(BAD),
        (true, None) => Span::raw("● untested").fg(Color::Yellow),
    }
}

// ---------------------------------------------------------------------------
// Dashboard
// ---------------------------------------------------------------------------

fn draw_dashboard(frame: &mut Frame, app: &mut App, area: Rect) {
    let [stats, lower] = Layout::vertical([Constraint::Length(5), Constraint::Min(0)]).areas(area);
    let cards: [Rect; 4] = Layout::horizontal([Constraint::Fill(1); 4]).areas(stats);

    let count = |n: Option<usize>| n.map_or("…".to_string(), |n| n.to_string());
    let conns = app.connections.ready();
    let enabled = conns.map(|c| c.iter().filter(|c| c.enabled).count());
    let failing = conns.map(|c| {
        c.iter()
            .filter(|c| c.enabled && c.last_test_ok == Some(false))
            .count()
    });
    let active_creds = app
        .credentials
        .ready()
        .map(|c| c.iter().filter(|c| !c.revoked).count());

    let stat = |value: String, sub: String| {
        Text::from(vec![
            Line::from(value).bold().fg(Color::White),
            Line::from(sub).fg(DIM),
        ])
    };
    let items = [
        (
            "Connections",
            stat(
                count(conns.map(Vec::len)),
                format!("{} enabled", count(enabled)),
            ),
        ),
        (
            "Tools",
            stat(count(app.tools.ready().map(Vec::len)), "via gateway".into()),
        ),
        ("Credentials", stat(count(active_creds), "active".into())),
        (
            "Failing",
            stat(count(failing), "enabled connections".into()),
        ),
    ];
    for (rect, (title, text)) in cards.into_iter().zip(items) {
        frame.render_widget(Paragraph::new(text).block(panel(title)), rect);
    }

    let [left, right] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(lower);

    let block = panel("Connection health");
    if !placeholder(frame, left, block.clone(), &app.connections) {
        let rows = app.connections.ready().into_iter().flatten().map(|c| {
            Row::new(vec![
                Cell::from(c.display_name.clone()),
                Cell::from(health(c.enabled, c.last_test_ok)),
            ])
        });
        let table = Table::new(rows, [Constraint::Fill(1), Constraint::Length(12)]).block(block);
        frame.render_widget(table, left);
    }

    let block = panel("Recent activity · live");
    if !placeholder(frame, right, block.clone(), &app.activity) {
        let rows = app
            .activity
            .ready()
            .into_iter()
            .flatten()
            .take(right.height.saturating_sub(2) as usize)
            .map(|e| {
                Row::new(vec![
                    Cell::from(short_time(&e.created_at)).fg(DIM),
                    Cell::from(e.action.clone()),
                ])
            });
        let table = Table::new(rows, [Constraint::Length(16), Constraint::Fill(1)])
            .column_spacing(2)
            .block(block);
        frame.render_widget(table, right);
    }
}

// ---------------------------------------------------------------------------
// Connections
// ---------------------------------------------------------------------------

fn draw_connections(frame: &mut Frame, app: &mut App, area: Rect) {
    let [list_area, detail_area] =
        Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(area);

    let block = panel("Connections");
    if !placeholder(frame, list_area, block.clone(), &app.connections) {
        let rows: Vec<Row> = app
            .connections
            .ready()
            .into_iter()
            .flatten()
            .map(|c| {
                Row::new(vec![
                    Cell::from(c.display_name.clone()),
                    Cell::from(c.slug.clone()).fg(DIM),
                    Cell::from(health(c.enabled, c.last_test_ok)),
                    Cell::from(c.auth_type.clone()).fg(DIM),
                ])
            })
            .collect();
        let empty = rows.is_empty();
        let table = Table::new(
            rows,
            [
                Constraint::Fill(2),
                Constraint::Fill(1),
                Constraint::Length(11),
                Constraint::Length(7),
            ],
        )
        .header(Row::new(["Name", "Slug", "Status", "Auth"]).fg(DIM))
        .row_highlight_style(Style::new().bg(Color::Indexed(236)).bold())
        .highlight_symbol("▌")
        .block(block.clone());
        if empty {
            let msg = "No connections yet. Add one in the web UI (Connections → New).";
            frame.render_widget(
                Paragraph::new(msg)
                    .fg(DIM)
                    .wrap(Wrap { trim: true })
                    .block(block),
                list_area,
            );
        } else {
            frame.render_stateful_widget(table, list_area, &mut app.connection_state);
        }
    }

    let block = panel("Details");
    let Some(conn) = app.selected_connection() else {
        frame.render_widget(block, detail_area);
        return;
    };

    let label = |k: &str| Span::raw(format!("{k:<11}")).fg(DIM);
    let mut lines = vec![
        Line::from(conn.display_name.clone()).bold(),
        Line::from(""),
        Line::from(vec![
            label("Status"),
            health(conn.enabled, conn.last_test_ok),
        ]),
        Line::from(vec![label("Server"), Span::raw(conn.server_url.clone())]),
        Line::from(vec![
            label("Transport"),
            Span::raw(conn.transport_type.clone()),
        ]),
        Line::from(vec![label("Auth"), Span::raw(conn.auth_type.clone())]),
        Line::from(vec![
            label("Last test"),
            Span::raw(
                conn.last_test_at
                    .as_deref()
                    .map(short_time)
                    .unwrap_or_else(|| "never".into()),
            ),
        ]),
    ];
    if let Some(desc) = conn.description.as_deref().filter(|d| !d.is_empty()) {
        lines.push(Line::from(""));
        lines.push(Line::from(desc.to_string()).fg(DIM));
    }
    if let Some(test) = app.last_test.get(&conn.id) {
        lines.push(Line::from(""));
        match (&test.server_info, &test.error) {
            (Some(info), _) => lines.push(Line::from(vec![
                label("Server info"),
                Span::raw(format!(
                    "{} {} (MCP {})",
                    info.name, info.version, info.protocol_version
                )),
            ])),
            (None, Some(err)) => lines.push(Line::from(vec![
                label("Test error"),
                Span::raw(format!("{}: {}", err.code, err.message)).fg(BAD),
            ])),
            (None, None) => {}
        }
    }

    lines.push(Line::from(""));
    match app.capabilities.get(&conn.id) {
        None | Some(Loadable::Loading) => lines.push(Line::from("Loading tools...").fg(DIM)),
        Some(Loadable::Failed(e)) => lines.push(Line::from(e.clone()).fg(BAD)),
        Some(Loadable::Ready(snap)) => {
            let when = snap
                .captured_at
                .as_deref()
                .map(short_time)
                .unwrap_or_else(|| "never".into());
            lines.push(
                Line::from(format!("Tools ({}) · discovered {when}", snap.tools.len())).bold(),
            );
            if snap.tools.is_empty() {
                lines.push(Line::from("Press R to discover tools.").fg(DIM));
            }
            // One line per tool: the description is cut to the panel width
            // (the Explorer tab shows it in full).
            let inner = detail_area.width.saturating_sub(2) as usize;
            for tool in &snap.tools {
                let room = inner.saturating_sub(tool.name.chars().count() + 6);
                lines.push(Line::from(vec![
                    Span::raw("  • "),
                    Span::raw(tool.name.clone()).fg(ACCENT),
                    Span::raw(format!("  {}", fit(&tool.description, room))).fg(DIM),
                ]));
            }
        }
    }

    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        detail_area,
    );
}

/// First line of `s`, cut to `width` chars with an ellipsis.
fn fit(s: &str, width: usize) -> String {
    let line = s.lines().next().unwrap_or("");
    if line.chars().count() <= width {
        return line.to_string();
    }
    let mut out: String = line.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn server_label(app: &App) -> &str {
    app.server().as_str().trim_end_matches('/')
}

// ---------------------------------------------------------------------------
// Explorer
// ---------------------------------------------------------------------------

fn draw_explorer(frame: &mut Frame, app: &mut App, area: Rect) {
    let [list_area, detail_area] =
        Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(area);

    let title = if app.filtering || !app.filter.is_empty() {
        format!(
            "Tools · /{}{}",
            app.filter,
            if app.filtering { "▏" } else { "" }
        )
    } else {
        "Tools".to_string()
    };
    let block = panel(&title);
    if !placeholder(frame, list_area, block.clone(), &app.tools) {
        let items: Vec<ListItem> = app
            .filtered_tools()
            .iter()
            .map(|t| ListItem::new(t.gateway_tool_name.clone()))
            .collect();
        if items.is_empty() {
            let msg = if app.filter.is_empty() {
                "No tools. Enable a connection and discover its tools."
            } else {
                "No tools match the filter."
            };
            frame.render_widget(
                Paragraph::new(msg)
                    .fg(DIM)
                    .wrap(Wrap { trim: true })
                    .block(block),
                list_area,
            );
        } else {
            let list = List::new(items)
                .highlight_style(Style::new().bg(Color::Indexed(236)).fg(ACCENT).bold())
                .highlight_symbol("▌")
                .block(block);
            frame.render_stateful_widget(list, list_area, &mut app.tool_state);
        }
    }

    let block = panel("Tool");
    let Some(tool) = app.selected_tool() else {
        frame.render_widget(block, detail_area);
        return;
    };
    let mut lines = vec![
        Line::from(tool.gateway_tool_name.clone()).fg(ACCENT).bold(),
        Line::from(format!(
            "{} · {}",
            tool.connection_name
                .as_deref()
                .unwrap_or(&tool.connection_slug),
            tool.tool_name
        ))
        .fg(DIM),
    ];
    if let Some(title) = tool.title.as_deref().filter(|t| !t.is_empty()) {
        lines.push(Line::from(title.to_string()).bold());
    }
    lines.push(Line::from(""));
    for l in tool.description.lines() {
        lines.push(Line::from(l.to_string()));
    }
    lines.push(Line::from(""));
    lines.push(Line::from("Input schema").bold());
    let schema = serde_json::to_string_pretty(&tool.input_schema).unwrap_or_default();
    for l in schema.lines() {
        lines.push(Line::from(l.to_string()).fg(Color::Gray));
    }
    let scroll = app.detail_scroll;
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        detail_area,
    );
}

// ---------------------------------------------------------------------------
// Gateway credentials
// ---------------------------------------------------------------------------

fn draw_gateway(frame: &mut Frame, app: &mut App, area: Rect) {
    let title = match app.tool_exposure.as_deref() {
        Some(mode) => format!("Gateway credentials · tools: {mode}"),
        None => "Gateway credentials".to_string(),
    };
    let block = panel(&title);
    if placeholder(frame, area, block.clone(), &app.credentials) {
        return;
    }
    let rows: Vec<Row> = app
        .credentials
        .ready()
        .into_iter()
        .flatten()
        .map(|c| {
            let status = if c.revoked {
                Span::raw("revoked").fg(BAD)
            } else {
                Span::raw("active").fg(OK)
            };
            let row = Row::new(vec![
                Cell::from(c.name.clone()),
                Cell::from(format!("{}…", c.token_prefix)),
                Cell::from(status),
                Cell::from(short_time(&c.created_at)),
                Cell::from(
                    c.expires_at
                        .as_deref()
                        .map(short_time)
                        .unwrap_or_else(|| "never".into()),
                ),
                Cell::from(
                    c.last_used_at
                        .as_deref()
                        .map(short_time)
                        .unwrap_or_else(|| "never".into()),
                ),
            ]);
            if c.revoked { row.fg(DIM) } else { row }
        })
        .collect();
    if rows.is_empty() {
        let msg = match &app.user {
            Some(u) if u.standalone => format!(
                "No credential needed. Point an MCP client on this computer at {}mcp",
                app.server()
            ),
            _ => "No gateway credentials. Press n to create one for an MCP client.".into(),
        };
        frame.render_widget(Paragraph::new(msg).fg(DIM).block(block), area);
        return;
    }
    let table = Table::new(
        rows,
        [
            Constraint::Fill(2),
            Constraint::Length(14),
            Constraint::Length(8),
            Constraint::Length(16),
            Constraint::Length(16),
            Constraint::Length(16),
        ],
    )
    .header(
        Row::new([
            "Name",
            "Token",
            "Status",
            "Created (UTC)",
            "Expires",
            "Last used",
        ])
        .fg(DIM),
    )
    .column_spacing(2)
    .row_highlight_style(Style::new().bg(Color::Indexed(236)).bold())
    .highlight_symbol("▌")
    .block(block);
    frame.render_stateful_widget(table, area, &mut app.credential_state);
}

// ---------------------------------------------------------------------------
// Activity
// ---------------------------------------------------------------------------

fn draw_activity(frame: &mut Frame, app: &mut App, area: Rect) {
    let block = panel("Activity · live, newest first");
    if placeholder(frame, area, block.clone(), &app.activity) {
        return;
    }
    let rows: Vec<Row> = app
        .activity
        .ready()
        .into_iter()
        .flatten()
        .map(|e| {
            let detail = match &e.detail {
                serde_json::Value::Object(m) if m.is_empty() => String::new(),
                serde_json::Value::Null => String::new(),
                v => v.to_string(),
            };
            Row::new(vec![
                Cell::from(short_time(&e.created_at)).fg(DIM),
                Cell::from(e.action.clone()).fg(ACCENT),
                Cell::from(e.resource_type.clone().unwrap_or_default()),
                Cell::from(detail).fg(Color::Gray),
            ])
        })
        .collect();
    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new("No activity yet.").fg(DIM).block(block),
            area,
        );
        return;
    }
    let table = Table::new(
        rows,
        [
            Constraint::Length(16),
            Constraint::Length(28),
            Constraint::Length(18),
            Constraint::Fill(1),
        ],
    )
    .header(Row::new(["Time (UTC)", "Action", "Resource", "Detail"]).fg(DIM))
    .column_spacing(2)
    .row_highlight_style(Style::new().bg(Color::Indexed(236)))
    .highlight_symbol("▌")
    .block(block);
    frame.render_stateful_widget(table, area, &mut app.activity_state);
}

// ---------------------------------------------------------------------------
// Modals
// ---------------------------------------------------------------------------

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let [row] = Layout::vertical([Constraint::Length(height)])
        .flex(Flex::Center)
        .areas(area);
    let [cell] = Layout::horizontal([Constraint::Length(width)])
        .flex(Flex::Center)
        .areas(row);
    cell
}

fn draw_modal(frame: &mut Frame, modal: &Modal) {
    let (title, lines, width, height): (&str, Vec<Line>, u16, u16) = match modal {
        Modal::NewCredential { name } => (
            "New gateway credential",
            vec![
                Line::from("Name (e.g. the MCP client that will use it):").fg(DIM),
                Line::from(""),
                Line::from(vec![
                    Span::raw("› "),
                    Span::raw(name.clone()).bold(),
                    Span::raw("▏"),
                ]),
                Line::from(""),
                Line::from(vec![
                    Span::raw(" enter ").fg(ACCENT).bold(),
                    Span::raw("create  ").fg(DIM),
                    Span::raw(" esc ").fg(ACCENT).bold(),
                    Span::raw("cancel").fg(DIM),
                ]),
            ],
            60,
            8,
        ),
        Modal::ConfirmRevoke { name, .. } => (
            "Revoke credential",
            vec![
                Line::from(vec![
                    Span::raw("Revoke "),
                    Span::raw(name.clone()).bold(),
                    Span::raw("?"),
                ]),
                Line::from("Clients using it lose access immediately.").fg(DIM),
                Line::from(""),
                Line::from(vec![
                    Span::raw(" y ").fg(BAD).bold(),
                    Span::raw("revoke  ").fg(DIM),
                    Span::raw(" n ").fg(ACCENT).bold(),
                    Span::raw("keep").fg(DIM),
                ]),
            ],
            56,
            7,
        ),
        Modal::Token { name, token } => (
            "Credential created",
            vec![
                Line::from(vec![
                    Span::raw("Token for "),
                    Span::raw(name.clone()).bold(),
                    Span::raw(":"),
                ]),
                Line::from(""),
                Line::from(token.clone()).fg(OK).bold(),
                Line::from(""),
                Line::from("Shown once. It cannot be retrieved again after you close this.")
                    .fg(Color::Yellow),
                Line::from(""),
                Line::from(vec![
                    Span::raw(" c ").fg(ACCENT).bold(),
                    Span::raw("copy  ").fg(DIM),
                    Span::raw(" enter ").fg(ACCENT).bold(),
                    Span::raw("close").fg(DIM),
                ]),
            ],
            (token.len() as u16 + 6).max(68),
            10,
        ),
        Modal::Help => (
            "Keys",
            vec![
                Line::from("1-5, tab        switch tab"),
                Line::from("j/k, ↑/↓, g/G   move selection"),
                Line::from("r               reload current tab"),
                Line::from(""),
                Line::from("Connections").bold(),
                Line::from("space / e       enable or disable"),
                Line::from("t               test reachability + handshake"),
                Line::from("R               discover tools again"),
                Line::from(""),
                Line::from("Explorer").bold(),
                Line::from("/               filter tools, esc clears"),
                Line::from("J/K, PgDn/PgUp  scroll the tool detail"),
                Line::from(""),
                Line::from("Gateway").bold(),
                Line::from("n               new credential (token shown once)"),
                Line::from("x / del         revoke selected"),
                Line::from("m               tool exposure: full / search / code"),
                Line::from(""),
                Line::from("q, ctrl-c       quit").fg(DIM),
            ],
            56,
            22,
        ),
    };
    let area = centered(
        frame.area(),
        width.min(frame.area().width),
        height.min(frame.area().height),
    );
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .block(panel(title).border_style(Style::new().fg(ACCENT)))
            .wrap(Wrap { trim: false }),
        area,
    );
}
