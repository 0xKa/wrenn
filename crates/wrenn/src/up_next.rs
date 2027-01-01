//! Where the queue is scrolled to. It follows the music: the next song is at the top.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{El, ScrollPos, ScrollSource, Spring, Tx};

use crate::state::State;

/// The height of a song in the queue.
pub const ROW: f32 = 43.0;
/// The queue's scroll area.
pub const SCROLL: &str = "queue-scroll-scroll-area/queue-scroll";
/// Someone who scrolled through the queue less than this long ago is still looking at it, so it stays
/// where it is when the next song starts.
const LOOKING: Duration = Duration::from_secs(10);

/// How far the queue is scrolled, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scrolled {
    pub offset: f32,
    /// How much further it goes down.
    pub below: f32,
    pub height: f32,
}

#[derive(Debug, Default)]
pub struct UpNext {
    pub at: Rc<Cell<Scrolled>>,
    /// Goes up whenever `at` changes, so what is drawn from it is drawn again.
    pub rev: Rc<Cell<u64>>,
    /// When it was last scrolled by hand.
    touched: Rc<Cell<Option<Instant>>>,
    /// The place of the next song that it was scrolled to.
    next: Option<usize>,
}

impl UpNext {
    /// The next poll scrolls to the next song, whether someone is looking at the queue or not.
    pub fn follow(&mut self) {
        self.next = None;
        self.touched.set(None);
    }
}

impl State {
    /// The place of the song after the playing one in the order they are played in.
    fn next_place(&self) -> usize {
        self.queue.order_pos().map_or(0, |pos| pos + 1)
    }

    /// Keeps track of the queue's scroll area, and opens it at the next song.
    pub fn follows_queue(&self) -> impl Fn(El) -> El + use<> {
        let UpNext {
            at, rev, touched, ..
        } = &self.up_next;
        let (at, rev, touched) = (at.clone(), rev.clone(), touched.clone());
        move |viewport| {
            let (at, rev, touched) = (at.clone(), rev.clone(), touched.clone());
            viewport
                .chain_scroll_offset(move |pos: ScrollPos| {
                    if matches!(pos.source, ScrollSource::Direct | ScrollSource::Momentum) {
                        touched.set(Some(Instant::now()));
                    }
                    let now = Scrolled {
                        offset: pos.offset[1],
                        below: (pos.max[1] - pos.offset[1]).max(0.0),
                        height: pos.viewport[1],
                    };
                    if at.replace(now) != now {
                        rev.set(rev.get() + 1);
                    }
                })
                .on_mount(|s: &mut State, tx| {
                    let next = s.next_place();
                    s.up_next.next = Some(next);
                    s.up_next.touched.set(None);
                    tx.scroll_to_instant(SCROLL, 0.0, next as f32 * ROW);
                })
        }
    }

    /// Scrolls the queue on when another song plays.
    pub fn update_up_next(&mut self, tx: &mut Tx) {
        // The song that is being dragged would move away from the pointer.
        if self.qsort.is_held() {
            return;
        }
        let next = self.next_place();
        if self.up_next.next.replace(next) == Some(next) {
            return;
        }
        let touched = self.up_next.touched.get();
        if touched.is_none_or(|at| at.elapsed() > LOOKING) {
            tx.scroll_to_with(SCROLL, 0.0, next as f32 * ROW, Spring::new(0.5, 0.0));
        }
    }
}
