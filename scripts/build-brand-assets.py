"""Generate OxyTune's approved "Inner Wave" brand assets.

The approved mark is proposal A: the same Inner Wave identity, with a larger
disc, a thicker engraved wave, and Fluent-style relief (highlight, shade,
carried shadow, halo).

The SVG masters and all PNG/ICO/tray exports come from this file so the mark,
its optical sizes, and the application icons cannot drift apart.

Run with Python 3, Pillow, and NumPy from the repository root:
    python scripts/build-brand-assets.py
"""

from __future__ import annotations

import struct
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
ICONS_DIR = ROOT / "src-tauri" / "icons"
TRAY_DIR = ICONS_DIR / "tray"
BRAND_DIR = ROOT / "assets" / "brand"
SRC_DIR = ROOT / "src"

# Approved warm-light -> mint -> sky gradient and deep-night tile.
CREAM = (255, 240, 189)
MINT = (139, 244, 211)
SKY = (58, 184, 244)
TILE_STOPS = [
    (0.0, (22, 68, 59)),
    (0.5, (10, 35, 31)),
    (1.0, (4, 16, 14)),
]
WAVE_CUBICS = [
    ((16.5, 36.8), (22.2, 28.2), (28.4, 28.1), (33.7, 34.8)),
    ((33.7, 34.8), (38.1, 40.2), (43.8, 39.6), (48.2, 33.2)),
]
WAVE_PATH = (
    "M16.5 36.8 C22.2 28.2 28.4 28.1 33.7 34.8 "
    "C38.1 40.2 43.8 39.6 48.2 33.2"
)
# Proposal A enlarges and recentres the wave on the tray and header marks.
WAVE_A_TRANSFORM = 'transform="translate(32 33) scale(1.08) translate(-32.35 -34.2)"'
ICON_SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256, 512)
ICO_SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)
TRAY_SIZES = (16, 20, 24, 28, 32, 36, 40, 48)


def svg_mark() -> str:
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" role="img" aria-labelledby="ot-title">
  <title id="ot-title">OxyTune</title>
  <defs>
    <linearGradient id="ot-mark-gradient" x1="7" y1="3" x2="57" y2="62" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#FFF0BD"/>
      <stop offset=".44" stop-color="#8BF4D3"/>
      <stop offset="1" stop-color="#3AB8F4"/>
    </linearGradient>
    <radialGradient id="ot-mark-highlight" cx=".34" cy=".22" r=".62">
      <stop offset="0" stop-color="#fff" stop-opacity=".5"/>
      <stop offset=".55" stop-color="#fff" stop-opacity="0"/>
    </radialGradient>
    <mask id="ot-mark-mask" maskUnits="userSpaceOnUse" x="0" y="0" width="64" height="64">
      <circle cx="32" cy="32" r="29" fill="#fff"/>
      <path d="{WAVE_PATH}" fill="none" stroke="#000" stroke-width="7.6" stroke-linecap="round" {WAVE_A_TRANSFORM}/>
    </mask>
  </defs>
  <g mask="url(#ot-mark-mask)">
    <rect width="64" height="64" fill="url(#ot-mark-gradient)"/>
    <rect width="64" height="64" fill="url(#ot-mark-highlight)"/>
  </g>
</svg>
"""


def svg_icon() -> str:
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" role="img" aria-labelledby="ot-title">
  <title id="ot-title">OxyTune</title>
  <defs>
    <linearGradient id="ot-tile-gradient" x1="70" y1="25" x2="440" y2="500" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#16443B"/>
      <stop offset=".5" stop-color="#0A231F"/>
      <stop offset="1" stop-color="#04100E"/>
    </linearGradient>
    <linearGradient id="ot-tile-sheen" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#fff" stop-opacity=".13"/>
      <stop offset=".42" stop-color="#fff" stop-opacity="0"/>
    </linearGradient>
    <radialGradient id="ot-tile-halo" cx=".5" cy=".52" r=".5">
      <stop offset=".55" stop-color="#5CF0CF" stop-opacity=".34"/>
      <stop offset="1" stop-color="#5CF0CF" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="ot-mark-gradient" x1="7" y1="3" x2="57" y2="62" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#FFF0BD"/>
      <stop offset=".44" stop-color="#8BF4D3"/>
      <stop offset="1" stop-color="#3AB8F4"/>
    </linearGradient>
    <radialGradient id="ot-mark-highlight" cx=".34" cy=".22" r=".62">
      <stop offset="0" stop-color="#fff" stop-opacity=".55"/>
      <stop offset=".55" stop-color="#fff" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="ot-mark-shade" cx=".62" cy="1" r=".7">
      <stop offset="0" stop-color="#05302E" stop-opacity=".35"/>
      <stop offset="1" stop-color="#05302E" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="ot-wave-engrave" x1="0" y1="28" x2="0" y2="41" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#03100D"/>
      <stop offset="1" stop-color="#0F3A33"/>
    </linearGradient>
    <filter id="ot-mark-shadow" x="-20%" y="-20%" width="140%" height="150%">
      <feDropShadow dx="0" dy="3" stdDeviation="3.2" flood-color="#000" flood-opacity=".5"/>
    </filter>
    <mask id="ot-mark-mask" maskUnits="userSpaceOnUse" x="0" y="0" width="64" height="64">
      <circle cx="32" cy="32" r="26" fill="#fff"/>
    </mask>
  </defs>
  <rect x="22" y="22" width="468" height="468" rx="124" fill="url(#ot-tile-gradient)"/>
  <rect x="22" y="22" width="468" height="468" rx="124" fill="url(#ot-tile-sheen)"/>
  <rect x="24" y="24" width="464" height="464" rx="122" fill="none" stroke="#C4FFEC" stroke-opacity=".16" stroke-width="3"/>
  <circle cx="256" cy="262" r="236" fill="url(#ot-tile-halo)"/>
  <g transform="translate(21.76 21.76) scale(7.32)">
    <circle cx="32" cy="32" r="26" fill="url(#ot-mark-gradient)" filter="url(#ot-mark-shadow)"/>
    <g mask="url(#ot-mark-mask)">
      <circle cx="32" cy="32" r="26" fill="url(#ot-mark-highlight)"/>
      <circle cx="32" cy="32" r="26" fill="url(#ot-mark-shade)"/>
      <path d="{WAVE_PATH}" fill="none" stroke="#fff" stroke-opacity=".45" stroke-width="7.4" stroke-linecap="round" transform="translate(0 .75)"/>
      <path d="{WAVE_PATH}" fill="none" stroke="url(#ot-wave-engrave)" stroke-width="7.4" stroke-linecap="round"/>
    </g>
    <circle cx="32" cy="32" r="25.6" fill="none" stroke="#fff" stroke-opacity=".35" stroke-width=".5"/>
  </g>
</svg>
"""


def svg_mono() -> str:
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" role="img" aria-labelledby="ot-title">
  <title id="ot-title">OxyTune</title>
  <mask id="ot-mono-mask" maskUnits="userSpaceOnUse" x="0" y="0" width="64" height="64">
    <circle cx="32" cy="32" r="29" fill="#fff"/>
    <path d="{WAVE_PATH}" fill="none" stroke="#000" stroke-width="8.4" stroke-linecap="round" {WAVE_A_TRANSFORM}/>
  </mask>
  <rect width="64" height="64" fill="currentColor" mask="url(#ot-mono-mask)"/>
</svg>
"""


def lerp_stops(t: np.ndarray, stops: list[tuple[float, tuple[int, int, int]]]):
    t = np.clip(t, 0.0, 1.0)
    output = np.zeros((*t.shape, 3), dtype=np.float32)
    for (pos0, color0), (pos1, color1) in zip(stops, stops[1:]):
        segment = (t >= pos0) & (t <= pos1)
        local = np.clip((t - pos0) / max(1e-6, pos1 - pos0), 0.0, 1.0)
        a = np.array(color0, dtype=np.float32)
        b = np.array(color1, dtype=np.float32)
        mixed = a[None, None, :] * (1.0 - local[..., None]) + b[None, None, :] * local[..., None]
        output = np.where(segment[..., None], mixed, output)
    return output


def blend_over(rgb: np.ndarray, color: tuple[int, int, int], alpha: np.ndarray) -> np.ndarray:
    source = np.array(color, dtype=np.float32)
    alpha = np.clip(alpha, 0.0, 1.0)[..., None]
    return rgb * (1.0 - alpha) + source[None, None, :] * alpha


def round_rect_sdf(u: np.ndarray, v: np.ndarray, cx: float, cy: float, half: float, radius: float) -> np.ndarray:
    qx = np.abs(u - cx) - (half - radius)
    qy = np.abs(v - cy) - (half - radius)
    outside = np.sqrt(np.maximum(qx, 0.0) ** 2 + np.maximum(qy, 0.0) ** 2)
    inside = np.minimum(np.maximum(qx, qy), 0.0)
    return outside + inside - radius


def bezier_points(cubic: tuple[tuple[float, float], ...], steps: int = 80) -> np.ndarray:
    p0, p1, p2, p3 = (np.array(point, dtype=np.float32) for point in cubic)
    ts = np.linspace(0.0, 1.0, steps, dtype=np.float32)[:, None]
    points = (
        (1 - ts) ** 3 * p0
        + 3 * (1 - ts) ** 2 * ts * p1
        + 3 * (1 - ts) * ts**2 * p2
        + ts**3 * p3
    )
    return points


def wave_points(scale: float = 1.0, offset: float = 0.0, transformed: bool = False) -> list[tuple[float, float]]:
    points = []
    for segment in WAVE_CUBICS:
        for x, y in bezier_points(segment):
            px, py = float(x), float(y)
            if transformed:
                px, py = apply_wave_a(px, py)
            points.append((offset + px * scale, offset + py * scale))
    return points


def apply_wave_a(x: float, y: float) -> tuple[float, float]:
    # SVG transform list is applied right to left:
    # translate(32 33) scale(1.08) translate(-32.35 -34.2)
    return (32.0 + 1.08 * (x - 32.35), 33.0 + 1.08 * (y - 34.2))


def stroke_mask(resolution: int, points: list[tuple[float, float]], stroke_px: float) -> np.ndarray:
    mask = Image.new("L", (resolution, resolution), 0)
    draw = ImageDraw.Draw(mask)
    width = max(1, round(stroke_px))
    cap_radius = width / 2.0
    for (x0, y0), (x1, y1) in zip(points, points[1:]):
        draw.line((x0, y0, x1, y1), fill=255, width=width)
    for px, py in points:
        draw.ellipse((px - cap_radius, py - cap_radius, px + cap_radius, py + cap_radius), fill=255)
    return np.asarray(mask) > 0


def render_tile(size: int) -> Image.Image:
    supersample = 16 if size <= 24 else 8 if size <= 64 else 4
    resolution = size * supersample
    coords = (np.arange(resolution, dtype=np.float32) + 0.5) / resolution
    u, v = np.meshgrid(coords * 512.0, coords * 512.0)

    tile_distance = round_rect_sdf(u, v, 256.0, 256.0, 234.0, 124.0)
    tile_mask = tile_distance <= 0.0

    gx0, gy0, gx1, gy1 = 70.0, 25.0, 440.0, 500.0
    t = ((u - gx0) * (gx1 - gx0) + (v - gy0) * (gy1 - gy0)) / ((gx1 - gx0) ** 2 + (gy1 - gy0) ** 2)
    rgb = lerp_stops(t, TILE_STOPS)

    sheen = np.clip(1.0 - (v / 512.0) / 0.42, 0.0, 1.0) * 0.13
    rgb = blend_over(rgb, (255, 255, 255), sheen)

    halo_distance = np.sqrt((u - 256.0) ** 2 + (v - 266.24) ** 2)
    halo_alpha = np.clip((halo_distance / 256.0 - 0.55) / 0.45, 0.0, 1.0)
    halo_alpha = 0.34 * (1.0 - halo_alpha)
    rgb = blend_over(rgb, (92, 240, 207), halo_alpha)

    outer_edge = round_rect_sdf(u, v, 256.0, 256.0, 232.0, 122.0) <= 0.0
    inner_edge = round_rect_sdf(u, v, 256.0, 256.0, 229.0, 119.0) <= 0.0
    edge_alpha = (outer_edge & ~inner_edge).astype(np.float32) * 0.16
    rgb = blend_over(rgb, (196, 255, 236), edge_alpha)

    optical = size < 40
    scale = 7.55 if optical else 7.32
    cut = 8.0 if optical else 7.4
    offset = 256.0 - 32.0 * scale
    mark_radius = 26.0 * scale
    factor = resolution / 512.0

    disc = (u - 256.0) ** 2 + (v - 256.0) ** 2 <= mark_radius**2
    shadow = Image.new("L", (resolution, resolution), 0)
    shadow_draw = ImageDraw.Draw(shadow)
    shadow_r = mark_radius * factor
    shadow_dy = 3.0 * scale * factor
    shadow_draw.ellipse(
        (
            256.0 * factor - shadow_r,
            256.0 * factor - shadow_r + shadow_dy,
            256.0 * factor + shadow_r,
            256.0 * factor + shadow_r + shadow_dy,
        ),
        fill=128,
    )
    shadow = shadow.filter(ImageFilter.GaussianBlur(radius=max(1.0, 3.2 * scale * factor)))
    rgb = blend_over(rgb, (0, 0, 0), np.asarray(shadow).astype(np.float32) / 255.0)

    mark_u = (u - offset) / scale
    mark_v = (v - offset) / scale
    mark_t = ((mark_u - 7.0) * 50.0 + (mark_v - 3.0) * 59.0) / (50.0**2 + 59.0**2)
    mark_rgb = lerp_stops(mark_t, [(0.0, CREAM), (0.44, MINT), (1.0, SKY)])

    highlight_cx = 6.0 + 0.34 * 52.0
    highlight_cy = 6.0 + 0.22 * 52.0
    highlight_r = 0.62 * 52.0
    highlight = np.clip(1.0 - np.sqrt((mark_u - highlight_cx) ** 2 + (mark_v - highlight_cy) ** 2) / highlight_r, 0.0, 1.0)
    highlight = np.where(highlight > 0.45, 0.55 * (highlight - 0.45) / 0.55, 0.0)
    mark_rgb = blend_over(mark_rgb, (255, 255, 255), highlight)

    shade_cx = 6.0 + 0.62 * 52.0
    shade_cy = 6.0 + 1.0 * 52.0
    shade_r = 0.70 * 52.0
    shade = np.clip(1.0 - np.sqrt((mark_u - shade_cx) ** 2 + (mark_v - shade_cy) ** 2) / shade_r, 0.0, 1.0) * 0.35
    mark_rgb = blend_over(mark_rgb, (5, 48, 46), shade)

    wave = stroke_mask(
        resolution,
        [(x * factor, y * factor) for x, y in wave_points(scale, offset)],
        cut * scale * factor,
    )
    wave_hi = stroke_mask(
        resolution,
        [(x * factor, (y + 0.75 * scale) * factor) for x, y in wave_points(scale, offset)],
        cut * scale * factor,
    )
    engrave_t = np.clip((mark_v - 28.0) / 13.0, 0.0, 1.0)
    engrave = lerp_stops(engrave_t, [(0.0, (3, 16, 13)), (1.0, (15, 58, 51))])
    mark_rgb = np.where(wave_hi[..., None] & disc[..., None], blend_over(mark_rgb, (255, 255, 255), np.full(mark_rgb.shape[:2], 0.45)), mark_rgb)
    mark_rgb = np.where(wave[..., None] & disc[..., None], engrave, mark_rgb)

    rgb = np.where(disc[..., None], mark_rgb, rgb)

    rim = np.abs(np.sqrt((u - 256.0) ** 2 + (v - 256.0) ** 2) - 25.6 * scale) <= max(0.6, 0.5 * scale)
    rgb = np.where(rim[..., None], blend_over(rgb, (255, 255, 255), np.full(rgb.shape[:2], 0.35)), rgb)

    alpha = np.where(tile_mask, 255.0, 0.0).astype(np.float32)
    rgba = np.concatenate([rgb, alpha[..., None]], axis=2).clip(0, 255).astype(np.uint8)
    image = Image.fromarray(rgba)
    return image.resize((size, size), Image.Resampling.LANCZOS)


# Paused tray variant: a pause badge in the lower-right corner, separated
# from the disc by a transparent ring so it stays legible at 16 px.
PAUSE_BADGE_CENTER = (48.5, 48.5)
PAUSE_BADGE_RADIUS = 15.5
PAUSE_BADGE_GAP = 4.5
PAUSE_BAR_HALF_WIDTH = 2.7
PAUSE_BAR_HALF_HEIGHT = 7.2
PAUSE_BAR_OFFSET = 4.6


def render_tray(size: int, light_glyph: bool, paused: bool = False) -> Image.Image:
    supersample = 16 if size <= 24 else 8
    resolution = size * supersample
    coords = (np.arange(resolution, dtype=np.float32) + 0.5) / resolution
    u, v = np.meshgrid(coords * 64.0, coords * 64.0)
    disc = (u - 32.0) ** 2 + (v - 32.0) ** 2 <= 29.0**2

    factor = resolution / 64.0
    stroke = 9.0 if size <= 20 else 8.4
    points = [(x * factor, y * factor) for x, y in wave_points(1.0, 0.0, transformed=True)]
    wave_mask = stroke_mask(resolution, points, stroke * factor)
    shape = disc & ~wave_mask
    if paused:
        bx, by = PAUSE_BADGE_CENTER
        badge_distance = np.sqrt((u - bx) ** 2 + (v - by) ** 2)
        shape &= badge_distance > PAUSE_BADGE_RADIUS + PAUSE_BADGE_GAP
        badge = badge_distance <= PAUSE_BADGE_RADIUS
        bars = np.zeros_like(badge)
        for sign in (-1.0, 1.0):
            bars |= (np.abs(u - (bx + sign * PAUSE_BAR_OFFSET)) <= PAUSE_BAR_HALF_WIDTH) & (
                np.abs(v - by) <= PAUSE_BAR_HALF_HEIGHT
            )
        shape |= badge & ~bars
    alpha = shape.astype(np.uint8) * 255
    color = (245, 250, 247) if light_glyph else (8, 25, 21)
    rgba = np.zeros((resolution, resolution, 4), dtype=np.uint8)
    rgba[..., 0] = color[0]
    rgba[..., 1] = color[1]
    rgba[..., 2] = color[2]
    rgba[..., 3] = alpha
    image = Image.fromarray(rgba)
    return image.resize((size, size), Image.Resampling.LANCZOS)


def write_ico(path: Path, frames: dict[int, Image.Image]) -> None:
    sizes = sorted(frames)
    payloads = []
    for size in sizes:
        import io

        buffer = io.BytesIO()
        frames[size].save(buffer, format="PNG", optimize=True)
        payloads.append(buffer.getvalue())

    offset = 6 + 16 * len(sizes)
    header = struct.pack("<HHH", 0, 1, len(sizes))
    directory = bytearray()
    for size, payload in zip(sizes, payloads):
        width = 0 if size >= 256 else size
        height = 0 if size >= 256 else size
        directory.extend(
            struct.pack("<BBBBHHII", width, height, 0, 0, 1, 32, len(payload), offset)
        )
        offset += len(payload)
    path.write_bytes(header + bytes(directory) + b"".join(payloads))


def main() -> None:
    ICONS_DIR.mkdir(parents=True, exist_ok=True)
    TRAY_DIR.mkdir(parents=True, exist_ok=True)
    BRAND_DIR.mkdir(parents=True, exist_ok=True)
    SRC_DIR.mkdir(parents=True, exist_ok=True)

    (SRC_DIR / "brand-mark.svg").write_text(svg_mark(), encoding="utf-8")
    (BRAND_DIR / "oxytune-icon.svg").write_text(svg_icon(), encoding="utf-8")
    (BRAND_DIR / "oxytune-mark-gradient.svg").write_text(svg_mark(), encoding="utf-8")
    (BRAND_DIR / "oxytune-mark-mono.svg").write_text(svg_mono(), encoding="utf-8")

    frames: dict[int, Image.Image] = {}
    for size in ICON_SIZES:
        frame = render_tile(size)
        frames[size] = frame
        if size == 512:
            frame.save(ICONS_DIR / "icon.png", optimize=True)
        elif size == 256:
            frame.save(ICONS_DIR / "256x256.png", optimize=True)
            frame.save(ICONS_DIR / "128x128@2x.png", optimize=True)
        else:
            frame.save(ICONS_DIR / f"{size}x{size}.png", optimize=True)
    write_ico(ICONS_DIR / "icon.ico", {size: frames[size] for size in ICO_SIZES})

    raw_tray_dir = TRAY_DIR / "raw"
    raw_tray_dir.mkdir(exist_ok=True)
    for size in TRAY_SIZES:
        for light_glyph, name in ((True, "tray-on-dark"), (False, "tray-on-light")):
            for paused, suffix in ((False, ""), (True, "-paused")):
                frame = render_tray(size, light_glyph, paused)
                frame.save(TRAY_DIR / f"{name}{suffix}-{size}.png", optimize=True)
                (raw_tray_dir / f"{name}{suffix}-{size}.rgba").write_bytes(frame.tobytes())

    print("Generated OxyTune brand assets:")
    print(f"  mark  -> {SRC_DIR / 'brand-mark.svg'}")
    print(f"  icon  -> {BRAND_DIR / 'oxytune-icon.svg'}")
    print(f"  raster/ICO -> {ICONS_DIR}")
    tray_png = len(TRAY_SIZES) * 4
    tray_rgba = len(TRAY_SIZES) * 4
    print(f"  tray  -> {TRAY_DIR} ({tray_png} PNG + {tray_rgba} RGBA, including paused variants)")


if __name__ == "__main__":
    main()
