//! The `[portfolio]` config section (PT6): paths only. Wheelhouse never
//! writes or widens the operator's read policy, and holds no token.

use super::{Config, Scope};
use rusty_term::config::Config as Settings;

/// Evidence retrieved before this instant is labelled stale by PI; the
/// default labels nothing stale, so Wheelhouse invents no threshold.
const NEVER_STALE: &str = "1970-01-01T00:00:00Z";

/// The config the section names, or the first missing or bad key.
pub fn from_settings(cfg: &Settings) -> Result<Config, String> {
    let get = |key: &str| {
        cfg.hosted("portfolio", key)
            .filter(|v| !v.trim().is_empty())
    };
    let need = |key: &str| get(key).ok_or_else(|| key.to_owned());
    let activity = match (get("sync_config"), get("derived")) {
        (Some(s), Some(d)) => Some((s.into(), d.into())),
        (None, None) => None,
        (Some(_), None) => return Err("derived (needed with sync_config)".into()),
        (None, Some(_)) => return Err("sync_config (needed with derived)".into()),
    };
    Ok(Config {
        cli: need("cli")?.into(),
        database: need("database")?.into(),
        registry_id: need("registry_id")?.to_owned(),
        policy: need("policy")?.into(),
        activity,
        scope: Scope {
            knowledge: String::new(),
            effective: String::new(),
            stale_before: get("stale_before").unwrap_or(NEVER_STALE).to_owned(),
        },
    })
}

impl Config {
    /// This config read as of `secs` since the epoch.
    pub fn at(&self, secs: u64) -> Config {
        let now = rfc3339(secs);
        let scope = Scope {
            knowledge: now.clone(),
            effective: now,
            ..self.scope.clone()
        };
        Config {
            scope,
            ..self.clone()
        }
    }
}

/// `secs` since the epoch as an RFC 3339 UTC time.
pub fn rfc3339(secs: u64) -> String {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Civil date from days since 1970-01-01 (Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(pairs: &[(&str, &str)]) -> Settings {
        let mut c = Settings::default();
        for (k, v) in pairs {
            c.hosted
                .insert(("portfolio".into(), (*k).into()), (*v).into());
        }
        c
    }

    const BASE: [(&str, &str); 4] = [
        ("cli", "/bin/pcli"),
        ("database", "db"),
        ("registry_id", "r"),
        ("policy", "p.json"),
    ];

    #[test]
    fn the_first_missing_key_is_named() {
        assert_eq!(from_settings(&settings(&[])), Err("cli".into()));
        assert_eq!(from_settings(&settings(&BASE[..3])), Err("policy".into()));
        assert_eq!(from_settings(&settings(&[("cli", " ")])), Err("cli".into()));
    }

    #[test]
    fn activity_needs_both_files() {
        let mut a = BASE.to_vec();
        a.push(("sync_config", "s.json"));
        assert!(
            from_settings(&settings(&a))
                .unwrap_err()
                .contains("derived")
        );
        a.push(("derived", "d.json"));
        let c = from_settings(&settings(&a)).unwrap();
        assert_eq!(c.activity, Some(("s.json".into(), "d.json".into())));
        assert_eq!(c.scope.stale_before, NEVER_STALE);
    }

    #[test]
    fn at_stamps_knowledge_and_effective_only() {
        let mut a = BASE.to_vec();
        a.push(("stale_before", "2026-01-01T00:00:00Z"));
        let c = from_settings(&settings(&a)).unwrap().at(86_400 + 3_661);
        assert_eq!(c.scope.knowledge, "1970-01-02T01:01:01Z");
        assert_eq!(c.scope.effective, c.scope.knowledge);
        assert_eq!(c.scope.stale_before, "2026-01-01T00:00:00Z");
    }

    #[test]
    fn rfc3339_known_dates() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_796_940_000), "2026-12-10T22:00:00Z");
    }
}
