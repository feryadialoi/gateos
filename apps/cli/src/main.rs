//! GateOS command-line client.
//!
//! ```text
//! gateos standalone  run GateOS on this computer, without sign-in (ADR-0012)
//! gateos tui        open the terminal UI (signs in first if needed)
//! gateos login      sign in through the browser (ADR-0008)
//! gateos logout     revoke this session and forget the token
//! gateos whoami     show the signed-in account
//! gateos connections  list, test, switch or open the connections
//! gateos activity   the latest calls of tools
//! ```

mod api;
mod app;
mod auth;
mod commands;
mod ui;

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use gateos_server::standalone;
use ratatui::crossterm::event::{self, Event};
use tokio::sync::mpsc;

use app::{App, Msg};

#[derive(Parser)]
#[command(name = "gateos", version, about = "GateOS command-line client")]
struct Cli {
    /// Web URL of the GateOS to talk to; `standalone` does not use it. Without it: the
    /// standalone GateOS on this computer if it runs, else http://127.0.0.1:4300.
    #[arg(long, env = "GATEOS_URL", global = true)]
    server: Option<url::Url>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run GateOS on this computer: no sign-in, no database, no other programs.
    Standalone(StandaloneArgs),
    /// Open the terminal UI (signs in through the browser first if needed).
    Tui,
    /// Sign in through the browser and store the session in the OS keychain.
    Login,
    /// Revoke this session on the server and remove it from the keychain.
    Logout,
    /// Print the signed-in account.
    Whoami,
    /// List the connections, or test, switch or open one by its slug.
    Connections {
        #[command(subcommand)]
        action: Option<commands::Action>,
        /// One line of JSON, for other programs.
        #[arg(long, global = true)]
        json: bool,
    },
    /// The latest calls of tools through the gateway, newest first.
    Activity {
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u8).range(1..=100))]
        limit: u8,
        /// One line of JSON, for other programs.
        #[arg(long)]
        json: bool,
    },
}

#[derive(clap::Args)]
struct StandaloneArgs {
    /// Port on 127.0.0.1 for the web UI and the MCP endpoint.
    #[arg(long, default_value_t = standalone::DEFAULT_PORT)]
    port: u16,
    /// Folder of the database and the encryption key [default: ~/.gateos]
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Open the web UI in the browser.
    #[arg(long)]
    open: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Command::Standalone(args) = cli.command {
        return run_standalone(args).await;
    }
    let Target { server, standalone } = target(cli.server.as_ref()).await?;

    match cli.command {
        Command::Standalone(_) => unreachable!("handled above"),
        Command::Login | Command::Logout if standalone => {
            println!("{server} runs without sign-in. Open it with `gateos tui` or in the browser.");
        }
        Command::Login => {
            login(&server).await?;
        }
        Command::Logout => {
            if let Some(token) = auth::load_token(&server)? {
                // Best effort: the token is forgotten locally either way.
                if let Err(e) = api::Client::new(server.clone(), Some(token)).logout().await {
                    eprintln!("warning: server-side logout failed: {e}");
                }
            }
            auth::delete_token(&server)?;
            println!("Signed out of {server}");
        }
        Command::Whoami => {
            let me = signed_in(&server, standalone)?.me().await?;
            println!("{} <{}> on {server}", me.display_name, me.email);
        }
        Command::Connections { action, json } => {
            commands::connections(&signed_in(&server, standalone)?, action, json).await?;
        }
        Command::Activity { limit, json } => {
            commands::activity(&signed_in(&server, standalone)?, limit.into(), json).await?;
        }
        Command::Tui => {
            let token = match standalone {
                true => None,
                false => Some(match auth::load_token(&server)? {
                    Some(token) => token,
                    None => login(&server).await?,
                }),
            };
            run_tui(api::Client::new(server, token)).await?;
        }
    }
    Ok(())
}

/// The client of the person who has signed in before.
fn signed_in(server: &url::Url, standalone: bool) -> Result<api::Client> {
    let token = match standalone {
        true => None,
        false => Some(auth::load_token(server)?.context("not signed in: run `gateos login`")?),
    };
    Ok(api::Client::new(server.clone(), token))
}

struct Target {
    server: url::Url,
    standalone: bool,
}

/// The server to talk to: the given one, else a standalone GateOS running on its
/// usual port, else the local development server.
async fn target(given: Option<&url::Url>) -> Result<Target> {
    let local = format!("http://127.0.0.1:{}", standalone::DEFAULT_PORT);
    let server = match given {
        Some(url) => origin(url)?,
        None => url::Url::parse(&local)?,
    };
    let standalone = api::is_standalone(&server).await;
    if given.is_none() && !standalone {
        return Ok(Target {
            server: url::Url::parse("http://127.0.0.1:4300")?,
            standalone,
        });
    }
    Ok(Target { server, standalone })
}

async fn run_standalone(args: StandaloneArgs) -> Result<()> {
    let data_dir = match args.data_dir {
        Some(folder) => std::path::absolute(folder)?,
        None => std::env::home_dir()
            .context("no home folder found: choose a folder with --data-dir")?
            .join(".gateos"),
    };
    let _telemetry = gateos_server::platform::telemetry::init("warn", "text");
    let server = standalone::Server::start(standalone::Options {
        port: args.port,
        data_dir: data_dir.clone(),
    })
    .await?;
    let url = server.url().to_string();
    println!("GateOS is running at {url}");
    println!("MCP endpoint: {url}/mcp");
    println!("Data: {}", data_dir.display());
    println!("Press Ctrl+C to stop.");
    if args.open
        && let Err(e) = open::that(&url)
    {
        eprintln!("could not open a browser: {e}");
    }
    server
        .run(gateos_server::bootstrap::shutdown_signal())
        .await?;
    println!("Stopped.");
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
    let me = api::Client::new(server.clone(), Some(token.clone()))
        .me()
        .await?;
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

#[cfg(test)]
mod tests {
    use super::*;

    // spec: standalone-mode.AC-013
    #[tokio::test]
    async fn a_standalone_server_is_used_without_a_token() {
        let folder = std::env::temp_dir().join(format!("gateos-cli-test-{}", std::process::id()));
        let server = standalone::Server::start(standalone::Options {
            port: 0,
            data_dir: folder.clone(),
        })
        .await
        .unwrap();
        let url: url::Url = server.url().parse().unwrap();
        // The same server with a sign-in answers 401.
        let mut hosted = server.state.clone();
        hosted.local_user = None;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hosted_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, gateos_server::bootstrap::build_router(hosted)).await
        });
        tokio::spawn(server.run(std::future::pending()));

        let found = target(Some(&url)).await.unwrap();
        assert!(found.standalone);
        let me = api::Client::new(found.server, None).me().await.unwrap();
        assert_eq!(me.display_name, "Local user");

        let hosted_url: url::Url = hosted_url.parse().unwrap();
        assert!(!target(Some(&hosted_url)).await.unwrap().standalone);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
