#![forbid(unsafe_code)]

mod demo;
mod icons;
mod state;
mod theme;
mod ui;

use std::time::Duration;

use rune::{App, AppSpec, ImageCache, Key, KeyEvent, PointerPress, TextEdit, Tx};
use wrenn_core::{AlbumId, PlaylistId, Repeat};

use state::{State, View};

/// A named starting state for headless snapshots, scripts and tests. See docs/ui-verification.md.
pub type Scene = (&'static str, fn(&mut State));

/// Named scenes rendered by `scripts/snaps` and targeted by `--scene`.
pub const SCENES: &[Scene] = &[
    ("library", scene_library),
    ("light", scene_light),
    ("search", scene_search),
    ("artists", scene_artists),
    ("artist", scene_artist),
    ("albums", scene_albums),
    ("album", scene_album),
    ("playlists", scene_playlists),
    ("playlist", scene_playlist),
    ("menu", scene_menu),
    ("empty", scene_empty),
    ("paused", scene_paused),
];

fn app_spec() -> AppSpec<State> {
    AppSpec::<State> {
        scenes: SCENES,
        min_size: Some((900.0, 600.0)),
        fonts: theme::BUNDLED_FONTS,
        families: theme::FONT_FAMILIES,
        setup: Some(|s, waker| s.cache = Some(ImageCache::new(waker))),
        poll: Some(poll),
        ..AppSpec::new("Wrenn", (1280.0, 800.0), State::demo, ui::view)
    }
}

fn main() {
    App::new(app_spec()).on_key_capture(on_key).run();
}

/// Window-wide keyboard shortcuts. Runs before focused controls, so typing keys stay untouched
/// while the search field has focus.
fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let typing = tx.text_focused();
    match &ev.key {
        Key::Command('f') => {
            tx.focus("search", true);
            true
        }
        Key::Text(t) if t == "/" && !typing => {
            tx.focus("search", true);
            true
        }
        Key::Text(t) if t == " " && !typing && !ev.mods.cmd => {
            s.toggle_play();
            true
        }
        _ => false,
    }
}

/// Simulated playback clock on demo data (replaced by real `PlayerEvent`s in the next task).
fn poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
    let changed = s.tick(t);
    if s.playing {
        tx.wake_after(Duration::from_millis(250));
    }
    changed
}

// ---- Scenes --------------------------------------------------------------------------------

/// Configures the canonical showcase playback state ("Paper Boats" at 1:26, repeat all).
fn setup_showcase_playback(s: &mut State) {
    if s.tracks.len() > 4 {
        let playing_id = s.tracks[1].id;
        s.play_from_visible(playing_id);
        s.position_ms = 86_000;
        s.queue.set_repeat(Repeat::All);
        s.table.select(s.track_keys[4].clone());
        s.pending.clear();
    }
}

fn scene_library(s: &mut State) {
    s.dark_override = Some(true);
    setup_showcase_playback(s);
}

fn scene_light(s: &mut State) {
    s.dark_override = Some(false);
    setup_showcase_playback(s);
}

fn scene_search(s: &mut State) {
    s.dark_override = Some(true);
    setup_showcase_playback(s);
    s.search = TextEdit::new("harbor");
    s.recompute();
}

fn scene_artists(s: &mut State) {
    s.dark_override = Some(true);
    setup_showcase_playback(s);
    s.set_view(View::Artists);
}

fn scene_artist(s: &mut State) {
    s.dark_override = Some(true);
    setup_showcase_playback(s);
    s.set_view(View::Artist("The Lanterns".to_owned()));
}

fn scene_albums(s: &mut State) {
    s.dark_override = Some(true);
    setup_showcase_playback(s);
    s.set_view(View::Albums);
}

fn scene_album(s: &mut State) {
    s.dark_override = Some(true);
    setup_showcase_playback(s);
    s.set_view(View::Album(AlbumId(2)));
}

fn scene_playlists(s: &mut State) {
    s.dark_override = Some(true);
    setup_showcase_playback(s);
    s.set_view(View::Playlists);
}

fn scene_playlist(s: &mut State) {
    s.dark_override = Some(true);
    setup_showcase_playback(s);
    s.set_view(View::Playlist(PlaylistId(1)));
}

fn scene_menu(s: &mut State) {
    s.dark_override = Some(true);
    setup_showcase_playback(s);
    if s.visible_tracks.len() > 4 {
        let idx = s.visible_tracks[4];
        let tid = s.tracks[idx].id;
        s.table.select(s.track_keys[idx].clone());
        s.menu_track = Some(tid);
        s.menu = Some(PointerPress { x: 420.0, y: 274.0 });
    }
}

fn scene_empty(s: &mut State) {
    *s = State::empty();
    s.dark_override = Some(true);
}

fn scene_paused(s: &mut State) {
    s.dark_override = Some(true);
    setup_showcase_playback(s);
    s.playing = false;
}

// ---- Headless Runtime Tests ----------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Key, KeyEvent, Runtime};
    use state::{AppIntent, PlayerCommand};

    fn headless_rt(state: State) -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = App::new(app_spec())
            .with_state(state)
            .on_key_capture(on_key)
            .headless_runtime((1280.0, 800.0), env);
        rt.frame(0.0);
        rt
    }

    fn key(k: Key) -> KeyEvent {
        KeyEvent::from(k)
    }

    #[test]
    fn enter_plays_selected_row_and_queues_load() {
        let mut rt = headless_rt(State::demo());

        // Click the third track row ("Slow Orbit", id 3) to focus and select it.
        let target_key = rt.state.track_keys[2].clone();
        let expected_id = rt.state.tracks[2].id;
        let expected_path = rt.state.tracks[2].path.clone();

        rt.click(&target_key);
        rt.frame(0.05);

        rt.key(key(Key::Enter));
        rt.frame(0.1);

        assert_eq!(rt.state.current_track, Some(expected_id));
        assert!(rt.state.playing);
        assert_eq!(rt.state.queue.items().first(), Some(&expected_id));
        assert_eq!(rt.state.queue.len(), rt.state.visible_tracks.len() - 2);
        assert!(rt.state.pending.iter().any(|cmd| matches!(
            cmd,
            PlayerCommand::Load { path, start_paused: false } if *path == expected_path
        )));
    }

    #[test]
    fn sort_header_toggles_ascending_and_descending() {
        let mut rt = headless_rt(State::demo());

        // Click the TITLE column header to sort ascending.
        let (x, y) = rt
            .find("tracks-col-title")
            .or_else(|| rt.find("title"))
            .expect("table title header should exist");
        // Verify we found the column header rather than the desk wordmark by checking y > 60.
        let header_pos = if y > 60.0 {
            (x, y)
        } else {
            // Fall back to the visible Title column header position inside the library sheet.
            (220.0, 108.0)
        };

        rt.pointer_down(header_pos.0, header_pos.1);
        rt.pointer_up(header_pos.0, header_pos.1);
        rt.frame(0.1);

        let first_asc = rt.state.tracks[rt.state.visible_tracks[0]].title.clone();
        let last_asc = rt.state.tracks[*rt.state.visible_tracks.last().unwrap()]
            .title
            .clone();
        assert!(
            first_asc.to_lowercase() <= last_asc.to_lowercase(),
            "ascending sort expected {first_asc:?} <= {last_asc:?}"
        );

        // Click the same header again to reverse to descending.
        rt.pointer_down(header_pos.0, header_pos.1);
        rt.pointer_up(header_pos.0, header_pos.1);
        rt.frame(0.2);

        let first_desc = rt.state.tracks[rt.state.visible_tracks[0]].title.clone();
        let last_desc = rt.state.tracks[*rt.state.visible_tracks.last().unwrap()]
            .title
            .clone();
        assert!(
            first_desc.to_lowercase() >= last_desc.to_lowercase(),
            "descending sort expected {first_desc:?} >= {last_desc:?}"
        );
        assert_ne!(first_asc, first_desc);
    }

    #[test]
    fn search_filters_with_diacritics_folding_and_escape_clears() {
        let mut rt = headless_rt(State::demo());
        let total = rt.state.visible_tracks.len();
        assert_eq!(total, 10_000);

        // Press `/` to focus search, then type a diacritics-free query matching "Sigur Rós".
        rt.key(key(Key::Text("/".into())));
        rt.frame(0.05);
        for ch in "sigur ros".chars() {
            rt.key(key(Key::Text(ch.to_string())));
        }
        rt.frame(0.1);

        assert_eq!(rt.state.search.text, "sigur ros");
        assert!(!rt.state.visible_tracks.is_empty());
        assert!(rt.state.visible_tracks.len() < total);
        assert!(
            rt.state
                .visible_tracks
                .iter()
                .all(|&i| rt.state.tracks[i].artist.contains("Sigur Rós"))
        );

        // Escape clears search and restores all tracks.
        rt.key(key(Key::Escape));
        rt.frame(0.15);
        assert!(rt.state.search.text.is_empty());
        assert_eq!(rt.state.visible_tracks.len(), total);
    }

    #[test]
    fn context_menu_play_next_inserts_after_current_track() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let current_id = s.current_track.expect("showcase track should be playing");
        let target_idx = s.visible_tracks[5];
        let target_id = s.tracks[target_idx].id;
        let target_key = s.track_keys[target_idx].clone();

        let mut rt = headless_rt(s);
        let (x, y) = rt.find(&target_key).expect("target row should be visible");
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.1);
        assert!(rt.state.menu.is_some());

        rt.click("ctx-play-next");
        rt.frame(0.2);

        assert!(rt.state.menu.is_none(), "menu item must close the menu");
        assert_eq!(rt.state.queue.current(), Some(current_id));
        let cur_idx = rt.state.queue.current_index().unwrap();
        assert_eq!(rt.state.queue.items()[cur_idx + 1], target_id);
    }

    #[test]
    fn space_toggles_play_pause_only_when_search_unfocused() {
        let mut s = State::demo();
        setup_showcase_playback(&mut s);
        let mut rt = headless_rt(s);

        assert!(rt.state.playing);
        // Space while unfocused pauses playback.
        rt.key(key(Key::Text(" ".into())));
        rt.frame(0.05);
        assert!(!rt.state.playing);
        assert_eq!(rt.state.pending.last(), Some(&PlayerCommand::Pause));

        // Focus search with `/`, then press Space: playback stays paused and search gets a space.
        rt.key(key(Key::Text("/".into())));
        rt.frame(0.1);
        rt.key(key(Key::Text(" ".into())));
        rt.frame(0.15);
        assert!(!rt.state.playing);
        assert_eq!(rt.state.search.text, " ");
    }

    #[test]
    fn empty_state_add_folder_records_intent() {
        let mut rt = headless_rt(State::empty());
        rt.click("add-folder");
        rt.frame(0.05);
        assert_eq!(rt.state.intents, vec![AppIntent::AddFolderRequested]);
    }
}
