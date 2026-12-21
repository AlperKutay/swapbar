//! Bringing Remote Control back after an account switch.
//!
//! Claude Code stops a session's Remote Control once it sees the signed-in account
//! change, prints a notice saying so, and `/remote-control` then starts a new one under
//! the new account. Swapbar counts the notices each Claude Code terminal shows before a
//! switch, watches for a new one afterwards, and types the command where it is safe to.
//! What it saw and did goes to `remote-control.log` in Swapbar's data folder.

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{App, AsyncApp};

/// What Swapbar types into a session.
pub const COMMAND: &str = "/remote-control";

/// Claude Code's notice when it stops Remote Control over an account change ("Remote
/// Control disconnected — signed-in claude.ai …"). Kept in two halves, so that this file
/// shown in a session is not taken for the notice.
const NOTICE: [&str; 2] = ["account or organization", "changed on this machine"];

fn notice() -> String {
    NOTICE.join(" ")
}

/// How many times the notice is on a screen. A long line wraps: Claude Code breaks it
/// between words and indents the rest, and a console read row by row breaks it wherever
/// the width runs out. So the comparison leaves all whitespace out.
pub fn notices(screen: &str) -> usize {
    let squeeze = |s: &str| s.split_whitespace().collect::<String>();
    squeeze(screen).matches(&squeeze(&notice())).count()
}

/// The input box on a Claude Code screen.
#[derive(Debug, PartialEq)]
pub enum Prompt {
    /// No input box: a dialog is open, or this is not a Claude Code screen.
    None,
    Empty,
    Text(String),
}

fn is_rule(line: &str) -> bool {
    let line = line.trim();
    line.chars().count() >= 10 && line.chars().all(|c| c == '─')
}

/// The input box is the last `❯` line with a rule right above and right below it. A
/// choice list marks its selection with the same arrow, but not between two rules.
fn input_line(lines: &[&str]) -> Option<usize> {
    (1..lines.len().saturating_sub(1))
        .rev()
        .find(|&i| lines[i].starts_with('❯') && is_rule(lines[i - 1]) && is_rule(lines[i + 1]))
}

pub fn prompt(screen: &str) -> Prompt {
    let lines: Vec<&str> = screen.lines().collect();
    let Some(i) = input_line(&lines) else {
        return Prompt::None;
    };
    // the arrow is followed by a no-break space, which `trim` takes off too
    match lines[i].trim_start_matches('❯').trim() {
        "" => Prompt::Empty,
        text => Prompt::Text(text.to_string()),
    }
}

/// The example prompt a new session shows in its empty box.
fn is_hint(text: &str) -> bool {
    text.starts_with("Try \"") && text.ends_with('"')
}

/// Whether the command may be typed now, or why not. `can_check` says the screen can be
/// read again between typing and sending (see [`typed_cleanly`]); without that, the box
/// has to be known empty first.
pub fn may_type(screen: &str, can_check: bool) -> Result<(), &'static str> {
    match prompt(screen) {
        Prompt::None => Err("no input box on screen (a dialog may be open)"),
        Prompt::Empty => Ok(()),
        Prompt::Text(text) if can_check || is_hint(&text) => Ok(()),
        Prompt::Text(_) => Err("text in the input box"),
    }
}

/// After typing and before sending: whether the box holds the command and nothing else.
pub fn typed_cleanly(screen: &str) -> bool {
    prompt(screen) == Prompt::Text(COMMAND.to_string())
}

/// Claude Code's question before it turns Remote Control on under an account that has not
/// confirmed it yet, with **Enable Remote Control** as the selected choice.
pub fn asks_to_enable(screen: &str) -> bool {
    screen.contains("Enter to confirm")
        && screen.lines().any(|l| {
            l.trim_start()
                .strip_prefix('❯')
                .is_some_and(|rest| rest.trim_start().starts_with("1. Enable Remote Control"))
        })
}

/// The lines of a screen that say something about Remote Control, for the log.
fn remote_lines(screen: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in screen.lines().map(str::trim) {
        let about = line.contains("Remote Control")
            || line.contains("/rc")
            || line.contains("remote-control");
        let line: String = line.chars().take(200).collect();
        if about && !lines.contains(&line) {
            lines.push(line);
        }
    }
    lines
}

/// The terminals Claude Code sessions run in, as far as Swapbar can read and type.
pub trait Terminal {
    /// Whether text can be typed without sending it, so the screen can be read in between.
    fn stepwise(&self) -> bool;
    /// One id per terminal that runs Claude Code.
    fn sessions(&self) -> Vec<String>;
    fn screen(&self, session: &str) -> Option<String>;
    /// Every session with what it shows.
    fn screens(&self) -> Vec<(String, String)> {
        self.sessions()
            .into_iter()
            .filter_map(|s| self.screen(&s).map(|screen| (s, screen)))
            .collect()
    }
    fn type_text(&self, session: &str, text: &str) -> bool;
    fn press_enter(&self, session: &str) -> bool;
    fn erase(&self, session: &str, count: usize) -> bool;
    /// Text and Enter in one go, for terminals that are not stepwise.
    fn type_line(&self, session: &str, text: &str) -> bool;
    /// Give the session time to act on what it was sent and redraw.
    fn pause(&self);
}

/// Each session with the number of notices it shows now, taken before a switch.
pub fn baseline(term: &impl Terminal) -> Vec<(String, usize)> {
    term.screens()
        .into_iter()
        .map(|(session, screen)| (session, notices(&screen)))
        .collect()
}

/// Send the command to one session if it shows more notices than the `seen` it showed
/// before the switch, and typing is safe. Returns whether it was sent.
pub fn reconnect(
    term: &impl Terminal,
    session: &str,
    seen: usize,
    log: &mut dyn FnMut(String),
) -> bool {
    let Some(screen) = term.screen(session) else {
        return false;
    };
    if notices(&screen) <= seen {
        return false;
    }
    log(format!("session {session}: Remote Control dropped"));
    for line in remote_lines(&screen) {
        log(format!("session {session} shows: {line}"));
    }
    if let Err(why) = may_type(&screen, term.stepwise()) {
        log(format!("session {session}: held: {why}"));
        return false;
    }
    if !send_command(term, session) {
        log(format!(
            "session {session}: held: the command did not land alone in the input box"
        ));
        return false;
    }
    log(format!("session {session}: typed {COMMAND}"));
    term.pause();
    let after = term.screen(session).unwrap_or_default();
    if asks_to_enable(&after) {
        term.press_enter(session);
        log(format!(
            "session {session}: confirmed Enable Remote Control"
        ));
    } else {
        // anything else that opened is left for the user; the log keeps what it was
        for line in remote_lines(&after) {
            log(format!("session {session} then shows: {line}"));
        }
    }
    true
}

fn send_command(term: &impl Terminal, session: &str) -> bool {
    if !term.stepwise() {
        return term.type_line(session, COMMAND);
    }
    if !term.type_text(session, COMMAND) {
        return false;
    }
    if term.screen(session).is_some_and(|s| typed_cleanly(&s)) {
        return term.press_enter(session);
    }
    // it landed after text that was already there: take it back out and leave that alone
    term.erase(session, COMMAND.chars().count());
    false
}

/// One round over the sessions of a [`baseline`]; returns the ones the command went to.
pub fn pass(
    term: &impl Terminal,
    seen: &[(String, usize)],
    log: &mut dyn FnMut(String),
) -> Vec<String> {
    seen.iter()
        .filter(|(session, count)| reconnect(term, session, *count, log))
        .map(|(session, _)| session.clone())
        .collect()
}

/// How long after a switch the sessions are watched. Claude Code stops Remote Control
/// only once claude.ai has confirmed the new account, which can take a few minutes.
const WATCH_FOR: Duration = Duration::from_secs(600);
const WATCH_EVERY: Duration = Duration::from_secs(5);

/// The watch that is current; an older one stops when a new switch starts another.
static WATCH: AtomicU64 = AtomicU64::new(0);

/// `swapbar --rc-pass` prints a baseline, one `session=count` per line; `swapbar
/// --rc-pass session=count…` makes one round against that baseline and prints each
/// session the command went to. On Windows Swapbar runs both this way (see
/// `win::console`); elsewhere they are for trying the feature out by hand.
pub const PASS_ARG: &str = "--rc-pass";

fn seen_to_args(seen: &[(String, usize)]) -> Vec<String> {
    seen.iter().map(|(s, n)| format!("{s}={n}")).collect()
}

fn seen_from_args<S: AsRef<str>>(args: &[S]) -> Vec<(String, usize)> {
    args.iter()
        .filter_map(|a| {
            let (session, count) = a.as_ref().trim().rsplit_once('=')?;
            Some((session.to_string(), count.parse().ok()?))
        })
        .collect()
}

pub fn run_pass(args: Vec<String>) {
    #[cfg(target_os = "windows")]
    let term = crate::win::console::Consoles;
    #[cfg(target_os = "macos")]
    let term = crate::terminal_app::TerminalApp;
    let lines = if args.is_empty() {
        seen_to_args(&baseline(&term))
    } else {
        pass(&term, &seen_from_args(&args), &mut note)
    };
    // `println!` panics when whoever started this has stopped listening
    let mut out = std::io::stdout().lock();
    for line in lines {
        let _ = writeln!(out, "{line}");
    }
}

/// Run a copy of Swapbar as the console helper and return what it printed.
#[cfg(target_os = "windows")]
fn helper(args: &[String]) -> Vec<String> {
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.arg(PASS_ARG)
        .args(args)
        .stdin(std::process::Stdio::null());
    crate::setup::no_console(&mut cmd);
    match cmd.output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// The notices every Claude Code session shows now. Taken before a switch, so that a
/// notice already on a screen is not mistaken for a drop the switch caused. Reads only.
pub fn baseline_round() -> Vec<(String, usize)> {
    #[cfg(target_os = "windows")]
    return seen_from_args(&helper(&[]));
    #[cfg(target_os = "macos")]
    return baseline(&crate::terminal_app::TerminalApp);
}

/// One round against a baseline; returns the sessions the command went to.
fn round(seen: &[(String, usize)]) -> Vec<String> {
    // the helper reads no sessions as a request for a baseline
    if seen.is_empty() {
        return Vec::new();
    }
    #[cfg(target_os = "windows")]
    return helper(&seen_to_args(seen));
    #[cfg(target_os = "macos")]
    return pass(&crate::terminal_app::TerminalApp, seen, &mut note);
}

/// After a switch onto account `number`: for [`WATCH_FOR`], type the command into each
/// session of the baseline once it shows a new notice. Each gets it at most once.
pub fn watch(cx: &mut App, number: u32, mut seen: Vec<(String, usize)>) {
    let run = WATCH.fetch_add(1, Ordering::Relaxed) + 1;
    note(format!(
        "{SWITCHED} {number}: watching {} Claude Code session(s) for {} minutes",
        seen.len(),
        WATCH_FOR.as_secs() / 60
    ));
    cx.spawn(async move |cx: &mut AsyncApp| {
        let started = Instant::now();
        while !seen.is_empty()
            && started.elapsed() < WATCH_FOR
            && WATCH.load(Ordering::Relaxed) == run
        {
            cx.background_executor().timer(WATCH_EVERY).await;
            let now = seen.clone();
            let sent = cx
                .background_executor()
                .spawn(async move { round(&now) })
                .await;
            seen.retain(|(session, _)| !sent.contains(session));
        }
    })
    .detach();
}

/// Read the sessions once and drop the result. On macOS the first read makes the system
/// ask whether Swapbar may control Terminal; turning the setting on does that while the
/// user is there to answer.
pub fn probe(cx: &mut App) {
    cx.background_executor()
        .spawn(async move {
            baseline_round();
        })
        .detach();
}

const LOG_FILE: &str = "remote-control.log";
const LOG_MAX: usize = 200_000;

/// Add a line to the log, unless it was already said since the last switch: a session
/// that is held back is found held again on every round.
pub fn note(message: String) {
    let path = crate::usage::data_dir().join(LOG_FILE);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    if said_lately(&text, &message) {
        return;
    }
    let mut text = trimmed(text, LOG_MAX);
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    text.push_str(&format!("{now}  {message}\n"));
    let _ = std::fs::create_dir_all(crate::usage::data_dir());
    let _ = std::fs::write(path, text);
}

/// What a watch writes first; the lines after it belong to that switch.
const SWITCHED: &str = "switched to account";

/// Whether the log already has `message`, past the time stamp, since the last switch.
fn said_lately(log: &str, message: &str) -> bool {
    log.lines()
        .rev()
        .filter_map(|line| line.split_once("  ").map(|(_, said)| said))
        .take_while(|said| !said.starts_with(SWITCHED))
        .any(|said| said == message)
}

/// `log` without its oldest lines, once it is longer than `max` bytes.
pub(crate) fn trimmed(mut log: String, max: usize) -> String {
    if log.len() > max {
        let mut cut = log.len() - max / 2;
        while !log.is_char_boundary(cut) {
            cut += 1;
        }
        let cut = log[cut..].find('\n').map_or(log.len(), |i| cut + i + 1);
        log.drain(..cut);
    }
    log
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const RULE: &str = "────────────────────────────────────────────────────────────";
    const FOOTER: &str = "⏵⏵ auto mode on (shift+tab to cycle) · ← 6 agents";

    /// A Claude Code screen: `above` the input box, then the box holding `input`.
    fn screen(above: &str, input: &str) -> String {
        format!("{above}\n\n{RULE}\n❯\u{a0}{input}\n{RULE}\n  {FOOTER}\n")
    }

    /// The notice as Claude Code prints it, on one line.
    fn notice_line() -> String {
        format!(
            "  ⎿  Remote Control disconnected — signed-in claude.ai {} — run /remote-control to start a session for the current account",
            notice()
        )
    }

    /// A session that has just lost Remote Control, with `input` in its box.
    fn dropped(input: &str) -> String {
        screen(&notice_line(), input)
    }

    /// A session with nothing about Remote Control on screen.
    fn quiet(input: &str) -> String {
        screen("● Done.", input)
    }

    #[test]
    fn an_empty_input_box_is_read_as_empty() {
        assert_eq!(prompt(&quiet("")), Prompt::Empty);
    }

    #[test]
    fn text_in_the_input_box_is_read_back() {
        assert_eq!(
            prompt(&quiet("direkt canlıya çıkalım")),
            Prompt::Text("direkt canlıya çıkalım".into())
        );
    }

    #[test]
    fn the_box_is_read_with_a_plain_space_after_the_arrow_too() {
        let s = format!("{RULE}\n❯ hello world\n{RULE}\n  {FOOTER}\n");
        assert_eq!(prompt(&s), Prompt::Text("hello world".into()));
    }

    #[test]
    fn a_screen_showing_a_dialog_has_no_input_box() {
        let dialog = "  Login method:      Claude Team account\n  Model:             claude-fable-5-2\n\n  ←/→ to switch · Esc to close\n";
        assert_eq!(prompt(dialog), Prompt::None);
    }

    #[test]
    fn a_choice_marked_with_the_prompt_arrow_is_not_the_input_box() {
        let asking = format!(
            "{RULE}\n Bash command\n\n   rm -rf build\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n Esc to cancel\n"
        );
        assert_eq!(prompt(&asking), Prompt::None);
    }

    #[test]
    fn the_slash_menu_row_above_the_box_is_not_the_input() {
        let s = format!(
            "  ❯ /remote-control        Control this session from your phone or claude.ai/code\n{RULE}\n❯ /remote-control\n{RULE}\n  {FOOTER}\n"
        );
        assert_eq!(prompt(&s), Prompt::Text("/remote-control".into()));
    }

    #[test]
    fn a_screen_without_the_notice_counts_none() {
        assert_eq!(notices(&quiet("")), 0);
    }

    #[test]
    fn the_notice_is_counted() {
        assert_eq!(notices(&dropped("")), 1);
    }

    #[test]
    fn a_notice_that_wraps_is_still_found() {
        let wrapped =
            notice_line().replace(NOTICE[1], &NOTICE[1].replace("on this", "on\n     this"));
        assert_eq!(notices(&screen(&wrapped, "")), 1);
    }

    #[test]
    fn a_notice_the_terminal_broke_inside_a_word_is_still_found() {
        // a console read row by row breaks a long line wherever its width runs out
        let broken = notice_line().replace(NOTICE[1], &NOTICE[1].replace("machine", "mach\nine"));
        assert_eq!(notices(&screen(&broken, "")), 1);
    }

    #[test]
    fn each_notice_on_screen_is_counted() {
        let twice = format!("{}\n● Carrying on.\n{}", notice_line(), notice_line());
        assert_eq!(notices(&screen(&twice, "")), 2);
    }

    #[test]
    fn this_file_on_a_screen_is_not_taken_for_the_notice() {
        assert_eq!(notices(include_str!("remote.rs")), 0);
    }

    #[test]
    fn an_empty_box_may_be_typed_into() {
        assert_eq!(may_type(&quiet(""), false), Ok(()));
    }

    #[test]
    fn the_first_run_hint_in_the_box_does_not_hold_typing_back() {
        assert_eq!(
            may_type(&quiet("Try \"fix typecheck errors\""), false),
            Ok(())
        );
    }

    #[test]
    fn other_text_in_the_box_holds_typing_back_where_it_cannot_be_checked() {
        assert!(may_type(&quiet("add a retry to the upload"), false).is_err());
    }

    #[test]
    fn other_text_in_the_box_is_typed_over_where_the_result_can_be_checked() {
        // a suggested prompt looks like typed text and goes away on the first key
        assert_eq!(may_type(&quiet("add a retry to the upload"), true), Ok(()));
    }

    #[test]
    fn a_dialog_holds_typing_back() {
        let asking = format!("{RULE}\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n");
        assert!(may_type(&asking, true).is_err());
    }

    #[test]
    fn the_typed_command_alone_in_the_box_may_be_sent() {
        assert!(typed_cleanly(&dropped(COMMAND)));
    }

    #[test]
    fn the_command_after_someone_elses_text_may_not_be_sent() {
        assert!(!typed_cleanly(&dropped("add a retry/remote-control")));
    }

    /// What Claude Code 2.1.339 showed after `/remote-control` on an account that had not
    /// confirmed Remote Control yet (macOS Terminal, 2026-12-08).
    const ENABLE_DIALOG: &str = "❯\u{a0}/remote-control \n───────────────────────────────────────────\n  Remote Control\n\n  Take this session with you and pick up right where you left off on any device.\n\n  ❯ 1. Enable Remote Control  Opens a secure connection to claude.ai.\n    2. Never mind             You can always enable it later with /remote-control.\n\n  Enter to confirm · Esc to cancel\n";

    const OTHER_DIALOG: &str = "  Remote Control\n\n  ❯ 1. Disconnect this session\n    2. Show QR code\n\n  Enter to confirm · Esc to cancel\n";

    #[test]
    fn the_enable_question_is_recognised() {
        assert!(asks_to_enable(ENABLE_DIALOG));
    }

    #[test]
    fn the_same_question_with_never_mind_selected_is_not_confirmed() {
        let moved = ENABLE_DIALOG
            .replace("❯ 1. Enable", "  1. Enable")
            .replace("  2. Never mind", "❯ 2. Never mind");
        assert!(!asks_to_enable(&moved));
    }

    #[test]
    fn another_question_is_not_taken_for_the_enable_one() {
        assert!(!asks_to_enable(OTHER_DIALOG));
    }

    /// A terminal with one session, `a`, that plays back `screens` in order (the last one
    /// repeats) and records what was typed into it.
    struct Fake {
        stepwise: bool,
        screens: Vec<String>,
        reads: Cell<usize>,
        typed: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(stepwise: bool, screens: &[String]) -> Fake {
            Fake {
                stepwise,
                screens: screens.to_vec(),
                reads: Cell::new(0),
                typed: RefCell::new(Vec::new()),
            }
        }

        fn typed(&self) -> Vec<String> {
            self.typed.borrow().clone()
        }

        /// Run [`reconnect`] on the session, given the notices seen before the switch.
        fn reconnect(&self, seen: usize) -> (bool, Vec<String>) {
            let mut log = Vec::new();
            let sent = reconnect(self, "a", seen, &mut |line| log.push(line));
            (sent, log)
        }
    }

    impl Terminal for Fake {
        fn stepwise(&self) -> bool {
            self.stepwise
        }
        fn sessions(&self) -> Vec<String> {
            vec!["a".into()]
        }
        fn screen(&self, _session: &str) -> Option<String> {
            let i = self.reads.get();
            self.reads.set(i + 1);
            self.screens.get(i).or(self.screens.last()).cloned()
        }
        fn type_text(&self, _session: &str, text: &str) -> bool {
            self.typed.borrow_mut().push(format!("text {text}"));
            true
        }
        fn press_enter(&self, _session: &str) -> bool {
            self.typed.borrow_mut().push("enter".into());
            true
        }
        fn erase(&self, _session: &str, count: usize) -> bool {
            self.typed.borrow_mut().push(format!("erase {count}"));
            true
        }
        fn type_line(&self, _session: &str, text: &str) -> bool {
            self.typed.borrow_mut().push(format!("line {text}"));
            true
        }
        fn pause(&self) {}
    }

    #[test]
    fn a_baseline_counts_what_each_session_shows() {
        let term = Fake::new(true, &[dropped("")]);
        assert_eq!(baseline(&term), [("a".to_string(), 1)]);
    }

    #[test]
    fn a_new_notice_gets_the_command_then_enter() {
        let term = Fake::new(true, &[dropped(""), dropped(COMMAND)]);
        assert!(term.reconnect(0).0);
        assert_eq!(term.typed(), ["text /remote-control", "enter"]);
    }

    #[test]
    fn a_notice_from_before_the_switch_is_not_a_drop() {
        let term = Fake::new(true, &[dropped("")]);
        assert!(!term.reconnect(1).0);
        assert!(term.typed().is_empty());
    }

    #[test]
    fn a_second_notice_after_an_older_one_is_a_drop() {
        let twice = format!("{}\n● Carrying on.\n{}", notice_line(), notice_line());
        let term = Fake::new(false, &[screen(&twice, "")]);
        assert!(term.reconnect(1).0);
    }

    #[test]
    fn a_session_without_a_notice_is_left_alone() {
        let term = Fake::new(true, &[quiet("")]);
        assert!(!term.reconnect(0).0);
        assert!(term.typed().is_empty());
    }

    #[test]
    fn a_command_that_landed_after_other_text_is_taken_back_out() {
        let term = Fake::new(
            true,
            &[
                dropped("add a retry"),
                dropped("add a retry/remote-control"),
            ],
        );
        assert!(!term.reconnect(0).0);
        assert_eq!(term.typed(), ["text /remote-control", "erase 15"]);
    }

    #[test]
    fn a_terminal_that_types_whole_lines_gets_the_command_in_one_go() {
        let term = Fake::new(false, &[dropped("")]);
        assert!(term.reconnect(0).0);
        assert_eq!(term.typed(), ["line /remote-control"]);
    }

    #[test]
    fn a_terminal_that_types_whole_lines_waits_while_the_box_has_text() {
        let term = Fake::new(false, &[dropped("add a retry")]);
        assert!(!term.reconnect(0).0);
        assert!(term.typed().is_empty());
    }

    #[test]
    fn the_enable_question_after_the_command_is_confirmed() {
        let term = Fake::new(
            true,
            &[dropped(""), dropped(COMMAND), ENABLE_DIALOG.to_string()],
        );
        assert!(term.reconnect(0).0);
        assert_eq!(term.typed(), ["text /remote-control", "enter", "enter"]);
    }

    #[test]
    fn a_whole_line_terminal_confirms_the_enable_question_too() {
        let term = Fake::new(false, &[dropped(""), ENABLE_DIALOG.to_string()]);
        assert!(term.reconnect(0).0);
        assert_eq!(term.typed(), ["line /remote-control", "enter"]);
    }

    #[test]
    fn no_second_enter_when_the_command_connects_without_asking() {
        let term = Fake::new(false, &[dropped(""), quiet("")]);
        assert!(term.reconnect(0).0);
        assert_eq!(term.typed(), ["line /remote-control"]);
    }

    #[test]
    fn another_question_opening_after_the_command_is_left_open() {
        let term = Fake::new(false, &[dropped(""), OTHER_DIALOG.to_string()]);
        assert!(term.reconnect(0).0);
        assert_eq!(term.typed(), ["line /remote-control"]);
    }

    #[test]
    fn the_log_says_what_was_typed() {
        let term = Fake::new(false, &[dropped(""), ENABLE_DIALOG.to_string()]);
        let log = term.reconnect(0).1.join("\n");
        assert!(log.contains("typed /remote-control"), "{log}");
        assert!(log.contains("confirmed"), "{log}");
    }

    #[test]
    fn the_log_says_why_a_dropped_session_was_held() {
        let term = Fake::new(false, &[dropped("add a retry")]);
        let log = term.reconnect(0).1.join("\n");
        assert!(
            log.contains("held") && log.contains("text in the input box"),
            "{log}"
        );
    }

    #[test]
    fn the_log_keeps_what_the_screen_said_about_remote_control() {
        let term = Fake::new(false, &[dropped("")]);
        let log = term.reconnect(0).1.join("\n");
        assert!(log.contains("Remote Control disconnected"), "{log}");
    }

    #[test]
    fn a_baseline_survives_the_trip_through_the_command_line() {
        let seen = vec![("/dev/ttys003".to_string(), 2), ("3fe062c".to_string(), 0)];
        assert_eq!(seen_to_args(&seen), ["/dev/ttys003=2", "3fe062c=0"]);
        assert_eq!(seen_from_args(&seen_to_args(&seen)), seen);
    }

    #[test]
    fn arguments_that_are_not_a_baseline_are_dropped() {
        assert!(seen_from_args(&["nonsense", "a=many"]).is_empty());
    }

    #[test]
    fn a_line_said_since_the_switch_is_not_said_again() {
        let log = "2026-12-08 21:00:00  switched to account 2: watching 1 Claude Code session(s) for 10 minutes\n2026-12-08 21:00:05  session a: held: text in the input box\n";
        assert!(said_lately(log, "session a: held: text in the input box"));
        assert!(!said_lately(log, "session a: typed /remote-control"));
    }

    #[test]
    fn a_short_log_is_kept_whole() {
        assert_eq!(trimmed("one\ntwo\n".into(), 100), "one\ntwo\n");
    }

    #[test]
    fn a_long_log_loses_its_oldest_lines_whole() {
        // every line is longer in bytes than in characters, so no byte count falls on a
        // line start by luck
        let log: String = (0..40).map(|i| format!("{i:02} — düştü\n")).collect();
        let kept = trimmed(log.clone(), 200);
        assert!(kept.len() <= 200, "{}", kept.len());
        assert!(log.ends_with(&kept));
        assert!(kept.starts_with(|c: char| c.is_ascii_digit()), "{kept}");
    }

    #[test]
    fn a_line_from_before_the_last_switch_is_said_again() {
        let log = "2026-12-08 21:00:05  session a: typed /remote-control\n2026-12-08 22:00:00  switched to account 3: watching 1 Claude Code session(s) for 10 minutes\n";
        assert!(!said_lately(log, "session a: typed /remote-control"));
    }

    #[test]
    fn a_pass_reports_the_sessions_it_typed_into() {
        let term = Fake::new(false, &[dropped("")]);
        assert_eq!(pass(&term, &[("a".into(), 0)], &mut |_| {}), ["a"]);
    }

    #[test]
    fn a_pass_leaves_out_sessions_that_were_not_in_the_baseline() {
        let term = Fake::new(false, &[dropped("")]);
        assert!(pass(&term, &[], &mut |_| {}).is_empty());
        assert!(term.typed().is_empty());
    }
}
