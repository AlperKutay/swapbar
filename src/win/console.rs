//! Reading and typing into the consoles Claude Code runs in, for [`crate::remote`].
//!
//! A process can attach to one console at a time, and is closed along with a console it
//! is attached to. So Swapbar does none of this itself: it starts a short-lived copy of
//! itself with [`crate::remote::PASS_ARG`], which makes one round over the consoles and
//! exits.

use std::collections::HashSet;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, FILETIME, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Console::{
    AttachConsole, CONSOLE_SCREEN_BUFFER_INFO, COORD, FreeConsole, GetConsoleProcessList,
    GetConsoleScreenBufferInfo, INPUT_RECORD, INPUT_RECORD_0, KEY_EVENT, KEY_EVENT_RECORD,
    KEY_EVENT_RECORD_0, ReadConsoleOutputCharacterW, WriteConsoleInputW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::core::{PCWSTR, w};

use crate::remote::Terminal;

/// Between keys, so the session reads them as typing rather than as one pasted block.
const KEY_GAP: Duration = Duration::from_millis(20);
/// For Claude Code to redraw after the last key, before the screen is read again.
const REDRAW: Duration = Duration::from_millis(600);
/// For the session to act on a command it was sent, before the screen is read again.
const AFTER_SENDING: Duration = Duration::from_millis(1500);

const VK_BACK: u16 = 0x08;
const VK_RETURN: u16 = 0x0D;

/// Claude Code's process name; `SWAPBAR_CLAUDE_PROCESS` names another one.
fn process_name() -> String {
    std::env::var("SWAPBAR_CLAUDE_PROCESS").unwrap_or_else(|_| "claude.exe".into())
}

fn pids_named(name: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(name) {
                pids.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    pids
}

/// When `pid` started, as Windows counts time. A process that cannot be asked sorts last.
fn started(pid: u32) -> u64 {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return u64::MAX;
        };
        let mut created = FILETIME::default();
        let (mut exited, mut kernel, mut user) = (created, created, created);
        let got = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user);
        let _ = CloseHandle(process);
        match got {
            Ok(()) => ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64,
            Err(_) => u64::MAX,
        }
    }
}

/// This process attached to the console of `pid`, until dropped.
struct Attached;

impl Attached {
    fn to(pid: u32) -> Option<Attached> {
        unsafe {
            let _ = FreeConsole();
            match AttachConsole(pid) {
                Ok(()) => Some(Attached),
                Err(e) => {
                    crate::debug_log(format_args!("console of process {pid}: {e}"));
                    None
                }
            }
        }
    }

    fn open(&self, name: PCWSTR) -> Option<Device> {
        unsafe {
            CreateFileW(
                name,
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
            .ok()
            .map(Device)
        }
    }

    /// Every process on this console, this one included.
    fn processes(&self) -> Vec<u32> {
        let mut pids = vec![0u32; 256];
        let count = unsafe { GetConsoleProcessList(&mut pids) } as usize;
        pids.truncate(count.min(pids.len()));
        pids
    }

    fn screen(&self) -> Option<String> {
        let out = self.open(w!("CONOUT$"))?;
        let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
        unsafe { GetConsoleScreenBufferInfo(out.0, &mut info).ok()? };
        let mut row = vec![0u16; info.dwSize.X.max(0) as usize];
        let mut text = String::new();
        for y in info.srWindow.Top..=info.srWindow.Bottom {
            let mut read = 0u32;
            unsafe {
                ReadConsoleOutputCharacterW(out.0, &mut row, COORD { X: 0, Y: y }, &mut read)
                    .ok()?
            };
            text.push_str(String::from_utf16_lossy(&row[..read as usize]).trim_end());
            text.push('\n');
        }
        Some(text)
    }

    /// Press and release one key.
    fn key(&self, input: &Device, vk: u16, ch: u16) -> bool {
        let event = |down: bool| INPUT_RECORD {
            EventType: KEY_EVENT as u16,
            Event: INPUT_RECORD_0 {
                KeyEvent: KEY_EVENT_RECORD {
                    bKeyDown: down.into(),
                    wRepeatCount: 1,
                    wVirtualKeyCode: vk,
                    wVirtualScanCode: 0,
                    uChar: KEY_EVENT_RECORD_0 { UnicodeChar: ch },
                    dwControlKeyState: 0,
                },
            },
        };
        let mut written = 0u32;
        let sent =
            unsafe { WriteConsoleInputW(input.0, &[event(true), event(false)], &mut written) };
        std::thread::sleep(KEY_GAP);
        sent.is_ok() && written == 2
    }

    fn keys(&self, keys: impl Iterator<Item = (u16, u16)>) -> bool {
        let Some(input) = self.open(w!("CONIN$")) else {
            return false;
        };
        let mut ok = true;
        for (vk, ch) in keys {
            ok &= self.key(&input, vk, ch);
        }
        ok
    }
}

impl Drop for Attached {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeConsole();
        }
    }
}

struct Device(HANDLE);

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// The consoles of the running Claude Code processes. A session's id is the process id of
/// the oldest Claude Code process on its console: a console inside Windows Terminal has
/// no window of its own to go by, and Claude Code starts more of itself on the same one.
pub struct Consoles;

impl Consoles {
    fn attach(&self, session: &str) -> Option<Attached> {
        let pid: u32 = session.parse().ok()?;
        // the session may have ended since it was listed, and its id gone to another process
        pids_named(&process_name())
            .contains(&pid)
            .then(|| Attached::to(pid))
            .flatten()
    }
}

impl Terminal for Consoles {
    fn stepwise(&self) -> bool {
        true
    }

    fn sessions(&self) -> Vec<String> {
        let mut pids = pids_named(&process_name());
        pids.sort_by_key(|pid| started(*pid));
        let mut on_a_listed_console = HashSet::new();
        let mut ids = Vec::new();
        for pid in pids {
            if on_a_listed_console.contains(&pid) {
                continue;
            }
            // no console, or one this process may not attach to (an elevated terminal)
            let Some(console) = Attached::to(pid) else {
                continue;
            };
            on_a_listed_console.extend(console.processes());
            ids.push(pid.to_string());
        }
        ids
    }

    fn screen(&self, session: &str) -> Option<String> {
        self.attach(session)?.screen()
    }

    fn type_text(&self, session: &str, text: &str) -> bool {
        let Some(console) = self.attach(session) else {
            return false;
        };
        let typed = console.keys(text.encode_utf16().map(|ch| (0, ch)));
        std::thread::sleep(REDRAW);
        typed
    }

    fn press_enter(&self, session: &str) -> bool {
        self.attach(session)
            .is_some_and(|c| c.keys(std::iter::once((VK_RETURN, '\r' as u16))))
    }

    fn erase(&self, session: &str, count: usize) -> bool {
        self.attach(session)
            .is_some_and(|c| c.keys(std::iter::repeat_n((VK_BACK, VK_BACK), count)))
    }

    fn type_line(&self, session: &str, text: &str) -> bool {
        self.type_text(session, text) && self.press_enter(session)
    }

    fn pause(&self) {
        std::thread::sleep(AFTER_SENDING);
    }
}
