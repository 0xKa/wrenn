#![forbid(unsafe_code)]

mod view;

use rune::AppSpec;

#[derive(Default)]
pub struct State {}

/// A named starting state for headless snapshots, scripts and tests. See docs/ui-verification.md.
pub type Scene = (&'static str, fn(&mut State));

pub const SCENES: &[Scene] = &[("empty", |_| {})];

fn main() {
    rune::run(AppSpec::<State> {
        scenes: SCENES,
        min_size: Some((900.0, 600.0)),
        ..AppSpec::new("Wrenn", (1280.0, 800.0), State::default, view::view)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn shows_the_app_name() {
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut rt = Runtime::new(State::default(), view::view, (1280.0, 800.0), env);
        rt.frame(0.0);
        assert!(rt.find("title").is_some());
    }
}
