//! OxyTune command-line client.
//!
//! This binary wires the UI-independent core to a small terminal interface:
//! `login`, `pair`, `playlists`, `tracks`, and `play`. Playback is delegated to the official
//! Spotify Soloist daemon, and a live playlist sync runs while tracks play.
//! It intentionally has no Tauri dependency.

use std::{
    io::Write,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

use anyhow::{anyhow, Context, Result};
use clap::{ArgAction, Parser, Subcommand};
use oxytune_core::{
    auth::{
        self, AuthConfig, AuthError, Authenticator, CLIENT_ID_ENV, CONFIG_DIR_ENV,
        DEFAULT_REDIRECT_URI, REDIRECT_URI_ENV,
    },
    player::{run_playback, PlaybackStats, RunLimit},
    playlist::{list_user_playlists, load_playlist, PlaylistLoad},
    queue::ShuffledQueue,
    soloist::{SoloistBackend, SoloistConfig},
    sync::{PlaylistSync, DEFAULT_SYNC_INTERVAL},
};
use rand::{rngs::StdRng, SeedableRng};
use tracing_subscriber::EnvFilter;

const COMMAND_ABOUT: &str = "A lightweight personal Spotify player: one playlist, shuffled, played through the official Spotify Soloist daemon.";

#[derive(Debug, Parser)]
#[command(
    name = "oxytune",
    version,
    about = COMMAND_ABOUT,
    propagate_version = true,
    after_help = "Environment:\n  OXYTUNE_CLIENT_ID      Spotify Developer Dashboard Client ID (required)\n  OXYTUNE_REDIRECT_URI   OAuth redirect URI (default: http://127.0.0.1:8888/callback)\n  OXYTUNE_CONFIG_DIR     Override the directory containing token.json and Soloist state\n  OXYTUNE_SOLOIST_BIN    Path to the official Spotify Soloist executable\n\nPlayback uses Spotify Soloist, which must be downloaded from Spotify, configured with its own API key, and paired once as a Spotify Connect device. See README.md for setup and troubleshooting."
)]
struct Cli {
    /// Spotify Developer Dashboard Client ID (prefer the environment variable).
    #[arg(
        long,
        global = true,
        env = CLIENT_ID_ENV,
        value_name = "CLIENT_ID",
        hide_env_values = true
    )]
    client_id: Option<String>,

    /// OAuth redirect URI; it must match a redirect URI registered for the Spotify app.
    #[arg(
        long,
        global = true,
        env = REDIRECT_URI_ENV,
        default_value = DEFAULT_REDIRECT_URI,
        value_name = "URI",
        hide_env_values = true
    )]
    redirect_uri: String,

    /// Directory in which token.json is stored (defaults to the per-user OxyTune config directory).
    #[arg(
        long,
        global = true,
        env = CONFIG_DIR_ENV,
        value_name = "DIR",
        hide_env_values = true
    )]
    config_dir: Option<PathBuf>,

    /// Path to the official Spotify Soloist executable (default: soloist on PATH).
    #[arg(
        long,
        global = true,
        env = "OXYTUNE_SOLOIST_BIN",
        value_name = "PATH",
        hide_env_values = true
    )]
    soloist_bin: Option<PathBuf>,

    /// Show more diagnostic logs from OxyTune (repeat for trace logs).
    #[arg(short, long, global = true, action = ArgAction::Count)]
    verbose: u8,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Authorize OxyTune with Spotify and save the tokens in the local cache.
    Login {
        /// Sign in again even when a usable cached authorization exists.
        #[arg(long)]
        force: bool,

        /// Print the authorization URL but do not try to open a browser automatically.
        #[arg(long)]
        no_browser: bool,
    },

    /// List every playlist in the signed-in user's Spotify library.
    Playlists {
        /// Print a single-line JSON array instead of a numbered text list.
        #[arg(long)]
        json: bool,
    },

    /// Fetch every page of a playlist and list its regular tracks in playlist order.
    Tracks {
        /// Playlist ID, Spotify URI, or open.spotify.com playlist URL.
        #[arg(value_name = "PLAYLIST")]
        playlist: String,
    },

    /// Fetch a playlist, shuffle it, and play through Spotify Soloist until stopped.
    Play {
        /// Playlist ID, Spotify URI, or open.spotify.com playlist URL.
        #[arg(value_name = "PLAYLIST")]
        playlist: String,

        /// Stop after one complete shuffled pass instead of continuing forever.
        #[arg(long, conflicts_with = "max_tracks")]
        once: bool,

        /// Stop after this many track attempts (finished plus unavailable); useful for debugging.
        #[arg(long, value_name = "N")]
        max_tracks: Option<NonZeroUsize>,

        /// Seed the shuffle for reproducible testing. By default it is randomized from the OS.
        #[arg(long, value_name = "SEED")]
        seed: Option<u64>,

        /// Seconds between playlist snapshot checks while a track is playing.
        #[arg(
            long,
            value_name = "SECONDS",
            default_value_t = DEFAULT_SYNC_INTERVAL.as_secs(),
            value_parser = clap::value_parser!(u64).range(1..=3600)
        )]
        sync_interval: u64,
    },

    /// Start Spotify Soloist, wait for Spotify Connect pairing, then exit.
    Pair,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(cli.verbose);

    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report_error(&error);
            ExitCode::from(1)
        }
    }
}

async fn run(cli: Cli) -> Result<()> {
    let authenticator = build_authenticator(&cli)?;
    let soloist = soloist_config(&cli, &authenticator);

    match cli.command {
        Command::Login { force, no_browser } => login(&authenticator, force, no_browser).await,
        Command::Playlists { json } => playlists(&authenticator, json).await,
        Command::Tracks { playlist } => tracks(&authenticator, &playlist).await,
        Command::Play {
            playlist,
            once,
            max_tracks,
            seed,
            sync_interval,
        } => {
            play(
                &authenticator,
                &soloist,
                &playlist,
                once,
                max_tracks.map(NonZeroUsize::get),
                seed,
                Duration::from_secs(sync_interval),
            )
            .await
        }
        Command::Pair => pair(&soloist).await,
    }
}

fn build_authenticator(cli: &Cli) -> Result<Authenticator> {
    let client_id = cli
        .client_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            anyhow!(
                "OXYTUNE_CLIENT_ID is not set. Set it to your Spotify Developer Dashboard app's Client ID (or pass --client-id)."
            )
        })?;
    let config_dir = match &cli.config_dir {
        Some(dir) => dir.clone(),
        None => auth::default_config_dir()?,
    };
    let cache_path = config_dir.join("token.json");
    let config = AuthConfig::new(client_id, cli.redirect_uri.trim(), cache_path);
    Ok(Authenticator::new(config)?)
}

fn soloist_config(cli: &Cli, authenticator: &Authenticator) -> SoloistConfig {
    let base = authenticator
        .cache_path()
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let executable = cli.soloist_bin.clone().unwrap_or_else(|| {
        PathBuf::from(if cfg!(windows) {
            "soloist.exe"
        } else {
            "soloist"
        })
    });
    SoloistConfig::new(
        executable,
        base.join("soloist-data"),
        base.join("soloist-cache"),
    )
}

async fn login(authenticator: &Authenticator, force: bool, no_browser: bool) -> Result<()> {
    if !force {
        match authenticator.access_token().await {
            Ok(_) => {
                println!(
                    "Already signed in (token cache: {}).",
                    authenticator.cache_path().display()
                );
                println!("Use `oxytune login --force` to sign in again.");
                return Ok(());
            }
            Err(error) => {
                println!("No usable cached sign-in is available: {error}");
                println!("Starting a new Spotify sign-in...");
            }
        }
    }

    let pending = authenticator.start_login().await?;
    println!();
    println!("Open this URL in your browser to authorize OxyTune:");
    println!();
    println!("  {}", pending.authorization_url());
    println!();
    println!(
        "Waiting for Spotify to redirect to {} ...",
        pending.redirect_uri()
    );
    let _ = std::io::stdout().flush();

    if !no_browser {
        match webbrowser::open(pending.authorization_url()) {
            Ok(_) => println!("Requested the authorization page in your default browser."),
            Err(error) => eprintln!(
                "Could not open a browser automatically ({error}). Open the URL above manually."
            ),
        }
    }

    let summary = pending.wait_for_authorization().await?;
    println!("Signed in with Spotify.");
    println!("Token cached at {}", summary.cache_path.display());
    println!("Granted scopes: {}", summary.scopes.join(", "));
    Ok(())
}

async fn playlists(authenticator: &Authenticator, json: bool) -> Result<()> {
    let playlists = list_user_playlists(authenticator).await?;
    if json {
        println!("{}", serde_json::to_string(&playlists)?);
        return Ok(());
    }
    if playlists.is_empty() {
        println!("No playlists found in this Spotify account.");
        return Ok(());
    }
    println!("Playlists in this Spotify account:");
    for (index, playlist) in playlists.iter().enumerate() {
        let items = if playlist.track_count == 1 {
            "1 item".to_owned()
        } else {
            format!("{} items", playlist.track_count)
        };
        let owner = if playlist.owner.is_empty() {
            "Unknown owner".to_owned()
        } else {
            playlist.owner.clone()
        };
        println!(
            "{:>3}. {} - {} - {}",
            index + 1,
            playlist.name,
            items,
            owner
        );
    }
    Ok(())
}

async fn tracks(authenticator: &Authenticator, playlist: &str) -> Result<()> {
    let loaded = load_playlist(authenticator, playlist).await?;
    if loaded.tracks.is_empty() {
        println!(
            "Playlist {} contains no regular Spotify tracks ({} non-track entries skipped, {} page(s) fetched).",
            loaded.playlist_id, loaded.skipped_items, loaded.pages_fetched
        );
        return Ok(());
    }

    println!(
        "Playlist {}: {} regular track(s) from {} page(s); {} non-track entry/entries skipped.",
        loaded.playlist_id,
        loaded.tracks.len(),
        loaded.pages_fetched,
        loaded.skipped_items
    );
    let width = loaded.tracks.len().to_string().len();
    for (index, track) in loaded.tracks.iter().enumerate() {
        println!(
            "{:>width$}. {} - {} [{}]",
            index + 1,
            track.title,
            track.artists_display(),
            format_duration(track.duration_ms),
            width = width
        );
    }
    println!("Track metadata source: Spotify.");
    Ok(())
}

async fn play(
    authenticator: &Authenticator,
    soloist: &SoloistConfig,
    playlist: &str,
    once: bool,
    max_tracks: Option<usize>,
    seed: Option<u64>,
    sync_interval: Duration,
) -> Result<()> {
    let (mut sync, loaded) =
        PlaylistSync::initialize(authenticator.clone(), playlist, sync_interval).await?;
    print_playlist_summary(&loaded);
    if loaded.tracks.is_empty() {
        return Err(anyhow!(
            "Playlist {} contains no regular Spotify tracks to play.",
            loaded.playlist_id
        ));
    }
    println!(
        "Playlist snapshot: {} (live sync checks every {} second(s) and on every track change).",
        sync.snapshot_id(),
        sync.poll_interval().as_secs()
    );
    let limit = if once {
        RunLimit::Once
    } else if let Some(max_tracks) = max_tracks {
        RunLimit::Attempts(max_tracks)
    } else {
        RunLimit::Unlimited
    };

    let mut backend = SoloistBackend::connect(soloist.clone())
        .await
        .context("Could not start Spotify Soloist playback.")?;

    let mut rng = match seed {
        Some(seed) => StdRng::seed_from_u64(seed),
        None => StdRng::from_entropy(),
    };
    let mut queue = ShuffledQueue::new(loaded.tracks, &mut rng);

    println!("Connected to Spotify Soloist. Starting shuffled playback.");
    match limit {
        RunLimit::Attempts(attempts) => {
            println!("Playing {attempts} track attempt(s), then stopping.");
        }
        RunLimit::Once => println!("Playing one complete shuffled pass, then stopping."),
        RunLimit::Unlimited => println!("Press Ctrl+C to stop playback."),
    }
    println!();
    let _ = std::io::stdout().flush();

    let stats: PlaybackStats = if matches!(limit, RunLimit::Unlimited) {
        tokio::select! {
            result = run_playback(&mut queue, &mut backend, &mut rng, Some(&mut sync), limit) => result?,
            signal = tokio::signal::ctrl_c() => {
                signal.context("Could not listen for Ctrl+C")?;
                println!();
                println!("Stopping playback.");
                return Ok(());
            }
        }
    } else {
        run_playback(&mut queue, &mut backend, &mut rng, Some(&mut sync), limit).await?
    };

    print_playback_summary(&stats);
    if let Some(error) = no_track_played_error(&stats) {
        return Err(error);
    }
    Ok(())
}

async fn pair(soloist: &SoloistConfig) -> Result<()> {
    println!("Starting Spotify Soloist pairing.");
    println!(
        "In the Spotify app, open the device picker, select 'OxyTune', and start a track once."
    );
    println!("Waiting for Spotify to confirm the pairing...");
    let _backend = SoloistBackend::connect(soloist.clone())
        .await
        .context("Could not pair Spotify Soloist.")?;
    println!("Spotify Soloist is paired. The pairing session is saved for later launches.");
    Ok(())
}

fn print_playlist_summary(loaded: &PlaylistLoad) {
    println!(
        "Playlist {}: loaded {} regular track(s) from {} page(s); {} non-track entry/entries skipped.",
        loaded.playlist_id, loaded.tracks.len(), loaded.pages_fetched, loaded.skipped_items
    );
}

fn print_playback_summary(stats: &PlaybackStats) {
    println!();
    println!(
        "Playback finished: {} track(s) finished, {} unavailable and skipped, {} attempted.",
        stats.finished, stats.unavailable, stats.attempted
    );
    println!("Track metadata source: Spotify.");
}

fn no_track_played_error(stats: &PlaybackStats) -> Option<anyhow::Error> {
    if stats.attempted > 0 && stats.finished == 0 && stats.unavailable > 0 {
        Some(anyhow!(
            "No track could be played: {} track(s) were reported unavailable. Run again with `-v`, inspect Spotify Soloist's log file, and check that the tracks are available in this account's market and that Soloist is logged in.",
            stats.unavailable
        ))
    } else {
        None
    }
}

fn format_duration(duration_ms: u64) -> String {
    let total_seconds = duration_ms / 1000;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn log_filter(verbosity: u8) -> &'static str {
    match verbosity {
        0 => "warn,oxytune_core=info,oxytune_cli=info",
        1 => "warn,oxytune_core=debug,oxytune_cli=debug",
        _ => "warn,oxytune_core=trace,oxytune_cli=trace",
    }
}

fn init_logging(verbosity: u8) {
    // Keep third-party targets at WARN or above. Some Spotify HTTP libraries
    // log request headers (including Authorization) at INFO/DEBUG, so a global
    // `info` or `debug` directive would expose bearer tokens in logs.
    let filter = EnvFilter::new(log_filter(verbosity));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .without_time()
        .with_writer(std::io::stderr)
        .try_init();
}

fn report_error(error: &anyhow::Error) {
    eprintln!("Error: {error:#}");

    if let Some(auth_error) = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<AuthError>())
    {
        match auth_error {
            AuthError::NotAuthenticated => {
                eprintln!("Hint: Run `oxytune login` to sign in with Spotify.");
            }
            AuthError::ReauthenticationRequired
            | AuthError::ClientIdMismatch
            | AuthError::MissingScopes { .. }
            | AuthError::InvalidCache { .. } => {
                eprintln!("Hint: Run `oxytune login --force` to sign in again.");
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxytune_core::playlist::PlaylistError;

    #[test]
    fn auth_errors_are_found_below_playlist_errors() {
        let error = anyhow::Error::new(PlaylistError::Auth(AuthError::NotAuthenticated));
        assert!(
            error
                .chain()
                .any(|cause| cause.downcast_ref::<AuthError>().is_some()),
            "error chain should expose the inner AuthError"
        );
    }

    #[test]
    fn clap_parses_play_options_and_playlist() {
        let cli = Cli::try_parse_from([
            "oxytune",
            "play",
            "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M",
            "--once",
            "--seed",
            "42",
            "--client-id",
            "demo-client",
            "--soloist-bin",
            "C:\\tools\\soloist.exe",
        ])
        .unwrap();
        match cli.command {
            Command::Play {
                playlist,
                once,
                max_tracks,
                seed,
                sync_interval,
            } => {
                assert_eq!(playlist, "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M");
                assert!(once);
                assert_eq!(max_tracks, None);
                assert_eq!(seed, Some(42));
                assert_eq!(sync_interval, 90);
            }
            _ => panic!("expected play command"),
        }
        assert_eq!(cli.client_id.as_deref(), Some("demo-client"));
        assert_eq!(
            cli.soloist_bin.as_deref(),
            Some(std::path::Path::new("C:\\tools\\soloist.exe"))
        );
    }

    #[test]
    fn clap_parses_pair_command() {
        let cli = Cli::try_parse_from(["oxytune", "pair"]).unwrap();
        assert!(matches!(cli.command, Command::Pair));
    }

    #[test]
    fn clap_parses_playlists_json() {
        let cli = Cli::try_parse_from(["oxytune", "playlists", "--json"]).unwrap();
        assert!(matches!(cli.command, Command::Playlists { json: true }));
    }

    #[test]
    fn once_and_max_tracks_are_mutually_exclusive() {
        let result = Cli::try_parse_from(["oxytune", "play", "abc", "--once", "--max-tracks", "2"]);
        assert!(result.is_err());
    }

    #[test]
    fn zero_max_tracks_is_rejected() {
        let result = Cli::try_parse_from(["oxytune", "play", "abc", "--max-tracks", "0"]);
        assert!(result.is_err());
    }

    #[test]
    fn sync_interval_accepts_only_a_positive_bounded_number_of_seconds() {
        let cli = Cli::try_parse_from(["oxytune", "play", "abc", "--sync-interval", "30"]).unwrap();
        match cli.command {
            Command::Play { sync_interval, .. } => assert_eq!(sync_interval, 30),
            _ => panic!("expected play command"),
        }
        for invalid in ["0", "3601", "-1", "not-a-number"] {
            let result =
                Cli::try_parse_from(["oxytune", "play", "abc", "--sync-interval", invalid]);
            assert!(
                result.is_err(),
                "sync interval {invalid} should be rejected"
            );
        }
    }

    #[test]
    fn durations_are_formatted_as_clock_values() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(59_999), "0:59");
        assert_eq!(format_duration(60_000), "1:00");
        assert_eq!(format_duration(3_723_000), "1:02:03");
    }

    #[test]
    fn log_filters_never_enable_third_party_http_info_or_debug_logs() {
        for verbosity in 0..=2 {
            let filter = log_filter(verbosity);
            let directives: Vec<&str> = filter.split(',').collect();
            assert_eq!(directives[0], "warn", "{filter}");
            for directive in directives {
                let Some((target, _level)) = directive.split_once('=') else {
                    assert_eq!(directive, "warn", "{filter}");
                    continue;
                };
                assert!(
                    target.starts_with("oxytune_"),
                    "unexpected target in {filter}: {directive}"
                );
            }
        }
    }

    #[test]
    fn all_unavailable_attempts_produce_an_actionable_error() {
        let stats = PlaybackStats {
            attempted: 1,
            finished: 0,
            unavailable: 1,
        };
        let error = no_track_played_error(&stats).expect("all-unavailable run should fail");
        let message = error.to_string();
        assert!(message.contains("No track could be played"), "{message}");
        assert!(message.contains("Spotify Soloist"), "{message}");

        assert!(no_track_played_error(&PlaybackStats::default()).is_none());
        assert!(no_track_played_error(&PlaybackStats {
            attempted: 2,
            finished: 1,
            unavailable: 1,
        })
        .is_none());
    }
}
