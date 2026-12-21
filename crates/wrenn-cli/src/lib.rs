//! Command-line interface for Wrenn's library and playlists.
//!
//! This crate has no Rune, audio, or platform dependencies. It operates directly on Wrenn's
//! SQLite library (`wrenn-core`) so CLI commands start fast and work whether or not the desktop
//! window is open.

#![forbid(unsafe_code)]

mod args;
mod commands;
pub mod control;
mod help;
mod output;

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub use args::{
    CLI_COMMANDS, Command, GlobalOptions, HelpTopic, ParsedCli, SeekSpec, VolumeSpec,
    should_dispatch_cli,
};
pub use commands::resolve_playlist_in;
pub use output::TrackJson;

/// Process exited normally.
pub const EXIT_OK: i32 = 0;
/// Runtime error (not found, ambiguous playlist, I/O, database, cancelled scan).
pub const EXIT_ERROR: i32 = 1;
/// Command-line usage error (unknown flag, missing or invalid argument).
pub const EXIT_USAGE: i32 = 2;
/// Reserved for future control-socket commands when Wrenn is not running.
pub const EXIT_NOT_RUNNING: i32 = 3;

/// Runs the CLI with `args` (excluding `argv[0]`), writing output to standard output/error and
/// returning the process exit code.
pub fn run(args: &[String]) -> i32 {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    run_inner(args, &mut stdout, &mut stderr, &cancel, true)
}

/// Runs the CLI against custom output streams and cancellation flag (primarily for tests).
pub fn run_with_io(
    args: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    cancel: &AtomicBool,
) -> i32 {
    run_inner(args, stdout, stderr, cancel, false)
}

fn run_inner(
    args: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    cancel: &AtomicBool,
    install_ctrlc: bool,
) -> i32 {
    let parsed = match args::parse(args) {
        Ok(parsed) => parsed,
        Err(err) => {
            output::write_error(stderr, &err.message, err.json);
            return EXIT_USAGE;
        }
    };

    if install_ctrlc && parsed.command.supports_cancellation() {
        let flag = Arc::new(AtomicBool::new(false));
        let handler_flag = Arc::clone(&flag);
        // Ignore errors if a handler was already installed in this process.
        let _ = ctrlc::set_handler(move || {
            handler_flag.store(true, Ordering::Relaxed);
        });
        return match commands::execute(&parsed, stdout, stderr, &flag) {
            Ok(()) => EXIT_OK,
            Err(err) => {
                output::write_error(stderr, &err.message, parsed.global.json);
                err.exit_code
            }
        };
    }

    match commands::execute(&parsed, stdout, stderr, cancel) {
        Ok(()) => EXIT_OK,
        Err(err) => {
            output::write_error(stderr, &err.message, parsed.global.json);
            err.exit_code
        }
    }
}
