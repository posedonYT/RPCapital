//! Headless end-to-end tests: the real Slint UI and controller, with a fake OS shell.
//! Buttons are pressed through the accessibility tree, exactly like a user click.

use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementRoot};
use overlay::app::{App, Shell};
use overlay::mode::{Command, Mode};
use overlay::test_util::TempDir;
use overlay::{OverlayWindow, Theme, Ui};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

// 2026-11-24 12:00 UTC
const NOON: i64 = 1_795_521_600_000;

#[derive(Default)]
struct FakeShell {
    now: Cell<i64>,
    modes: RefCell<Vec<Mode>>,
    clipboard: RefCell<Option<(u32, u32, Vec<u8>)>>,
    urls: RefCell<Vec<String>>,
    quit: Cell<bool>,
    hotkey_failure: Cell<bool>,
    hotkeys: RefCell<Vec<(String, String)>>,
}

impl Shell for FakeShell {
    fn apply_mode(&self, window: &OverlayWindow, mode: Mode) {
        self.modes.borrow_mut().push(mode);
        let _ = if mode == Mode::Hidden { window.hide() } else { window.show() };
    }
    fn clipboard_image(&self) -> Result<(u32, u32, Vec<u8>), String> {
        self.clipboard.borrow().clone().ok_or_else(|| "В буфере нет картинки.".into())
    }
    fn open_url(&self, url: &str) {
        self.urls.borrow_mut().push(url.into());
    }
    fn set_hotkeys(&self, config: &overlay::config::Config) -> Result<(), String> {
        if self.hotkey_failure.get() { return Err("Клавиша занята другой программой.".into()); }
        self.hotkeys.borrow_mut().push((config.hotkey_quick.clone(), config.hotkey_analysis.clone()));
        Ok(())
    }
    fn quit(&self) {
        self.quit.set(true);
    }
    fn now_ms(&self) -> i64 {
        self.now.get()
    }
    fn utc_offset_s(&self) -> i64 {
        0
    }
}

struct Harness {
    app: Rc<App>,
    shell: Rc<FakeShell>,
    warnings: Vec<String>,
}

impl Harness {
    fn new(dir: &Path) -> Harness {
        let shell = Rc::new(FakeShell { now: Cell::new(NOON), ..FakeShell::default() });
        let startup = App::start(dir, shell.clone()).expect("app starts");
        Harness { app: startup.app, shell, warnings: startup.warnings }
    }

    fn ui(&self) -> Ui<'_> {
        self.app.ui.global::<Ui>()
    }

    /// Lets Slint instantiate `if`/`for` elements that just became visible.
    fn settle(&self) {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1));
    }

    fn button(&self, label: &str) -> ElementHandle {
        self.settle();
        self.app
            .ui
            .root_element()
            .query_descendants()
            .match_accessible_label(label)
            .match_accessible_role(AccessibleRole::Button)
            .find_first()
            .unwrap_or_else(|| panic!("no button labelled {label:?}"))
    }

    fn click(&self, label: &str) {
        self.button(label).invoke_accessible_default_action();
        self.settle();
    }

    fn has_button(&self, label: &str) -> bool {
        self.settle();
        self.app.ui.root_element().query_descendants().match_accessible_label(label).match_accessible_role(AccessibleRole::Button).find_first().is_some()
    }

    fn key(&self, key: Key) {
        let text = slint::SharedString::from(key);
        self.app.ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.app.ui.window().dispatch_event(WindowEvent::KeyReleased { text });
        self.settle();
    }

    fn toast(&self) -> String {
        self.ui().get_toast().to_string()
    }

    fn buy(&self, name: &str, cost: &str) {
        self.app.command(Command::Show(Mode::Quick));
        self.click("Перекупство");
        self.click("Покупка");
        self.ui().set_name(name.into());
        self.ui().set_cost(cost.into());
        self.click("＋ Записать покупку");
    }

    fn sell(&self, name: &str, cost: &str, income: &str) {
        self.app.command(Command::Show(Mode::Quick));
        self.click("Перекупство");
        self.click("Продажа");
        self.ui().set_name(name.into());
        self.ui().set_cost(cost.into());
        self.ui().set_income(income.into());
        self.click("＋ Записать продажу");
    }

    fn work(&self, job_index: i32, level: &str, income: &str) {
        self.app.command(Command::Show(Mode::Quick));
        self.click("Работа");
        self.ui().set_job_index(job_index);
        self.ui().set_level(level.into());
        self.ui().set_work_income(income.into());
        self.click("＋ Записать доход");
    }

    fn history_names(&self) -> Vec<String> {
        self.ui().get_history().iter().map(|r| r.name.to_string()).collect()
    }
}

fn init() {
    i_slint_backend_testing::init_no_event_loop();
}

fn shot_files(dir: &Path) -> usize {
    std::fs::read_dir(dir.join("shots")).map_or(0, |r| r.flatten().count())
}

fn plain(s: impl ToString) -> String {
    s.to_string().replace('\u{a0}', " ")
}

#[test]
fn starts_hidden_and_hotkeys_toggle_panels_and_the_ticker() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    assert_eq!(h.app.mode(), Mode::Hidden);
    assert!(!h.app.ticker_running());

    h.app.command(Command::ToggleQuick);
    assert_eq!((h.app.mode(), h.ui().get_mode()), (Mode::Quick, 1));
    assert!(!h.app.ticker_running(), "quick panel shows no clock");

    h.app.command(Command::ToggleAnalysis);
    assert_eq!(h.app.mode(), Mode::Analysis);
    assert!(h.app.ticker_running());

    h.app.command(Command::ToggleAnalysis);
    assert_eq!(h.app.mode(), Mode::Hidden);
    assert!(!h.app.ticker_running(), "nothing ticks while the player is in the game");
    assert_eq!(*h.shell.modes.borrow(), [Mode::Quick, Mode::Analysis, Mode::Hidden]);

    // Repeating the current state does not touch the window again.
    h.app.command(Command::Escape);
    assert_eq!(h.shell.modes.borrow().len(), 3);
}

#[test]
fn panel_buttons_and_escape_switch_modes() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    h.app.command(Command::Show(Mode::Analysis));
    h.click("Быстрая запись");
    assert_eq!(h.app.mode(), Mode::Quick);
    h.click("Открыть аналитику  [F6]");
    assert_eq!(h.app.mode(), Mode::Analysis);
    h.key(Key::Escape);
    assert_eq!(h.app.mode(), Mode::Hidden);
    h.app.command(Command::Show(Mode::Quick));
    h.click("Скрыть");
    assert_eq!(h.app.mode(), Mode::Hidden);
}

#[test]
fn session_clock_ticks_only_while_analysis_is_visible() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    h.app.command(Command::Show(Mode::Analysis));
    assert_eq!(h.ui().get_session_time(), "00:00:00");
    h.shell.now.set(NOON + 3_725_000);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1000));
    assert_eq!(h.ui().get_session_time(), "01:02:05");

    h.app.command(Command::Escape);
    h.shell.now.set(NOON + 7_200_000);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(5000));
    assert_eq!(h.ui().get_session_time(), "01:02:05", "hidden overlay does no work");
}

#[test]
fn purchase_is_saved_to_disk_and_survives_restart() {
    init();
    let dir = TempDir::new();
    {
        let h = Harness::new(dir.path());
        h.buy("Karin Sultan", "420 000");
        assert_eq!(h.toast(), "Операция сохранена");
        assert_eq!(h.app.ledger_len(), 1);
        assert_eq!(h.app.goal().balance, -420_000);
        assert_eq!(plain(h.ui().get_quick_total()), "$ 0", "a purchase is not a loss");
        assert_eq!(h.ui().get_name(), "", "form is cleared after saving");
        assert_eq!(h.ui().get_operation(), 0, "operation is kept for the next entry");
    }
    let h = Harness::new(dir.path());
    assert!(h.warnings.is_empty(), "{:?}", h.warnings);
    assert_eq!(h.app.ledger_len(), 1);
    assert_eq!(h.app.goal().balance, -420_000);
}

#[test]
fn invalid_input_shows_a_message_and_keeps_the_form() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    h.buy("Karin Sultan", "много");
    assert_eq!(h.toast(), "Введи корректную сумму в целых долларах.");
    assert_eq!(h.app.ledger_len(), 0);
    assert_eq!(h.ui().get_name(), "Karin Sultan");

    h.work(-1, "3", "100");
    assert_eq!(h.toast(), "Выбери работу из списка.");
    assert!(!dir.path().join("journal.jsonl").exists(), "nothing written for rejected input");
}

#[test]
fn toast_disappears_after_three_seconds() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    h.buy("X", "1");
    assert_ne!(h.toast(), "");
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(3100));
    assert_eq!(h.toast(), "");
}

#[test]
fn live_preview_follows_the_form() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    h.app.command(Command::Show(Mode::Quick));
    h.click("Продажа");
    h.ui().set_cost("400".into());
    h.ui().set_income("1000".into());
    h.ui().invoke_form_edited();
    assert_eq!((h.ui().get_preview_label().as_str(), plain(h.ui().get_preview_amount()).as_str()), ("Чистая прибыль", "+ $ 600"));
    h.click("Покупка");
    assert_eq!(plain(h.ui().get_preview_amount()), "− $ 400");
}

#[test]
fn analysis_shows_period_totals_filters_and_goal() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    h.buy("Karin Sultan", "420000");
    h.shell.now.set(NOON + 60_000);
    h.sell("Karin Sultan", "420000", "478000");
    h.shell.now.set(NOON + 120_000);
    h.work(3, "0", "18500");
    assert_eq!(plain(h.ui().get_quick_total()), "$ 76 500");

    h.app.command(Command::Show(Mode::Analysis));
    assert_eq!(plain(h.ui().get_profit()), "$ 76 500");
    assert_eq!(plain(h.ui().get_trade_profit()), "$ 58 000");
    assert_eq!(plain(h.ui().get_work_profit()), "$ 18 500");
    assert_eq!(h.ui().get_deals_text(), "1 закрытая сделка");
    assert_eq!(h.ui().get_work_text(), "1 выплата");
    assert_eq!(h.history_names(), ["Ферма", "Karin Sultan", "Karin Sultan"]);
    assert_eq!(h.ui().get_y_labels().row_count(), 5);
    assert_eq!(h.ui().get_x_labels().row_count(), 6);
    assert!(h.ui().get_chart_trade().starts_with("M0 170"));

    h.click("Работы");
    assert_eq!((h.history_names(), h.ui().get_history_count()), (vec!["Ферма".to_string()], 1));
    assert_eq!(h.ui().get_chart_title(), "Доход от работ");
    h.click("Перекуп");
    assert_eq!(h.ui().get_history_count(), 2);

    // Goal: default target 5 000 000, balance moved by cash flow (−420 000 + 478 000 + 18 500).
    assert_eq!(plain(h.ui().get_goal_balance()), "$ 76 500");
    assert_eq!(h.ui().get_goal_percent(), "1%");
    assert!(h.ui().get_goal_eta().starts_with('≈'));

    // A new day: "today" is empty, the week still counts.
    h.shell.now.set(NOON + 24 * 3_600_000);
    h.click("Сегодня");
    assert_eq!(plain(h.ui().get_profit()), "$ 0");
    h.click("Неделя");
    assert_eq!(plain(h.ui().get_profit()), "$ 76 500");
}

#[test]
fn exchange_keeps_both_screenshots_and_the_viewer_releases_them() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    *h.shell.clipboard.borrow_mut() = Some((1920, 1080, vec![200; 1920 * 1080 * 4]));
    h.app.command(Command::Show(Mode::Quick));
    h.click("Обмен");
    h.click("Что отдал");
    assert!(h.ui().get_has_shot_item());
    assert_eq!(h.ui().get_shot_item().size().width, 360, "only a thumbnail stays in memory");
    h.click("Что получил взамен");
    assert!(h.ui().get_has_shot_received());
    h.ui().set_name("Karin Sultan".into());
    h.ui().set_received_name("Obey Tailgater".into());
    h.click("Я доплатил");
    h.ui().set_amount("10000".into());
    h.click("＋ Записать обмен");
    assert_eq!(h.toast(), "Операция сохранена");
    assert_eq!(shot_files(dir.path()), 2);
    assert_eq!(h.app.goal().balance, -10_000);
    assert!(!h.ui().get_has_shot_item(), "draft previews are released after saving");

    h.app.command(Command::Show(Mode::Analysis));
    let row = h.ui().get_history().row_data(0).unwrap();
    assert_eq!((row.tag.as_str(), row.sub.as_str(), row.shots), ("Обмен", "Взамен: Obey Tailgater", true));
    h.click("Скриншоты: Karin Sultan");
    let shots: Vec<_> = h.ui().get_shots().iter().map(|s| (s.caption.to_string(), s.image.size().width)).collect();
    assert_eq!(shots, [("Отдал: Karin Sultan".to_string(), 1280), ("Получил: Obey Tailgater".to_string(), 1280)]);
    h.key(Key::Escape);
    assert_eq!(h.ui().get_shots().row_count(), 0, "Escape closes the viewer first");
    assert_eq!(h.app.mode(), Mode::Analysis);

    h.click("Скриншоты: Karin Sultan");
    h.app.command(Command::Escape);
    assert_eq!(h.ui().get_shots().row_count(), 0, "decoded images are dropped when hiding");
}

#[test]
fn abandoned_and_replaced_screenshots_do_not_leak_files() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    *h.shell.clipboard.borrow_mut() = Some((64, 64, vec![9; 64 * 64 * 4]));
    h.app.command(Command::Show(Mode::Quick));
    h.click("Обмен");
    h.click("Что отдал");
    h.click("Что отдал");
    h.click("Что получил взамен");
    assert_eq!(shot_files(dir.path()), 2, "replacing a screenshot deletes the old file");
    h.click("Удалить");
    assert_eq!(shot_files(dir.path()), 1);

    // The exchange-only slot is dropped when the operation becomes a purchase.
    h.click("Что отдал");
    h.click("Покупка");
    h.ui().set_name("Sultan".into());
    h.ui().set_cost("100".into());
    h.click("＋ Записать покупку");
    assert_eq!(shot_files(dir.path()), 1);

    // An unsaved draft screenshot is collected on the next start.
    h.click("Скриншот покупки");
    assert_eq!(shot_files(dir.path()), 2);
    drop(h);
    let _h = Harness::new(dir.path());
    assert_eq!(shot_files(dir.path()), 1);
}

#[test]
fn ctrl_v_pastes_into_the_selected_slot_and_reports_an_empty_clipboard() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    h.app.command(Command::Show(Mode::Quick));
    h.app.ui.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    h.app.ui.window().dispatch_event(WindowEvent::KeyPressed { text: "v".into() });
    h.app.ui.window().dispatch_event(WindowEvent::KeyReleased { text: "v".into() });
    h.app.ui.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
    assert_eq!(h.toast(), "В буфере нет картинки.");

    *h.shell.clipboard.borrow_mut() = Some((10, 10, vec![1; 400]));
    h.app.ui.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    h.app.ui.window().dispatch_event(WindowEvent::KeyPressed { text: "v".into() });
    assert!(h.ui().get_has_shot_item());
}

#[test]
fn deleting_requires_confirmation_and_reverts_the_balance() {
    init();
    let dir = TempDir::new();
    {
        let h = Harness::new(dir.path());
        h.buy("Sultan", "1000");
        h.work(0, "1", "500");
        h.app.command(Command::Show(Mode::Analysis));
        h.click("Удалить: Sultan");
        assert_eq!(h.app.ledger_len(), 2, "first click only asks");
        assert!(h.has_button("Удалить?"));
        h.click("Нет");
        assert_eq!(h.ui().get_confirm_delete(), -1);
        h.click("Удалить: Sultan");
        h.click("Удалить?");
        assert_eq!(h.app.ledger_len(), 1);
        assert_eq!(h.app.goal().balance, 500);
        assert_eq!(h.history_names(), ["Стройка"]);
    }
    let h = Harness::new(dir.path());
    assert_eq!((h.app.ledger_len(), h.app.goal().balance), (1, 500));
}

#[test]
fn goal_can_be_edited_validated_and_persisted() {
    init();
    let dir = TempDir::new();
    {
        let h = Harness::new(dir.path());
        h.app.command(Command::Show(Mode::Analysis));
        h.click("Изменить цель");
        assert!(h.ui().get_goal_editing());
        h.ui().set_goal_name_input("Дом в Вайнвуде".into());
        h.ui().set_goal_target_input("abc".into());
        h.click("Сохранить цель");
        assert!(h.ui().get_goal_editing(), "invalid input keeps the dialog open");
        h.ui().set_goal_target_input("10 000 000".into());
        h.ui().set_goal_balance_input("2500000".into());
        h.click("Сохранить цель");
        assert!(!h.ui().get_goal_editing());
        assert_eq!((h.ui().get_goal_name().as_str(), h.ui().get_goal_percent().as_str()), ("Дом в Вайнвуде", "25%"));
        h.work(0, "1", "100");
    }
    let h = Harness::new(dir.path());
    assert_eq!(h.app.goal().name, "Дом в Вайнвуде");
    assert_eq!(h.app.goal().balance, 2_500_100, "entries after the goal edit still count");
}

#[test]
fn appearance_settings_apply_immediately_and_persist() {
    init();
    let dir = TempDir::new();
    {
        let h = Harness::new(dir.path());
        h.app.command(Command::Show(Mode::Analysis));
        h.click("Настройки");
        assert!(h.ui().get_settings_open());
        h.click("Акцент 2");
        assert_eq!(h.app.ui.global::<Theme>().get_accent(), slint::Color::from_rgb_u8(0x4f, 0xb3, 0xff));
        h.ui().set_opacity_percent(70.0);
        h.ui().invoke_appearance_changed();
        assert!((h.app.ui.global::<Theme>().get_alpha() - 0.7).abs() < 1e-6);
        h.app.command(Command::Escape);
        assert!(!h.ui().get_settings_open(), "popovers close with the panel");
    }
    let h = Harness::new(dir.path());
    assert_eq!(h.ui().get_accent_index(), 1);
    assert_eq!(h.ui().get_opacity_percent(), 70.0);
}

#[test]
fn job_wiki_link_and_quit_go_through_the_shell() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    h.app.command(Command::Show(Mode::Quick));
    h.click("Работа");
    h.ui().set_job_index(3);
    h.ui().invoke_form_edited();
    assert_eq!(h.ui().get_job_link(), "О работе «Ферма» · Wiki");
    h.click("О работе «Ферма» · Wiki");
    assert_eq!(*h.shell.urls.borrow(), ["https://wiki.gta5rp.com/docs/start-work/farm"]);

    h.app.command(Command::Show(Mode::Analysis));
    h.click("Настройки");
    h.click("Выйти из оверлея");
    assert!(h.shell.quit.get());
}

#[test]
fn damaged_journal_and_config_produce_warnings_not_crashes() {
    init();
    let dir = TempDir::new();
    std::fs::write(dir.path().join("journal.jsonl"), "{\"e\":{\"id\":1,\"ts\":5,\"t\":\"work\",\"job\":\"Порт\",\"level\":1,\"income\":10}}\ngarbage\n").unwrap();
    std::fs::write(dir.path().join("config.json"), r#"{"hotkey_quick":"NotAKey"}"#).unwrap();
    let h = Harness::new(dir.path());
    assert_eq!(h.app.ledger_len(), 1);
    assert_eq!(h.warnings.len(), 2, "{:?}", h.warnings);
    assert_eq!(h.ui().get_hotkey_quick(), "F5");
}

#[test]
fn hotkey_settings_validate_apply_and_survive_restart() {
    init();
    let dir = TempDir::new();
    {
        let h = Harness::new(dir.path());
        h.app.command(Command::Show(Mode::Analysis));
        h.click("Настройки");
        assert_eq!(h.ui().get_hotkey_quick_input(), "F5");
        assert_eq!(h.ui().get_hotkey_analysis_input(), "F6");
        for (quick, analysis) in [("invalid", "F6"), ("F6", "F6"), ("Escape", "F6")] {
            h.ui().set_hotkey_quick_input(quick.into());
            h.ui().set_hotkey_analysis_input(analysis.into());
            h.click("Сохранить клавиши");
            assert!(!h.ui().get_hotkey_error().is_empty());
            assert_eq!(h.app.config().hotkey_quick, "F5");
            assert!(h.shell.hotkeys.borrow().is_empty());
        }
        h.ui().set_hotkey_quick_input("Ctrl+F7".into());
        h.ui().set_hotkey_analysis_input("F8".into());
        h.shell.hotkey_failure.set(true);
        h.click("Сохранить клавиши");
        assert!(h.ui().get_hotkey_error().contains("занята"));
        assert_eq!(h.app.config().hotkey_quick, "F5");
        h.shell.hotkey_failure.set(false);
        h.click("Сохранить клавиши");
        assert_eq!(h.app.config().hotkey_quick, "Ctrl+F7");
        assert_eq!(h.ui().get_hotkey_analysis(), "F8");
        assert!(h.ui().get_hotkey_error().is_empty());
        assert_eq!(h.shell.hotkeys.borrow().len(), 1);
    }
    let h = Harness::new(dir.path());
    assert_eq!(h.app.config().hotkey_quick, "Ctrl+F7");
    assert_eq!(h.app.config().hotkey_analysis, "F8");
}

#[test]
fn hotkeys_revert_if_settings_cannot_be_saved() {
    init();
    let dir = TempDir::new();
    let h = Harness::new(dir.path());
    h.app.command(Command::Show(Mode::Analysis));
    h.click("Настройки");
    std::fs::create_dir(dir.path().join("config.json")).unwrap();
    h.ui().set_hotkey_quick_input("F7".into());
    h.ui().set_hotkey_analysis_input("F8".into());
    h.click("Сохранить клавиши");
    assert!(h.ui().get_hotkey_error().contains("Не удалось сохранить"));
    assert_eq!(h.app.config().hotkey_quick, "F5");
    assert_eq!(h.ui().get_hotkey_analysis(), "F6");
    assert_eq!(*h.shell.hotkeys.borrow(), [("F7".into(), "F8".into()), ("F5".into(), "F6".into())]);
}
