use anyhow::{Context, Result};
use claudius_world::atlas;
use claudius_world::config::Config;
use claudius_world::replay::replay;
use claudius_world::rules::EmpireRules;
use claudius_world::server::{identify, Server};
use claudius_world::{db, economy, panels, sensors, war};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;
use tracing_subscriber::EnvFilter;

mod listener;

const USAGE: &str = "usage: claudius-world [--config FILE] COMMAND

  run              runs the empire until SIGTERM or Ctrl-C
  check-config     reads the configuration, the atlas and the panels, founds a city as a test, and shows the result
  audit            checks the books of the market and the armies, also while the empire is open
  sensors [DAYS]   how the game went in the last days (default: 7), also while the empire is open. Names nobody
  replay BATTLE    simulates a finished battle again and compares how it ends

CLAUDIUS_DATABASE_URL replaces database.url. RUST_LOG chooses what is logged (default: info).
Logs are JSON unless they go to a terminal.";

enum Command {
    Run,
    CheckConfig,
    Audit,
    Sensors(i64),
    Replay(i64),
}

fn arguments() -> Option<(Option<PathBuf>, Command)> {
    let mut args = std::env::args().skip(1).peekable();
    let config = match args.next_if(|arg| arg == "--config") {
        Some(_) => Some(args.next()?.into()),
        None => None,
    };
    let command = match args.next()?.as_str() {
        "run" => Command::Run,
        "check-config" => Command::CheckConfig,
        "audit" => Command::Audit,
        "sensors" => Command::Sensors(match args.next() {
            Some(days) => days.parse().ok().filter(|days| (1..=3650).contains(days))?,
            None => 7,
        }),
        "replay" => Command::Replay(args.next()?.parse().ok()?),
        _ => return None,
    };
    args.next().is_none().then_some((config, command))
}

#[tokio::main]
async fn main() -> ExitCode {
    let Some((config, command)) = arguments() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    let log = tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr);
    if std::io::stderr().is_terminal() {
        log.init();
    } else {
        log.json().init();
    }
    let result = match Config::load(config.as_deref()) {
        Ok(config) => match command {
            Command::Run => run(config).await,
            Command::CheckConfig => check_config(config).await,
            Command::Audit => audit(&config).await,
            Command::Sensors(days) => show_sensors(&config, days).await,
            Command::Replay(battle) => show_replay(&config, battle).await,
        },
        Err(error) => Err(error),
    };
    result.unwrap_or_else(|error| {
        tracing::error!("{error:#}");
        ExitCode::FAILURE
    })
}

async fn run(mut config: Config) -> Result<ExitCode> {
    let places = atlas::read(&config.simulation.atlas, &config.simulation.maps)?;
    config.panels.shown = panels::read(&config.panels.file)?;
    tracing::info!(panels = panels::names(&config.panels.shown), "panels that everybody sees");
    let listener = listener::Listener::bind(&config).await?;
    let server = Server::start(config, Box::new(EmpireRules), &places, listener.identity()).await?;
    tracing::info!(address = %listener.address(), http = ?server.http, "the empire is open");

    let mut stop = std::pin::pin!(stop_signal());
    let code = loop {
        tokio::select! {
            connection = listener.accept() => match connection {
                Some(connection) => server.accept(connection),
                None => anyhow::bail!("the network stopped"),
            },
            signal = &mut stop => {
                tracing::info!(signal = signal?, "asked to stop");
                break ExitCode::SUCCESS;
            }
            reason = server.broken() => {
                tracing::error!(reason, "the server cannot go on");
                break ExitCode::FAILURE;
            }
        }
    };
    let saved = server.stop().await;
    listener.close().await;
    Ok(if saved { code } else { ExitCode::FAILURE })
}

#[cfg(unix)]
async fn stop_signal() -> Result<&'static str> {
    use tokio::signal::unix::{signal, SignalKind};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(tokio::select! {
        _ = terminate.recv() => "SIGTERM",
        _ = interrupt.recv() => "SIGINT",
    })
}

#[cfg(not(unix))]
async fn stop_signal() -> Result<&'static str> {
    tokio::signal::ctrl_c().await?;
    Ok("Ctrl-C")
}

async fn check_config(mut config: Config) -> Result<ExitCode> {
    let places = atlas::read(&config.simulation.atlas, &config.simulation.maps)?;
    let panels = panels::read(&config.panels.file)?;
    let sim_build = identify(&config).await?;
    if let Some(place) = places.first() {
        atlas::try_founding(&config, place).await?;
    }
    config.database.url = without_password(&config.database.url);
    println!("{}", toml::to_string(&config).context("showing the configuration")?);
    println!("# {} places in the atlas, simulation {sim_build}", places.len());
    println!("# panels that everybody sees: {}", panels::names(&panels));
    Ok(ExitCode::SUCCESS)
}

fn without_password(url: &str) -> String {
    match (url.split_once("://"), url.rsplit_once('@')) {
        (Some((scheme, rest)), Some((credentials, place))) if credentials.len() > scheme.len() + 3 => {
            let user = rest.split([':', '@']).next().unwrap_or_default();
            format!("{scheme}://{user}:***@{place}")
        }
        // the other syntax, `host=... password=...`
        _ if url.contains("password") => "***".into(),
        _ => url.into(),
    }
}

async fn audit(config: &Config) -> Result<ExitCode> {
    let audit = economy::audit(&mut db::connect(&config.database.url).await?).await?;
    println!("held by the market and the roads (0: denarii): {:?}", audit.held);
    println!("brought by Rome, minus what it took: {:?}", audit.from_rome);
    println!("{} questions wait for a city, the oldest since {:?}", audit.waiting, audit.oldest);
    for problem in &audit.problems {
        println!("PROBLEM: {problem}");
    }
    println!("{}", if audit.problems.is_empty() { "the books are right" } else { "THE BOOKS ARE WRONG" });
    let problems = war::audit(&mut db::connect(&config.database.url).await?).await?;
    for problem in &problems {
        println!("PROBLEM: {problem}");
    }
    println!("{}", if problems.is_empty() { "the armies are right" } else { "THE ARMIES ARE WRONG" });
    Ok(if audit.problems.is_empty() && problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

async fn show_sensors(config: &Config, days: i64) -> Result<ExitCode> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
    print!("{}", sensors::report(&mut db::connect(&config.database.url).await?, now, days).await?);
    Ok(ExitCode::SUCCESS)
}

async fn show_replay(config: &Config, battle: i64) -> Result<ExitCode> {
    let replay = replay(config, battle).await?;
    println!("battle {battle}: {} ticks, {} inputs", replay.ticks, replay.inputs);
    println!("played with simulation {}, hash {:016x}", replay.played_with, replay.expected_hash);
    println!("replayed with          {}, hash {:016x}", replay.replayed_with, replay.hash);
    if replay.matches() {
        println!("same end");
        return Ok(ExitCode::SUCCESS);
    }
    println!("DIFFERENT END");
    if replay.played_with != replay.replayed_with {
        println!("the simulations are different versions, so this proves nothing");
    }
    Ok(ExitCode::FAILURE)
}

#[cfg(test)]
mod tests {
    use super::without_password;

    #[test]
    fn passwords_are_not_shown() {
        assert_eq!(without_password("postgres://me:se@cret@db:5432/x"), "postgres://me:***@db:5432/x");
        assert_eq!(without_password("host=db user=me password=secret"), "***");
        assert_eq!(without_password("postgres://localhost/x"), "postgres://localhost/x");
    }
}
