#![cfg_attr(windows, windows_subsystem = "windows")]

use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use overlay::app::{App, Shell};
use overlay::mode::{Command, Mode};
use overlay::platform;
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    let Some(_instance) = platform::SingleInstance::acquire() else { return Ok(()) };

    platform::init_backend()?;
    let shell = Rc::new(platform::NativeShell::new()?);
    let startup = App::start(&platform::data_dir(), shell.clone())?;
    let app = startup.app;

    // RegisterHotKey-based: event driven, no keyboard hooks and no polling.
    let mut warnings = startup.warnings;
    if let Err(error) = shell.set_hotkeys(&app.config()) {
        warnings.push(format!("{error} Открой настройки большой панели и измени клавиши."));
    }
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state != HotKeyState::Pressed {
            return;
        }
        let _ = slint::invoke_from_event_loop(move || APP.with(|a| {
            if let Some(app) = a.borrow().as_ref() {
                let (quick, analysis) = app.config().hotkeys();
                if event.id == quick.id() {
                    app.command(Command::ToggleQuick);
                } else if event.id == analysis.id() {
                    app.command(Command::ToggleAnalysis);
                }
            }
        }));
    }));

    APP.with(|a| *a.borrow_mut() = Some(app.clone()));
    app.command(Command::Show(Mode::Analysis));
    if !warnings.is_empty() {
        app.toast(&warnings.join("\n"));
    }
    // Keeps running while the window is hidden; only "Выйти" ends the process.
    slint::run_event_loop_until_quit()?;
    APP.with(|a| a.borrow_mut().take());
    drop(shell);
    Ok(())
}
