//! Win32 helpers. No hooks, no injection, nothing touches the game process.

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, SetForegroundWindow};

#[derive(Clone, Copy)]
pub struct Hwnd(HWND);

pub fn foreground() -> Option<Hwnd> {
    let h = unsafe { GetForegroundWindow() };
    (!h.is_null()).then_some(Hwnd(h))
}

/// Returns keyboard focus to the game after the overlay hides.
pub fn focus(window: Hwnd) {
    unsafe {
        if IsWindow(window.0) != 0 {
            SetForegroundWindow(window.0);
        }
    }
}

/// Lets Windows page out the overlay's idle memory while the player is in the game.
pub fn trim_working_set() {
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Named mutex: a second launch exits instead of doubling memory use.
pub struct SingleInstance(HANDLE);

impl SingleInstance {
    pub fn acquire() -> Option<SingleInstance> {
        let name: Vec<u16> = "Local\\RPCapitalOverlay".encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            if handle.is_null() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return None;
            }
            Some(SingleInstance(handle))
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
