//! Black-box smoke tests for the compiled `oxytune` binary.

use std::process::Command;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_oxytune-cli")
}

#[test]
fn help_lists_the_cli_commands() {
    let output = Command::new(binary())
        .arg("--help")
        .output()
        .expect("run oxytune --help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for command in ["login", "playlists", "tracks", "play", "pair"] {
        assert!(
            stdout.contains(command),
            "missing {command} in help:\n{stdout}"
        );
    }
    assert!(stdout.contains("OXYTUNE_CLIENT_ID"));
    assert!(stdout.contains("Soloist"));
}

#[test]
fn missing_client_id_produces_an_actionable_error() {
    let output = Command::new(binary())
        .args(["tracks", "37i9dQZF1DXcBWIGoYBM5M"])
        .env_remove("OXYTUNE_CLIENT_ID")
        .env_remove("OXYTUNE_REDIRECT_URI")
        .env_remove("OXYTUNE_CONFIG_DIR")
        .output()
        .expect("run oxytune tracks");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("OXYTUNE_CLIENT_ID is not set"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn an_unauthenticated_tracks_command_recommends_login_without_touching_the_network() {
    let config_dir = std::env::temp_dir().join(format!("oxytune-cli-smoke-{}", std::process::id()));
    let output = Command::new(binary())
        .args([
            "tracks",
            "37i9dQZF1DXcBWIGoYBM5M",
            "--client-id",
            "smoke-test-client-id",
            "--config-dir",
            config_dir.to_str().expect("temporary path is UTF-8"),
        ])
        .env_remove("OXYTUNE_CLIENT_ID")
        .env_remove("OXYTUNE_REDIRECT_URI")
        .env_remove("OXYTUNE_CONFIG_DIR")
        .output()
        .expect("run oxytune tracks");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("No cached Spotify authorization"),
        "{stderr}"
    );
    assert!(stderr.contains("oxytune login"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert!(!config_dir.exists(), "reading a cache must not create it");
}
