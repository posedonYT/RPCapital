//! Overlay visibility state machine and window placement.
//!
//! In `Hidden` the window is not shown at all: nothing is rendered, no timers run,
//! and the game keeps keyboard focus.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Hidden,
    Quick,
    Analysis,
}

impl Mode {
    pub fn from_index(i: i32) -> Mode {
        match i {
            1 => Mode::Quick,
            2 => Mode::Analysis,
            _ => Mode::Hidden,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            Mode::Hidden => 0,
            Mode::Quick => 1,
            Mode::Analysis => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    ToggleQuick,
    ToggleAnalysis,
    Escape,
    Show(Mode),
}

pub fn next(current: Mode, command: Command) -> Mode {
    match command {
        Command::ToggleQuick if current == Mode::Quick => Mode::Hidden,
        Command::ToggleQuick => Mode::Quick,
        Command::ToggleAnalysis if current == Mode::Analysis => Mode::Hidden,
        Command::ToggleAnalysis => Mode::Analysis,
        Command::Escape => Mode::Hidden,
        Command::Show(mode) => mode,
    }
}

/// Rectangle in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub const QUICK_SIZE: (i32, i32) = (400, 860);
pub const ANALYSIS_SIZE: (i32, i32) = (1120, 860);
const MARGIN: i32 = 24;

/// The window is only as large as the visible panel, so the game stays clickable
/// around it and the software renderer touches as few pixels as possible.
pub fn geometry(mode: Mode, screen: Rect) -> Option<Rect> {
    let fit = |want: i32, avail: i32| want.min(avail - 2 * MARGIN).max(1);
    match mode {
        Mode::Hidden => None,
        Mode::Quick => {
            let (w, h) = (fit(QUICK_SIZE.0, screen.w), fit(QUICK_SIZE.1, screen.h - 56));
            Some(Rect { x: screen.x + screen.w - w - MARGIN, y: screen.y + (screen.h - h) / 2, w, h })
        }
        Mode::Analysis => {
            let (w, h) = (fit(ANALYSIS_SIZE.0, screen.w), fit(ANALYSIS_SIZE.1, screen.h));
            Some(Rect { x: screen.x + (screen.w - w) / 2, y: screen.y + (screen.h - h) / 2, w, h })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_HD: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };

    #[test]
    fn hotkeys_toggle_and_switch_between_panels() {
        use Command::*;
        assert_eq!(next(Mode::Hidden, ToggleQuick), Mode::Quick);
        assert_eq!(next(Mode::Quick, ToggleQuick), Mode::Hidden);
        assert_eq!(next(Mode::Quick, ToggleAnalysis), Mode::Analysis);
        assert_eq!(next(Mode::Analysis, ToggleAnalysis), Mode::Hidden);
        assert_eq!(next(Mode::Analysis, ToggleQuick), Mode::Quick);
        for m in [Mode::Hidden, Mode::Quick, Mode::Analysis] {
            assert_eq!(next(m, Escape), Mode::Hidden);
            assert_eq!(next(m, Show(Mode::Quick)), Mode::Quick);
            assert_eq!(Mode::from_index(m.index()), m);
        }
        assert_eq!(Mode::from_index(42), Mode::Hidden);
    }

    #[test]
    fn hidden_has_no_window() {
        assert_eq!(geometry(Mode::Hidden, FULL_HD), None);
    }

    #[test]
    fn quick_panel_docks_right_and_analysis_centers() {
        let q = geometry(Mode::Quick, FULL_HD).unwrap();
        assert_eq!((q.w, q.h), QUICK_SIZE);
        assert_eq!(q.x + q.w, 1920 - MARGIN);
        let a = geometry(Mode::Analysis, FULL_HD).unwrap();
        assert_eq!(a, Rect { x: 400, y: 110, w: 1120, h: 860 });
    }

    #[test]
    fn panels_shrink_to_fit_small_screens_and_respect_monitor_origin() {
        let small = Rect { x: -1366, y: 0, w: 1366, h: 768 };
        for mode in [Mode::Quick, Mode::Analysis] {
            let r = geometry(mode, small).unwrap();
            assert!(r.x >= small.x && r.y >= small.y, "{mode:?} {r:?}");
            assert!(r.x + r.w <= small.x + small.w && r.y + r.h <= small.y + small.h, "{mode:?} {r:?}");
        }
        let tiny = geometry(Mode::Analysis, Rect { x: 0, y: 0, w: 10, h: 10 }).unwrap();
        assert!(tiny.w >= 1 && tiny.h >= 1);
    }
}
