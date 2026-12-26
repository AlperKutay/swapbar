// A tray app: no console window next to it (debug builds keep one for the logs).
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod account_moves;
mod advice;
mod assets;
mod attribution;
mod budget;
mod codex;
mod codex_daemon;
mod codex_usage;
mod cswap;
mod details;
mod details_ui;
// The platform modules share one API; the Windows versions live in `win/`.
#[cfg_attr(target_os = "windows", path = "win/dialog.rs")]
mod dialog;
#[cfg_attr(target_os = "windows", path = "win/hotkey.rs")]
mod hotkey;
mod i18n;
#[cfg_attr(target_os = "windows", path = "win/notify.rs")]
mod notify;
mod onboarding;
mod pricing;
mod quota_history;
mod remote;
mod settings;
mod settings_ui;
mod setup;
#[cfg_attr(target_os = "windows", path = "win/statusbar.rs")]
mod statusbar;
#[cfg(target_os = "macos")]
mod terminal_app;
#[cfg_attr(target_os = "windows", path = "win/theme.rs")]
mod theme;
mod ui;
mod update;
mod usage;
#[cfg(target_os = "windows")]
mod win;

use gpui::{
    App, AppContext, Application, AsyncApp, Bounds, Entity, Global, Pixels, Point, WindowBounds,
    WindowHandle, WindowKind, WindowOptions, point, px, size,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use i18n::l;
use pricing::PriceBook;
pub use quota_history::Product;
use settings::{Prefs, TitleMode};
use usage::{Period, Rec, Summary};

pub const WINDOW_WIDTH: f32 = 420.0;
pub const WINDOW_HEIGHT: f32 = 780.0;
pub const APP_NAME: &str = "Swapbar";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct AppState {
    pub accounts: Option<cswap::AccountList>,
    pub accounts_error: Option<String>,
    pub accounts_loading: bool,
    pub switching: Option<u32>,
    pub records: Arc<Vec<Rec>>,
    pub prices: Arc<PriceBook>,
    pub summary_today: Option<Summary>,
    pub summary_month: Option<Summary>,
    pub api_readings: std::collections::HashMap<String, budget::Reading>,
    pub usage_scanning: bool,
    pub usage_scanned_once: bool,
    pub prefs: Prefs,
    pub cswap_config: Option<cswap::ConfigList>,
    pub config_error: Option<String>,
    pub config_busy: bool,
    /// A newer release, once an update check has found one.
    pub update: Option<update::Release>,
    pub update_checking: bool,
    /// Result of the last check the user started from Settings.
    pub update_message: Option<String>,
    /// A newer claude-swap on PyPI, once an update check has found one.
    pub cswap_update: Option<update::CswapUpdate>,
    pub cswap_upgrading: bool,
    /// Codex accounts from codex-auth, with the log scan's newer readings merged in.
    pub codex: Option<codex::AccountList>,
    pub codex_error: Option<String>,
    pub codex_loading: bool,
    /// The `account_key` being switched to (also while a busy Codex defers the switch).
    pub codex_switching: Option<String>,
    /// Bumped by every `switch_codex`; a retry loop of an older switch stops.
    pub codex_switch_gen: u64,
    /// A `codex::switch` process is running right now (not during the retry waits).
    pub codex_switch_running: bool,
    /// A refresh was asked for while one ran; run once more when it ends.
    pub codex_refresh_pending: bool,
    /// What the last Codex switch did; cleared when the popover opens.
    pub codex_notice: Option<String>,
    /// `npm install -g @loongphy/codex-auth` is running.
    pub codex_auth_installing: bool,
    /// codex-auth is installed.
    pub codex_available: bool,
    /// Codex session logs exist.
    pub codex_logs: bool,
    /// Kept apart from `records`, which stays Claude-only (budgets, attribution).
    pub codex_records: Arc<Vec<Rec>>,
    pub codex_snapshots: Arc<HashMap<String, codex_usage::RateSnapshot>>,
    /// The active Codex account key at the last successful load; None before the first.
    pub codex_active_seen: Option<Option<String>>,
    /// When the active Codex account last changed (the app's start until one is seen):
    /// log readings from before it are someone else's.
    pub codex_active_since: i64,
    pub codex_today: Option<Summary>,
    pub codex_month: Option<Summary>,
    /// When Swapbar last switched Codex accounts on its own.
    pub codex_auto_last: Option<Instant>,
    /// codex-auth refused that switch.
    pub codex_auto_failed: bool,
    /// Turns the usage limit ended that Swapbar already continued, by turn id.
    pub codex_continued: std::collections::HashSet<String>,
}

impl AppState {
    fn new() -> Self {
        Self::with_prefs(Prefs::load())
    }

    #[cfg(test)]
    fn new_for_test() -> Self {
        Self::with_prefs(Prefs::default())
    }

    fn with_prefs(prefs: Prefs) -> Self {
        AppState {
            accounts: None,
            accounts_error: None,
            accounts_loading: false,
            switching: None,
            records: Arc::new(Vec::new()),
            prices: Arc::new(PriceBook::default()),
            summary_today: None,
            summary_month: None,
            api_readings: Default::default(),
            usage_scanning: false,
            usage_scanned_once: false,
            prefs,
            cswap_config: None,
            config_error: None,
            config_busy: false,
            update: None,
            update_checking: false,
            update_message: None,
            cswap_update: None,
            cswap_upgrading: false,
            codex: None,
            codex_error: None,
            codex_loading: false,
            codex_switching: None,
            codex_switch_gen: 0,
            codex_switch_running: false,
            codex_refresh_pending: false,
            codex_notice: None,
            codex_auth_installing: false,
            codex_available: false,
            codex_logs: false,
            codex_records: Arc::new(Vec::new()),
            codex_snapshots: Arc::new(HashMap::new()),
            codex_active_seen: None,
            codex_active_since: now_secs(),
            codex_today: None,
            codex_month: None,
            codex_auto_last: None,
            codex_auto_failed: false,
            codex_continued: Default::default(),
        }
    }

    /// The Codex tab shows when codex-auth is installed or Codex has left logs.
    pub fn codex_shown(&self) -> bool {
        self.codex_available || self.codex_logs
    }

    /// A name for who a usage record belongs to, for the UI.
    pub fn owner_label(&self, o: &attribution::Owner) -> String {
        use attribution::Owner;
        match o {
            Owner::Codex(id) => self
                .codex
                .as_ref()
                .and_then(|l| l.accounts.iter().find(|a| a.account_id() == &**id))
                .map(|a| a.name().to_string())
                .unwrap_or_else(|| {
                    // codex-auth missing or the account removed: the id's end tells them apart
                    let n = id.chars().count();
                    let last4: String = id.chars().skip(n.saturating_sub(4)).collect();
                    lf!("Codex account ·{last4}", "Codex hesabı ·{last4}")
                }),
            Owner::Account(_, email) | Owner::Email(email) => email.to_string(),
            Owner::Unknown => l("unknown account", "bilinmeyen hesap").to_string(),
            Owner::Other => Owner::Other.label().to_string(),
        }
    }

    pub fn recompute_summary(&mut self) {
        self.summary_today = Some(usage::summarize(&self.records, Period::Today, &self.prices));
        self.summary_month = Some(usage::summarize(&self.records, Period::Month, &self.prices));
        self.api_readings = budget::calculate(
            &self.records,
            &self.prices,
            &self.prefs,
            chrono::Local::now(),
        );
        self.codex_today = Some(usage::summarize(
            &self.codex_records,
            Period::Today,
            &self.prices,
        ));
        self.codex_month = Some(usage::summarize(
            &self.codex_records,
            Period::Month,
            &self.prices,
        ));
    }

    pub fn active_account(&self) -> Option<&cswap::Account> {
        self.accounts.as_ref()?.accounts.iter().find(|a| a.active)
    }
}

pub struct Globals {
    pub state: Entity<AppState>,
    pub status: Rc<statusbar::StatusItem>,
    pub window: Option<WindowHandle<ui::Root>>,
    pub settings_window: Option<WindowHandle<settings_ui::SettingsRoot>>,
    pub details_window: Option<WindowHandle<details_ui::DetailsRoot>>,
    pub setup_window: Option<WindowHandle<onboarding::SetupRoot>>,
    /// Whether the first account list has been checked for a missing setup.
    pub setup_checked: bool,
    /// Last time the status item toggled the popover (debounces repeated clicks).
    pub last_toggle: Option<Instant>,
    /// Last time the popover closed by itself (outside click or losing focus).
    pub last_dismiss: Option<Instant>,
    /// Quota readings from the previous poll, for notifications.
    pub watch: advice::Watch,
    pub codex_watch: advice::CodexWatch,
}

/// `SWAPBAR_DEBUG` log line prefixed with milliseconds since launch, for click/focus timing.
pub fn debug_log(msg: std::fmt::Arguments) {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    if std::env::var("SWAPBAR_DEBUG").is_ok() {
        let ms = START.get_or_init(Instant::now).elapsed().as_millis();
        eprintln!("[{ms:>7} ms] {msg}");
    }
}

/// Settings and Setup draw under a transparent title bar beside macOS's traffic lights.
/// Windows would hide its title bar, buttons and all, so it keeps the native one.
pub const TRANSPARENT_TITLEBAR: bool = cfg!(target_os = "macos");

/// Clicks on the status item can make the popover lose focus a moment before the
/// click itself is handled; within this window a toggle must not reopen it.
const TOGGLE_GRACE: Duration = Duration::from_millis(300);

impl Global for Globals {}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--scan") {
        #[cfg(target_os = "windows")]
        win::attach_console();
        let started = std::time::Instant::now();
        let prices = PriceBook::load_with_overlay();
        let recs = usage::collect_records();
        eprintln!("{} records in {:?}", recs.len(), started.elapsed());
        for p in [Period::Today, Period::Week, Period::Month, Period::Quarter] {
            let s = usage::summarize(&recs, p, &prices);
            println!(
                "{:>7}: {} | {} tokens | {} req | {} unpriced",
                p.label(),
                usage::format_usd(s.total.cost),
                usage::format_tokens(s.total.tokens()),
                s.total.requests,
                s.total.unpriced
            );
            for (o, t) in &s.by_account {
                println!(
                    "         {:<28} {:>10} {:>8} {:>6}",
                    o.label(),
                    usage::format_usd(t.cost),
                    usage::format_tokens(t.tokens()),
                    t.requests
                );
            }
            for (m, t) in &s.by_model {
                println!(
                    "         {m:<28} {:>10} {:>8} {:>6}",
                    usage::format_usd(t.cost),
                    usage::format_tokens(t.tokens()),
                    t.requests
                );
            }
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some(remote::PASS_ARG) {
        remote::run_pass(std::env::args().skip(2).collect());
        return;
    }
    #[cfg(target_os = "windows")]
    if !win::claim_single_instance() {
        return;
    }
    Application::new()
        .with_assets(assets::Assets)
        .run(|cx: &mut App| {
            #[cfg(target_os = "windows")]
            win::keep_alive(cx);
            cx.on_app_quit(|_| {
                usage::flush_cache();
                codex_usage::flush_cache();
                async {}
            })
            .detach();
            let state = cx.new(|_| AppState::new());
            theme::apply(state.read(cx).prefs.theme);
            i18n::set(state.read(cx).prefs.language);

            // AppKit calls these from inside its own event handling, sometimes while gpui
            // is mid-update. Run them on gpui's next main-thread tick instead of inline,
            // so they neither re-enter the app nor get dropped.
            let status = Rc::new(statusbar::StatusItem::new(
                " …",
                Box::new({
                    let cx = cx.to_async();
                    move || {
                        let app = cx.clone();
                        cx.foreground_executor()
                            .spawn(async move {
                                let _ = app.update(toggle_window);
                            })
                            .detach();
                    }
                }),
            ));
            statusbar::set_outside_click_handler(Box::new({
                let cx = cx.to_async();
                move || {
                    debug_log(format_args!("outside click"));
                    let app = cx.clone();
                    cx.foreground_executor()
                        .spawn(async move {
                            let _ = app.update(dismiss_window);
                        })
                        .detach();
                }
            }));
            #[cfg(target_os = "windows")]
            statusbar::set_menu_handler(Box::new({
                let cx = cx.to_async();
                move |action| {
                    let app = cx.clone();
                    cx.foreground_executor()
                        .spawn(async move {
                            let _ = app.update(|cx| match action {
                                statusbar::MenuAction::Open => open_popover(cx),
                                statusbar::MenuAction::Details => {
                                    let s = cx.global::<Globals>().state.read(cx);
                                    let product = if s.codex_shown() {
                                        s.prefs.tab
                                    } else {
                                        Product::Claude
                                    };
                                    open_details(cx, product)
                                }
                                statusbar::MenuAction::Settings => open_settings(cx),
                                statusbar::MenuAction::Quit => cx.quit(),
                            });
                        })
                        .detach();
                }
            }));

            cx.set_global(Globals {
                state: state.clone(),
                status,
                window: None,
                settings_window: None,
                details_window: None,
                setup_window: None,
                setup_checked: false,
                last_toggle: None,
                last_dismiss: None,
                watch: advice::Watch::default(),
                codex_watch: advice::CodexWatch::default(),
            });

            notify::init(Box::new({
                let cx = cx.to_async();
                move |action| {
                    let app = cx.clone();
                    cx.foreground_executor()
                        .spawn(async move {
                            let _ = app.update(|cx| match action {
                                notify::Action::Open => open_popover(cx),
                                notify::Action::Switch(n) => switch_account(cx, n),
                            });
                        })
                        .detach();
                }
            }));
            let prefs = state.read(cx).prefs.clone();
            if prefs.notify_low || prefs.notify_pace || prefs.notify_reset || prefs.notify_login {
                notify::request_authorization();
            }
            hotkey::set_handler(Box::new({
                let cx = cx.to_async();
                move |key| {
                    let app = cx.clone();
                    cx.foreground_executor()
                        .spawn(async move {
                            let _ = app.update(|cx| match key {
                                hotkey::Hotkey::Toggle => toggle_window(cx),
                                hotkey::Hotkey::SwitchBest => switch_to_best(cx),
                            });
                        })
                        .detach();
                }
            }));
            hotkey::set_enabled(prefs.hotkeys);

            reload_accounts(cx, true);
            refresh_usage(cx);

            if std::env::var("SWAPBAR_SETTINGS").is_ok() {
                open_settings(cx);
            }
            match std::env::var("SWAPBAR_DETAILS").as_deref() {
                Ok("codex") => open_details(cx, Product::Codex),
                Ok(_) => open_details(cx, Product::Claude),
                Err(_) => {}
            }
            match std::env::var("SWAPBAR_SETUP").as_deref() {
                Ok("add") => onboarding::open(cx, onboarding::Entry::AddAccount),
                Ok(n) if n.parse::<u32>().is_ok() => {
                    onboarding::open(cx, onboarding::Entry::Relogin(n.parse().unwrap()))
                }
                Ok(_) => onboarding::open(cx, onboarding::Entry::Welcome),
                Err(_) => {}
            }
            if std::env::var("SWAPBAR_OPEN").is_ok() {
                // give the status item a layout pass before measuring it
                cx.spawn(async move |cx: &mut AsyncApp| {
                    cx.background_executor()
                        .timer(Duration::from_millis(400))
                        .await;
                    let _ = cx.update(open_popover);
                })
                .detach();
            }

            // periodic refreshes (intervals re-read from prefs each tick)
            cx.spawn(async move |cx: &mut AsyncApp| {
                loop {
                    let secs = cx
                        .update(|cx| {
                            cx.global::<Globals>()
                                .state
                                .read(cx)
                                .prefs
                                .accounts_refresh_secs
                        })
                        .unwrap_or(60);
                    cx.background_executor()
                        .timer(Duration::from_secs(secs.max(15)))
                        .await;
                    let _ = cx.update(|cx| reload_accounts(cx, true));
                }
            })
            .detach();
            cx.spawn(async move |cx: &mut AsyncApp| {
                loop {
                    let secs = cx
                        .update(|cx| {
                            cx.global::<Globals>()
                                .state
                                .read(cx)
                                .prefs
                                .usage_refresh_secs
                        })
                        .unwrap_or(120);
                    cx.background_executor()
                        .timer(Duration::from_secs(secs.max(30)))
                        .await;
                    let _ = cx.update(refresh_usage);
                }
            })
            .detach();
            cx.spawn(async move |cx: &mut AsyncApp| {
                cx.background_executor()
                    .timer(Duration::from_secs(10))
                    .await;
                loop {
                    let _ = cx.update(|cx| {
                        if cx.global::<Globals>().state.read(cx).prefs.check_updates {
                            check_for_updates(cx, false);
                        }
                    });
                    cx.background_executor().timer(UPDATE_CHECK_INTERVAL).await;
                }
            })
            .detach();
        });
    // macOS never gets here; Windows returns from the message loop on quit
    #[cfg(target_os = "windows")]
    statusbar::remove();
}

/// Approve every pair of cswap's accounts in Claude Code's config, before cswap may
/// switch (see `account_moves`). A failure waits for the next refresh.
fn keep_sessions_round() {
    if let Err(e) = account_moves::ensure() {
        account_moves::note(e);
    }
}

/// The Keep sessions setting changed: approve the pairs now, or take back Swapbar's.
pub fn set_keep_sessions(cx: &mut App, on: bool) {
    update_prefs(cx, |p| p.keep_sessions = on);
    cx.background_executor()
        .spawn(async move {
            if on {
                keep_sessions_round();
            } else if let Err(e) = account_moves::withdraw() {
                account_moves::note(e);
            }
        })
        .detach();
}

pub fn refresh_accounts(cx: &mut App) {
    reload_accounts(cx, false);
}

/// Reload the account list. With `auto_switch` (the periodic refresh) and the preference
/// on, cswap first gets a round to switch away from an account near its limit; running
/// it here keeps it from contending with `cswap list` for cswap's lock.
pub fn reload_accounts(cx: &mut App, auto_switch: bool) {
    let state = cx.global::<Globals>().state.clone();
    let s = state.read(cx);
    if s.accounts_loading {
        return;
    }
    let auto_switch = auto_switch && s.prefs.auto_switch && s.switching.is_none();
    // which account cswap would pick isn't known yet, so this is taken for any of them
    let reconnect = auto_switch && s.prefs.rc_reconnect;
    let keep_sessions = s.prefs.keep_sessions;
    state.update(cx, |s, cx| {
        s.accounts_loading = true;
        cx.notify();
    });
    refresh_codex(cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let (seen, switched, result) = cx
            .background_executor()
            .spawn(async move {
                if keep_sessions {
                    keep_sessions_round();
                }
                let seen = if reconnect {
                    remote::baseline_round()
                } else {
                    Vec::new()
                };
                let switched = if auto_switch {
                    cswap::auto_tick()
                } else {
                    Ok(None)
                };
                (seen, switched, cswap::list())
            })
            .await;
        let switched = switched.unwrap_or_else(|e| {
            debug_log(format_args!("auto-switch failed: {e}"));
            None
        });
        if let Ok(list) = &result {
            let samples = claude_samples(list, now_secs());
            cx.background_executor()
                .spawn(async move { quota_history::record(&samples) })
                .detach();
        }
        let _ = state.update(cx, |s, cx| {
            s.accounts_loading = false;
            match result {
                Ok(list) => {
                    s.accounts = Some(list);
                    s.accounts_error = None;
                    s.check_budgets();
                }
                Err(e) => s.accounts_error = Some(e),
            }
            cx.notify();
        });
        let _ = cx.update(|cx| {
            update_title(cx);
            if let Some(to) = switched {
                debug_log(format_args!("auto-switched to {}", to.number));
                notify_switched(cx, to.number, true);
                let prefs = &cx.global::<Globals>().state.read(cx).prefs;
                if prefs.rc_reconnect_for(to.number) {
                    remote::watch(cx, to.number, seen);
                }
            }
            notify_quota_changes(cx);
            offer_setup_once(cx);
        });
    })
    .detach();
}

/// After the first account list: open the setup window when cswap is missing or has
/// no accounts, since the menu would have nothing to show.
fn offer_setup_once(cx: &mut App) {
    let g = cx.global_mut::<Globals>();
    if g.setup_checked {
        return;
    }
    g.setup_checked = true;
    let state = g.state.clone();
    let state = state.read(cx);
    let missing = match &state.accounts {
        Some(list) => list.accounts.is_empty(),
        None => setup::find(setup::Tool::Cswap).is_none(),
    };
    if missing && cx.global::<Globals>().setup_window.is_none() {
        onboarding::open(cx, onboarding::Entry::Welcome);
    }
}

/// Run an account command in the background, then reload the list; failures show in
/// the accounts error line.
fn account_command(cx: &mut App, f: impl FnOnce() -> Result<(), String> + Send + 'static) {
    account_command_then(cx, f, |_| {});
}

fn account_command_then(
    cx: &mut App,
    f: impl FnOnce() -> Result<(), String> + Send + 'static,
    on_success: impl FnOnce(&mut AppState) + 'static,
) {
    let state = cx.global::<Globals>().state.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = cx.background_executor().spawn(async move { f() }).await;
        let _ = state.update(cx, |s, cx| {
            if result.is_ok() {
                on_success(s);
            }
            s.accounts_error = result.err();
            cx.notify();
        });
        let _ = cx.update(refresh_accounts);
    })
    .detach();
}

/// A cancelled prompt leaves both the account list and the current login alone.
fn prompt_api_key(cx: &mut App, done: impl FnOnce(Option<Result<(), String>>, &mut App) + 'static) {
    let prompt = dialog::Alert::confirm(
        l("Add an Anthropic API key", "Anthropic API anahtarı ekle"),
        l(
            "Paste a key from Anthropic Console. cswap saves it as a separate account. API usage is billed separately.",
            "Anthropic Console anahtarını yapıştır. cswap anahtarı ayrı bir hesap olarak kaydeder. API kullanımı ayrıca ücretlendirilir.",
        ),
        l("Add", "Ekle"),
    )
    .with_secret();
    let answer = dialog::show(prompt);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = cx
            .background_executor()
            .spawn(async move {
                answer
                    .recv()
                    .ok()
                    .flatten()
                    .map(|key| cswap::add_api_key(&key))
            })
            .await;
        let _ = cx.update(|cx| {
            if matches!(result, Some(Ok(()))) {
                refresh_accounts(cx);
            }
            done(result, cx);
        });
    })
    .detach();
}

fn add_api_key(cx: &mut App) {
    prompt_api_key(cx, |result, cx| {
        if let Some(Err(message)) = result {
            let alert = dialog::Alert::confirm(
                l("API key not added", "API anahtarı eklenemedi"),
                message,
                l("Try again", "Tekrar dene"),
            );
            dialog::ask(cx, alert, |retry, cx| {
                if retry.is_some() {
                    add_api_key(cx);
                }
            });
        }
    });
}

pub fn remove_account(cx: &mut App, number: u32) {
    let Some(acc) = account(cx, number) else {
        return;
    };
    let alert = dialog::Alert::confirm(
        lf!("Remove {}?", "{} kaldırılsın mı?", acc.email),
        lf!(
            "cswap deletes the login it saved for account {number}. Claude Code itself stays signed in to whatever account it uses now. You can add the account again later.",
            "cswap, {number} numaralı hesap için sakladığı girişi siler. Claude Code şu an hangi hesaptaysa onda kalır. Hesabı daha sonra yeniden ekleyebilirsin."
        ),
        l("Remove", "Kaldır"),
    )
    .destructive();
    dialog::ask(cx, alert, move |answer, cx| {
        if answer.is_some() {
            account_command_then(
                cx,
                move || cswap::remove(number),
                move |s| {
                    if acc.is_api_key() && s.prefs.api_budgets.remove(&acc.email).is_some() {
                        s.api_readings.remove(&acc.email);
                        s.prefs.save();
                    }
                },
            );
        }
    });
}

pub fn rename_account(cx: &mut App, number: u32) {
    let Some(acc) = account(cx, number) else {
        return;
    };
    let alert = dialog::Alert::confirm(
        lf!("Name for {}", "{} için ad", acc.email),
        l(
            "A short alias shows in place of the email. cswap also accepts it in commands, e.g. `cswap switch work`. Leave empty to remove it.",
            "Kısa bir takma ad e-postanın yerine görünür. cswap komutlarda da kabul eder, örneğin `cswap switch is`. Kaldırmak için boş bırak.",
        ),
        l("Save", "Kaydet"),
    )
    .with_input(acc.alias.clone().unwrap_or_default(), l("work, personal…", "iş, kişisel…"));
    dialog::ask(cx, alert, move |answer, cx| {
        let Some(alias) = answer else { return };
        let alias = alias.trim().to_string();
        account_command(cx, move || {
            cswap::set_alias(number, (!alias.is_empty()).then_some(alias.as_str()))
        });
    });
}

/// Give an account its own auto-switch point, or with `None` return it to the global one.
/// The row shows the new value at once; the reload after the command confirms it.
pub fn set_account_threshold(cx: &mut App, number: u32, pct: Option<f64>) {
    let state = cx.global::<Globals>().state.clone();
    state.update(cx, |s, cx| {
        if let Some(acc) = s
            .accounts
            .as_mut()
            .and_then(|list| list.accounts.iter_mut().find(|a| a.number == number))
        {
            acc.threshold = pct;
        }
        cx.notify();
    });
    account_command(cx, move || cswap::set_threshold(number, pct));
}

/// Ask for an account's own auto-switch point. Empty returns it to `global`.
pub fn edit_account_threshold(cx: &mut App, number: u32, global: f64) {
    let Some(acc) = account(cx, number) else {
        return;
    };
    let (lo, hi, g) = (
        cswap::num(cswap::THRESHOLD_MIN),
        cswap::num(cswap::THRESHOLD_MAX),
        cswap::num(global),
    );
    let alert = dialog::Alert::confirm(
        lf!("Switch point for {}", "{} için geçiş eşiği", acc.name()),
        lf!(
            "Auto-switch leaves this account when its 5h/7d window reaches this much used, from {lo} to {hi}%. Leave empty to use the default ({g}%).",
            "Otomatik geçiş, 5h/7d penceresi bu kadar kullanılınca bu hesaptan ayrılır; {lo} ile {hi}% arası. Varsayılanı ({g}%) kullanmak için boş bırak."
        ),
        l("Save", "Kaydet"),
    )
    .with_input(acc.threshold.map(cswap::num).unwrap_or_default(), g);
    dialog::ask(cx, alert, move |answer, cx| {
        let Some(text) = answer else { return };
        if text.trim().is_empty() {
            return set_account_threshold(cx, number, None);
        }
        match settings_ui::parse_number(&text)
            .filter(|v| (cswap::THRESHOLD_MIN..=cswap::THRESHOLD_MAX).contains(v))
        {
            Some(v) => set_account_threshold(cx, number, Some(v)),
            None => {
                let msg = out_of_range(&text, &lo, &hi);
                let state = cx.global::<Globals>().state.clone();
                state.update(cx, |s, cx| {
                    s.accounts_error = Some(msg);
                    cx.notify();
                });
            }
        }
    });
}

/// Ask for a number setting of cswap's. A value outside `min..=max` shows in the error
/// line instead of reaching cswap.
pub fn edit_cswap_number(
    cx: &mut App,
    key: &'static str,
    title: &'static str,
    current: f64,
    min: f64,
    max: f64,
    unit: &'static str,
) {
    let (lo, hi) = (cswap::num(min), cswap::num(max));
    let alert = dialog::Alert::confirm(
        title,
        lf!("From {lo} to {hi}{unit}.", "{lo} ile {hi}{unit} arası."),
        l("Save", "Kaydet"),
    )
    .with_input(cswap::num(current), "");
    dialog::ask(cx, alert, move |answer, cx| {
        let Some(text) = answer.filter(|t| !t.trim().is_empty()) else {
            return;
        };
        match settings_ui::parse_number(&text).filter(|v| (min..=max).contains(v)) {
            Some(v) => set_cswap_config(cx, key.to_string(), Some(cswap::num(v))),
            None => {
                let msg = out_of_range(&text, &lo, &hi);
                let state = cx.global::<Globals>().state.clone();
                state.update(cx, |s, cx| {
                    s.config_error = Some(msg);
                    cx.notify();
                });
            }
        }
    });
}

fn out_of_range(text: &str, lo: &str, hi: &str) -> String {
    let text = text.trim();
    lf!(
        "“{text}” isn't a value from {lo} to {hi}.",
        "“{text}”, {lo} ile {hi} arasında bir değer değil."
    )
}

/// Swap an account with its neighbour in slot order (`up` = towards slot 1).
pub fn move_account(cx: &mut App, number: u32, up: bool) {
    let state = cx.global::<Globals>().state.read(cx);
    let Some(list) = &state.accounts else { return };
    let mut slots: Vec<u32> = list.accounts.iter().map(|a| a.number).collect();
    slots.sort_unstable();
    let Some(i) = slots.iter().position(|&n| n == number) else {
        return;
    };
    let other = if up {
        i.checked_sub(1).map(|j| slots[j])
    } else {
        slots.get(i + 1).copied()
    };
    if let Some(other) = other {
        account_command(cx, move || cswap::swap_slots(number, other));
    }
}

fn account(cx: &App, number: u32) -> Option<cswap::Account> {
    let state = cx.global::<Globals>().state.read(cx);
    state
        .accounts
        .as_ref()?
        .accounts
        .iter()
        .find(|a| a.number == number)
        .cloned()
}

/// Post notifications for quota changes since the previous poll.
fn notify_quota_changes(cx: &mut App) {
    let state = cx.global::<Globals>().state.read(cx);
    let Some(list) = state.accounts.clone() else {
        return;
    };
    let prefs = state.prefs.clone();
    let events = cx.global_mut::<Globals>().watch.update(&list, &prefs);
    for e in events {
        match e {
            advice::Event::Low {
                email,
                window,
                left,
                suggestion,
            } => {
                let title = lf!(
                    "{window} quota low: {left:.0}% left",
                    "{window} kotası azaldı: %{left:.0} kaldı"
                );
                let (body, target) = match suggestion {
                    Some(s) => (
                        lf!(
                            "{email} is running out. {} has {:.0}% left.",
                            "{email} tükenmek üzere. {} hesabında %{:.0} kaldı.",
                            s.email,
                            s.headroom
                        ),
                        Some(s.number),
                    ),
                    None => (
                        lf!("{email} is running out.", "{email} tükenmek üzere."),
                        None,
                    ),
                };
                notify::post(&format!("low-{window}"), &title, &body, target);
            }
            advice::Event::Pace {
                email,
                window,
                left,
                runs_out,
                resets,
                suggestion,
            } => {
                let at = i18n::time(&advice::local_clock(runs_out, chrono::Utc::now()));
                let title = lf!(
                    "{window} quota won't last: runs out around {at}",
                    "{window} kotası yetmeyecek: {at} civarında biter"
                );
                let mut body = match resets.as_deref().map(i18n::time) {
                    Some(r) => lf!(
                        "{email} has {left:.0}% left, but at this pace it runs out before its {r} reset.",
                        "{email} hesabında %{left:.0} kaldı, ama bu tempoyla {r} sıfırlanmasından önce biter."
                    ),
                    None => lf!(
                        "{email} has {left:.0}% left, but at this pace it runs out.",
                        "{email} hesabında %{left:.0} kaldı, ama bu tempoyla biter."
                    ),
                };
                if let Some(s) = &suggestion {
                    body.push_str(&lf!(
                        " {} has {:.0}% left.",
                        " {} hesabında %{:.0} kaldı.",
                        s.email,
                        s.headroom
                    ));
                }
                notify::post(
                    &format!("pace-{window}"),
                    &title,
                    &body,
                    suggestion.map(|s| s.number),
                );
            }
            advice::Event::Reset {
                number,
                email,
                window,
                left,
            } => {
                let active = list.active_account_number == Some(number);
                notify::post(
                    &format!("reset-{number}-{window}"),
                    l("Quota available again", "Kota yeniden kullanılabilir"),
                    &lf!(
                        "{email}: the {window} window reset, {left:.0}% left.",
                        "{email}: {window} penceresi sıfırlandı, %{left:.0} kaldı."
                    ),
                    (!active).then_some(number),
                );
            }
            advice::Event::LoginExpiring {
                number,
                email,
                left,
            } => {
                let (title, body) = if left.is_zero() {
                    (
                        lf!("{email} is signed out", "{email} oturumu kapandı"),
                        l(
                            "Its saved login has expired. Open Swapbar › Settings › Accounts and choose Sign in again.",
                            "Kayıtlı girişinin süresi doldu. Swapbar › Ayarlar › Hesaplar'da Yeniden giriş yap'ı seç.",
                        )
                        .to_string(),
                    )
                } else {
                    let when = cswap::expires_in_text(left);
                    (
                        lf!(
                            "Sign in to {email} again soon",
                            "{email} için yakında yeniden giriş gerekecek"
                        ),
                        lf!(
                            "Its saved login expires {when}. Sign in again from the popover or Settings › Accounts so it keeps working.",
                            "Kayıtlı girişi {when} sona eriyor. Hesap çalışmaya devam etsin diye popover'dan ya da Ayarlar › Hesaplar'dan yeniden giriş yap."
                        ),
                    )
                };
                notify::post(&format!("login-{number}"), &title, &body, None);
            }
        }
    }
}

/// Post notifications for the active Codex account's quota changes since the previous poll.
fn notify_codex_changes(cx: &mut App) {
    let state = cx.global::<Globals>().state.read(cx);
    let Some(list) = state.codex.clone() else {
        return;
    };
    let prefs = state.prefs.clone();
    let events = cx.global_mut::<Globals>().codex_watch.update(&list, &prefs);
    for e in events {
        match e {
            advice::CodexEvent::Low {
                name,
                window,
                left,
                most_room,
            } => {
                let title = lf!(
                    "Codex · {window} quota low: {left:.0}% left",
                    "Codex · {window} kotası azaldı: %{left:.0} kaldı"
                );
                let mut body = lf!("{name} is running out.", "{name} tükenmek üzere.");
                if let Some((other, pct)) = most_room {
                    body.push(' ');
                    body.push_str(&lf!(
                        "Most room: {other} ({pct:.0}% left).",
                        "En çok kota: {other} (%{pct:.0} kaldı)."
                    ));
                }
                notify::post(&format!("codex-low-{window}"), &title, &body, None);
            }
            advice::CodexEvent::Reset { name, window, left } => {
                notify::post(
                    &format!("codex-reset-{window}"),
                    l(
                        "Codex · Quota available again",
                        "Codex · Kota yeniden kullanılabilir",
                    ),
                    &lf!(
                        "{name}: the {window} window reset, {left:.0}% left.",
                        "{name}: {window} penceresi sıfırlandı, %{left:.0} kaldı."
                    ),
                    None,
                );
            }
        }
    }
}

/// Switch to the account with the most quota left (the global shortcut).
pub fn switch_to_best(cx: &mut App) {
    let state = cx.global::<Globals>().state.read(cx);
    let best = state
        .accounts
        .as_ref()
        .and_then(|l| advice::best_other(l, &state.prefs))
        .map(|(a, _)| a.number);
    match best {
        Some(number) => switch_account(cx, number),
        // nothing to switch to: show the accounts instead
        None => open_popover(cx),
    }
}

const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// Look for a newer release. `manual` checks report their outcome in Settings.
pub fn check_for_updates(cx: &mut App, manual: bool) {
    let state = cx.global::<Globals>().state.clone();
    if state.read(cx).update_checking {
        return;
    }
    state.update(cx, |s, cx| {
        s.update_checking = true;
        if manual {
            s.update_message = None;
        }
        cx.notify();
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let (result, cswap_result) = cx
            .background_executor()
            .spawn(async { (update::check(APP_VERSION), check_cswap()) })
            .await;
        let _ = state.update(cx, |s, cx| {
            s.update_checking = false;
            match cswap_result {
                Ok(found) => s.cswap_update = found,
                Err(e) => debug_log(format_args!("claude-swap update check failed: {e}")),
            }
            match result {
                Ok(found) => {
                    if manual {
                        s.update_message = Some(match &found {
                            Some(r) => {
                                lf!("Version {} is available.", "{} sürümü çıktı.", r.version)
                            }
                            None => lf!(
                                "{APP_NAME} {APP_VERSION} is the latest version.",
                                "{APP_NAME} {APP_VERSION} en güncel sürüm."
                            ),
                        });
                    }
                    s.update = found;
                }
                Err(e) => {
                    debug_log(format_args!("update check failed: {e}"));
                    if manual {
                        s.update_message = Some(lf!(
                            "Could not check for updates: {e}",
                            "Güncellemeler kontrol edilemedi: {e}"
                        ));
                    }
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// A newer claude-swap than the installed one. Nothing to offer without cswap.
fn check_cswap() -> Result<Option<update::CswapUpdate>, String> {
    let Some(installed) = setup::find(setup::Tool::Cswap).and_then(|p| setup::cswap_version(&p))
    else {
        return Ok(None);
    };
    update::check_cswap(&installed)
}

/// Run `cswap upgrade`, then reload the account list with the new cswap.
pub fn upgrade_cswap(cx: &mut App) {
    let state = cx.global::<Globals>().state.clone();
    if state.read(cx).cswap_upgrading {
        return;
    }
    state.update(cx, |s, cx| {
        s.cswap_upgrading = true;
        cx.notify();
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = cx
            .background_executor()
            // the upgrade worked even if PyPI can't be asked again right now
            .spawn(async { cswap::upgrade().map(|()| check_cswap().ok().flatten()) })
            .await;
        let ok = result.is_ok();
        let _ = state.update(cx, |s, cx| {
            s.cswap_upgrading = false;
            match result {
                Ok(still_newer) => s.cswap_update = still_newer,
                Err(e) => {
                    s.accounts_error = Some(lf!(
                        "Could not update claude-swap: {e}",
                        "claude-swap güncellenemedi: {e}"
                    ))
                }
            }
            cx.notify();
        });
        // a reload would clear the error before anyone read it
        if ok {
            let _ = cx.update(refresh_accounts);
        }
    })
    .detach();
}

pub fn switch_account(cx: &mut App, number: u32) {
    let state = cx.global::<Globals>().state.clone();
    if state.read(cx).switching.is_some() {
        return;
    }
    let reconnect = state.read(cx).prefs.rc_reconnect_for(number);
    let keep_sessions = state.read(cx).prefs.keep_sessions;
    state.update(cx, |s, cx| {
        s.switching = Some(number);
        cx.notify();
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let (seen, result) = cx
            .background_executor()
            .spawn(async move {
                if keep_sessions {
                    keep_sessions_round();
                }
                let seen = if reconnect {
                    remote::baseline_round()
                } else {
                    Vec::new()
                };
                (seen, cswap::switch(number))
            })
            .await;
        let ok = result.is_ok();
        let _ = state.update(cx, |s, cx| {
            s.switching = None;
            if let Err(e) = result {
                s.accounts_error = Some(e);
            }
            cx.notify();
        });
        let _ = cx.update(|cx| {
            // a switch from a shortcut or a notification has no popover to show it
            if ok && cx.global::<Globals>().window.is_none() {
                notify_switched(cx, number, false);
            }
            if ok && reconnect {
                remote::watch(cx, number, seen);
            }
            refresh_accounts(cx);
        });
    })
    .detach();
}

/// Tell which account Claude Code uses now; `auto` when cswap chose it by itself.
fn notify_switched(cx: &App, number: u32, auto: bool) {
    let target = cx
        .global::<Globals>()
        .state
        .read(cx)
        .accounts
        .as_ref()
        .and_then(|l| l.accounts.iter().find(|a| a.number == number))
        .map(|a| (a.email.clone(), advice::headroom(a)));
    let Some((email, left)) = target else {
        return;
    };
    let body = match left {
        Some(h) => lf!("{h:.0}% quota left.", "%{h:.0} kota kaldı."),
        None => l("Quota not known yet.", "Kota henüz bilinmiyor.").to_string(),
    };
    let title = if auto {
        lf!(
            "Switched automatically to {email}",
            "Otomatik olarak {email} hesabına geçildi"
        )
    } else {
        lf!("Switched to {email}", "{email} hesabına geçildi")
    };
    notify::post("switched", &title, &body, None);
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Reset times jitter between polls (Claude's ISO string, Codex's clock); the history
/// dedupes and counts a run-out once per window by reset time, so it gets the minute.
fn round_to_minute(t: i64) -> i64 {
    t.div_euclid(60) * 60
}

/// The 5h window of every Claude account (key = email) as quota-history samples.
fn claude_samples(list: &cswap::AccountList, now: i64) -> Vec<quota_history::Sample> {
    list.accounts
        .iter()
        .filter_map(|a| {
            let w = a.usage.as_ref()?.five_hour.as_ref()?;
            let reset = chrono::DateTime::parse_from_rfc3339(w.resets_at.as_deref()?).ok()?;
            Some(quota_history::Sample {
                product: Product::Claude,
                account: a.email.clone(),
                used: w.pct,
                resets_at: round_to_minute(reset.timestamp()),
                t: now,
            })
        })
        .collect()
}

/// The 5h window (`window_minutes == 300`) of every Codex account (key = `account_key`).
fn codex_samples(list: &codex::AccountList, now: i64) -> Vec<quota_history::Sample> {
    list.accounts
        .iter()
        .filter_map(|a| {
            let w = a.usage.as_ref()?.primary.as_ref()?;
            if w.window_minutes != Some(300) || w.reset_passed {
                return None;
            }
            Some(quota_history::Sample {
                product: Product::Codex,
                account: a.account_key.clone(),
                used: w.used_percent,
                resets_at: round_to_minute(w.resets_at?),
                t: now,
            })
        })
        .collect()
}

/// Reload the Codex accounts off the UI thread, merge in the log scan's readings and
/// note the 5h windows in the quota history.
pub fn refresh_codex(cx: &mut App) {
    let state = cx.global::<Globals>().state.clone();
    let s = state.read(cx);
    if s.codex_loading {
        // the running one may predate what changed (a switch): go again when it ends
        state.update(cx, |s, _| s.codex_refresh_pending = true);
        return;
    }
    let server = s.prefs.codex_server_quota;
    let snaps = s.codex_snapshots.clone();
    let seen = s.codex_active_seen.clone();
    let since = s.codex_active_since;
    let order = s.prefs.codex_order.clone();
    state.update(cx, |s, cx| {
        s.codex_loading = true;
        cx.notify();
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let (available, logs, result) = cx
            .background_executor()
            .spawn(async move {
                let available = codex::available();
                let logs = codex_usage::logs_present();
                let result = if available {
                    codex::list(server).map(|mut list| {
                        codex::sort_accounts(&mut list.accounts, &order);
                        let now = now_secs();
                        let active = list.active_account_key.clone();
                        let since =
                            codex::active_since(seen.as_ref(), active.as_deref(), since, now);
                        codex::merge_snapshots(&mut list, &snaps, now, since);
                        quota_history::record(&codex_samples(&list, now));
                        (list, active, since)
                    })
                } else {
                    Err(String::new())
                };
                (available, logs, result)
            })
            .await;
        let again = state
            .update(cx, |s, cx| {
                s.codex_loading = false;
                s.codex_available = available;
                s.codex_logs = logs;
                match result {
                    Ok((list, active, since)) => {
                        s.codex = Some(list);
                        s.codex_active_seen = Some(active);
                        s.codex_active_since = since;
                        s.codex_error = None;
                    }
                    // not installed is no error: the tab just stays away
                    Err(_) if !available => {
                        s.codex = None;
                        s.codex_error = None;
                    }
                    Err(e) => s.codex_error = Some(e),
                }
                cx.notify();
                std::mem::take(&mut s.codex_refresh_pending)
            })
            .unwrap_or(false);
        // the title may carry the current Codex account's quota
        let _ = cx.update(update_title);
        let _ = cx.update(notify_codex_changes);
        let _ = cx.update(codex_auto_switch);
        if again {
            let _ = cx.update(refresh_codex);
        }
    })
    .detach();
}

/// Seconds before a refused automatic switch is tried again, whatever the cooldown is.
const CODEX_FAILED_COOLDOWN: u64 = 300;

/// An automatic Codex switch: the names for its notification, sent once the switch
/// lands, fails or gives up.
struct CodexAuto {
    to: String,
    /// The account switched away from and its fuller window's use.
    from: Option<(String, f64)>,
}

impl CodexAuto {
    fn notify(&self, end: &CodexEnd, detail: &str) {
        let to = &self.to;
        let title = if end.switched() {
            lf!("Codex · Switched to {to}", "Codex · {to} hesabına geçildi")
        } else {
            lf!(
                "Codex · Couldn't switch to {to}",
                "Codex · {to} hesabına geçilemedi"
            )
        };
        let body = match &self.from {
            Some((name, pct)) => format!(
                "{} {detail}",
                lf!("{name} reached {pct:.0}%.", "{name} %{pct:.0} kullanıldı.")
            ),
            None => detail.to_string(),
        };
        notify::post("codex-auto-switch", &title, &body, None);
    }
}

/// With `codex_auto_switch` on, move off an active Codex account that reached its
/// threshold, to the one `codex::auto_target` picks. Not while a switch runs or retries,
/// nor within the cooldown of the last attempt, unless that one worked and the account it
/// went to is used up already. Reading quota from the local logs, not
/// before the first log scan: until then the active account can carry a reading that a
/// session on another account left (`codex::merge_snapshots`).
fn codex_auto_switch(cx: &mut App) {
    let state = cx.global::<Globals>().state.clone();
    let s = state.read(cx);
    let prefs = &s.prefs;
    if !prefs.codex_auto_switch
        || (!prefs.codex_server_quota && !s.usage_scanned_once)
        || s.codex_switching.is_some()
        || s.codex_switch_running
    {
        return;
    }
    let Some(list) = s.codex.as_ref() else {
        return;
    };
    let used_up = list
        .active()
        .and_then(codex::used_most)
        .is_some_and(|u| u >= 100.0);
    let cooldown = if s.codex_auto_failed {
        prefs.codex_auto_cooldown_secs.max(CODEX_FAILED_COOLDOWN)
    } else if used_up {
        0
    } else {
        prefs.codex_auto_cooldown_secs
    };
    if s.codex_auto_last
        .is_some_and(|t| t.elapsed() < Duration::from_secs(cooldown))
    {
        return;
    }
    let Some(target) = codex::auto_target(list, &prefs.codex_rules()) else {
        return;
    };
    let from = list
        .active()
        .and_then(|a| Some((a.name().to_string(), codex::used_most(a)?)));
    let to = list
        .accounts
        .iter()
        .find(|a| a.account_key == target)
        .map(|a| a.name().to_string())
        .unwrap_or_default();
    debug_log(format_args!("codex auto-switch to {to}"));
    state.update(cx, |s, _| s.codex_auto_last = Some(Instant::now()));
    switch_codex_with(cx, target, Some(CodexAuto { to, from }));
}

/// Keep a Codex account in automatic switching (`on`) or out of it.
pub fn set_codex_rotation(cx: &mut App, key: String, on: bool) {
    update_prefs(cx, |p| {
        p.codex_auto_off.retain(|k| *k != key);
        if !on {
            p.codex_auto_off.push(key);
        }
    });
}

/// The Codex thresholds' range, in percent used.
pub const CODEX_THRESHOLD: std::ops::RangeInclusive<f64> = 50.0..=100.0;

/// Ask for one of the Codex auto-switch numbers and hand it to `save`.
pub fn edit_codex_number(
    cx: &mut App,
    title: &str,
    current: f64,
    range: std::ops::RangeInclusive<f64>,
    unit: &'static str,
    save: fn(&mut Prefs, f64),
) {
    let (lo, hi) = (cswap::num(*range.start()), cswap::num(*range.end()));
    let alert = dialog::Alert::confirm(
        title,
        lf!("From {lo} to {hi}{unit}.", "{lo} ile {hi}{unit} arası."),
        l("Save", "Kaydet"),
    )
    .with_input(cswap::num(current), "");
    dialog::ask(cx, alert, move |answer, cx| {
        let Some(text) = answer.filter(|t| !t.trim().is_empty()) else {
            return;
        };
        match settings_ui::parse_number(&text).filter(|v| range.contains(v)) {
            Some(v) => update_prefs(cx, |p| save(p, v)),
            None => {
                let msg = out_of_range(&text, &lo, &hi);
                let state = cx.global::<Globals>().state.clone();
                state.update(cx, |s, cx| {
                    s.config_error = Some(msg);
                    cx.notify();
                });
            }
        }
    });
}

/// Give a Codex account its own switch point, or with `None` return it to the global one.
pub fn set_codex_account_threshold(cx: &mut App, key: String, pct: Option<f64>) {
    update_prefs(cx, |p| {
        match pct {
            Some(v) => p.codex_thresholds.insert(key, v),
            None => p.codex_thresholds.remove(&key),
        };
    });
}

/// Ask for a Codex account's own switch point. Empty returns it to `global`.
pub fn edit_codex_account_threshold(cx: &mut App, key: String, global: f64) {
    let Some(acc) = codex_account(cx, &key) else {
        return;
    };
    let own = cx
        .global::<Globals>()
        .state
        .read(cx)
        .prefs
        .codex_thresholds
        .get(&key)
        .copied();
    let (lo, hi, g) = (
        cswap::num(*CODEX_THRESHOLD.start()),
        cswap::num(*CODEX_THRESHOLD.end()),
        cswap::num(global),
    );
    let alert = dialog::Alert::confirm(
        lf!("Switch point for {}", "{} için geçiş eşiği", acc.name()),
        lf!(
            "Auto-switch leaves this account when its 5h or weekly window reaches this much used, from {lo} to {hi}%. Leave empty to use the default ({g}%).",
            "Otomatik geçiş, 5 saatlik ya da haftalık penceresi bu kadar kullanılınca bu hesaptan ayrılır; {lo} ile {hi}% arası. Varsayılanı ({g}%) kullanmak için boş bırak."
        ),
        l("Save", "Kaydet"),
    )
    .with_input(own.map(cswap::num).unwrap_or_default(), g);
    dialog::ask(cx, alert, move |answer, cx| {
        let Some(text) = answer else { return };
        if text.trim().is_empty() {
            return set_codex_account_threshold(cx, key, None);
        }
        match settings_ui::parse_number(&text).filter(|v| CODEX_THRESHOLD.contains(v)) {
            Some(v) => set_codex_account_threshold(cx, key, Some(v)),
            None => {
                let msg = out_of_range(&text, &lo, &hi);
                let state = cx.global::<Globals>().state.clone();
                state.update(cx, |s, cx| {
                    s.codex_error = Some(msg);
                    cx.notify();
                });
            }
        }
    });
}

/// Move a Codex account one place up or down in the lists.
pub fn move_codex_account(cx: &mut App, key: String, up: bool) {
    let state = cx.global::<Globals>().state.clone();
    let Some(list) = &state.read(cx).codex else {
        return;
    };
    let keys = list
        .accounts
        .iter()
        .map(|a| a.account_key.clone())
        .collect();
    let Some(order) = codex::moved(keys, &key, up) else {
        return;
    };
    state.update(cx, |s, _| {
        if let Some(list) = &mut s.codex {
            codex::sort_accounts(&mut list.accounts, &order);
        }
    });
    update_prefs(cx, |p| p.codex_order = order);
}

/// Sign a Codex account in again: the same sign-in as adding one, which codex-auth saves
/// over the account's old login.
pub fn relogin_codex_account(cx: &mut App, key: String) {
    let Some(acc) = codex_account(cx, &key) else {
        return;
    };
    let alert = dialog::Alert::confirm(
        lf!(
            "Sign in to {} again?",
            "{} hesabına yeniden giriş yapılsın mı?",
            acc.email
        ),
        lf!(
            "A terminal opens and runs `codex-auth login`. Pick {} in the browser; Codex then uses this account.",
            "`codex-auth login` çalıştıran bir terminal açılır. Tarayıcıda {} hesabını seç; ardından Codex bu hesabı kullanır.",
            acc.email
        ),
        l("Sign in", "Giriş yap"),
    );
    dialog::ask(cx, alert, |answer, cx| {
        if answer.is_some() {
            add_codex_account(cx);
        }
    });
}

fn codex_account(cx: &App, key: &str) -> Option<codex::Account> {
    let state = cx.global::<Globals>().state.read(cx);
    state
        .codex
        .as_ref()?
        .accounts
        .iter()
        .find(|a| a.account_key == key)
        .cloned()
}

/// Run a codex-auth command in the background. Success runs `on_success` and reloads the
/// Codex accounts; a failure shows in the Codex error line until the next reload.
fn codex_command(
    cx: &mut App,
    f: impl FnOnce() -> Result<(), String> + Send + 'static,
    on_success: impl FnOnce(&mut App) + 'static,
) {
    let state = cx.global::<Globals>().state.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = cx.background_executor().spawn(async move { f() }).await;
        let _ = cx.update(|cx| match result {
            Ok(()) => {
                on_success(cx);
                refresh_codex(cx);
            }
            Err(e) => state.update(cx, |s, cx| {
                s.codex_error = Some(e);
                cx.notify();
            }),
        });
    })
    .detach();
}

pub fn rename_codex_account(cx: &mut App, key: String) {
    let Some(acc) = codex_account(cx, &key) else {
        return;
    };
    let current = acc.alias.clone().unwrap_or_default();
    let alert = dialog::Alert::confirm(
        lf!("Name for {}", "{} için ad", acc.email),
        l(
            "A short alias shows in place of the email. Leave empty to remove it.",
            "Kısa bir takma ad e-postanın yerine görünür. Kaldırmak için boş bırak.",
        ),
        l("Save", "Kaydet"),
    )
    .with_input(current.clone(), l("work, personal…", "iş, kişisel…"));
    dialog::ask(cx, alert, move |answer, cx| {
        let Some(alias) = answer else { return };
        let alias = alias.trim().to_string();
        if alias == current {
            return;
        }
        codex_command(
            cx,
            move || codex::set_alias(&key, (!alias.is_empty()).then_some(alias.as_str())),
            |_| {},
        );
    });
}

pub fn remove_codex_account(cx: &mut App, key: String) {
    let Some(acc) = codex_account(cx, &key) else {
        return;
    };
    let alert = dialog::Alert::confirm(
        lf!("Remove {}?", "{} kaldırılsın mı?", acc.email),
        l(
            "codex-auth forgets this account and the login it saved. You can add the account again later.",
            "codex-auth bu hesabı ve kaydettiği girişi unutur. Hesabı daha sonra yeniden ekleyebilirsin.",
        ),
        l("Remove", "Kaldır"),
    )
    .destructive();
    dialog::ask(cx, alert, move |answer, cx| {
        if answer.is_none() {
            return;
        }
        let k = key.clone();
        codex_command(
            cx,
            move || codex::remove(&k),
            move |cx| update_prefs(cx, |p| p.forget_codex(&key)),
        );
    });
}

/// Sign a Codex account in with `codex-auth login` in a terminal, then reload the list
/// (on macOS at once, since Terminal can't be waited for; the periodic reload follows up).
pub fn add_codex_account(cx: &mut App) {
    codex_command(cx, codex::login_in_terminal, |_| {});
}

pub fn set_codex_hidden(cx: &mut App, key: String, hidden: bool) {
    update_prefs(cx, |p| {
        p.hidden_codex_accounts.retain(|h| *h != key);
        if hidden {
            p.hidden_codex_accounts.push(key);
        }
    });
}

/// Where Codex quota comes from; the list is read again at once.
pub fn set_codex_server_quota(on: bool, cx: &mut App) {
    update_prefs(cx, |p| p.codex_server_quota = on);
    refresh_codex(cx);
}

/// How often a switch waiting for Codex to finish its work looks again.
const CODEX_WAIT_EVERY: Duration = Duration::from_secs(5);
/// How long a switch waits for Codex to finish its work before giving up. The last few
/// percent of a weekly window can last for hours.
const CODEX_WAIT_FOR: Duration = Duration::from_secs(12 * 60 * 60);
/// How long before a switch the usage limit may have stopped a conversation for the
/// switch to continue it.
const CODEX_STOPPED_BEFORE: i64 = 15 * 60;
/// Open Codex windows get this long to reconnect before their conversations go on.
const CODEX_RECONNECT: Duration = Duration::from_secs(5);

/// How a Codex switch ended.
#[derive(Debug, Clone, PartialEq)]
enum CodexEnd {
    /// codex-auth reloaded the login in Codex's service.
    Reloaded,
    /// Swapbar restarted Codex's service onto the new login.
    Restarted,
    /// Codex's service isn't running: it reads the new login when it starts.
    NotRunning,
    /// Restarting is turned off: the service goes on with the old login.
    RestartOff,
    /// Codex stayed at work for the whole wait.
    GaveUp,
    /// codex-auth couldn't switch.
    Failed(String),
    /// The switch landed but the service didn't restart.
    RestartFailed(String),
}

impl CodexEnd {
    /// Whether codex-auth's active account is the new one.
    fn switched(&self) -> bool {
        !matches!(self, CodexEnd::Failed(_))
    }

    fn notice(&self) -> String {
        match self {
            CodexEnd::Reloaded | CodexEnd::Restarted => l(
                "Codex now uses this account.",
                "Codex artık bu hesabı kullanıyor.",
            )
            .to_string(),
            CodexEnd::NotRunning => l(
                "Codex will use this account when it starts.",
                "Codex açılınca bu hesabı kullanacak.",
            )
            .to_string(),
            CodexEnd::RestartOff => l(
                "Codex's background service still uses the previous account: run `codex app-server daemon restart`, or turn on restarting in Settings › Auto-switch.",
                "Codex'in arka plan servisi hâlâ önceki hesabı kullanıyor: `codex app-server daemon restart` çalıştır ya da Ayarlar › Otomatik geçiş'te yeniden başlatmayı aç.",
            )
            .to_string(),
            CodexEnd::GaveUp => l(
                "Codex stayed busy for 12 hours, so its service still uses the previous account; switch again later.",
                "Codex 12 saat meşgul kaldı, servisi hâlâ önceki hesabı kullanıyor; daha sonra tekrar geç.",
            )
            .to_string(),
            CodexEnd::Failed(e) => format!("{}{e}", l("Couldn't switch: ", "Geçilemedi: ")),
            CodexEnd::RestartFailed(e) => format!(
                "{}{e}",
                l(
                    "Couldn't restart Codex's service: ",
                    "Codex servisi yeniden başlatılamadı: "
                )
            ),
        }
    }
}

/// What a switch does after codex-auth switched but Codex's service kept the old login.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum WaitStep {
    /// The user switched again meanwhile: this switch no longer counts.
    Superseded,
    /// The service isn't running: nothing to restart.
    NotRunning,
    /// Codex is idle: restart the service now.
    Restart,
    /// Codex is at work: look again later.
    Wait,
    /// Codex stayed at work for the whole wait.
    GiveUp,
}

fn wait_step(
    gen_now: u64,
    gen_mine: u64,
    elapsed: Duration,
    service_running: bool,
    busy: bool,
) -> WaitStep {
    if gen_now != gen_mine {
        WaitStep::Superseded
    } else if !service_running {
        WaitStep::NotRunning
    } else if !busy {
        WaitStep::Restart
    } else if elapsed >= CODEX_WAIT_FOR {
        WaitStep::GiveUp
    } else {
        WaitStep::Wait
    }
}

/// Switch Codex to `account_key`. codex-auth switches the login at once; Codex's service
/// keeps the old one until it restarts (codex-auth's in-place reload isn't implemented by
/// Codex), so with `codex_restart_daemon` on Swapbar restarts it as soon as no Codex turn
/// is running, looking every 5 s for up to 12 hours, unless the user picks another account
/// meanwhile. A turn that keeps running spends the old account; if the usage limit ends
/// it, `continue_codex` takes it up on the new one. Refused while a switch process runs, as `switch_account` is while
/// `switching` is set.
pub fn switch_codex(cx: &mut App, account_key: String) {
    switch_codex_with(cx, account_key, None);
}

/// `switch_codex`, with a notification at the end when the switch was automatic.
fn switch_codex_with(cx: &mut App, account_key: String, auto: Option<CodexAuto>) {
    let state = cx.global::<Globals>().state.clone();
    if state.read(cx).codex_switch_running {
        return;
    }
    let restart_on = state.read(cx).prefs.codex_restart_daemon;
    let stopped_since = now_secs() - CODEX_STOPPED_BEFORE;
    let to = codex_account(cx, &account_key)
        .map(|a| a.name().to_string())
        .unwrap_or_default();
    codex_daemon::note(&format!(
        "switching to {to} ({})",
        if auto.is_some() {
            "automatic"
        } else {
            "by hand"
        }
    ));
    let gen_mine = state.update(cx, |s, cx| {
        s.codex_switch_gen += 1;
        s.codex_switch_running = true;
        s.codex_switching = Some(account_key.clone());
        s.codex_notice = None;
        cx.notify();
        s.codex_switch_gen
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let key = account_key.clone();
        let result = cx
            .background_executor()
            .spawn(async move { codex::switch(&key) })
            .await;
        let _ = state.update(cx, |s, _| s.codex_switch_running = false);
        let end = match result {
            Err(e) => Some(CodexEnd::Failed(e)),
            Ok(codex::DaemonOutcome::Reloaded) => Some(CodexEnd::Reloaded),
            Ok(_) if !restart_on => Some(CodexEnd::RestartOff),
            Ok(_) => None,
        };
        let end = match end {
            Some(end) => end,
            None => {
                let started = Instant::now();
                let mut first = true;
                loop {
                    // the service is asked at the start and before a restart, not on
                    // every look at a busy Codex
                    let (service_running, busy) = cx
                        .background_executor()
                        .spawn(async move {
                            let busy = codex_daemon::busy();
                            ((busy && !first) || codex_daemon::running(), busy)
                        })
                        .await;
                    first = false;
                    let gen_now = state.read_with(cx, |s, _| s.codex_switch_gen).unwrap_or(0);
                    match wait_step(gen_now, gen_mine, started.elapsed(), service_running, busy) {
                        WaitStep::Superseded => return,
                        WaitStep::NotRunning => break CodexEnd::NotRunning,
                        WaitStep::GiveUp => break CodexEnd::GaveUp,
                        WaitStep::Restart => {
                            let restarted = cx
                                .background_executor()
                                .spawn(async { codex_daemon::restart() })
                                .await;
                            debug_log(format_args!("codex daemon restart: {restarted:?}"));
                            break match restarted {
                                Ok(()) => CodexEnd::Restarted,
                                Err(e) => CodexEnd::RestartFailed(e),
                            };
                        }
                        WaitStep::Wait => {
                            let _ = state.update(cx, |s, cx| {
                                s.codex_notice = Some(
                                    l(
                                        "Codex is busy; switching when the work finishes…",
                                        "Codex meşgul; iş bitince geçilecek…",
                                    )
                                    .to_string(),
                                );
                                cx.notify();
                            });
                            cx.background_executor().timer(CODEX_WAIT_EVERY).await;
                        }
                    }
                }
            }
        };
        codex_daemon::note(&format!("switch to {to}: {end:?}"));
        let mut notice = end.notice();
        let current = state
            .update(cx, |s, cx| {
                let current = s.codex_switch_gen == gen_mine;
                if current {
                    s.codex_switching = None;
                    s.codex_notice = Some(notice.clone());
                    if auto.is_some() {
                        s.codex_auto_failed = !end.switched();
                    }
                    cx.notify();
                }
                current
            })
            .unwrap_or(false);
        if current
            && matches!(end, CodexEnd::Restarted | CodexEnd::Reloaded)
            && let Some(more) = continue_codex(cx, &state, &account_key, stopped_since).await
        {
            notice = format!("{notice} {more}");
            let _ = state.update(cx, |s, cx| {
                if s.codex_switch_gen == gen_mine {
                    s.codex_notice = Some(notice.clone());
                    cx.notify();
                }
            });
        }
        if current && let Some(auto) = &auto {
            auto.notify(&end, &notice);
        }
        let _ = cx.update(refresh_codex);
    })
    .detach();
}

/// Continue the conversations the usage limit stopped since `since`, now that Codex's
/// service is on `account_key`: each stopped turn once, and none when that account is
/// used up too. Returns what to add to the switch's notice.
async fn continue_codex(
    cx: &mut AsyncApp,
    state: &Entity<AppState>,
    account_key: &str,
    since: i64,
) -> Option<String> {
    let go = state
        .read_with(cx, |s, _| {
            let used_up = s
                .codex
                .as_ref()
                .and_then(|l| l.accounts.iter().find(|a| a.account_key == account_key))
                .and_then(codex::used_most)
                .is_some_and(|u| u >= 100.0);
            s.prefs.codex_continue && !used_up
        })
        .unwrap_or(false);
    if !go {
        return None;
    }
    let mut stopped = cx
        .background_executor()
        .spawn(async move { codex_daemon::stopped_since(since) })
        .await;
    let _ = state.update(cx, |s, _| {
        stopped.retain(|c| s.codex_continued.insert(c.turn.clone()))
    });
    if stopped.is_empty() {
        return None;
    }
    cx.background_executor().timer(CODEX_RECONNECT).await;
    let message = l("Continue where you left off.", "Kaldığın yerden devam et.");
    let failed = cx
        .background_executor()
        .spawn(async move {
            let mut failed = 0;
            for c in &stopped {
                let result = codex_daemon::continue_conversation(c, message);
                codex_daemon::note(&format!("continue {}: {result:?}", c.thread));
                failed += usize::from(result.is_err());
            }
            failed
        })
        .await;
    Some(if failed == 0 {
        l(
            "The work the limit stopped goes on.",
            "Limitin durdurduğu iş devam ediyor.",
        )
        .to_string()
    } else {
        l(
            "Couldn't continue the work the limit stopped: open it in Codex and tell it to go on.",
            "Limitin durdurduğu iş sürdürülemedi: Codex'te açıp devam etmesini söyle.",
        )
        .to_string()
    })
}

pub fn refresh_usage(cx: &mut App) {
    let state = cx.global::<Globals>().state.clone();
    if state.read(cx).usage_scanning {
        return;
    }
    state.update(cx, |s, cx| {
        s.usage_scanning = true;
        cx.notify();
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let (prices, recs, codex_scan) = cx
            .background_executor()
            .spawn(async {
                let prices = PriceBook::load_with_overlay();
                let recs = usage::collect_records();
                let codex_scan = codex_usage::logs_present().then(codex_usage::collect);
                (prices, recs, codex_scan)
            })
            .await;
        let _ = state.update(cx, |s, cx| {
            s.prices = Arc::new(prices);
            s.records = Arc::new(recs);
            s.codex_logs = codex_scan.is_some();
            let scan = codex_scan.unwrap_or_default();
            s.codex_records = Arc::new(scan.recs);
            s.codex_snapshots = Arc::new(scan.snapshots);
            if let Some(list) = &mut s.codex {
                codex::merge_snapshots(list, &s.codex_snapshots, now_secs(), s.codex_active_since);
            }
            s.usage_scanning = false;
            s.usage_scanned_once = true;
            s.recompute_summary();
            s.check_budgets();
            cx.notify();
        });
        let _ = cx.update(update_title);
    })
    .detach();
}

/// The current Codex account's name and its fuller window (used %), primary or
/// secondary, leaving out windows past their reset. None without an account or a window.
fn codex_tightest(list: &codex::AccountList) -> Option<(&str, f64)> {
    let acc = list
        .active()
        .or_else(|| list.accounts.iter().find(|a| a.active))?;
    let usage = acc.usage.as_ref()?;
    let used = [&usage.primary, &usage.secondary]
        .into_iter()
        .flatten()
        .filter(|w| !w.reset_passed)
        .map(|w| w.used_percent)
        .reduce(f64::max)?;
    Some((acc.name(), used))
}

/// The menu bar title with Codex's figure (`codex`, used %) after Claude's: " C 66% · X 91%".
/// An empty Claude title leaves " X 91%".
fn title_with_codex(claude: &str, codex: Option<f64>, mode: settings::PercentMode) -> String {
    let Some(used) = codex else {
        return claude.to_string();
    };
    let x = format!("X {:.0}%", mode.value(used));
    if claude.is_empty() {
        format!(" {x}")
    } else {
        format!(" C{claude} · {x}")
    }
}

pub fn update_title(cx: &mut App) {
    let g = cx.global::<Globals>();
    let state = g.state.read(cx);
    let mode = state.prefs.percent_mode;
    let codex = state
        .prefs
        .codex_in_title
        .then(|| state.codex.as_ref().and_then(codex_tightest))
        .flatten();
    let title = match (state.prefs.title_mode, state.active_account()) {
        (TitleMode::Off, _) | (_, None) => String::new(),
        (_, Some(acc)) if acc.is_api_key() => {
            let reading = state.api_reading(acc);
            if cfg!(target_os = "windows") {
                reading
                    .and_then(|r| r.used_pct())
                    .map(|v| format!(" {:.0}%", mode.value(v)))
                    .unwrap_or_default()
            } else {
                match reading {
                    Some(r) if !r.partial => match (r.credit, r.limit) {
                        (Some(credit), _) => format!(" ≈${credit:.2}"),
                        (None, Some(limit)) => format!(
                            " {} ≈${:.2}",
                            l("Budget", "Bütçe"),
                            (limit - r.spent).max(0.0)
                        ),
                        _ => format!(" API ≈${:.2} {}", r.spent, l("spent", "harcandı")),
                    },
                    _ => " API".into(),
                }
            }
        }
        (tm, Some(acc)) => {
            let u = acc.usage.as_ref();
            let h5 = u
                .and_then(|u| u.five_hour.as_ref())
                .map(|w| format!("{:.0}%", mode.value(w.pct)));
            let d7 = u
                .and_then(|u| u.seven_day.as_ref())
                .map(|w| format!("{:.0}%", mode.value(w.pct)));
            // a seat billed by usage shows its spend limit, as `cswap menubar` does
            let spend = u
                .and_then(|u| u.spend_only())
                .map(|s| format!(" $ {:.0}%", mode.value(s.pct)));
            match (tm, h5, d7) {
                (TitleMode::Both, Some(a), Some(b)) => format!(" {a}·{b}"),
                (_, Some(a), _) => format!(" {a}"),
                _ => spend.unwrap_or_default(),
            }
        }
    };
    // the tray icon fits one number, which stays Claude's; Codex goes in the tooltip
    if cfg!(target_os = "windows") {
        g.status.set_title(&title);
    } else {
        g.status
            .set_title(&title_with_codex(&title, codex.map(|(_, used)| used), mode));
    }
    // the tray icon fits one number; its tooltip has the full reading
    #[cfg(target_os = "windows")]
    {
        let mut tip = match state.active_account() {
            None => APP_NAME.to_string(),
            Some(acc) if acc.is_api_key() => {
                let mut tip = format!("{APP_NAME} · {} · API", acc.name());
                if let Some(r) = state.api_reading(acc) {
                    tip.push_str(&format!("\n{}", r.summary()));
                    if let Some(label) = r.credit_label() {
                        tip.push_str(&format!("\n{label}"));
                    }
                }
                tip
            }
            Some(acc) => {
                let u = acc.usage.as_ref();
                let spend = u.and_then(|u| u.spend.as_ref());
                let spend_window = spend.map(|s| s.window());
                let parts: Vec<String> = [
                    ("5h", u.and_then(|u| u.five_hour.as_ref())),
                    ("7d", u.and_then(|u| u.seven_day.as_ref())),
                    (spend.map_or("", |s| s.currency()), spend_window.as_ref()),
                ]
                .into_iter()
                .filter_map(|(name, w)| {
                    let v = mode.value(w?.pct);
                    Some(lf!("{name} {v:.0}%", "{name} %{v:.0}"))
                })
                .collect();
                let mut tip = format!("{APP_NAME} · {}", acc.name());
                if !parts.is_empty() {
                    tip.push_str(&format!("\n{} {}", parts.join(" · "), mode.suffix()));
                }
                if let Some(s) = spend {
                    tip.push_str(&format!("\n{}", s.amounts()));
                }
                tip
            }
        };
        if let Some((name, used)) = codex {
            let v = mode.value(used);
            tip.push_str(&lf!("\nCodex: {name} {v:.0}%", "\nCodex: {name} %{v:.0}"));
        }
        g.status.set_tooltip(&tip);
    }
}

/// Mutate prefs, persist, and refresh everything that depends on them.
pub fn update_prefs(cx: &mut App, f: impl FnOnce(&mut Prefs)) {
    let state = cx.global::<Globals>().state.clone();
    state.update(cx, |s, cx| {
        f(&mut s.prefs);
        i18n::set(s.prefs.language);
        s.prefs.save();
        cx.notify();
    });
    let prefs = state.read(cx).prefs.clone();
    theme::apply(prefs.theme);
    hotkey::set_enabled(prefs.hotkeys);
    update_title(cx);
}

pub fn refresh_config(cx: &mut App) {
    let state = cx.global::<Globals>().state.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = cx
            .background_executor()
            .spawn(async { cswap::config_list() })
            .await;
        let _ = state.update(cx, |s, cx| {
            match result {
                Ok(list) => {
                    s.cswap_config = Some(list);
                    s.config_error = None;
                }
                Err(e) => s.config_error = Some(e),
            }
            cx.notify();
        });
    })
    .detach();
}

/// `value = None` resets the key to its cswap default.
pub fn set_cswap_config(cx: &mut App, key: String, value: Option<String>) {
    let state = cx.global::<Globals>().state.clone();
    state.update(cx, |s, cx| {
        s.config_busy = true;
        cx.notify();
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = cx
            .background_executor()
            .spawn(async move {
                match value {
                    Some(v) => cswap::config_set(&key, &v),
                    None => cswap::config_unset(&key),
                }
            })
            .await;
        let _ = state.update(cx, |s, cx| {
            s.config_busy = false;
            if let Err(e) = result {
                s.config_error = Some(e);
            }
            cx.notify();
        });
        let _ = cx.update(refresh_config);
    })
    .detach();
}

pub fn set_account_enabled(cx: &mut App, number: u32, enabled: bool) {
    let state = cx.global::<Globals>().state.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = cx
            .background_executor()
            .spawn(async move { cswap::set_enabled(number, enabled) })
            .await;
        let _ = state.update(cx, |s, cx| {
            if let Err(e) = result {
                s.accounts_error = Some(e);
            }
            cx.notify();
        });
        let _ = cx.update(refresh_accounts);
    })
    .detach();
}

/// The usage details window, showing `product`; one at a time.
pub fn open_details(cx: &mut App, product: Product) {
    close_window(cx);
    if let Some(h) = cx.global::<Globals>().details_window {
        if h.update(cx, |root, window, cx| {
            root.show(product, cx);
            window.activate_window();
        })
        .is_ok()
        {
            cx.activate(true);
            return;
        }
        cx.global_mut::<Globals>().details_window = None;
    }
    let bounds = Bounds::centered(None, size(px(900.0), px(720.0)), cx);
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(l("Swapbar Usage", "Swapbar Kullanım").into()),
                appears_transparent: TRANSPARENT_TITLEBAR,
                traffic_light_position: Some(point(px(12.0), px(12.0))),
            }),
            focus: true,
            show: true,
            kind: WindowKind::Normal,
            is_movable: true,
            is_resizable: true,
            is_minimizable: true,
            window_min_size: Some(size(px(720.0), px(560.0))),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| details_ui::DetailsRoot::new(product, window, cx)),
    );
    match handle {
        Ok(h) => {
            cx.global_mut::<Globals>().details_window = Some(h);
            cx.activate(true);
        }
        Err(e) => eprintln!("kullanım penceresi açılamadı: {e}"),
    }
}

/// The Install button for codex-auth (popover, Settings): npm runs off the UI thread, the
/// notice shows progress or the error, then the Codex accounts reload.
pub fn install_codex_auth_clicked(cx: &mut App) {
    let state = cx.global::<Globals>().state.clone();
    if state.read(cx).codex_auth_installing {
        return;
    }
    state.update(cx, |s, cx| {
        s.codex_auth_installing = true;
        s.codex_notice = Some(l("Installing codex-auth…", "codex-auth kuruluyor…").to_string());
        cx.notify();
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let result = cx
            .background_executor()
            .spawn(async { setup::install_codex_auth() })
            .await;
        let _ = state.update(cx, |s, cx| {
            s.codex_auth_installing = false;
            s.codex_notice = Some(match result {
                Ok(()) => l("codex-auth installed.", "codex-auth kuruldu.").to_string(),
                Err(e) => e,
            });
            cx.notify();
        });
        let _ = cx.update(refresh_codex);
    })
    .detach();
}

pub fn open_settings(cx: &mut App) {
    if let Some(h) = cx.global::<Globals>().settings_window {
        if h.update(cx, |_, window, _| window.activate_window())
            .is_ok()
        {
            cx.activate(true);
            return;
        }
        cx.global_mut::<Globals>().settings_window = None;
    }
    close_window(cx);
    refresh_config(cx);
    let bounds = Bounds::centered(None, size(px(760.0), px(540.0)), cx);
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(lf!("{APP_NAME} Settings", "{APP_NAME} Ayarları").into()),
                appears_transparent: TRANSPARENT_TITLEBAR,
                traffic_light_position: Some(point(px(12.0), px(12.0))),
            }),
            focus: true,
            show: true,
            kind: WindowKind::Normal,
            is_movable: true,
            is_resizable: true,
            is_minimizable: true,
            window_min_size: Some(size(px(640.0), px(440.0))),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| settings_ui::SettingsRoot::new(window, cx)),
    );
    match handle {
        Ok(h) => {
            cx.global_mut::<Globals>().settings_window = Some(h);
            cx.activate(true);
        }
        Err(e) => eprintln!("ayarlar penceresi açılamadı: {e}"),
    }
}

pub fn close_window(cx: &mut App) {
    debug_log(format_args!("close_window"));
    statusbar::watch_outside_clicks(false);
    let handle = cx.global_mut::<Globals>().window.take();
    if let Some(handle) = handle {
        // Called from one of the popover's own handlers (Settings…), the window is mid-update
        // and gpui refuses the nested update; remove it once that update has finished,
        // otherwise it stays on screen with nothing left that can close it.
        if handle
            .update(cx, |_, window, _| window.remove_window())
            .is_err()
        {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }
    cx.global::<Globals>().status.set_highlighted(false);
}

/// Close the popover because the user clicked or switched elsewhere.
pub fn dismiss_window(cx: &mut App) {
    if cx.global::<Globals>().window.is_none() {
        return;
    }
    // Pressing our own status item can take focus from the popover before its click
    // action runs; leave the close to that action so a slow click doesn't reopen it.
    if statusbar::mouse_over_button() {
        debug_log(format_args!("dismiss skipped: mouse over status item"));
        return;
    }
    cx.global_mut::<Globals>().last_dismiss = Some(Instant::now());
    close_window(cx);
}

/// Open the popover if it isn't showing.
pub fn open_popover(cx: &mut App) {
    if cx.global::<Globals>().window.is_none() {
        toggle_window(cx);
    }
}

pub fn toggle_window(cx: &mut App) {
    let now = Instant::now();
    let g = cx.global::<Globals>();
    let recent = |t: Option<Instant>| t.is_some_and(|t| now.duration_since(t) < TOGGLE_GRACE);
    let (repeated, just_dismissed) = (recent(g.last_toggle), recent(g.last_dismiss));
    debug_log(format_args!(
        "toggle_window: open={} repeated={repeated} just_dismissed={just_dismissed}",
        g.window.is_some()
    ));
    if repeated {
        return;
    }
    cx.global_mut::<Globals>().last_toggle = Some(now);
    if cx.global::<Globals>().window.is_some() {
        close_window(cx);
        return;
    }
    // The click that hit the status item also took focus from the open popover,
    // which already closed it; this click meant "close", not "open again".
    if just_dismissed {
        return;
    }
    let status = cx.global::<Globals>().status.clone();
    let (display_id, origin, height) = popover_placement(cx, &status);

    let bounds = Bounds {
        origin,
        size: size(px(WINDOW_WIDTH), px(height)),
    };
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: None,
            focus: true,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        |window, cx| cx.new(|cx| ui::Root::new(window, cx)),
    );
    match handle {
        Ok(h) => {
            cx.global_mut::<Globals>().window = Some(h);
            #[cfg(target_os = "windows")]
            let _ = h.update(cx, |_, window, _| statusbar::raise_popover(window));
            status.set_highlighted(true);
            statusbar::watch_outside_clicks(true);
            cx.activate(true);
            cx.global::<Globals>().state.clone().update(cx, |s, cx| {
                s.codex_notice = None;
                cx.notify();
            });
            refresh_accounts(cx);
        }
        Err(e) => eprintln!("pencere açılamadı: {e}"),
    }
}

/// The popover's display, origin and height: just below the menu bar item.
#[cfg(target_os = "macos")]
fn popover_placement(
    cx: &App,
    status: &statusbar::StatusItem,
) -> (Option<gpui::DisplayId>, Point<Pixels>, f32) {
    let geo = status.geometry();
    if std::env::var("SWAPBAR_DEBUG").is_ok() {
        eprintln!(
            "geometry: {geo:?}; displays: {:?}",
            cx.displays()
                .iter()
                .map(|d| (d.id(), d.bounds()))
                .collect::<Vec<_>>()
        );
    }

    let height = geo
        .map(|g| (g.screen_height - g.bottom_y - 24.0).min(WINDOW_HEIGHT as f64) as f32)
        .unwrap_or(WINDOW_HEIGHT);
    let (display_id, origin) = match geo {
        Some(g) => {
            let display = cx
                .displays()
                .into_iter()
                .find(|d| format!("{:?}", d.id()) == format!("DisplayId({})", g.screen_display_id));
            let x = (g.x + g.width / 2.0 - WINDOW_WIDTH as f64 / 2.0)
                .clamp(8.0, (g.screen_width - WINDOW_WIDTH as f64 - 8.0).max(8.0));
            (
                display.map(|d| d.id()),
                point(px(x as f32), px(g.bottom_y as f32 + 4.0)),
            )
        }
        None => (None, point(px(200.0), px(30.0))),
    };
    (display_id, origin, height)
}

/// The popover's display, origin and height: beside the tray icon, on the taskbar's side.
#[cfg(target_os = "windows")]
fn popover_placement(
    cx: &App,
    status: &statusbar::StatusItem,
) -> (Option<gpui::DisplayId>, Point<Pixels>, f32) {
    let bounds = status.popover_bounds(WINDOW_WIDTH, WINDOW_HEIGHT);
    let display = cx
        .displays()
        .into_iter()
        .find(|d| d.bounds().contains(&bounds.center()));
    debug_log(format_args!(
        "popover bounds {bounds:?} on {:?}",
        display.as_ref().map(|d| d.id())
    ));
    (
        display.map(|d| d.id()),
        bounds.origin,
        f32::from(bounds.size.height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attribution::Owner;
    use crate::codex::TEST_LIST;

    #[test]
    fn owner_label_resolves_codex_accounts() {
        let mut s = AppState::new_for_test();
        s.codex = Some(codex::parse_list(TEST_LIST).unwrap()); // alias "work" for acc-1
        assert_eq!(s.owner_label(&Owner::Codex("acc-1".into())), "work");
        let last4 = "9f3e";
        assert_eq!(
            s.owner_label(&Owner::Codex("acc-77a1-9f3e".into())),
            lf!("Codex account ·{last4}", "Codex hesabı ·{last4}")
        );
        // without codex-auth too, and with an id shorter than four
        s.codex = None;
        let last4 = "zz";
        assert_eq!(
            s.owner_label(&Owner::Codex("zz".into())),
            lf!("Codex account ·{last4}", "Codex hesabı ·{last4}")
        );
    }

    #[test]
    fn title_adds_codex_when_there_is_a_reading() {
        use settings::PercentMode;
        assert_eq!(
            title_with_codex(" 66%", Some(9.0), PercentMode::Remaining),
            " C 66% · X 91%"
        );
        assert_eq!(
            title_with_codex(" 66%", None, PercentMode::Remaining),
            " 66%"
        );
        assert_eq!(
            title_with_codex(" 34%·60%", Some(9.4), PercentMode::Used),
            " C 34%·60% · X 9%"
        );
        // no Claude title (turned off, or no current account): Codex alone
        assert_eq!(
            title_with_codex("", Some(9.0), PercentMode::Remaining),
            " X 91%"
        );
        assert_eq!(title_with_codex("", None, PercentMode::Remaining), "");
    }

    #[test]
    fn codex_tightest_is_the_fuller_window_of_the_active_account() {
        let mut list = codex::parse_list(TEST_LIST).unwrap(); // 16 % and 26 %
        assert_eq!(codex_tightest(&list), Some(("work", 26.0)));
        // a window past its reset is left out
        let u = list.accounts[0].usage.as_mut().unwrap();
        u.secondary.as_mut().unwrap().reset_passed = true;
        u.secondary.as_mut().unwrap().used_percent = 0.0;
        assert_eq!(codex_tightest(&list), Some(("work", 16.0)));
        let u = list.accounts[0].usage.as_mut().unwrap();
        u.primary.as_mut().unwrap().reset_passed = true;
        assert_eq!(codex_tightest(&list), None);
        list.accounts[0].usage = None;
        assert_eq!(codex_tightest(&list), None);
        list.active_account_key = None;
        list.accounts[0].active = false;
        assert_eq!(codex_tightest(&list), None);
    }

    #[test]
    fn wait_step_decides_each_case() {
        let s = Duration::from_secs;
        assert_eq!(wait_step(3, 2, s(0), true, false), WaitStep::Superseded);
        assert_eq!(wait_step(2, 2, s(0), false, true), WaitStep::NotRunning);
        assert_eq!(wait_step(2, 2, s(0), true, false), WaitStep::Restart);
        assert_eq!(wait_step(2, 2, s(0), true, true), WaitStep::Wait);
        assert_eq!(wait_step(2, 2, s(7200), true, true), WaitStep::Wait);
        assert_eq!(wait_step(2, 2, s(43200), true, true), WaitStep::GiveUp);
        // idle at the very end still restarts
        assert_eq!(wait_step(2, 2, s(43200), true, false), WaitStep::Restart);
    }

    #[test]
    fn codex_samples_take_the_five_hour_window_to_the_minute() {
        let mut list = codex::parse_list(TEST_LIST).unwrap();
        let w = |minutes, reset| codex::Window {
            used_percent: 40.0,
            window_minutes: Some(minutes),
            resets_at: Some(reset),
            reset_passed: false,
        };
        let usage = list.accounts[0].usage.get_or_insert_with(Default::default);
        usage.primary = Some(w(300, 1_000_000_037));
        let got = codex_samples(&list, 5);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].product, Product::Codex);
        assert_eq!(got[0].account, list.accounts[0].account_key);
        assert_eq!(got[0].resets_at, 1_000_000_020);
        // a weekly window is not the 5h window
        list.accounts[0].usage.as_mut().unwrap().primary = Some(w(10080, 1_000_000_037));
        assert!(codex_samples(&list, 5).is_empty());
    }

    #[test]
    fn claude_samples_round_jittering_reset_times() {
        let json = |reset: &str| {
            format!(
                r#"{{"number":1,"email":"a@b.c","usage":{{"fiveHour":{{"pct":12.5,"resetsAt":"{reset}"}}}}}}"#
            )
        };
        let acc = |reset: &str| -> cswap::Account { serde_json::from_str(&json(reset)).unwrap() };
        let list = |a| cswap::AccountList {
            accounts: vec![a],
            ..Default::default()
        };
        let a = claude_samples(&list(acc("2026-10-20T15:00:00.123+00:00")), 1);
        let b = claude_samples(&list(acc("2026-10-20T15:00:41.900+00:00")), 2);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].resets_at, b[0].resets_at);
        assert_eq!(a[0].account, "a@b.c");
        assert_eq!(a[0].used, 12.5);
    }
}
