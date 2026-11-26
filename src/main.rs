mod audio;
mod command;
mod config;
mod context;
mod hotkey;
mod inject;
mod pipeline;
mod postprocess;
mod stt;
mod ui;

use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use tokio::sync::{mpsc, watch};
use tracing_subscriber::EnvFilter;

use config::Config;
use hotkey::{
    probe_wayland_global_shortcuts_portal, send_ipc_command, start_evdev_listener,
    start_ipc_listener, TriggerEvent,
};
use pipeline::run_daemon;
use stt::models::{download_model, list_models};
use ui::tray::TrayHandle;

#[derive(Parser)]
#[command(
    name = "0xsay",
    version,
    about = "100% local, offline, context-aware speech-to-text dictation for Linux/Wayland"
)]
struct Cli {
    /// Optional path to config.toml
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run the background dictation daemon (system tray + hotkeys + IPC)
    Daemon,
    /// Send a control command to the running daemon (toggle, start, stop, command, status, quit)
    Ctl {
        /// Command: toggle | start | stop | command | status | quit
        action: String,
    },
    /// Manage offline VAD & STT models
    Models {
        #[command(subcommand)]
        action: ModelCommands,
    },
    /// Print detected active window context and formatting category
    Context,
    /// Print effective configuration path and contents
    Config,
    /// Test clipboard + keystroke injection into the focused window
    TestInject {
        /// Text to inject after a 2-second delay (so you can focus a target window)
        text: String,
    },
    /// Open the 0xSay desktop settings & model manager UI
    Ui,
}

#[derive(Subcommand)]
enum ModelCommands {
    /// List available models and whether they are downloaded
    List,
    /// Download a model by ID (silero, sensevoice, whisper-tiny, whisper-base, whisper-small-q5, whisper-medium-q5)
    Download { id: String },
    /// Select the active STT model ID (or "auto") in config.toml
    Select { id: String },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let cfg = Config::load_or_create(cli.config.as_deref())?;

    match cli.command {
        Commands::Daemon => {
            let (tx, rx) = mpsc::channel::<TriggerEvent>(32);
            let (status_tx, status_rx) = watch::channel("idle".to_string());

            start_ipc_listener(Config::runtime_socket_path(), tx.clone(), status_rx).await?;
            probe_wayland_global_shortcuts_portal().await;
            start_evdev_listener(cfg.hotkey.clone(), tx.clone());

            let tray = TrayHandle::spawn(cfg.ui.show_tray, tx);
            run_daemon(cfg, rx, status_tx, tray).await?;
        }
        Commands::Ctl { action } => {
            let reply = send_ipc_command(&Config::runtime_socket_path(), &action).await?;
            println!("{reply}");
        }
        Commands::Models { action } => {
            let dir = Config::models_dir();
            match action {
                ModelCommands::List => {
                    println!("Models directory: {}", dir.display());
                    for (spec, installed) in list_models(&dir) {
                        let mark = if installed { "installed" } else { "missing  " };
                        println!("  [{mark}] {:<18} {}", spec.id, spec.description);
                    }
                }
                ModelCommands::Download { id } => {
                    let path = download_model(&id, &dir)?;
                    println!("Downloaded `{id}` to {}", path.display());
                }
                ModelCommands::Select { id } => {
                    if id != "auto" && stt::models::model_filename(&id).is_none() {
                        anyhow::bail!("unknown model id `{id}` (run `0xsay models list`)");
                    }
                    let mut updated = cfg;
                    updated.stt.model = id.clone();
                    let cfg_path = cli.config.unwrap_or_else(Config::config_path);
                    std::fs::write(&cfg_path, toml::to_string_pretty(&updated)?)?;
                    println!("Selected model `{id}` in {}", cfg_path.display());
                    let _ = send_ipc_command(&Config::runtime_socket_path(), "reload").await;
                }
            }
        }
        Commands::Context => {
            let ctx = context::detect_active_window();
            println!(
                "app_id={:?} title={:?} category={:?}",
                ctx.app_id, ctx.title, ctx.category
            );
        }
        Commands::Config => {
            println!("Config path: {}", Config::config_path().display());
            println!("{}", toml::to_string_pretty(&cfg)?);
        }
        Commands::TestInject { text } => {
            println!("Focus a target window... injecting in 2 seconds");
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            let ctx = context::detect_active_window();
            inject::inject_text(&text, &ctx, &cfg.inject)?;
            println!("Injected `{text}` (category={:?})", ctx.category);
        }
        Commands::Ui => {
            ui::desktop::spawn_settings_window();
        }
    }

    Ok(())
}
