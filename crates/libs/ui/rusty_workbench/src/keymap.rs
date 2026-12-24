//! Keybindings: the default chord of each command, and what a user's
//! overrides change.

use crate::chord::Chord;
use crate::command::Registry;
use std::collections::HashMap;
use std::fmt;

/// Something in the defaults or the overrides that could not be applied. The
/// rest still applies; each is returned so a screen can say so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// A binding names a command that is not registered.
    UnknownCommand { chord: Chord, id: String },
    /// Two defaults bind one chord; the first stays.
    DefaultConflict {
        chord: Chord,
        kept: &'static str,
        dropped: &'static str,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCommand { chord, id } => write!(f, "{chord}: no command `{id}`"),
            Self::DefaultConflict {
                chord,
                kept,
                dropped,
            } => {
                write!(
                    f,
                    "{chord} is bound to both `{kept}` and `{dropped}`; `{kept}` stays"
                )
            }
        }
    }
}

/// Which command each chord runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keymap(HashMap<Chord, &'static str>);

impl Keymap {
    /// The keymap of `defaults` with `overrides` on top. An override of
    /// `Some(id)` binds the chord to that command, replacing what it did;
    /// `None` unbinds it. A binding to a command `registry` lacks is left
    /// out and reported, never dropped silently.
    pub fn new(
        registry: &Registry,
        defaults: &[(Chord, &'static str)],
        overrides: &[(Chord, Option<String>)],
    ) -> (Self, Vec<Problem>) {
        let mut map: HashMap<Chord, &'static str> = HashMap::new();
        let mut problems = Vec::new();
        for &(chord, id) in defaults {
            let Some(command) = registry.get(id) else {
                problems.push(Problem::UnknownCommand {
                    chord,
                    id: id.to_owned(),
                });
                continue;
            };
            match map.get(&chord) {
                Some(&kept) => problems.push(Problem::DefaultConflict {
                    chord,
                    kept,
                    dropped: command.id,
                }),
                None => {
                    map.insert(chord, command.id);
                }
            }
        }
        for (chord, id) in overrides {
            match id.as_deref().map(|id| (id, registry.get(id))) {
                None => {
                    map.remove(chord);
                }
                Some((_, Some(command))) => {
                    map.insert(*chord, command.id);
                }
                Some((id, None)) => problems.push(Problem::UnknownCommand {
                    chord: *chord,
                    id: id.to_owned(),
                }),
            }
        }
        (Self(map), problems)
    }

    /// The command `chord` runs, if it is bound.
    pub fn command(&self, chord: Chord) -> Option<&'static str> {
        self.0.get(&chord).copied()
    }

    /// Every chord bound to `id`, in a stable order, for a menu to show.
    pub fn chords_for(&self, id: &str) -> Vec<Chord> {
        let mut chords: Vec<Chord> = self
            .0
            .iter()
            .filter(|(_, bound)| **bound == id)
            .map(|(chord, _)| *chord)
            .collect();
        chords.sort_by_key(|c| c.to_string());
        chords
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;

    fn registry() -> Registry {
        Registry::new([
            Command {
                id: "file.save",
                title: "Save",
            },
            Command {
                id: "file.open",
                title: "Open",
            },
        ])
        .expect("unique ids")
    }

    fn chord(text: &str) -> Chord {
        text.parse().expect("a chord")
    }

    fn defaults() -> Vec<(Chord, &'static str)> {
        vec![
            (chord("ctrl+s"), "file.save"),
            (chord("ctrl+o"), "file.open"),
        ]
    }

    #[test]
    fn defaults_bind_and_lookups_find() {
        let (keys, problems) = Keymap::new(&registry(), &defaults(), &[]);
        assert!(problems.is_empty());
        assert_eq!(keys.command(chord("ctrl+s")), Some("file.save"));
        assert_eq!(keys.command(chord("ctrl+x")), None);
        assert_eq!(keys.chords_for("file.open"), vec![chord("ctrl+o")]);
    }

    #[test]
    fn an_override_rebinds_adds_or_unbinds() {
        let overrides = [
            (chord("ctrl+s"), Some("file.open".to_owned())),
            (chord("f2"), Some("file.save".to_owned())),
            (chord("ctrl+o"), None),
        ];
        let (keys, problems) = Keymap::new(&registry(), &defaults(), &overrides);
        assert!(problems.is_empty());
        assert_eq!(keys.command(chord("ctrl+s")), Some("file.open"));
        assert_eq!(keys.command(chord("f2")), Some("file.save"));
        assert_eq!(keys.command(chord("ctrl+o")), None);
        assert_eq!(keys.chords_for("file.save"), vec![chord("f2")]);
    }

    #[test]
    fn unknown_commands_and_default_conflicts_are_reported_not_dropped_silently() {
        let mut defaults = defaults();
        defaults.push((chord("ctrl+s"), "file.open"));
        defaults.push((chord("ctrl+q"), "app.quit"));
        let overrides = [(chord("f9"), Some("nope".to_owned()))];
        let (keys, problems) = Keymap::new(&registry(), &defaults, &overrides);
        assert_eq!(
            keys.command(chord("ctrl+s")),
            Some("file.save"),
            "the first stays"
        );
        assert_eq!(keys.command(chord("ctrl+q")), None);
        assert_eq!(keys.command(chord("f9")), None);
        assert_eq!(
            problems,
            vec![
                Problem::DefaultConflict {
                    chord: chord("ctrl+s"),
                    kept: "file.save",
                    dropped: "file.open"
                },
                Problem::UnknownCommand {
                    chord: chord("ctrl+q"),
                    id: "app.quit".into()
                },
                Problem::UnknownCommand {
                    chord: chord("f9"),
                    id: "nope".into()
                },
            ]
        );
        assert!(problems[2].to_string().contains("no command `nope`"));
    }
}
