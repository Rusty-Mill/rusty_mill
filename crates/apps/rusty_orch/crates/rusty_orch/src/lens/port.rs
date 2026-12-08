//! The LEL manifest port (#723, spec `lel-manifest-spec.md`), kept in
//! `rusty_orch` so orch has one `ai_env_manifest` edge (D56): which Factory
//! domains each lens may load. Pure: an adapter reads the file, the check is
//! `ai_env_manifest`'s, and this module only applies the result.

use ai_env_manifest::Manifest;
use orch_lens::compose::Limits;

/// Where the manifest comes from. `Ok(None)` is no manifest: today's
/// behaviour, every lens loads every mapped domain.
pub trait ManifestSource {
    /// The parsed manifest, `None` when there is none, an error when there
    /// is one and it cannot be read or parsed.
    fn load(&self) -> Result<Option<Manifest>, String>;
}

/// The manifest's budget as compose limits.
pub fn limits(m: &Manifest) -> Limits {
    Limits {
        file_bytes: m.budget.file_bytes,
        total_bytes: m.budget.prompt_bytes,
    }
}

/// The claim `domains` a lens may load. With no manifest, all of them. With
/// one, only those the lens lists; a lens it does not list loads none (it
/// still gets its prompt and `DOMAIN.md`).
pub fn allowed(manifest: Option<&Manifest>, lens: &str, domains: &[String]) -> Vec<String> {
    let Some(m) = manifest else {
        return domains.to_vec();
    };
    let ok = m.domains_for(lens);
    domains
        .iter()
        .filter(|d| ok.contains(d.as_str()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        Manifest::parse(
            r#"{"version":1,"budget":{"prompt_bytes":1000,"file_bytes":500},
                "lenses":[{"id":"architect","domains":["rust","terminal"]}]}"#,
        )
        .expect("parses")
    }

    fn doms(d: &[&str]) -> Vec<String> {
        d.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn no_manifest_allows_every_domain() {
        assert_eq!(allowed(None, "any", &doms(&["gpu"])), doms(&["gpu"]));
    }

    #[test]
    fn a_listed_lens_loads_only_its_domains() {
        let m = manifest();
        let got = allowed(Some(&m), "architect", &doms(&["rust", "terminal", "gpu"]));
        assert_eq!(got, doms(&["rust", "terminal"]));
    }

    #[test]
    fn an_unlisted_lens_loads_nothing() {
        let m = manifest();
        assert!(allowed(Some(&m), "research", &doms(&["rust"])).is_empty());
    }

    #[test]
    fn the_budget_becomes_compose_limits() {
        let l = limits(&manifest());
        assert_eq!((l.file_bytes, l.total_bytes), (500, 1000));
    }
}
