//! The start of the app, made visible. A windowed program has no terminal, so
//! a start that failed used to show nothing at all: on a Windows 10 machine
//! without Microsoft's WebView2 Runtime the app simply never appeared
//! (2026-12). Two things answer that. Every start writes a few lines to a log
//! file, and when the window cannot open, Windows shows a message that says
//! what happened and what to do.
//!
//! The log holds the version, the system, the web view's version and what
//! went wrong. It never holds a wallet's name, an address, an amount or a key.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The app's identifier, as in tauri.conf.json: the name of its folders.
const IDENTIFIER: &str = "cash.marigold.wallet";

/// Microsoft's own, permanent address of the small WebView2 Runtime installer.
pub const WEBVIEW2_LINK: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

/// Where a problem that the message cannot solve is reported.
const REPORT_LINK: &str = "https://github.com/marigoldcash/marigold-wallet/issues";

/// Automated runs (the Windows check in CI) set this: the message is written
/// to the log and not shown, since nobody is there to press its button.
const NO_DIALOG: &str = "MARIGOLD_NO_DIALOG";

/// Above this the log is set aside as `startup.log.old` and begun again.
const LOG_LIMIT: u64 = 256 * 1024;

/// Set once the window shows its page. A crash after that is not a failed start.
static WINDOW_UP: AtomicBool = AtomicBool::new(false);

/// Why the window could not open.
pub enum Problem {
    /// Windows without the WebView2 Runtime.
    NoWebView,
    /// Anything else; the log says what.
    Other,
}

/// The log file, in the folder Tauri itself calls the app's log folder:
/// `%LOCALAPPDATA%\cash.marigold.wallet\logs` on Windows,
/// `~/Library/Logs/cash.marigold.wallet` on macOS and
/// `~/.local/share/cash.marigold.wallet/logs` on Linux.
pub fn log_path() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if cfg!(target_os = "windows") {
        var("LOCALAPPDATA")?.join(IDENTIFIER).join("logs")
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Logs").join(IDENTIFIER)
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|home| home.join(".local/share")))?.join(IDENTIFIER).join("logs")
    };
    Some(dir.join("startup.log"))
}

/// Adds a line to the log. A log that cannot be written is never a reason to
/// stop, so every failure here is passed over.
pub fn log(line: &str) {
    let Some(path) = log_path() else { return };
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{}  {}", stamp(SystemTime::now()), line.replace(['\r', '\n'], " | "));
    }
}

/// First thing in `main`: opens the log for this start and makes a crash
/// leave a trace in it. A crash on the main thread before the window is up
/// is a failed start, and is told to the person as one.
pub fn begin() {
    if let Some(path) = log_path() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::metadata(&path).map(|m| m.len() > LOG_LIMIT).unwrap_or(false) {
            let _ = std::fs::rename(&path, path.with_extension("log.old"));
        }
    }
    log(&format!("Marigold {} starting on {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH));
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let on_main = std::thread::current().name() == Some("main");
        log(&format!("crash{}: {info}", if on_main { " on the main thread" } else { "" }));
        if on_main && !WINDOW_UP.load(Ordering::SeqCst) {
            cannot_open(Problem::Other);
        }
        default(info);
    }));
}

/// Whether the part that draws the window is on this computer; the log gets
/// its version, or why there is none.
pub fn webview_ready() -> bool {
    match tauri::webview_version() {
        Ok(version) => {
            log(&format!("web view {version}"));
            true
        }
        Err(err) => {
            log(&format!("no web view: {err}"));
            false
        }
    }
}

/// The window shows its page: the start succeeded.
pub fn window_is_up() {
    if !WINDOW_UP.swap(true, Ordering::SeqCst) {
        log("the window is open");
    }
}

/// What the person is told. Plain words: what happened, what to do, and that
/// the wallet is untouched.
pub fn message(problem: &Problem) -> String {
    match problem {
        Problem::NoWebView => format!(
            "Marigold could not open its window.\n\n\
             This computer is missing a free part from Microsoft called WebView2 Runtime. Marigold needs it to show its screens.\n\n\
             Press OK to get it from Microsoft. Open the file that downloads (MicrosoftEdgeWebview2Setup), wait until it has finished, then start Marigold again.\n\n\
             If nothing opens, type this address into your browser:\n{WEBVIEW2_LINK}\n\n\
             Nothing has happened to your wallet."
        ),
        Problem::Other => {
            let file = log_path().map(|p| p.display().to_string()).unwrap_or_else(|| "(no log file could be written)".to_string());
            format!(
                "Marigold could not open its window.\n\n\
                 Restart the computer and start Marigold again. If the window still does not open, tell us at\n{REPORT_LINK}\n\
                 and attach this file, which says what went wrong:\n\n{file}\n\n\
                 Nothing has happened to your wallet."
            )
        }
    }
}

/// Tells the person the window could not open: a message box on Windows, the
/// terminal elsewhere (a Linux or macOS start from a menu has no terminal, but
/// their web view is part of the system and this path has not been seen there).
pub fn cannot_open(problem: Problem) {
    let text = message(&problem);
    log(match problem {
        Problem::NoWebView => "told the person: WebView2 Runtime is missing",
        Problem::Other => "told the person: the window could not open",
    });
    if std::env::var_os(NO_DIALOG).is_some() {
        return;
    }
    #[cfg(windows)]
    {
        let offer_download = matches!(problem, Problem::NoWebView);
        if windows::message_box(&text, offer_download) && offer_download {
            windows::open_link(WEBVIEW2_LINK);
            log("opened Microsoft's download link");
        }
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
}

/// Seconds since 1970 as `2026-12-11 16:20:01Z`, without a date library.
fn stamp(at: SystemTime) -> String {
    let secs = at.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Days to a calendar date (Howard Hinnant's civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z", rest / 3_600, rest % 3_600 / 60, rest % 60)
}

/// The two Windows calls this needs, declared here so the app takes on no
/// further dependency for a message box.
#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    const MB_OK: u32 = 0x0;
    const MB_OKCANCEL: u32 = 0x1;
    const MB_ICONWARNING: u32 = 0x30;
    const MB_SETFOREGROUND: u32 = 0x1_0000;
    const MB_TOPMOST: u32 = 0x4_0000;
    const IDOK: i32 = 1;
    const SW_SHOWNORMAL: i32 = 1;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(window: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: *mut c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> *mut c_void;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Shows the message; with `cancel`, an OK and a Cancel button. True when OK was pressed.
    pub fn message_box(text: &str, cancel: bool) -> bool {
        let (text, caption) = (wide(text), wide("Marigold"));
        let kind = if cancel { MB_OKCANCEL } else { MB_OK } | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST;
        // SAFETY: both strings are NUL-terminated UTF-16 and outlive the call; no owner window is given.
        unsafe { MessageBoxW(null_mut(), text.as_ptr(), caption.as_ptr(), kind) == IDOK }
    }

    /// Opens an address in the person's browser.
    pub fn open_link(link: &str) {
        let (operation, link) = (wide("open"), wide(link));
        // SAFETY: both strings are NUL-terminated UTF-16 and outlive the call; the other arguments are absent.
        unsafe { ShellExecuteW(null_mut(), operation.as_ptr(), link.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stamps_are_calendar_dates() {
        let at = |secs: u64| stamp(UNIX_EPOCH + Duration::from_secs(secs));
        assert_eq!(at(0), "1970-01-01 00:00:00Z");
        assert_eq!(at(951_782_400), "2000-02-29 00:00:00Z");
        assert_eq!(at(1_797_006_001), "2026-12-11 16:20:01Z");
        assert_eq!(at(1_798_761_599), "2026-12-31 23:59:59Z");
        assert_eq!(at(1_798_761_600), "2027-01-01 00:00:00Z");
    }

    #[test]
    fn the_messages_say_what_to_do() {
        let missing = message(&Problem::NoWebView);
        assert!(missing.contains("WebView2 Runtime") && missing.contains(WEBVIEW2_LINK));
        let other = message(&Problem::Other);
        assert!(other.contains(REPORT_LINK) && other.contains("startup.log"));
        for text in [missing, other] {
            assert!(text.starts_with("Marigold could not open its window."));
            assert!(text.ends_with("Nothing has happened to your wallet."));
        }
    }
}
