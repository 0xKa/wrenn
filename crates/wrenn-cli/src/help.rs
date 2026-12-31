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
        HelpTopic::Cover => {
            "Usage: wrenn cover <subcommand> [ARGS] [GLOBAL OPTIONS]\n\n\
             Change the cover image stored inside a song's file.\n\n\
             Subcommands:\n  \
               set <track-id> <image> [--fit crop|whole]   Set the cover\n  \
               remove <track-id>                           Remove the cover\n  \
               restore <track-id>                          Bring the previous cover back\n"
        }
        HelpTopic::CoverSet => {
            "Usage: wrenn cover set <track-id> <image> [--fit crop|whole] [GLOBAL OPTIONS]\n\n\
             Save a JPEG, PNG, or WebP image inside the song's file as its cover,\n\
             replacing the current one. 'wrenn cover restore' brings the replaced\n\
             cover back while Wrenn keeps it (30 days by default).\n\n\
             Options:\n  \
               --fit crop        Crop the middle of the image to a square (default)\n  \
               --fit whole       Save the whole image in its own shape\n"
        }
        HelpTopic::CoverRemove => {
            "Usage: wrenn cover remove <track-id> [GLOBAL OPTIONS]\n\n\
             Remove the cover stored inside the song's file, without asking first.\n\
             'wrenn cover restore' brings it back while Wrenn keeps it (30 days by\n\
             default). An image in the song's folder is not touched.\n"
        }
        HelpTopic::CoverRestore => {
            "Usage: wrenn cover restore <track-id> [GLOBAL OPTIONS]\n\n\
             Bring back the cover the song had before Wrenn last changed or removed\n\
             it. The current cover is kept in turn, so running this again switches\n\
             back. Refuses if another app has changed the song's cover since.\n"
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
             When Wrenn is running, forwards the scan to the open window; otherwise\n\
             scans directly (progress to stderr, summary to stdout, Ctrl+C cancels).\n"
        }
        HelpTopic::Status => {
            "Usage: wrenn status [GLOBAL OPTIONS]\n\n\
             Show playback state, current track, position, volume, shuffle, repeat,\n\
             queue position, and scan progress from the running Wrenn window.\n"
        }
        HelpTopic::Play => {
            "Usage:\n  \
               wrenn play [GLOBAL OPTIONS]\n  \
               wrenn play <track-id>... [GLOBAL OPTIONS]\n  \
               wrenn play --album <album-id> [GLOBAL OPTIONS]\n  \
               wrenn play --playlist <playlist> [GLOBAL OPTIONS]\n\n\
             Resume or start the queue, or replace the queue with the given tracks,\n\
             album, or playlist and start playback.\n"
        }
        HelpTopic::Pause => {
            "Usage: wrenn pause [GLOBAL OPTIONS]\n\n\
             Pause playback in the running Wrenn window.\n"
        }
        HelpTopic::Toggle => {
            "Usage: wrenn toggle [GLOBAL OPTIONS]\n\n\
             Toggle play/pause in the running Wrenn window.\n"
        }
        HelpTopic::Stop => {
            "Usage: wrenn stop [GLOBAL OPTIONS]\n\n\
             Stop playback in the running Wrenn window (keeping the queue intact).\n"
        }
        HelpTopic::Next => {
            "Usage: wrenn next [GLOBAL OPTIONS]\n\n\
             Skip to the next track in the play queue.\n"
        }
        HelpTopic::Prev => {
            "Usage: wrenn prev [GLOBAL OPTIONS]\n\n\
             Restart the current track (past 3s) or skip to the previous track.\n"
        }
        HelpTopic::Seek => {
            "Usage: wrenn seek <pos> [GLOBAL OPTIONS]\n\n\
             Seek within the current track. <pos> accepts absolute seconds (90),\n\
             m:ss (1:30), h:mm:ss, or relative offsets (+10, -10).\n"
        }
        HelpTopic::Volume => {
            "Usage: wrenn volume [<n>|+n|-n] [GLOBAL OPTIONS]\n\n\
             Print or set playback volume (0-100) or adjust relatively (+N / -N).\n"
        }
        HelpTopic::Shuffle => {
            "Usage: wrenn shuffle [on|off|toggle] [GLOBAL OPTIONS]\n\n\
             Print or change shuffle mode in the running Wrenn window.\n"
        }
        HelpTopic::Repeat => {
            "Usage: wrenn repeat [off|all|one] [GLOBAL OPTIONS]\n\n\
             Print or change repeat mode in the running Wrenn window.\n"
        }
        HelpTopic::Queue => {
            "Usage: wrenn queue [add|next|remove|clear] [ARGS] [GLOBAL OPTIONS]\n\n\
             Inspect or modify the play queue of the running Wrenn window.\n\n\
             Subcommands:\n  \
               (none)                  List the queue with 1-based positions\n  \
               add <track-id>...       Append tracks to the queue\n  \
               next <track-id>...      Insert tracks right after the current track\n  \
               remove <position>       Remove track at 1-based position\n  \
               clear                   Clear the queue and stop playback\n"
        }
        HelpTopic::QueueAdd => {
            "Usage: wrenn queue add <track-id>... [GLOBAL OPTIONS]\n\n\
             Append one or more library tracks to the end of the play queue.\n"
        }
        HelpTopic::QueueNext => {
            "Usage: wrenn queue next <track-id>... [GLOBAL OPTIONS]\n\n\
             Insert one or more library tracks right after the currently playing track.\n"
        }
        HelpTopic::QueueRemove => {
            "Usage: wrenn queue remove <position> [GLOBAL OPTIONS]\n\n\
             Remove the track at 1-based <position> from the play queue.\n"
        }
        HelpTopic::QueueClear => {
            "Usage: wrenn queue clear [GLOBAL OPTIONS]\n\n\
             Clear the play queue and stop playback.\n"
        }
        HelpTopic::Open => {
            "Usage: wrenn open <path-or-file-url>... [GLOBAL OPTIONS]\n\n\
             Open audio files, playlist files, or folders in the running Wrenn window.\n"
        }
        HelpTopic::Show => {
            "Usage: wrenn show [GLOBAL OPTIONS]\n\n\
             Raise and focus the running Wrenn window.\n"
        }
        HelpTopic::Quit => {
            "Usage: wrenn quit [GLOBAL OPTIONS]\n\n\
             Quit the running Wrenn window cleanly.\n"
        }
    }
}

const TOP_HELP: &str = "\
Wrenn — lightweight local music player

Usage:
  wrenn [FILES|DIRS|URLS...]          Open the desktop player (or forward to running window)
  wrenn <command> [ARGS] [OPTIONS]    Run a library, playlist, or playback command

Playback & window commands (require a running Wrenn window):
  status                              Show playback state, current track, volume, and queue
  play [<track-id>...]                Resume, or replace queue with tracks and play
  play --album <id> | --playlist <p>  Replace queue with an album or playlist and play
  pause | toggle | stop | next | prev Control playback
  seek <pos>                          Seek to seconds (90), m:ss (1:30), or relative (+10/-10)
  volume [<n>|+n|-n]                  Print or set volume (0-100)
  shuffle [on|off|toggle]             Print or change shuffle mode
  repeat [off|all|one]                Print or change repeat mode
  queue [add|next|remove|clear]       Inspect or edit the play queue
  open <path-or-file-url>...          Open audio files, playlists, or folders in Wrenn
  show                                Raise and focus the Wrenn window
  quit                                Quit Wrenn cleanly

Library & playlist commands:
  search <query> [--limit N]          Search tracks (title, artist, album)
  tracks [--album ID] [--artist NAME] [--limit N]
                                      List tracks
  albums                              List albums
  artists                             List artists
  playlists                           List playlists
  playlist <subcommand>               Manage playlists (show, create, rename, delete,
                                      add, remove, move, import, export)
  cover set <track-id> <image> [--fit crop|whole]
                                      Save an image inside a song as its cover
  cover remove <track-id>             Remove the cover stored inside a song
  cover restore <track-id>            Bring back the cover a song had before
  folders                             List music folders
  folder <add|remove> <dir>           Add or remove a music folder
  scan                                Incrementally scan all music folders
  help [command [subcommand]]         Show help for a command

Global options (accepted before or after a command):
  --json                              Emit JSON on stdout (and {\"error\": ...} on stderr)
  --data-dir <dir>                    Store library.db, previous-covers/, covers/, and
                                      control.sock under <dir>
  -h, --help                          Show help
  -V, --version                       Show Wrenn version

Exit codes:
  0  Success
  1  Error (not found, ambiguous playlist, I/O, database)
  2  Usage error
  3  Wrenn isn't running (control commands)

Note: To open a file or directory whose name matches a command, prefix it with ./
(for example: `wrenn ./search`).
";
