# OxyTune

> **WINDOWS 11 IS REQUIRED, AND SPOTIFY PREMIUM TO PLAY SPOTIFY.**
>
> Local files need no Spotify setup. For Spotify you also need a Spotify account, an internet connection, and a Spotify Developer Dashboard app. The installer helps you create the app.

OxyTune is a desktop player for Spotify playlists and for the [audio files on your computer](#local-files). You can choose a playlist from your Spotify library in Settings, switch to another one later, and play it in shuffle mode or in playlist order. The queue updates when the playlist changes, and the app stays in the Windows system tray while it plays. A command-line client is included as well.

## Preview

![OxyTune desktop player shown with demo track data](docs/preview.png)

This is the current OxyTune window, shown with demo data. The borderless player and the rest of the interface follow the colour palette taken from the cover. The integrated title bar takes a matching tone for each view: Settings, Up next, Search, the sleep timer and the playlist picker each tint it differently, then it returns to the cover atmosphere on the player. The approved **Inner Wave** mark, Fluent version, is shared by the header, the tray and the application icon; see [`assets/brand/README.md`](assets/brand/README.md) for the asset rules and regeneration command.

## Installation

### Option 1: Standard Windows installer (recommended)

Download `OxyTune-Setup-0.3.5.exe` from the [v0.3.5 release](https://github.com/Anarchiejs/OxyTune/releases/tag/v0.3.5) and run it.

The setup wizard lets you choose the install folder, install for all users or only for you, and accept the MIT license. It creates OxyTune shortcuts on the Desktop and in the Start Menu. At the end, keep **Run OxyTune setup now** checked. A PowerShell window opens and guides you through the Spotify Developer Dashboard, the Soloist API key, Client ID, browser sign-in, playlist list, and Soloist pairing. After sign-in it reads the playlists from the connected account and continues automatically; you choose the playlist inside OxyTune on first launch. You can reopen this setup later from the **OxyTune Setup** Start Menu shortcut.

The installer downloads Spotify Soloist from Spotify's official server during installation. It does not include or redistribute the Soloist binary.

### Option 2: Install from the source code

Copy the project to your PC, open a terminal in the project folder, and run:

**Windows (PowerShell):**

```powershell
.\install.cmd
```

You can also double-click `install.cmd` in File Explorer.

This single command starts the interactive installer. It installs the required tools and Rust, downloads Spotify Soloist, opens the Spotify Developer Dashboard pages, and asks for the few values it needs. Then it builds OxyTune and opens the app. Answer its questions with `Y` or `N` and keep the terminal open while it runs.

The first installation can take several minutes. On Windows, accept permission prompts for the dependency installers. If Python is missing, `install.cmd` installs it through winget first.

The source installer also includes an `install.sh` launcher for macOS and Linux. Only the Windows 11 desktop app is supported.

## After installation

OxyTune opens automatically when the installer finishes. On the first launch after setup, a short welcome tour highlights the header controls. Continue through it or choose **Skip tour**, then pick your playlist from the connected account. The tour is not shown again, and the playlist can be changed later in Settings. OxyTune then runs in the system tray, so click the tray icon to show the player again. Use the header buttons for shuffle, search, Up next, the sleep timer, and Settings.

With the standard installer, launch OxyTune from the Desktop or Start Menu. With the source installation, open `target\release` in the project folder and double-click `OxyTune.exe`.

---

The rest of this document covers features, manual setup, and implementation details for developers.

## Features

- **Two music sources:** at launch OxyTune asks whether to play Spotify or [local files](#local-files). Nothing is started before you answer, and Soloist never runs while local files play. **Remember my choice** skips the question; Settings changes it back.
- **Web API authorization:** OAuth 2.0 Authorization Code with PKCE for Spotify's Web API, using the single `playlist-read-private` scope. No Client Secret is needed or stored.
- **Playlist loading:** follows every Spotify `next` page offset and reads up to 100 playlist items per request. Regular tracks become playback entries; episodes, local files, and unknown item types are skipped.
- **Live sync:** checks the playlist's `snapshot_id` on every track change and every 90 seconds during playback. Changes are merged into the remaining queue without restarting the current track. The check runs in the background, so a slow network, a token refresh, or a rate-limit wait never delays playback control.
- **Shuffle and playlist order:** shuffle mode keeps actual history for Previous and Next; ordered mode follows the playlist circularly. The mode can be switched without stopping the current track.
- **Up next:** shows the current track and the future queue in actual play order. Rows can be played now, moved to Next, or moved up and down.
- **Playlist search:** filters the current playlist in memory by title, artist, or album. Results can be played now or queued next.
- **Sleep timer:** pauses after a wall-clock duration or a number of track boundaries. The timer keeps running while the window is closed.
- **Playlist picker:** lists the signed-in account's playlists on demand, with search, lazy cover thumbnails, and the reported item count.
- **Spotify on your phone:** pick a track on your phone with the **OxyTune** device selected and OxyTune plays and shows it, labeled *from your Spotify app*. Tracks you add to the queue on your phone play next and appear under **From Spotify** in Up next; once they are done, OxyTune continues your playlist. Moving playback to another device simply pauses OxyTune; press Play to take it back. When you switch to another playlist, everything already waiting in Spotify's queue is dropped from OxyTune's point of view: it is neither shown nor played, so the old playlist never mixes into the new one.
- **Desktop integrations:** a tray icon that shows the paused state and the current track in its tooltip, a tray menu with playback, shuffle, and sleep-timer controls, Previous/Play/Next buttons in the taskbar thumbnail, track progress on the taskbar button, optional window on launch, global shortcuts, Windows media controls, track notifications, launch at login, resume, remembered volume, and a cover-derived color palette.
- **Animated interface:** covers slide in the direction of Next or Previous, the paused cover recedes and springs back, the play button morphs between play and pause, a blurred copy of the cover and four drifting colour fields tint the window, long titles scroll, panels grow out of their header buttons, lists show skeleton rows while they load, and an immersive view shows a larger cover. Keyboard keys work inside the window. All of this exists only while the window is open, and Windows' "reduce animations" setting is respected.
- **Caches:** Web API tokens, desktop settings, a small playback session, diagnostic logs, and cover-art files. Playlist metadata stays in memory.

## Manual prerequisites

The installers above handle most of this setup automatically. For a manual installation or development work, you need:

- **Windows 11** for the desktop app. The Rust core and CLI may work on other platforms, but other desktop platforms are not tested.
- **Rust 1.92 or newer** with Cargo. On Linux, also the ALSA development files (`libasound2-dev`). The CLI also needs a working audio output device.
- **Spotify Premium:** the Developer Dashboard app owner needs Premium, and Soloist playback requires Premium. The account creating the Soloist API key must have Premium too.
- **A Spotify Developer Dashboard app** with its Client ID.
- **Official Spotify Soloist**, downloaded and configured separately as described below.

## Spotify setup

### Create and configure the developer app

1. Open the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard), create an app, and copy its **Client ID**. A Client Secret is not used.
2. Add this exact redirect URI in the app's settings:

   ```text
   http://127.0.0.1:8888/callback
   ```

3. If the Dashboard shows an **App scopes** setting, allow `playlist-read-private`.
4. Check the app's **Web API tier** on the Dashboard overview. OxyTune assumes the **Personal** tier. A Client ID alone does not identify the tier.
5. Sign in with the Spotify account that can access the playlist you want to play.

Personal apps are for personal, non-commercial use and may include the owner plus up to five users listed under **User Management**. Available endpoints, fields, and quotas depend on the tier and may change. If you need commercial use or a wider audience, see [Spotify's business access page](https://developer.spotify.com/business/apply).

OxyTune uses four Personal Web API operations: `GET /playlists/{playlist_id}/items` (`get-playlists-items`) with `limit=100` and `offset`, `GET /playlists/{playlist_id}` (`get-playlist`) restricted to `fields=snapshot_id` for snapshot checks, `GET /me/playlists` for the playlist picker, and `GET /tracks/{id}` (`get-track`) on demand when a track started from another Spotify app lacks artists or duration. The `get-track` result is display-only and kept in memory. OAuth token calls go to Spotify's accounts service. Playback is delegated to official Soloist, not to another Web API endpoint.

### Install and configure Spotify Soloist

OxyTune does not redistribute Soloist. Download it from the official [Spotify Soloist documentation](https://developer.spotify.com/personal/documentation/soloist) or the [downloads and updates page](https://developer.spotify.com/personal/documentation/soloist/reference/downloads-and-updates). OxyTune was tested with Soloist `2.0.0.39`. Each Soloist build stops working 90 days after its build date; see [Renew Spotify Soloist](#renew-spotify-soloist).

1. Extract the Windows x86_64 archive, for example to `%LOCALAPPDATA%\OxyTune\soloist\soloist.exe`, and check it:

   ```powershell
   $soloist = "$env:LOCALAPPDATA\OxyTune\soloist\soloist.exe"
   & $soloist --version
   ```

2. In the Developer Dashboard, open **Spotify Soloist API Key** at <https://developer.spotify.com/dashboard/soloist> and generate or copy your personal API key. Treat it as a secret: never commit it, pass it as a command-line argument, or include it in screenshots, logs, or chat.
3. Store the API key with Soloist's own command. It reads the secret from standard input:

   ```powershell
   $dataDir = "$env:APPDATA\OxyTune\soloist-data"
   New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
   # Copy the key from the Dashboard first, then run:
   $key = (Get-Clipboard -Raw).Trim()
   $key | & $soloist setup-api-key --data-dir $dataDir
   Remove-Variable key
   Set-Clipboard -Value ' '
   ```

4. Point OxyTune at the executable, either with an environment variable or with `settings.json` in the desktop app:

   ```powershell
   $env:OXYTUNE_SOLOIST_BIN = $soloist
   ```

5. Pair Soloist once. Run `cargo run --release --locked -- pair` while the Spotify app is running on the same local network. OxyTune starts Soloist and waits up to five minutes. In Spotify's device picker select **OxyTune** and start playback once. Soloist stores the paired session in `%APPDATA%\OxyTune\soloist-data` and restores it automatically on later starts. Pairing is per Soloist data directory.

### Renew Spotify Soloist

Spotify makes each Soloist build stop working 90 days after its build date. An expired build exits with code 10, and OxyTune then says that Soloist has expired. Renewing replaces only the Soloist program. Your API key, pairing, sign-in, and settings are kept.

During the last seven days before the expiry, OxyTune shows a warning each time its window opens and one Windows notification per launch (when **Track notifications** is on). It never downloads Soloist by itself.

- **Installed copy (Windows):** open **Renew Spotify Soloist** from the OxyTune folder in the Start menu. Running a newer OxyTune Setup over the existing installation also installs the current Soloist.
- **Source checkout:** run `python install.py --renew-soloist` (`python3` on macOS and Linux).

Then press **Retry** in OxyTune, or restart it. Both ways download the current build from Spotify's server, only when you run them, and replace the Soloist executable named in OxyTune's settings. The old program stays in place if the new one does not start or has itself expired. The Windows Setup and Start menu command also require a valid Authenticode signature from Spotify AB. If OxyTune was installed for all users, run the newer Setup instead, because the Start menu command cannot write to the installation folder.

## Quick start with the CLI

Run these commands from the repository root in PowerShell:

```powershell
$env:OXYTUNE_CLIENT_ID = "paste-your-client-id-here"
$env:OXYTUNE_SOLOIST_BIN = "$env:LOCALAPPDATA\OxyTune\soloist\soloist.exe"

cargo run --release --locked -- login
cargo run --release --locked -- pair

cargo run --release --locked -- tracks "PLAYLIST_ID_OR_URL"
cargo run --release --locked -- play "PLAYLIST_ID_OR_URL" --max-tracks 2
```

During the first `pair`, select **OxyTune** in Spotify's device picker and start playback once. After pairing, `--max-tracks 2` plays two complete tracks and exits.

To play indefinitely and stop with `Ctrl+C`:

```powershell
cargo run --release --locked -- play "PLAYLIST_ID_OR_URL"
```

To play one complete shuffled pass of the active playlist:

```powershell
cargo run --release --locked -- play "PLAYLIST_ID_OR_URL" --once
```

Or build once and invoke the executable directly:

```powershell
cargo build --release --locked
.\target\release\oxytune-cli.exe login
.\target\release\oxytune-cli.exe tracks "PLAYLIST_ID_OR_URL"
.\target\release\oxytune-cli.exe play "PLAYLIST_ID_OR_URL"
```

The playlist argument accepts a raw ID such as `3cEYpjA9oz9GiPac4AsH4n`, a URI such as `spotify:playlist:3cEYpjA9oz9GiPac4AsH4n`, or an `https://open.spotify.com/playlist/...` URL, including `?si=...` and `/intl-xx/` forms.

## Desktop app

The desktop app is a Tauri v2 application. It shares the Web API token cache and Soloist pairing with the CLI. Create the token with `oxytune-cli login` first if needed. The Cargo CLI binary is `oxytune-cli.exe` so it can sit beside `OxyTune.exe` on Windows; the installer still places the CLI at `cli\oxytune.exe`.

Build and launch the release executable:

```powershell
cargo build --release -p oxytune-app --locked
.\target\release\OxyTune.exe
```

The executable is named `OxyTune.exe` with a capital O and T, while the Cargo package remains `oxytune-app`. It is a Windows GUI-subsystem program, so it does not open a console window. The normal launch starts in the tray with no visible window; use the tray icon, launch with `--show-window`, or enable **Open window on launch** to show the player. On an unconfigured first run with no playlist yet, OxyTune opens the window automatically for the welcome tour and playlist choice.

`OxyTune.exe` embeds the HTML, CSS, and JavaScript assets from `src/`. It still needs the external official Soloist binary and the per-user configuration and cache directories.

To build the single-file Windows installer, install Inno Setup 6 and run:

```powershell
.\scripts\build-installer.ps1
```

The output is `dist\OxyTune-Setup-0.3.5.exe`. The script stages `OxyTune.exe` and `oxytune-cli.exe` from `target\release`. The installed CLI is placed in `cli\oxytune.exe`.

### Configuration

The desktop app stores its settings in `<config>/settings.json`. Missing fields keep their defaults, and environment variables override file values when settings are loaded:

| Variable | Purpose |
| --- | --- |
| `OXYTUNE_CLIENT_ID` | Spotify Developer Dashboard Client ID |
| `OXYTUNE_REDIRECT_URI` | Registered OAuth loopback redirect URI |
| `OXYTUNE_PLAYLIST` | Playlist ID, URI, or URL |
| `OXYTUNE_SOLOIST_BIN` | Path to the official Soloist executable |
| `OXYTUNE_SYNC_INTERVAL` | Snapshot polling interval in seconds |
| `OXYTUNE_CONFIG_DIR` | OxyTune config directory |

A typical `settings.json` looks like this:

```json
{
  "clientId": "your-spotify-client-id",
  "redirectUri": "http://127.0.0.1:8888/callback",
  "playlist": "PLAYLIST_ID_OR_URL",
  "soloistBin": "C:\\Users\\you\\AppData\\Local\\OxyTune\\soloist\\soloist.exe",
  "pollIntervalSecs": 90,
  "resumeOnLaunch": true,
  "rememberVolume": true,
  "shuffleEnabled": true,
  "globalShortcutsEnabled": true,
  "notificationsEnabled": true,
  "launchAtLogin": false,
  "openWindowOnLaunch": false,
  "onboardingCompleted": true,
  "windowMaterial": "solid",
  "audioQuality": "auto",
  "musicSource": "spotify",
  "askSourceOnLaunch": true,
  "localFolder": ""
}
```

If no Soloist path is configured, OxyTune uses `%LOCALAPPDATA%\OxyTune\soloist\soloist.exe`. The path must be absolute and name an existing `soloist.exe` or `soloist` file. The Web API token cache is the shared CLI `token.json`. `musicSource` is `spotify` or `local`; with `askSourceOnLaunch`, OxyTune opens its window and asks. If the saved source cannot be used, for example because the Client ID is missing, it asks too. If the connection is configured but the playlist is still empty, the engine enters a setup state and the window shows the first-run flow. The desktop app does not open a browser for login; run `oxytune-cli login` to authorize the Web API. If engine startup fails, the window shows the error with **Retry** and **Settings** buttons.

The in-app Settings panel edits the playlist, Client ID, redirect URI, Soloist path, sync interval, resume, remembered volume, notifications, open-window behavior, launch at login, global shortcuts, and the window material (`solid`, `mica`, or `acrylic`; unknown values fall back to `solid`). Mica and Acrylic need a transparent window, so switching from Solid takes effect the next time the window opens; switching between materials or back to Solid applies at once. Validation errors appear inline. Playlist, connection, and Soloist path changes reload the engine without restarting a compatible Soloist: a new playlist starts playing right away if music was playing (otherwise it waits paused), and the same playlist resumes the current track. Sync interval and remembered volume apply live; resume on launch takes effect at the next launch. Shortcut, notification, and autostart toggles apply without interrupting playback.

### Window, tray, and playback behavior

- The tray menu shows the current track, then Play or Pause, Next, Previous, a Shuffle check item, a Sleep Timer submenu (15, 30, 45 minutes, 1 hour, after this track, turn off), Open, and Quit. The tray tooltip shows the track and whether it is paused, and the icon gets a small pause badge while paused. These update only when the engine state changes; nothing polls while the window is closed. Left-clicking the tray icon or launching OxyTune a second time opens or focuses the existing window.
- While the window is open, its taskbar thumbnail has Previous, Play/Pause, and Next buttons, and the taskbar button shows the track progress (green while playing, yellow while paused). Both disappear with the window.
- Keys inside the window: Space or K play/pause, Left/Right seek 5 seconds (15 with Shift), Ctrl+Left/Right previous/next, Up/Down volume, M mute, S shuffle, `/` or Ctrl+F search, Q Up next, T sleep timer, F immersive view, Ctrl+, Settings, and Esc to go back. They are ignored while typing, while a panel is open, and while the start or error overlay is shown.
- Closing the window destroys the webview while the tray process, Soloist, shortcuts, media controls, notifications, and playback continue. Quit saves the session, pauses playback, stops Soloist, and exits.
- Startup prepares a track in the configured mode and stays paused. With Resume on, the saved track, position, and playing state are restored. Remember volume restores the saved output level; without it, startup volume is 40.
- Shuffle mode walks pre-shuffled cycles. Previous uses actual play history, puts the current track back at the front of the upcoming order, and Next replays that path without reshuffling. A new cycle never starts with the last played URI when at least two distinct URIs exist.
- Ordered mode follows playlist order circularly, including duplicate positions. Switching shuffle off keeps the current track and playback position, then rebuilds upcoming in playlist order. Switching shuffle on starts a fresh shuffled cycle anchored at the current track.
- Upcoming queues, manual reordering, search history, and sleep timers are in memory only. A reload or restart starts a fresh queue from the saved current track when Resume is enabled.
- Sleep timers can pause after 15, 30, 45, or 60 minutes, a custom 1 to 1440 minutes, or 1 to 99 track boundaries. Duration uses wall-clock time even when paused. Track timers count the current track as the first and decrement on natural advances or manual Next, not on Previous, seek, mode changes, or direct jumps.
- The playlist picker calls `GET /me/playlists` with the existing `playlist-read-private` scope. It follows `next` pages of up to 50 items, loads on demand, marks the current playlist, and fills the selected ID into Settings without applying it until Save. Thumbnails are lazily loaded by the WebView with an initial-letter fallback.
- First-run onboarding uses the same account playlist list fetched with `GET /me/playlists`; no playlist metadata is persisted. A small four-step spotlight tour covers the header buttons (Shuffle, Search and Up next, Sleep timer, Settings) with Continue and Skip tour. Completing or skipping it saves `onboardingCompleted`; choosing a playlist saves it, starts the engine, and makes later launches open directly into the player. If the app closes before a playlist is chosen, the next launch skips the tour and returns straight to the picker. A manual playlist link field remains available as a fallback.

### Global shortcuts and system integration

- Global shortcuts are fixed: `Ctrl+Alt+Shift+Space` toggles Play/Pause, `Ctrl+Alt+Left` goes to Previous, `Ctrl+Alt+Right` goes to Next, and `Ctrl+Alt+Shift+S` toggles shuffle and persists the setting.
- Global shortcuts are registered from Rust through `tauri-plugin-global-shortcut`. A registration conflict is shown in Settings and the previous set is restored.
- Windows media keys and the system media overlay use `souvlaki` and System Media Transport Controls. A hidden top-level window anchors the controls while the webview is closed. Supported actions include play, pause, toggle, next, previous, stop, seek, volume, raise, and quit.
- Track notifications are native Windows notifications, shown only when notifications are enabled and a different track reaches the playing state. They are not sent for initial preparation or pause/resume.
- Launch at login is off by default and managed through the current user's Windows `Run` registry value.

## Commands

```text
oxytune [GLOBAL OPTIONS] login [--force] [--no-browser]
oxytune [GLOBAL OPTIONS] playlists [--json]
oxytune [GLOBAL OPTIONS] tracks <PLAYLIST>
oxytune [GLOBAL OPTIONS] play <PLAYLIST> [--once | --max-tracks <N>] [--seed <SEED>] [--sync-interval <SECONDS>]
oxytune [GLOBAL OPTIONS] pair
```

| Command | Behavior |
| --- | --- |
| `login` | Uses a valid cached Web API token if possible. Otherwise starts PKCE sign-in, prints the authorization URL, opens the browser unless `--no-browser` is given, waits for the loopback callback, exchanges the code, and saves the token. `--force` starts a new sign-in even when a cached token is usable. |
| `playlists [--json]` | Lists every playlist in the signed-in account's Spotify library using `GET /me/playlists`, following pagination. `--json` prints one compact JSON array so the installers can read the count. |
| `tracks <PLAYLIST>` | Loads every page and prints the regular tracks in playlist order. Non-track entries are counted as skipped. |
| `play <PLAYLIST>` | Loads the playlist and its initial snapshot, starts Soloist, shuffles the playlist, and plays it in OxyTune's order. Repeats cycles until `Ctrl+C` by default. `--once` stops after one complete shuffled pass of the active listing. `--max-tracks N` stops after N playback attempts, including unavailable tracks. `--seed N` uses a reproducible shuffle. `--once` and `--max-tracks` cannot be combined. |
| `pair` | Starts Soloist, waits up to five minutes for Spotify Connect pairing, then stops Soloist and exits. Select **OxyTune** in Spotify and start a track once while it waits. |

| Setting | CLI option | Environment variable | Default |
| --- | --- | --- | --- |
| Spotify app Client ID | `--client-id <ID>` | `OXYTUNE_CLIENT_ID` | required |
| OAuth redirect URI | `--redirect-uri <URI>` | `OXYTUNE_REDIRECT_URI` | `http://127.0.0.1:8888/callback` |
| Config directory | `--config-dir <DIR>` | `OXYTUNE_CONFIG_DIR` | per-user OxyTune config directory |
| Soloist executable | `--soloist-bin <PATH>` | `OXYTUNE_SOLOIST_BIN` | `soloist.exe` or `soloist` on `PATH` |
| Sync polling interval | `--sync-interval <SECONDS>` (on `play`, 1 to 3600) | - | 90 seconds |
| Log verbosity | `-v` or `-vv` | - | warnings and OxyTune progress |

`RUST_LOG` is intentionally ignored because a general `info` or `debug` directive would enable token-bearing HTTP request logs from third-party crates. OxyTune prints playlist metadata attribution in the CLI; the desktop interface does not include Spotify branding. Before redistributing the desktop app, review Spotify's current Developer Terms and Design Guidelines.

## Local files

Choose **Local files** at launch, then the folder with your music. OxyTune reads the audio files in it and its subfolders, in folder order, and ignores videos, hidden files, and everything else. No Spotify account, Soloist, or network is needed. Shuffle, search, Up next, the sleep timer, media keys, notifications, resume, and the tray work as with a playlist.

| Formats | Played by |
| --- | --- |
| MP3, MP2, MP1, FLAC, ALAC, AAC (M4A, ADTS), WAV, AIFF, Ogg Vorbis, Opus, CAF, MKA | OxyTune |
| APE (Monkey's Audio), DSD (DSF and uncompressed DFF, converted to PCM) | OxyTune |
| WavPack, WMA, TTA, TAK, Musepack, AC-3, DTS, and other rare formats | Your own [FFmpeg](https://ffmpeg.org), when `ffmpeg` and `ffprobe` are on the `PATH` |

- **Quality:** the bottom of the player shows the file's real format, for example `FLAC · 24-bit · 96 kHz` or `MP3 · 320 kbps · 44.1 kHz` (lossy formats have no bit depth). It describes the file, not the Bluetooth codec of your headphones, which the system chooses.
- **Output:** on Linux the device is opened at the file's sample rate when it accepts it. On Windows and macOS, and for other rates, OxyTune resamples to the device rate. At volume 100 samples are not altered. Multichannel files are mixed to stereo.
- **Gapless:** tracks with the same sample rate follow each other without a gap.
- **Tags and covers:** title, artist, album, and cover come from the file. Without a title tag, the file name is shown.
- **Folder changes:** while music plays, the folder is checked every 90 seconds (Settings > Folder updates) and changes join the queue. To pick up new files at once, also while paused, open **Search music** and press the refresh button in its header. If the folder becomes empty or unreachable, for example an unplugged drive, the current queue is kept.
- **Limits:** DRM-protected files are skipped. HE-AAC needs FFmpeg for its full bandwidth; without it only the AAC-LC part is heard. Folders are read again at each start; nothing is indexed on disk.

## Streaming quality (experimental)

Settings > Audio offers Automatic, Normal, High, Very high, and Lossless, and the bottom of the player shows the quality Spotify Soloist reports. Soloist has no official option for this: OxyTune edits one value in Soloist's device settings before starting it. A Soloist update can break it, and modifying Spotify software may conflict with Spotify's Developer Terms. Lossless also depends on your subscription, market, and the track.

## How OxyTune works

### Authorization and token storage

`oxytune login` creates an authorization URL with the single `playlist-read-private` scope, a PKCE verifier and S256 challenge, a random OAuth `state`, and the configured redirect URI. OxyTune binds the loopback callback listener before opening the browser, validates the callback path and state, and exchanges the code directly with `https://accounts.spotify.com/api/token` using the PKCE verifier. No Client Secret is sent.

`token.json` stores the access token, refresh token, expiry, granted scopes, and owning Client ID. It is written atomically; on Unix the token file and a newly created config directory receive restrictive permissions. Expiring access tokens are refreshed shortly before expiry, refreshes are serialized within the process, and rotated refresh tokens are saved. An explicit `invalid_grant` removes the cache and requires signing in again. A Web API `401` triggers one forced refresh and retry.

On a `429`, OxyTune checks `error.reason`. `QUOTA_EXCEEDED` stops immediately without retrying. Other rate limits wait for `Retry-After` and retry at most three times.

### Playlist loading and sync

`load_playlist` calls `GET /v1/playlists/{id}/items?limit=100&offset=...`, follows the offset in Spotify's `next` URL, and rejects a repeated offset. Tracks retain their playlist order and duplicates remain separate queue positions. Top-level JSON `null` slots and non-track items are skipped.

`PlaylistSync::initialize` requests the snapshot with `fields=snapshot_id` and loads the playlist. The snapshot is kept in memory for the current process. `check_for_update` requests only `snapshot_id`; when it changes, the playlist is reloaded and returned for merging. A quota, revocation, access, missing-playlist, or invalid-reference failure stops further snapshot polling while the existing queue keeps playing. Transient failures are logged and retried at the next interval.

### Queue and sync semantics

In shuffle mode, `ShuffledQueue::sync_playlist` compares track URI multiplicities. New occurrences are inserted at random positions among remaining entries, existing future entries keep their relative order, and removed occurrences disappear from unprotected future entries. The current track and playback history are untouched. When a lookahead is already queued in Soloist, the runtime protects that first remaining entry so it is not skipped.

In ordered mode, sync keeps the current track and rebuilds the future order from the new playlist after that position, keeping a protected Soloist lookahead first. If the current track disappears, it keeps playing while upcoming restarts from the new listing.

The CLI runtime checks for updates on each track change after the first and on its poll timer, without restarting the current track. The desktop actor runs the same queue and sync rules while handling UI commands, Soloist events, snapshot timers, and sleep deadlines. It never waits for the Web API itself: snapshot checks run as background tasks and their result is merged when it arrives (the Soloist lookahead is protected at that moment). While Soloist is the active device, the actor also re-reads Soloist's state every 30 seconds away from track boundaries (local WebSocket only), so a missed event cannot leave a wrong track or status displayed.

### Soloist supervision

`SoloistBackend` starts the official executable with `--device-name OxyTune`, the configured data and cache directories, `--cache-size 256` (Soloist's own default cache is unlimited), and `--ws 127.0.0.1:0`. It redirects Soloist output to `<config>/soloist-cache/soloist.log` and supervises the child process with `kill_on_drop(true)`. OxyTune refuses to attach to an already reachable Soloist instance using the same data directory.

`connect` does not activate the device or change shuffle/repeat, because another Spotify app may be the active device. The CLI configures explicit queue control on its first `start_track`. The desktop engine activates Soloist on explicit playback and disables shuffle/repeat after its own start is confirmed. Playback then sends `play` for the selected track and preloads OxyTune's next track with `add_to_queue`. A track ends when Soloist reports the following item or playback becomes idle. If Soloist started an unexpected item, OxyTune corrects the queue. At the final track of a limited run the backend pauses Soloist and stops the supervised process.

An error event or a 10-second start timeout marks a track unavailable. Soloist may accept an unplayable URI without emitting `track_changed`; the next start stops that process and launches a fresh one with the same stored session before trying the next queue entry. The local WebSocket API is bound to loopback only.

## Data files and privacy

OxyTune uses these files under its config directory (by default `%APPDATA%\OxyTune` on Windows, `$XDG_CONFIG_HOME/OxyTune` or `~/.config/OxyTune` on Linux, and `~/Library/Application Support/OxyTune` on macOS):

| File or directory | Contents |
| --- | --- |
| `token.json` | Web API access and refresh tokens. On Windows the file is protected with DPAPI. Delete it to sign out locally. |
| `settings.json` | Desktop configuration. Contains no token or Soloist API key. |
| `playback-state.json` | Small resume state: last track URI, approximate position, playing flag, and optional remembered volume. Delete it to forget the saved playback session. |
| `playback-state-local.json` | The same for local files; the track is stored as its path inside the music folder. |
| `covers/` | Derived cover-art cache keyed by SHA-256 of the image URL, or of the audio file for embedded covers. Safe to delete. |
| `logs/oxytune.log` | Desktop diagnostics. Appended across runs; never contains tokens or API keys. |
| `soloist-data/` | Managed by Soloist: API key, paired Connect session, and settings. Treat it as sensitive. |
| `soloist-cache/` | Soloist's volatile cache (limited to 256 MB) and its own log. |

`OXYTUNE_CONFIG_DIR` or `--config-dir` changes the base directory. On Windows the files inherit the user's profile ACLs. On Unix, newly created token files use mode `0600` and a new config directory uses `0700`.

Playlist and track metadata stay in memory for the current process. The only persisted media files are cover-art files derived for display. OxyTune sends no telemetry and does not use Spotify content to train or feed an AI or machine-learning model. Network calls go to Spotify's accounts and Web API services from OxyTune and to Spotify playback services from official Soloist.

Do not share `token.json`, `soloist-data`, `soloist-cache`, or logs. To reset authorization locally, delete `token.json`; to remove Soloist state too, delete `soloist-data` and `soloist-cache`. Revoke the developer app at <https://www.spotify.com/account/apps/> and rotate the Soloist API key in the Dashboard when needed.

## Repository layout

```text
Cargo.toml, Cargo.lock          Workspace manifest and pinned dependency graph
crates/oxytune-core/            Shared auth, playlist, queue, playback, and Soloist code
crates/oxytune-cli/             `oxytune` command-line client and smoke tests
crates/oxytune-core/src/local/  Local files: folder reading, decoding, audio output
src/                            Desktop HTML, CSS, and JavaScript (no bundler)
src-tauri/                      Tauri v2 desktop shell, commands, settings, and icons
src-tauri/src/main.rs           Window, commands, shortcuts, notifications, event bridge
src-tauri/src/tray.rs           Tray icon, tooltip, and menu
src-tauri/src/taskbar.rs        Taskbar thumbnail buttons and progress (window only)
src-tauri/src/settings.rs       Persisted settings and engine initialization
src-tauri/src/media.rs          OS media-key integration
src-tauri/src/covers.rs          Cover-art cache
assets/brand/                    Approved brand masters and usage notes
.editorconfig                   Shared editor defaults
.gitattributes                  Line-ending and binary-file rules
.gitignore                      Ignored build output, secrets, runtime data, and tooling state
install.py                      Cross-platform interactive installer
install.cmd                     Windows installer launcher
install.sh                      macOS and Linux installer launcher
installer/OxyTune.iss           Inno Setup script for the Windows installer
installer/finish-setup.ps1      First-run Spotify, Soloist, and pairing guide
scripts/build-installer.ps1     Builds the release binaries and setup executable
scripts/build-brand-assets.py    Generates the brand SVGs, PNG/ICO icons, and tray bitmaps
docs/preview.png                Preview of the desktop player window
```

Generated output such as `target/` and `src-tauri/gen/` is ignored, as are local environment files, OxyTune runtime data, and editor state.

## Development and tests

Run the test suite, lint check, and formatting check from the repository root:

```powershell
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all -- --check
python -m unittest discover -s tests
```

The tests use local mock HTTP servers, synthetic fixtures, paused Tokio time, and a fake playback backend. They need no Spotify account. Coverage includes PKCE login callbacks, token refresh and rate-limit handling, paginated playlist loading, playlist picker data, shuffle and ordered queues, navigation history, playlist sync merging, the playback runtime, Soloist event parsing, expired Soloist builds and the warning before expiry, Soloist renewal with `install.py`, sleep timers, desktop settings, window-material normalization, tray view/tooltip helpers, taskbar glyph/progress helpers, and cover-cache behavior.

Manual checks on Windows 11 with a real Spotify account and Soloist `2.0.0.39` have covered login, playlist loading, two-track playback with snapshot polling, the desktop controls, tray reopening, window close with continued playback, cover caching, Settings persistence, global-shortcut and media-control registration, notifications, launch at login, playlist selection, shuffle switching, Up next, search, sleep timers, and the open-window option. Hardware media-key presses, physical global-shortcut presses, tray menu clicks, taskbar thumbnail button clicks, and notification toast appearance still need a manual check on the target machine.

## Performance

On one Windows 11 machine with a warm disk cache and 12 logical CPUs, the release desktop engine became ready in a median of about 0.97 seconds after startup overlap work, compared with about 2.07 seconds before. In windowless mode the OxyTune host process used roughly 3 to 4 MB of working set and 9 to 12 MB of private commit after a delayed working-set trim; Soloist accounted for most of the remaining process memory and CPU. These are single-machine samples, not general guarantees. See the constants and comments in `crates/oxytune-core/src/engine.rs` and `src-tauri/src/main.rs` for the startup and trimming behavior.

The release profile keeps `lto = true`, `opt-level = "s"`, `strip = true`, `panic = "abort"`, and `codegen-units = 1` in `Cargo.toml`. The app avoids persistent playlist caches, starts playlist loading and Soloist setup concurrently, and keeps a single shared HTTP client. Soloist is spawned with `DETACHED_PROCESS` so it has no console or `conhost.exe` child. WebView2 child processes exit when the window closes.

## Troubleshooting

### Soloist executable not found or expired

Set `OXYTUNE_SOLOIST_BIN` to the extracted official `soloist.exe`, or pass `--soloist-bin <PATH>`. The executable must be extracted from the archive, not the ZIP itself. If OxyTune says that Soloist has expired, or Soloist exits with code 10, follow [Renew Spotify Soloist](#renew-spotify-soloist).

### Soloist is not logged in or pairing is needed

The API key is valid but no Spotify Connect session is paired. Start `oxytune play` again, open the Spotify app on the same local network, choose **OxyTune** in the device picker, and start playback once. Pairing requires local network discovery; client isolation on corporate or guest Wi-Fi can block it. Pairing is stored per Soloist data directory.

### Playlist changes are not detected

The default check runs every 90 seconds during playback and at each later track change. With `-v`, look for `Playlist snapshot is unchanged`, `Playlist snapshot changed; reloaded the listing`, or `Playlist changed; merged the listing into the remaining queue`. If the log warns `Playlist synchronization stopped; continuing to play the current queue`, the snapshot check stopped after a quota, authorization, access, or missing-playlist error. Fix the cause and start a new playback session. Transient network errors retry at the next interval.

### OAuth, HTTP 403, 404, or 429

- `INVALID_CLIENT: Invalid redirect URI`: register `http://127.0.0.1:8888/callback` exactly. Do not use `localhost` or a mismatched path or port. A different loopback port works with PKCE when the path matches a registered loopback URI and `OXYTUNE_REDIRECT_URI` is updated.
- `OXYTUNE_CLIENT_ID is not set`: set the environment variable in the same terminal or pass `--client-id`.
- `No cached Spotify authorization was found`: run `oxytune-cli login` from a source build, or `cli\oxytune.exe login` from an installed copy. Port 8888 must be free for the loopback callback.
- HTTP 403: check the developer app's User Management allowlist, Premium status of the app owner, the `playlist-read-private` scope, and whether the signed-in account can access the playlist.
- HTTP 404: check the playlist ID. Spotify-owned editorial playlists can return 404 under the Personal API.
- HTTP 429 with `QUOTA_EXCEEDED`: the Personal quota shared by the developer account is exhausted. Wait for the quota window; do not retry automatically.
- Other HTTP 429 responses: OxyTune waits for `Retry-After` (or one second when missing) and retries at most three times.
- `invalid_grant` on refresh: the refresh token expired, was revoked, or rotated. Run `oxytune-cli login --force` from a source build, or `cli\oxytune.exe login --force` from an installed copy.
- `invalid_client`: wrong or revoked Client ID. Fix the configuration and retry.

### Playback stops, stalls, or a track is unavailable

Inspect `%APPDATA%\OxyTune\soloist-cache\soloist.log` and rerun with `-v`. Check that the Windows default output device works and is not muted, that the account still has Premium, and that Soloist is the active device. An error event or roughly 10 seconds without a matching `track_changed` marks a track unavailable; the runtime logs `Track is unavailable; skipping it`, restarts Soloist, and moves on.

A console window should not appear. If it does, make sure you launched the current `OxyTune.exe` from the Start Menu or Desktop shortcut, or `target\release\OxyTune.exe` for a source build. Desktop diagnostics are appended to `%APPDATA%\OxyTune\logs\oxytune.log`.

### Settings, shortcuts, notifications, or resume issues

- A global shortcut conflict is reported in Settings, and the previous shortcut set is restored. Free the conflicting chord in the other application and enable shortcuts again.
- Media keys use Windows System Media Transport Controls and are separate from the global-shortcut toggle.
- If no notification appears, check **Track notifications**, Windows notification permissions, and Focus Assist or Do Not Disturb.
- If launch at login fails, check that the executable path still exists and that policy allows writing `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
- Unexpected startup track or position: delete `%APPDATA%\OxyTune\playback-state.json` while the app is stopped.

## Limitations

- **Soloist is external and expires:** [renew it](#renew-spotify-soloist) at least every 90 days; do not redistribute the binary in this repository.
- **Playlist selection:** you can switch playlists in Settings. Changing the playlist reloads it without restarting Soloist and keeps playing if music was playing. Playlist metadata is kept only in memory.
- **Immediate-queue behavior:** OxyTune queues its next track in Spotify's shared queue only about 15 seconds before the current track ends, and never behind tracks queued from another app. Soloist cannot remove a queued entry: if you skip during those last seconds, the leftover entry is recognized later and either played as the next playlist track or replaced at the boundary (a very short transitional start can occur). The same applies to entries left in the queue when you switch playlists: each one is replaced by the new playlist's next track when Spotify reaches it.
- **Tracks from other Spotify apps:** when Soloist does not report a followed track's artists or duration, OxyTune looks them up once with the Web API `get-track` operation and keeps them only in memory.
- **Resume scope:** only the current track URI, approximate position, playing flag, remembered volume, and shuffle preference persist. Upcoming order, manual queue changes, shuffle history, search state, and sleep timers are in memory only.
- **Platform scope:** the desktop app is validated on Windows 11. The standalone Windows installer is built with Inno Setup by `scripts\build-installer.ps1`; Tauri bundling (`bundle.active` is false) is not used.
- **Sleep timer:** a duration uses wall-clock time; a track timer counts completions and manual Next only. Timers are cleared by restart, Retry, or engine reload.
- **Notifications and media keys:** native notification toast appearance and physical media-key presses depend on Windows settings and hardware and were not covered by automated checks.
- **OxyTune is not affiliated with Spotify.** Spotify, Spotify Soloist, and their names are subject to Spotify's terms.

## Dependencies

The workspace pins its dependencies in `Cargo.toml` and `Cargo.lock`. Main direct crates include `rspotify` 0.16.1, `reqwest` 0.12.28, `tokio` 1.54.2, `tokio-tungstenite` 0.28.0, `rand` 0.8.5, `serde` 1.0.230, `serde_json` 1.0.157, `tracing` 0.1.45, and `url` 2.5.9. Local files use `symphonia` 0.6.1 with `symphonia-opus` 0.1.3, `ape-decoder` 0.3.2, `dsd-file` and `dsd-pcm` 0.1.0 for decoding, `lofty` 0.26.0 for tags, `cpal` 0.18.2 for output, and `rubato` 5.1.1 for resampling; `rfd` 0.18.0 opens the folder picker. FFmpeg is optional and not bundled. The CLI adds `clap` 4.6.10, `anyhow` 1.0.105, and `webbrowser` 1.2.8. The desktop app uses Tauri 2.13.1 with its global-shortcut, notification, single-instance, and autostart plugins, plus `souvlaki` 0.9.3 for Windows media controls. Official Spotify Soloist is an external dependency, not a crate and not bundled.

## License

MIT. See [LICENSE](LICENSE).
