# OxyTune brand assets

The approved OxyTune mark is **Inner Wave**, Fluent version: a full, luminous
oxygen disc crossed by a single musical breath. It deliberately avoids the
generic play triangle and music note used by most players. The approved
revision keeps that identity, with a larger disc, a thicker wave, and a
restrained relief (highlight, shade, carried shadow, halo).

## Files

- `oxytune-icon.svg` — master application icon, 512 × 512 viewBox.
- `oxytune-mark-gradient.svg` — transparent gradient mark used in the header and
  cover placeholder (`src/brand-mark.svg` is the copy served by the frontend).
- `oxytune-mark-mono.svg` — transparent monochrome mark for documentation and
  future single-colour surfaces.
- `src-tauri/icons/` — generated application PNGs and the multi-frame
  `icon.ico` used by Windows, Explorer, shortcuts and the installer.
- `src-tauri/icons/tray/` — generated 16–48 px tray glyphs in two theme variants
  plus raw RGBA copies for the embedded tray loader. `tray-on-dark-*` uses a
  light glyph for a dark taskbar; `tray-on-light-*` uses a dark glyph for a
  light taskbar. Paused variants use the `tray-on-*-paused-*` names and the
  matching `.rgba` copies.

## Rules

- Keep the disc whole. On the application icon the wave is engraved into the
  disc. On the header, tray and monochrome marks the wave is a transparent
  cut-out.
- Use only the approved gradient: `#FFF0BD` → `#8BF4D3` → `#3AB8F4`.
- Use the icon tile for the taskbar and installer. Use the transparent glyph for
  the header and notification area.
- Do not shrink a single raster icon to every size. The generator renders
  optical variants: 16–32 px icons enlarge the disc and thicken the wave.
- The app's dynamic accent colours belong to the interface palette, not to the
  brand mark.

## Regenerate

From the repository root, with Python 3, Pillow and NumPy installed:

```powershell
python scripts/build-brand-assets.py
```

The script is the single source for the SVG masters, PNG exports and ICO frames.
After replacing the icons in an installed copy on Windows, reinstall or refresh
the shortcut so Explorer does not keep showing a cached older icon.
