//! What the window remembers, and the `mount` command it stands for.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use rusty_json::Value;

use crate::cli;

/// The drive letters a mount can use: `D` through `Z`.
pub const LETTERS: [char; 23] = {
    let mut all = ['D'; 23];
    let mut i = 0;
    while i < all.len() {
        all[i] = (b'D' + i as u8) as char;
        i += 1;
    }
    all
};

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub store: Option<PathBuf>,
    pub drive: char,
    /// The project whose ADRs to show; none when empty.
    pub project: String,
    /// What fetches the ADRs: `wiki-adr.cmd` or `rusty-remind-me`.
    pub program: Option<PathBuf>,
    /// Editing, and replaying held drafts, are chosen for each mount: neither is
    /// saved, and both reset when a store is chosen or a mount ends.
    pub write: bool,
    pub replay: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            store: None,
            drive: 'X',
            project: String::new(),
            program: None,
            write: false,
            replay: false,
        }
    }
}

impl Settings {
    /// The arguments of the `mount` these settings describe, or what is missing.
    pub fn mount_args(&self) -> Result<Vec<OsString>, &'static str> {
        let store = self
            .store
            .as_ref()
            .ok_or("Drop a store (.db) on the window")?;
        let mut args: Vec<OsString> = vec!["mount".into(), store.into()];
        args.push(format!("{}:", self.drive).into());
        if self.write {
            args.push("--write".into());
            if self.replay {
                args.push("--replay-drafts".into());
            }
        }
        match (self.project.as_str(), &self.program) {
            ("", _) => Ok(args),
            (_, None) => Err("Drop the ADR fetch program (.cmd or .exe) on the window"),
            (project, Some(program)) => {
                args.extend(["--adr".into(), project.into()]);
                args.extend(["--remind-me".into(), program.into()]);
                Ok(args)
            }
        }
    }

    /// Takes a dropped file as the store or the fetch program, by its extension.
    pub fn drop_file(&mut self, path: PathBuf) -> Result<(), String> {
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        match extension.to_ascii_lowercase().as_str() {
            "db" | "sqlite" => {
                self.store = Some(path);
                self.read_only();
            }
            "cmd" | "bat" | "exe" => self.program = Some(path),
            _ => {
                return Err(format!(
                    "{}: drop a .db store, or a .cmd or .exe fetch program",
                    path.display()
                ));
            }
        }
        Ok(())
    }

    /// Back to the safe default: no editing, held drafts stay held.
    pub fn read_only(&mut self) {
        self.write = false;
        self.replay = false;
    }

    pub fn toggle_write(&mut self) {
        let write = !self.write;
        self.read_only();
        self.write = write;
    }

    /// Takes pasted text as the project name.
    pub fn set_project(&mut self, pasted: &str) -> Result<(), String> {
        let name = pasted.trim();
        let name = cli::plain(name).ok_or("The clipboard holds no project name")?;
        self.project = name.to_owned();
        Ok(())
    }

    /// Takes `letter` as the drive if a mount can use it (`D` through `Z`).
    pub fn set_drive(&mut self, letter: char) {
        if LETTERS.contains(&letter) {
            self.drive = letter;
        }
    }

    pub fn to_json(&self) -> String {
        let text = |path: &Option<PathBuf>| {
            let text = path.as_deref().and_then(Path::to_str);
            Value::from(text.unwrap_or(""))
        };
        let mut all = Value::object();
        all.insert("store", text(&self.store));
        all.insert("drive", self.drive.to_string().as_str());
        all.insert("project", self.project.as_str());
        all.insert("program", text(&self.program));
        all.to_json_string()
    }

    /// Reads what [`to_json`](Self::to_json) wrote; anything missing or wrong
    /// keeps its default, since the file may be edited by hand.
    pub fn from_json(json: &str) -> Self {
        let mut settings = Self::default();
        let Ok(all) = Value::parse(json) else {
            return settings;
        };
        let text = |key| all.get(key).and_then(Value::as_str).unwrap_or("");
        let path = |key| Some(PathBuf::from(text(key))).filter(|p| !p.as_os_str().is_empty());
        settings.store = path("store");
        settings.program = path("program");
        if let Some(drive @ 'D'..='Z') = text("drive").chars().next() {
            settings.drive = drive;
        }
        settings.project = cli::plain(text("project")).unwrap_or("").to_owned();
        settings
    }
}

/// `%APPDATA%\rusty_wiki\ui.json`, or the same under the XDG config folder.
pub fn file(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |key| env(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    let folder = set("APPDATA")
        .or_else(|| set("XDG_CONFIG_HOME"))
        .or_else(|| set("HOME").map(|home| home.join(".config")))?;
    Some(folder.join("rusty_wiki").join("ui.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Settings {
        Settings {
            store: Some("notes.db".into()),
            drive: 'R',
            project: "AAMS".into(),
            program: Some("wiki-adr.cmd".into()),
            write: true,
            replay: true,
        }
    }

    fn words(settings: &Settings) -> String {
        let args = settings.mount_args().expect("args");
        let words: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
        words.join(" ")
    }

    #[test]
    fn builds_a_command_the_parser_takes() {
        assert_eq!(
            words(&full()),
            "mount notes.db R: --write --replay-drafts --adr AAMS --remind-me wiki-adr.cmd"
        );
        let plain = Settings {
            store: Some("n.db".into()),
            replay: true,
            program: Some("p.cmd".into()),
            ..Settings::default()
        };
        // Replay only with writing, and no ADRs without a project.
        assert_eq!(words(&plain), "mount n.db X:");
        for settings in [full(), plain] {
            let args = settings.mount_args().expect("args");
            let args: Vec<String> = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            assert!(cli::parse(&args).is_ok(), "{args:?}");
        }
    }

    #[test]
    fn says_what_is_missing() {
        assert!(Settings::default().mount_args().is_err());
        let no_program = Settings {
            program: None,
            ..full()
        };
        assert!(no_program.mount_args().is_err());
    }

    #[test]
    fn takes_dropped_files_and_pasted_names_by_their_shape() {
        let mut settings = Settings::default();
        settings.drop_file("a/N.DB".into()).expect("store");
        settings.drop_file("b/fetch.cmd".into()).expect("program");
        assert!(settings.drop_file("c/notes.md".into()).is_err());
        assert_eq!(settings.store, Some("a/N.DB".into()));
        assert_eq!(settings.program, Some("b/fetch.cmd".into()));
        settings.set_project("  rusty-remind-me\n").expect("name");
        for bad in ["", "two words", "a;b", "../x"] {
            assert!(settings.set_project(bad).is_err(), "{bad:?}");
        }
        assert_eq!(settings.project, "rusty-remind-me");
    }

    #[test]
    fn editing_and_replay_are_chosen_again_for_each_store() {
        let mut settings = full();
        settings.drop_file("other.db".into()).expect("store");
        assert!(!settings.write && !settings.replay);
        let mut settings = full();
        settings.drop_file("fetch.cmd".into()).expect("program");
        assert!(settings.replay, "a new fetch program is not a new store");
        settings.toggle_write();
        settings.toggle_write();
        assert!(settings.write && !settings.replay);
    }

    #[test]
    fn only_d_through_z_can_be_the_drive() {
        let mut settings = Settings::default();
        assert_eq!((LETTERS[0], LETTERS[22], LETTERS.len()), ('D', 'Z', 23));
        for letter in ['E', 'Z', 'D'] {
            settings.set_drive(letter);
            assert_eq!(settings.drive, letter);
        }
        for letter in ['C', 'A', 'e', '7', '\u{1F600}'] {
            settings.set_drive(letter);
            assert_eq!(settings.drive, 'D', "{letter}");
        }
    }

    #[test]
    fn survives_a_round_trip_and_a_damaged_file() {
        let mut restored = full();
        restored.read_only();
        assert_eq!(Settings::from_json(&full().to_json()), restored);
        let old = r#"{"write":true,"replay":true}"#;
        assert_eq!(Settings::from_json(old), Settings::default());
        assert_eq!(Settings::from_json("not json"), Settings::default());
        let odd = r#"{"drive":"7","project":"a b","write":"yes","store":""}"#;
        assert_eq!(Settings::from_json(odd), Settings::default());
    }

    #[test]
    fn the_file_lives_in_the_users_config_folder() {
        let under = |key: &str| {
            let key = key.to_owned();
            file(move |k| (k == key).then(|| "base".into()))
        };
        let in_base = |middle: &str| Some(Path::new("base").join(middle).join("ui.json"));
        assert_eq!(under("APPDATA"), in_base("rusty_wiki"));
        assert_eq!(under("HOME"), in_base(".config/rusty_wiki"));
        assert_eq!(under("OTHER"), None);
    }
}
