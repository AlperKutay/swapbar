//! App preferences persisted at `~/.config/swapbar/settings.json`.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::i18n::{l, os};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TitleMode {
    /// Icon only
    Off,
    /// 5h remaining
    FiveHour,
    /// 5h · 7d remaining
    Both,
}

impl TitleMode {
    pub const ALL: [TitleMode; 3] = [TitleMode::Off, TitleMode::FiveHour, TitleMode::Both];
    pub fn label(self) -> &'static str {
        match self {
            // the Windows tray shows the logo or a number, both icons
            TitleMode::Off => os(l("Icon only", "Yalnızca ikon"), "Logo"),
            TitleMode::FiveHour => "5h",
            TitleMode::Both => "5h · 7d",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PercentMode {
    Remaining,
    Used,
}

impl PercentMode {
    pub const ALL: [PercentMode; 2] = [PercentMode::Remaining, PercentMode::Used];
    pub fn label(self) -> &'static str {
        match self {
            PercentMode::Remaining => l("Remaining", "Kalan"),
            PercentMode::Used => l("Used", "Kullanılan"),
        }
    }
    pub fn suffix(self) -> &'static str {
        match self {
            PercentMode::Remaining => l("left", "kaldı"),
            PercentMode::Used => l("used", "kullanıldı"),
        }
    }
    /// Value to display for a window reporting `used` percent.
    pub fn value(self, used: f64) -> f64 {
        match self {
            PercentMode::Remaining => (100.0 - used).clamp(0.0, 100.0),
            PercentMode::Used => used.clamp(0.0, 100.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    System,
    English,
    Turkish,
}

impl Language {
    pub const ALL: [Language; 3] = [Language::System, Language::English, Language::Turkish];
    pub fn label(self) -> &'static str {
        match self {
            Language::System => l("System", "Sistem"),
            // each language in its own name
            Language::English => "English",
            Language::Turkish => "Türkçe",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];
    pub fn label(self) -> &'static str {
        match self {
            Theme::System => l("System", "Sistem"),
            Theme::Light => l("Light", "Açık"),
            Theme::Dark => l("Dark", "Koyu"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub theme: Theme,
    pub language: Language,
    pub title_mode: TitleMode,
    pub percent_mode: PercentMode,
    pub show_usage: bool,
    pub show_seven_day: bool,
    pub show_model_limits: bool,
    pub show_reset_times: bool,
    /// Mark windows used faster than their pace and say when they would run out.
    pub show_pace: bool,
    /// Account slot numbers hidden from the popover (still switchable via cswap).
    pub hidden_accounts: Vec<u32>,
    /// Indexed by cswap account email, independent of aliases and slot order.
    pub api_budgets: std::collections::BTreeMap<String, crate::budget::Plan>,
    pub accounts_refresh_secs: u64,
    pub usage_refresh_secs: u64,
    pub launch_at_login: bool,
    /// Remaining percentage at which a window counts as low (notifications, switch suggestion).
    pub low_quota_pct: u32,
    pub notify_low: bool,
    /// Warn when the current account's pace runs a window out before it resets.
    pub notify_pace: bool,
    pub notify_reset: bool,
    /// Warn a few days before an account's saved login lapses.
    pub notify_login: bool,
    pub check_updates: bool,
    pub hotkeys: bool,
    /// Run a `cswap auto` round with every account refresh, switching by cswap's
    /// `autoswitch.*` settings.
    pub auto_switch: bool,
    /// After a switch, type `/remote-control` into the Claude Code sessions whose Remote
    /// Control stopped because the account changed.
    pub rc_reconnect: bool,
    /// Account slot numbers left out of that: a switch onto one of them reconnects nothing.
    pub rc_reconnect_off: Vec<u32>,
    /// Answer Claude Code's "This session belongs to another account" question ahead of
    /// time for every pair of cswap's accounts, so open sessions go on after a switch.
    pub keep_sessions: bool,
    /// The popover tab last shown.
    pub tab: crate::Product,
    /// Ask OpenAI's servers for Codex quota (`codex-auth --api`) instead of the local logs.
    pub codex_server_quota: bool,
    /// Show the active Codex account's quota in the tray title too.
    pub codex_in_title: bool,
    /// Codex `account_key`s hidden from the popover.
    pub hidden_codex_accounts: Vec<String>,
    /// Switch the Codex account when the active one reaches `codex_auto_threshold`.
    pub codex_auto_switch: bool,
    /// Percent used in the active Codex account's fuller window that triggers a switch.
    pub codex_auto_threshold: f64,
    /// After a Codex switch, restart Codex's background service once no turn is running,
    /// so it uses the new login.
    pub codex_restart_daemon: bool,
    /// Codex `account_key`s kept out of automatic switching (never picked as its target).
    pub codex_auto_off: Vec<String>,
    /// Switch points of single Codex accounts, by `account_key`, in place of
    /// `codex_auto_threshold`.
    pub codex_thresholds: std::collections::BTreeMap<String, f64>,
    /// Codex `account_key`s in the order they are listed; accounts not in it come after.
    pub codex_order: Vec<String>,
    /// How many points emptier than the active account a switch's target must be.
    pub codex_auto_hysteresis: f64,
    /// Least time between two automatic Codex switches, unless the quota is used up.
    pub codex_auto_cooldown_secs: u64,
    /// Pick the target whose weekly window resets soonest, not the emptiest one.
    pub codex_consume_first: bool,
    /// After a switch, continue the Codex conversations that the usage limit stopped.
    pub codex_continue: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            theme: Theme::System,
            language: Language::System,
            title_mode: TitleMode::FiveHour,
            percent_mode: PercentMode::Remaining,
            show_usage: true,
            show_seven_day: true,
            show_model_limits: true,
            show_reset_times: true,
            show_pace: true,
            hidden_accounts: Vec::new(),
            api_budgets: Default::default(),
            accounts_refresh_secs: 60,
            usage_refresh_secs: 120,
            launch_at_login: false,
            low_quota_pct: 15,
            notify_low: true,
            notify_pace: true,
            notify_reset: true,
            notify_login: true,
            check_updates: true,
            hotkeys: true,
            auto_switch: false,
            rc_reconnect: false,
            rc_reconnect_off: Vec::new(),
            keep_sessions: false,
            tab: crate::Product::Claude,
            codex_server_quota: false,
            codex_in_title: false,
            hidden_codex_accounts: Vec::new(),
            codex_auto_switch: false,
            codex_auto_threshold: 95.0,
            codex_restart_daemon: true,
            codex_auto_off: Vec::new(),
            codex_thresholds: Default::default(),
            codex_order: Vec::new(),
            codex_auto_hysteresis: 10.0,
            codex_auto_cooldown_secs: 300,
            codex_consume_first: false,
            codex_continue: true,
        }
    }
}

fn path() -> PathBuf {
    crate::usage::data_dir().join("settings.json")
}

impl Prefs {
    /// How the Codex auto-switch settings pick a target.
    pub fn codex_rules(&self) -> crate::codex::AutoRules<'_> {
        crate::codex::AutoRules {
            excluded: &self.codex_auto_off,
            threshold: self.codex_auto_threshold,
            own: &self.codex_thresholds,
            hysteresis: self.codex_auto_hysteresis,
            consume_first: self.codex_consume_first,
        }
    }

    /// Drop everything kept about a Codex account that was removed.
    pub fn forget_codex(&mut self, key: &str) {
        self.hidden_codex_accounts.retain(|k| k != key);
        self.codex_auto_off.retain(|k| k != key);
        self.codex_order.retain(|k| k != key);
        self.codex_thresholds.remove(key);
    }

    pub fn load() -> Prefs {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = path();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, text);
        }
    }

    pub fn is_hidden(&self, number: u32) -> bool {
        self.hidden_accounts.contains(&number)
    }

    pub fn toggle_hidden(&mut self, number: u32) {
        if let Some(i) = self.hidden_accounts.iter().position(|n| *n == number) {
            self.hidden_accounts.remove(i);
        } else {
            self.hidden_accounts.push(number);
        }
    }

    /// Whether a switch onto this account brings Remote Control back.
    pub fn rc_reconnect_for(&self, number: u32) -> bool {
        self.rc_reconnect && !self.rc_reconnect_off.contains(&number)
    }

    pub fn set_rc_reconnect_account(&mut self, number: u32, on: bool) {
        self.rc_reconnect_off.retain(|n| *n != number);
        if !on {
            self.rc_reconnect_off.push(number);
        }
    }
}

// ---- Launch at login via a LaunchAgent plist ----------------------------

#[cfg(target_os = "macos")]
const AGENT_LABEL: &str = "com.miova.swapbar";

#[cfg(target_os = "macos")]
fn agent_path() -> PathBuf {
    crate::setup::home()
        .join("Library/LaunchAgents")
        .join(format!("{AGENT_LABEL}.plist"))
}

#[cfg(target_os = "macos")]
pub fn launch_agent_installed() -> bool {
    agent_path().exists()
}

#[cfg(target_os = "macos")]
pub fn set_launch_at_login(enabled: bool) -> Result<(), String> {
    let p = agent_path();
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>{AGENT_LABEL}</string>
  <key>ProgramArguments</key><array><string>{}</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><false/>
</dict></plist>
"#,
            exe.display()
        );
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&p, plist).map_err(|e| e.to_string())?;
    } else if p.exists() {
        std::fs::remove_file(&p).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---- Launch at login via the Run key (Windows) --------------------------

#[cfg(target_os = "windows")]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Whether the Run key starts this copy of Swapbar at sign-in.
#[cfg(target_os = "windows")]
pub fn launch_agent_installed() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    windows_registry::CURRENT_USER
        .open(RUN_KEY)
        .and_then(|k| k.get_string(crate::APP_NAME))
        .is_ok_and(|v| {
            v.trim_matches('"')
                .eq_ignore_ascii_case(&exe.display().to_string())
        })
}

#[cfg(target_os = "windows")]
pub fn set_launch_at_login(enabled: bool) -> Result<(), String> {
    let key = windows_registry::CURRENT_USER
        .create(RUN_KEY)
        .map_err(|e| e.to_string())?;
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_string(crate::APP_NAME, format!("\"{}\"", exe.display()))
            .map_err(|e| e.to_string())
    } else {
        match key.remove_value(crate::APP_NAME) {
            Err(e) if e.code() != windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult() => {
                Err(e.to_string())
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_mode_values_are_clamped() {
        assert_eq!(PercentMode::Remaining.value(30.0), 70.0);
        assert_eq!(PercentMode::Remaining.value(130.0), 0.0);
        assert_eq!(PercentMode::Used.value(30.0), 30.0);
        assert_eq!(PercentMode::Used.value(-5.0), 0.0);
    }

    #[test]
    fn older_settings_files_get_defaults_for_new_keys() {
        let p: Prefs = serde_json::from_str(r#"{"theme":"Dark","hidden_accounts":[3]}"#).unwrap();
        assert_eq!(p.theme, Theme::Dark);
        assert!(p.is_hidden(3));
        assert_eq!(p.low_quota_pct, 15);
        assert!(
            p.notify_low
                && p.notify_pace
                && p.notify_login
                && p.show_pace
                && p.check_updates
                && p.hotkeys
        );
        assert_eq!(p.accounts_refresh_secs, 60);
    }

    #[test]
    fn toggle_hidden_flips_membership() {
        let mut p = Prefs::default();
        p.toggle_hidden(2);
        assert!(p.is_hidden(2));
        p.toggle_hidden(2);
        assert!(!p.is_hidden(2));
    }

    #[test]
    fn reconnect_is_off_until_turned_on() {
        assert!(!Prefs::default().rc_reconnect_for(1));
    }

    #[test]
    fn reconnect_covers_every_account_once_on() {
        let p = Prefs {
            rc_reconnect: true,
            ..Prefs::default()
        };
        assert!(p.rc_reconnect_for(1) && p.rc_reconnect_for(7));
    }

    #[test]
    fn an_account_can_be_left_out_of_reconnect_and_put_back() {
        let mut p = Prefs {
            rc_reconnect: true,
            ..Prefs::default()
        };
        p.set_rc_reconnect_account(2, false);
        assert!(!p.rc_reconnect_for(2));
        assert!(p.rc_reconnect_for(1));
        p.set_rc_reconnect_account(2, true);
        assert!(p.rc_reconnect_for(2));
    }

    #[test]
    fn leaving_an_account_out_twice_lists_it_once() {
        let mut p = Prefs::default();
        p.set_rc_reconnect_account(2, false);
        p.set_rc_reconnect_account(2, false);
        assert_eq!(p.rc_reconnect_off, vec![2]);
    }

    #[test]
    fn an_account_left_out_stays_out_while_reconnect_is_off() {
        let mut p = Prefs::default();
        p.set_rc_reconnect_account(2, false);
        p.rc_reconnect = true;
        assert!(!p.rc_reconnect_for(2));
    }
}
