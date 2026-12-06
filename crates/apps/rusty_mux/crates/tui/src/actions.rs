//! The TUI's actions by name (C44): what `rusty-mux-ctl client actions`
//! lists and `client run` asks for. One name for each [`Action`] a key
//! after the prefix gives, except typing and the key that means nothing.

use crate::keys::{Action, Dir};

/// The names, in the order a listing shows them.
pub const NAMES: &[&str] = &[
    "detach",
    "focus-left",
    "focus-right",
    "focus-up",
    "focus-down",
    "zoom",
    "split-right",
    "split-down",
    "close",
    "resize-left",
    "resize-right",
    "resize-up",
    "resize-down",
    "swap-previous",
    "swap-next",
    "detach-block",
    "find",
    "explorer",
    "pair",
    "rerun",
    "cycle",
    "float",
    "raise",
    "lower",
    "move-left",
    "move-right",
    "move-up",
    "move-down",
    "prompt-previous",
    "prompt-next",
];

/// The action `name` asks for, if it is one of [`NAMES`].
pub fn named(name: &str) -> Option<Action> {
    Some(match name {
        "detach" => Action::Detach,
        "focus-left" => Action::Focus(Dir::Left),
        "focus-right" => Action::Focus(Dir::Right),
        "focus-up" => Action::Focus(Dir::Up),
        "focus-down" => Action::Focus(Dir::Down),
        "zoom" => Action::ToggleZoom,
        "split-right" => Action::Split { beside: true },
        "split-down" => Action::Split { beside: false },
        "close" => Action::Close,
        "resize-left" => Action::Resize(Dir::Left),
        "resize-right" => Action::Resize(Dir::Right),
        "resize-up" => Action::Resize(Dir::Up),
        "resize-down" => Action::Resize(Dir::Down),
        "swap-previous" => Action::Swap { next: false },
        "swap-next" => Action::Swap { next: true },
        "detach-block" => Action::DetachBlock,
        "find" => Action::Find,
        "explorer" => Action::Explorer,
        "pair" => Action::Pair,
        "rerun" => Action::Rerun,
        "cycle" => Action::Cycle,
        "float" => Action::Float,
        "raise" => Action::Stack { top: true },
        "lower" => Action::Stack { top: false },
        "move-left" => Action::Move(Dir::Left),
        "move-right" => Action::Move(Dir::Right),
        "move-up" => Action::Move(Dir::Up),
        "move-down" => Action::Move(Dir::Down),
        "prompt-previous" => Action::Prompt { next: false },
        "prompt-next" => Action::Prompt { next: true },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_an_action_and_none_repeats() {
        let mut seen = Vec::new();
        for name in NAMES {
            let action = named(name).unwrap_or_else(|| panic!("{name} names nothing"));
            assert!(!seen.contains(&action), "{name} repeats an action");
            seen.push(action);
            assert!(
                name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "{name} is not kebab case"
            );
        }
    }

    #[test]
    fn typing_and_the_unknown_key_are_not_actions() {
        assert_eq!(named("input"), None);
        assert_eq!(named("unknown"), None);
        assert_eq!(named(""), None);
    }
}
