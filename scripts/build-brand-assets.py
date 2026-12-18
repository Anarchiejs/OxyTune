"""Generate OxyTune's approved "Inner Wave" brand assets.

The SVG masters and all PNG/ICO/tray exports come from this file so the mark,
its optical sizes, and the application icons cannot drift apart.

Run with Python 3, Pillow, and NumPy from the repository root:
    python scripts/build-brand-assets.py
"""

from __future__ import annotations

import math
import struct
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw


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
    (0.0, (20, 59, 52)),
    (0.48, (10, 33, 30)),
    (1.0, (5, 15, 14)),
]
WAVE_CUBICS = [
    ((16.5, 36.8), (22.2, 28.2), (28.4, 28.1), (33.7, 34.8)),
    ((33.7, 34.8), (38.1, 40.2), (43.8, 39.6), (48.2, 33.2)),
]
WAVE_PATH = (
    "M16.5 36.8 C22.2 28.2 28.4 28.1 33.7 34.8 "
    "C38.1 40.2 43.8 39.6 48.2 33.2"
)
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
    <mask id="ot-mark-mask" maskUnits="userSpaceOnUse" x="0" y="0" width="64" height="64">
      <circle cx="32" cy="32" r="26" fill="#fff"/>
      <path d="{WAVE_PATH}" fill="none" stroke="#000" stroke-width="6.2" stroke-linecap="round"/>
    </mask>
  </defs>
  <rect width="64" height="64" fill="url(#ot-mark-gradient)" mask="url(#ot-mark-mask)"/>
</svg>
"""


def svg_icon() -> str:
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" role="img" aria-labelledby="ot-title">
  <title id="ot-title">OxyTune</title>
  <defs>
    <linearGradient id="ot-tile-gradient" x1="70" y1="25" x2="440" y2="500" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#143B34"/>
      <stop offset=".48" stop-color="#0A211E"/>
      <stop offset="1" stop-color="#050F0E"/>
    </linearGradient>
    <radialGradient id="ot-tile-glow" cx=".25" cy=".08" r=".88">
      <stop offset="0" stop-color="#76F2CF" stop-opacity=".25"/>
      <stop offset=".58" stop-color="#76F2CF" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="ot-tile-halo" cx=".5" cy="50%" r=".5">
      <stop offset="0" stop-color="#4CE8CA" stop-opacity=".28"/>
      <stop offset="1" stop-color="#4CE8CA" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="ot-mark-gradient" x1="7" y1="3" x2="57" y2="62" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#FFF0BD"/>
      <stop offset=".44" stop-color="#8BF4D3"/>
      <stop offset="1" stop-color="#3AB8F4"/>
    </linearGradient>
  </defs>
  <rect x="22" y="22" width="468" height="468" rx="124" fill="url(#ot-tile-gradient)"/>
  <rect x="22" y="22" width="468" height="468" rx="124" fill="url(#ot-tile-glow)"/>
  <rect x="24" y="24" width="464" height="464" rx="122" fill="none" stroke="#C4FFEC" stroke-opacity=".14" stroke-width="3"/>
  <circle cx="256" cy="263" r="208" fill="url(#ot-tile-halo)"/>
  <g transform="translate(36.8 36.8) scale(6.85)">
    <mask id="ot-mark-mask" maskUnits="userSpaceOnUse" x="0" y="0" width="64" height="64">
      <circle cx="32" cy="32" r="26" fill="#fff"/>
      <path d="{WAVE_PATH}" fill="none" stroke="#000" stroke-width="6.2" stroke-linecap="round"/>
    </mask>
    <rect width="64" height="64" fill="url(#ot-mark-gradient)" mask="url(#ot-mark-mask)"/>
  </g>
</svg>
"""


def svg_mono() -> str:
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" role="img" aria-labelledby="ot-title">
  <title id="ot-title">OxyTune</title>
  <mask id="ot-mono-mask" maskUnits="userSpaceOnUse" x="0" y="0" width="64" height="64">
    <circle cx="32" cy="32" r="27.4" fill="#fff"/>
    <path d="{WAVE_PATH}" fill="none" stroke="#000" stroke-width="7.2" stroke-linecap="round"/>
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


def wave_points(scale: float = 1.0, offset: float = 0.0) -> list[tuple[float, float]]:
    points = []
    for segment in WAVE_CUBICS:
        for x, y in bezier_points(segment):
            points.append((offset + float(x) * scale, offset + float(y) * scale))
    return points


def render_tile(size: int) -> Image.Image:
    supersample = 16 if size <= 24 else 8 if size <= 64 else 4
    resolution = size * supersample
    coords = (np.arange(resolution, dtype=np.float32) + 0.5) / resolution
    u, v = np.meshgrid(coords * 512.0, coords * 512.0)

    tile_distance = round_rect_sdf(u, v, 256.0, 256.0, 234.0, 124.0)
    tile_mask = tile_distance <= 0.0

    # Linear tile gradient.
    gx0, gy0, gx1, gy1 = 70.0, 25.0, 440.0, 500.0
    t = ((u - gx0) * (gx1 - gx0) + (v - gy0) * (gy1 - gy0)) / ((gx1 - gx0) ** 2 + (gy1 - gy0) ** 2)
    rgb = lerp_stops(t, TILE_STOPS)

    # Soft top-left oxygen glow.
    glow_distance = np.sqrt((u - 128.0) ** 2 + (v - 40.96) ** 2)
    glow_alpha = 0.25 * np.clip(1.0 - glow_distance / (0.58 * 0.88 * 512.0), 0.0, 1.0)
    rgb = blend_over(rgb, (118, 242, 207), glow_alpha)

    # Halo behind the mark.
    halo_distance = np.sqrt((u - 256.0) ** 2 + (v - 263.0) ** 2)
    halo_alpha = 0.28 * np.clip(1.0 - halo_distance / 208.0, 0.0, 1.0)
    rgb = blend_over(rgb, (76, 232, 202), halo_alpha)

    # Restrained 3 px inner edge highlight.
    outer_edge = round_rect_sdf(u, v, 256.0, 256.0, 232.0, 122.0) <= 0.0
    inner_edge = round_rect_sdf(u, v, 256.0, 256.0, 229.0, 119.0) <= 0.0
    edge_alpha = (outer_edge & ~inner_edge).astype(np.float32) * 0.14
    rgb = blend_over(rgb, (196, 255, 236), edge_alpha)

    # Optical sizing: tiny sizes get a larger mark and a bolder cut.
    optical = size < 40
    scale = 7.15 if optical else 6.85
    cut = 7.2 if optical else 6.2
    offset = 256.0 - 32.0 * scale
    mark_radius = 26.0 * scale
    mask = Image.new("L", (resolution, resolution), 0)
    draw = ImageDraw.Draw(mask)
    factor = resolution / 512.0
    points = [(x * factor, y * factor) for x, y in wave_points(scale, offset)]
    stroke_px = max(1, round(cut * scale * factor))
    cap_radius = stroke_px / 2.0
    for (x0, y0), (x1, y1) in zip(points, points[1:]):
        draw.line((x0, y0, x1, y1), fill=255, width=stroke_px)
    for px, py in points:
        draw.ellipse((px - cap_radius, py - cap_radius, px + cap_radius, py + cap_radius), fill=255)
    wave_mask = np.asarray(mask) > 0

    disc_mask = ((u - 256.0) ** 2 + (v - 256.0) ** 2 <= mark_radius**2) & ~wave_mask
    mark_u = (u - offset) / scale
    mark_v = (v - offset) / scale
    mark_t = ((mark_u - 7.0) * 50.0 + (mark_v - 3.0) * 59.0) / (50.0**2 + 59.0**2)
    mark_rgb = lerp_stops(
        mark_t,
        [(0.0, CREAM), (0.44, MINT), (1.0, SKY)],
    )
    rgb = np.where(disc_mask[..., None], mark_rgb, rgb)

    alpha = np.where(tile_mask, 255.0, 0.0).astype(np.float32)
    rgba = np.concatenate([rgb, alpha[..., None]], axis=2).clip(0, 255).astype(np.uint8)
    image = Image.fromarray(rgba)
    return image.resize((size, size), Image.Resampling.LANCZOS)


def render_tray(size: int, light_glyph: bool) -> Image.Image:
    supersample = 16 if size <= 24 else 8
    resolution = size * supersample
    coords = (np.arange(resolution, dtype=np.float32) + 0.5) / resolution
    u, v = np.meshgrid(coords * 64.0, coords * 64.0)
    disc = (u - 32.0) ** 2 + (v - 32.0) ** 2 <= 27.4**2

    mask = Image.new("L", (resolution, resolution), 0)
    draw = ImageDraw.Draw(mask)
    factor = resolution / 64.0
    points = [(x * factor, y * factor) for x, y in wave_points(1.0, 0.0)]
    stroke_px = max(1, round(7.2 * factor))
    cap_radius = stroke_px / 2.0
    for (x0, y0), (x1, y1) in zip(points, points[1:]):
        draw.line((x0, y0, x1, y1), fill=255, width=stroke_px)
    for px, py in points:
        draw.ellipse((px - cap_radius, py - cap_radius, px + cap_radius, py + cap_radius), fill=255)
    wave_mask = np.asarray(mask) > 0
    alpha = (disc & ~wave_mask).astype(np.uint8) * 255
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
            frame = render_tray(size, light_glyph)
            frame.save(TRAY_DIR / f"{name}-{size}.png", optimize=True)
            # Raw RGBA lets the tray swap icons without a PNG decoder at runtime.
            (raw_tray_dir / f"{name}-{size}.rgba").write_bytes(frame.tobytes())

    print("Generated OxyTune brand assets:")
    print(f"  mark  -> {SRC_DIR / 'brand-mark.svg'}")
    print(f"  icon  -> {BRAND_DIR / 'oxytune-icon.svg'}")
    print(f"  raster/ICO -> {ICONS_DIR}")
    print(f"  tray  -> {TRAY_DIR} ({len(TRAY_SIZES) * 2} files)")


if __name__ == "__main__":
    main()
