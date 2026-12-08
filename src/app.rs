//! Glue between the Slint UI and the core. Everything here runs on the UI thread.
//!
//! Resource rules:
//! - Hidden: no timers, window not shown, nothing rendered.
//! - Views are recomputed only when visible; changes made while hidden mark them dirty.
//! - Images are decoded on demand and released when no longer shown.

use crate::config::{ACCENTS, Config, parse_color};
use crate::journal::{Journal, Record};
use crate::ledger::{Filter, Goal, HOUR_MS, Ledger, Period, per_hour, period_start};
use crate::mode::{self, Command, Mode};
use crate::model::{self, Direction, Draft, Operation};
use crate::shots::ShotStore;
use crate::{HistoryRow, OverlayWindow, ShotView, Theme, Ui, format, view};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

/// Everything that touches the OS, so the controller can be tested headless.
pub trait Shell {
    /// Shows the window for `mode` (placing and focusing it) or hides it for `Mode::Hidden`.
    fn apply_mode(&self, window: &OverlayWindow, mode: Mode);
    /// RGBA image from the clipboard: (width, height, bytes).
    fn clipboard_image(&self) -> Result<(u32, u32, Vec<u8>), String>;
    fn open_url(&self, url: &str);
    fn quit(&self);
    fn set_hotkeys(&self, config: &Config) -> Result<(), String>;
    fn now_ms(&self) -> i64;
    fn utc_offset_s(&self) -> i64;
}

struct State {
    ledger: Ledger,
    journal: Journal,
    shots: ShotStore,
    config: Config,
    config_path: PathBuf,
    mode: Mode,
    session_start: i64,
    draft_shots: [Option<String>; 2],
}

pub struct App {
    pub ui: OverlayWindow,
    shell: Rc<dyn Shell>,
    state: RefCell<State>,
    ticker: Timer,
    toast_timer: Timer,
    history: Rc<VecModel<HistoryRow>>,
}

pub struct Startup {
    pub app: Rc<App>,
    pub warnings: Vec<String>,
}

impl App {
    pub fn start(data_dir: &Path, shell: Rc<dyn Shell>) -> Result<Startup, String> {
        std::fs::create_dir_all(data_dir).map_err(|e| format!("Не удалось создать {}: {e}", data_dir.display()))?;
        let (mut journal, loaded) = Journal::open(data_dir.join("journal.jsonl")).map_err(|e| e.to_string())?;
        let mut warnings = Vec::new();
        if loaded.skipped > 0 {
            warnings.push(format!("Пропущено повреждённых строк журнала: {}", loaded.skipped));
        }
        let ledger = Ledger::new(loaded.entries, loaded.goal);
        if journal.needs_compaction()
            && let Err(e) = journal.compact(ledger.entries(), &ledger.goal)
        {
            warnings.push(format!("Не удалось сжать журнал: {e}"));
        }
        let shots = ShotStore::new(data_dir.join("shots"));
        let _ = shots.collect_garbage(ledger.entries().iter().flat_map(|e| e.body.shots()));
        let config_path = data_dir.join("config.json");
        let (config, config_warnings) = Config::load(&config_path);
        warnings.extend(config_warnings);

        let ui = OverlayWindow::new().map_err(|e| e.to_string())?;
        let history = Rc::new(VecModel::default());
        {
            let g = ui.global::<Ui>();
            g.set_jobs(ModelRc::new(VecModel::from(model::jobs().map(|(n, _)| SharedString::from(n)).collect::<Vec<_>>())));
            g.set_accents(ModelRc::new(VecModel::from(ACCENTS.iter().map(|a| color(a)).collect::<Vec<_>>())));
            g.set_history(ModelRc::from(history.clone()));
            g.set_hotkey_quick(config.hotkey_quick.as_str().into());
            g.set_hotkey_analysis(config.hotkey_analysis.as_str().into());
            g.set_data_hint(format!("Записи и скриншоты хранятся в {}", data_dir.display()).into());
        }
        let now = shell.now_ms();
        let app = Rc::new(App {
            ui,
            shell,
            state: RefCell::new(State {
                ledger,
                journal,
                shots,
                config,
                config_path,
                mode: Mode::Hidden,
                session_start: now,
                draft_shots: [None, None],
            }),
            ticker: Timer::default(),
            toast_timer: Timer::default(),
            history,
        });
        app.apply_theme();
        app.wire();
        app.refresh_preview();
        app.refresh_quick();
        Ok(Startup { app, warnings })
    }

    pub fn config(&self) -> Config {
        self.state.borrow().config.clone()
    }

    pub fn mode(&self) -> Mode {
        self.state.borrow().mode
    }

    pub fn ticker_running(&self) -> bool {
        self.ticker.running()
    }

    pub fn ledger_len(&self) -> usize {
        self.state.borrow().ledger.entries().len()
    }

    pub fn goal(&self) -> Goal {
        self.state.borrow().ledger.goal.clone()
    }

    fn wire(self: &Rc<Self>) {
        let g = self.ui.global::<Ui>();
        let weak = Rc::downgrade(self);
        let on = move |f: fn(&App)| {
            let weak: Weak<App> = weak.clone();
            move || {
                if let Some(app) = weak.upgrade() {
                    f(&app)
                }
            }
        };
        let with_int = |f: fn(&App, i32)| {
            let weak = Rc::downgrade(self);
            move |i: i32| {
                if let Some(app) = weak.upgrade() {
                    f(&app, i)
                }
            }
        };
        g.on_request_mode(with_int(|a, m| a.command(Command::Show(Mode::from_index(m)))));
        g.on_form_edited(on(App::refresh_preview));
        g.on_submit(on(App::submit));
        g.on_paste_shot(with_int(App::paste_shot));
        g.on_remove_shot(with_int(|a, slot| a.remove_shot(slot as usize)));
        g.on_open_job_wiki(on(App::open_job_wiki));
        g.on_view_changed(on(|a| {
            a.ui.global::<Ui>().set_confirm_delete(-1);
            a.refresh_analysis();
        }));
        g.on_delete_entry(with_int(App::delete_entry));
        g.on_show_shots(with_int(App::show_shots));
        g.on_close_shots(on(App::close_shots));
        g.on_edit_goal(on(App::edit_goal));
        g.on_save_goal(on(App::save_goal));
        g.on_appearance_changed(on(App::appearance_changed));
        g.on_edit_hotkeys(on(App::edit_hotkeys));
        g.on_save_hotkeys(on(App::save_hotkeys));
        g.on_quit(on(|a| a.shell.quit()));
    }

    /// Entry point for hotkeys and UI buttons.
    pub fn command(&self, command: Command) {
        let current = self.state.borrow().mode;
        let next = mode::next(current, command);
        if next == current {
            return;
        }
        self.state.borrow_mut().mode = next;
        let g = self.ui.global::<Ui>();
        // Drop transient UI and decoded images before the panel goes away.
        g.set_settings_open(false);
        g.set_goal_editing(false);
        g.set_confirm_delete(-1);
        self.close_shots();
        match next {
            Mode::Analysis => {
                self.refresh_analysis();
                self.start_ticker();
            }
            Mode::Quick => {
                self.ticker.stop();
                self.refresh_quick();
            }
            Mode::Hidden => self.ticker.stop(),
        }
        g.set_mode(next.index());
        self.shell.apply_mode(&self.ui, next);
    }

    /// Runs only while the analysis panel is visible: one text update per second.
    fn start_ticker(&self) {
        let ui = self.ui.as_weak();
        let session_start = self.state.borrow().session_start;
        let shell = self.shell.clone();
        let mut ticks = 0u32;
        self.ticker.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            let Some(ui) = ui.upgrade() else { return };
            let g = ui.global::<Ui>();
            g.set_session_time(format::clock(shell.now_ms() - session_start).into());
            ticks += 1;
            // Rates and the "today" boundary drift slowly: recompute once a minute.
            if ticks.is_multiple_of(60) {
                g.invoke_view_changed();
            }
        });
    }

    fn update_session_clock(&self) {
        let start = self.state.borrow().session_start;
        self.ui.global::<Ui>().set_session_time(format::clock(self.shell.now_ms() - start).into());
    }

    pub fn toast(&self, text: &str) {
        self.ui.global::<Ui>().set_toast(text.into());
        let ui = self.ui.as_weak();
        self.toast_timer.start(TimerMode::SingleShot, Duration::from_secs(3), move || {
            if let Some(ui) = ui.upgrade() {
                ui.global::<Ui>().set_toast(SharedString::new());
            }
        });
    }

    fn draft(&self) -> Draft {
        let g = self.ui.global::<Ui>();
        let shots = &self.state.borrow().draft_shots;
        if g.get_entry_type() == 1 {
            let job = model::jobs().nth(g.get_job_index().max(0) as usize).filter(|_| g.get_job_index() >= 0);
            return Draft::Work { job: job.map(|(n, _)| n.to_string()).unwrap_or_default(), level: g.get_level().into(), income: g.get_work_income().into() };
        }
        let operation = match g.get_operation() {
            1 => Operation::Exchange,
            2 => Operation::Sale,
            _ => Operation::Purchase,
        };
        Draft::Trade {
            operation,
            name: g.get_name().into(),
            received_name: g.get_received_name().into(),
            cost: g.get_cost().into(),
            income: g.get_income().into(),
            direction: match g.get_direction() {
                1 => Direction::Paid,
                2 => Direction::Received,
                _ => Direction::None,
            },
            amount: g.get_amount().into(),
            shot: shots[0].clone(),
            shot_received: if operation == Operation::Exchange { shots[1].clone() } else { None },
        }
    }

    fn refresh_preview(&self) {
        let g = self.ui.global::<Ui>();
        let (label, amount) = self.draft().preview();
        g.set_preview_label(label.into());
        g.set_preview_amount(format::signed(amount).into());
        g.set_preview_tone(if amount < 0 { view::TONE_RED } else { view::TONE_GREEN });
        let job = model::jobs().nth(g.get_job_index().max(0) as usize).filter(|_| g.get_job_index() >= 0);
        g.set_job_link(match job {
            Some((name, _)) => format!("О работе «{name}» · Wiki"),
            None => "Список работ · GTA5RP Wiki".into(),
        }
        .into());
        if g.get_operation() != 1 && g.get_shot_target() == 1 {
            g.set_shot_target(0);
        }
    }

    fn open_job_wiki(&self) {
        let i = self.ui.global::<Ui>().get_job_index();
        let path = model::jobs().nth(i.max(0) as usize).filter(|_| i >= 0).map_or("start-work/farm", |(_, p)| p);
        self.shell.open_url(&model::wiki_url(path));
    }

    fn submit(&self) {
        let draft = self.draft();
        let body = match draft.validate() {
            Ok(body) => body,
            Err(msg) => return self.toast(msg),
        };
        let is_work = body.is_work();
        let now = self.shell.now_ms();
        let saved = {
            let mut st = self.state.borrow_mut();
            let entry = st.ledger.add(body, now).clone();
            match st.journal.append(&Record::Entry(entry.clone())) {
                Ok(()) => {
                    // Screenshots now belong to the entry; the unused exchange slot is dropped.
                    let used: Vec<String> = entry.body.shots().map(str::to_owned).collect();
                    let drafts = std::mem::take(&mut st.draft_shots);
                    for name in drafts.into_iter().flatten().filter(|n| !used.contains(n)) {
                        st.shots.remove(&name);
                    }
                    true
                }
                Err(_) => {
                    st.ledger.remove(entry.id);
                    false
                }
            }
        };
        if !saved {
            return self.toast("Не удалось сохранить запись на диск. Проверь свободное место.");
        }
        self.maybe_compact();
        self.reset_form();
        self.after_data_change();
        self.toast(if is_work { "Доход от работы сохранён" } else { "Операция сохранена" });
    }

    fn reset_form(&self) {
        let g = self.ui.global::<Ui>();
        for set in [Ui::set_name, Ui::set_received_name, Ui::set_cost, Ui::set_income, Ui::set_amount, Ui::set_level, Ui::set_work_income] {
            set(&g, SharedString::new());
        }
        g.set_direction(0);
        g.set_shot_target(0);
        g.set_shot_item(Image::default());
        g.set_has_shot_item(false);
        g.set_shot_received(Image::default());
        g.set_has_shot_received(false);
        // Job and operation are kept: players usually repeat the same activity.
        self.refresh_preview();
    }

    fn paste_shot(&self, slot: i32) {
        let slot = if slot == 1 && self.ui.global::<Ui>().get_operation() == 1 { 1 } else { 0 };
        let (w, h, rgba) = match self.shell.clipboard_image() {
            Ok(img) => img,
            Err(msg) => return self.toast(&msg),
        };
        let now = self.shell.now_ms();
        let result = self.state.borrow().shots.save_rgba(w, h, rgba, now);
        match result {
            Ok((name, thumb)) => {
                let old = self.state.borrow_mut().draft_shots[slot].replace(name);
                if let Some(old) = old {
                    self.state.borrow().shots.remove(&old);
                }
                let image = to_image(&thumb);
                let g = self.ui.global::<Ui>();
                if slot == 0 {
                    g.set_shot_item(image);
                    g.set_has_shot_item(true);
                } else {
                    g.set_shot_received(image);
                    g.set_has_shot_received(true);
                }
                self.toast("Скриншот добавлен");
            }
            Err(msg) => self.toast(&msg),
        }
    }

    fn remove_shot(&self, slot: usize) {
        let Some(name) = self.state.borrow_mut().draft_shots.get_mut(slot).and_then(Option::take) else { return };
        self.state.borrow().shots.remove(&name);
        let g = self.ui.global::<Ui>();
        if slot == 0 {
            g.set_shot_item(Image::default());
            g.set_has_shot_item(false);
        } else {
            g.set_shot_received(Image::default());
            g.set_has_shot_received(false);
        }
    }

    fn delete_entry(&self, id: i32) {
        self.ui.global::<Ui>().set_confirm_delete(-1);
        let removed = {
            let mut st = self.state.borrow_mut();
            let id = id as u64;
            if st.ledger.get(id).is_none() {
                return;
            }
            if st.journal.append(&Record::Delete(id)).is_err() {
                None
            } else {
                st.ledger.remove(id)
            }
        };
        let Some(entry) = removed else {
            return self.toast("Не удалось удалить запись: ошибка записи на диск.");
        };
        for name in entry.body.shots() {
            self.state.borrow().shots.remove(name);
        }
        self.maybe_compact();
        self.after_data_change();
        self.toast("Запись удалена");
    }

    fn show_shots(&self, id: i32) {
        let st = self.state.borrow();
        let Some(entry) = st.ledger.get(id as u64) else { return };
        let captioned: Vec<(String, &str)> = match &entry.body {
            model::Body::Exchange { name, received, shot, shot_received, .. } => [
                shot.as_deref().map(|s| (format!("Отдал: {name}"), s)),
                shot_received.as_deref().map(|s| (format!("Получил: {received}"), s)),
            ]
            .into_iter()
            .flatten()
            .collect(),
            body => body.shots().map(|s| ("Скриншот операции".to_string(), s)).collect(),
        };
        let mut views = Vec::new();
        for (caption, name) in captioned {
            match st.shots.load(name) {
                Ok(img) => views.push(ShotView { caption: caption.into(), image: to_image(&img) }),
                Err(msg) => views.push(ShotView { caption: format!("{caption} — {msg}").into(), image: Image::default() }),
            }
        }
        let title = entry.body.name().to_owned();
        drop(st);
        let g = self.ui.global::<Ui>();
        g.set_shots_title(title.into());
        g.set_shots(ModelRc::new(VecModel::from(views)));
    }

    fn close_shots(&self) {
        let g = self.ui.global::<Ui>();
        if g.get_shots().row_count() > 0 {
            g.set_shots(ModelRc::default());
        }
    }

    fn edit_goal(&self) {
        let goal = self.state.borrow().ledger.goal.clone();
        let g = self.ui.global::<Ui>();
        g.set_goal_name_input(goal.name.into());
        g.set_goal_target_input(goal.target.to_string().into());
        g.set_goal_balance_input(goal.balance.to_string().into());
        g.set_goal_editing(true);
    }

    fn save_goal(&self) {
        let g = self.ui.global::<Ui>();
        let name = g.get_goal_name_input().trim().chars().take(45).collect::<String>();
        let goal = match (model::dollars(&g.get_goal_target_input(), 1), model::dollars(&g.get_goal_balance_input(), 0)) {
            (Ok(target), Ok(balance)) => Goal { name: if name.is_empty() { "Новая цель".into() } else { name }, target, balance },
            _ => return self.toast("Проверь стоимость и баланс: целые доллары, стоимость от 1."),
        };
        let ok = {
            let mut st = self.state.borrow_mut();
            let ok = st.journal.append(&Record::Goal(goal.clone())).is_ok();
            if ok {
                st.ledger.goal = goal;
            }
            ok
        };
        if !ok {
            return self.toast("Не удалось сохранить цель на диск.");
        }
        g.set_goal_editing(false);
        self.maybe_compact();
        self.after_data_change();
        self.toast("Цель сохранена");
    }

    fn edit_hotkeys(&self) {
        let config = self.config();
        let g = self.ui.global::<Ui>();
        g.set_hotkey_quick_input(config.hotkey_quick.into());
        g.set_hotkey_analysis_input(config.hotkey_analysis.into());
        g.set_hotkey_error("".into());
    }

    fn save_hotkeys(&self) {
        let g = self.ui.global::<Ui>();
        let old = self.config();
        let mut updated = old.clone();
        updated.hotkey_quick = g.get_hotkey_quick_input().trim().into();
        updated.hotkey_analysis = g.get_hotkey_analysis_input().trim().into();
        if let Err(error) = updated.validate_hotkeys().and_then(|_| self.shell.set_hotkeys(&updated)) {
            g.set_hotkey_error(error.into());
            return;
        }
        let config_path = self.state.borrow().config_path.clone();
        if updated.save(&config_path).is_err() {
            let rollback = self.shell.set_hotkeys(&old);
            if rollback.is_err() {
                // Keep dispatch aligned with the actual registrations if the OS refuses rollback.
                self.state.borrow_mut().config = updated.clone();
                g.set_hotkey_quick(updated.hotkey_quick.into());
                g.set_hotkey_analysis(updated.hotkey_analysis.into());
                g.set_hotkey_error("Не удалось сохранить файл и вернуть клавиши. Новые клавиши действуют до выхода.".into());
            } else {
                g.set_hotkey_error("Не удалось сохранить config.json. Прежние клавиши сохранены.".into());
            }
            return;
        }
        g.set_hotkey_quick(updated.hotkey_quick.as_str().into());
        g.set_hotkey_analysis(updated.hotkey_analysis.as_str().into());
        self.state.borrow_mut().config = updated;
        g.set_hotkey_error("".into());
        self.toast("Горячие клавиши сохранены и уже работают");
    }

    fn appearance_changed(&self) {
        let g = self.ui.global::<Ui>();
        {
            let mut st = self.state.borrow_mut();
            st.config.opacity = (g.get_opacity_percent() / 100.0).clamp(crate::config::MIN_OPACITY, 1.0);
            st.config.accent = ACCENTS[(g.get_accent_index().max(0) as usize).min(ACCENTS.len() - 1)].into();
            let _ = st.config.save(&st.config_path);
        }
        self.apply_theme();
    }

    fn apply_theme(&self) {
        let config = self.config();
        let t = self.ui.global::<Theme>();
        t.set_accent(color(&config.accent));
        t.set_alpha(config.opacity);
        let g = self.ui.global::<Ui>();
        g.set_opacity_percent((config.opacity * 100.0).round());
        g.set_accent_index(config.accent_index() as i32);
    }

    fn maybe_compact(&self) {
        let mut st = self.state.borrow_mut();
        if st.journal.needs_compaction() {
            let State { journal, ledger, .. } = &mut *st;
            let _ = journal.compact(ledger.entries(), &ledger.goal);
        }
    }

    /// Analysis is recomputed on show, so while hidden only the cheap quick total updates.
    fn after_data_change(&self) {
        self.refresh_quick();
        if self.state.borrow().mode == Mode::Analysis {
            self.refresh_analysis();
        }
    }

    fn refresh_quick(&self) {
        let st = self.state.borrow();
        let now = self.shell.now_ms();
        let total = st.ledger.summary(st.session_start, now + 1).total();
        self.ui.global::<Ui>().set_quick_total(format::money(total).into());
    }

    pub fn refresh_analysis(&self) {
        let g = self.ui.global::<Ui>();
        let now = self.shell.now_ms();
        let offset = self.shell.utc_offset_s();
        let period = match g.get_period() {
            0 => Period::Session,
            2 => Period::Week,
            _ => Period::Today,
        };
        let filter = match g.get_tab() {
            1 => Filter::Trade,
            2 => Filter::Work,
            _ => Filter::All,
        };
        let st = self.state.borrow();
        let since = period_start(period, now, st.session_start, offset);
        let until = now + 1;
        let ledger = &st.ledger;
        let s = ledger.summary(since, until);
        let rate = per_hour(period, &s, now, st.session_start);
        g.set_profit(format::money(s.total()).into());
        g.set_trade_profit(format::money(s.trade).into());
        g.set_work_profit(format::money(s.work).into());
        g.set_per_hour(format::money(rate).into());
        g.set_per_hour_hint(if period == Period::Session { "По времени сессии" } else { "По активному времени" }.into());
        g.set_deals_text(format!("{} {}", s.sales, format::plural(s.sales, ["закрытая сделка", "закрытые сделки", "закрытых сделок"])).into());
        g.set_work_text(format!("{} {}", s.payouts, format::plural(s.payouts, ["выплата", "выплаты", "выплат"])).into());
        let last_hour = ledger.summary(now - HOUR_MS, until).total();
        g.set_last_hour(format::signed(last_hour).into());
        g.set_last_hour_tone(if last_hour < 0 { view::TONE_RED } else { view::TONE_GREEN });

        let chart = view::chart_view(&ledger.chart(since, until, view::CHART_BUCKETS));
        g.set_chart_trade(chart.trade.into());
        g.set_chart_work(chart.work.into());
        g.set_chart_area(chart.area.into());
        g.set_y_labels(strings(chart.y_labels));
        g.set_x_labels(strings(view::x_labels(period, since, until, offset)));
        g.set_chart_title(match filter {
            Filter::Work => "Доход от работ",
            Filter::Trade => "Прибыль от перекупа",
            Filter::All => "Динамика дохода",
        }
        .into());

        let today = period_start(Period::Today, now, st.session_start, offset);
        self.history.set_vec(view::history_rows(ledger, filter, today, offset));
        g.set_history_count(ledger.count(filter) as i32);
        g.set_history_title(match filter {
            Filter::Work => "Последние выплаты",
            Filter::Trade => "Последние сделки",
            Filter::All => "Последние операции",
        }
        .into());

        let goal = &ledger.goal;
        g.set_goal_name(goal.name.as_str().into());
        g.set_goal_percent(format!("{}%", goal.percent()).into());
        g.set_goal_progress(goal.percent() as f32 / 100.0);
        g.set_goal_balance(format::money(goal.balance).into());
        g.set_goal_target(format::money(goal.target).into());
        g.set_goal_remaining(format::money(goal.remaining()).into());
        g.set_goal_eta(
            if goal.remaining() == 0 {
                "Цель достигнута!".to_string()
            } else if rate <= 0 {
                "нужны данные о доходе".to_string()
            } else {
                format::hours(goal.remaining() as f64 / rate as f64)
            }
            .into(),
        );
        drop(st);
        self.update_session_clock();
    }
}

fn strings(v: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(v.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

fn color(hex: &str) -> slint::Color {
    let [r, g, b] = parse_color(hex).unwrap_or([255, 139, 56]);
    slint::Color::from_rgb_u8(r, g, b)
}

fn to_image(img: &image::RgbaImage) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(img.as_raw(), img.width(), img.height()))
}
