(() => {
  "use strict";

  const $ = (id) => document.getElementById(id);
  const tauri = window.__TAURI__;
  const invoke = tauri.core.invoke;
  const listen = tauri.event.listen;

  const app = $("app");
  const playerView = $("player-view");
  const titlebar = $("titlebar");
  const titlebarBack = $("titlebar-back");
  const windowMinimize = $("window-minimize");
  const windowClose = $("window-close");

  const coverA = $("cover-a");
  const coverB = $("cover-b");
  const placeholder = $("art-placeholder");
  const artShell = $("art-shell");
  const artTilt = $("art-tilt");
  const artFrame = $("art-frame");
  const artOsd = $("art-osd");
  const artOsdIcon = $("art-osd-icon");
  const artOsdText = $("art-osd-text");
  const backdropA = $("backdrop-a");
  const backdropB = $("backdrop-b");
  const progressRange = $("progress-range");
  const progressTip = $("progress-tip");
  const volumeRange = $("volume-range");
  const muteButton = $("mute");
  const sleepCount = $("sleep-count");
  const queueNowCover = $("queue-now-cover");
  const toastIcon = $("toast-icon");
  const toastText = $("toast-text");
  const titleEl = $("title");
  const artistEl = $("artist");
  const albumEl = $("album");
  const progress = $("progress");
  const elapsed = $("elapsed");
  const remaining = $("remaining");
  const volume = $("volume");
  const volumeRow = $("volume-row");
  const volumeValue = $("volume-value");
  const playPause = $("play-pause");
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
  const settingsCancel = $("settings-cancel");
  const settingsSave = $("settings-save");
  const settingsError = $("settings-error");
  const settingsScroll = settingsPanel.querySelector(".settings-scroll");
  const browsePlaylists = $("browse-playlists");
  const selectedPlaylistLabel = $("selected-playlist-label");
  const playlistPicker = $("playlist-picker");
  const playlistPickerBody = playlistPicker.querySelector(".playlist-picker-body");
  const playlistPickerRefresh = $("playlist-picker-refresh");
  const playlistPickerSearch = $("playlist-picker-search");
  const playlistPickerStatus = $("playlist-picker-status");
  const playlistPickerError = $("playlist-picker-error");
  const playlistPickerErrorText = $("playlist-picker-error-text");
  const playlistPickerRetry = $("playlist-picker-retry");
  const playlistPickerList = $("playlist-picker-list");
  const queuePanel = $("queue-panel");
  const queueBody = queuePanel.querySelector(".side-panel-body");
  const queueNowTitle = $("queue-now-title");
  const queueNowArtist = $("queue-now-artist");
  const queueCount = $("queue-count");
  const queueStatus = $("queue-status");
  const queueError = $("queue-error");
  const queueList = $("queue-list");
  const spotifyQueueSection = $("spotify-queue-section");
  const spotifyQueueList = $("spotify-queue-list");
  const spotifyQueueCount = $("spotify-queue-count");
  const queueHeadingLabel = $("queue-heading-label");
  const searchPanel = $("search-panel");
  const searchBody = searchPanel.querySelector(".side-panel-body");
  const playlistSearch = $("playlist-search");
  const searchRefresh = $("search-refresh");
  const searchNotice = $("search-notice");
  const searchStatus = $("search-status");
  const searchError = $("search-error");
  const searchResults = $("search-results");
  const sleepPanel = $("sleep-panel");
  const sleepBody = sleepPanel.querySelector(".side-panel-body");
  const sleepSummary = $("sleep-status");
  const sleepMinutes = $("sleep-minutes");
  const sleepSetMinutes = $("sleep-set-minutes");
  const sleepTracks = $("sleep-tracks");
  const sleepSetTracks = $("sleep-set-tracks");
  const sleepCancel = $("sleep-cancel");
  const sleepError = $("sleep-error");
  const sourcePanel = $("source-panel");
  const sourceSpotify = $("source-spotify");
  const sourceLocal = $("source-local");
  const sourceLocalDetail = $("source-local-detail");
  const sourceChangeFolder = $("source-change-folder");
  const sourceFolderForm = $("source-folder-form");
  const sourceFolder = $("source-folder");
  const sourceBrowse = $("source-browse");
  const sourceRemember = $("source-remember");
  const sourceError = $("source-error");
  const onboardingLayer = $("onboarding-layer");
  const tourOverlay = $("tour-overlay");
  const tourRing = $("tour-ring");
  const tourCard = $("tour-card");
  const tourCopy = $("tour-copy");
  const tourCounter = $("tour-counter");
  const tourTitle = $("tour-title");
  const tourText = $("tour-text");
  const tourDots = $("tour-dots");
  const tourSkip = $("tour-skip");
  const tourNext = $("tour-next");
  const onboardingPicker = $("onboarding-picker");
  const onboardingPickerRefresh = $("onboarding-picker-refresh");
  const onboardingPickerSearch = $("onboarding-picker-search");
  const onboardingPickerStatus = $("onboarding-picker-status");
  const onboardingPickerError = $("onboarding-picker-error");
  const onboardingPickerErrorText = $("onboarding-picker-error-text");
  const onboardingPickerRetry = $("onboarding-picker-retry");
  const onboardingPickerList = $("onboarding-picker-list");
  const onboardingManual = $("onboarding-manual");
  const onboardingPlaylistLink = $("onboarding-playlist-link");
  const onboardingPlaylistUseLink = $("onboarding-playlist-use-link");
  const tourScrims = {
    top: tourOverlay.querySelector(".tour-scrim-top"),
    bottom: tourOverlay.querySelector(".tour-scrim-bottom"),
    left: tourOverlay.querySelector(".tour-scrim-left"),
    right: tourOverlay.querySelector(".tour-scrim-right"),
  };
  const paletteCanvas = $("palette-canvas");
  const paletteContext = paletteCanvas.getContext("2d", { willReadFrequently: true });
  const ambientLayers = Array.from(document.querySelectorAll(".ambient-layer"));

  const panels = [settingsPanel, playlistPicker, queuePanel, searchPanel, sleepPanel];
  let state = null;
  let scrubbing = false;
  let volumeDragging = false;
  let volumeSending = false;
  let volumePending = null;
  let volumeReleasePending = false;
  let lastVolume = 40;
  let lastTrackUri = null;
  let coverRequest = 0;
  let activeCover = coverA;
  let lastTextTrackUri = null;
  let lastTitle = null;
  let lastArtist = null;
  let lastAlbum = null;
  let trackTextAnimations = [];
  let actionTimer = 0;
  let actionHideTimer = 0;
  let overlayHideTimer = 0;
  let themeLayerIndex = 0;
  let currentThemeSignature = "";
  let currentView = "player";
  let currentViewTones = null;
  let settingsOnboardingCompleted = false;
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
  let panelStack = [];
  const panelTimers = new Map();
  let sourceActive = false;
  let sourceBusy = false;
  let sourceFolderSaved = "";
  let shownNotice = "";
  let onboardingActive = false;
  let onboardingBooting = false;
  let onboardingPhase = "idle";
  let onboardingIndex = 0;
  let onboardingPlaylists = [];
  let onboardingLoading = false;
  let onboardingRequest = 0;
  let onboardingSelecting = false;
  let onboardingPickerHideTimer = 0;
  let activeBackdrop = backdropA;
  let activeCoverDataUrl = "";
  let coverAnimations = [];
  let transitionDirection = "fade";
  let pendingDirection = null;
  let pendingDirectionAt = 0;
  const uriHistory = [];
  let lastPlaybackStatus = "";
  let immersive = false;
  let idleTimer = 0;
  let immersiveHintTimer = 0;
  let osdTimer = 0;
  let keyboardSeekTarget = null;
  let keyboardSeekTimer = 0;
  let volumeKeyTimer = 0;
  let sleepTotal = { endsAt: 0, totalMs: 0 };
  let pendingSleepTotalMs = 0;
  let pendingSleepTotalAt = 0;
  let windowMaterial = "solid";
  let taskbarSent = "";
  let tiltFrame = 0;
  let tiltPoint = null;

  const TOUR_STEPS = [
    {
      targets: ["shuffle-toggle"],
      title: "Shuffle, your way",
      text: "Shuffle switches between a fresh random order and the playlist's original order.",
    },
    {
      targets: ["search-open", "queue-open"],
      title: "Find it. Line it up.",
      text: "Search finds any track in your playlist, while Up next shows and reorders what plays later.",
    },
    {
      targets: ["sleep-open"],
      title: "Drift off on time",
      text: "The sleep timer pauses playback after a set time or a number of tracks.",
    },
    {
      targets: ["settings-open"],
      title: "Make it yours",
      text: "Settings is where you choose your playlist and adjust playback, shortcuts, and your connection.",
    },
  ];

  const REDUCED_MOTION = window.matchMedia("(prefers-reduced-motion: reduce)");
  const motionAllowed = () => !REDUCED_MOTION.matches;

  // Easing curves are defined once in CSS and reused by the Web Animations API.
  const rootStyle = getComputedStyle(document.documentElement);
  const SPRING = rootStyle.getPropertyValue("--ease-spring").trim() || "cubic-bezier(0.22, 1.2, 0.36, 1)";
  const EASE_OUT = "cubic-bezier(0.22, 1, 0.36, 1)";

  // The top-bar button each panel grows out of during a view transition.
  const PANEL_ORIGINS = new Map([
    [settingsPanel, settingsOpen],
    [queuePanel, queueOpen],
    [searchPanel, searchOpen],
    [sleepPanel, sleepOpen],
    [playlistPicker, browsePlaylists],
  ]);

  const DEFAULT_ACCENT_SEED = [73, 211, 170];
  const DEFAULT_SECONDARY_SEED = [85, 174, 230];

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
    const range = input.closest(".range") || input;
    range.style.setProperty("--f", (clamp(percent, 0, 100) / 100).toFixed(4));
  }

  function restartClass(element, className) {
    element.classList.remove(className);
    void element.offsetWidth;
    element.classList.add(className);
  }

  function setUseIcon(svg, name) {
    const use = svg.querySelector("use");
    if (use && use.getAttribute("href") !== `#i-${name}`) use.setAttribute("href", `#i-${name}`);
  }

  // Marquee text --------------------------------------------------------------

  function setMarqueeText(element, text) {
    const inner = element.querySelector(".marquee-inner");
    if (inner) inner.textContent = text;
    else element.textContent = text;
  }

  // Text that does not fit scrolls gently instead of being cut off. The
  // measurement runs only when the text or the window size changes.
  function updateMarquee(element) {
    const inner = element.querySelector(".marquee-inner");
    if (!inner || !element.isConnected) return;
    element.classList.remove("is-overflowing");
    element.style.removeProperty("--marquee-shift");
    if (!motionAllowed() || element.getClientRects().length === 0) return;
    const multiLine = element === titleEl;
    const overflowing = multiLine
      ? element.scrollHeight > element.clientHeight + 1
      : element.scrollWidth > element.clientWidth + 1;
    if (!overflowing) return;
    element.classList.add("is-overflowing");
    const distance = Math.max(0, inner.offsetWidth - element.clientWidth);
    if (distance < 2) {
      element.classList.remove("is-overflowing");
      return;
    }
    element.style.setProperty("--marquee-shift", `${-distance}px`);
    element.style.setProperty("--marquee-duration", `${clamp(distance / 26 + 7, 8, 24).toFixed(1)}s`);
  }

  function refreshPlayerMarquees() {
    [titleEl, artistEl, albumEl].forEach(updateMarquee);
    if (!queuePanel.hidden) updateMarquee(queueNowTitle);
  }

  function marqueeText(tagName, text) {
    const element = document.createElement(tagName);
    element.className = "marquee marquee-on-hover";
    const inner = document.createElement("span");
    inner.className = "marquee-inner";
    inner.textContent = text;
    element.append(inner);
    return element;
  }

  function measureRowMarquees(row) {
    row.querySelectorAll(".marquee-on-hover").forEach(updateMarquee);
  }

  function errorText(error) {
    return typeof error === "string" ? error : error?.message || String(error);
  }

  function iconMarkup(name) {
    return `<svg class="icon" aria-hidden="true"><use href="#i-${name}"></use></svg>`;
  }

  function syncMotionVisibility() {
    app.classList.toggle("animations-paused", document.hidden);
  }

  // Color helpers -------------------------------------------------------------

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

  function rgbToCss([r, g, b]) {
    return `rgb(${r}, ${g}, ${b})`;
  }

  function relativeLuminance([r, g, b]) {
    const channel = (value) => {
      const v = value / 255;
      return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
    };
    return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
  }

  function contrastRatio(a, b) {
    const l1 = relativeLuminance(a);
    const l2 = relativeLuminance(b);
    return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
  }

  // Four soft, dark-friendly colours for the drifting background fields.
  function buildBlobs(seeds, accent, secondary) {
    const tune = (color, fallbackHueShift) => {
      const [h, s, l] = rgbToHsl(color[0], color[1], color[2]);
      return hslToRgb((h + fallbackHueShift + 1) % 1, clamp(Math.max(s, 0.42) * 1.08, 0.45, 0.86), clamp(l, 0.44, 0.62));
    };
    const blobs = [];
    const source = Array.isArray(seeds) ? seeds : [];
    for (let i = 0; i < 4; i += 1) {
      if (source[i]) blobs.push(tune(source[i], 0));
      else if (i === 0) blobs.push(tune(accent, 0));
      else if (i === 1) blobs.push(tune(secondary, 0));
      else blobs.push(tune(i === 2 ? accent : secondary, i === 2 ? -0.08 : 0.09));
    }
    return blobs;
  }

  function buildTheme(accentSeed, secondarySeed, paletteSeeds = null) {
    const darkInk = [4, 18, 14];
    const lightInk = [249, 252, 250];
    const [ah, as, al] = rgbToHsl(accentSeed[0], accentSeed[1], accentSeed[2]);
    const [bh, bs, bl] = rgbToHsl(
      (secondarySeed || accentSeed)[0],
      (secondarySeed || accentSeed)[1],
      (secondarySeed || accentSeed)[2],
    );

    const background = hslToRgb(
      ah,
      clamp(as * 0.56, 0.2, 0.42),
      clamp(al * 0.3, 0.072, 0.1),
    );
    const accentSaturation = clamp(Math.max(as + 0.08, 0.5), 0.5, 0.82);
    let accentLightness = clamp(Math.max(al + 0.02, 0.6), 0.6, 0.68);
    let accent = hslToRgb(ah, accentSaturation, accentLightness);

    const chooseInk = (color) => {
      const darkContrast = contrastRatio(color, darkInk);
      const lightContrast = contrastRatio(color, lightInk);
      return darkContrast >= lightContrast
        ? { ink: darkInk, contrast: darkContrast }
        : { ink: lightInk, contrast: lightContrast };
    };

    let ink = chooseInk(accent);
    let guard = 0;
    while (ink.contrast < 4.5 && guard < 34) {
      accentLightness = Math.min(0.86, accentLightness + 0.01);
      accent = hslToRgb(ah, accentSaturation, accentLightness);
      ink = chooseInk(accent);
      guard += 1;
    }

    let strongLightness = clamp(accentLightness + 0.09, 0.69, 0.81);
    let accentStrong = hslToRgb(ah, accentSaturation, strongLightness);
    guard = 0;
    while (contrastRatio(accentStrong, background) < 4.5 && guard < 24) {
      strongLightness = Math.min(0.9, strongLightness + 0.01);
      accentStrong = hslToRgb(ah, accentSaturation, strongLightness);
      guard += 1;
    }

    const hueDistance = Math.abs((((ah - bh + 0.5) % 1) + 1) % 1 - 0.5);
    const secondaryHue = secondarySeed && hueDistance >= 0.1 ? bh : (ah + 0.11) % 1;
    let secondaryLightness = clamp(Math.max(bl + 0.06, 0.6), 0.6, 0.72);
    let accentSecondary = hslToRgb(
      secondaryHue,
      clamp(Math.max(bs + 0.05, 0.4), 0.4, 0.78),
      secondaryLightness,
    );
    guard = 0;
    while (contrastRatio(accentSecondary, background) < 3.2 && guard < 20) {
      secondaryLightness = Math.min(0.84, secondaryLightness + 0.01);
      accentSecondary = hslToRgb(secondaryHue, 0.55, secondaryLightness);
      guard += 1;
    }

    const deep = hslToRgb(
      ah,
      clamp(as * 0.5, 0.16, 0.36),
      clamp(al * 0.16, 0.035, 0.06),
    );

    return {
      background,
      deep,
      accent,
      accentStrong,
      accentSecondary,
      accentInk: ink.ink,
      blobs: buildBlobs(paletteSeeds, accent, accentSecondary),
    };
  }

  const DEFAULT_THEME = buildTheme(DEFAULT_ACCENT_SEED, DEFAULT_SECONDARY_SEED);

  function mixColors(from, to, amount) {
    return from.map((channel, index) =>
      Math.round(channel + (to[index] - channel) * amount),
    );
  }

  function duskColor(color) {
    const [hue, saturation, lightness] = rgbToHsl(color[0], color[1], color[2]);
    const targetHue = 0.69;
    const delta = ((((targetHue - hue + 0.5) % 1) + 1) % 1) - 0.5;
    return hslToRgb(
      (hue + delta * 0.62 + 1) % 1,
      clamp(saturation * 0.74, 0.32, 0.64),
      clamp(lightness * 0.94, 0.5, 0.62),
    );
  }

  // Each view gets a dark, tinted title-bar tone derived from the active cover.
  // The edge colour is also the first colour of the panel below, so the two
  // surfaces read as one continuous gradient rather than two stacked bars.
  function buildViewTones(theme) {
    const base = theme.background;
    const deep = theme.deep;
    const accent = theme.accent;
    const secondary = theme.accentSecondary;
    const edgeBase = mixColors(base, deep, 0.5);
    const makeTone = (tone, topAmount, edgeAmount) => ({
      top: mixColors(base, tone, topAmount),
      edge: mixColors(edgeBase, tone, edgeAmount),
    });
    const searchTone = mixColors(secondary, accent, 0.65);
    const pickerTone = mixColors(secondary, accent, 0.35);
    const sleepTone = duskColor(secondary);
    return {
      player: makeTone(accent, 0.26, 0.09),
      settings: makeTone(accent, 0.38, 0.115),
      queue: makeTone(secondary, 0.42, 0.125),
      search: makeTone(searchTone, 0.38, 0.12),
      sleep: makeTone(sleepTone, 0.29, 0.085),
      picker: makeTone(pickerTone, 0.4, 0.12),
    };
  }

  function applyViewTone(view) {
    const tones = currentViewTones || buildViewTones(DEFAULT_THEME);
    const tone = tones[view] || tones.player;
    app.style.setProperty("--view-top", rgbToCss(tone.top));
    app.style.setProperty("--view-edge", rgbToCss(tone.edge));
  }

  function themeSignature(theme) {
    return [
      theme.background,
      theme.deep,
      theme.accent,
      theme.accentStrong,
      theme.accentSecondary,
      theme.accentInk,
      ...(theme.blobs || []),
    ]
      .map((color) => color.join("."))
      .join("|");
  }

  function applyTheme(theme, animate = true) {
    const signature = themeSignature(theme);
    if (signature === currentThemeSignature) return;
    const isFirst = currentThemeSignature === "";
    const transition = animate && motionAllowed() && !isFirst;
    const nextIndex = transition ? 1 - themeLayerIndex : themeLayerIndex;
    const nextLayer = ambientLayers[nextIndex];
    const previousLayer = ambientLayers[themeLayerIndex];

    nextLayer.style.setProperty("--layer-bg", rgbToCss(theme.background));
    nextLayer.style.setProperty("--layer-deep", rgbToCss(theme.deep));
    nextLayer.style.setProperty("--layer-accent", rgbToCss(theme.accent));
    nextLayer.style.setProperty("--layer-secondary", rgbToCss(theme.accentSecondary));
    (theme.blobs || []).forEach((color, index) => {
      nextLayer.style.setProperty(`--layer-blob-${index + 1}`, rgbToCss(color));
    });

    const root = document.documentElement.style;
    root.setProperty("--bg-base", rgbToCss(theme.background));
    root.setProperty("--accent", rgbToCss(theme.accent));
    root.setProperty("--accent-strong", rgbToCss(theme.accentStrong));
    root.setProperty("--accent-secondary", rgbToCss(theme.accentSecondary));
    root.setProperty("--accent-ink", rgbToCss(theme.accentInk));

    if (transition) {
      void nextLayer.offsetWidth;
      nextLayer.classList.add("is-active");
      previousLayer.classList.remove("is-active");
      themeLayerIndex = nextIndex;
    } else {
      ambientLayers.forEach((layer, index) => {
        layer.classList.toggle("is-active", index === nextIndex);
      });
      themeLayerIndex = nextIndex;
    }
    currentViewTones = buildViewTones(theme);
    applyViewTone(currentView);
    currentThemeSignature = signature;
  }

  function applyDefaultTheme(animate = true) {
    applyTheme(DEFAULT_THEME, animate);
  }

  function extractThemeSeeds(pixels) {
    const hueBins = Array.from({ length: 24 }, () => ({ weight: 0, r: 0, g: 0, b: 0 }));
    for (let i = 0; i < pixels.length; i += 4) {
      if (pixels[i + 3] < 180) continue;
      const r = pixels[i];
      const g = pixels[i + 1];
      const b = pixels[i + 2];
      const [h, s, l] = rgbToHsl(r, g, b);
      if (l < 0.035 || l > 0.965 || s < 0.14) continue;
      const index = Math.min(23, Math.floor(h * 24));
      const weight = (0.35 + s) * (1 - Math.abs(l - 0.56) * 0.9);
      if (weight <= 0) continue;
      const bin = hueBins[index];
      bin.weight += weight;
      bin.r += r * weight;
      bin.g += g * weight;
      bin.b += b * weight;
    }

    const ranked = hueBins
      .map((bin, index) => ({ ...bin, index }))
      .filter((bin) => bin.weight > 0.01)
      .sort((a, b) => b.weight - a.weight);
    if (!ranked.length) {
      return { accent: DEFAULT_ACCENT_SEED, secondary: DEFAULT_SECONDARY_SEED, palette: null };
    }
    const primary = ranked[0];
    const accent = [
      primary.r / primary.weight,
      primary.g / primary.weight,
      primary.b / primary.weight,
    ].map(Math.round);
    let secondaryBin = ranked.find((bin) => {
      const distance = Math.min(
        Math.abs(bin.index - primary.index),
        24 - Math.abs(bin.index - primary.index),
      );
      return distance >= 3;
    });
    let secondary = secondaryBin
      ? [secondaryBin.r / secondaryBin.weight, secondaryBin.g / secondaryBin.weight, secondaryBin.b / secondaryBin.weight].map(Math.round)
      : null;
    if (!secondary) {
      const [h, s, l] = rgbToHsl(accent[0], accent[1], accent[2]);
      secondary = hslToRgb((h + 0.105) % 1, clamp(Math.max(s, 0.42), 0.42, 0.72), clamp(l + 0.04, 0.58, 0.7));
    }
    // Up to four distinct hues (at least two bins apart) for the background.
    const palette = [];
    for (const bin of ranked) {
      if (palette.length >= 4) break;
      const distinct = palette.every((chosen) => {
        const distance = Math.abs(chosen.index - bin.index);
        return Math.min(distance, 24 - distance) >= 2;
      });
      if (distinct) palette.push(bin);
    }
    return {
      accent,
      secondary,
      palette: palette.map((bin) => [bin.r / bin.weight, bin.g / bin.weight, bin.b / bin.weight].map(Math.round)),
    };
  }

  function applyThemeFromCoverImage(image) {
    try {
      paletteContext.clearRect(0, 0, 48, 48);
      paletteContext.drawImage(image, 0, 0, 48, 48);
      const pixels = paletteContext.getImageData(0, 0, 48, 48).data;
      const seeds = extractThemeSeeds(pixels);
      applyTheme(buildTheme(seeds.accent, seeds.secondary, seeds.palette), true);
    } catch {
      applyDefaultTheme(true);
    }
  }

  // Cover transitions ---------------------------------------------------------

  function setBackdrop(dataUrl) {
    if (!dataUrl) {
      backdropA.classList.remove("is-visible");
      backdropB.classList.remove("is-visible");
      return;
    }
    if (activeBackdrop.getAttribute("src") === dataUrl && activeBackdrop.classList.contains("is-visible")) return;
    const next = activeBackdrop === backdropA ? backdropB : backdropA;
    const reveal = () => {
      next.classList.add("is-visible");
      activeBackdrop.classList.remove("is-visible");
      activeBackdrop = next;
    };
    next.onload = null;
    if (next.getAttribute("src") === dataUrl && next.complete) {
      reveal();
      return;
    }
    next.onload = () => {
      next.onload = null;
      if (next.getAttribute("src") === dataUrl) reveal();
    };
    next.src = dataUrl;
  }

  function setQueueNowCover(dataUrl) {
    if (dataUrl) {
      if (queueNowCover.getAttribute("src") !== dataUrl) queueNowCover.src = dataUrl;
      queueNowCover.hidden = false;
    } else {
      queueNowCover.hidden = true;
      queueNowCover.removeAttribute("src");
    }
  }

  function showCoverPlaceholder() {
    coverAnimations.forEach((animation) => animation.cancel());
    coverAnimations = [];
    coverA.classList.remove("is-visible");
    coverB.classList.remove("is-visible");
    coverA.setAttribute("aria-hidden", "true");
    coverB.setAttribute("aria-hidden", "true");
    placeholder.hidden = false;
    activeCover = coverA;
    activeCoverDataUrl = "";
    setBackdrop("");
    setQueueNowCover("");
  }

  // Next slides the new cover in from the right, Previous from the left; a
  // track picked in another Spotify app simply crossfades.
  function animateCoverSwap(outgoing, incoming, direction, hadCover) {
    coverAnimations.forEach((animation) => animation.cancel());
    coverAnimations = [];
    if (!motionAllowed()) return;
    if (hadCover && (direction === "next" || direction === "previous")) {
      const sign = direction === "next" ? 1 : -1;
      coverAnimations.push(
        incoming.animate(
          [
            { transform: `translateX(${sign * 100}%) scale(1.06)`, filter: "brightness(1.08)" },
            { transform: "translateX(0) scale(1)", filter: "brightness(1)" },
          ],
          { duration: 680, easing: SPRING },
        ),
        outgoing.animate(
          [
            { transform: "translateX(0) scale(1)", opacity: 1, visibility: "visible", filter: "brightness(1)" },
            { transform: `translateX(${-sign * 34}%) scale(0.9)`, opacity: 0, visibility: "visible", filter: "brightness(0.55)" },
          ],
          { duration: 620, easing: EASE_OUT },
        ),
      );
      return;
    }
    coverAnimations.push(
      incoming.animate(
        [
          { opacity: 0, transform: "scale(1.05)", filter: "blur(6px)" },
          { opacity: 1, transform: "scale(1)", filter: "blur(0)" },
        ],
        { duration: 560, easing: EASE_OUT },
      ),
    );
    if (hadCover) {
      coverAnimations.push(
        outgoing.animate(
          [
            { opacity: 1, visibility: "visible" },
            { opacity: 0, visibility: "visible" },
          ],
          { duration: 520, easing: "ease" },
        ),
      );
    }
  }

  function attachPlaylistCover(art, url) {
    const coverImage = document.createElement("img");
    coverImage.alt = "";
    coverImage.loading = "lazy";
    coverImage.decoding = "async";
    coverImage.draggable = false;
    coverImage.addEventListener("error", () => coverImage.remove());
    art.append(coverImage);
    invoke("get_cover", { url })
      .then((dataUrl) => {
        coverImage.src = dataUrl;
      })
      .catch(() => coverImage.remove());
  }

  async function loadCover(track, direction = "fade") {
    const request = ++coverRequest;
    if (!track.coverUrl) {
      showCoverPlaceholder();
      applyDefaultTheme(true);
      return;
    }
    try {
      const dataUrl = await invoke("get_cover", { url: track.coverUrl });
      if (request !== coverRequest) return;
      const alt = `Cover for ${track.album || track.title}`;
      const hadCover = activeCover.classList.contains("is-visible");
      if (hadCover && dataUrl === activeCoverDataUrl) {
        // Same album art: keep the image and acknowledge the new track.
        activeCover.alt = alt;
        if (motionAllowed()) restartClass(artFrame, "is-bumping");
        return;
      }
      const image = new Image();
      image.decoding = "async";
      await new Promise((resolve, reject) => {
        image.onload = resolve;
        image.onerror = reject;
        image.src = dataUrl;
      });
      if (request !== coverRequest) return;

      const outgoing = activeCover;
      const nextCover = outgoing === coverA ? coverB : coverA;
      nextCover.src = dataUrl;
      nextCover.alt = alt;
      nextCover.removeAttribute("aria-hidden");
      try {
        await nextCover.decode();
      } catch {
        // The decoded image from `new Image()` is already usable.
      }
      if (request !== coverRequest) return;

      nextCover.classList.add("is-visible");
      outgoing.classList.remove("is-visible");
      outgoing.setAttribute("aria-hidden", "true");
      activeCover = nextCover;
      activeCoverDataUrl = dataUrl;
      placeholder.hidden = true;
      animateCoverSwap(outgoing, nextCover, direction, hadCover);
      setBackdrop(dataUrl);
      setQueueNowCover(dataUrl);
      applyThemeFromCoverImage(image);
    } catch {
      if (request === coverRequest) {
        showCoverPlaceholder();
        applyDefaultTheme(true);
      }
    }
  }

  // Track direction: explicit for buttons and keys, inferred for everything
  // else (an earlier track coming back reads as "previous").
  function noteDirection(direction) {
    pendingDirection = direction;
    pendingDirectionAt = performance.now();
  }

  function resolveDirection(uri, previousUri, fromSpotify) {
    const recent = pendingDirection && performance.now() - pendingDirectionAt < 6000;
    const explicit = recent ? pendingDirection : null;
    pendingDirection = null;
    let direction;
    if (!previousUri) direction = "fade";
    else if (explicit) direction = explicit;
    else if (fromSpotify) direction = "fade";
    else if (uriHistory.length >= 2 && uriHistory[uriHistory.length - 2] === uri) direction = "previous";
    else direction = "next";
    if (direction === "previous" && uriHistory.length >= 2 && uriHistory[uriHistory.length - 2] === uri) {
      uriHistory.pop();
    } else {
      uriHistory.push(uri);
      if (uriHistory.length > 60) uriHistory.shift();
    }
    return direction;
  }

  // Cover tilt and glare -------------------------------------------------------

  function applyTilt() {
    tiltFrame = 0;
    if (!tiltPoint) return;
    const { x, y } = tiltPoint;
    const strength = immersive ? 5 : 8;
    artTilt.style.setProperty("--tilt-x", `${(x * strength).toFixed(2)}deg`);
    artTilt.style.setProperty("--tilt-y", `${(-y * strength).toFixed(2)}deg`);
    artFrame.style.setProperty("--glare-x", `${((x + 0.5) * 100).toFixed(1)}%`);
    artFrame.style.setProperty("--glare-y", `${((y + 0.5) * 100).toFixed(1)}%`);
  }

  function resetTilt() {
    tiltPoint = null;
    if (tiltFrame) cancelAnimationFrame(tiltFrame);
    tiltFrame = 0;
    artTilt.classList.remove("is-tilting");
    artTilt.style.setProperty("--tilt-x", "0deg");
    artTilt.style.setProperty("--tilt-y", "0deg");
  }

  artFrame.addEventListener("pointermove", (event) => {
    if (!motionAllowed() || event.pointerType === "touch") return;
    const rect = artFrame.getBoundingClientRect();
    if (rect.width === 0) return;
    tiltPoint = {
      x: clamp((event.clientX - rect.left) / rect.width - 0.5, -0.5, 0.5),
      y: clamp((event.clientY - rect.top) / rect.height - 0.5, -0.5, 0.5),
    };
    artTilt.classList.add("is-tilting");
    if (!tiltFrame) tiltFrame = requestAnimationFrame(applyTilt);
  });
  artFrame.addEventListener("pointerleave", resetTilt);

  // Keyboard feedback bezel ----------------------------------------------------

  function showOsd(icon, text) {
    setUseIcon(artOsdIcon, icon);
    artOsdText.textContent = text;
    window.clearTimeout(osdTimer);
    restartClass(artOsd, "is-visible");
    osdTimer = window.setTimeout(() => artOsd.classList.remove("is-visible"), 900);
  }

  // Status toast --------------------------------------------------------------

  const TOAST_ICONS = { info: "info", success: "check", error: "alert" };

  function showMessage(message, kind = "error", milliseconds = 0) {
    window.clearTimeout(actionTimer);
    window.clearTimeout(actionHideTimer);
    const tone = TOAST_ICONS[kind] ? kind : "info";
    const duration = milliseconds || (tone === "error" ? 5600 : 3400);
    actionMessage.dataset.kind = tone;
    actionMessage.style.setProperty("--toast-ms", `${duration}ms`);
    setUseIcon(toastIcon, TOAST_ICONS[tone]);
    toastText.textContent = message;
    actionMessage.hidden = false;
    actionMessage.classList.remove("is-visible");
    void actionMessage.offsetWidth;
    actionMessage.classList.add("is-visible");
    actionTimer = window.setTimeout(() => {
      actionMessage.classList.remove("is-visible");
      actionHideTimer = window.setTimeout(() => {
        if (!actionMessage.classList.contains("is-visible")) actionMessage.hidden = true;
      }, motionAllowed() ? 240 : 0);
    }, duration);
  }

  async function command(name, args) {
    try {
      await invoke(name, args);
      return true;
    } catch (error) {
      showMessage(errorText(error), "error");
      return false;
    }
  }

  // View transitions -----------------------------------------------------------

  // Runs `update` inside a same-document view transition when the platform
  // supports it and motion is allowed. `named` pairs elements by
  // view-transition-name: `before` entries are named in the old state,
  // `after` entries in the new one. Returns false when it ran immediately.
  let viewTransitionCleanup = null;

  function runViewTransition(kind, update, { before = [], after = [] } = {}) {
    if (!motionAllowed() || typeof document.startViewTransition !== "function" || document.hidden) {
      update();
      return false;
    }
    if (viewTransitionCleanup) viewTransitionCleanup();
    const usable = (element) => element && element.isConnected && element.getClientRects().length > 0;
    const named = [];
    const setName = ([element, name]) => {
      if (!element) return;
      element.style.viewTransitionName = name;
      named.push(element);
    };
    const clearNames = () => named.forEach((element) => {
      element.style.viewTransitionName = "";
    });
    document.documentElement.dataset.vt = kind;
    before.filter(([element]) => usable(element)).forEach(setName);
    const cleanup = () => {
      clearNames();
      if (document.documentElement.dataset.vt === kind) delete document.documentElement.dataset.vt;
      if (viewTransitionCleanup === cleanup) viewTransitionCleanup = null;
    };
    viewTransitionCleanup = cleanup;
    let transition;
    try {
      transition = document.startViewTransition(() => {
        clearNames();
        update();
        after.filter(([element]) => usable(element)).forEach(setName);
      });
    } catch {
      cleanup();
      update();
      return false;
    }
    transition.finished.finally(cleanup);
    return true;
  }

  // Modal panels and accessibility --------------------------------------------

  function topPanelEntry() {
    return panelStack[panelStack.length - 1] || null;
  }

  function isPanelOpen(element) {
    return panelStack.some((entry) => entry.el === element);
  }

  function applyLayerInertState() {
    const top = topPanelEntry()?.el || null;
    sourcePanel.inert = Boolean(top);
    if (top) {
      playerView.inert = true;
      overlay.inert = true;
      for (const panel of panels) panel.inert = panel !== top;
      return;
    }
    if (onboardingActive || sourceActive) {
      playerView.inert = true;
      overlay.inert = true;
      for (const panel of panels) panel.inert = true;
      return;
    }
    playerView.inert = !overlay.hidden;
    overlay.inert = false;
    for (const panel of panels) panel.inert = false;
  }

  function syncPanelsUi() {
    applyLayerInertState();
    const top = topPanelEntry();
    titlebarBack.hidden = !top && !immersive;
    const backLabel = top ? "Go back" : "Exit immersive view";
    if (titlebarBack.getAttribute("aria-label") !== backLabel) {
      titlebarBack.setAttribute("aria-label", backLabel);
      titlebarBack.title = top ? "Go back (Esc)" : "Exit immersive view (Esc)";
    }
    currentView = top ? top.el.dataset.panel || "player" : sourceActive ? "source" : "player";
    if (app.dataset.view !== currentView) app.dataset.view = currentView;
    applyViewTone(currentView);
  }

  function focusableElements(container) {
    const selector = [
      "button:not([disabled])",
      "input:not([disabled])",
      "select:not([disabled])",
      "textarea:not([disabled])",
      "a[href]",
      "[tabindex]:not([tabindex=\"-1\"])",
    ].join(",");
    return Array.from(container.querySelectorAll(selector)).filter(
      (element) => element.getClientRects().length > 0 && !element.closest("[inert]"),
    );
  }

  function showPanel(element, { returnFocus = null, initialFocus = null } = {}) {
    if (isPanelOpen(element)) return;
    if (immersive) setImmersive(false, { animate: false });
    const existingTimer = panelTimers.get(element);
    if (existingTimer) {
      window.clearTimeout(existingTimer);
      panelTimers.delete(element);
    }
    const focusOrigin =
      returnFocus && returnFocus instanceof HTMLElement
        ? returnFocus
        : document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
    panelStack.push({ el: element, returnFocus: focusOrigin });
    const origin = PANEL_ORIGINS.get(element);
    const badge = element.querySelector(".panel-icon");
    const reveal = (instant) => {
      element.hidden = false;
      element.classList.toggle("via-vt", instant);
      if (instant) {
        element.classList.add("is-instant");
        element.dataset.state = "open";
      } else {
        element.dataset.state = "opening";
        void element.offsetWidth;
        element.dataset.state = "open";
      }
      syncPanelsUi();
    };
    const usedTransition = runViewTransition("forward", () => reveal(true), {
      before: [[origin, "panel-icon"]],
      after: [[badge, "panel-icon"]],
    });
    if (!usedTransition) reveal(false);
    const target = initialFocus || element;
    window.requestAnimationFrame(() => {
      window.requestAnimationFrame(() => {
        element.classList.remove("is-instant");
        if (topPanelEntry()?.el === element && !element.hidden) {
          target.focus({ preventScroll: true });
        }
      });
    });
  }

  function hidePanel(element, { immediate = false, restoreFocus = true } = {}) {
    const index = panelStack.findIndex((entry) => entry.el === element);
    if (index < 0) return;
    const [entry] = panelStack.splice(index, 1);
    const existingTimer = panelTimers.get(element);
    if (existingTimer) {
      window.clearTimeout(existingTimer);
      panelTimers.delete(element);
    }
    const finish = () => {
      if (isPanelOpen(element)) return;
      element.hidden = true;
      element.dataset.state = "";
      element.classList.remove("is-instant", "via-vt");
      panelTimers.delete(element);
      if (restoreFocus) {
        const candidate = entry.returnFocus;
        const candidateUsable =
          candidate &&
          candidate.isConnected &&
          candidate.getClientRects().length > 0 &&
          !candidate.closest("[hidden]") &&
          !candidate.closest("[inert]");
        const fallback =
          element === settingsPanel && settingsOpen.getClientRects().length > 0
            ? settingsOpen
            : null;
        const target = candidateUsable ? candidate : fallback;
        if (target) target.focus({ preventScroll: true });
      }
    };
    if (immediate || !motionAllowed()) {
      syncPanelsUi();
      element.dataset.state = "";
      finish();
      return;
    }
    const origin = PANEL_ORIGINS.get(element);
    const badge = element.querySelector(".panel-icon");
    const usedTransition = runViewTransition(
      "back",
      () => {
        syncPanelsUi();
        finish();
      },
      { before: [[badge, "panel-icon"]], after: [[origin, "panel-icon"]] },
    );
    if (usedTransition) return;
    syncPanelsUi();
    element.dataset.state = "closing";
    const timer = window.setTimeout(finish, 215);
    panelTimers.set(element, timer);
  }

  function clearPanelsImmediate() {
    while (panelStack.length) {
      const entry = panelStack.pop();
      const timer = panelTimers.get(entry.el);
      if (timer) window.clearTimeout(timer);
      panelTimers.delete(entry.el);
      entry.el.hidden = true;
      entry.el.dataset.state = "";
    }
    syncPanelsUi();
  }

  function setOverlayShown(show) {
    window.clearTimeout(overlayHideTimer);
    if (show) {
      const needsEnter = overlay.hidden || !overlay.classList.contains("is-visible");
      overlay.hidden = false;
      if (needsEnter) {
        overlay.classList.remove("is-visible");
        void overlay.offsetWidth;
        overlay.classList.add("is-visible");
      }
      applyLayerInertState();
      return;
    }
    if (overlay.hidden) return;
    overlay.classList.remove("is-visible");
    applyLayerInertState();
    if (!motionAllowed()) {
      overlay.hidden = true;
      applyLayerInertState();
      return;
    }
    overlayHideTimer = window.setTimeout(() => {
      if (!overlay.classList.contains("is-visible")) {
        overlay.hidden = true;
        applyLayerInertState();
      }
    }, 230);
  }

  function renderOverlay(next) {
    if (next.status === "starting") {
      overlay.classList.remove("error");
      overlayTitle.textContent = "Starting OxyTune…";
      overlayText.textContent =
        next.source === "local"
          ? "Reading the audio files in your music folder."
          : "Connecting to Spotify and preparing your shuffled playlist.";
      retryButton.hidden = true;
      retryButton.disabled = false;
      overlaySettings.hidden = true;
      setOverlayShown(true);
    } else if (next.status === "error") {
      overlay.classList.add("error");
      overlayTitle.textContent = "Playback unavailable";
      overlayText.textContent = next.error || "OxyTune could not start the playback engine.";
      retryButton.hidden = false;
      retryButton.disabled = false;
      overlaySettings.hidden = false;
      setOverlayShown(true);
    } else {
      overlaySettings.hidden = true;
      setOverlayShown(false);
    }
  }

  function trapFocusWithin(container, event) {
    const focusable = focusableElements(container);
    if (!focusable.length) {
      event.preventDefault();
      container.focus({ preventScroll: true });
      return;
    }
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    const active = document.activeElement;
    if (active === container) {
      event.preventDefault();
      (event.shiftKey ? last : first).focus({ preventScroll: true });
      return;
    }
    if (event.shiftKey) {
      if (active === first || !container.contains(active)) {
        event.preventDefault();
        last.focus({ preventScroll: true });
      }
    } else if (active === last || !container.contains(active)) {
      event.preventDefault();
      first.focus({ preventScroll: true });
    }
  }

  function trapModalFocus(event) {
    const entry = topPanelEntry();
    if (!entry) return;
    trapFocusWithin(entry.el, event);
  }

  function goBack() {
    const top = topPanelEntry();
    if (!top) {
      if (immersive) setImmersive(false);
      return;
    }
    if (top.el === playlistPicker) {
      closePlaylistPicker();
      return;
    }
    if (top.el === settingsPanel) {
      closeSettings();
      return;
    }
    if (top.el === queuePanel) {
      closeQueuePanel();
      return;
    }
    if (top.el === searchPanel) {
      closeSearchPanel();
      return;
    }
    if (top.el === sleepPanel) {
      closeSleepPanel();
      return;
    }
    hidePanel(top.el);
  }

  // Music source ----------------------------------------------------------------

  const isLocal = () => state?.source === "local";

  function showSourceError(message) {
    sourceError.textContent = message;
    sourceError.hidden = !message;
  }

  function setSourceBusy(busy) {
    sourceBusy = busy;
    sourcePanel.classList.toggle("is-busy", busy);
    sourcePanel.setAttribute("aria-busy", String(busy));
  }

  function showSourceFolderStep() {
    sourceFolder.value = sourceFolder.value || sourceFolderSaved;
    sourceFolderForm.hidden = false;
    sourceChangeFolder.hidden = true;
    sourceBrowse.focus({ preventScroll: true });
    sourceFolderForm.scrollIntoView({ block: "nearest" });
  }

  // The settings can change while the question is on screen.
  function renderSourceSettings(settings) {
    sourceFolderSaved = settings?.localFolder || "";
    sourceRemember.checked = settings ? settings.askSourceOnLaunch === false : false;
    sourceLocalDetail.textContent = sourceFolderSaved || "Music saved on this computer";
    sourceLocalDetail.title = sourceFolderSaved;
    sourceFolder.value = sourceFolderSaved;
    sourceChangeFolder.hidden = !sourceFolderSaved || !sourceFolderForm.hidden;
  }

  function startSourceChooser() {
    if (sourceActive) return;
    sourceActive = true;
    if (panelStack.length) clearPanelsImmediate();
    if (immersive) setImmersive(false, { animate: false });
    setSourceBusy(false);
    showSourceError("");
    sourceFolderForm.hidden = true;
    sourcePanel.hidden = false;
    sourcePanel.dataset.state = "opening";
    void sourcePanel.offsetWidth;
    sourcePanel.dataset.state = "open";
    syncPanelsUi();
    invoke("get_settings")
      .then((settings) => {
        renderSourceSettings(settings);
        const preferred = settings.musicSource === "local" ? sourceLocal : sourceSpotify;
        if (sourceActive && !panelStack.length) preferred.focus({ preventScroll: true });
      })
      .catch((error) => showSourceError(errorText(error)));
  }

  function finishSourceChooser() {
    if (!sourceActive) return;
    sourceActive = false;
    sourcePanel.dataset.state = "closing";
    syncPanelsUi();
    window.setTimeout(() => {
      if (!sourceActive) sourcePanel.hidden = true;
    }, motionAllowed() ? 215 : 0);
  }

  async function chooseSource(source, folder = null) {
    if (sourceBusy) return;
    setSourceBusy(true);
    showSourceError("");
    try {
      await invoke("choose_source", { source, folder, remember: sourceRemember.checked });
    } catch (error) {
      setSourceBusy(false);
      showSourceError(errorText(error));
      if (source === "local") showSourceFolderStep();
    }
  }

  // Fills `input` with the folder picked in the system dialog.
  async function browseFolder(input, button, onError) {
    button.disabled = true;
    try {
      const folder = await invoke("pick_local_folder", { current: input.value.trim() || null });
      if (folder) input.value = folder;
      return folder;
    } catch (error) {
      onError(errorText(error));
      return null;
    } finally {
      button.disabled = false;
    }
  }

  // Wording that depends on where the music comes from.
  function applySourceTexts(source) {
    const local = source === "local";
    const collection = local ? "music" : "playlist";
    if (app.dataset.source === (source || "")) return;
    app.dataset.source = source || "";
    searchOpen.setAttribute("aria-label", `Search ${collection}`);
    searchOpen.title = `Search ${collection} (/)`;
    $("search-title").textContent = `Search ${collection}`;
    $("search-kicker").textContent = local ? "Your music folder" : "Your playlist";
    searchRefresh.hidden = !local;
    playlistSearch.setAttribute("aria-label", local ? "Search your music folder" : "Search this playlist");
    searchResults.setAttribute("aria-label", local ? "Music folder search results" : "Playlist search results");
  }

  // Skipped files are mentioned once, and again only when the folder changed.
  // The page is created anew for every window, so the last notice is stored.
  const NOTICE_KEY = "oxytune-library-notice";

  function showLibraryNotice(notice) {
    if (!notice || notice === shownNotice) return;
    shownNotice = notice;
    try {
      if (localStorage.getItem(NOTICE_KEY) === notice) return;
      localStorage.setItem(NOTICE_KEY, notice);
    } catch {
      // Without storage the notice is shown once per window.
    }
    showMessage(notice, "info", 8000);
  }

  // First-run tour and mandatory playlist onboarding --------------------------

  function setOnboardingView(view) {
    currentView = view;
    if (app.dataset.view !== view) app.dataset.view = view;
    applyViewTone(view);
  }

  function buildTourDots() {
    tourDots.replaceChildren();
    TOUR_STEPS.forEach(() => {
      const dot = document.createElement("span");
      dot.className = "tour-dot";
      tourDots.append(dot);
    });
  }

  function positionTourStep() {
    const step = TOUR_STEPS[onboardingIndex];
    if (!step) return;
    const layerRect = tourOverlay.getBoundingClientRect();
    const rects = step.targets
      .map((id) => $(id)?.getBoundingClientRect())
      .filter((rect) => rect && rect.width > 0 && rect.height > 0);
    if (!rects.length || layerRect.width === 0) return;
    const padding = 7;
    const rawLeft = Math.min(...rects.map((rect) => rect.left)) - layerRect.left;
    const rawRight = Math.max(...rects.map((rect) => rect.right)) - layerRect.left;
    const rawTop = Math.min(...rects.map((rect) => rect.top)) - layerRect.top;
    const rawBottom = Math.max(...rects.map((rect) => rect.bottom)) - layerRect.top;
    const holeLeft = Math.max(4, rawLeft - padding);
    const holeTop = Math.max(4, rawTop - padding);
    const holeRight = Math.min(layerRect.width - 4, rawRight + padding);
    const holeBottom = Math.min(layerRect.height - 4, rawBottom + padding);
    const holeWidth = Math.max(0, holeRight - holeLeft);
    const holeHeight = Math.max(0, holeBottom - holeTop);

    tourScrims.top.style.height = `${holeTop}px`;
    tourScrims.bottom.style.top = `${holeBottom}px`;
    tourScrims.left.style.top = `${holeTop}px`;
    tourScrims.left.style.width = `${holeLeft}px`;
    tourScrims.left.style.height = `${holeHeight}px`;
    tourScrims.right.style.top = `${holeTop}px`;
    tourScrims.right.style.left = `${holeRight}px`;
    tourScrims.right.style.height = `${holeHeight}px`;
    tourRing.style.left = `${holeLeft}px`;
    tourRing.style.top = `${holeTop}px`;
    tourRing.style.width = `${holeWidth}px`;
    tourRing.style.height = `${holeHeight}px`;

    const margin = 16;
    const gap = 18;
    const cardWidth = tourCard.offsetWidth;
    const cardHeight = tourCard.offsetHeight;
    const cardLeft = clamp(holeLeft, margin, Math.max(margin, layerRect.width - margin - cardWidth));
    let cardTop = holeBottom + gap;
    if (cardTop + cardHeight > layerRect.height - margin) {
      cardTop = Math.max(margin, holeTop - gap - cardHeight);
    }
    tourCard.style.left = `${Math.round(cardLeft)}px`;
    tourCard.style.top = `${Math.round(cardTop)}px`;
  }

  function renderTourStep(index, { animate = true } = {}) {
    const step = TOUR_STEPS[index];
    if (!step) return;
    onboardingIndex = index;
    tourTitle.textContent = step.title;
    tourText.textContent = step.text;
    tourCounter.textContent = `${index + 1} / ${TOUR_STEPS.length}`;
    Array.from(tourDots.children).forEach((dot, dotIndex) => {
      dot.classList.toggle("is-active", dotIndex === index);
      dot.classList.toggle("is-done", dotIndex < index);
    });
    positionTourStep();
    if (animate && motionAllowed()) {
      tourCopy.animate(
        [
          { opacity: 0, transform: "translateY(6px)" },
          { opacity: 1, transform: "translateY(0)" },
        ],
        { duration: 240, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
      );
    }
  }

  function startTour() {
    onboardingActive = true;
    onboardingPhase = "tour";
    window.clearTimeout(onboardingPickerHideTimer);
    titlebarBack.hidden = true;
    setOnboardingView("player");
    onboardingLayer.hidden = false;
    app.dataset.tour = "active";
    onboardingPicker.hidden = true;
    onboardingPicker.dataset.state = "opening";
    tourOverlay.hidden = false;
    tourOverlay.dataset.state = "opening";
    tourOverlay.classList.add("tour-no-transition");
    tourNext.disabled = false;
    tourSkip.disabled = false;
    buildTourDots();
    renderTourStep(0, { animate: false });
    void tourOverlay.offsetWidth;
    tourOverlay.classList.remove("tour-no-transition");
    applyLayerInertState();
    window.requestAnimationFrame(() => {
      if (!onboardingActive || onboardingPhase !== "tour") return;
      tourOverlay.dataset.state = "open";
      tourOverlay.focus({ preventScroll: true });
    });
  }

  function startOnboardingPicker({ fromTour = false } = {}) {
    onboardingPhase = "picker";
    onboardingSelecting = false;
    titlebarBack.hidden = true;
    onboardingPickerError.hidden = true;
    onboardingPickerSearch.value = "";
    onboardingManual.open = false;
    setOnboardingView("picker");
    onboardingLayer.hidden = false;
    delete app.dataset.tour;
    onboardingPicker.hidden = false;
    onboardingPicker.classList.remove("is-busy");
    onboardingPicker.dataset.state = "opening";
    void onboardingPicker.offsetWidth;
    applyLayerInertState();
    window.requestAnimationFrame(() => {
      if (!onboardingActive || onboardingPhase !== "picker") return;
      onboardingPicker.dataset.state = "open";
      if (document.activeElement !== onboardingPickerSearch) {
        const target = onboardingPickerSearch.disabled ? onboardingPicker : onboardingPickerSearch;
        target.focus({ preventScroll: true });
      }
    });
    loadOnboardingPlaylists();
    window.clearTimeout(onboardingPickerHideTimer);
    if (fromTour) {
      onboardingPickerHideTimer = window.setTimeout(() => {
        if (!onboardingActive) return;
        tourOverlay.hidden = true;
        tourOverlay.dataset.state = "opening";
      }, 320);
    } else {
      tourOverlay.hidden = true;
      tourOverlay.dataset.state = "opening";
    }
  }

  function setOnboardingPickerBusy(busy) {
    onboardingSelecting = busy;
    onboardingPicker.classList.toggle("is-busy", busy);
    onboardingPickerList.classList.toggle("is-busy", busy);
    onboardingPickerSearch.disabled = busy;
    onboardingPickerRefresh.disabled = busy;
    onboardingPlaylistLink.disabled = busy;
    onboardingPlaylistUseLink.disabled = busy;
    onboardingPickerList.querySelectorAll("button").forEach((button) => {
      button.disabled = busy;
    });
  }

  async function loadOnboardingPlaylists() {
    if (onboardingLoading || onboardingSelecting || !onboardingActive) return;
    const request = ++onboardingRequest;
    onboardingLoading = true;
    onboardingPlaylists = [];
    onboardingPickerError.hidden = true;
    setLoadingStatus(onboardingPickerStatus, "Loading your playlists…");
    renderSkeleton(onboardingPickerList, "playlist", 5);
    onboardingPickerSearch.disabled = true;
    onboardingPickerRefresh.disabled = true;
    try {
      const result = await invoke("list_user_playlists");
      if (request !== onboardingRequest || !onboardingActive) return;
      onboardingPlaylists = Array.isArray(result) ? result : [];
      clearLoadingStatus(onboardingPickerStatus);
      renderOnboardingPlaylists(true);
    } catch (error) {
      if (request !== onboardingRequest || !onboardingActive) return;
      clearLoadingStatus(onboardingPickerStatus);
      onboardingPickerList.replaceChildren();
      onboardingPickerStatus.hidden = true;
      onboardingPickerErrorText.textContent = errorText(error);
      onboardingPickerError.hidden = false;
    } finally {
      if (request === onboardingRequest) {
        onboardingLoading = false;
        if (!onboardingSelecting) {
          onboardingPickerSearch.disabled = false;
          onboardingPickerRefresh.disabled = false;
          if (
            onboardingActive &&
            onboardingPhase === "picker" &&
            (document.activeElement === onboardingPicker || document.activeElement === document.body)
          ) {
            onboardingPickerSearch.focus({ preventScroll: true });
          }
        }
      }
    }
  }

  function renderOnboardingPlaylists(animate = false) {
    onboardingPickerError.hidden = true;
    onboardingPickerList.replaceChildren();
    if (!onboardingPlaylists.length) {
      onboardingPickerStatus.hidden = false;
      onboardingPickerStatus.textContent =
        "No playlists found in this Spotify account. Add or follow one in Spotify, then refresh.";
      return;
    }
    const query = onboardingPickerSearch.value.trim().toLowerCase();
    const filtered = onboardingPlaylists.filter((playlist) => {
      if (!query) return true;
      return `${playlist.name || ""} ${playlist.owner || ""}`.toLowerCase().includes(query);
    });
    if (!filtered.length) {
      onboardingPickerStatus.hidden = false;
      onboardingPickerStatus.textContent = `No playlists match “${onboardingPickerSearch.value.trim()}”.`;
      return;
    }
    onboardingPickerStatus.hidden = true;
    for (const playlist of filtered) {
      const count = Number(playlist.trackCount) || 0;
      const item = document.createElement("li");
      item.dataset.rowKey = playlist.id || String(playlist.name || "");
      const button = document.createElement("button");
      button.type = "button";
      button.className = "playlist-option onboarding-playlist-option";
      button.title = `Use ${playlist.name || "this playlist"}`;

      const art = document.createElement("span");
      art.className = "playlist-option-art";
      art.setAttribute("aria-hidden", "true");
      art.textContent = Array.from(String(playlist.name || "").trim())[0]?.toUpperCase() || "♪";
      if (playlist.imageUrl) {
        attachPlaylistCover(art, playlist.imageUrl);
      }

      const copy = document.createElement("span");
      copy.className = "playlist-option-copy";
      const name = marqueeText("strong", playlist.name || "Untitled playlist");
      const meta = document.createElement("small");
      meta.textContent = `${count} item${count === 1 ? "" : "s"} · ${playlist.owner || "Spotify"}`;
      copy.append(name, meta);

      const arrow = document.createElement("span");
      arrow.className = "playlist-option-check";
      arrow.setAttribute("aria-hidden", "true");
      arrow.innerHTML = iconMarkup("chevron-right");

      button.append(art, copy, arrow);
      button.addEventListener("pointerenter", () => measureRowMarquees(button), { once: true });
      button.addEventListener("click", () => chooseOnboardingPlaylist(playlist));
      item.append(button);
      onboardingPickerList.append(item);
    }
    if (animate) animateRenderedRows(onboardingPickerList, new Map(), 6);
  }

  async function chooseOnboardingPlaylist(playlist) {
    if (onboardingSelecting || !onboardingActive || onboardingPhase !== "picker") return;
    setOnboardingPickerBusy(true);
    onboardingPickerError.hidden = true;
    onboardingPickerStatus.hidden = false;
    onboardingPickerStatus.textContent = `Loading ${playlist.name || "playlist"}…`;
    try {
      const current = await invoke("get_settings");
      if (!onboardingActive) return;
      const next = { ...current, playlist: playlist.id, onboardingCompleted: true };
      await invoke("save_settings", { settings: next });
      settingsOnboardingCompleted = true;
      if (!onboardingActive) return;
      onboardingPhase = "launching";
      onboardingPickerStatus.textContent = "Starting OxyTune…";
      if (state && state.status !== "setup") finishOnboardingUi();
    } catch (error) {
      if (!onboardingActive) return;
      setOnboardingPickerBusy(false);
      onboardingPickerStatus.hidden = true;
      onboardingPickerErrorText.textContent = errorText(error);
      onboardingPickerError.hidden = false;
    }
  }

  async function finishTour() {
    if (onboardingPhase !== "tour") return;
    onboardingPhase = "leaving-tour";
    tourNext.disabled = true;
    tourSkip.disabled = true;
    try {
      await invoke("complete_onboarding");
      settingsOnboardingCompleted = true;
    } catch (error) {
      showMessage(errorText(error));
    }
    if (!onboardingActive) return;
    tourOverlay.dataset.state = "closing";
    startOnboardingPicker({ fromTour: true });
  }

  function finishOnboardingUi() {
    if (!onboardingActive) return;
    onboardingActive = false;
    onboardingBooting = false;
    onboardingPhase = "idle";
    delete app.dataset.tour;
    onboardingRequest += 1;
    onboardingLoading = false;
    window.clearTimeout(onboardingPickerHideTimer);
    onboardingLayer.hidden = true;
    tourOverlay.hidden = true;
    tourOverlay.dataset.state = "opening";
    tourOverlay.classList.remove("tour-no-transition");
    onboardingPicker.hidden = true;
    onboardingPicker.dataset.state = "opening";
    setOnboardingPickerBusy(false);
    syncPanelsUi();
  }

  async function ensureOnboardingStarted() {
    if (onboardingActive || onboardingBooting || state?.status !== "setup") return;
    onboardingBooting = true;
    try {
      const settings = await invoke("get_settings");
      if (onboardingActive || state?.status !== "setup") return;
      if (settings.onboardingCompleted) {
        onboardingActive = true;
        startOnboardingPicker({ fromTour: false });
      } else {
        startTour();
      }
    } catch (error) {
      if (onboardingActive || state?.status !== "setup") return;
      showMessage(errorText(error));
      startTour();
    } finally {
      onboardingBooting = false;
    }
  }

  // Settings ------------------------------------------------------------------

  function clearInvalidFields() {
    settingsForm.querySelectorAll("[aria-invalid=\"true\"]").forEach((field) => {
      field.removeAttribute("aria-invalid");
    });
  }

  function populateSettings(settings) {
    settingsForm.querySelectorAll('input[name="music-source"]').forEach((input) => {
      input.checked = input.value === (settings.musicSource === "local" ? "local" : "spotify");
    });
    $("setting-ask-source").checked = settings.askSourceOnLaunch !== false;
    $("setting-local-folder").value = settings.localFolder || "";
    renderSettingsSource();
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
    $("setting-audio-quality").value = settings.audioQuality || "auto";
    const material = normalizeMaterial(settings.windowMaterial);
    settingsForm.querySelectorAll('input[name="window-material"]').forEach((input) => {
      input.checked = input.value === material;
    });
    settingsOnboardingCompleted = Boolean(settings.onboardingCompleted);
    selectedPlaylistLabel.hidden = true;
    selectedPlaylistLabel.textContent = "";
    settingsScroll.scrollTop = 0;
  }

  function selectedMusicSource() {
    const checked = settingsForm.querySelector('input[name="music-source"]:checked');
    return checked?.value === "local" ? "local" : "spotify";
  }

  // Only the settings of the selected source are shown and checked.
  function renderSettingsSource() {
    const source = selectedMusicSource();
    settingsForm.querySelectorAll(".settings-section[data-source]").forEach((section) => {
      section.hidden = section.dataset.source !== source;
    });
    const local = source === "local";
    $("sync-heading").textContent = local ? "Folder updates" : "Playlist sync";
    $("sync-label").textContent = local
      ? "Check the music folder every"
      : "Check the playlist snapshot every";
    $("sync-hint").textContent = local
      ? "While music plays, new and removed files update the queue without interrupting it. 90 seconds is the default."
      : "The snapshot is also checked on every track change. 90 seconds is the default.";
  }

  function collectSettings() {
    const invalid = (fieldId, message) => {
      const error = new Error(message);
      error.fieldId = fieldId;
      return error;
    };
    const poll = Number($("setting-sync-interval").value);
    if (!Number.isInteger(poll) || poll < 1 || poll > 3600) {
      throw invalid("setting-sync-interval", "The check interval must be a whole number from 1 to 3600 seconds.");
    }
    const musicSource = selectedMusicSource();
    const required = musicSource === "local" ? [
      ["setting-local-folder", "Choose the folder that contains your music."],
    ] : [
      ["setting-playlist", "A playlist ID, URI, or URL is required."],
      ["setting-client-id", "A Spotify Client ID is required."],
      ["setting-redirect-uri", "An OAuth redirect URI is required."],
      ["setting-soloist-bin", "The Spotify Soloist executable path is required."],
    ];
    for (const [id, message] of required) {
      if (!$(id).value.trim()) throw invalid(id, message);
    }
    return {
      musicSource,
      askSourceOnLaunch: $("setting-ask-source").checked,
      localFolder: $("setting-local-folder").value.trim(),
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
      windowMaterial: normalizeMaterial(
        settingsForm.querySelector('input[name="window-material"]:checked')?.value,
      ),
      audioQuality: $("setting-audio-quality").value,
      onboardingCompleted: settingsOnboardingCompleted,
    };
  }

  function normalizeMaterial(value) {
    return value === "mica" || value === "acrylic" ? value : "solid";
  }

  function applyMaterial(value) {
    windowMaterial = normalizeMaterial(value);
    document.documentElement.dataset.material = windowMaterial;
  }

  function showSettingsError(message, fieldId = null) {
    clearInvalidFields();
    settingsError.textContent = message;
    settingsError.hidden = false;
    if (fieldId) {
      const field = $(fieldId);
      if (field) {
        field.setAttribute("aria-invalid", "true");
        field.focus({ preventScroll: false });
      }
    }
  }

  async function openSettings() {
    if (isPanelOpen(settingsPanel)) return;
    const returnFocus = document.activeElement;
    settingsError.hidden = true;
    clearInvalidFields();
    if (panelStack.length) clearPanelsImmediate();
    try {
      const current = await invoke("get_settings");
      if (panelStack.length) return;
      populateSettings(current);
      showPanel(settingsPanel, {
        returnFocus,
        initialFocus: settingsForm.querySelector('input[name="music-source"]:checked'),
      });
    } catch (error) {
      showMessage(errorText(error));
    }
  }

  function closeSettings() {
    if (isPanelOpen(playlistPicker)) {
      playlistPickerError.hidden = true;
      hidePanel(playlistPicker, { immediate: true, restoreFocus: false });
    }
    if (isPanelOpen(settingsPanel)) hidePanel(settingsPanel);
  }

  // Playlist picker -----------------------------------------------------------

  function playlistIdFromInput(value) {
    const trimmed = value.trim();
    if (trimmed.startsWith("spotify:playlist:")) {
      return trimmed.slice("spotify:playlist:".length);
    }
    const match = trimmed.match(/open\.spotify\.com\/(?:intl-[a-z]+\/)?playlist\/([A-Za-z0-9]+)/);
    return match ? match[1] : trimmed;
  }

  function captureRowPositions(container) {
    const positions = new Map();
    for (const row of container.children) {
      const key = row.dataset.rowKey;
      if (key) positions.set(key, row.getBoundingClientRect().top);
    }
    return positions;
  }

  function animateRenderedRows(container, previousPositions, maxStagger = 6) {
    if (!motionAllowed()) return;
    let newRowIndex = 0;
    for (const row of container.children) {
      const key = row.dataset.rowKey;
      const oldTop = key ? previousPositions.get(key) : undefined;
      const newTop = row.getBoundingClientRect().top;
      if (oldTop !== undefined) {
        const delta = oldTop - newTop;
        if (Math.abs(delta) > 1) {
          row.animate(
            [{ transform: `translateY(${delta}px)` }, { transform: "translateY(0)" }],
            { duration: 220, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
          );
        }
      } else if (newRowIndex < maxStagger) {
        row.animate(
          [
            { opacity: 0, transform: "translateY(8px)" },
            { opacity: 1, transform: "translateY(0)" },
          ],
          {
            duration: 240,
            delay: newRowIndex * 26,
            easing: "cubic-bezier(0.22, 1, 0.36, 1)",
            fill: "backwards",
          },
        );
        newRowIndex += 1;
      }
    }
  }

  function renderPlaylistOptions(fresh = false) {
    if (playlistsLoading) return;
    const previousPositions = fresh === true ? new Map() : captureRowPositions(playlistPickerList);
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
      item.dataset.rowKey = playlist.id || String(playlist.name || "");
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
        // Thumbnails go through the validated cover cache so the webview never
        // fetches a playlist image URL directly.
        attachPlaylistCover(art, playlist.imageUrl);
      }

      const copy = document.createElement("span");
      copy.className = "playlist-option-copy";
      const name = marqueeText("strong", playlist.name || "Untitled playlist");
      const meta = document.createElement("small");
      meta.textContent = `${count} item${count === 1 ? "" : "s"} · ${playlist.owner || "Spotify"}`;
      copy.append(name, meta);

      const check = document.createElement("span");
      check.className = "playlist-option-check";
      check.setAttribute("aria-hidden", "true");
      check.innerHTML = iconMarkup("check");

      button.append(art, copy, check);
      button.addEventListener("pointerenter", () => measureRowMarquees(button), { once: true });
      button.addEventListener("click", () => choosePlaylist(playlist));
      item.append(button);
      playlistPickerList.append(item);
    }
    animateRenderedRows(playlistPickerList, previousPositions);
  }

  function choosePlaylist(playlist) {
    $("setting-playlist").value = playlist.id;
    $("setting-playlist").removeAttribute("aria-invalid");
    const count = Number(playlist.trackCount) || 0;
    selectedPlaylistLabel.textContent = `Selected: ${playlist.name} · ${count} item${count === 1 ? "" : "s"}`;
    selectedPlaylistLabel.hidden = false;
    closePlaylistPicker();
  }

  function closePlaylistPicker() {
    playlistPickerError.hidden = true;
    if (isPanelOpen(playlistPicker)) hidePanel(playlistPicker);
  }

  async function loadUserPlaylists() {
    if (playlistsLoading) return;
    playlistsLoading = true;
    userPlaylists = [];
    playlistPickerError.hidden = true;
    setLoadingStatus(playlistPickerStatus, "Loading your playlists…");
    renderSkeleton(playlistPickerList, "playlist", 5);
    playlistPickerSearch.disabled = true;
    playlistPickerRefresh.disabled = true;
    try {
      const result = await invoke("list_user_playlists");
      userPlaylists = Array.isArray(result) ? result : [];
      playlistsLoading = false;
      clearLoadingStatus(playlistPickerStatus);
      renderPlaylistOptions(true);
    } catch (error) {
      clearLoadingStatus(playlistPickerStatus);
      playlistPickerList.replaceChildren();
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
    playlistPickerError.hidden = true;
    playlistPickerSearch.value = "";
    playlistPickerBody.scrollTop = 0;
    showPanel(playlistPicker, {
      returnFocus: browsePlaylists,
      initialFocus: playlistPickerSearch,
    });
    loadUserPlaylists();
  }

  // Immersive view ------------------------------------------------------------

  function scheduleIdle() {
    window.clearTimeout(idleTimer);
    app.classList.remove("is-idle");
    if (!immersive) return;
    idleTimer = window.setTimeout(() => {
      if (immersive && !panelStack.length && !progressRange.classList.contains("is-active")) {
        app.classList.add("is-idle");
      }
    }, 2600);
  }

  function setImmersive(on, { animate = true } = {}) {
    if (on === immersive) return;
    if (on && (panelStack.length || onboardingActive || !state?.track)) return;
    const apply = () => {
      immersive = on;
      app.dataset.immersive = String(on);
      artFrame.setAttribute("aria-label", on ? "Close immersive view" : "Open immersive view");
      syncPanelsUi();
      resetTilt();
      if (on) scheduleIdle();
      window.requestAnimationFrame(refreshPlayerMarquees);
    };
    if (animate) {
      runViewTransition("immersive", apply, {
        before: [[artFrame, "art"]],
        after: [[artFrame, "art"]],
      });
    } else {
      apply();
    }
    window.clearTimeout(immersiveHintTimer);
    app.classList.remove("show-immersive-hint");
    if (on) {
      app.classList.add("show-immersive-hint");
      immersiveHintTimer = window.setTimeout(() => app.classList.remove("show-immersive-hint"), 2600);
      scheduleIdle();
    } else {
      window.clearTimeout(idleTimer);
      app.classList.remove("is-idle");
    }
  }

  // Playback controls and track information -----------------------------------

  function renderControls(next) {
    const ready = Boolean(next.track) && next.status !== "starting" && next.status !== "error";
    const setup = next.status === "setup";
    const buffering = next.status === "buffering";
    const playing = next.status === "playing";
    playPause.disabled = !ready;
    previousButton.disabled = !ready;
    nextButton.disabled = !ready;
    shuffleToggle.disabled = !ready && !setup;
    searchOpen.disabled = !ready && !setup;
    queueOpen.disabled = !ready && !setup;
    sleepOpen.disabled = !ready && !setup;
    progress.disabled = !ready || !next.track?.durationMs;
    progressRange.classList.toggle("is-disabled", progress.disabled);
    const previousState = playPause.dataset.state;
    playPause.dataset.state = buffering ? "buffering" : playing ? "playing" : "paused";
    if (playing && previousState !== "playing" && lastPlaybackStatus && motionAllowed()) {
      restartClass(playPause, "is-rippling");
    }
    lastPlaybackStatus = next.status || "";
    if (immersive && !next.track) setImmersive(false, { animate: false });
    const playLabel = buffering ? "Loading track" : playing ? "Pause" : "Play";
    playPause.setAttribute("aria-label", playLabel);
    playPause.title = playLabel;
    playPause.setAttribute("aria-busy", String(buffering));
    app.dataset.playback = next.status || "idle";
  }

  function renderShuffle(next) {
    const enabled = next.shuffleEnabled !== false;
    shuffleToggle.setAttribute("aria-pressed", String(enabled));
    shuffleToggle.title = enabled
      ? `Shuffle on: click to play in ${isLocal() ? "folder" : "playlist"} order`
      : "Shuffle off: click to shuffle playback";
  }

  function animateTrackText(direction = "fade") {
    trackTextAnimations.forEach((animation) => animation.cancel());
    trackTextAnimations = [];
    if (!motionAllowed()) return;
    const sign = direction === "next" ? 1 : direction === "previous" ? -1 : 0;
    const from = sign
      ? { opacity: 0, transform: `translateX(${sign * 22}px)`, filter: "blur(4px)" }
      : { opacity: 0, transform: "translateY(8px)", filter: "blur(3px)" };
    [titleEl, artistEl, albumEl].forEach((element, index) => {
      trackTextAnimations.push(
        element.animate(
          [from, { opacity: 1, transform: "translate(0, 0)", filter: "blur(0)" }],
          {
            duration: 520,
            delay: index * 45,
            easing: SPRING,
            fill: "backwards",
          },
        ),
      );
    });
  }

  function renderText(next) {
    let title;
    let artist;
    let album;
    if (next.track) {
      title = next.track.title;
      artist = next.track.artists?.length ? next.track.artists.join(", ") : "Unknown artist";
      album = next.track.album || (next.source === "local" ? "Local file" : "Spotify");
      if (next.fromSpotify) album = `${album} \u00b7 from your Spotify app`;
    } else {
      title = next.status === "setup" || next.status === "choosing" ? "Welcome to OxyTune" : "Preparing OxyTune…";
      artist = "\u00a0";
      album = "\u00a0";
    }
    const trackChanged = next.track
      ? next.track.uri !== lastTextTrackUri
      : lastTextTrackUri !== null;
    if (title === lastTitle && artist === lastArtist && album === lastAlbum && !trackChanged) return;
    setMarqueeText(titleEl, title);
    setMarqueeText(artistEl, artist);
    setMarqueeText(albumEl, album);
    titleEl.title = title;
    artistEl.title = artist;
    albumEl.title = album;
    lastTitle = title;
    lastArtist = artist;
    lastAlbum = album;
    lastTextTrackUri = next.track ? next.track.uri : null;
    if (next.track && trackChanged) animateTrackText(transitionDirection);
    refreshPlayerMarquees();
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

  function renderVolumeVisual(v) {
    volumeValue.textContent = String(v);
    setFill(volume, v);
    volumeRow.dataset.muted = String(v === 0);
    const level = v === 0 ? "0" : v < 50 ? "1" : "2";
    if (volumeRow.dataset.level !== level) volumeRow.dataset.level = level;
    const muteLabel = v === 0 ? "Restore volume" : "Mute";
    if (muteButton.getAttribute("aria-label") !== muteLabel) {
      muteButton.setAttribute("aria-label", muteLabel);
      muteButton.title = `${muteLabel} (M)`;
    }
  }

  function renderVolume(volumePercent) {
    const v = clamp(Math.round(volumePercent), 0, 100);
    // While the slider moves, it shows its own position; the engine's
    // state may still describe an earlier step.
    if (volumeDragging) return;
    volume.value = String(v);
    renderVolumeVisual(v);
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

  // The ring shows the remaining share of the timer. When the timer was set
  // outside this window, its length is rounded up to the next quarter hour.
  function sleepFraction(timer) {
    const endsAt = Number(timer.endsAtUnixMs || 0);
    const remainingMs = Math.max(0, endsAt - Date.now());
    if (sleepTotal.endsAt !== endsAt) {
      const known = pendingSleepTotalMs && Date.now() - pendingSleepTotalAt < 8000 ? pendingSleepTotalMs : 0;
      const quarter = 15 * 60 * 1000;
      sleepTotal = {
        endsAt,
        totalMs: known || Math.max(quarter, Math.ceil(remainingMs / quarter) * quarter),
      };
      pendingSleepTotalMs = 0;
    }
    return sleepTotal.totalMs > 0 ? clamp(remainingMs / sleepTotal.totalMs, 0, 1) : 0;
  }

  function renderSleep(next) {
    const timer = next?.sleepTimer || null;
    const active = Boolean(timer);
    const description = sleepStatusText(timer);
    const kind = timer?.kind === "duration" || timer?.kind === "tracks" ? timer.kind : "";
    if (sleepOpen.dataset.kind !== kind) sleepOpen.dataset.kind = kind;
    if (kind === "duration") {
      sleepOpen.style.setProperty("--sleep-fraction", sleepFraction(timer).toFixed(4));
    } else if (kind === "tracks") {
      const count = String(Math.max(0, Number(timer.remaining) || 0));
      if (sleepCount.textContent !== count) sleepCount.textContent = count;
    }
    sleepOpen.dataset.active = String(active);
    sleepOpen.title = active ? `Sleep timer: ${description}` : "Sleep timer";
    sleepOpen.setAttribute("aria-label", active ? `Sleep timer active: ${description}` : "Sleep timer");
    if (sleepSummary.textContent !== description) sleepSummary.textContent = description;
    sleepSummary.classList.toggle("is-active", active);
    sleepCancel.hidden = !active;
  }

  // Up-next queue -------------------------------------------------------------

  function renderQueueNowPlaying() {
    const track = state?.track;
    const title = track?.title || "Nothing playing";
    let artist = track?.artists?.length ? track.artists.join(", ") : "";
    if (track && state?.fromSpotify) artist = artist ? `${artist} \u00b7 from Spotify` : "From Spotify";
    if (queueNowTitle.textContent !== title) {
      setMarqueeText(queueNowTitle, title);
      window.requestAnimationFrame(() => updateMarquee(queueNowTitle));
    }
    if (queueNowArtist.textContent !== artist) queueNowArtist.textContent = artist;
  }

  // Skeleton rows while a list loads ------------------------------------------

  function renderSkeleton(list, kind, count) {
    const widths = [[68, 40], [54, 32], [74, 46], [60, 36], [48, 30], [70, 42], [58, 38]];
    const rows = [];
    for (let i = 0; i < count; i += 1) {
      const row = document.createElement("li");
      row.className = `skeleton-row${kind === "playlist" ? " is-tall" : ""}`;
      row.setAttribute("aria-hidden", "true");
      const [w1, w2] = widths[i % widths.length];
      row.style.setProperty("--sk-w1", `${w1}%`);
      row.style.setProperty("--sk-w2", `${w2}%`);
      row.style.animationDelay = `${i * 40}ms`;
      const lead = document.createElement("span");
      lead.className = `sk ${kind === "playlist" ? "sk-art" : "sk-index"}`;
      const lines = document.createElement("span");
      lines.className = "sk-lines";
      const line1 = document.createElement("span");
      line1.className = "sk sk-line";
      const line2 = document.createElement("span");
      line2.className = "sk sk-line";
      lines.append(line1, line2);
      if (kind !== "search") row.append(lead);
      row.append(lines);
      if (kind !== "playlist") {
        const pill = document.createElement("span");
        pill.className = "sk sk-pill";
        row.append(pill);
      }
      rows.push(row);
    }
    list.replaceChildren(...rows);
  }

  function setLoadingStatus(element, text) {
    element.hidden = false;
    element.textContent = text;
    element.classList.add("visually-hidden");
  }

  function clearLoadingStatus(element) {
    element.classList.remove("visually-hidden");
  }

  function equalizer() {
    const eq = document.createElement("span");
    eq.className = "eq";
    eq.setAttribute("aria-hidden", "true");
    for (let i = 0; i < 4; i += 1) eq.append(document.createElement("i"));
    return eq;
  }

  let spotifyQueueSignature = "";

  // Tracks another Spotify app (a phone) queued on this device. They are
  // played by Spotify before OxyTune's playlist resumes, so they are shown
  // read-only above the playlist's upcoming tracks.
  function renderSpotifyQueue() {
    const items = Array.isArray(state?.spotifyQueue) ? state.spotifyQueue : [];
    const signature = items
      .map((track) => `${track.uri}~${track.title}~${(track.artists || []).join(",")}`)
      .join("|");
    if (signature === spotifyQueueSignature) return;
    spotifyQueueSignature = signature;
    spotifyQueueSection.hidden = items.length === 0;
    queueHeadingLabel.textContent = items.length ? "Then your playlist" : "Upcoming";
    spotifyQueueCount.textContent = items.length
      ? `${items.length} track${items.length === 1 ? "" : "s"}`
      : "";
    spotifyQueueList.replaceChildren(
      ...items.map((track, index) => {
        const item = document.createElement("li");
        item.className = "queue-row is-static";
        const main = document.createElement("div");
        main.className = "queue-main";
        const position = document.createElement("span");
        position.className = "queue-index";
        position.textContent = String(index + 1);
        const copy = document.createElement("span");
        copy.className = "queue-copy";
        const title = marqueeText("strong", track.title);
        const artist = document.createElement("small");
        artist.textContent = track.artists?.length ? track.artists.join(", ") : "Unknown artist";
        copy.append(title, artist);
        main.append(position, copy);
        item.append(main);
        item.addEventListener("pointerenter", () => measureRowMarquees(item), { once: true });
        return item;
      }),
    );
  }

  function renderQueueList() {
    const previousPositions = captureRowPositions(queueList);
    renderQueueNowPlaying();
    renderSpotifyQueue();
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
    const occurrences = new Map();
    upNext.forEach((track, index) => {
      const baseKey = track.uri || `${track.title}|${track.album || ""}`;
      const occurrence = occurrences.get(baseKey) || 0;
      occurrences.set(baseKey, occurrence + 1);
      const item = document.createElement("li");
      item.className = "queue-row";
      item.dataset.rowKey = `${baseKey}#${occurrence}`;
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
      const title = marqueeText("strong", track.title);
      const artist = document.createElement("small");
      artist.textContent = artists;
      copy.append(title, artist);
      main.append(position, copy);
      item.addEventListener("pointerenter", () => measureRowMarquees(item), { once: true });
      main.addEventListener("focus", () => measureRowMarquees(item), { once: true });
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
        runQueueAction(() => invoke("move_upcoming", { from: index, to: 0 }), `${track.title} plays next.`),
      );
      const up = document.createElement("button");
      up.type = "button";
      up.className = "queue-small-button";
      up.innerHTML = iconMarkup("arrow-up");
      up.title = "Move up";
      up.setAttribute("aria-label", `Move ${track.title} up`);
      up.disabled = index === 0;
      up.addEventListener("click", () =>
        runQueueAction(() => invoke("move_upcoming", { from: index, to: index - 1 })),
      );
      const down = document.createElement("button");
      down.type = "button";
      down.className = "queue-small-button";
      down.innerHTML = iconMarkup("arrow-down");
      down.title = "Move down";
      down.setAttribute("aria-label", `Move ${track.title} down`);
      down.disabled = index === upNext.length - 1;
      down.addEventListener("click", () =>
        runQueueAction(() => invoke("move_upcoming", { from: index, to: index + 1 })),
      );
      actions.append(next, up, down);
      item.append(main, actions);
      queueList.append(item);
    });
    animateRenderedRows(queueList, previousPositions);
  }

  async function loadUpNext(showLoading = false) {
    const request = ++queueRequest;
    queueError.hidden = true;
    if (showLoading) {
      queueLoading = true;
      setLoadingStatus(queueStatus, "Loading the upcoming queue…");
      renderSkeleton(queueList, "queue", 6);
      queueCount.textContent = "";
    }
    try {
      const items = await invoke("get_up_next");
      if (request !== queueRequest) return;
      upNext = Array.isArray(items) ? items : [];
      queueLoading = false;
      clearLoadingStatus(queueStatus);
      renderQueueList();
    } catch (error) {
      if (request !== queueRequest) return;
      queueLoading = false;
      clearLoadingStatus(queueStatus);
      queueList.replaceChildren();
      queueStatus.hidden = true;
      queueError.textContent = errorText(error);
      queueError.hidden = false;
    }
  }

  async function runQueueAction(operation, successMessage = "") {
    if (queueLoading) return;
    queueLoading = true;
    queueError.hidden = true;
    queueList.querySelectorAll("button").forEach((button) => {
      button.disabled = true;
    });
    try {
      const items = await operation();
      upNext = Array.isArray(items) ? items : upNext;
      if (successMessage) showMessage(successMessage, "success");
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
    const returnFocus = document.activeElement;
    queueSignature = `${state.track?.uri || ""}|${state.queueLen}|${state.shuffleEnabled}|${state.cycle}`;
    queueBody.scrollTop = 0;
    showPanel(queuePanel, { returnFocus, initialFocus: queuePanel });
    renderQueueNowPlaying();
    loadUpNext(true);
  }

  function closeQueuePanel() {
    if (isPanelOpen(queuePanel)) hidePanel(queuePanel);
  }

  // Playlist search -----------------------------------------------------------

  function showSearchNotice(message) {
    searchNotice.textContent = message;
    searchNotice.hidden = false;
    window.clearTimeout(searchNoticeTimer);
    searchNoticeTimer = window.setTimeout(() => {
      searchNotice.hidden = true;
    }, 3500);
  }

  function renderSearchResults(animate = false) {
    if (searchLoading) return;
    const previousPositions = animate ? captureRowPositions(searchResults) : new Map();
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
      searchStatus.textContent = isLocal() ? "This folder has no tracks." : "This playlist has no tracks.";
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
        : `${searchTracks.length} track${searchTracks.length === 1 ? "" : "s"} in this ${isLocal() ? "folder" : "playlist"}.`;

    const occurrences = new Map();
    for (const track of matches.slice(0, limit)) {
      const baseKey = track.uri || `${track.title}|${track.album || ""}`;
      const occurrence = occurrences.get(baseKey) || 0;
      occurrences.set(baseKey, occurrence + 1);
      const artists = track.artists?.length ? track.artists.join(", ") : "Unknown artist";
      const current = state?.track?.uri === track.uri;
      const item = document.createElement("li");
      item.className = `search-result${current ? " is-current" : ""}`;
      item.dataset.rowKey = `${baseKey}#${occurrence}`;
      const main = document.createElement("button");
      main.type = "button";
      main.className = "search-result-main";
      main.title = `Play ${track.title} now`;
      main.setAttribute("aria-label", `Play ${track.title} by ${artists} now`);
      const copy = document.createElement("span");
      copy.className = "search-result-copy";
      const title = marqueeText("strong", track.title);
      const artist = document.createElement("small");
      artist.textContent = track.album ? `${artists} · ${track.album}` : artists;
      copy.append(title, artist);
      const duration = document.createElement("span");
      duration.className = "search-duration";
      duration.textContent = formatTime(track.durationMs || 0);
      if (current) main.append(copy, equalizer(), duration);
      else main.append(copy, duration);
      item.addEventListener("pointerenter", () => measureRowMarquees(item), { once: true });
      main.addEventListener("focus", () => measureRowMarquees(item), { once: true });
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
    if (animate) animateRenderedRows(searchResults, previousPositions);
  }

  async function loadPlaylistTracks() {
    const request = ++searchRequest;
    searchLoading = true;
    searchError.hidden = true;
    searchNotice.hidden = true;
    setLoadingStatus(searchStatus, isLocal() ? "Loading your music…" : "Loading the playlist…");
    renderSkeleton(searchResults, "search", 7);
    try {
      const items = await invoke("get_playlist_tracks");
      if (request !== searchRequest) return;
      searchTracks = Array.isArray(items) ? items : [];
      searchLoading = false;
      clearLoadingStatus(searchStatus);
      renderSearchResults(true);
    } catch (error) {
      if (request !== searchRequest) return;
      searchLoading = false;
      clearLoadingStatus(searchStatus);
      searchResults.replaceChildren();
      searchStatus.hidden = true;
      searchError.textContent = errorText(error);
      searchError.hidden = false;
    }
  }

  function rescanSummary(result) {
    const added = result?.added || 0;
    const removed = result?.removed || 0;
    if (!added && !removed) return "Your music folder is up to date.";
    const parts = [];
    if (added) parts.push(`${added} new file${added === 1 ? "" : "s"} added`);
    if (removed) parts.push(`${removed} missing file${removed === 1 ? "" : "s"} removed`);
    const text = parts.join(", ");
    return `${text.charAt(0).toUpperCase()}${text.slice(1)}.`;
  }

  // Reads the music folder again on request: files added while playback is
  // paused are otherwise only found by the next check during playback.
  async function refreshLibrary() {
    if (!isLocal() || searchRefresh.disabled) return;
    searchRefresh.disabled = true;
    searchRefresh.classList.add("is-busy");
    searchError.hidden = true;
    searchNotice.hidden = true;
    try {
      const result = await invoke("rescan_library");
      const request = ++searchRequest;
      const items = await invoke("get_playlist_tracks");
      if (request === searchRequest) {
        searchTracks = Array.isArray(items) ? items : [];
        searchLoading = false;
        clearLoadingStatus(searchStatus);
        renderSearchResults(true);
      }
      showSearchNotice(rescanSummary(result));
    } catch (error) {
      searchError.textContent = errorText(error);
      searchError.hidden = false;
    } finally {
      searchRefresh.disabled = false;
      searchRefresh.classList.remove("is-busy");
    }
  }

  function openSearchPanel() {
    if (!state || searchOpen.disabled) return;
    const returnFocus = document.activeElement;
    searchBody.scrollTop = 0;
    playlistSearch.value = "";
    searchNotice.hidden = true;
    searchError.hidden = true;
    showPanel(searchPanel, { returnFocus, initialFocus: playlistSearch });
    loadPlaylistTracks();
  }

  function closeSearchPanel() {
    if (isPanelOpen(searchPanel)) hidePanel(searchPanel);
  }

  // Sleep timer ---------------------------------------------------------------

  function openSleepPanel() {
    if (!state || sleepOpen.disabled) return;
    const returnFocus = document.activeElement;
    sleepBody.scrollTop = 0;
    sleepError.hidden = true;
    renderSleep(state);
    showPanel(sleepPanel, { returnFocus, initialFocus: sleepPanel });
  }

  function closeSleepPanel() {
    sleepError.hidden = true;
    if (isPanelOpen(sleepPanel)) hidePanel(sleepPanel);
  }

  async function runSleepCommand(operation, successMessage = "") {
    sleepError.hidden = true;
    try {
      await operation();
      if (state) renderSleep(state);
      if (successMessage) showMessage(successMessage, "success");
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
    pendingSleepTotalMs = value * 60 * 1000;
    pendingSleepTotalAt = Date.now();
    runSleepCommand(
      () => invoke("set_sleep_timer_duration", { minutes: value }),
      `Sleep timer set for ${value} minute${value === 1 ? "" : "s"}.`,
    );
  }

  function setSleepTracks(tracks) {
    const value = Number(tracks);
    if (!Number.isInteger(value) || value < 1 || value > 99) {
      sleepError.textContent = "Enter a whole number of tracks from 1 to 99.";
      sleepError.hidden = false;
      return;
    }
    runSleepCommand(
      () => invoke("set_sleep_timer_tracks", { tracks: value }),
      `Pausing after ${value} track${value === 1 ? "" : "s"}.`,
    );
  }

  // State application ---------------------------------------------------------

  // Once per window: the page is created again each time the window opens.
  let soloistWarningChecked = false;

  async function checkSoloistExpiry(next) {
    if (soloistWarningChecked || !next.soloistExpiresAtUnixSecs) return;
    soloistWarningChecked = true;
    const warning = await invoke("get_soloist_warning").catch(() => null);
    if (warning) showMessage(warning, "info", 12000);
  }

  const QUALITY_LABELS = {
    low: "Low",
    normal: "Normal",
    high: "High",
    very_high: "Very high",
    lossless: "Lossless",
  };

  // The element keeps its height when empty so the player never shifts.
  function renderQuality(next) {
    if (next.source === "local") {
      renderFileFormat(next.track ? next.fileFormat : null);
      return;
    }
    const quality = next.audioQuality;
    const label = QUALITY_LABELS[quality?.tier] || "";
    const badge = $("quality-badge");
    const depth = label && quality.bitDepth ? ` · ${quality.bitDepth}-bit` : "";
    badge.textContent = label + depth;
    badge.dataset.tier = quality?.tier || "";
    badge.title = "Streaming quality";
  }

  function formatSampleRate(hertz) {
    // DSD runs at several megahertz.
    const [value, unit] = hertz >= 1e6 ? [hertz / 1e6, "MHz"] : [hertz / 1000, "kHz"];
    return `${Number(value.toFixed(value >= 100 || unit === "MHz" ? 1 : 3))} ${unit}`;
  }

  // The file's own format: bits for lossless audio, bitrate for lossy audio,
  // which has no bit depth.
  function renderFileFormat(format) {
    const badge = $("quality-badge");
    const parts = [];
    if (format) {
      parts.push(format.codec);
      if (format.bitDepth) parts.push(`${format.bitDepth}-bit`);
      else if (format.bitrateKbps) parts.push(`${format.bitrateKbps} kbps`);
      if (format.sampleRateHz) parts.push(formatSampleRate(format.sampleRateHz));
    }
    badge.textContent = parts.join(" · ");
    badge.dataset.tier = format ? (format.lossless ? "lossless" : "lossy") : "";
    badge.title = "Quality of this file";
  }

  function applyState(next) {
    if (!next) return;
    const previousUri = state?.track?.uri || lastTrackUri;
    if (next.track && next.track.uri !== lastTrackUri) {
      transitionDirection = resolveDirection(next.track.uri, previousUri, Boolean(next.fromSpotify));
    }
    state = next;
    applySourceTexts(next.source);
    renderQuality(next);
    showLibraryNotice(next.libraryNotice);
    checkSoloistExpiry(next);
    renderOverlay(next);
    renderText(next);
    renderControls(next);
    renderShuffle(next);
    renderSleep(next);
    if (!queuePanel.hidden) renderSpotifyQueue();
    if (queuePanel.hidden) {
      queueSignature = `${next.track?.uri || ""}|${next.queueLen}|${next.shuffleEnabled}|${next.cycle}|${next.fromSpotify}`;
    } else {
      renderQueueNowPlaying();
      const signature = `${next.track?.uri || ""}|${next.queueLen}|${next.shuffleEnabled}|${next.cycle}|${next.fromSpotify}`;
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
        loadCover(next.track, transitionDirection);
      }
    } else {
      renderProgress(0);
      showCoverPlaceholder();
      applyDefaultTheme(true);
    }
    if (next.status === "choosing") startSourceChooser();
    else finishSourceChooser();
    if (next.status === "setup") {
      ensureOnboardingStarted();
    } else if (onboardingActive) {
      finishOnboardingUi();
    }
    syncTaskbar(true);
  }

  // Taskbar progress (only while this window exists) ---------------------------

  function syncTaskbar(force = false) {
    const track = state?.track;
    const status = state?.status;
    let mode = "none";
    if (track && track.durationMs > 0) {
      if (status === "playing" || status === "buffering") mode = "playing";
      else if (status === "paused") mode = "paused";
    }
    const position = mode === "none" ? 0 : Math.round(positionForDisplay());
    const duration = mode === "none" ? 0 : track.durationMs;
    const signature = `${mode}|${Math.floor(position / 1000)}|${duration}`;
    if (!force && signature === taskbarSent) return;
    taskbarSent = signature;
    invoke("set_taskbar_progress", { mode, positionMs: position, durationMs: duration }).catch(() => {});
  }

  // Event wiring --------------------------------------------------------------

  function playNext() {
    if (nextButton.disabled) return;
    noteDirection("next");
    if (motionAllowed()) restartClass(nextButton, "is-nudging-right");
    command("next");
  }

  function playPrevious() {
    if (previousButton.disabled) return;
    noteDirection("previous");
    if (motionAllowed()) restartClass(previousButton, "is-nudging-left");
    command("previous");
  }

  function togglePlayback() {
    if (playPause.disabled) return;
    command("play_pause");
  }

  playPause.addEventListener("click", togglePlayback);
  nextButton.addEventListener("click", playNext);
  previousButton.addEventListener("click", playPrevious);
  artFrame.addEventListener("click", () => setImmersive(!immersive));
  artFrame.addEventListener("keydown", (event) => {
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      event.stopPropagation();
      setImmersive(!immersive);
    }
  });
  async function toggleShuffle({ feedback = false } = {}) {
    if (!state || shuffleToggle.disabled) return;
    const enabled = state.shuffleEnabled === false;
    shuffleToggle.disabled = true;
    // Morph the glyph immediately; the engine state confirms it.
    shuffleToggle.setAttribute("aria-pressed", String(enabled));
    try {
      await invoke("set_shuffle", { enabled });
      if (feedback) showOsd("shuffle", enabled ? "Shuffle on" : isLocal() ? "Folder order" : "Playlist order");
      if (state) renderControls(state);
    } catch (error) {
      showMessage(errorText(error), "error");
      if (state) {
        renderShuffle(state);
        renderControls(state);
      }
    }
  }

  shuffleToggle.addEventListener("click", () => toggleShuffle());

  // Seeking moves the local position anchor at once so the projected time
  // does not jump back before the engine confirms the new position.
  function seekTo(target) {
    if (!state?.track) return;
    const position = clamp(Math.round(target), 0, state.track.durationMs || 0);
    state.positionMs = position;
    state.positionTimestampMs = Date.now();
    renderProgress(position);
    command("seek", { positionMs: position });
  }

  function rangeRatio(range, clientX) {
    const input = range.querySelector(".slider");
    const rect = input.getBoundingClientRect();
    const thumb = parseFloat(getComputedStyle(range).getPropertyValue("--thumb")) || 16;
    const usable = Math.max(1, rect.width - thumb);
    return {
      ratio: clamp((clientX - rect.left - thumb / 2) / usable, 0, 1),
      x: clamp(clientX - rect.left, 18, rect.width - 18),
    };
  }

  function showProgressTip(ratio, x) {
    const duration = state?.track?.durationMs || 0;
    progressTip.textContent = formatTime(ratio * duration);
    progressRange.style.setProperty("--tip-x", `${x.toFixed(1)}px`);
  }

  progressRange.addEventListener("pointermove", (event) => {
    if (progress.disabled) return;
    progressRange.classList.add("is-hovering");
    if (progressRange.classList.contains("is-active")) return;
    const { ratio, x } = rangeRatio(progressRange, event.clientX);
    showProgressTip(ratio, x);
  });
  progressRange.addEventListener("pointerleave", () => progressRange.classList.remove("is-hovering"));
  for (const range of [progressRange, volumeRange]) {
    range.addEventListener("pointerdown", (event) => {
      if (range.classList.contains("is-disabled")) return;
      range.classList.add("is-active");
      const release = () => {
        range.classList.remove("is-active");
        window.removeEventListener("pointerup", release);
        window.removeEventListener("pointercancel", release);
        if (immersive) scheduleIdle();
      };
      window.addEventListener("pointerup", release);
      window.addEventListener("pointercancel", release);
      if (range === progressRange) {
        const { ratio, x } = rangeRatio(progressRange, event.clientX);
        showProgressTip(ratio, x);
      }
    });
  }

  progress.addEventListener("input", () => {
    if (!state?.track) return;
    scrubbing = true;
    const value = Number(progress.value);
    renderProgress(value);
    const duration = state.track.durationMs || 1;
    const rect = progress.getBoundingClientRect();
    const ratio = value / duration;
    showProgressTip(ratio, clamp(8 + (rect.width - 16) * ratio, 18, rect.width - 18));
  });
  progress.addEventListener("change", () => {
    scrubbing = false;
    seekTo(Number(progress.value));
  });

  // The volume follows the slider while it moves, like a hardware fader:
  // every new position is sent at once, and positions reached while a
  // request is still in flight are coalesced into the latest one.
  async function pumpVolume() {
    if (volumeSending) return;
    volumeSending = true;
    while (volumePending !== null) {
      const value = volumePending;
      volumePending = null;
      try {
        await invoke("set_volume", { volume: value });
      } catch (error) {
        showMessage(errorText(error));
      }
      if (volumePending !== null) await new Promise((resolve) => setTimeout(resolve, 25));
    }
    volumeSending = false;
    if (volumeReleasePending) {
      volumeReleasePending = false;
      volumeDragging = false;
      if (state) renderVolume(state.volume);
    }
  }

  function sendVolume(value) {
    volumePending = clamp(Math.round(value), 0, 100);
    pumpVolume();
  }

  volume.addEventListener("input", () => {
    volumeDragging = true;
    volumeReleasePending = false;
    const value = Number(volume.value);
    renderVolumeVisual(value);
    sendVolume(value);
  });
  volume.addEventListener("change", () => {
    const value = clamp(Math.round(Number(volume.value)), 0, 100);
    if (value > 0) lastVolume = value;
    if (state && value === state.volume && !volumeSending && volumePending === null) {
      volumeDragging = false;
      return;
    }
    // Keep showing the slider's own value until the final position is applied.
    volumeReleasePending = true;
    sendVolume(value);
  });

  function toggleMute({ feedback = false } = {}) {
    if (!state) return;
    const current = volumeDragging ? Number(volume.value) : state.volume;
    if (current > 0) {
      lastVolume = current;
      applyUserVolume(0);
      if (feedback) showOsd("volume-off", "Muted");
    } else {
      const restored = lastVolume || 40;
      applyUserVolume(restored);
      if (feedback) showOsd("volume-on", String(restored));
    }
  }

  // Volume changes from the mute button and keys use the same coalesced path
  // as the slider, so the icon and fill respond immediately.
  function applyUserVolume(value) {
    const v = clamp(Math.round(value), 0, 100);
    volumeDragging = true;
    volumeReleasePending = false;
    volume.value = String(v);
    renderVolumeVisual(v);
    sendVolume(v);
    window.clearTimeout(volumeKeyTimer);
    volumeKeyTimer = window.setTimeout(() => {
      if (v > 0) lastVolume = v;
      volumeReleasePending = true;
      sendVolume(v);
    }, 320);
  }

  function changeVolumeBy(delta) {
    const current = volumeDragging ? Number(volume.value) : state?.volume ?? Number(volume.value);
    const v = clamp(current + delta, 0, 100);
    applyUserVolume(v);
    showOsd(v === 0 ? "volume-off" : "volume-on", String(v));
  }

  function seekBy(delta) {
    if (!state?.track || progress.disabled) return;
    const duration = state.track.durationMs || 0;
    const base = keyboardSeekTarget ?? positionForDisplay();
    keyboardSeekTarget = clamp(base + delta, 0, duration);
    scrubbing = true;
    progress.value = String(Math.round(keyboardSeekTarget));
    renderProgress(keyboardSeekTarget);
    showOsd(delta > 0 ? "forward" : "rewind", formatTime(keyboardSeekTarget));
    window.clearTimeout(keyboardSeekTimer);
    keyboardSeekTimer = window.setTimeout(() => {
      const target = keyboardSeekTarget;
      keyboardSeekTarget = null;
      scrubbing = false;
      if (target !== null) seekTo(target);
    }, 240);
  }

  muteButton.addEventListener("click", () => toggleMute());

  // A mouse click should not leave a focus ring behind once a key is pressed
  // later; keyboard activation (detail 0) keeps focus where it is.
  document.addEventListener("click", (event) => {
    if (event.detail === 0) return;
    const control = event.target instanceof Element
      ? event.target.closest(".icon-button, .play-button, .volume-icon, #art-frame, .titlebar-button")
      : null;
    if (control && control === document.activeElement) control.blur();
  });

  settingsOpen.addEventListener("click", openSettings);
  overlaySettings.addEventListener("click", openSettings);
  settingsCancel.addEventListener("click", closeSettings);
  settingsForm.addEventListener("input", (event) => {
    if (event.target instanceof HTMLElement && event.target.getAttribute("aria-invalid") === "true") {
      event.target.removeAttribute("aria-invalid");
    }
  });
  searchOpen.addEventListener("click", openSearchPanel);
  queueOpen.addEventListener("click", openQueuePanel);
  sleepOpen.addEventListener("click", openSleepPanel);
  playlistSearch.addEventListener("input", () => renderSearchResults(false));
  searchRefresh.addEventListener("click", refreshLibrary);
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
    runSleepCommand(() => invoke("clear_sleep_timer"), "Sleep timer turned off.");
  });
  browsePlaylists.addEventListener("click", openPlaylistPicker);
  playlistPickerRefresh.addEventListener("click", loadUserPlaylists);
  playlistPickerRetry.addEventListener("click", loadUserPlaylists);
  playlistPickerSearch.addEventListener("input", renderPlaylistOptions);
  $("setting-playlist").addEventListener("input", () => {
    selectedPlaylistLabel.hidden = true;
  });

  sourceSpotify.addEventListener("click", () => chooseSource("spotify"));
  sourceLocal.addEventListener("click", () => {
    if (sourceFolderSaved) chooseSource("local");
    else showSourceFolderStep();
  });
  sourceChangeFolder.addEventListener("click", showSourceFolderStep);
  sourceBrowse.addEventListener("click", () => browseFolder(sourceFolder, sourceBrowse, showSourceError));
  sourceFolderForm.addEventListener("submit", (event) => {
    event.preventDefault();
    chooseSource("local", sourceFolder.value.trim());
  });
  $("source-settings").addEventListener("click", openSettings);
  settingsForm.querySelectorAll('input[name="music-source"]').forEach((input) => {
    input.addEventListener("change", renderSettingsSource);
  });
  $("setting-browse-folder").addEventListener("click", () =>
    browseFolder($("setting-local-folder"), $("setting-browse-folder"), (message) => showSettingsError(message)),
  );
  tourNext.addEventListener("click", () => {
    if (onboardingPhase !== "tour") return;
    if (onboardingIndex < TOUR_STEPS.length - 1) {
      renderTourStep(onboardingIndex + 1);
    } else {
      finishTour();
    }
  });
  tourSkip.addEventListener("click", () => {
    if (onboardingPhase === "tour") finishTour();
  });
  onboardingPickerRefresh.addEventListener("click", loadOnboardingPlaylists);
  onboardingPickerRetry.addEventListener("click", loadOnboardingPlaylists);
  onboardingPickerSearch.addEventListener("input", () => renderOnboardingPlaylists(false));
  onboardingPlaylistUseLink.addEventListener("click", () => {
    const value = onboardingPlaylistLink.value.trim();
    if (!value) {
      onboardingPickerStatus.hidden = true;
      onboardingPickerErrorText.textContent = "Paste a Spotify playlist link, URI, or ID first.";
      onboardingPickerError.hidden = false;
      onboardingPlaylistLink.focus();
      return;
    }
    chooseOnboardingPlaylist({ id: value, name: "this playlist" });
  });
  onboardingPlaylistLink.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      onboardingPlaylistUseLink.click();
    }
  });
  window.addEventListener("resize", () => {
    if (onboardingPhase === "tour") positionTourStep();
  });

  function isTextEntry(element) {
    if (!(element instanceof HTMLElement)) return false;
    if (element.isContentEditable) return true;
    if (element instanceof HTMLTextAreaElement || element instanceof HTMLSelectElement) return true;
    if (!(element instanceof HTMLInputElement)) return false;
    return !["range", "checkbox", "radio", "button", "submit"].includes(element.type);
  }

  // Keys inside the window. They never apply while typing, while a panel or
  // the first-run flow is open, or while the start/error overlay is shown.
  function handlePlayerKey(event) {
    const key = event.key;
    const target = event.target;
    const ctrl = event.ctrlKey || event.metaKey;
    if (panelStack.length || onboardingActive || sourceActive || !overlay.hidden) return;
    if (ctrl && key === ",") {
      event.preventDefault();
      openSettings();
      return;
    }
    if (isTextEntry(target)) return;
    if (event.altKey) return;
    if (ctrl && (key === "f" || key === "F")) {
      event.preventDefault();
      openSearchPanel();
      return;
    }
    if (ctrl && key === "ArrowRight") {
      event.preventDefault();
      playNext();
      return;
    }
    if (ctrl && key === "ArrowLeft") {
      event.preventDefault();
      playPrevious();
      return;
    }
    if (ctrl) return;
    const onSlider = target instanceof HTMLInputElement && target.type === "range";
    switch (key) {
      case " ":
      case "k":
      case "K": {
        // Space still activates a button reached with the keyboard.
        const keyboardButton =
          target instanceof HTMLElement &&
          target !== artFrame &&
          target.matches("button, [role='button'], summary, input[type='checkbox'], input[type='radio']") &&
          target.matches(":focus-visible");
        if (key === " " && keyboardButton) return;
        event.preventDefault();
        togglePlayback();
        break;
      }
      case "ArrowRight":
      case "ArrowLeft": {
        event.preventDefault();
        const sign = key === "ArrowRight" ? 1 : -1;
        if (onSlider && target === volume) changeVolumeBy(sign * 5);
        else seekBy(sign * (event.shiftKey ? 15000 : 5000));
        break;
      }
      case "ArrowUp":
      case "ArrowDown":
        event.preventDefault();
        changeVolumeBy(key === "ArrowUp" ? 5 : -5);
        break;
      case "m":
      case "M":
        event.preventDefault();
        toggleMute({ feedback: true });
        break;
      case "s":
      case "S":
        event.preventDefault();
        toggleShuffle({ feedback: true });
        break;
      case "/":
        event.preventDefault();
        openSearchPanel();
        break;
      case "q":
      case "Q":
        event.preventDefault();
        openQueuePanel();
        break;
      case "t":
      case "T":
        event.preventDefault();
        openSleepPanel();
        break;
      case "f":
      case "F":
        event.preventDefault();
        setImmersive(!immersive);
        break;
      default:
        break;
    }
  }

  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      if (panelStack.length || immersive) {
        event.preventDefault();
        goBack();
      }
      return;
    }
    if (event.key === "Tab") {
      if (panelStack.length) {
        trapModalFocus(event);
        return;
      }
      if (sourceActive) {
        trapFocusWithin(sourcePanel, event);
        return;
      }
      if (onboardingActive) {
        trapFocusWithin(onboardingPhase === "tour" ? tourOverlay : onboardingPicker, event);
      }
      return;
    }
    if (event.defaultPrevented || event.isComposing) return;
    handlePlayerKey(event);
    if (immersive) scheduleIdle();
  });

  app.addEventListener("pointermove", () => {
    if (immersive) scheduleIdle();
  });

  let resizeFrame = 0;
  window.addEventListener("resize", () => {
    if (resizeFrame) return;
    resizeFrame = window.requestAnimationFrame(() => {
      resizeFrame = 0;
      refreshPlayerMarquees();
    });
  });

  settingsForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    settingsError.hidden = true;
    clearInvalidFields();
    let next;
    try {
      next = collectSettings();
    } catch (error) {
      showSettingsError(error?.message || String(error), error?.fieldId || null);
      return;
    }
    settingsSave.disabled = true;
    settingsSave.textContent = "Saving…";
    try {
      const previousMaterial = windowMaterial;
      const saved = await invoke("save_settings", { settings: next });
      if (sourceActive) renderSourceSettings(saved);
      const material = normalizeMaterial(saved?.windowMaterial ?? next.windowMaterial);
      applyMaterial(material);
      closeSettings();
      showMessage(
        previousMaterial === "solid" && material !== "solid"
          ? "Settings saved. The new window material appears the next time the window opens."
          : "Settings saved.",
        "success",
      );
    } catch (error) {
      showSettingsError(errorText(error));
    } finally {
      settingsSave.disabled = false;
      settingsSave.textContent = "Save changes";
    }
  });

  retryButton.addEventListener("click", async () => {
    retryButton.disabled = true;
    overlay.classList.remove("error");
    overlayTitle.textContent = "Retrying…";
    overlayText.textContent = "Restarting the OxyTune playback engine.";
    overlaySettings.hidden = true;
    try {
      await invoke("retry_playback");
    } catch (error) {
      retryButton.disabled = false;
      retryButton.hidden = false;
      overlay.classList.add("error");
      overlayTitle.textContent = "Playback unavailable";
      overlayText.textContent = errorText(error);
      overlaySettings.hidden = false;
      setOverlayShown(true);
    }
  });

  titlebarBack.addEventListener("click", goBack);
  titlebar.addEventListener("mousedown", (event) => {
    if (event.button !== 0 || event.target.closest("button")) return;
    invoke("start_window_drag").catch((error) => {
      console.debug("Could not start the window drag", error);
    });
  });
  windowMinimize.addEventListener("click", () => command("minimize_window"));
  windowClose.addEventListener("click", () => {
    if (!motionAllowed()) {
      command("close_window");
      return;
    }
    app.classList.add("is-leaving");
    window.setTimeout(async () => {
      if (!(await command("close_window"))) app.classList.remove("is-leaving");
    }, 140);
  });

  document.addEventListener("visibilitychange", syncMotionVisibility);
  if (REDUCED_MOTION.addEventListener) {
    REDUCED_MOTION.addEventListener("change", () => {
      if (!motionAllowed()) trackTextAnimations.forEach((animation) => animation.cancel());
    });
  }

  applyTheme(DEFAULT_THEME, false);
  syncMotionVisibility();
  syncPanelsUi();
  // The entrance animation plays once per window; layout changes afterwards
  // (immersive view, panels) must not replay it.
  window.setTimeout(() => {
    app.classList.remove("is-entering");
  }, 1100);

  async function initialize() {
    await listen("player-state", (event) => applyState(event.payload));
    const [initial, settings] = await Promise.all([
      invoke("get_state"),
      invoke("get_settings").catch(() => null),
    ]);
    if (settings) applyMaterial(settings.windowMaterial);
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
      syncTaskbar();
    }, 250);
  }

  initialize().catch((error) => {
    overlayTitle.textContent = "OxyTune could not open";
    overlayText.textContent = errorText(error);
    retryButton.hidden = true;
    overlaySettings.hidden = true;
    overlay.classList.add("error");
    setOverlayShown(true);
  });
})();
