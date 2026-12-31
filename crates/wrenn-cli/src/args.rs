//! Hand-written CLI argument parser and GUI/CLI dispatch rule.

use std::path::PathBuf;

use wrenn_core::{AlbumId, CoverFit, TrackId};

use crate::control::{RepeatMode, ShuffleMode};

/// Top-level command names handled by the CLI instead of the desktop GUI.
pub const CLI_COMMANDS: &[&str] = &[
    "help",
    "search",
    "tracks",
    "albums",
    "artists",
    "playlists",
    "playlist",
    "cover",
    "folders",
    "folder",
    "scan",
    "status",
    "play",
    "pause",
    "toggle",
    "stop",
    "next",
    "prev",
    "seek",
    "volume",
    "shuffle",
    "repeat",
    "queue",
    "open",
    "show",
    "quit",
];

/// Global options accepted before or after any CLI command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlobalOptions {
    /// Emit machine-readable JSON on stdout (and `{"error": "..."}` on stderr).
    pub json: bool,
    /// Explicit `--data-dir` overriding XDG defaults (`<dir>/library.db` and `<dir>/covers`).
    pub data_dir: Option<PathBuf>,
}

/// Specific help page requested via `wrenn help ...` or `--help`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTopic {
    Top,
    Search,
    Tracks,
    Albums,
    Artists,
    Playlists,
    Playlist,
    PlaylistShow,
    PlaylistCreate,
    PlaylistRename,
    PlaylistDelete,
    PlaylistAdd,
    PlaylistRemove,
    PlaylistMove,
    PlaylistImport,
    PlaylistExport,
    Cover,
    CoverSet,
    CoverRemove,
    CoverRestore,
    Folders,
    Folder,
    FolderAdd,
    FolderRemove,
    Scan,
    Status,
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Prev,
    Seek,
    Volume,
    Shuffle,
    Repeat,
    Queue,
    QueueAdd,
    QueueNext,
    QueueRemove,
    QueueClear,
    Open,
    Show,
    Quit,
}

/// Target position for `wrenn seek <pos>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekSpec {
    AbsoluteMs(u64),
    RelativeMs(i64),
}

/// Volume query or adjustment for `wrenn volume [<n>|+n|-n]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeSpec {
    Get,
    Set(u8),
    Delta(i16),
}

/// Parsed CLI command ready for execution.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Help(HelpTopic),
    Search {
        query: String,
        limit: Option<usize>,
    },
    Tracks {
        album_id: Option<AlbumId>,
        artist: Option<String>,
        limit: Option<usize>,
    },
    Albums,
    Artists,
    Playlists,
    PlaylistShow {
        playlist: String,
    },
    PlaylistCreate {
        name: String,
    },
    PlaylistRename {
        playlist: String,
        new_name: String,
    },
    PlaylistDelete {
        playlist: String,
    },
    PlaylistAdd {
        playlist: String,
        track_ids: Vec<TrackId>,
    },
    PlaylistRemove {
        playlist: String,
        /// 1-based position (`>= 1`).
        position: usize,
    },
    PlaylistMove {
        playlist: String,
        /// 1-based source position (`>= 1`).
        from: usize,
        /// 1-based destination position (`>= 1`).
        to: usize,
    },
    PlaylistImport {
        file: PathBuf,
    },
    PlaylistExport {
        playlist: String,
        file: PathBuf,
        force: bool,
    },
    CoverSet {
        track_id: TrackId,
        image: PathBuf,
        fit: CoverFit,
    },
    CoverRemove {
        track_id: TrackId,
    },
    CoverRestore {
        track_id: TrackId,
    },
    Folders,
    FolderAdd {
        dir: PathBuf,
    },
    FolderRemove {
        dir: PathBuf,
    },
    Scan,
    Status,
    Play {
        track_ids: Vec<TrackId>,
        album_id: Option<AlbumId>,
        playlist: Option<String>,
    },
    Pause,
    Toggle,
    Stop,
    Next,
    Prev,
    Seek(SeekSpec),
    Volume(VolumeSpec),
    Shuffle(Option<ShuffleMode>),
    Repeat(Option<RepeatMode>),
    QueueList,
    QueueAdd {
        track_ids: Vec<TrackId>,
    },
    QueueNext {
        track_ids: Vec<TrackId>,
    },
    QueueRemove {
        /// 1-based position (`>= 1`).
        position: usize,
    },
    QueueClear,
    Open {
        args: Vec<String>,
    },
    Show,
    Quit,
}

impl Command {
    /// Returns `true` for long-running scan commands that should hook Ctrl+C cancellation.
    pub fn supports_cancellation(&self) -> bool {
        matches!(self, Self::Scan | Self::FolderAdd { .. })
    }
}

/// Result of parsing `argv[1..]`.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCli {
    pub global: GlobalOptions,
    pub command: Command,
}

/// Usage error returned by [`parse`], carrying whether `--json` was present so errors format
/// consistently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub json: bool,
}

/// Returns `true` when `args` (excluding `argv[0]`) should be handled by `wrenn-cli` instead of
/// launching the Rune desktop application.
///
/// Rule:
/// - Dispatch to the CLI if `--json` appears anywhere before `--`.
/// - Otherwise scan from left to right, skipping `--data-dir <dir>` and `--data-dir=<dir>`.
///   Inspect the first remaining argument:
///   - `--help` or `-h` -> CLI
///   - Any other `-...` flag (including `--`, `--version`, `-V`, and Rune tooling flags such as
///     `--snap`, `--scene`, `--tree`, `--script`, `--size`, `--settle`, `--list-scenes`) -> GUI
///   - A known CLI command name in [`CLI_COMMANDS`] -> CLI
///   - A plain word (no `/`, `\`, `.`, or `://`, and not an existing path) -> CLI (so mistyped
///     commands exit `2` instead of opening a GUI window)
///   - Anything else (bare `wrenn`, file/folder paths, `file://` URLs) -> GUI
pub fn should_dispatch_cli(args: &[String]) -> bool {
    should_dispatch_cli_with_exists(args, |p| std::path::Path::new(p).exists())
}

fn should_dispatch_cli_with_exists(args: &[String], path_exists: impl Fn(&str) -> bool) -> bool {
    if has_json_flag(args) {
        return true;
    }

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg.starts_with("--data-dir=") {
            i += 1;
            continue;
        }
        if arg == "--data-dir" {
            if args
                .get(i + 1)
                .is_some_and(|v| !v.is_empty() && !v.starts_with("--"))
            {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if arg == "--" {
            return false;
        }
        if arg == "--help" || arg == "-h" {
            return true;
        }
        if arg.starts_with('-') {
            return false;
        }
        if CLI_COMMANDS.contains(&arg) {
            return true;
        }
        return is_plain_word(arg) && !path_exists(arg);
    }
    false
}

fn is_plain_word(arg: &str) -> bool {
    !arg.is_empty()
        && !arg.contains('/')
        && !arg.contains('\\')
        && !arg.contains('.')
        && !arg.contains("://")
}

/// Parses CLI arguments (`argv[1..]`) into global options and a [`Command`].
pub fn parse(args: &[String]) -> Result<ParsedCli, ParseError> {
    let json_hint = has_json_flag(args);
    let mut global = GlobalOptions::default();
    let mut idx = 0;

    // Consume leading global options (`--json`, `--data-dir`).
    while idx < args.len() {
        match consume_global_opt(args, &mut idx, &mut global) {
            Ok(true) => continue,
            Ok(false) => break,
            Err(msg) => {
                return Err(ParseError {
                    message: msg,
                    json: json_hint,
                });
            }
        }
    }

    let Some(cmd) = args.get(idx).map(String::as_str) else {
        if global.json || idx > 0 {
            return Err(ParseError {
                message: "missing command (run `wrenn help` for usage)".to_owned(),
                json: global.json || json_hint,
            });
        }
        return Ok(ParsedCli {
            global,
            command: Command::Help(HelpTopic::Top),
        });
    };
    idx += 1;
    let rest = &args[idx..];

    let res = match cmd {
        "--help" | "-h" => Ok(Command::Help(HelpTopic::Top)),
        "help" => parse_help(rest, &mut global),
        "search" => parse_search(rest, &mut global),
        "tracks" => parse_tracks(rest, &mut global),
        "albums" => parse_no_args(rest, &mut global, HelpTopic::Albums, Command::Albums),
        "artists" => parse_no_args(rest, &mut global, HelpTopic::Artists, Command::Artists),
        "playlists" => parse_no_args(rest, &mut global, HelpTopic::Playlists, Command::Playlists),
        "playlist" => parse_playlist(rest, &mut global),
        "cover" => parse_cover(rest, &mut global),
        "folders" => parse_no_args(rest, &mut global, HelpTopic::Folders, Command::Folders),
        "folder" => parse_folder(rest, &mut global),
        "scan" => parse_no_args(rest, &mut global, HelpTopic::Scan, Command::Scan),
        "status" => parse_no_args(rest, &mut global, HelpTopic::Status, Command::Status),
        "play" => parse_play(rest, &mut global),
        "pause" => parse_no_args(rest, &mut global, HelpTopic::Pause, Command::Pause),
        "toggle" => parse_no_args(rest, &mut global, HelpTopic::Toggle, Command::Toggle),
        "stop" => parse_no_args(rest, &mut global, HelpTopic::Stop, Command::Stop),
        "next" => parse_no_args(rest, &mut global, HelpTopic::Next, Command::Next),
        "prev" => parse_no_args(rest, &mut global, HelpTopic::Prev, Command::Prev),
        "seek" => parse_seek(rest, &mut global),
        "volume" => parse_volume(rest, &mut global),
        "shuffle" => parse_shuffle(rest, &mut global),
        "repeat" => parse_repeat(rest, &mut global),
        "queue" => parse_queue(rest, &mut global),
        "open" => parse_open(rest, &mut global),
        "show" => parse_no_args(rest, &mut global, HelpTopic::Show, Command::Show),
        "quit" => parse_no_args(rest, &mut global, HelpTopic::Quit, Command::Quit),
        other => Err(format!(
            "unknown command: {other} (run `wrenn help` for usage)"
        )),
    };

    match res {
        Ok(command) => Ok(ParsedCli { global, command }),
        Err(message) => Err(ParseError {
            message,
            json: global.json || json_hint,
        }),
    }
}

fn has_json_flag(args: &[String]) -> bool {
    for arg in args {
        if arg == "--" {
            break;
        }
        if arg == "--json" {
            return true;
        }
    }
    false
}

/// Consumes `--json`, `--data-dir <dir>`, or `--data-dir=<dir>` at `args[*idx]`.
fn consume_global_opt(
    args: &[String],
    idx: &mut usize,
    global: &mut GlobalOptions,
) -> Result<bool, String> {
    let arg = args[*idx].as_str();
    if arg == "--json" {
        global.json = true;
        *idx += 1;
        return Ok(true);
    }
    if arg == "--data-dir" {
        let val = args
            .get(*idx + 1)
            .filter(|v| !v.is_empty() && !v.starts_with("--"))
            .ok_or_else(|| "missing directory value for --data-dir".to_owned())?;
        if global.data_dir.is_none() {
            global.data_dir = Some(PathBuf::from(val));
        }
        *idx += 2;
        return Ok(true);
    }
    if let Some(rest) = arg.strip_prefix("--data-dir=") {
        if rest.is_empty() || rest.starts_with("--") {
            return Err("missing directory value for --data-dir".to_owned());
        }
        if global.data_dir.is_none() {
            global.data_dir = Some(PathBuf::from(rest));
        }
        *idx += 1;
        return Ok(true);
    }
    Ok(false)
}

fn is_help_flag(arg: &str) -> bool {
    arg == "--help" || arg == "-h"
}

fn parse_help(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let mut words = Vec::new();
    let mut idx = 0;
    let mut after_dd = false;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if !after_dd {
            if arg == "--" {
                after_dd = true;
                idx += 1;
                continue;
            }
            if is_help_flag(arg) {
                return Ok(Command::Help(HelpTopic::Top));
            }
            if consume_global_opt(args, &mut idx, global)? {
                continue;
            }
            if arg.starts_with('-') {
                return Err(format!("unknown option: {arg}"));
            }
        }
        words.push(arg);
        idx += 1;
    }

    let topic = match words.as_slice() {
        [] | ["help"] => HelpTopic::Top,
        ["search"] => HelpTopic::Search,
        ["tracks"] => HelpTopic::Tracks,
        ["albums"] => HelpTopic::Albums,
        ["artists"] => HelpTopic::Artists,
        ["playlists"] => HelpTopic::Playlists,
        ["playlist"] => HelpTopic::Playlist,
        ["playlist", "show"] => HelpTopic::PlaylistShow,
        ["playlist", "create"] => HelpTopic::PlaylistCreate,
        ["playlist", "rename"] => HelpTopic::PlaylistRename,
        ["playlist", "delete"] => HelpTopic::PlaylistDelete,
        ["playlist", "add"] => HelpTopic::PlaylistAdd,
        ["playlist", "remove"] => HelpTopic::PlaylistRemove,
        ["playlist", "move"] => HelpTopic::PlaylistMove,
        ["playlist", "import"] => HelpTopic::PlaylistImport,
        ["playlist", "export"] => HelpTopic::PlaylistExport,
        ["cover"] => HelpTopic::Cover,
        ["cover", "set"] => HelpTopic::CoverSet,
        ["cover", "remove"] => HelpTopic::CoverRemove,
        ["cover", "restore"] => HelpTopic::CoverRestore,
        ["folders"] => HelpTopic::Folders,
        ["folder"] => HelpTopic::Folder,
        ["folder", "add"] => HelpTopic::FolderAdd,
        ["folder", "remove"] => HelpTopic::FolderRemove,
        ["scan"] => HelpTopic::Scan,
        ["status"] => HelpTopic::Status,
        ["play"] => HelpTopic::Play,
        ["pause"] => HelpTopic::Pause,
        ["toggle"] => HelpTopic::Toggle,
        ["stop"] => HelpTopic::Stop,
        ["next"] => HelpTopic::Next,
        ["prev"] => HelpTopic::Prev,
        ["seek"] => HelpTopic::Seek,
        ["volume"] => HelpTopic::Volume,
        ["shuffle"] => HelpTopic::Shuffle,
        ["repeat"] => HelpTopic::Repeat,
        ["queue"] => HelpTopic::Queue,
        ["queue", "add"] => HelpTopic::QueueAdd,
        ["queue", "next"] => HelpTopic::QueueNext,
        ["queue", "remove"] => HelpTopic::QueueRemove,
        ["queue", "clear"] => HelpTopic::QueueClear,
        ["open"] => HelpTopic::Open,
        ["show"] => HelpTopic::Show,
        ["quit"] => HelpTopic::Quit,
        _ => {
            return Err(format!(
                "unknown help topic: {} (run `wrenn help` for usage)",
                words.join(" ")
            ));
        }
    };
    Ok(Command::Help(topic))
}

fn parse_no_args(
    args: &[String],
    global: &mut GlobalOptions,
    topic: HelpTopic,
    cmd: Command,
) -> Result<Command, String> {
    let mut idx = 0;
    let mut after_dd = false;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if !after_dd {
            if arg == "--" {
                after_dd = true;
                idx += 1;
                continue;
            }
            if is_help_flag(arg) {
                return Ok(Command::Help(topic));
            }
            if consume_global_opt(args, &mut idx, global)? {
                continue;
            }
            if arg.starts_with('-') {
                return Err(format!("unknown option: {arg}"));
            }
        }
        return Err(format!("unexpected argument: {arg}"));
    }
    Ok(cmd)
}

fn parse_search(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let mut limit = None;
    let mut words = Vec::new();
    let mut idx = 0;
    let mut after_dd = false;

    while idx < args.len() {
        let arg = args[idx].as_str();
        if !after_dd {
            if arg == "--" {
                after_dd = true;
                idx += 1;
                continue;
            }
            if is_help_flag(arg) {
                return Ok(Command::Help(HelpTopic::Search));
            }
            if consume_global_opt(args, &mut idx, global)? {
                continue;
            }
            if let Some(val) = consume_opt_value(args, &mut idx, "--limit")? {
                limit = Some(parse_usize(&val, "--limit")?);
                continue;
            }
            if arg.starts_with('-') {
                return Err(format!("unknown option: {arg}"));
            }
        }
        words.push(arg);
        idx += 1;
    }

    let query = words.join(" ");
    if query.trim().is_empty() {
        return Err(
            "missing required argument: <query> (usage: wrenn search <query> [--limit N])"
                .to_owned(),
        );
    }
    Ok(Command::Search { query, limit })
}

fn parse_tracks(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let mut album_id = None;
    let mut artist = None;
    let mut limit = None;
    let mut idx = 0;
    let mut after_dd = false;

    while idx < args.len() {
        let arg = args[idx].as_str();
        if !after_dd {
            if arg == "--" {
                after_dd = true;
                idx += 1;
                continue;
            }
            if is_help_flag(arg) {
                return Ok(Command::Help(HelpTopic::Tracks));
            }
            if consume_global_opt(args, &mut idx, global)? {
                continue;
            }
            if let Some(val) = consume_opt_value(args, &mut idx, "--album")? {
                let id = parse_i64(&val, "--album")?;
                album_id = Some(AlbumId(id));
                continue;
            }
            if let Some(val) = consume_opt_value(args, &mut idx, "--artist")? {
                artist = Some(val);
                continue;
            }
            if let Some(val) = consume_opt_value(args, &mut idx, "--limit")? {
                limit = Some(parse_usize(&val, "--limit")?);
                continue;
            }
            if arg.starts_with('-') {
                return Err(format!("unknown option: {arg}"));
            }
        }
        return Err(format!("unexpected argument: {arg}"));
    }

    Ok(Command::Tracks {
        album_id,
        artist,
        limit,
    })
}

fn parse_cover(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let mut idx = 0;
    while idx < args.len() {
        if is_help_flag(&args[idx]) {
            return Ok(Command::Help(HelpTopic::Cover));
        }
        if !consume_global_opt(args, &mut idx, global)? {
            break;
        }
    }
    let Some(sub) = args.get(idx).map(String::as_str) else {
        return Err("missing cover subcommand (expected: set, remove, restore)".to_owned());
    };
    let rest = &args[idx + 1..];

    match sub {
        "set" => parse_cover_set(rest, global),
        "remove" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::CoverRemove)? else {
                return Ok(Command::Help(HelpTopic::CoverRemove));
            };
            let [track] = exact_args(pos, "wrenn cover remove <track-id>")?;
            Ok(Command::CoverRemove {
                track_id: TrackId(parse_i64(&track, "<track-id>")?),
            })
        }
        "restore" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::CoverRestore)? else {
                return Ok(Command::Help(HelpTopic::CoverRestore));
            };
            let [track] = exact_args(pos, "wrenn cover restore <track-id>")?;
            Ok(Command::CoverRestore {
                track_id: TrackId(parse_i64(&track, "<track-id>")?),
            })
        }
        other => Err(format!(
            "unknown cover subcommand: {other} (expected: set, remove, restore)"
        )),
    }
}

fn parse_cover_set(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let mut fit = CoverFit::CENTERED;
    let mut pos = Vec::new();
    let mut idx = 0;
    let mut after_dd = false;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if !after_dd {
            if arg == "--" {
                after_dd = true;
                idx += 1;
                continue;
            }
            if is_help_flag(arg) {
                return Ok(Command::Help(HelpTopic::CoverSet));
            }
            if consume_global_opt(args, &mut idx, global)? {
                continue;
            }
            if let Some(val) = consume_opt_value(args, &mut idx, "--fit")? {
                fit = match val.as_str() {
                    "crop" => CoverFit::CENTERED,
                    "whole" => CoverFit::Whole,
                    _ => {
                        return Err(format!(
                            "invalid value for --fit: {val} (expected: crop, whole)"
                        ));
                    }
                };
                continue;
            }
            if arg.starts_with('-') {
                return Err(format!("unknown option: {arg}"));
            }
        }
        pos.push(arg.to_owned());
        idx += 1;
    }
    let [track, image] = exact_args(pos, "wrenn cover set <track-id> <image> [--fit crop|whole]")?;
    Ok(Command::CoverSet {
        track_id: TrackId(parse_i64(&track, "<track-id>")?),
        image: PathBuf::from(image),
        fit,
    })
}

fn parse_playlist(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let mut idx = 0;
    while idx < args.len() {
        if is_help_flag(&args[idx]) {
            return Ok(Command::Help(HelpTopic::Playlist));
        }
        if consume_global_opt(args, &mut idx, global)? {
            continue;
        }
        break;
    }

    let Some(sub) = args.get(idx).map(String::as_str) else {
        return Err(
            "missing playlist subcommand (expected: show, create, rename, delete, add, remove, move, import, export)"
                .to_owned(),
        );
    };
    idx += 1;
    let rest = &args[idx..];

    match sub {
        "show" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::PlaylistShow)? else {
                return Ok(Command::Help(HelpTopic::PlaylistShow));
            };
            let [playlist] = exact_args(pos, "wrenn playlist show <playlist>")?;
            Ok(Command::PlaylistShow { playlist })
        }
        "create" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::PlaylistCreate)? else {
                return Ok(Command::Help(HelpTopic::PlaylistCreate));
            };
            let [name] = exact_args(pos, "wrenn playlist create <name>")?;
            let name = validate_playlist_name(&name)?;
            Ok(Command::PlaylistCreate { name })
        }
        "rename" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::PlaylistRename)? else {
                return Ok(Command::Help(HelpTopic::PlaylistRename));
            };
            let [playlist, new_name] =
                exact_args(pos, "wrenn playlist rename <playlist> <new-name>")?;
            let new_name = validate_playlist_name(&new_name)?;
            Ok(Command::PlaylistRename { playlist, new_name })
        }
        "delete" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::PlaylistDelete)? else {
                return Ok(Command::Help(HelpTopic::PlaylistDelete));
            };
            let [playlist] = exact_args(pos, "wrenn playlist delete <playlist>")?;
            Ok(Command::PlaylistDelete { playlist })
        }
        "add" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::PlaylistAdd)? else {
                return Ok(Command::Help(HelpTopic::PlaylistAdd));
            };
            if pos.len() < 2 {
                return Err("usage: wrenn playlist add <playlist> <track-id>...".to_owned());
            }
            let mut iter = pos.into_iter();
            let playlist = iter.next().unwrap_or_default();
            let mut track_ids = Vec::new();
            for raw in iter {
                let id = parse_i64(&raw, "<track-id>")?;
                track_ids.push(TrackId(id));
            }
            Ok(Command::PlaylistAdd {
                playlist,
                track_ids,
            })
        }
        "remove" => {
            let Some(pos) = collect_positionals_allow_neg(rest, global, HelpTopic::PlaylistRemove)?
            else {
                return Ok(Command::Help(HelpTopic::PlaylistRemove));
            };
            let [playlist, raw_pos] =
                exact_args(pos, "wrenn playlist remove <playlist> <position>")?;
            let position = parse_one_based_pos(&raw_pos, "<position>")?;
            Ok(Command::PlaylistRemove { playlist, position })
        }
        "move" => {
            let Some(pos) = collect_positionals_allow_neg(rest, global, HelpTopic::PlaylistMove)?
            else {
                return Ok(Command::Help(HelpTopic::PlaylistMove));
            };
            let [playlist, raw_from, raw_to] =
                exact_args(pos, "wrenn playlist move <playlist> <from> <to>")?;
            let from = parse_one_based_pos(&raw_from, "<from>")?;
            let to = parse_one_based_pos(&raw_to, "<to>")?;
            Ok(Command::PlaylistMove { playlist, from, to })
        }
        "import" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::PlaylistImport)? else {
                return Ok(Command::Help(HelpTopic::PlaylistImport));
            };
            let [file] = exact_args(pos, "wrenn playlist import <file>")?;
            Ok(Command::PlaylistImport {
                file: PathBuf::from(file),
            })
        }
        "export" => {
            let mut force = false;
            let mut pos = Vec::new();
            let mut i = 0;
            let mut after_dd = false;
            while i < rest.len() {
                let arg = rest[i].as_str();
                if !after_dd {
                    if arg == "--" {
                        after_dd = true;
                        i += 1;
                        continue;
                    }
                    if is_help_flag(arg) {
                        return Ok(Command::Help(HelpTopic::PlaylistExport));
                    }
                    if consume_global_opt(rest, &mut i, global)? {
                        continue;
                    }
                    if arg == "--force" {
                        force = true;
                        i += 1;
                        continue;
                    }
                    if arg.starts_with('-') {
                        return Err(format!("unknown option: {arg}"));
                    }
                }
                pos.push(arg.to_owned());
                i += 1;
            }
            let [playlist, file] =
                exact_args(pos, "wrenn playlist export <playlist> <file> [--force]")?;
            let file_path = PathBuf::from(file);
            validate_export_extension(&file_path)?;
            Ok(Command::PlaylistExport {
                playlist,
                file: file_path,
                force,
            })
        }
        other => Err(format!(
            "unknown playlist subcommand: {other} (run `wrenn playlist --help` for usage)"
        )),
    }
}

fn parse_folder(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let mut idx = 0;
    while idx < args.len() {
        if is_help_flag(&args[idx]) {
            return Ok(Command::Help(HelpTopic::Folder));
        }
        if consume_global_opt(args, &mut idx, global)? {
            continue;
        }
        break;
    }

    let Some(sub) = args.get(idx).map(String::as_str) else {
        return Err("missing folder subcommand (expected: add, remove)".to_owned());
    };
    idx += 1;
    let rest = &args[idx..];

    match sub {
        "add" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::FolderAdd)? else {
                return Ok(Command::Help(HelpTopic::FolderAdd));
            };
            let [dir] = exact_args(pos, "wrenn folder add <dir>")?;
            Ok(Command::FolderAdd {
                dir: PathBuf::from(dir),
            })
        }
        "remove" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::FolderRemove)? else {
                return Ok(Command::Help(HelpTopic::FolderRemove));
            };
            let [dir] = exact_args(pos, "wrenn folder remove <dir>")?;
            Ok(Command::FolderRemove {
                dir: PathBuf::from(dir),
            })
        }
        other => Err(format!(
            "unknown folder subcommand: {other} (run `wrenn folder --help` for usage)"
        )),
    }
}

fn parse_play(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let mut album_id = None;
    let mut playlist = None;
    let mut track_ids = Vec::new();
    let mut idx = 0;
    let mut after_dd = false;

    while idx < args.len() {
        let arg = args[idx].as_str();
        if !after_dd {
            if arg == "--" {
                after_dd = true;
                idx += 1;
                continue;
            }
            if is_help_flag(arg) {
                return Ok(Command::Help(HelpTopic::Play));
            }
            if consume_global_opt(args, &mut idx, global)? {
                continue;
            }
            if let Some(val) = consume_opt_value(args, &mut idx, "--album")? {
                album_id = Some(AlbumId(parse_i64(&val, "--album")?));
                continue;
            }
            if let Some(val) = consume_opt_value(args, &mut idx, "--playlist")? {
                if val.trim().is_empty() {
                    return Err("--playlist value cannot be empty".to_owned());
                }
                playlist = Some(val);
                continue;
            }
            if arg.starts_with('-') {
                return Err(format!("unknown option: {arg}"));
            }
        }
        track_ids.push(TrackId(parse_i64(arg, "<track-id>")?));
        idx += 1;
    }

    let modes = usize::from(album_id.is_some())
        + usize::from(playlist.is_some())
        + usize::from(!track_ids.is_empty());
    if modes > 1 {
        return Err("cannot combine --album, --playlist, and track IDs".to_owned());
    }

    Ok(Command::Play {
        track_ids,
        album_id,
        playlist,
    })
}

fn parse_seek(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let Some(pos) = collect_positionals_allow_neg(args, global, HelpTopic::Seek)? else {
        return Ok(Command::Help(HelpTopic::Seek));
    };
    let [raw] = exact_args(pos, "wrenn seek <pos> (e.g. 90, 1:30, +10, -10)")?;
    Ok(Command::Seek(parse_seek_spec(&raw)?))
}

fn parse_seek_spec(raw: &str) -> Result<SeekSpec, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("seek position cannot be empty".to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix('+') {
        let ms = parse_time_ms(rest, raw)?;
        let delta = i64::try_from(ms).map_err(|_| format!("seek offset too large: {raw:?}"))?;
        return Ok(SeekSpec::RelativeMs(delta));
    }
    if let Some(rest) = trimmed.strip_prefix('-') {
        let ms = parse_time_ms(rest, raw)?;
        let delta = i64::try_from(ms).map_err(|_| format!("seek offset too large: {raw:?}"))?;
        return Ok(SeekSpec::RelativeMs(-delta));
    }
    Ok(SeekSpec::AbsoluteMs(parse_time_ms(trimmed, raw)?))
}

fn parse_time_ms(spec: &str, original: &str) -> Result<u64, String> {
    if spec.is_empty() || spec.starts_with('+') || spec.starts_with('-') {
        return Err(format!(
            "invalid seek position: {original:?} (expected seconds like 90, m:ss like 1:30, or +10 / -10)"
        ));
    }
    let parts: Vec<&str> = spec.split(':').collect();
    let secs: u64 = match parts.as_slice() {
        [s] => s.parse::<u64>().map_err(|_| {
            format!("invalid seek position: {original:?} (expected seconds, m:ss, or +N / -N)")
        })?,
        [m, s] => {
            let mins = m
                .parse::<u64>()
                .map_err(|_| format!("invalid seek position: {original:?} (expected m:ss)"))?;
            let sec = s
                .parse::<u64>()
                .map_err(|_| format!("invalid seek position: {original:?} (expected m:ss)"))?;
            if sec >= 60 {
                return Err(format!(
                    "invalid seek position: {original:?} (seconds must be 00..59 in m:ss)"
                ));
            }
            mins.checked_mul(60)
                .and_then(|v| v.checked_add(sec))
                .ok_or_else(|| format!("seek position too large: {original:?}"))?
        }
        [h, m, s] => {
            let hrs = h
                .parse::<u64>()
                .map_err(|_| format!("invalid seek position: {original:?} (expected h:mm:ss)"))?;
            let mins = m
                .parse::<u64>()
                .map_err(|_| format!("invalid seek position: {original:?} (expected h:mm:ss)"))?;
            let sec = s
                .parse::<u64>()
                .map_err(|_| format!("invalid seek position: {original:?} (expected h:mm:ss)"))?;
            if mins >= 60 || sec >= 60 {
                return Err(format!(
                    "invalid seek position: {original:?} (minutes and seconds must be 00..59)"
                ));
            }
            hrs.checked_mul(3600)
                .and_then(|v| v.checked_add(mins * 60))
                .and_then(|v| v.checked_add(sec))
                .ok_or_else(|| format!("seek position too large: {original:?}"))?
        }
        _ => {
            return Err(format!(
                "invalid seek position: {original:?} (expected seconds, m:ss, or +N / -N)"
            ));
        }
    };
    secs.checked_mul(1_000)
        .ok_or_else(|| format!("seek position too large: {original:?}"))
}

fn parse_volume(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let Some(pos) = collect_positionals_allow_neg(args, global, HelpTopic::Volume)? else {
        return Ok(Command::Help(HelpTopic::Volume));
    };
    match pos.as_slice() {
        [] => Ok(Command::Volume(VolumeSpec::Get)),
        [raw] => {
            let trimmed = raw.trim();
            if let Some(rest) = trimmed.strip_prefix('+') {
                let n = rest.parse::<u16>().map_err(|_| {
                    format!("invalid volume adjustment: {raw:?} (expected 0-100, +N, or -N)")
                })?;
                let delta = i16::try_from(n.min(100)).unwrap_or(100);
                return Ok(Command::Volume(VolumeSpec::Delta(delta)));
            }
            if let Some(rest) = trimmed.strip_prefix('-') {
                let n = rest.parse::<u16>().map_err(|_| {
                    format!("invalid volume adjustment: {raw:?} (expected 0-100, +N, or -N)")
                })?;
                let delta = -i16::try_from(n.min(100)).unwrap_or(100);
                return Ok(Command::Volume(VolumeSpec::Delta(delta)));
            }
            let val = trimmed
                .parse::<u16>()
                .map_err(|_| format!("invalid volume: {raw:?} (expected 0-100, +N, or -N)"))?;
            if val > 100 {
                return Err(format!("volume must be between 0 and 100 (got {val})"));
            }
            Ok(Command::Volume(VolumeSpec::Set(val as u8)))
        }
        _ => Err("usage: wrenn volume [<n>|+n|-n]".to_owned()),
    }
}

fn parse_shuffle(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let Some(pos) = collect_positionals(args, global, HelpTopic::Shuffle)? else {
        return Ok(Command::Help(HelpTopic::Shuffle));
    };
    match pos.as_slice() {
        [] => Ok(Command::Shuffle(None)),
        [raw] => match raw.to_ascii_lowercase().as_str() {
            "on" => Ok(Command::Shuffle(Some(ShuffleMode::On))),
            "off" => Ok(Command::Shuffle(Some(ShuffleMode::Off))),
            "toggle" => Ok(Command::Shuffle(Some(ShuffleMode::Toggle))),
            _ => Err(format!(
                "invalid shuffle mode: {raw:?} (expected: on, off, toggle)"
            )),
        },
        _ => Err("usage: wrenn shuffle [on|off|toggle]".to_owned()),
    }
}

fn parse_repeat(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let Some(pos) = collect_positionals(args, global, HelpTopic::Repeat)? else {
        return Ok(Command::Help(HelpTopic::Repeat));
    };
    match pos.as_slice() {
        [] => Ok(Command::Repeat(None)),
        [raw] => match raw.to_ascii_lowercase().as_str() {
            "off" => Ok(Command::Repeat(Some(RepeatMode::Off))),
            "all" => Ok(Command::Repeat(Some(RepeatMode::All))),
            "one" => Ok(Command::Repeat(Some(RepeatMode::One))),
            _ => Err(format!(
                "invalid repeat mode: {raw:?} (expected: off, all, one)"
            )),
        },
        _ => Err("usage: wrenn repeat [off|all|one]".to_owned()),
    }
}

fn parse_queue(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let mut idx = 0;
    while idx < args.len() {
        if is_help_flag(&args[idx]) {
            return Ok(Command::Help(HelpTopic::Queue));
        }
        if consume_global_opt(args, &mut idx, global)? {
            continue;
        }
        break;
    }

    let Some(sub) = args.get(idx).map(String::as_str) else {
        return Ok(Command::QueueList);
    };
    if sub.starts_with('-') {
        return Err(format!("unknown option: {sub}"));
    }
    idx += 1;
    let rest = &args[idx..];

    match sub {
        "add" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::QueueAdd)? else {
                return Ok(Command::Help(HelpTopic::QueueAdd));
            };
            if pos.is_empty() {
                return Err("usage: wrenn queue add <track-id>...".to_owned());
            }
            let mut track_ids = Vec::with_capacity(pos.len());
            for raw in pos {
                track_ids.push(TrackId(parse_i64(&raw, "<track-id>")?));
            }
            Ok(Command::QueueAdd { track_ids })
        }
        "next" => {
            let Some(pos) = collect_positionals(rest, global, HelpTopic::QueueNext)? else {
                return Ok(Command::Help(HelpTopic::QueueNext));
            };
            if pos.is_empty() {
                return Err("usage: wrenn queue next <track-id>...".to_owned());
            }
            let mut track_ids = Vec::with_capacity(pos.len());
            for raw in pos {
                track_ids.push(TrackId(parse_i64(&raw, "<track-id>")?));
            }
            Ok(Command::QueueNext { track_ids })
        }
        "remove" => {
            let Some(pos) = collect_positionals_allow_neg(rest, global, HelpTopic::QueueRemove)?
            else {
                return Ok(Command::Help(HelpTopic::QueueRemove));
            };
            let [raw_pos] = exact_args(pos, "wrenn queue remove <position>")?;
            let position = parse_one_based_pos(&raw_pos, "<position>")?;
            Ok(Command::QueueRemove { position })
        }
        "clear" => parse_no_args(rest, global, HelpTopic::QueueClear, Command::QueueClear),
        other => Err(format!(
            "unknown queue subcommand: {other} (expected: add, next, remove, clear)"
        )),
    }
}

fn parse_open(args: &[String], global: &mut GlobalOptions) -> Result<Command, String> {
    let Some(pos) = collect_positionals(args, global, HelpTopic::Open)? else {
        return Ok(Command::Help(HelpTopic::Open));
    };
    if pos.is_empty() {
        return Err("usage: wrenn open <path-or-file-url>...".to_owned());
    }
    Ok(Command::Open { args: pos })
}

/// Collects positional arguments while handling global flags and `--help`/`-h`.
/// Returns `Ok(None)` when `--help`/`-h` was encountered.
fn collect_positionals(
    args: &[String],
    global: &mut GlobalOptions,
    topic: HelpTopic,
) -> Result<Option<Vec<String>>, String> {
    collect_positionals_inner(args, global, topic, false)
}

/// Same as [`collect_positionals`], but treats negative numbers (`-1`, `-10`, etc.) as positional
/// values rather than unknown options so position/seek/volume parsers can validate them directly.
fn collect_positionals_allow_neg(
    args: &[String],
    global: &mut GlobalOptions,
    topic: HelpTopic,
) -> Result<Option<Vec<String>>, String> {
    collect_positionals_inner(args, global, topic, true)
}

fn collect_positionals_inner(
    args: &[String],
    global: &mut GlobalOptions,
    _topic: HelpTopic,
    allow_negative_numbers: bool,
) -> Result<Option<Vec<String>>, String> {
    let mut pos = Vec::new();
    let mut idx = 0;
    let mut after_dd = false;

    while idx < args.len() {
        let arg = args[idx].as_str();
        if !after_dd {
            if arg == "--" {
                after_dd = true;
                idx += 1;
                continue;
            }
            if is_help_flag(arg) {
                return Ok(None);
            }
            if consume_global_opt(args, &mut idx, global)? {
                continue;
            }
            if arg.starts_with('-') && !(allow_negative_numbers && is_negative_number_arg(arg)) {
                return Err(format!("unknown option: {arg}"));
            }
        }
        pos.push(arg.to_owned());
        idx += 1;
    }
    Ok(Some(pos))
}

fn is_negative_number_arg(arg: &str) -> bool {
    arg.starts_with('-') && arg.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
}

fn validate_export_extension(path: &std::path::Path) -> Result<(), String> {
    let valid = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        e.eq_ignore_ascii_case("wrenn")
            || e.eq_ignore_ascii_case("m3u")
            || e.eq_ignore_ascii_case("m3u8")
    });
    if !valid {
        return Err(
            "unsupported export file extension (expected .wrenn, .m3u, or .m3u8)".to_owned(),
        );
    }
    Ok(())
}

fn exact_args<const N: usize>(pos: Vec<String>, usage: &str) -> Result<[String; N], String> {
    pos.try_into().map_err(|_| format!("usage: {usage}"))
}

fn consume_opt_value(
    args: &[String],
    idx: &mut usize,
    name: &str,
) -> Result<Option<String>, String> {
    let arg = args[*idx].as_str();
    if arg == name {
        let val = args
            .get(*idx + 1)
            .ok_or_else(|| format!("missing value for {name}"))?;
        *idx += 2;
        return Ok(Some(val.clone()));
    }
    if let Some(rest) = arg.strip_prefix(name).and_then(|s| s.strip_prefix('=')) {
        *idx += 1;
        return Ok(Some(rest.to_owned()));
    }
    Ok(None)
}

fn parse_usize(raw: &str, label: &str) -> Result<usize, String> {
    raw.parse::<usize>().map_err(|_| {
        format!("invalid value for {label}: {raw:?} (expected a non-negative integer)")
    })
}

fn parse_i64(raw: &str, label: &str) -> Result<i64, String> {
    raw.parse::<i64>()
        .map_err(|_| format!("invalid value for {label}: {raw:?} (expected an integer)"))
}

fn parse_one_based_pos(raw: &str, label: &str) -> Result<usize, String> {
    if let Ok(signed) = raw.parse::<i64>() {
        if signed <= 0 {
            return Err(format!(
                "{label} must be 1 or greater (positions are 1-based)"
            ));
        }
        return usize::try_from(signed).map_err(|_| {
            format!("invalid value for {label}: {raw:?} (expected a 1-based positive integer)")
        });
    }
    let n = raw.parse::<usize>().map_err(|_| {
        format!("invalid value for {label}: {raw:?} (expected a 1-based positive integer)")
    })?;
    if n == 0 {
        return Err(format!(
            "{label} must be 1 or greater (positions are 1-based)"
        ));
    }
    Ok(n)
}

fn validate_playlist_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("playlist name cannot be empty".to_owned());
    }
    Ok(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn dispatch_rule_routes_cli_commands_and_keeps_gui_args_untouched() {
        // GUI invocations
        assert!(!should_dispatch_cli(&s(&[])));
        assert!(!should_dispatch_cli(&s(&["song.flac"])));
        assert!(!should_dispatch_cli(&s(&["./search"])));
        assert!(!should_dispatch_cli(&s(&["some/folder"])));
        assert!(!should_dispatch_cli(&s(&["list.wrenn"])));
        assert!(!should_dispatch_cli(&s(&["file:///home/user/song.flac"])));
        assert!(!should_dispatch_cli(&s(&["--version"])));
        assert!(!should_dispatch_cli(&s(&["-V"])));
        assert!(!should_dispatch_cli(&s(&["--data-dir", "/tmp/x"])));
        assert!(!should_dispatch_cli(&s(&["--data-dir=/tmp/x"])));
        assert!(!should_dispatch_cli(&s(&["--data-dir", "search"])));
        assert!(!should_dispatch_cli(&s(&[
            "--snap",
            "tmp/x.png",
            "--scene",
            "search"
        ])));
        assert!(!should_dispatch_cli(&s(&[
            "--scene",
            "albums",
            "--snap",
            "tmp/x.png"
        ])));
        assert!(!should_dispatch_cli(&s(&[
            "--tree",
            "tmp/tree.json",
            "--scene",
            "playlists"
        ])));
        assert!(!should_dispatch_cli(&s(&["--list-scenes"])));
        assert!(!should_dispatch_cli(&s(&["--scene", "search"])));
        assert!(!should_dispatch_cli(&s(&["--size", "900x600"])));
        assert!(!should_dispatch_cli(&s(&["--script", "f.json"])));
        assert!(!should_dispatch_cli(&s(&[
            "--data-dir",
            "/tmp/x",
            "song.flac"
        ])));
        assert!(!should_dispatch_cli(&s(&[
            "--data-dir",
            "/tmp/x",
            "--snap",
            "tmp/x.png",
            "--settle"
        ])));
        assert!(!should_dispatch_cli(&s(&["--", "search"])));
        assert!(!should_dispatch_cli(&s(&["--", "--json"])));
        // An existing plain-word path stays on the GUI path.
        assert!(!should_dispatch_cli_with_exists(&s(&["Music"]), |p| p == "Music"));
        // A known CLI command still dispatches to CLI even if a same-named path exists.
        assert!(should_dispatch_cli_with_exists(&s(&["search"]), |p| p == "search"));

        // CLI invocations (including `--json` and mistyped plain-word commands)
        assert!(should_dispatch_cli(&s(&["help"])));
        assert!(should_dispatch_cli(&s(&["--help"])));
        assert!(should_dispatch_cli(&s(&["-h"])));
        assert!(should_dispatch_cli(&s(&["--json"])));
        assert!(should_dispatch_cli(&s(&["--json", "bogus"])));
        assert!(should_dispatch_cli(&s(&["serach", "foo"])));
        assert!(should_dispatch_cli(&s(&["search", "harbor"])));
        assert!(should_dispatch_cli(&s(&["--json", "albums"])));
        assert!(should_dispatch_cli(&s(&["--data-dir", "/tmp/x", "tracks"])));
        assert!(should_dispatch_cli(&s(&[
            "--data-dir=/tmp/x",
            "--json",
            "artists"
        ])));
        assert!(should_dispatch_cli(&s(&["playlists"])));
        assert!(should_dispatch_cli(&s(&["playlist", "show", "1"])));
        assert!(should_dispatch_cli(&s(&["folders"])));
        assert!(should_dispatch_cli(&s(&["folder", "add", "/tmp/music"])));
        assert!(should_dispatch_cli(&s(&["scan"])));
        assert!(should_dispatch_cli(&s(&["--data-dir", "/tmp/x", "--help"])));

        // Part 2 control commands
        for cmd in [
            "status", "play", "pause", "toggle", "stop", "next", "prev", "seek", "volume",
            "shuffle", "repeat", "queue", "open", "show", "quit",
        ] {
            assert!(
                should_dispatch_cli(&s(&[cmd])),
                "expected CLI dispatch for {cmd}"
            );
            assert!(
                should_dispatch_cli(&s(&["--data-dir", "/tmp/x", cmd])),
                "expected CLI dispatch for --data-dir + {cmd}"
            );
        }
        assert!(!should_dispatch_cli(&s(&["./play"])));
        assert!(!should_dispatch_cli(&s(&["--", "play"])));
        assert!(!should_dispatch_cli(&s(&["--scene", "paused"])));
    }

    #[test]
    fn parses_control_commands_seek_volume_shuffle_repeat_play_queue_and_open() {
        assert_eq!(parse(&s(&["status"])).unwrap().command, Command::Status);
        assert_eq!(parse(&s(&["pause"])).unwrap().command, Command::Pause);
        assert_eq!(parse(&s(&["toggle"])).unwrap().command, Command::Toggle);
        assert_eq!(parse(&s(&["stop"])).unwrap().command, Command::Stop);
        assert_eq!(parse(&s(&["next"])).unwrap().command, Command::Next);
        assert_eq!(parse(&s(&["prev"])).unwrap().command, Command::Prev);
        assert_eq!(parse(&s(&["show"])).unwrap().command, Command::Show);
        assert_eq!(parse(&s(&["quit"])).unwrap().command, Command::Quit);

        // Play variants
        assert_eq!(
            parse(&s(&["play"])).unwrap().command,
            Command::Play {
                track_ids: vec![],
                album_id: None,
                playlist: None,
            }
        );
        assert_eq!(
            parse(&s(&["play", "1", "4", "7"])).unwrap().command,
            Command::Play {
                track_ids: vec![TrackId(1), TrackId(4), TrackId(7)],
                album_id: None,
                playlist: None,
            }
        );
        assert_eq!(
            parse(&s(&["play", "--album", "3"])).unwrap().command,
            Command::Play {
                track_ids: vec![],
                album_id: Some(AlbumId(3)),
                playlist: None,
            }
        );
        assert_eq!(
            parse(&s(&["play", "--playlist", "Late Night"]))
                .unwrap()
                .command,
            Command::Play {
                track_ids: vec![],
                album_id: None,
                playlist: Some("Late Night".to_owned()),
            }
        );
        assert!(parse(&s(&["play", "--album", "1", "2"])).is_err());
        assert!(parse(&s(&["play", "--album", "1", "--playlist", "X"])).is_err());

        // Seek formats
        assert_eq!(
            parse(&s(&["seek", "90"])).unwrap().command,
            Command::Seek(SeekSpec::AbsoluteMs(90_000))
        );
        assert_eq!(
            parse(&s(&["seek", "1:30"])).unwrap().command,
            Command::Seek(SeekSpec::AbsoluteMs(90_000))
        );
        assert_eq!(
            parse(&s(&["seek", "1:02:03"])).unwrap().command,
            Command::Seek(SeekSpec::AbsoluteMs(3_723_000))
        );
        assert_eq!(
            parse(&s(&["seek", "+10"])).unwrap().command,
            Command::Seek(SeekSpec::RelativeMs(10_000))
        );
        assert_eq!(
            parse(&s(&["seek", "-10"])).unwrap().command,
            Command::Seek(SeekSpec::RelativeMs(-10_000))
        );
        assert_eq!(
            parse(&s(&["seek", "-1:30"])).unwrap().command,
            Command::Seek(SeekSpec::RelativeMs(-90_000))
        );
        assert!(parse(&s(&["seek", "1:60"])).is_err());
        assert!(parse(&s(&["seek"])).is_err());

        // Volume
        assert_eq!(
            parse(&s(&["volume"])).unwrap().command,
            Command::Volume(VolumeSpec::Get)
        );
        assert_eq!(
            parse(&s(&["volume", "40"])).unwrap().command,
            Command::Volume(VolumeSpec::Set(40))
        );
        assert_eq!(
            parse(&s(&["volume", "+10"])).unwrap().command,
            Command::Volume(VolumeSpec::Delta(10))
        );
        assert_eq!(
            parse(&s(&["volume", "-15"])).unwrap().command,
            Command::Volume(VolumeSpec::Delta(-15))
        );
        assert!(parse(&s(&["volume", "101"])).is_err());

        // Shuffle & Repeat
        assert_eq!(
            parse(&s(&["shuffle"])).unwrap().command,
            Command::Shuffle(None)
        );
        assert_eq!(
            parse(&s(&["shuffle", "toggle"])).unwrap().command,
            Command::Shuffle(Some(ShuffleMode::Toggle))
        );
        assert!(parse(&s(&["shuffle", "maybe"])).is_err());
        assert_eq!(
            parse(&s(&["repeat"])).unwrap().command,
            Command::Repeat(None)
        );
        assert_eq!(
            parse(&s(&["repeat", "all"])).unwrap().command,
            Command::Repeat(Some(RepeatMode::All))
        );
        assert!(parse(&s(&["repeat", "forever"])).is_err());

        // Queue
        assert_eq!(parse(&s(&["queue"])).unwrap().command, Command::QueueList);
        assert_eq!(
            parse(&s(&["queue", "--json"])).unwrap().command,
            Command::QueueList
        );
        assert_eq!(
            parse(&s(&["queue", "add", "1", "2"])).unwrap().command,
            Command::QueueAdd {
                track_ids: vec![TrackId(1), TrackId(2)],
            }
        );
        assert_eq!(
            parse(&s(&["queue", "next", "5"])).unwrap().command,
            Command::QueueNext {
                track_ids: vec![TrackId(5)],
            }
        );
        assert_eq!(
            parse(&s(&["queue", "remove", "2"])).unwrap().command,
            Command::QueueRemove { position: 2 }
        );
        assert!(
            parse(&s(&["queue", "remove", "-1"]))
                .unwrap_err()
                .message
                .contains("1-based")
        );
        assert_eq!(
            parse(&s(&["queue", "clear"])).unwrap().command,
            Command::QueueClear
        );

        // Open
        assert_eq!(
            parse(&s(&["open", "song.flac", "file:///tmp/a.mp3"]))
                .unwrap()
                .command,
            Command::Open {
                args: vec!["song.flac".to_owned(), "file:///tmp/a.mp3".to_owned()],
            }
        );
        assert!(parse(&s(&["open"])).is_err());
    }

    #[test]
    fn parses_global_options_before_and_after_commands() {
        let parsed = parse(&s(&[
            "search",
            "sigur",
            "ros",
            "--limit",
            "5",
            "--json",
            "--data-dir",
            "/tmp/d",
        ]))
        .unwrap();
        assert!(parsed.global.json);
        assert_eq!(parsed.global.data_dir, Some(PathBuf::from("/tmp/d")));
        assert_eq!(
            parsed.command,
            Command::Search {
                query: "sigur ros".to_owned(),
                limit: Some(5),
            }
        );

        let parsed2 = parse(&s(&[
            "--data-dir=/tmp/d2",
            "playlist",
            "--json",
            "move",
            "Late Night",
            "3",
            "1",
        ]))
        .unwrap();
        assert!(parsed2.global.json);
        assert_eq!(parsed2.global.data_dir, Some(PathBuf::from("/tmp/d2")));
        assert_eq!(
            parsed2.command,
            Command::PlaylistMove {
                playlist: "Late Night".to_owned(),
                from: 3,
                to: 1,
            }
        );

        // Repeated `--data-dir` keeps the first one (matching the GUI path).
        let repeated = parse(&s(&[
            "--data-dir",
            "/tmp/first",
            "--data-dir",
            "/tmp/second",
            "albums",
        ]))
        .unwrap();
        assert_eq!(repeated.global.data_dir, Some(PathBuf::from("/tmp/first")));

        // `--data-dir` rejects values starting with `--`.
        let flag_val = parse(&s(&["--data-dir", "--json", "albums"])).unwrap_err();
        assert!(flag_val.message.contains("--data-dir"));
        let flag_eq = parse(&s(&["--data-dir=--other", "albums"])).unwrap_err();
        assert!(flag_eq.message.contains("--data-dir"));
    }

    #[test]
    fn rejects_zero_and_negative_positions_and_preserves_json_flag() {
        let err = parse(&s(&["playlist", "remove", "1", "0", "--json"])).unwrap_err();
        assert!(err.json);
        assert!(err.message.contains("1-based"));

        let neg = parse(&s(&["playlist", "remove", "1", "-1", "--json"])).unwrap_err();
        assert!(neg.json);
        assert!(neg.message.contains("1-based"), "msg={}", neg.message);

        let neg_move = parse(&s(&["playlist", "move", "1", "-2", "1"])).unwrap_err();
        assert!(
            neg_move.message.contains("1-based"),
            "msg={}",
            neg_move.message
        );

        let bare_json = parse(&s(&["--json"])).unwrap_err();
        assert!(bare_json.json);
        assert!(bare_json.message.contains("missing command"));
    }

    #[test]
    fn validates_playlist_export_extensions_and_force_flag() {
        let ok = parse(&s(&[
            "playlist",
            "export",
            "Mix",
            "/tmp/out.WRENN",
            "--force",
        ]))
        .unwrap();
        assert_eq!(
            ok.command,
            Command::PlaylistExport {
                playlist: "Mix".to_owned(),
                file: PathBuf::from("/tmp/out.WRENN"),
                force: true,
            }
        );

        let bad = parse(&s(&["playlist", "export", "Mix", "/tmp/out.txt"])).unwrap_err();
        assert!(bad.message.contains(".wrenn"));
    }
}
