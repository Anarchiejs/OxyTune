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
  let settingsShuffleEnabled = true;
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
  let onboardingActive = false;
  let onboardingBooting = false;
  let onboardingPhase = "idle";
  let onboardingIndex = 0;
  let onboardingPlaylists = [];
  let onboardingLoading = false;
  let onboardingRequest = 0;
  let onboardingSelecting = false;
  let onboardingPickerHideTimer = 0;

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
    input.style.setProperty("--fill", `${clamp(percent, 0, 100).toFixed(2)}%`);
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

  function buildTheme(accentSeed, secondarySeed) {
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
      return { accent: DEFAULT_ACCENT_SEED, secondary: DEFAULT_SECONDARY_SEED };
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
    return { accent, secondary };
  }

  function applyThemeFromCoverImage(image) {
    try {
      paletteContext.clearRect(0, 0, 48, 48);
      paletteContext.drawImage(image, 0, 0, 48, 48);
      const pixels = paletteContext.getImageData(0, 0, 48, 48).data;
      const seeds = extractThemeSeeds(pixels);
      applyTheme(buildTheme(seeds.accent, seeds.secondary), true);
    } catch {
      applyDefaultTheme(true);
    }
  }

  // Cover transitions ---------------------------------------------------------

  function showCoverPlaceholder() {
    coverA.classList.remove("is-visible");
    coverB.classList.remove("is-visible");
    coverA.setAttribute("aria-hidden", "true");
    coverB.setAttribute("aria-hidden", "true");
    placeholder.hidden = false;
    activeCover = coverA;
  }

  async function loadCover(track) {
    const request = ++coverRequest;
    if (!track.coverUrl) {
      showCoverPlaceholder();
      applyDefaultTheme(true);
      return;
    }
    try {
      const dataUrl = await invoke("get_cover", { url: track.coverUrl });
      if (request !== coverRequest) return;
      const image = new Image();
      image.decoding = "async";
      await new Promise((resolve, reject) => {
        image.onload = resolve;
        image.onerror = reject;
        image.src = dataUrl;
      });
      if (request !== coverRequest) return;

      const nextCover = activeCover === coverA ? coverB : coverA;
      nextCover.src = dataUrl;
      nextCover.alt = `Cover for ${track.album || track.title}`;
      nextCover.removeAttribute("aria-hidden");
      try {
        await nextCover.decode();
      } catch {
        // The decoded image from `new Image()` is already usable.
      }
      if (request !== coverRequest) return;

      nextCover.classList.add("is-visible");
      activeCover.classList.remove("is-visible");
      activeCover.setAttribute("aria-hidden", "true");
      activeCover = nextCover;
      placeholder.hidden = true;
      applyThemeFromCoverImage(image);
    } catch {
      if (request === coverRequest) {
        showCoverPlaceholder();
        applyDefaultTheme(true);
      }
    }
  }

  // Status toast --------------------------------------------------------------

  function showMessage(message) {
    window.clearTimeout(actionTimer);
    window.clearTimeout(actionHideTimer);
    actionMessage.textContent = message;
    actionMessage.hidden = false;
    void actionMessage.offsetWidth;
    actionMessage.classList.add("is-visible");
    actionTimer = window.setTimeout(() => {
      actionMessage.classList.remove("is-visible");
      actionHideTimer = window.setTimeout(() => {
        if (!actionMessage.classList.contains("is-visible")) actionMessage.hidden = true;
      }, motionAllowed() ? 220 : 0);
    }, 4600);
  }

  async function command(name, args) {
    try {
      await invoke(name, args);
    } catch (error) {
      showMessage(errorText(error));
    }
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
    if (top) {
      playerView.inert = true;
      overlay.inert = true;
      for (const panel of panels) panel.inert = panel !== top;
      return;
    }
    if (onboardingActive) {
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
    titlebarBack.hidden = !top;
    currentView = top ? top.el.dataset.panel || "player" : "player";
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
    element.hidden = false;
    element.dataset.state = "opening";
    void element.offsetWidth;
    element.dataset.state = "open";
    syncPanelsUi();
    const target = initialFocus || element;
    window.requestAnimationFrame(() => {
      if (topPanelEntry()?.el === element && !element.hidden) {
        target.focus({ preventScroll: true });
      }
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
    syncPanelsUi();
    if (immediate || !motionAllowed()) {
      element.dataset.state = "";
      finish();
      return;
    }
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
      overlayText.textContent = "Connecting to Spotify and preparing your shuffled playlist.";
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
    if (!top) return;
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
    onboardingPickerList.replaceChildren();
    onboardingPickerError.hidden = true;
    onboardingPickerStatus.hidden = false;
    onboardingPickerStatus.textContent = "Loading your playlists…";
    onboardingPickerSearch.disabled = true;
    onboardingPickerRefresh.disabled = true;
    try {
      const result = await invoke("list_user_playlists");
      if (request !== onboardingRequest || !onboardingActive) return;
      onboardingPlaylists = Array.isArray(result) ? result : [];
      renderOnboardingPlaylists(true);
    } catch (error) {
      if (request !== onboardingRequest || !onboardingActive) return;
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

      const arrow = document.createElement("span");
      arrow.className = "playlist-option-check";
      arrow.setAttribute("aria-hidden", "true");
      arrow.innerHTML = iconMarkup("chevron-right");

      button.append(art, copy, arrow);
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
    settingsOnboardingCompleted = Boolean(settings.onboardingCompleted);
    selectedPlaylistLabel.hidden = true;
    selectedPlaylistLabel.textContent = "";
    settingsScroll.scrollTop = 0;
  }

  function collectSettings() {
    const invalid = (fieldId, message) => {
      const error = new Error(message);
      error.fieldId = fieldId;
      return error;
    };
    const poll = Number($("setting-sync-interval").value);
    if (!Number.isInteger(poll) || poll < 1 || poll > 3600) {
      throw invalid("setting-sync-interval", "The playlist sync interval must be a whole number from 1 to 3600 seconds.");
    }
    const required = [
      ["setting-playlist", "A playlist ID, URI, or URL is required."],
      ["setting-client-id", "A Spotify Client ID is required."],
      ["setting-redirect-uri", "An OAuth redirect URI is required."],
      ["setting-soloist-bin", "The Spotify Soloist executable path is required."],
    ];
    for (const [id, message] of required) {
      if (!$(id).value.trim()) throw invalid(id, message);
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
      onboardingCompleted: settingsOnboardingCompleted,
    };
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
        initialFocus: $("setting-playlist"),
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

  function renderPlaylistOptions() {
    if (playlistsLoading) return;
    const previousPositions = captureRowPositions(playlistPickerList);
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
        // Lazy browser image loading keeps the picker light: the WebView only
        // fetches thumbnails for visible rows and reuses its HTTP cache. The
        // first letter remains as an instant fallback if the image fails.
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
      check.innerHTML = iconMarkup("check");

      button.append(art, copy, check);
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
    playlistPickerError.hidden = true;
    playlistPickerSearch.value = "";
    playlistPickerBody.scrollTop = 0;
    showPanel(playlistPicker, {
      returnFocus: browsePlaylists,
      initialFocus: playlistPickerSearch,
    });
    loadUserPlaylists();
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
    playPause.dataset.state = buffering ? "buffering" : playing ? "playing" : "paused";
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
      ? "Shuffle on: click to play in playlist order"
      : "Shuffle off: click to shuffle playback";
  }

  function animateTrackText() {
    trackTextAnimations.forEach((animation) => animation.cancel());
    trackTextAnimations = [];
    if (!motionAllowed()) return;
    [titleEl, artistEl, albumEl].forEach((element, index) => {
      trackTextAnimations.push(
        element.animate(
          [
            { opacity: 0, transform: "translateY(6px)" },
            { opacity: 1, transform: "translateY(0)" },
          ],
          {
            duration: 280,
            delay: index * 34,
            easing: "cubic-bezier(0.22, 1, 0.36, 1)",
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
      album = next.track.album || "Spotify";
      if (next.fromSpotify) album = `${album} \u00b7 from your Spotify app`;
    } else {
      title = next.status === "setup" ? "Welcome to OxyTune" : "Preparing OxyTune…";
      artist = "\u00a0";
      album = "\u00a0";
    }
    const trackChanged = next.track
      ? next.track.uri !== lastTextTrackUri
      : lastTextTrackUri !== null;
    if (title === lastTitle && artist === lastArtist && album === lastAlbum && !trackChanged) return;
    titleEl.textContent = title;
    artistEl.textContent = artist;
    albumEl.textContent = album;
    titleEl.title = title;
    artistEl.title = artist;
    albumEl.title = album;
    lastTitle = title;
    lastArtist = artist;
    lastAlbum = album;
    lastTextTrackUri = next.track ? next.track.uri : null;
    if (next.track && trackChanged) animateTrackText();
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
    // While the slider moves, it shows its own position; the engine's
    // state may still describe an earlier step.
    if (volumeDragging) return;
    volume.value = String(v);
    volumeValue.textContent = String(v);
    setFill(volume, v);
    volumeRow.dataset.muted = String(v === 0);
    const muteLabel = v === 0 ? "Restore volume" : "Mute";
    $("mute").setAttribute("aria-label", muteLabel);
    $("mute").title = muteLabel;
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
    if (queueNowTitle.textContent !== title) queueNowTitle.textContent = title;
    if (queueNowArtist.textContent !== artist) queueNowArtist.textContent = artist;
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
        const title = document.createElement("strong");
        title.textContent = track.title;
        const artist = document.createElement("small");
        artist.textContent = track.artists?.length ? track.artists.join(", ") : "Unknown artist";
        copy.append(title, artist);
        main.append(position, copy);
        item.append(main);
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
        runQueueAction(() => invoke("move_upcoming", { from: index, to: 0 })),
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
    if (animate) animateRenderedRows(searchResults, previousPositions);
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
      renderSearchResults(true);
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

  // State application ---------------------------------------------------------

  function applyState(next) {
    if (!next) return;
    state = next;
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
        loadCover(next.track);
      }
    } else {
      renderProgress(0);
      showCoverPlaceholder();
      applyDefaultTheme(true);
    }
    if (next.status === "setup") {
      ensureOnboardingStarted();
    } else if (onboardingActive) {
      finishOnboardingUi();
    }
  }

  // Event wiring --------------------------------------------------------------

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
    volumeValue.textContent = String(value);
    setFill(volume, value);
    volumeRow.dataset.muted = String(value === 0);
    const muteLabel = value === 0 ? "Restore volume" : "Mute";
    $("mute").setAttribute("aria-label", muteLabel);
    $("mute").title = muteLabel;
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
  playlistPickerRefresh.addEventListener("click", loadUserPlaylists);
  playlistPickerRetry.addEventListener("click", loadUserPlaylists);
  playlistPickerSearch.addEventListener("input", renderPlaylistOptions);
  $("setting-playlist").addEventListener("input", () => {
    selectedPlaylistLabel.hidden = true;
  });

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

  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      if (panelStack.length) {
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
      if (onboardingActive) {
        trapFocusWithin(onboardingPhase === "tour" ? tourOverlay : onboardingPicker, event);
      }
    }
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
      await invoke("save_settings", { settings: next });
      closeSettings();
      showMessage("Settings saved.");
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
    invoke("start_window_drag").catch(() => {});
  });
  windowMinimize.addEventListener("click", () => command("minimize_window"));
  windowClose.addEventListener("click", () => command("close_window"));

  document.addEventListener("visibilitychange", syncMotionVisibility);
  if (REDUCED_MOTION.addEventListener) {
    REDUCED_MOTION.addEventListener("change", () => {
      if (!motionAllowed()) trackTextAnimations.forEach((animation) => animation.cancel());
    });
  }

  applyTheme(DEFAULT_THEME, false);
  syncMotionVisibility();
  syncPanelsUi();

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
    overlayTitle.textContent = "OxyTune could not open";
    overlayText.textContent = errorText(error);
    retryButton.hidden = true;
    overlaySettings.hidden = true;
    overlay.classList.add("error");
    setOverlayShown(true);
  });
})();
