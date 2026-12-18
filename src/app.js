(() => {
  "use strict";

  const $ = (id) => document.getElementById(id);
  const tauri = window.__TAURI__;
  const invoke = tauri.core.invoke;
  const listen = tauri.event.listen;

  const cover = $("cover");
  const placeholder = $("art-placeholder");
  const progress = $("progress");
  const elapsed = $("elapsed");
  const remaining = $("remaining");
  const volume = $("volume");
  const volumeValue = $("volume-value");
  const playPause = $("play-pause");
  const playIcon = $("play-icon");
  const pauseIcon = $("pause-icon");
  const playSpinner = $("play-spinner");
  const previousButton = $("previous");
  const nextButton = $("next");
  const shuffleToggle = $("shuffle-toggle");
  const searchOpen = $("search-open");
  const queueOpen = $("queue-open");
  const sleepOpen = $("sleep-open");
  const overlay = $("overlay");
  const overlayTitle = $("overlay-title");
  const overlayText = $("overlay-text");
  const retryButton = $("retry");
  const overlaySettings = $("overlay-settings");
  const actionMessage = $("action-message");
  const settingsPanel = $("settings-panel");
  const settingsOpen = $("settings-open");
  const settingsForm = $("settings-form");
  const settingsClose = $("settings-close");
  const settingsCancel = $("settings-cancel");
  const settingsSave = $("settings-save");
  const settingsError = $("settings-error");
  const browsePlaylists = $("browse-playlists");
  const selectedPlaylistLabel = $("selected-playlist-label");
  const playlistPicker = $("playlist-picker");
  const playlistPickerClose = $("playlist-picker-close");
  const playlistPickerRefresh = $("playlist-picker-refresh");
  const playlistPickerSearch = $("playlist-picker-search");
  const playlistPickerStatus = $("playlist-picker-status");
  const playlistPickerError = $("playlist-picker-error");
  const playlistPickerErrorText = $("playlist-picker-error-text");
  const playlistPickerRetry = $("playlist-picker-retry");
  const playlistPickerList = $("playlist-picker-list");
  const queuePanel = $("queue-panel");
  const queueClose = $("queue-close");
  const queueNowTitle = $("queue-now-title");
  const queueNowArtist = $("queue-now-artist");
  const queueCount = $("queue-count");
  const queueStatus = $("queue-status");
  const queueError = $("queue-error");
  const queueList = $("queue-list");
  const searchPanel = $("search-panel");
  const searchClose = $("search-close");
  const playlistSearch = $("playlist-search");
  const searchNotice = $("search-notice");
  const searchStatus = $("search-status");
  const searchError = $("search-error");
  const searchResults = $("search-results");
  const sleepPanel = $("sleep-panel");
  const sleepClose = $("sleep-close");
  const sleepSummary = $("sleep-status");
  const sleepMinutes = $("sleep-minutes");
  const sleepSetMinutes = $("sleep-set-minutes");
  const sleepTracks = $("sleep-tracks");
  const sleepSetTracks = $("sleep-set-tracks");
  const sleepCancel = $("sleep-cancel");
  const sleepError = $("sleep-error");
  const paletteCanvas = $("palette-canvas");
  const paletteContext = paletteCanvas.getContext("2d", { willReadFrequently: true });

  let state = null;
  let scrubbing = false;
  let volumeDragging = false;
  let lastVolume = 40;
  let lastTrackUri = null;
  let coverRequest = 0;
  let actionTimer = 0;
  let settingsShuffleEnabled = true;
  let settingsOpenWindowOnLaunch = false;
  let userPlaylists = [];
  let playlistsLoading = false;
  let upNext = [];
  let queueLoading = false;
  let queueRequest = 0;
  let queueSignature = "";
  let searchTracks = [];
  let searchLoading = false;
  let searchRequest = 0;
  let searchNoticeTimer = 0;

  const DEFAULT_PALETTE = {
    background: "12, 22, 24",
    accent: "73, 211, 170",
  };

  function clamp(value, min, max) {
    return Math.max(min, Math.min(max, value));
  }

  function formatTime(milliseconds) {
    const totalSeconds = Math.max(0, Math.floor(milliseconds / 1000));
    const minutes = Math.floor(totalSeconds / 60);
    const seconds = totalSeconds % 60;
    return `${minutes}:${String(seconds).padStart(2, "0")}`;
  }

  function setFill(input, percent) {
    input.style.setProperty("--fill", `${clamp(percent, 0, 100).toFixed(2)}%`);
  }

  function setHidden(element, hidden) {
    if (hidden) element.setAttribute("hidden", "");
    else element.removeAttribute("hidden");
  }

  function showMessage(message) {
    window.clearTimeout(actionTimer);
    actionMessage.textContent = message;
    actionMessage.hidden = false;
    actionTimer = window.setTimeout(() => {
      actionMessage.hidden = true;
    }, 5000);
  }

  async function command(name, args) {
    try {
      await invoke(name, args);
    } catch (error) {
      showMessage(typeof error === "string" ? error : error?.message || String(error));
    }
  }

  function positionForDisplay(now = Date.now()) {
    if (!state?.track) return 0;
    const duration = state.track.durationMs || 0;
    let position = state.positionMs || 0;
    if (state.speed > 0 && state.positionTimestampMs > 0) {
      position += Math.max(0, now - state.positionTimestampMs) * state.speed;
    }
    return clamp(position, 0, duration);
  }

  function renderProgress(position = positionForDisplay()) {
    const duration = state?.track?.durationMs || 0;
    const shown = clamp(position, 0, Math.max(0, duration));
    if (!scrubbing) {
      progress.max = String(Math.max(1, duration));
      progress.value = String(Math.round(shown));
    }
    elapsed.textContent = formatTime(shown);
    remaining.textContent = `−${formatTime(Math.max(0, duration - shown))}`;
    progress.setAttribute("aria-valuetext", `${formatTime(shown)} of ${formatTime(duration)}`);
    const percent = duration > 0 ? (shown / duration) * 100 : 0;
    setFill(progress, percent);
  }

  function renderVolume(volumePercent) {
    const v = clamp(Math.round(volumePercent), 0, 100);
    if (!volumeDragging) {
      volume.value = String(v);
      volumeValue.textContent = String(v);
    }
    setFill(volume, v);
    setHidden($("volume-on"), v === 0);
    setHidden($("volume-off"), v !== 0);
    $("mute").setAttribute("aria-label", v === 0 ? "Restore volume" : "Mute");
  }

  function renderOverlay(next) {
    if (next.status === "starting") {
      overlay.hidden = false;
      overlay.classList.remove("error");
      overlayTitle.textContent = "Starting OxyTune…";
      overlayText.textContent = "Connecting to Spotify and preparing your shuffled playlist.";
      retryButton.hidden = true;
      retryButton.disabled = false;
      overlaySettings.hidden = true;
    } else if (next.status === "error") {
      overlay.hidden = false;
      overlay.classList.add("error");
      overlayTitle.textContent = "Playback unavailable";
      overlayText.textContent = next.error || "OxyTune could not start the playback engine.";
      retryButton.hidden = false;
      retryButton.disabled = false;
      overlaySettings.hidden = false;
    } else {
      overlay.hidden = true;
      overlaySettings.hidden = true;
    }
  }

  function populateSettings(settings) {
    $("setting-playlist").value = settings.playlist || "";
    $("setting-client-id").value = settings.clientId || "";
    $("setting-redirect-uri").value = settings.redirectUri || "";
    $("setting-soloist-bin").value = settings.soloistBin || "";
    $("setting-sync-interval").value = String(settings.pollIntervalSecs ?? 90);
    $("setting-resume").checked = Boolean(settings.resumeOnLaunch);
    $("setting-remember-volume").checked = Boolean(settings.rememberVolume);
    $("setting-notifications").checked = Boolean(settings.notificationsEnabled);
    $("setting-launch-login").checked = Boolean(settings.launchAtLogin);
    $("setting-open-window").checked = Boolean(settings.openWindowOnLaunch);
    $("setting-shortcuts").checked = Boolean(settings.globalShortcutsEnabled);
    settingsShuffleEnabled = settings.shuffleEnabled !== false;
    settingsOpenWindowOnLaunch = Boolean(settings.openWindowOnLaunch);
    selectedPlaylistLabel.hidden = true;
    selectedPlaylistLabel.textContent = "";
  }

  function collectSettings() {
    const poll = Number($("setting-sync-interval").value);
    if (!Number.isInteger(poll) || poll < 1 || poll > 3600) {
      throw new Error("The playlist sync interval must be a whole number from 1 to 3600 seconds.");
    }
    const required = [
      ["setting-playlist", "A playlist ID, URI, or URL is required."],
      ["setting-client-id", "A Spotify Client ID is required."],
      ["setting-redirect-uri", "An OAuth redirect URI is required."],
      ["setting-soloist-bin", "The Spotify Soloist executable path is required."],
    ];
    for (const [id, message] of required) {
      if (!$(id).value.trim()) throw new Error(message);
    }
    return {
      playlist: $("setting-playlist").value.trim(),
      clientId: $("setting-client-id").value.trim(),
      redirectUri: $("setting-redirect-uri").value.trim(),
      soloistBin: $("setting-soloist-bin").value.trim(),
      pollIntervalSecs: poll,
      resumeOnLaunch: $("setting-resume").checked,
      rememberVolume: $("setting-remember-volume").checked,
      notificationsEnabled: $("setting-notifications").checked,
      launchAtLogin: $("setting-launch-login").checked,
      openWindowOnLaunch: $("setting-open-window").checked,
      globalShortcutsEnabled: $("setting-shortcuts").checked,
      shuffleEnabled: settingsShuffleEnabled,
    };
  }

  function showSettingsError(message) {
    settingsError.textContent = message;
    settingsError.hidden = false;
  }

  async function openSettings() {
    settingsError.hidden = true;
    playlistPicker.hidden = true;
    closeSidePanels();
    try {
      const current = await invoke("get_settings");
      populateSettings(current);
      settingsPanel.hidden = false;
      window.setTimeout(() => $("setting-playlist").focus(), 0);
    } catch (error) {
      showMessage(typeof error === "string" ? error : error?.message || String(error));
    }
  }

  function closeSettings() {
    playlistPicker.hidden = true;
    settingsPanel.hidden = true;
    if (overlay.hidden) settingsOpen.focus();
    else overlaySettings.focus();
  }

  function errorText(error) {
    return typeof error === "string" ? error : error?.message || String(error);
  }

  function playlistIdFromInput(value) {
    const trimmed = value.trim();
    if (trimmed.startsWith("spotify:playlist:")) {
      return trimmed.slice("spotify:playlist:".length);
    }
    const match = trimmed.match(/open\.spotify\.com\/(?:intl-[a-z]+\/)?playlist\/([A-Za-z0-9]+)/);
    return match ? match[1] : trimmed;
  }

  function renderPlaylistOptions() {
    if (playlistsLoading) return;
    playlistPickerList.replaceChildren();
    if (!userPlaylists.length) {
      playlistPickerStatus.hidden = false;
      playlistPickerStatus.textContent = "No playlists found in this Spotify account.";
      return;
    }
    const query = playlistPickerSearch.value.trim().toLowerCase();
    const filtered = userPlaylists.filter((playlist) => {
      if (!query) return true;
      return `${playlist.name || ""} ${playlist.owner || ""}`.toLowerCase().includes(query);
    });
    if (!filtered.length) {
      playlistPickerStatus.hidden = false;
      playlistPickerStatus.textContent = `No playlists match “${playlistPickerSearch.value.trim()}”.`;
      return;
    }
    playlistPickerStatus.hidden = true;
    const currentId = playlistIdFromInput($("setting-playlist").value);
    for (const playlist of filtered) {
      const selected = playlist.id === currentId;
      const item = document.createElement("li");
      const button = document.createElement("button");
      button.type = "button";
      button.className = "playlist-option";
      button.setAttribute("aria-pressed", String(selected));
      button.dataset.playlistId = playlist.id;
      const count = Number(playlist.trackCount) || 0;
      button.title = `${playlist.name}: ${count} item${count === 1 ? "" : "s"} · ${playlist.owner}`;

      const art = document.createElement("span");
      art.className = "playlist-option-art";
      art.setAttribute("aria-hidden", "true");
      art.textContent = Array.from(String(playlist.name || "").trim())[0]?.toUpperCase() || "♪";
      if (playlist.imageUrl) {
        // Lazy browser image loading keeps the picker light: the WebView only
        // fetches thumbnails for visible rows and reuses its HTTP cache. The
        // initial letter remains as an instant fallback if the image fails.
        const coverImage = document.createElement("img");
        coverImage.alt = "";
        coverImage.loading = "lazy";
        coverImage.decoding = "async";
        coverImage.draggable = false;
        coverImage.src = playlist.imageUrl;
        coverImage.addEventListener("error", () => coverImage.remove());
        art.append(coverImage);
      }

      const copy = document.createElement("span");
      copy.className = "playlist-option-copy";
      const name = document.createElement("strong");
      name.textContent = playlist.name || "Untitled playlist";
      const meta = document.createElement("small");
      meta.textContent = `${count} item${count === 1 ? "" : "s"} · ${playlist.owner || "Spotify"}`;
      copy.append(name, meta);

      const check = document.createElement("span");
      check.className = "playlist-option-check";
      check.setAttribute("aria-hidden", "true");
      check.textContent = "✓";

      button.append(art, copy, check);
      button.addEventListener("click", () => choosePlaylist(playlist));
      item.append(button);
      playlistPickerList.append(item);
    }
  }

  function choosePlaylist(playlist) {
    $("setting-playlist").value = playlist.id;
    const count = Number(playlist.trackCount) || 0;
    selectedPlaylistLabel.textContent = `Selected: ${playlist.name} · ${count} item${count === 1 ? "" : "s"}`;
    selectedPlaylistLabel.hidden = false;
    closePlaylistPicker();
  }

  function closePlaylistPicker() {
    playlistPicker.hidden = true;
    playlistPickerError.hidden = true;
    browsePlaylists.focus();
  }

  async function loadUserPlaylists() {
    if (playlistsLoading) return;
    playlistsLoading = true;
    userPlaylists = [];
    playlistPickerList.replaceChildren();
    playlistPickerError.hidden = true;
    playlistPickerStatus.hidden = false;
    playlistPickerStatus.textContent = "Loading your playlists…";
    playlistPickerSearch.disabled = true;
    playlistPickerRefresh.disabled = true;
    try {
      const result = await invoke("list_user_playlists");
      userPlaylists = Array.isArray(result) ? result : [];
      playlistsLoading = false;
      renderPlaylistOptions();
    } catch (error) {
      playlistPickerStatus.hidden = true;
      playlistPickerErrorText.textContent = errorText(error);
      playlistPickerError.hidden = false;
    } finally {
      playlistsLoading = false;
      playlistPickerSearch.disabled = false;
      playlistPickerRefresh.disabled = false;
    }
  }

  function openPlaylistPicker() {
    playlistPicker.hidden = false;
    playlistPickerSearch.value = "";
    playlistPickerError.hidden = true;
    window.setTimeout(() => playlistPickerSearch.focus(), 0);
    loadUserPlaylists();
  }

  function renderControls(next) {
    const ready = Boolean(next.track) && next.status !== "starting" && next.status !== "error";
    const buffering = next.status === "buffering";
    const playing = next.status === "playing";
    playPause.disabled = !ready;
    previousButton.disabled = !ready;
    nextButton.disabled = !ready;
    shuffleToggle.disabled = !ready;
    searchOpen.disabled = !ready;
    queueOpen.disabled = !ready;
    sleepOpen.disabled = !ready;
    progress.disabled = !ready || !next.track?.durationMs;
    playPause.setAttribute("aria-label", playing ? "Pause" : "Play");
    playPause.title = playing ? "Pause" : "Play";
    setHidden(playIcon, playing || buffering);
    setHidden(pauseIcon, !playing);
    setHidden(playSpinner, !buffering);
  }

  function renderShuffle(next) {
    const enabled = next.shuffleEnabled !== false;
    shuffleToggle.setAttribute("aria-pressed", String(enabled));
    shuffleToggle.title = enabled
      ? "Shuffle on: click to play in playlist order"
      : "Shuffle off: click to shuffle playback";
  }

  function renderText(next) {
    if (next.track) {
      $("title").textContent = next.track.title;
      $("artist").textContent = next.track.artists?.length
        ? next.track.artists.join(", ")
        : "Unknown artist";
      $("album").textContent = next.track.album || "Spotify";
    } else {
      $("title").textContent = "Preparing OxyTune…";
      $("artist").textContent = "\u00a0";
      $("album").textContent = "\u00a0";
    }
  }

  function sleepStatusText(timer) {
    if (!timer) return "No sleep timer is active.";
    if (timer.kind === "duration") {
      const seconds = Math.max(0, Math.ceil((Number(timer.endsAtUnixMs || 0) - Date.now()) / 1000));
      const minutes = Math.floor(seconds / 60);
      const rest = String(seconds % 60).padStart(2, "0");
      return `Pausing in ${minutes}:${rest}.`;
    }
    if (timer.kind === "tracks") {
      const remaining = Number(timer.remaining) || 0;
      return `Pausing after ${remaining} more track${remaining === 1 ? "" : "s"}.`;
    }
    return "No sleep timer is active.";
  }

  function renderSleep(next) {
    const timer = next?.sleepTimer || null;
    const active = Boolean(timer);
    const description = sleepStatusText(timer);
    sleepOpen.dataset.active = String(active);
    sleepOpen.title = active ? `Sleep timer: ${description}` : "Sleep timer";
    sleepOpen.setAttribute("aria-label", active ? `Sleep timer active: ${description}` : "Sleep timer");
    sleepSummary.textContent = description;
    sleepSummary.classList.toggle("is-active", active);
    sleepCancel.hidden = !active;
  }

  function rgbToHsl(r, g, b) {
    r /= 255;
    g /= 255;
    b /= 255;
    const max = Math.max(r, g, b);
    const min = Math.min(r, g, b);
    let h = 0;
    let s = 0;
    const l = (max + min) / 2;
    if (max !== min) {
      const d = max - min;
      s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
      switch (max) {
        case r:
          h = (g - b) / d + (g < b ? 6 : 0);
          break;
        case g:
          h = (b - r) / d + 2;
          break;
        default:
          h = (r - g) / d + 4;
      }
      h /= 6;
    }
    return [h, s, l];
  }

  function hslToRgb(h, s, l) {
    if (s === 0) {
      const gray = Math.round(l * 255);
      return [gray, gray, gray];
    }
    const hue = (p, q, t) => {
      if (t < 0) t += 1;
      if (t > 1) t -= 1;
      if (t < 1 / 6) return p + (q - p) * 6 * t;
      if (t < 1 / 2) return q;
      if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
      return p;
    };
    const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
    const p = 2 * l - q;
    return [
      Math.round(hue(p, q, h + 1 / 3) * 255),
      Math.round(hue(p, q, h) * 255),
      Math.round(hue(p, q, h - 1 / 3) * 255),
    ];
  }

  function applyPaletteFromCover(image) {
    try {
      paletteContext.clearRect(0, 0, 32, 32);
      paletteContext.drawImage(image, 0, 0, 32, 32);
      const pixels = paletteContext.getImageData(0, 0, 32, 32).data;
      let r = 0;
      let g = 0;
      let b = 0;
      let count = 0;
      for (let i = 0; i < pixels.length; i += 4) {
        const alpha = pixels[i + 3];
        if (alpha < 160) continue;
        // Weight saturated and mid-bright pixels a little more than extremes.
        r += pixels[i];
        g += pixels[i + 1];
        b += pixels[i + 2];
        count += 1;
      }
      if (!count) throw new Error("empty cover");
      const [h, s, l] = rgbToHsl(r / count, g / count, b / count);
      const accent = hslToRgb(
        h,
        clamp(s + 0.12, 0.42, 0.8),
        clamp(l + 0.12, 0.56, 0.7),
      );
      const background = hslToRgb(h, clamp(s * 0.75, 0.2, 0.46), clamp(l * 0.34, 0.075, 0.145));
      const root = document.documentElement.style;
      root.setProperty("--bg-rgb", background.join(", "));
      root.setProperty("--accent-rgb", accent.join(", "));
    } catch {
      applyDefaultPalette();
    }
  }

  function applyDefaultPalette() {
    const root = document.documentElement.style;
    root.setProperty("--bg-rgb", DEFAULT_PALETTE.background);
    root.setProperty("--accent-rgb", DEFAULT_PALETTE.accent);
  }

  function showCoverPlaceholder() {
    cover.classList.remove("loaded");
    placeholder.hidden = false;
  }

  async function loadCover(track) {
    const request = ++coverRequest;
    showCoverPlaceholder();
    if (!track.coverUrl) {
      applyDefaultPalette();
      return;
    }
    try {
      const dataUrl = await invoke("get_cover", { url: track.coverUrl });
      if (request !== coverRequest) return;
      const image = new Image();
      image.onload = () => {
        if (request !== coverRequest) return;
        cover.src = dataUrl;
        cover.alt = `Cover for ${track.album || track.title}`;
        cover.classList.add("loaded");
        placeholder.hidden = true;
        applyPaletteFromCover(image);
      };
      image.onerror = () => {
        if (request === coverRequest) {
          showCoverPlaceholder();
          applyDefaultPalette();
        }
      };
      image.src = dataUrl;
    } catch {
      if (request === coverRequest) {
        showCoverPlaceholder();
        applyDefaultPalette();
      }
    }
  }

  function closeSidePanels() {
    queuePanel.hidden = true;
    searchPanel.hidden = true;
    sleepPanel.hidden = true;
  }

  function renderQueueNowPlaying() {
    const track = state?.track;
    queueNowTitle.textContent = track?.title || "Nothing playing";
    queueNowArtist.textContent = track?.artists?.length ? track.artists.join(", ") : "";
  }

  function renderQueueList() {
    renderQueueNowPlaying();
    queueList.replaceChildren();
    queueCount.textContent = upNext.length
      ? `${upNext.length} track${upNext.length === 1 ? "" : "s"}`
      : "";
    if (!upNext.length) {
      queueStatus.hidden = false;
      queueStatus.textContent = state?.track
        ? "Nothing queued after this track."
        : "No upcoming tracks.";
      return;
    }
    queueStatus.hidden = true;
    upNext.forEach((track, index) => {
      const item = document.createElement("li");
      item.className = "queue-row";
      const artists = track.artists?.length ? track.artists.join(", ") : "Unknown artist";

      const main = document.createElement("button");
      main.type = "button";
      main.className = "queue-main";
      main.title = `Play ${track.title} now`;
      main.setAttribute("aria-label", `Play ${track.title} by ${artists} now`);
      const position = document.createElement("span");
      position.className = "queue-index";
      position.textContent = String(index + 1);
      const copy = document.createElement("span");
      copy.className = "queue-copy";
      const title = document.createElement("strong");
      title.textContent = track.title;
      const artist = document.createElement("small");
      artist.textContent = artists;
      copy.append(title, artist);
      main.append(position, copy);
      main.addEventListener("click", () => runQueueAction(() => invoke("play_upcoming", { index })));

      const actions = document.createElement("div");
      actions.className = "queue-row-actions";
      const next = document.createElement("button");
      next.type = "button";
      next.className = "queue-small-button queue-next-button";
      next.textContent = "Next";
      next.title = index === 0 ? "Already next" : `Play ${track.title} next`;
      next.setAttribute("aria-label", `Play ${track.title} next`);
      next.disabled = index === 0;
      next.addEventListener("click", () =>
        runQueueAction(() => invoke("move_upcoming", { from: index, to: 0 }))
      );
      const up = document.createElement("button");
      up.type = "button";
      up.className = "queue-small-button";
      up.textContent = "↑";
      up.title = "Move up";
      up.setAttribute("aria-label", `Move ${track.title} up`);
      up.disabled = index === 0;
      up.addEventListener("click", () =>
        runQueueAction(() => invoke("move_upcoming", { from: index, to: index - 1 }))
      );
      const down = document.createElement("button");
      down.type = "button";
      down.className = "queue-small-button";
      down.textContent = "↓";
      down.title = "Move down";
      down.setAttribute("aria-label", `Move ${track.title} down`);
      down.disabled = index === upNext.length - 1;
      down.addEventListener("click", () =>
        runQueueAction(() => invoke("move_upcoming", { from: index, to: index + 1 }))
      );
      actions.append(next, up, down);
      item.append(main, actions);
      queueList.append(item);
    });
  }

  async function loadUpNext(showLoading = false) {
    const request = ++queueRequest;
    queueError.hidden = true;
    if (showLoading) {
      queueLoading = true;
      queueStatus.hidden = false;
      queueStatus.textContent = "Loading the upcoming queue…";
      queueList.replaceChildren();
      queueCount.textContent = "";
    }
    try {
      const items = await invoke("get_up_next");
      if (request !== queueRequest) return;
      upNext = Array.isArray(items) ? items : [];
      queueLoading = false;
      renderQueueList();
    } catch (error) {
      if (request !== queueRequest) return;
      queueLoading = false;
      queueStatus.hidden = true;
      queueError.textContent = errorText(error);
      queueError.hidden = false;
    }
  }

  async function runQueueAction(operation) {
    if (queueLoading) return;
    queueLoading = true;
    queueError.hidden = true;
    queueList.querySelectorAll("button").forEach((button) => {
      button.disabled = true;
    });
    try {
      const items = await operation();
      upNext = Array.isArray(items) ? items : upNext;
    } catch (error) {
      queueError.textContent = errorText(error);
      queueError.hidden = false;
    } finally {
      queueLoading = false;
      renderQueueList();
    }
  }

  function openQueuePanel() {
    if (!state || queueOpen.disabled) return;
    closeSidePanels();
    queuePanel.hidden = false;
    queueSignature = `${state.track?.uri || ""}|${state.queueLen}|${state.shuffleEnabled}|${state.cycle}`;
    renderQueueNowPlaying();
    loadUpNext(true);
    window.setTimeout(() => queueClose.focus(), 0);
  }

  function closeQueuePanel() {
    queuePanel.hidden = true;
    queueOpen.focus();
  }

  function showSearchNotice(message) {
    searchNotice.textContent = message;
    searchNotice.hidden = false;
    window.clearTimeout(searchNoticeTimer);
    searchNoticeTimer = window.setTimeout(() => {
      searchNotice.hidden = true;
    }, 3500);
  }

  function renderSearchResults() {
    if (searchLoading) return;
    searchError.hidden = true;
    searchResults.replaceChildren();
    const query = playlistSearch.value.trim().toLowerCase();
    const matches = searchTracks.filter((track) => {
      if (!query) return true;
      return [track.title, track.album, ...(track.artists || [])]
        .join(" ")
        .toLowerCase()
        .includes(query);
    });
    if (!searchTracks.length) {
      searchStatus.hidden = false;
      searchStatus.textContent = "This playlist has no tracks.";
      return;
    }
    if (!matches.length) {
      searchStatus.hidden = false;
      searchStatus.textContent = `No tracks match “${playlistSearch.value.trim()}”.`;
      return;
    }
    const limit = 60;
    searchStatus.hidden = false;
    searchStatus.textContent = matches.length > limit
      ? query
        ? `Showing first ${limit} of ${matches.length} matches.`
        : `Showing first ${limit} of ${searchTracks.length} tracks.`
      : query
        ? `${matches.length} match${matches.length === 1 ? "" : "es"}.`
        : `${searchTracks.length} track${searchTracks.length === 1 ? "" : "s"} in this playlist.`;

    for (const track of matches.slice(0, limit)) {
      const artists = track.artists?.length ? track.artists.join(", ") : "Unknown artist";
      const current = state?.track?.uri === track.uri;
      const item = document.createElement("li");
      item.className = `search-result${current ? " is-current" : ""}`;
      const main = document.createElement("button");
      main.type = "button";
      main.className = "search-result-main";
      main.title = `Play ${track.title} now`;
      main.setAttribute("aria-label", `Play ${track.title} by ${artists} now`);
      const copy = document.createElement("span");
      copy.className = "search-result-copy";
      const title = document.createElement("strong");
      title.textContent = track.title;
      const artist = document.createElement("small");
      artist.textContent = track.album ? `${artists} · ${track.album}` : artists;
      copy.append(title, artist);
      const duration = document.createElement("span");
      duration.className = "search-duration";
      duration.textContent = formatTime(track.durationMs || 0);
      main.append(copy, duration);
      main.addEventListener("click", async () => {
        searchError.hidden = true;
        try {
          await invoke("play_playlist_track", { uri: track.uri });
          closeSearchPanel();
        } catch (error) {
          searchError.textContent = errorText(error);
          searchError.hidden = false;
        }
      });
      const next = document.createElement("button");
      next.type = "button";
      next.className = "queue-small-button search-next-button";
      next.textContent = "Next";
      next.title = current ? "Already playing" : `Play ${track.title} next`;
      next.setAttribute("aria-label", `Play ${track.title} next`);
      next.disabled = current;
      next.addEventListener("click", async () => {
        searchError.hidden = true;
        next.disabled = true;
        try {
          const items = await invoke("make_upcoming_next", { uri: track.uri });
          upNext = Array.isArray(items) ? items : upNext;
          showSearchNotice(`Queued next: ${track.title}`);
        } catch (error) {
          searchError.textContent = errorText(error);
          searchError.hidden = false;
        } finally {
          next.disabled = current;
        }
      });
      item.append(main, next);
      searchResults.append(item);
    }
  }

  async function loadPlaylistTracks() {
    const request = ++searchRequest;
    searchLoading = true;
    searchError.hidden = true;
    searchNotice.hidden = true;
    searchStatus.hidden = false;
    searchStatus.textContent = "Loading the playlist…";
    searchResults.replaceChildren();
    try {
      const items = await invoke("get_playlist_tracks");
      if (request !== searchRequest) return;
      searchTracks = Array.isArray(items) ? items : [];
      searchLoading = false;
      renderSearchResults();
    } catch (error) {
      if (request !== searchRequest) return;
      searchLoading = false;
      searchStatus.hidden = true;
      searchError.textContent = errorText(error);
      searchError.hidden = false;
    }
  }

  function openSearchPanel() {
    if (!state || searchOpen.disabled) return;
    closeSidePanels();
    searchPanel.hidden = false;
    playlistSearch.value = "";
    searchNotice.hidden = true;
    searchError.hidden = true;
    window.setTimeout(() => playlistSearch.focus(), 0);
    loadPlaylistTracks();
  }

  function closeSearchPanel() {
    searchPanel.hidden = true;
    searchOpen.focus();
  }

  function openSleepPanel() {
    if (!state || sleepOpen.disabled) return;
    closeSidePanels();
    sleepPanel.hidden = false;
    sleepError.hidden = true;
    renderSleep(state);
    window.setTimeout(() => sleepClose.focus(), 0);
  }

  function closeSleepPanel() {
    sleepPanel.hidden = true;
    sleepError.hidden = true;
    sleepOpen.focus();
  }

  async function runSleepCommand(operation) {
    sleepError.hidden = true;
    try {
      await operation();
      if (state) renderSleep(state);
    } catch (error) {
      sleepError.textContent = errorText(error);
      sleepError.hidden = false;
    }
  }

  function setSleepMinutes(minutes) {
    const value = Number(minutes);
    if (!Number.isInteger(value) || value < 1 || value > 1440) {
      sleepError.textContent = "Enter a whole number of minutes from 1 to 1440.";
      sleepError.hidden = false;
      return;
    }
    runSleepCommand(() => invoke("set_sleep_timer_duration", { minutes: value }));
  }

  function setSleepTracks(tracks) {
    const value = Number(tracks);
    if (!Number.isInteger(value) || value < 1 || value > 99) {
      sleepError.textContent = "Enter a whole number of tracks from 1 to 99.";
      sleepError.hidden = false;
      return;
    }
    runSleepCommand(() => invoke("set_sleep_timer_tracks", { tracks: value }));
  }

  function applyState(next) {
    if (!next) return;
    state = next;
    renderOverlay(next);
    renderText(next);
    renderControls(next);
    renderShuffle(next);
    renderSleep(next);
    if (queuePanel.hidden) {
      queueSignature = `${next.track?.uri || ""}|${next.queueLen}|${next.shuffleEnabled}|${next.cycle}`;
    } else {
      renderQueueNowPlaying();
      const signature = `${next.track?.uri || ""}|${next.queueLen}|${next.shuffleEnabled}|${next.cycle}`;
      if (signature !== queueSignature) {
        queueSignature = signature;
        loadUpNext(false);
      }
    }
    if (next.track) {
      lastVolume = next.volume > 0 ? next.volume : lastVolume;
      renderVolume(next.volume);
      renderProgress();
      if (next.track.uri !== lastTrackUri) {
        lastTrackUri = next.track.uri;
        loadCover(next.track);
      }
    } else {
      renderProgress(0);
      showCoverPlaceholder();
    }
  }

  playPause.addEventListener("click", () => command("play_pause"));
  nextButton.addEventListener("click", () => command("next"));
  previousButton.addEventListener("click", () => command("previous"));
  shuffleToggle.addEventListener("click", async () => {
    if (!state || shuffleToggle.disabled) return;
    const enabled = state.shuffleEnabled === false;
    shuffleToggle.disabled = true;
    try {
      await invoke("set_shuffle", { enabled });
      if (state) renderControls(state);
    } catch (error) {
      showMessage(errorText(error));
      if (state) renderControls(state);
    }
  });

  progress.addEventListener("input", () => {
    if (!state?.track) return;
    scrubbing = true;
    renderProgress(Number(progress.value));
  });
  progress.addEventListener("change", () => {
    scrubbing = false;
    const target = Math.round(Number(progress.value));
    command("seek", { positionMs: target });
  });

  volume.addEventListener("input", () => {
    volumeDragging = true;
    const value = Number(volume.value);
    volumeValue.textContent = String(value);
    setFill(volume, value);
    setHidden($("volume-on"), value === 0);
    setHidden($("volume-off"), value !== 0);
  });
  volume.addEventListener("change", () => {
    volumeDragging = false;
    const value = clamp(Math.round(Number(volume.value)), 0, 100);
    if (value > 0) lastVolume = value;
    command("set_volume", { volume: value });
  });

  $("mute").addEventListener("click", () => {
    if (!state) return;
    if (state.volume > 0) {
      lastVolume = state.volume;
      command("set_volume", { volume: 0 });
    } else {
      command("set_volume", { volume: lastVolume || 40 });
    }
  });

  settingsOpen.addEventListener("click", openSettings);
  overlaySettings.addEventListener("click", openSettings);
  settingsClose.addEventListener("click", closeSettings);
  settingsCancel.addEventListener("click", closeSettings);
  searchOpen.addEventListener("click", openSearchPanel);
  queueOpen.addEventListener("click", openQueuePanel);
  sleepOpen.addEventListener("click", openSleepPanel);
  queueClose.addEventListener("click", closeQueuePanel);
  searchClose.addEventListener("click", closeSearchPanel);
  sleepClose.addEventListener("click", closeSleepPanel);
  playlistSearch.addEventListener("input", renderSearchResults);
  document.querySelectorAll(".sleep-preset").forEach((button) => {
    button.addEventListener("click", () => setSleepMinutes(button.dataset.minutes));
  });
  sleepSetMinutes.addEventListener("click", () => setSleepMinutes(sleepMinutes.value));
  sleepMinutes.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      setSleepMinutes(sleepMinutes.value);
    }
  });
  sleepSetTracks.addEventListener("click", () => setSleepTracks(sleepTracks.value));
  sleepTracks.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      setSleepTracks(sleepTracks.value);
    }
  });
  sleepCancel.addEventListener("click", () => {
    runSleepCommand(() => invoke("clear_sleep_timer"));
  });
  browsePlaylists.addEventListener("click", openPlaylistPicker);
  playlistPickerClose.addEventListener("click", closePlaylistPicker);
  playlistPickerRefresh.addEventListener("click", loadUserPlaylists);
  playlistPickerRetry.addEventListener("click", loadUserPlaylists);
  playlistPickerSearch.addEventListener("input", renderPlaylistOptions);
  $("setting-playlist").addEventListener("input", () => {
    selectedPlaylistLabel.hidden = true;
  });
  window.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    if (!playlistPicker.hidden) {
      event.preventDefault();
      closePlaylistPicker();
    } else if (!settingsPanel.hidden) {
      event.preventDefault();
      closeSettings();
    } else if (!queuePanel.hidden) {
      event.preventDefault();
      closeQueuePanel();
    } else if (!searchPanel.hidden) {
      event.preventDefault();
      closeSearchPanel();
    } else if (!sleepPanel.hidden) {
      event.preventDefault();
      closeSleepPanel();
    }
  });

  settingsForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    settingsError.hidden = true;
    let next;
    try {
      next = collectSettings();
    } catch (error) {
      showSettingsError(error?.message || String(error));
      return;
    }
    settingsSave.disabled = true;
    settingsSave.textContent = "Saving…";
    try {
      await invoke("save_settings", { settings: next });
      closeSettings();
      showMessage("Settings saved.");
    } catch (error) {
      showSettingsError(typeof error === "string" ? error : error?.message || String(error));
    } finally {
      settingsSave.disabled = false;
      settingsSave.textContent = "Save changes";
    }
  });

  retryButton.addEventListener("click", async () => {
    retryButton.disabled = true;
    overlayTitle.textContent = "Retrying…";
    overlayText.textContent = "Restarting the OxyTune playback engine.";
    try {
      await invoke("retry_playback");
    } catch (error) {
      retryButton.disabled = false;
      overlayTitle.textContent = "Playback unavailable";
      overlayText.textContent = typeof error === "string" ? error : error?.message || String(error);
    }
  });

  async function initialize() {
    await listen("player-state", (event) => applyState(event.payload));
    const initial = await invoke("get_state");
    applyState(initial);
    // The engine emits position events only when Soloist's anchor changes.
    // This small 4 Hz display timer runs only while a window exists and only
    // projects the last anchor; it never changes playback or downloads data.
    window.setInterval(() => {
      if (state?.status === "playing" && !scrubbing) {
        renderProgress();
      }
      if (state?.sleepTimer?.kind === "duration") {
        renderSleep(state);
      }
    }, 250);
  }

  initialize().catch((error) => {
    overlay.hidden = false;
    overlay.classList.add("error");
    overlayTitle.textContent = "OxyTune could not open";
    overlayText.textContent = error?.message || String(error);
    retryButton.hidden = true;
  });
})();
