#![forbid(unsafe_code)]
//! The `wrenn` command in Windows terminals, packaged as `wrenn.com` next to `wrenn.exe`.
//!
//! Windows decides per program whether it has a console. `wrenn.exe` has none, so that none opens
//! next to the window, and can't print in a terminal. Terminals prefer `.com` over `.exe`, so typing
//! `wrenn` runs this: it answers commands itself, and opens the app for everything else.

use std::process::{Command, Stdio, exit};

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let lossy: Vec<String> = args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if wrenn_cli::should_dispatch_cli(&lossy) {
        exit(wrenn_cli::run(&lossy));
    }
    if let Err(err) = open_app(&args, &lossy) {
        eprintln!("wrenn: failed to open Wrenn: {err}");
        exit(wrenn_cli::EXIT_ERROR);
    }
}

fn open_app(args: &[std::ffi::OsString], lossy: &[String]) -> std::io::Result<()> {
    let app =
        std::env::current_exe()?.with_file_name(format!("wrenn{}", std::env::consts::EXE_SUFFIX));
    let mut command = Command::new(app);
    command.args(args);
    // The app knows its exact version, but can't print it in the terminal.
    if matches!(lossy, [only] if only == "--version" || only == "-V") {
        let output = command.output()?;
        print!("{}", String::from_utf8_lossy(&output.stdout));
        return Ok(());
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}
