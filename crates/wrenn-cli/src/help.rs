//! Help text for `wrenn help` and `--help`.

use crate::args::HelpTopic;

/// Returns the help text for `topic` (always ending with a newline).
pub fn text(topic: HelpTopic) -> &'static str {
    match topic {
        HelpTopic::Top => TOP_HELP,
        HelpTopic::Search => {
            "Usage: wrenn search <query> [--limit N] [GLOBAL OPTIONS]\n\n\
             Search indexed tracks by title, artist, or album using the same\n\
             case- and diacritics-insensitive token matching as Wrenn's search box.\n\n\
             Options:\n  \
               --limit N         Maximum number of tracks to return\n\n\
             Global options:\n  \
               --json            Print JSON to stdout (errors as JSON on stderr)\n  \
               --data-dir <dir>  Use <dir>/library.db and <dir>/covers\n"
        }
        HelpTopic::Tracks => {
            "Usage: wrenn tracks [--album <album-id>] [--artist <name>] [--limit N] [GLOBAL OPTIONS]\n\n\
             List indexed tracks, optionally filtered by album ID or artist name.\n\n\
             Options:\n  \
               --album <id>      Show tracks belonging to album ID\n  \
               --artist <name>   Show tracks by artist (exact, case-insensitive)\n  \
               --limit N         Maximum number of tracks to return\n\n\
             Global options:\n  \
               --json            Print JSON to stdout\n  \
               --data-dir <dir>  Use <dir>/library.db and <dir>/covers\n"
        }
        HelpTopic::Albums => {
            "Usage: wrenn albums [GLOBAL OPTIONS]\n\n\
             List all indexed albums.\n"
        }
        HelpTopic::Artists => {
            "Usage: wrenn artists [GLOBAL OPTIONS]\n\n\
             List all indexed artists.\n"
        }
        HelpTopic::Playlists => {
            "Usage: wrenn playlists [GLOBAL OPTIONS]\n\n\
             List all playlists.\n"
        }
        HelpTopic::Playlist => {
            "Usage: wrenn playlist <subcommand> [ARGS] [GLOBAL OPTIONS]\n\n\
             Manage playlists. <playlist> may be a numeric playlist ID or an exact\n\
             case-insensitive name (if multiple playlists share a name, use the ID).\n\n\
             Subcommands:\n  \
               show <playlist>                      Show playlist entries\n  \
               create <name>                        Create an empty playlist\n  \
               rename <playlist> <new-name>         Rename a playlist\n  \
               delete <playlist>                    Delete a playlist\n  \
               add <playlist> <track-id>...         Append tracks to a playlist\n  \
               remove <playlist> <position>         Remove entry at 1-based position\n  \
               move <playlist> <from> <to>          Move entry between 1-based positions\n  \
               import <file>                        Import a .wrenn, .m3u, or .m3u8 file\n  \
               export <playlist> <file> [--force]   Export to .wrenn, .m3u, or .m3u8\n"
        }
        HelpTopic::PlaylistShow => {
            "Usage: wrenn playlist show <playlist> [GLOBAL OPTIONS]\n\n\
             Show a playlist and its ordered entries (with 1-based positions).\n"
        }
        HelpTopic::PlaylistCreate => {
            "Usage: wrenn playlist create <name> [GLOBAL OPTIONS]\n\n\
             Create a new empty playlist.\n"
        }
        HelpTopic::PlaylistRename => {
            "Usage: wrenn playlist rename <playlist> <new-name> [GLOBAL OPTIONS]\n\n\
             Rename an existing playlist.\n"
        }
        HelpTopic::PlaylistDelete => {
            "Usage: wrenn playlist delete <playlist> [GLOBAL OPTIONS]\n\n\
             Delete a playlist and its entries.\n"
        }
        HelpTopic::PlaylistAdd => {
            "Usage: wrenn playlist add <playlist> <track-id>... [GLOBAL OPTIONS]\n\n\
             Append one or more library tracks (by numeric track ID) to a playlist.\n"
        }
        HelpTopic::PlaylistRemove => {
            "Usage: wrenn playlist remove <playlist> <position> [GLOBAL OPTIONS]\n\n\
             Remove the entry at 1-based <position> (as shown by `wrenn playlist show`).\n"
        }
        HelpTopic::PlaylistMove => {
            "Usage: wrenn playlist move <playlist> <from> <to> [GLOBAL OPTIONS]\n\n\
             Move an entry from 1-based position <from> to 1-based position <to>.\n"
        }
        HelpTopic::PlaylistImport => {
            "Usage: wrenn playlist import <file> [GLOBAL OPTIONS]\n\n\
             Import a .wrenn, .m3u, or .m3u8 playlist file and match its tracks\n\
             against the library.\n"
        }
        HelpTopic::PlaylistExport => {
            "Usage: wrenn playlist export <playlist> <file> [--force] [GLOBAL OPTIONS]\n\n\
             Export a playlist to <file> (.wrenn, .m3u, or .m3u8). Refuses to\n\
             overwrite an existing file unless --force is passed.\n"
        }
        HelpTopic::Folders => {
            "Usage: wrenn folders [GLOBAL OPTIONS]\n\n\
             List configured music folders.\n"
        }
        HelpTopic::Folder => {
            "Usage: wrenn folder <subcommand> [ARGS] [GLOBAL OPTIONS]\n\n\
             Manage configured music folders.\n\n\
             Subcommands:\n  \
               add <dir>       Add a music folder and run an incremental scan\n  \
               remove <dir>    Remove a music folder and its unshared tracks\n"
        }
        HelpTopic::FolderAdd => {
            "Usage: wrenn folder add <dir> [GLOBAL OPTIONS]\n\n\
             Add <dir> to Wrenn's music folders and incrementally scan it.\n\
             Progress is written to stderr and a summary to stdout.\n"
        }
        HelpTopic::FolderRemove => {
            "Usage: wrenn folder remove <dir> [GLOBAL OPTIONS]\n\n\
             Remove <dir> from Wrenn's music folders and delete tracks stored only\n\
             under it (playlist entries remain readable as missing).\n"
        }
        HelpTopic::Scan => {
            "Usage: wrenn scan [GLOBAL OPTIONS]\n\n\
             Incrementally scan all configured music folders and update cover art.\n\
             Progress is written to stderr and a summary to stdout. Press Ctrl+C\n\
             to cancel cleanly without partial writes.\n"
        }
    }
}

const TOP_HELP: &str = "\
Wrenn — lightweight local music player

Usage:
  wrenn [FILES|DIRS|URLS...]          Open the desktop player (optionally opening files)
  wrenn <command> [ARGS] [OPTIONS]    Run a library or playlist command in the terminal

Commands:
  search <query> [--limit N]          Search tracks (title, artist, album)
  tracks [--album ID] [--artist NAME] [--limit N]
                                      List tracks
  albums                              List albums
  artists                             List artists
  playlists                           List playlists
  playlist <subcommand>               Manage playlists (show, create, rename, delete,
                                      add, remove, move, import, export)
  folders                             List music folders
  folder <add|remove> <dir>           Add or remove a music folder
  scan                                Incrementally scan all music folders
  help [command [subcommand]]         Show help for a command

Global options (accepted before or after a command):
  --json                              Emit JSON on stdout (and {\"error\": ...} on stderr)
  --data-dir <dir>                    Store library.db and covers/ under <dir>
  -h, --help                          Show help
  -V, --version                       Show Wrenn version

Exit codes:
  0  Success
  1  Error (not found, ambiguous playlist, I/O, database)
  2  Usage error
  3  Reserved (Wrenn not running)

Note: To open a file or directory whose name matches a command, prefix it with ./
(for example: `wrenn ./search`).
";
