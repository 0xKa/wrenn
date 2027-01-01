//! The pages the library sheet has shown, to go back and forward between them like in a browser.
//!
//! Everything that opens a page goes through [`State::visit`], so no page is left without a way back
//! to it.

use std::cell::Cell;
use std::rc::Rc;

use rune::{El, ScrollPos, Tx};

use crate::state::{SettingsPage, State, View};
use crate::ui::LayoutMode;

/// Most pages kept to go back to.
const MAX_BACK: usize = 100;

/// What the library sheet shows.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Page {
    /// The open view, or the one under Settings or the queue.
    view: View,
    settings: Option<SettingsPage>,
    /// "Up next", which is a page in small windows.
    queue: bool,
}

/// A [`Page`] as it looks in the current layout.
#[derive(PartialEq, Eq)]
enum Shown<'a> {
    View(&'a View),
    Queue,
    Settings(SettingsPage),
}

#[derive(Debug)]
struct Visit {
    page: Page,
    /// How far down it was scrolled.
    scroll: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Back,
    Forward,
}

#[derive(Debug, Default)]
pub struct History {
    /// The latest last.
    back: Vec<Visit>,
    /// The next one last.
    forward: Vec<Visit>,
    /// How far down the open page is scrolled.
    scroll: Rc<Cell<f32>>,
}

impl State {
    /// Opens `view`.
    pub fn set_view(&mut self, view: View) {
        self.visit(Page {
            view,
            settings: None,
            queue: false,
        });
    }

    /// Opens "Up next" in a small window.
    pub fn show_queue(&mut self) {
        self.visit(Page {
            settings: None,
            queue: true,
            ..self.page()
        });
    }

    pub fn show_settings_page(&mut self, page: SettingsPage) {
        self.visit(Page {
            settings: Some(page),
            ..self.page()
        });
    }

    /// Goes back to what was open before Settings.
    pub fn close_settings(&mut self, tx: &mut Tx) {
        if self.settings_page.is_some() {
            self.return_to(
                Page {
                    settings: None,
                    ..self.page()
                },
                tx,
            );
        }
    }

    /// Goes up one level, or closes Settings from its top level.
    pub fn settings_up(&mut self, tx: &mut Tx) {
        let up = match self.settings_page {
            Some(SettingsPage::SavedCovers) => SettingsPage::Covers,
            Some(page) if self.layout.get() == LayoutMode::Small && page != SettingsPage::Index => {
                SettingsPage::Index
            }
            _ => return self.close_settings(tx),
        };
        self.return_to(
            Page {
                settings: Some(up),
                ..self.page()
            },
            tx,
        );
    }

    /// What the back and forward buttons of a mouse, and the keys for them, do.
    pub fn navigate(&mut self, step: Step, tx: &mut Tx) {
        if self.cover_dialog.is_some() || self.rename_dialog.is_some() {
            return;
        }
        if !self.focus.open {
            self.go(step, tx);
        } else if step == Step::Back {
            self.close_focus(tx);
        }
    }

    /// Whether [`Self::navigate`] would do something.
    pub fn can_navigate(&self, step: Step) -> bool {
        if self.cover_dialog.is_some() || self.rename_dialog.is_some() {
            return false;
        }
        if self.focus.open {
            return step == Step::Back;
        }
        let here = self.page();
        let visits = match step {
            Step::Back => &self.history.back,
            Step::Forward => &self.history.forward,
        };
        visits.iter().any(|visit| {
            let page = &visit.page;
            (page.settings.is_some() || self.exists(&page.view))
                && self.shown(page) != self.shown(&here)
        })
    }

    /// Goes to the previous or next page. Returns whether there was one.
    pub fn go(&mut self, step: Step, tx: &mut Tx) -> bool {
        loop {
            let from = match step {
                Step::Back => &mut self.history.back,
                Step::Forward => &mut self.history.forward,
            };
            let Some(mut visit) = from.pop() else {
                return false;
            };
            if !self.exists(&visit.page.view) {
                if visit.page.settings.is_none() {
                    continue;
                }
                visit.page.view = visit.page.view.list();
            }
            // After a playlist was deleted, or in another layout, it can be what is open already.
            if self.shown(&visit.page) == self.shown(&self.page()) {
                continue;
            }
            let here = self.here();
            match step {
                Step::Back => self.history.forward.push(here),
                Step::Forward => self.history.back.push(here),
            }
            self.close_menu();
            self.folders_open = false;
            self.reopen(visit, tx);
            return true;
        }
    }

    /// Keeps track of how far down the open page is scrolled. `viewport` is what scrolls in it, under
    /// the key in [`Self::scroll_key`].
    pub fn keeps_scroll(&self, viewport: El) -> El {
        self.scroll_keeper()(viewport)
    }

    /// [`Self::keeps_scroll`] for a list that decorates its viewport later.
    pub fn scroll_keeper(&self) -> impl Fn(El) -> El + use<> {
        let scroll = self.history.scroll.clone();
        move |viewport| {
            let scroll = scroll.clone();
            viewport.chain_scroll_offset(move |at: ScrollPos| scroll.set(at.offset[1]))
        }
    }

    fn page(&self) -> Page {
        Page {
            view: self.view.clone(),
            settings: self.settings_page,
            queue: self.small_show_queue,
        }
    }

    fn here(&self) -> Visit {
        let mut page = self.page();
        page.queue &= self.layout.get() == LayoutMode::Small;
        Visit {
            page,
            scroll: self.history.scroll.get(),
        }
    }

    fn shown<'a>(&self, page: &'a Page) -> Shown<'a> {
        let small = self.layout.get() == LayoutMode::Small;
        match page.settings {
            // Larger windows show Appearance beside the list of sections.
            Some(SettingsPage::Index) if !small => Shown::Settings(SettingsPage::Appearance),
            Some(settings) => Shown::Settings(settings),
            None if page.queue && small => Shown::Queue,
            None => Shown::View(&page.view),
        }
    }

    fn exists(&self, view: &View) -> bool {
        match view {
            View::Artist(name) => self.artist_tracks.contains_key(name),
            View::Playlist(id) => self.playlist(*id).is_some(),
            View::Songs | View::Artists | View::Playlists => true,
        }
    }

    /// Opens `page` as a new one.
    fn visit(&mut self, page: Page) {
        if self.shown(&page) != self.shown(&self.page()) {
            let here = self.here();
            let history = &mut self.history;
            if history.back.len() == MAX_BACK {
                history.back.remove(0);
            }
            history.back.push(here);
            history.forward.clear();
            history.scroll.set(0.0);
        }
        self.show(page);
    }

    /// Goes back to `target`, past pages of Settings, or opens it if it isn't there.
    fn return_to(&mut self, target: Page, tx: &mut Tx) {
        let is_target = |visit: &Visit| self.shown(&visit.page) == self.shown(&target);
        let last = self
            .history
            .back
            .iter()
            .rposition(|visit| visit.page.settings.is_none() || is_target(visit));
        let Some(at) = last.filter(|&at| is_target(&self.history.back[at])) else {
            self.visit(target);
            return;
        };
        let here = self.here();
        let history = &mut self.history;
        history.forward.push(here);
        history.forward.extend(history.back.drain(at + 1..).rev());
        if let Some(visit) = history.back.pop() {
            self.reopen(visit, tx);
        }
    }

    fn reopen(&mut self, visit: Visit, tx: &mut Tx) {
        self.show(visit.page);
        self.history.scroll.set(visit.scroll);
        if let Some(key) = self.scroll_key() {
            tx.scroll_to_y(key, visit.scroll);
        }
    }

    /// The key of what scrolls in the open page.
    fn scroll_key(&self) -> Option<&'static str> {
        let small = self.layout.get() == LayoutMode::Small;
        Some(match self.shown(&self.page()) {
            Shown::View(View::Songs | View::Artist(_)) if small => "tracks-compact-scroll",
            Shown::View(View::Songs | View::Artist(_)) => "tracks/viewport-scroll-area/viewport",
            Shown::View(View::Artists) => "artists-scroll",
            Shown::View(View::Playlists) => "playlists-scroll",
            // The element around it has the same key.
            Shown::View(View::Playlist(_)) => {
                "playlist-entries-scroll-scroll-area/playlist-entries-scroll"
            }
            Shown::Settings(SettingsPage::Appearance) => "settings-appearance",
            Shown::Settings(SettingsPage::Playback) => "settings-playback",
            Shown::Settings(SettingsPage::BigView) => "settings-big-view",
            Shown::Settings(SettingsPage::Covers) => "settings-covers",
            Shown::Settings(SettingsPage::SavedCovers) => "saved-covers",
            Shown::Settings(SettingsPage::About) => "settings-about",
            Shown::Settings(SettingsPage::Index) | Shown::Queue => return None,
        })
    }

    /// Shows `page`, clearing the selection and open overlays when its view is another one.
    fn show(&mut self, page: Page) {
        self.commit_custom_days();
        self.delete_covers_confirm = false;
        self.settings_page = page.settings;
        self.small_show_queue = page.queue;
        if self.view != page.view {
            self.view = page.view;
            self.table.clear_selection();
            self.close_menu();
            self.creating_playlist = false;
            self.new_playlist_seed_tracks.clear();
            self.renaming_playlist = None;
            self.delete_confirm = None;
            self.recompute_active_view();
        }
    }
}
