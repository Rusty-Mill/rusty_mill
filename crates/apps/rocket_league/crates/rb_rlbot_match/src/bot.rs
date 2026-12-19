use crate::error::ConfigError;
use crate::toml::{self, Doc, Fields};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// The GUI-only `[details]` table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BotDetails {
    pub description: Option<String>,
    pub developer: Option<String>,
    pub language: Option<String>,
    pub tags: Vec<String>,
}

/// A parsed `bot.toml`. Paths are resolved against the file's folder; `root_dir` defaults to it.
#[derive(Debug, Clone, PartialEq)]
pub struct BotConfig {
    pub name: String,
    pub agent_id: String,
    pub root_dir: PathBuf,
    pub run_command: Option<String>,
    pub run_command_linux: Option<String>,
    pub hivemind: bool,
    pub loadout_file: Option<PathBuf>,
    /// `[settings.environment]`: extra environment for the bot process.
    pub environment: BTreeMap<String, String>,
    pub details: BotDetails,
}

/// Parse `src`, resolving relative paths against `base` (the folder holding the file).
pub fn parse_bot(src: &str, base: &Path) -> Result<BotConfig, ConfigError> {
    let doc = toml::parse(src)?;
    doc.expect_kinds(&["settings", "settings.environment", "details"], &[])?;
    let s = section(&doc, "settings")?;
    let join = |p: &str| base.join(p);
    Ok(BotConfig {
        name: s.req_str("name")?.to_string(),
        agent_id: s.req_str("agent_id")?.to_string(),
        root_dir: s.str("root_dir")?.map_or_else(|| base.to_path_buf(), join),
        run_command: s.str("run_command")?.map(String::from),
        run_command_linux: s.str("run_command_linux")?.map(String::from),
        hivemind: s.bool("hivemind", false)?,
        loadout_file: s.str("loadout_file")?.map(join),
        environment: environment(&doc)?,
        details: details(&doc)?,
    })
}

fn section<'a>(doc: &'a Doc, name: &str) -> Result<Fields<'a>, ConfigError> {
    let table = doc.tables.get(name).ok_or_else(|| ConfigError::Missing {
        section: name.into(),
        key: "[settings]",
    })?;
    Ok(Fields {
        section: name.into(),
        table,
    })
}

fn environment(doc: &Doc) -> Result<BTreeMap<String, String>, ConfigError> {
    let Some(t) = doc.tables.get("settings.environment") else {
        return Ok(BTreeMap::new());
    };
    t.iter()
        .map(|(k, v)| match v {
            toml::Value::Str(s) => Ok((k.clone(), s.clone())),
            _ => Err(ConfigError::Invalid {
                section: "settings.environment".into(),
                key: "environment",
                msg: format!("`{k}` must be a string"),
            }),
        })
        .collect()
}

fn details(doc: &Doc) -> Result<BotDetails, ConfigError> {
    let Some(table) = doc.tables.get("details") else {
        return Ok(BotDetails::default());
    };
    let d = Fields {
        section: "details".into(),
        table,
    };
    let opt = |k| d.str(k).map(|v| v.map(String::from));
    Ok(BotDetails {
        description: opt("description")?,
        developer: opt("developer")?,
        language: opt("language")?,
        tags: d.strings("tags")?,
    })
}
