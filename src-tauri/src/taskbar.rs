//! Windows taskbar integration for the visible window: Previous / Play-Pause
//! / Next buttons in the thumbnail preview, and the track progress on the
//! taskbar button.
//!
//! Both exist only while the window exists. The thumbnail buttons live on the
//! window's taskbar button and disappear with it, so the windowless
//! background process keeps no icons, COM objects, or subclass procedures.

use tauri::{AppHandle, Manager};

/// Progress shown on the taskbar button, sent by the window about once a
/// second while it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressMode {
    None,
    Playing,
    Paused,
}

impl ProgressMode {
    pub fn parse(value: &str) -> Self {
        match value {
            "playing" => Self::Playing,
            "paused" => Self::Paused,
            _ => Self::None,
        }
    }
}

/// Integer percentage for the taskbar progress bar (0-100).
pub fn progress_percent(position_ms: u64, duration_ms: u64) -> u64 {
    if duration_ms == 0 {
        return 0;
    }
    (position_ms.min(duration_ms) * 100 / duration_ms).min(100)
}

pub fn set_progress(app: &AppHandle, mode: ProgressMode, position_ms: u64, duration_ms: u64) {
    use tauri::window::{ProgressBarState, ProgressBarStatus};

    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let state = match mode {
        ProgressMode::None => ProgressBarState {
            status: Some(ProgressBarStatus::None),
            progress: None,
        },
        ProgressMode::Playing => ProgressBarState {
            status: Some(ProgressBarStatus::Normal),
            progress: Some(progress_percent(position_ms, duration_ms)),
        },
        ProgressMode::Paused => ProgressBarState {
            status: Some(ProgressBarStatus::Paused),
            progress: Some(progress_percent(position_ms, duration_ms)),
        },
    };
    if let Err(error) = window.set_progress_bar(state) {
        tracing::debug!(%error, "Could not update the taskbar progress");
    }
}

/// Installs the thumbnail toolbar on a freshly created window.
pub fn attach(app: &AppHandle) {
    #[cfg(windows)]
    {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || thumbbar::attach(&handle));
    }
    #[cfg(not(windows))]
    let _ = app;
}

/// Switches the middle thumbnail button between Play and Pause.
pub fn set_playing(app: &AppHandle, playing: bool) {
    #[cfg(windows)]
    {
        if app.get_webview_window("main").is_none() {
            return;
        }
        let _ = app.run_on_main_thread(move || thumbbar::set_playing(playing));
    }
    #[cfg(not(windows))]
    let _ = (app, playing);
}

/// Glyphs for the thumbnail buttons, drawn at the system small-icon size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Previous,
    Play,
    Pause,
    Next,
}

/// Renders a white glyph as straight-alpha BGRA pixels (top-down rows),
/// with 4x4 supersampled edges. Shapes are convex polygons on a 16-unit grid.
pub fn render_glyph(glyph: Glyph, size: u32) -> Vec<u8> {
    type Polygon = &'static [(f32, f32)];
    const PLAY: Polygon = &[(4.6, 2.6), (13.2, 8.0), (4.6, 13.4)];
    const BAR_LEFT: Polygon = &[(3.6, 2.8), (6.6, 2.8), (6.6, 13.2), (3.6, 13.2)];
    const BAR_RIGHT: Polygon = &[(9.4, 2.8), (12.4, 2.8), (12.4, 13.2), (9.4, 13.2)];
    const NEXT_TRIANGLE: Polygon = &[(2.6, 3.0), (10.2, 8.0), (2.6, 13.0)];
    const NEXT_BAR: Polygon = &[(10.8, 3.0), (13.2, 3.0), (13.2, 13.0), (10.8, 13.0)];
    const PREVIOUS_TRIANGLE: Polygon = &[(13.4, 3.0), (13.4, 13.0), (5.8, 8.0)];
    const PREVIOUS_BAR: Polygon = &[(2.8, 3.0), (5.2, 3.0), (5.2, 13.0), (2.8, 13.0)];

    let shapes: &[Polygon] = match glyph {
        Glyph::Play => &[PLAY],
        Glyph::Pause => &[BAR_LEFT, BAR_RIGHT],
        Glyph::Next => &[NEXT_TRIANGLE, NEXT_BAR],
        Glyph::Previous => &[PREVIOUS_TRIANGLE, PREVIOUS_BAR],
    };
    let size = size.max(8);
    let scale = 16.0 / size as f32;
    let mut pixels = vec![0_u8; (size * size * 4) as usize];
    const SAMPLES: u32 = 4;
    for y in 0..size {
        for x in 0..size {
            let mut covered = 0_u32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let px = (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32) * scale;
                    let py = (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32) * scale;
                    if shapes.iter().any(|shape| inside_convex(shape, px, py)) {
                        covered += 1;
                    }
                }
            }
            let alpha = (covered * 255 / (SAMPLES * SAMPLES)) as u8;
            let offset = ((y * size + x) * 4) as usize;
            pixels[offset..offset + 4].copy_from_slice(&[255, 255, 255, alpha]);
        }
    }
    pixels
}

fn inside_convex(polygon: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut sign = 0.0_f32;
    for (index, &(ax, ay)) in polygon.iter().enumerate() {
        let (bx, by) = polygon[(index + 1) % polygon.len()];
        let cross = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
        if cross.abs() < f32::EPSILON {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

#[cfg(windows)]
mod thumbbar {
    use std::cell::RefCell;

    use oxytune_core::engine::EngineHandle;
    use tauri::{AppHandle, Manager};
    use windows::{
        core::w,
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, WPARAM},
            Graphics::Gdi::{
                CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
                DIB_RGB_COLORS, HGDIOBJ,
            },
            System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
            UI::{
                Shell::{
                    DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass,
                    TaskbarList, THBF_ENABLED, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON,
                },
                WindowsAndMessaging::{
                    CreateIconIndirect, DestroyIcon, GetSystemMetrics, RegisterWindowMessageW,
                    HICON, ICONINFO, SM_CXSMICON, WM_COMMAND, WM_NCDESTROY,
                },
            },
        },
    };

    use super::{render_glyph, Glyph};

    const SUBCLASS_ID: usize = 0x0A7E_7B0B;
    const THBN_CLICKED: u32 = 0x1800;
    const BUTTON_PREVIOUS: u32 = 1;
    const BUTTON_PLAY_PAUSE: u32 = 2;
    const BUTTON_NEXT: u32 = 3;

    struct Thumbbar {
        app: AppHandle,
        hwnd: HWND,
        taskbar: ITaskbarList3,
        previous: HICON,
        play: HICON,
        pause: HICON,
        next: HICON,
        playing: bool,
        button_created_message: u32,
    }

    impl Drop for Thumbbar {
        fn drop(&mut self) {
            unsafe {
                // SAFETY: these HICONs were created by `icon` and are owned
                // exclusively by this Thumbbar until WM_NCDESTROY drops it.
                for icon in [self.previous, self.play, self.pause, self.next] {
                    let _ = DestroyIcon(icon);
                }
            }
        }
    }

    thread_local! {
        // Owned by the main (UI) thread, which runs every function here.
        static THUMBBAR: RefCell<Option<Thumbbar>> = const { RefCell::new(None) };
    }

    pub fn attach(app: &AppHandle) {
        let Some(window) = app.get_webview_window("main") else {
            return;
        };
        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        let hwnd = HWND(hwnd.0 as _);
        if THUMBBAR.with(|cell| cell.borrow().as_ref().is_some_and(|bar| bar.hwnd == hwnd)) {
            return;
        }
        let playing = matches!(
            app.state::<EngineHandle>().snapshot().status.as_str(),
            "playing" | "buffering"
        );
        // SAFETY: `hwnd` is the live main window on the UI thread.
        let created = unsafe { create(app, hwnd, playing) };
        match created {
            Ok(bar) => {
                THUMBBAR.with(|cell| *cell.borrow_mut() = Some(bar));
                unsafe {
                    // SAFETY: subclass is installed on the same HWND and
                    // removed in WM_NCDESTROY before the window dies.
                    let _ = SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0);
                }
                // The taskbar button normally exists already; when it does not,
                // the TaskbarButtonCreated message adds the buttons later.
                add_buttons();
            }
            Err(error) => tracing::warn!(%error, "Taskbar thumbnail buttons are unavailable"),
        }
    }

    unsafe fn create(
        app: &AppHandle,
        hwnd: HWND,
        playing: bool,
    ) -> windows::core::Result<Thumbbar> {
        // SAFETY: COM is initialized by Tauri on this STA/UI thread.
        let taskbar: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
        taskbar.HrInit()?;
        let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 64) as u32;
        let previous = icon(Glyph::Previous, size)?;
        let play = match icon(Glyph::Play, size) {
            Ok(icon) => icon,
            Err(error) => {
                destroy_icons(&[previous]);
                return Err(error);
            }
        };
        let pause = match icon(Glyph::Pause, size) {
            Ok(icon) => icon,
            Err(error) => {
                destroy_icons(&[previous, play]);
                return Err(error);
            }
        };
        let next = match icon(Glyph::Next, size) {
            Ok(icon) => icon,
            Err(error) => {
                destroy_icons(&[previous, play, pause]);
                return Err(error);
            }
        };
        Ok(Thumbbar {
            app: app.clone(),
            hwnd,
            taskbar,
            previous,
            play,
            pause,
            next,
            playing,
            button_created_message: RegisterWindowMessageW(w!("TaskbarButtonCreated")),
        })
    }

    unsafe fn destroy_icons(icons: &[HICON]) {
        // SAFETY: each handle was returned by CreateIconIndirect in `icon`.
        for icon in icons {
            let _ = DestroyIcon(*icon);
        }
    }

    unsafe fn icon(glyph: Glyph, size: u32) -> windows::core::Result<HICON> {
        let pixels = render_glyph(glyph, size);
        let header = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let info = BITMAPINFO {
            bmiHeader: header,
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(color.0));
            return Err(windows::core::Error::from_thread());
        }
        // SAFETY: `bits` points at a DIB of `pixels.len()` bytes.
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
        let mask_bits = vec![0_u8; (size.div_ceil(16) * 2 * size) as usize];
        let mask = CreateBitmap(
            size as i32,
            size as i32,
            1,
            1,
            Some(mask_bits.as_ptr() as *const _),
        );
        if mask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(color.0));
            return Err(windows::core::Error::from_thread());
        }
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let result = CreateIconIndirect(&info);
        let _ = DeleteObject(HGDIOBJ(color.0));
        let _ = DeleteObject(HGDIOBJ(mask.0));
        result
    }

    fn tooltip(text: &str) -> [u16; 260] {
        let mut buffer = [0_u16; 260];
        for (slot, unit) in buffer.iter_mut().zip(text.encode_utf16().take(259)) {
            *slot = unit;
        }
        buffer
    }

    fn buttons(bar: &Thumbbar) -> [THUMBBUTTON; 3] {
        let make = |id: u32, icon: HICON, tip: &str| THUMBBUTTON {
            dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
            iId: id,
            iBitmap: 0,
            hIcon: icon,
            szTip: tooltip(tip),
            dwFlags: THBF_ENABLED,
        };
        [
            make(BUTTON_PREVIOUS, bar.previous, "Previous track"),
            if bar.playing {
                make(BUTTON_PLAY_PAUSE, bar.pause, "Pause")
            } else {
                make(BUTTON_PLAY_PAUSE, bar.play, "Play")
            },
            make(BUTTON_NEXT, bar.next, "Next track"),
        ]
    }

    fn add_buttons() {
        THUMBBAR.with(|cell| {
            if let Some(bar) = cell.borrow().as_ref() {
                let set = buttons(bar);
                // Adding twice fails harmlessly; updating keeps them current.
                unsafe {
                    // SAFETY: ITaskbarList3 and HWND belong to this live window.
                    match bar.taskbar.ThumbBarAddButtons(bar.hwnd, &set) {
                        Ok(()) => tracing::info!("Taskbar thumbnail buttons added"),
                        Err(_) => {
                            let _ = bar.taskbar.ThumbBarUpdateButtons(bar.hwnd, &set);
                        }
                    }
                }
            }
        });
    }

    pub fn set_playing(playing: bool) {
        THUMBBAR.with(|cell| {
            if let Some(bar) = cell.borrow_mut().as_mut() {
                if bar.playing == playing {
                    return;
                }
                bar.playing = playing;
                let set = buttons(bar);
                unsafe {
                    // SAFETY: updates the existing Play/Pause thumbnail button.
                    let _ = bar.taskbar.ThumbBarUpdateButtons(bar.hwnd, &set[1..2]);
                }
            }
        });
    }

    fn dispatch(button: u32) {
        let app = THUMBBAR.with(|cell| cell.borrow().as_ref().map(|bar| bar.app.clone()));
        let Some(app) = app else {
            return;
        };
        let engine = app.state::<EngineHandle>().inner().clone();
        tauri::async_runtime::spawn(async move {
            let result = match button {
                BUTTON_PREVIOUS => engine.previous().await,
                BUTTON_PLAY_PAUSE => engine.play_pause().await,
                BUTTON_NEXT => engine.next().await,
                _ => Ok(()),
            };
            if let Err(error) = result {
                tracing::warn!(%error, button, "Taskbar button action failed");
            }
        });
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if message == WM_COMMAND && ((wparam.0 >> 16) & 0xFFFF) as u32 == THBN_CLICKED {
            dispatch((wparam.0 & 0xFFFF) as u32);
            return LRESULT(0);
        }
        if message == WM_NCDESTROY {
            // SAFETY: removes the subclass installed in `attach` for this HWND.
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
            THUMBBAR.with(|cell| {
                let mut slot = cell.borrow_mut();
                if slot.as_ref().is_some_and(|bar| bar.hwnd == hwnd) {
                    *slot = None;
                }
            });
        } else {
            let created = THUMBBAR.with(|cell| {
                cell.borrow().as_ref().is_some_and(|bar| {
                    bar.button_created_message != 0 && message == bar.button_created_message
                })
            });
            if created {
                add_buttons();
            }
        }
        // SAFETY: forwards unhandled messages to the previous window procedure.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_a_clamped_percentage() {
        assert_eq!(progress_percent(0, 0), 0);
        assert_eq!(progress_percent(50_000, 200_000), 25);
        assert_eq!(progress_percent(300_000, 200_000), 100);
    }

    #[test]
    fn progress_modes_parse_from_the_front_end() {
        assert_eq!(ProgressMode::parse("playing"), ProgressMode::Playing);
        assert_eq!(ProgressMode::parse("paused"), ProgressMode::Paused);
        assert_eq!(ProgressMode::parse("none"), ProgressMode::None);
        assert_eq!(ProgressMode::parse("anything"), ProgressMode::None);
    }

    #[test]
    fn glyphs_have_opaque_cores_and_transparent_corners() {
        for glyph in [Glyph::Previous, Glyph::Play, Glyph::Pause, Glyph::Next] {
            for size in [16_u32, 20, 24, 32] {
                let pixels = render_glyph(glyph, size);
                assert_eq!(pixels.len(), (size * size * 4) as usize);
                assert_eq!(pixels[3], 0, "{glyph:?} {size}px top-left corner");
                let opaque = pixels.chunks(4).filter(|pixel| pixel[3] == 255).count();
                assert!(
                    opaque > (size * size / 10) as usize,
                    "{glyph:?} {size}px coverage"
                );
            }
        }
    }

    #[test]
    fn play_and_pause_glyphs_differ() {
        assert_ne!(
            render_glyph(Glyph::Play, 16),
            render_glyph(Glyph::Pause, 16)
        );
    }
}
