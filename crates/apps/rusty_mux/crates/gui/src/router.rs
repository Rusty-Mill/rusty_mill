//! The user's key bindings for the GUI (mux C43, gui-design D117-D119):
//! the client's matcher behind the window's [`KeyRouter`] port.

use rusty_mux_client::keymap::{Key, Keymap, Matcher, Step, Target};
use rusty_term::gui::keymap::{KeyHint, KeyRouter, Routed};

/// The bindings of the config, with the sequence under way.
pub struct Router {
    map: Keymap,
    matcher: Matcher,
}

impl Router {
    /// A router over `map`; `None` for a keymap with no binding, so a
    /// window without bindings keeps its keys as they are.
    pub fn new(map: Keymap) -> Option<Router> {
        (!map.is_empty()).then(|| Router {
            map,
            matcher: Matcher::default(),
        })
    }

    /// The bindings of the config file and settings overlay; a config that
    /// does not check is named once and the built-in keys stay.
    pub fn load() -> Option<Router> {
        match Keymap::load(|name| std::env::var_os(name)) {
            Ok(map) => Router::new(map),
            Err(why) => {
                eprintln!("rusty-mux-gui: key bindings not used: {why}");
                None
            }
        }
    }
}

impl KeyRouter for Router {
    fn feed(&mut self, name: &str) -> Routed {
        let Some(key) = Key::parse(name) else {
            return Routed::Miss;
        };
        match self.matcher.feed(&self.map, key, name.as_bytes()) {
            Step::Pending => Routed::Pending,
            // In the root table a miss is the window's key to handle; in a
            // mode it is dropped and the mode left.
            Step::Miss(typed) if typed.is_empty() => Routed::Taken,
            Step::Miss(_) => Routed::Miss,
            Step::Hit(Target::Client(action)) => Routed::Client(action),
            Step::Hit(Target::Enter(_) | Target::Leave) => Routed::Taken,
            Step::Hit(Target::Run { .. }) => Routed::Unsupported,
        }
    }

    fn hint(&self) -> Option<KeyHint> {
        if !self.matcher.is_active() {
            return None;
        }
        let pending = self.matcher.pending();
        let next = self
            .map
            .next(self.matcher.table(), &pending)
            .into_iter()
            .map(|(key, end)| (key.name().to_owned(), end.map(Target::label)))
            .collect();
        Some(KeyHint {
            table: self.matcher.table().to_owned(),
            pending: pending.iter().map(|k| k.name().to_owned()).collect(),
            next,
        })
    }

    fn reset(&mut self) {
        self.matcher.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn router() -> Router {
        let map = Keymap::from_json(
            r#"{"binds": [
              {"keys": "ctrl+b>d", "action": "client:detach"},
              {"keys": "ctrl+r", "action": "table:resize"},
              {"keys": "h", "table": "resize", "keep": true, "action": "client:focus-left"},
              {"keys": "esc", "table": "resize", "action": "table:"},
              {"keys": "ctrl+g", "action": "list"}
            ]}"#,
        )
        .expect("valid");
        Router::new(map).expect("bindings")
    }

    #[test]
    fn a_config_with_no_binding_gives_no_router() {
        assert!(Router::new(Keymap::default()).is_none());
    }

    #[test]
    fn a_sequence_runs_its_client_action() {
        let mut r = router();
        assert_eq!(r.feed("ctrl+b"), Routed::Pending);
        assert!(r.active());
        assert_eq!(r.feed("d"), Routed::Client("detach".into()));
        assert!(!r.active());
    }

    #[test]
    fn a_key_that_is_not_a_binding_is_the_windows() {
        let mut r = router();
        assert_eq!(r.feed("x"), Routed::Miss);
        // A sequence broken in the root gives its keys back.
        assert_eq!(r.feed("ctrl+b"), Routed::Pending);
        assert_eq!(r.feed("x"), Routed::Miss);
        assert!(!r.active());
    }

    #[test]
    fn a_mode_takes_its_keys_until_it_is_left() {
        let mut r = router();
        assert_eq!(r.feed("ctrl+r"), Routed::Taken);
        assert_eq!(r.hint().map(|h| h.table), Some("resize".into()));
        assert_eq!(r.feed("h"), Routed::Client("focus-left".into()));
        assert_eq!(r.feed("q"), Routed::Taken, "a miss in a mode is dropped");
        assert_eq!(r.hint(), None);
        r.feed("ctrl+r");
        assert_eq!(r.feed("esc"), Routed::Taken);
        assert!(!r.active());
    }

    #[test]
    fn a_server_action_is_not_run_here() {
        assert_eq!(router().feed("ctrl+g"), Routed::Unsupported);
    }

    #[test]
    fn the_hint_names_what_comes_next_and_reset_drops_it() {
        let mut r = router();
        r.feed("ctrl+b");
        let hint = r.hint().expect("under way");
        assert_eq!(hint.pending, ["ctrl+b"]);
        assert_eq!(hint.next, [("d".to_owned(), Some("detach".to_owned()))]);
        r.reset();
        assert_eq!(r.hint(), None);
    }
}
