//! Real desktop implementation of [`Shell`](crate::app::Shell).

use crate::app::Shell;
use crate::mode::{self, Mode, Rect};
use crate::OverlayWindow;
use slint::ComponentHandle;
use slint::winit_030::{WinitWindowAccessor, winit};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::SingleInstance;

/// Selects the winit backend with the software renderer (no GPU context) and
/// makes every window a borderless, always-on-top tool window without a taskbar button.
pub fn init_backend() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(|attrs| {
            let attrs = attrs
                .with_decorations(false)
                .with_transparent(true)
                .with_resizable(false)
                .with_window_level(winit::window::WindowLevel::AlwaysOnTop);
            #[cfg(windows)]
            let attrs = {
                use winit::platform::windows::WindowAttributesExtWindows;
                attrs.with_skip_taskbar(true)
            };
            attrs
        })
        .select()
}

/// `%APPDATA%\RPCapital` on Windows, `~/.rp-capital` elsewhere.
pub fn data_dir() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("RPCapital");
    }
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".rp-capital")
}

pub struct NativeShell {
    hotkeys: global_hotkey::GlobalHotKeyManager,
    registered: std::cell::RefCell<Vec<global_hotkey::hotkey::HotKey>>,
    #[cfg(windows)]
    game_window: std::cell::Cell<Option<windows::Hwnd>>,
}

impl NativeShell {
    pub fn new() -> Result<Self, global_hotkey::Error> {
        Ok(Self {
            hotkeys: global_hotkey::GlobalHotKeyManager::new()?,
            registered: std::cell::RefCell::new(Vec::new()),
            #[cfg(windows)]
            game_window: std::cell::Cell::new(None),
        })
    }

    /// Primary monitor in logical pixels — in borderless mode that is where the game is.
    fn screen(window: &OverlayWindow) -> Option<(Rect, f64)> {
        window.window().with_winit_window(|w| {
            let m = w.primary_monitor().or_else(|| w.current_monitor())?;
            let scale = m.scale_factor();
            let (pos, size) = (m.position(), m.size());
            let logical = |v: i32| (v as f64 / scale).round() as i32;
            Some((Rect { x: logical(pos.x), y: logical(pos.y), w: logical(size.width as i32), h: logical(size.height as i32) }, scale))
        })?
    }
}

impl Shell for NativeShell {
    fn set_hotkeys(&self, config: &crate::config::Config) -> Result<(), String> {
        config.validate_hotkeys()?;
        let (quick, analysis) = config.hotkeys();
        let desired = vec![quick, analysis];
        let mut current = self.registered.borrow_mut();
        let mut added = Vec::new();
        // Keep existing registrations alive until all new keys are available.
        // This also allows swapping the two panel keys without an OS conflict.
        for key in desired.iter().filter(|key| !current.contains(key)) {
            if self.hotkeys.register(*key).is_err() {
                for key in added { let _ = self.hotkeys.unregister(key); }
                return Err("Клавиша занята другой программой. Выбери другую комбинацию.".into());
            }
            added.push(*key);
        }
        let mut removed = Vec::new();
        for key in current.iter().filter(|key| !desired.contains(key)) {
            if self.hotkeys.unregister(*key).is_err() {
                for key in removed { let _ = self.hotkeys.register(key); }
                for key in added { let _ = self.hotkeys.unregister(key); }
                return Err("Не удалось изменить системные горячие клавиши.".into());
            }
            removed.push(*key);
        }
        *current = desired;
        Ok(())
    }

    fn apply_mode(&self, window: &OverlayWindow, mode: Mode) {
        if mode == Mode::Hidden {
            let _ = window.hide();
            #[cfg(windows)]
            {
                if let Some(game) = self.game_window.take() {
                    windows::focus(game);
                }
                windows::trim_working_set();
            }
            return;
        }
        #[cfg(windows)]
        if !window.window().is_visible() {
            self.game_window.set(windows::foreground());
        }
        // The native window only exists after the first show; place it right after.
        let _ = window.show();
        if let Some((screen, scale)) = Self::screen(window)
            && let Some(r) = mode::geometry(mode, screen)
        {
            let px = |v: i32| (v as f64 * scale).round() as i32;
            window.window().set_position(slint::PhysicalPosition::new(px(r.x), px(r.y)));
            window.window().set_size(slint::PhysicalSize::new(px(r.w) as u32, px(r.h) as u32));
        }
        window.window().with_winit_window(|w| w.focus_window());
    }

    fn clipboard_image(&self) -> Result<(u32, u32, Vec<u8>), String> {
        let mut clipboard = arboard::Clipboard::new().map_err(|_| "Буфер обмена недоступен.".to_string())?;
        let img = clipboard.get_image().map_err(|_| "В буфере нет картинки. Сделай скриншот: Win+Shift+S.".to_string())?;
        Ok((img.width as u32, img.height as u32, img.bytes.into_owned()))
    }

    fn open_url(&self, url: &str) {
        #[cfg(windows)]
        let opener = "explorer";
        #[cfg(target_os = "macos")]
        let opener = "open";
        #[cfg(not(any(windows, target_os = "macos")))]
        let opener = "xdg-open";
        let _ = std::process::Command::new(opener).arg(url).spawn();
    }

    fn quit(&self) {
        let _ = slint::quit_event_loop();
    }

    fn now_ms(&self) -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
    }

    fn utc_offset_s(&self) -> i64 {
        time::UtcOffset::current_local_offset().map_or(0, |o| o.whole_seconds() as i64)
    }
}
