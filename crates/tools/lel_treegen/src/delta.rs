//! The pure delta: 50 GB x scale of additions to a planned tree, from a stream
//! of its own. New units, new byte-identical copies of existing files (groups
//! grow or form) and new same-pixels variants of existing images. Additions
//! only, as the intent says.
//!
//! After a delta the delta's group list is the expected answer: it holds every
//! group, including base groups that grew and base files that gained a copy.

use std::collections::HashMap;

use crate::plan::{
    Content, Entry, FULL_TREE_BYTES, Group, ImageSpec, Kind, MAX_ENTRIES, MatchKind, Plan, Tables,
    file, place, random_unit,
};
use crate::profile::{Profile, ProfileError};
use crate::rng::Rng;

const STREAM_DELTA: u64 = 3;
/// Delta unit indices start here, so their paths and group ids never meet the base's.
pub const DELTA_BASE: u64 = 1 << 40;
const COPY_SHARE: f64 = 0.25;
const VARIANT_SHARE: f64 = 0.15;

/// Plans the delta for `base`, which must be the plan of the same seed, scale
/// and profile, refusing a delta over [`MAX_ENTRIES`].
///
/// # Errors
/// An invalid or mismatched profile, or too many entries.
pub fn plan_delta(base: &Plan, profile: &Profile) -> Result<Plan, ProfileError> {
    plan_delta_limited(base, profile, MAX_ENTRIES)
}

/// [`plan_delta`] with an explicit entry budget: planning stops with an error
/// as soon as the delta holds more than `max_entries` entries.
///
/// # Errors
/// An invalid or mismatched profile, or more than `max_entries` entries.
pub fn plan_delta_limited(
    base: &Plan,
    profile: &Profile,
    max_entries: usize,
) -> Result<Plan, ProfileError> {
    profile.validate()?;
    if profile.digest()? != base.profile().sha256 {
        return Err(ProfileError(
            "the profile does not match the one the base plan was made from".into(),
        ));
    }
    // Far below 2^53; truncation to whole bytes is intended.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let target = (base.scale() * FULL_TREE_BYTES as f64 / 10.0) as u64;
    let tables = Tables::new(profile);
    let kinds: HashMap<u64, MatchKind> =
        base.groups().iter().map(|g| (g.id, g.match_kind)).collect();
    let copyable: Vec<&Entry> = base
        .entries()
        .iter()
        .filter(|e| copyable(e, &kinds))
        .collect();
    let images: Vec<&Entry> = base
        .entries()
        .iter()
        .filter(|e| variantable(e, &kinds))
        .collect();
    let mut groups = base.groups().to_vec();
    let mut index_of: HashMap<u64, usize> =
        groups.iter().enumerate().map(|(i, g)| (g.id, i)).collect();
    // Base files that joined a group formed during this delta.
    let mut joined: HashMap<&str, u64> = HashMap::new();
    let mut added: Vec<Entry> = Vec::new();
    let mut bytes = 0u64;
    let mut i = 0u64;
    while bytes < target {
        let index = DELTA_BASE + i;
        let mut rng = Rng::keyed(base.seed(), STREAM_DELTA, i);
        let pick = rng.unit();
        let mut from: Option<&str> = None;
        let (entries, change) = if pick < COPY_SHARE && !copyable.is_empty() {
            let orig = pick_one(&copyable, &mut rng);
            from = Some(orig.path.as_str());
            let group = orig
                .group
                .or_else(|| joined.get(orig.path.as_str()).copied());
            copy_of(orig, group, index, profile, &tables, &mut rng)
        } else if pick < COPY_SHARE + VARIANT_SHARE && !images.is_empty() {
            let orig = pick_one(&images, &mut rng);
            from = Some(orig.path.as_str());
            let group = orig
                .group
                .or_else(|| joined.get(orig.path.as_str()).copied());
            variant_of(orig, group, index, profile, &tables, &mut rng)
        } else {
            let unit = random_unit(index, profile, &tables, &mut rng);
            (unit.entries, unit.group.map(Change::New))
        };
        bytes += entries.iter().map(|e| e.size).sum::<u64>();
        added.extend(entries);
        if let (Some(orig), Some(Change::New(g))) = (from, &change) {
            joined.insert(orig, g.id);
        }
        apply(change, &mut groups, &mut index_of);
        i += 1;
        if added.len() > max_entries {
            return Err(ProfileError(format!(
                "delta exceeds {max_entries} entries before reaching {target} bytes; \
                 lower the scale or use a profile with larger files"
            )));
        }
    }
    Ok(Plan::new(
        base.seed(),
        base.scale(),
        base.profile().clone(),
        added,
        groups,
    ))
}

/// How a delta unit changes the expected groups.
enum Change {
    /// A new group.
    New(Group),
    /// `member` joins group `id`; `keeper` replaces its keeper when set.
    Join {
        id: u64,
        member: String,
        keeper: Option<String>,
    },
}

fn apply(change: Option<Change>, groups: &mut Vec<Group>, index_of: &mut HashMap<u64, usize>) {
    match change {
        None => {}
        Some(Change::New(g)) => {
            index_of.insert(g.id, groups.len());
            groups.push(g);
        }
        Some(Change::Join { id, member, keeper }) => {
            let g = &mut groups[index_of[&id]];
            g.members.push(member);
            if keeper.is_some() {
                g.keeper = keeper;
            }
        }
    }
}

fn pick_one<'a>(from: &[&'a Entry], rng: &mut Rng) -> &'a Entry {
    // An index below `from.len()`.
    #[allow(clippy::cast_possible_truncation)]
    let i = rng.below(from.len() as u64) as usize;
    from[i]
}

/// A random-unit opaque file that is unique or in a byte-identical group.
/// Images only gain variants, so no file sits in both kinds of group.
fn copyable(e: &Entry, kinds: &HashMap<u64, MatchKind>) -> bool {
    in_random_unit(e)
        && matches!(e.content, Content::Opaque { .. })
        && e.group
            .is_none_or(|g| kinds.get(&g) == Some(&MatchKind::Identical))
}

/// A random-unit image that is single or in a same-pixels group.
fn variantable(e: &Entry, kinds: &HashMap<u64, MatchKind>) -> bool {
    in_random_unit(e)
        && matches!(e.content, Content::Image(_))
        && e.group
            .is_none_or(|g| kinds.get(&g) == Some(&MatchKind::SamePixels))
}

fn in_random_unit(e: &Entry) -> bool {
    e.kind == Kind::File && (e.path.starts_with("nas/") || e.path.starts_with("local/d"))
}

fn ext_of(path: &str) -> &str {
    path.rsplit_once('.').map_or("bin", |(_, x)| x)
}

fn copy_of(
    orig: &Entry,
    group: Option<u64>,
    index: u64,
    p: &Profile,
    t: &Tables,
    rng: &mut Rng,
) -> (Vec<Entry>, Option<Change>) {
    let path = format!("{}/copy.{}", place(index, p, t, rng), ext_of(&orig.path));
    let copy = file(path.clone(), orig.size, orig.content.clone(), None);
    let change = match group {
        Some(id) => Change::Join {
            id,
            member: path,
            keeper: None,
        },
        None => Change::New(Group {
            id: index,
            match_kind: MatchKind::Identical,
            members: vec![orig.path.clone(), path],
            keeper: None,
        }),
    };
    (vec![copy], Some(change))
}

fn variant_of(
    orig: &Entry,
    group: Option<u64>,
    index: u64,
    p: &Profile,
    t: &Tables,
    rng: &mut Rng,
) -> (Vec<Entry>, Option<Change>) {
    let Content::Image(spec) = orig.content else {
        return (Vec::new(), None);
    };
    // A single poorest original gains a richer variant, which becomes the keeper;
    // otherwise the variant is poorest and the keeper stays.
    let richness = u8::from(group.is_none() && spec.richness == 0);
    let new = ImageSpec {
        meta: rng.next_u64(),
        richness,
        ..spec
    };
    let path = format!("{}/variant.{}", place(index, p, t, rng), ext_of(&orig.path));
    let entry = file(path.clone(), new.size(), Content::Image(new), None);
    let change = match group {
        Some(id) => Change::Join {
            id,
            member: path,
            keeper: None,
        },
        None => {
            let keeper = if richness > spec.richness {
                path.clone()
            } else {
                orig.path.clone()
            };
            Change::New(Group {
                id: index,
                match_kind: MatchKind::SamePixels,
                members: vec![orig.path.clone(), path],
                keeper: Some(keeper),
            })
        }
    };
    (vec![entry], Some(change))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::plan::plan;

    fn base_and_delta(seed: u64, scale: f64) -> (Plan, Plan) {
        let p = Profile::default();
        let base = plan(seed, scale, &p).expect("plan");
        let delta = plan_delta(&base, &p).expect("delta");
        (base, delta)
    }

    #[test]
    fn delta_stops_at_its_entry_budget() {
        let p = Profile::default();
        let base = plan(23, 0.001, &p).expect("plan");
        let err = plan_delta_limited(&base, &p, 3).expect_err("over budget");
        assert!(err.0.contains("exceeds 3 entries"), "{}", err.0);
    }

    #[test]
    fn delta_refuses_another_profile() {
        let base = plan(22, 0.001, &Profile::default()).expect("plan");
        let other = Profile {
            nas_share: 0.5,
            ..Profile::default()
        };
        assert!(plan_delta(&base, &other).is_err());
    }

    #[test]
    fn delta_is_deterministic_and_about_a_tenth() {
        let (base, delta) = base_and_delta(21, 0.02);
        assert_eq!(delta, base_and_delta(21, 0.02).1);
        let target = 1_000_000_000;
        assert!(
            delta.bytes() >= target && delta.bytes() < target * 3,
            "{}",
            delta.bytes()
        );
        assert!(delta.entries().len() < base.entries().len());
    }

    #[test]
    fn delta_only_adds_new_paths() {
        let (base, delta) = base_and_delta(22, 0.02);
        let old: HashSet<&str> = base.entries().iter().map(|e| e.path.as_str()).collect();
        assert!(
            delta
                .entries()
                .iter()
                .all(|e| !old.contains(e.path.as_str()))
        );
        let mut seen = HashSet::new();
        assert!(delta.entries().iter().all(|e| seen.insert(e.path.as_str())));
    }

    #[test]
    fn groups_grow_and_form_and_stay_consistent() {
        let (base, delta) = base_and_delta(23, 0.05);
        assert!(
            delta.groups().len() > base.groups().len(),
            "new groups formed"
        );
        let grew = base
            .groups()
            .iter()
            .zip(delta.groups())
            .filter(|(a, b)| b.members.len() > a.members.len())
            .count();
        assert!(grew > 0, "some base group grew");
        assert!(
            base.groups()
                .iter()
                .zip(delta.groups())
                .all(|(a, b)| a.id == b.id && b.members.starts_with(&a.members))
        );
        let all: HashMap<&str, &Entry> = base
            .entries()
            .iter()
            .chain(delta.entries())
            .map(|e| (e.path.as_str(), e))
            .collect();
        for g in delta.groups() {
            let contents: Vec<&Content> =
                g.members.iter().map(|m| &all[m.as_str()].content).collect();
            match g.match_kind {
                MatchKind::Identical => {
                    assert!(contents.windows(2).all(|w| w[0] == w[1]), "group {}", g.id)
                }
                MatchKind::SamePixels => {
                    let px: HashSet<u64> = contents
                        .iter()
                        .map(|c| match c {
                            Content::Image(s) => s.pixels,
                            other => panic!("not an image: {other:?}"),
                        })
                        .collect();
                    assert_eq!(px.len(), 1, "group {}", g.id);
                    let best = contents.iter().filter_map(|c| match c {
                        Content::Image(s) => Some(s.richness),
                        _ => None,
                    });
                    let keeper = g.keeper.as_deref().map(|k| &all[k].content);
                    assert!(
                        matches!(keeper, Some(Content::Image(s)) if Some(s.richness) == best.max())
                    );
                }
            }
        }
    }
}
