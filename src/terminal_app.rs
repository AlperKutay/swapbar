//! Reading and typing into Claude Code sessions in macOS's Terminal, for
//! [`crate::remote`], over AppleScript. macOS asks once whether Swapbar may control
//! Terminal. A session is known by its tab's tty.
//!
//! The scripts address a tab as `tab i of w`: a loop variable over `tabs of w` is a
//! reference, and `contents of` one gives the tab back instead of its text. Some windows
//! have no tabs to list, which is an error the `try` skips. Every script gives up after a
//! few seconds, so a permission prompt nobody answers does not hold a round for minutes.

use std::process::{Command, Stdio};

use crate::remote::Terminal;

/// Between the tty and the screen of one tab, and between tabs, in [`SCREENS`]' output.
const FIELD: char = '\u{1f}';
const RECORD: char = '\u{1e}';

/// Every tab that runs Claude Code: its tty, then what it shows. Asking a Terminal that
/// is not running would launch it.
const SCREENS: &str = r#"
if application "Terminal" is not running then return ""
set out to ""
with timeout of 8 seconds
    tell application "Terminal"
        repeat with w in windows
            try
                repeat with i from 1 to (count of tabs of w)
                    if (processes of tab i of w) contains "claude" then
                        set out to out & (tty of tab i of w) & (ASCII character 31) & (contents of tab i of w) & (ASCII character 30)
                    end if
                end repeat
            end try
        end repeat
    end tell
end timeout
return out
"#;

/// Type `item 2 of argv` and Return into the tab on tty `item 1 of argv`. `do script`
/// hands the tab's foreground program the text followed by a carriage return.
const TYPE_LINE: &str = r#"
on run argv
    if application "Terminal" is not running then return ""
    with timeout of 8 seconds
        tell application "Terminal"
            repeat with w in windows
                try
                    repeat with i from 1 to (count of tabs of w)
                        if (tty of tab i of w) is (item 1 of argv) then
                            do script (item 2 of argv) in tab i of w
                            return "ok"
                        end if
                    end repeat
                end try
            end repeat
        end tell
    end timeout
    return ""
end run
"#;

fn osascript(script: &str, args: &[&str]) -> Option<String> {
    let out = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// [`SCREENS`]' output as (tty, screen) pairs.
fn parse_screens(out: &str) -> Vec<(String, String)> {
    out.split(RECORD)
        .filter_map(|record| {
            let (tty, screen) = record.split_once(FIELD)?;
            let tty = tty.trim();
            (!tty.is_empty()).then(|| (tty.to_string(), screen.to_string()))
        })
        .collect()
}

pub struct TerminalApp;

impl Terminal for TerminalApp {
    /// `do script` types a whole line; there is no typing without Return.
    fn stepwise(&self) -> bool {
        false
    }

    fn sessions(&self) -> Vec<String> {
        self.screens().into_iter().map(|(tty, _)| tty).collect()
    }

    fn screen(&self, session: &str) -> Option<String> {
        self.screens()
            .into_iter()
            .find(|(tty, _)| tty == session)
            .map(|(_, screen)| screen)
    }

    /// One script for all of them: each call to Terminal costs a few tenths of a second.
    fn screens(&self) -> Vec<(String, String)> {
        parse_screens(&osascript(SCREENS, &[]).unwrap_or_default())
    }

    fn type_text(&self, _session: &str, _text: &str) -> bool {
        false
    }

    fn press_enter(&self, session: &str) -> bool {
        self.type_line(session, "")
    }

    fn erase(&self, _session: &str, _count: usize) -> bool {
        false
    }

    fn type_line(&self, session: &str, text: &str) -> bool {
        osascript(TYPE_LINE, &[session, text]).is_some_and(|out| out.trim() == "ok")
    }

    fn pause(&self) {
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scripts_output_splits_into_one_screen_per_tab() {
        let out = format!(
            "/dev/ttys002{FIELD}first line\nsecond line\n{RECORD}/dev/ttys003{FIELD}other\n{RECORD}\n"
        );
        assert_eq!(
            parse_screens(&out),
            [
                (
                    "/dev/ttys002".to_string(),
                    "first line\nsecond line\n".to_string()
                ),
                ("/dev/ttys003".to_string(), "other\n".to_string()),
            ]
        );
    }

    #[test]
    fn no_output_means_no_sessions() {
        assert!(parse_screens("").is_empty());
        assert!(parse_screens("\n").is_empty());
    }
}
