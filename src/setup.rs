//! First-run plumbing: finding `claude`, `cswap`, `uv` and `brew`, installing claude-swap,
//! and signing Claude Code in to another account. The onboarding window drives these;
//! everything here blocks, so call it from the background executor.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

use serde::Deserialize;

use crate::i18n::l;
use crate::lf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Claude,
    Cswap,
    Uv,
    Brew,
    CodexAuth,
    Codex,
    Npm,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Cswap => "cswap",
            Tool::Uv => "uv",
            Tool::Brew => "brew",
            Tool::CodexAuth => "codex-auth",
            Tool::Codex => "codex",
            Tool::Npm => "npm",
        }
    }

    /// File names to look for. On Windows npm installs Claude Code as `claude.cmd`
    /// (its extensionless `claude` is a shell script), and there is no Homebrew.
    fn file_names(self) -> Vec<String> {
        if cfg!(target_os = "windows") {
            match self {
                Tool::Brew => vec![],
                Tool::Claude => vec!["claude.exe".into(), "claude.cmd".into()],
                // npm installs these as .cmd shims; codex-auth may also ship a binary
                Tool::CodexAuth => vec!["codex-auth.cmd".into(), "codex-auth.exe".into()],
                Tool::Codex => vec!["codex.cmd".into(), "codex.exe".into()],
                Tool::Npm => vec!["npm.cmd".into()],
                t => vec![format!("{}.exe", t.name())],
            }
        } else {
            vec![self.name().to_string()]
        }
    }

    /// `CLAUDE_BIN`, `CSWAP_BIN`, … point at a specific binary (tests, odd installs).
    fn env_override(self) -> String {
        format!("{}_BIN", self.name().to_uppercase().replace('-', "_"))
    }
}

/// The home folder as cswap and Claude Code see it. A Windows GUI app usually has no
/// HOME, and both tools use USERPROFILE there anyway.
pub fn home() -> PathBuf {
    let var = if cfg!(target_os = "windows") {
        "USERPROFILE"
    } else {
        "HOME"
    };
    PathBuf::from(std::env::var_os(var).unwrap_or_default())
}

/// Where installers put these tools. Apps started from Finder (or at Windows sign-in) get
/// a bare PATH, so we look in the usual places ourselves, then in PATH.
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        home().join(".local").join("bin"),
        home().join(".claude").join("local"),
        home().join(".cargo").join("bin"),
    ];
    if cfg!(target_os = "windows") {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        dirs.extend(var("APPDATA").map(|d| d.join("npm")));
        dirs.extend(var("LOCALAPPDATA").map(|d| d.join("Microsoft").join("WinGet").join("Links")));
    } else {
        dirs.extend([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.extend(node_dirs(&home()));
    dirs
}

/// Where Node version managers and npm prefixes put global tools (codex-auth, npm), after
/// the folders above so nothing found before changes: the `prefix` set in ~/.npmrc,
/// ~/.npm-global/bin, a Node unpacked in ~/.local/node, Volta, Bun, the newest nvm Node
/// and, on macOS, fnm's default Node. Only folders that exist.
fn node_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = npmrc_prefix(home)
        .map(|p| {
            if cfg!(target_os = "windows") {
                p
            } else {
                p.join("bin")
            }
        })
        .into_iter()
        .collect();
    dirs.extend([
        home.join(".npm-global").join("bin"),
        home.join(".local").join("node").join("bin"),
        home.join(".volta").join("bin"),
        home.join(".bun").join("bin"),
    ]);
    dirs.extend(newest_nvm_bin(
        &home.join(".nvm").join("versions").join("node"),
    ));
    if cfg!(target_os = "macos") {
        dirs.push(
            home.join(".local")
                .join("share")
                .join("fnm")
                .join("aliases")
                .join("default")
                .join("bin"),
        );
    }
    dirs.retain(|d| d.is_dir());
    dirs
}

/// The `prefix=` line of ~/.npmrc, where `npm install -g` puts tools when it is set.
/// A leading `~/` or `${HOME}/` means the home folder.
fn npmrc_prefix(home: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(home.join(".npmrc")).ok()?;
    let value = text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "prefix").then(|| value.trim().trim_matches('"'))
    })?;
    let rest = ["~/", "${HOME}/", "$HOME/"]
        .iter()
        .find_map(|p| value.strip_prefix(p));
    Some(match rest {
        Some(rest) => home.join(rest),
        None if !value.is_empty() => PathBuf::from(value),
        None => return None,
    })
}

/// The `bin` of the newest Node under nvm's `versions/node` (`v20.11.1`, ...), by version
/// number, not by name: v9 is older than v10.
fn newest_nvm_bin(versions: &Path) -> Option<PathBuf> {
    let version = |name: &str| -> Option<Vec<u64>> {
        name.strip_prefix('v')?
            .split('.')
            .map(|n| n.parse().ok())
            .collect()
    };
    std::fs::read_dir(versions)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let v = version(&e.file_name().to_string_lossy())?;
            Some((v, e.path()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, p)| p.join("bin"))
}

/// The PATH [`command`] gives the programs it runs.
pub fn path_var() -> Option<std::ffi::OsString> {
    std::env::join_paths(search_dirs()).ok()
}

pub fn find(tool: Tool) -> Option<PathBuf> {
    if let Ok(p) = std::env::var(tool.env_override()) {
        let p = PathBuf::from(p);
        return p.exists().then_some(p);
    }
    let names = tool.file_names();
    search_dirs()
        .into_iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

/// A command with a PATH that includes the install locations, so tools that call each
/// other (uv → python, brew → git) work from an app started by launchd.
pub fn command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    if let Some(path) = path_var() {
        cmd.env("PATH", path);
    }
    // Python (cswap, uv's tools) would write the console code page, not UTF-8, to a pipe
    cmd.env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8");
    no_console(&mut cmd);
    cmd
}

/// Spawned from a GUI app, a console program opens a console window of its own on Windows.
pub fn no_console(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = cmd;
}

/// The system curl: /usr/bin/curl on macOS, System32's curl.exe on Windows 10 and later.
pub fn curl() -> Command {
    let program = if cfg!(target_os = "windows") {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(root).join("System32").join("curl.exe")
    } else {
        PathBuf::from("/usr/bin/curl")
    };
    let mut cmd = Command::new(program);
    no_console(&mut cmd);
    cmd
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tools {
    pub claude: Option<PathBuf>,
    pub cswap: Option<PathBuf>,
    /// `cswap --version`, e.g. "0.26.0".
    pub cswap_version: Option<String>,
    pub uv: Option<PathBuf>,
    pub brew: Option<PathBuf>,
    pub codex: Option<PathBuf>,
    pub codex_auth: Option<PathBuf>,
}

impl Tools {
    /// Codex is here but codex-auth, which Swapbar needs to manage its accounts, is not.
    pub fn offers_codex_auth(&self) -> bool {
        self.codex.is_some() && self.codex_auth.is_none()
    }
}

/// `cswap --version` of the binary at `path`, e.g. "0.26.0".
pub fn cswap_version(path: &Path) -> Option<String> {
    let out = command(path).arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace().last().map(str::to_string)
}

pub fn detect() -> Tools {
    let cswap = find(Tool::Cswap);
    let cswap_version = cswap.as_deref().and_then(cswap_version);
    Tools {
        claude: find(Tool::Claude),
        cswap,
        cswap_version,
        uv: find(Tool::Uv),
        brew: find(Tool::Brew),
        codex: find(Tool::Codex),
        codex_auth: find(Tool::CodexAuth),
    }
}

/// The line of npm's stderr that says why it failed. The last line is usually just
/// "A complete log of this run can be found in: …", so prefer the cause (EACCES, EPERM,
/// `code …`), then the first other `npm error` line, then the last non-empty line.
fn npm_failure_line(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let is_log = |l: &str| l.contains("A complete log of this run");
    let is_npm = |l: &str| l.starts_with("npm error") || l.starts_with("npm ERR!");
    lines
        .iter()
        .find(|l| {
            !is_log(l) && (l.contains("EACCES") || l.contains("EPERM") || l.contains("code "))
        })
        .or_else(|| lines.iter().find(|l| is_npm(l) && !is_log(l)))
        .or_else(|| lines.last())
        .map(|l| l.to_string())
        .unwrap_or_default()
}

/// The command Swapbar runs to install codex-auth.
pub const CODEX_AUTH_INSTALL: &str = "npm install -g @loongphy/codex-auth";

/// Install codex-auth with npm. Blocks; call it from the background executor.
pub fn install_codex_auth() -> Result<(), String> {
    install_codex_auth_with(find(Tool::Npm))
}

fn install_codex_auth_with(npm: Option<PathBuf>) -> Result<(), String> {
    let npm = npm.ok_or(l(
        "npm not found. Install Node.js, then run: npm install -g @loongphy/codex-auth",
        "npm bulunamadı. Node.js'i kur, sonra şunu çalıştır: npm install -g @loongphy/codex-auth",
    ))?;
    let out = command(&npm)
        .args(["install", "-g", "@loongphy/codex-auth"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{CODEX_AUTH_INSTALL}: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let detail = npm_failure_line(&err);
        let detail = detail.as_str();
        let status = out.status;
        return Err(if detail.is_empty() {
            lf!(
                "`{CODEX_AUTH_INSTALL}` failed ({status})",
                "`{CODEX_AUTH_INSTALL}` başarısız oldu ({status})"
            )
        } else {
            lf!(
                "`{CODEX_AUTH_INSTALL}` failed ({status}): {detail}",
                "`{CODEX_AUTH_INSTALL}` başarısız oldu ({status}): {detail}"
            )
        });
    }
    if find(Tool::CodexAuth).is_none() {
        return Err(l(
            "codex-auth was installed but can't be found",
            "codex-auth kuruldu ama bulunamıyor",
        )
        .into());
    }
    Ok(())
}

/// Astral's installer; it puts `uv` in ~/.local/bin.
#[cfg(not(target_os = "windows"))]
pub const UV_INSTALLER: &str = "curl -LsSf https://astral.sh/uv/install.sh | sh";
#[cfg(not(target_os = "windows"))]
pub const CLAUDE_INSTALLER: &str = "curl -fsSL https://claude.ai/install.sh | bash";
/// The PowerShell installers; uv goes to %USERPROFILE%\.local\bin there too.
#[cfg(target_os = "windows")]
pub const UV_INSTALLER: &str = "irm https://astral.sh/uv/install.ps1 | iex";
#[cfg(target_os = "windows")]
pub const CLAUDE_INSTALLER: &str = "irm https://claude.ai/install.ps1 | iex";

/// The shell that runs the installers.
fn installer_shell(script: &str) -> Command {
    if cfg!(target_os = "windows") {
        let mut cmd = command(Path::new("powershell.exe"));
        cmd.args([
            "-NoProfile",
            "-ExecutionPolicy",
            "ByPass",
            "-Command",
            script,
        ]);
        cmd
    } else {
        let mut cmd = command(Path::new("/bin/sh"));
        cmd.args(["-c", script]);
        cmd
    }
}

/// The shell commands `install_cswap` will run, for the window to show up front.
pub fn install_plan(tools: &Tools) -> Vec<String> {
    let mut steps = Vec::new();
    if tools.uv.is_none() {
        steps.push(match tools.brew {
            Some(_) => "brew install uv".to_string(),
            None => UV_INSTALLER.to_string(),
        });
    }
    steps.push("uv tool install claude-swap".to_string());
    steps
}

/// Log sink shared by the stdout and stderr readers.
pub type Log<'a> = &'a (dyn Fn(String) + Sync);

/// Run `cmd`, sending each output line to `log` as it arrives. Errors name the command.
fn run_logged(mut cmd: Command, label: &str, log: Log) -> Result<(), String> {
    log(format!("$ {label}"));
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{label}: {e}"))?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    // uv and brew report progress on stderr, so read both streams at once
    std::thread::scope(|scope| {
        if let Some(err) = err {
            scope.spawn(move || {
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    log(line);
                }
            });
        }
        if let Some(out) = out {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                log(line);
            }
        }
    });
    let status = child.wait().map_err(|e| format!("{label}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(lf!(
            "`{label}` failed ({status})",
            "`{label}` başarısız oldu ({status})"
        ))
    }
}

/// Install uv if needed, then claude-swap with it.
pub fn install_cswap(log: Log) -> Result<(), String> {
    let tools = detect();
    let uv = match tools.uv {
        Some(uv) => uv,
        None => {
            match tools.brew {
                Some(brew) => {
                    let mut cmd = command(&brew);
                    cmd.args(["install", "uv"]);
                    run_logged(cmd, "brew install uv", log)?;
                }
                None => run_logged(installer_shell(UV_INSTALLER), UV_INSTALLER, log)?,
            }
            find(Tool::Uv).ok_or(l(
                "uv was installed but can't be found",
                "uv kuruldu ama bulunamıyor",
            ))?
        }
    };
    let mut cmd = command(&uv);
    cmd.args(["tool", "install", "claude-swap"]);
    run_logged(cmd, "uv tool install claude-swap", log)?;
    if find(Tool::Cswap).is_none() {
        return Err(l(
            "claude-swap was installed but `cswap` can't be found",
            "claude-swap kuruldu ama `cswap` bulunamıyor",
        )
        .into());
    }
    Ok(())
}

// ---- Claude Code sign-in -------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AuthStatus {
    #[serde(default)]
    pub logged_in: bool,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub org_name: Option<String>,
}

/// Who Claude Code is signed in as (`claude auth status --json`).
pub fn auth_status() -> Result<AuthStatus, String> {
    let claude =
        find(Tool::Claude).ok_or(l("Claude Code isn't installed", "Claude Code kurulu değil"))?;
    let out = command(&claude)
        .args(["auth", "status", "--json"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("claude auth status: {e}"))?;
    parse_auth_status(&String::from_utf8_lossy(&out.stdout))
}

fn parse_auth_status(raw: &str) -> Result<AuthStatus, String> {
    serde_json::from_str(raw.trim()).map_err(|e| format!("claude auth status: {e}"))
}

/// A running `claude auth login`. It opens the browser and exits once the sign-in
/// completes; if the browser can't hand the code back, the user pastes it instead.
pub struct Login {
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    /// The sign-in page, once claude has printed it.
    pub url: Arc<Mutex<Option<String>>>,
}

impl Login {
    pub fn start(email: Option<&str>) -> Result<Login, String> {
        let claude = find(Tool::Claude)
            .ok_or(l("Claude Code isn't installed", "Claude Code kurulu değil"))?;
        let mut cmd = command(&claude);
        cmd.args(["auth", "login", "--claudeai"]);
        if let Some(email) = email {
            cmd.args(["--email", email]);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("claude auth login: {e}"))?;
        let url = Arc::new(Mutex::new(None));
        for stream in [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let url = url.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    if let Some(found) = sign_in_url(&line) {
                        *url.lock().unwrap() = Some(found);
                    }
                }
            });
        }
        Ok(Login {
            stdin: Mutex::new(child.stdin.take()),
            child: Mutex::new(Some(child)),
            url,
        })
    }

    /// Hand claude the code from the browser's fallback page.
    pub fn paste_code(&self, code: &str) -> Result<(), String> {
        let mut stdin = self.stdin.lock().unwrap();
        let pipe = stdin
            .as_mut()
            .ok_or(l("sign-in is no longer running", "giriş artık çalışmıyor"))?;
        writeln!(pipe, "{}", code.trim()).map_err(|e| e.to_string())
    }

    /// Block until claude exits; `Ok` when it signed in.
    pub fn wait(&self) -> Result<(), String> {
        loop {
            {
                let mut guard = self.child.lock().unwrap();
                let Some(child) = guard.as_mut() else {
                    return Err(l("Sign-in was cancelled", "Giriş iptal edildi").into());
                };
                if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                    *guard = None;
                    return if status.success() {
                        Ok(())
                    } else {
                        Err(lf!(
                            "Sign-in didn't finish ({status})",
                            "Giriş tamamlanmadı ({status})"
                        ))
                    };
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }

    pub fn cancel(&self) {
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// "If the browser didn't open, visit: https://…" → the URL.
fn sign_in_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let url = line[start..].split_whitespace().next()?;
    Some(url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvm_newest_node_is_picked_by_version_number() {
        let dir = std::env::temp_dir().join(format!("swapbar-nvm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let versions = dir.join(".nvm").join("versions").join("node");
        for v in ["v9.11.2", "v20.11.1", "v20.9.0", "system", "v18.20.4"] {
            std::fs::create_dir_all(versions.join(v).join("bin")).unwrap();
        }
        assert_eq!(
            newest_nvm_bin(&versions),
            Some(versions.join("v20.11.1").join("bin"))
        );
        assert_eq!(newest_nvm_bin(&dir.join("none")), None);
        // only existing folders, nvm's among them
        std::fs::create_dir_all(dir.join(".bun").join("bin")).unwrap();
        assert_eq!(
            node_dirs(&dir),
            vec![
                dir.join(".bun").join("bin"),
                versions.join("v20.11.1").join("bin")
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn node_unpacked_in_local_node_and_npmrc_prefix_are_searched() {
        let dir = std::env::temp_dir().join(format!("swapbar-npmrc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let local_node = dir.join(".local").join("node").join("bin");
        std::fs::create_dir_all(&local_node).unwrap();
        assert_eq!(node_dirs(&dir), vec![local_node.clone()]);

        let prefix = dir.join("npm-prefix");
        let prefix_bin = if cfg!(target_os = "windows") {
            prefix.clone()
        } else {
            prefix.join("bin")
        };
        std::fs::create_dir_all(&prefix_bin).unwrap();
        std::fs::write(
            dir.join(".npmrc"),
            "registry=https://registry.npmjs.org/\nprefix = ~/npm-prefix\n",
        )
        .unwrap();
        assert_eq!(npmrc_prefix(&dir), Some(prefix.clone()));
        assert_eq!(node_dirs(&dir), vec![prefix_bin, local_node]);

        std::fs::write(dir.join(".npmrc"), "prefix=${HOME}/npm-prefix\n").unwrap();
        assert_eq!(npmrc_prefix(&dir), Some(prefix));
        std::fs::write(dir.join(".npmrc"), "registry=x\n").unwrap();
        assert_eq!(npmrc_prefix(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_plan_installs_uv_only_when_missing() {
        let mut t = Tools::default();
        assert_eq!(
            install_plan(&t),
            [UV_INSTALLER, "uv tool install claude-swap"]
        );
        t.brew = Some("/opt/homebrew/bin/brew".into());
        assert_eq!(
            install_plan(&t),
            ["brew install uv", "uv tool install claude-swap"]
        );
        t.uv = Some("/opt/homebrew/bin/uv".into());
        assert_eq!(install_plan(&t), ["uv tool install claude-swap"]);
    }

    #[test]
    fn codex_auth_is_offered_only_with_codex_and_without_codex_auth() {
        let mut t = Tools::default();
        assert!(!t.offers_codex_auth());
        t.codex = Some("/usr/bin/codex".into());
        assert!(t.offers_codex_auth());
        t.codex_auth = Some("/usr/bin/codex-auth".into());
        assert!(!t.offers_codex_auth());
    }

    #[test]
    fn installing_codex_auth_without_npm_says_how_to_do_it_by_hand() {
        assert_eq!(
            install_codex_auth_with(None),
            Err(l(
                "npm not found. Install Node.js, then run: npm install -g @loongphy/codex-auth",
                "npm bulunamadı. Node.js'i kur, sonra şunu çalıştır: npm install -g @loongphy/codex-auth"
            )
            .to_string())
        );
    }

    #[test]
    fn npm_failure_shows_the_cause_not_the_log_path() {
        let eacces = "npm error code EACCES\n\
npm error syscall mkdir\n\
npm error path /usr/local/lib/node_modules/@loongphy\n\
npm error errno -13\n\
npm error Error: EACCES: permission denied, mkdir '/usr/local/lib/node_modules/@loongphy'\n\
npm error A complete log of this run can be found in: /root/.npm/_logs/x-debug-0.log\n";
        assert_eq!(npm_failure_line(eacces), "npm error code EACCES");
        let plain = "npm error 404 Not Found\nnpm error A complete log of this run can be found in: /x.log\n";
        assert_eq!(npm_failure_line(plain), "npm error 404 Not Found");
        assert_eq!(npm_failure_line("boom\n\nlast words\n"), "last words");
        assert_eq!(npm_failure_line(""), "");
    }

    #[test]
    fn parses_auth_status() {
        let s = parse_auth_status(
            r#"{"loggedIn": true, "authMethod": "claude.ai", "email": "a@x.com", "orgName": "X"}"#,
        )
        .unwrap();
        assert!(s.logged_in);
        assert_eq!(s.email.as_deref(), Some("a@x.com"));
        let out = parse_auth_status(r#"{"loggedIn": false}"#).unwrap();
        assert!(!out.logged_in && out.email.is_none());
    }

    #[test]
    fn finds_the_sign_in_url() {
        assert_eq!(
            sign_in_url("If the browser didn't open, visit: https://claude.com/cai/oauth/authorize?code=true&x=1").as_deref(),
            Some("https://claude.com/cai/oauth/authorize?code=true&x=1")
        );
        assert_eq!(sign_in_url("Opening browser to sign in…"), None);
    }
}
