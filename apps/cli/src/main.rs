//! GateOS command-line client.
//!
//! ```text
//! gateos tui        open the terminal UI (signs in first if needed)
//! gateos login      sign in through the browser (ADR-0008)
//! gateos logout     revoke this session and forget the token
//! gateos whoami     show the signed-in account
//! ```

mod api;
mod app;
mod auth;
mod ui;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use ratatui::crossterm::event::{self, Event};
use tokio::sync::mpsc;

use app::{App, Msg};

#[derive(Parser)]
#[command(name = "gateos", version, about = "GateOS command-line client")]
struct Cli {
    /// GateOS web URL (the origin you sign in at in the browser).
    #[arg(
        long,
        env = "GATEOS_URL",
        default_value = "http://127.0.0.1:4300",
        global = true
    )]
    server: url::Url,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Open the terminal UI (signs in through the browser first if needed).
    Tui,
    /// Sign in through the browser and store the session in the OS keychain.
    Login,
    /// Revoke this session on the server and remove it from the keychain.
    Logout,
    /// Print the signed-in account.
    Whoami,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let server = origin(&cli.server)?;

    match cli.command {
        Command::Login => {
            login(&server).await?;
        }
        Command::Logout => {
            if let Some(token) = auth::load_token(&server)? {
                // Best effort: the token is forgotten locally either way.
                if let Err(e) = api::Client::new(server.clone(), token).logout().await {
                    eprintln!("warning: server-side logout failed: {e}");
                }
            }
            auth::delete_token(&server)?;
            println!("Signed out of {server}");
        }
        Command::Whoami => {
            let token = auth::load_token(&server)?.context("not signed in: run `gateos login`")?;
            let me = api::Client::new(server.clone(), token).me().await?;
            println!("{} <{}> on {server}", me.display_name, me.email);
        }
        Command::Tui => {
            let token = match auth::load_token(&server)? {
                Some(token) => token,
                None => login(&server).await?,
            };
            run_tui(api::Client::new(server, token)).await?;
        }
    }
    Ok(())
}

/// Normalizes `--server` to its origin so the keychain entry is stable.
fn origin(url: &url::Url) -> Result<url::Url> {
    let origin = url.origin().ascii_serialization();
    url::Url::parse(&origin).with_context(|| format!("invalid --server URL: {url}"))
}

async fn login(server: &url::Url) -> Result<String> {
    let token = auth::login(server).await?;
    auth::store_token(server, &token)?;
    let me = api::Client::new(server.clone(), token.clone()).me().await?;
    eprintln!("Signed in as {} <{}>", me.display_name, me.email);
    Ok(token)
}

async fn run_tui(client: api::Client) -> Result<()> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();

    // Terminal input on a blocking thread; it exits with the process.
    let input_tx = tx.clone();
    std::thread::spawn(move || {
        while let Ok(ev) = event::read() {
            let msg = match ev {
                Event::Key(key) => Msg::Key(key),
                Event::Resize(..) => Msg::Resize,
                _ => continue,
            };
            if input_tx.send(msg).is_err() {
                break;
            }
        }
    });

    let tick_tx = tx.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(app::ACTIVITY_POLL);
        interval.tick().await;
        loop {
            interval.tick().await;
            if tick_tx.send(Msg::Tick).is_err() {
                break;
            }
        }
    });

    let mut terminal = ratatui::init();
    let mut app = App::new(client, tx);
    let result = async {
        loop {
            terminal.draw(|frame| ui::draw(frame, &mut app))?;
            let Some(msg) = rx.recv().await else { break };
            app.handle(msg);
            // Drain whatever else queued up before redrawing.
            while let Ok(msg) = rx.try_recv() {
                app.handle(msg);
            }
            if app.should_quit {
                break;
            }
        }
        anyhow::Ok(())
    }
    .await;
    ratatui::restore();
    result
}
