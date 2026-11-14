//! The dedicated server's log lines (extension `server-log-times`, docs/extensions/server-manager/LOG-TIMES.md).
//!
//! Every line the server prints goes through [`slog!`] (the old `eprintln!`). With the extension off nothing changes: the message is
//! printed to stderr as it was and no file is written. With it on, a line is vanilla 1.6.4's `FileLogger` format, taken at the moment the
//! line is logged, `yyyy-MM-dd HH:mm:ss [INFO] message` in local time: it goes to stderr (vanilla's console handler uses the same formatter)
//! and is appended to `server.log` next to `server.properties` (vanilla's file handler, append mode). The Server Manager reads the prefix
//! back with `mc_settings::logtime::parse_prefix`.
//!
//! The level is not known at the call sites (they were plain `eprintln!`s), so [`level_of`] reads it from the text: failures are
//! `SEVERE`, notes and warnings `WARNING`, everything else `INFO`.

use mc_settings::logtime::{format_line, LogLevel, LogStamp};
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

/// Prints a log line: `eprintln!`, stamped and copied to `server.log` when [`install`] turned the extension on.
#[macro_export]
macro_rules! slog {
    ($($arg:tt)*) => {
        $crate::serverlog::log(::std::format_args!($($arg)*))
    };
}

/// The level of a message: a failure is `SEVERE`; a note, a warning or a lag message is `WARNING`; the rest `INFO`.
pub fn level_of(message: &str) -> LogLevel {
    let l = message.to_ascii_lowercase();
    if l.starts_with("failed ")
        || l.contains(" failed")
        || l.contains("exception")
        || l.contains("panicked")
        || l.contains("could not")
        || l.contains("unable to")
        || l.contains("crash report")
    {
        LogLevel::Severe
    } else if l.starts_with("(note)") || l.starts_with("****") || l.contains("can't keep up") || l.contains("warning") || l.contains("overburdened") {
        LogLevel::Warning
    } else {
        LogLevel::Info
    }
}

/// Where the lines go: stamped or plain, and the file when there is one.
pub struct Logger {
    stamps: bool,
    file: Option<File>,
}

impl Logger {
    /// A logger. `file`: the `server.log` to append to (only used when `stamps` is on; a file that cannot be opened is skipped).
    pub fn new(stamps: bool, file: Option<&Path>) -> Self {
        let file = if stamps { file.and_then(|p| OpenOptions::new().create(true).append(true).open(p).ok()) } else { None };
        Self { stamps, file }
    }

    /// What the console receives for `message` logged at `stamp`.
    pub fn render(&self, stamp: &LogStamp, message: &str) -> String {
        if self.stamps {
            format_line(stamp, level_of(message), message)
        } else {
            message.to_string()
        }
    }

    /// Logs one message taken at `stamp`: the rendered line to `out` and, stamped, to the file.
    pub fn write(&mut self, stamp: &LogStamp, message: &str, out: &mut dyn Write) {
        let line = self.render(stamp, message);
        let _ = writeln!(out, "{line}");
        if let Some(f) = self.file.as_mut() {
            let _ = writeln!(f, "{line}");
        }
    }
}

static LOGGER: Mutex<Option<Logger>> = Mutex::new(None);

/// Turns the log on for this process (`mc_serve`, after it read `server.properties`). Before this, and for every other user of the
/// server code (the integrated server, tests), [`log`] is a plain `eprintln!`.
pub fn install(stamps: bool, file: &Path) {
    *LOGGER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Logger::new(stamps, Some(file)));
}

/// The body of [`slog!`].
pub fn log(args: fmt::Arguments) {
    let done = {
        let mut guard = LOGGER.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_mut().filter(|l| l.stamps) {
            Some(logger) => {
                let message = args.to_string();
                logger.write(&LogStamp::now(), &message, &mut std::io::stderr().lock());
                true
            }
            None => false,
        }
    };
    if !done {
        eprintln!("{args}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_settings::logtime::parse_prefix;

    const T: LogStamp = LogStamp { year: 2026, month: 11, day: 13, hour: 16, minute: 24, second: 5 };

    #[test]
    fn off_is_the_plain_message() {
        let mut l = Logger::new(false, None);
        let mut out = Vec::new();
        l.write(&T, "Done. Listening on 0.0.0.0:25565", &mut out);
        assert_eq!(String::from_utf8(out).unwrap(), "Done. Listening on 0.0.0.0:25565\n");
    }

    #[test]
    fn on_stamps_the_console_and_the_file_with_the_same_line() {
        let dir = std::env::temp_dir().join(format!("serverlog-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.log");
        let _ = std::fs::remove_file(&path);
        let mut l = Logger::new(true, Some(&path));
        let mut out = Vec::new();
        l.write(&T, "Alice [/127.0.0.1:50000] logged in", &mut out);
        l.write(&T, "(note) view-distance=40 is above 32", &mut out);
        drop(l);
        // a second server start appends (vanilla's FileHandler append mode)
        let mut l2 = Logger::new(true, Some(&path));
        l2.write(&T, "Failed to load level.dat: boom", &mut Vec::new());
        drop(l2);
        let console = String::from_utf8(out).unwrap();
        let file = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            console,
            "2026-11-13 16:24:05 [INFO] Alice [/127.0.0.1:50000] logged in\n2026-11-13 16:24:05 [WARNING] (note) view-distance=40 is above 32\n"
        );
        assert_eq!(file, format!("{console}2026-11-13 16:24:05 [SEVERE] Failed to load level.dat: boom\n"));
        // the manager reads every line back
        for line in file.lines() {
            assert!(parse_prefix(line).is_some_and(|(t, _, _)| t == T), "{line}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn off_writes_no_file() {
        let dir = std::env::temp_dir().join(format!("serverlog-off-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.log");
        let mut l = Logger::new(false, Some(&path));
        l.write(&T, "hello", &mut Vec::new());
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_log_file_that_cannot_be_opened_still_logs_to_the_console() {
        let mut l = Logger::new(true, Some(Path::new("/nonexistent-folder-for-the-test/server.log")));
        let mut out = Vec::new();
        l.write(&T, "hello", &mut out);
        assert_eq!(String::from_utf8(out).unwrap(), "2026-11-13 16:24:05 [INFO] hello\n");
    }

    #[test]
    fn levels_come_from_the_text() {
        assert_eq!(level_of("Done. Listening on 0.0.0.0:25565"), LogLevel::Info);
        assert_eq!(level_of("Alice left the game"), LogLevel::Info);
        assert_eq!(level_of("(note) x"), LogLevel::Warning);
        assert_eq!(level_of("**** online-mode"), LogLevel::Warning);
        assert_eq!(level_of("Can't keep up! Did the system time change?"), LogLevel::Warning);
        assert_eq!(level_of("Saving level.dat failed: x"), LogLevel::Severe);
        assert_eq!(level_of("Encountered an unexpected exception: x"), LogLevel::Severe);
    }

    #[test]
    fn the_global_log_without_install_is_the_plain_eprintln() {
        // (no logger installed in this test process: must not panic or stamp)
        crate::slog!("plain {}", 1);
    }
}
