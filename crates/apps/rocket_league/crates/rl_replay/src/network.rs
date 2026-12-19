//! The network stream: resolve the object and net-cache tables into per-class
//! lookups, then decode `NumFrames` frames of actor spawns, updates and
//! deletions (`replay-file-format.md` §4.1, §4.2).

use std::collections::HashMap;

use crate::attribute::{Decoder, ProductIds, Tag};
use crate::bits::BitReader;
use crate::data::{Spawn, ATTRIBUTES, PARENT_CLASSES, SPAWN_STATS};
use crate::error::{Error, Fault};
use crate::header::{Header, Property};
use crate::model::{
    ActorId, Frame, NewActor, ObjectId, Rotation, StreamId, Trajectory, UpdatedAttribute, Vector3i,
};
use crate::tables::Tables;

/// Channel count when the header omits `MaxChannels`.
const DEFAULT_MAX_CHANNELS: u64 = 1023;
/// Builds from this one write `QWordString` attributes as text.
const RL_223_BUILD: &str = "221120.42953.406184";

/// A property of a class: its attribute type (`None` if this parser cannot
/// decode it) and its object id.
#[derive(Debug, Clone, Copy)]
struct Prop {
    tag: Option<Tag>,
    object: ObjectId,
}

/// A class's full property set, inherited properties included.
struct ClassProps {
    max_stream_id: u64,
    props: HashMap<i32, Prop>,
}

/// Everything the frame loop looks up by object id.
struct Plan {
    spawns: Vec<Spawn>,
    classes: HashMap<ObjectId, ClassProps>,
}

fn int_property(header: &Header, name: &'static str) -> Option<i32> {
    match header.get(name)? {
        Property::Int(v) => Some(*v),
        _ => None,
    }
}

fn text_property<'a>(header: &'a Header, name: &str) -> Option<&'a str> {
    match header.get(name)? {
        Property::Str(s) | Property::Name(s) => Some(s),
        _ => None,
    }
}

fn parents() -> HashMap<&'static str, &'static str> {
    PARENT_CLASSES.iter().copied().collect()
}

/// Level-placed instances (`Stadium_P.TheWorld:PersistentLevel.CrowdActor_TA_3`)
/// share their class's `PARENT_CLASSES` entry.
fn normalize(name: &str) -> &str {
    const PREFIX: &str = "TheWorld:PersistentLevel.";
    const SHARED: [&str; 6] = [
        "TheWorld:PersistentLevel.CrowdActor_TA",
        "TheWorld:PersistentLevel.CrowdManager_TA",
        "TheWorld:PersistentLevel.VehiclePickup_Boost_TA",
        "TheWorld:PersistentLevel.InMapScoreboard_TA",
        "TheWorld:PersistentLevel.BreakOutActor_Platform_TA",
        "TheWorld:PersistentLevel.PlayerStart_Platform_TA",
    ];
    if name.len() <= SHARED[0].len() {
        return name;
    }
    // The level may be prefixed by a stadium: `stadium_p.TheWorld:...`.
    let rest = name.strip_prefix(PREFIX).or_else(|| {
        let (_, suffix) = name.split_once('.')?;
        suffix.strip_prefix(PREFIX)
    });
    let Some(rest) = rest else { return name };
    SHARED
        .into_iter()
        .find(|shared| rest.starts_with(&shared[PREFIX.len()..]))
        .unwrap_or(name)
}

/// Name lookups over the object table.
struct Objects<'a> {
    first: HashMap<&'a str, ObjectId>,
    parents: HashMap<&'static str, &'static str>,
}

impl<'a> Objects<'a> {
    fn new(names: &'a [String]) -> Self {
        let mut first = HashMap::new();
        for (i, name) in names.iter().enumerate() {
            first.entry(name.as_str()).or_insert(ObjectId(i as i32));
        }
        Objects {
            first,
            parents: parents(),
        }
    }

    fn id(&self, name: &str) -> Option<ObjectId> {
        self.first.get(name).copied()
    }

    /// `name`, then its parent class and so on, keeping those present in the
    /// object table. Stops at the first name with no known parent *without*
    /// yielding it, as boxcars does: the root class never has properties.
    fn hierarchy(&self, name: &str) -> Vec<ObjectId> {
        let mut out = Vec::new();
        let mut current = name;
        while let Some(&parent) = self.parents.get(normalize(current)) {
            out.extend(self.id(current));
            current = parent;
        }
        out
    }
}

impl Plan {
    fn new(tables: &Tables) -> Result<Plan, Error> {
        let objects = Objects::new(&tables.objects);
        let spawns = spawn_table(&tables.objects, &objects);
        let own = own_properties(tables)?;
        let classes = class_properties(&tables.objects, &objects, &own);
        Ok(Plan { spawns, classes })
    }
}

/// Each object's spawn trajectory: its own entry, or its nearest ancestor's.
fn spawn_table(names: &[String], objects: &Objects<'_>) -> Vec<Spawn> {
    let mut spawns: Vec<Option<Spawn>> = vec![None; names.len()];
    for (name, spawn) in SPAWN_STATS {
        if let Some(id) = objects.id(name) {
            spawns[id.0 as usize] = Some(*spawn);
        }
    }
    for name in names {
        let mut unresolved = Vec::new();
        let mut found = Spawn::None;
        for id in objects.hierarchy(name) {
            match spawns[id.0 as usize] {
                Some(spawn) => {
                    found = spawn;
                    break;
                }
                None => unresolved.push(id),
            }
        }
        for id in unresolved {
            spawns[id.0 as usize] = Some(found);
        }
    }
    spawns
        .into_iter()
        .map(|s| s.unwrap_or(Spawn::None))
        .collect()
}

/// The properties each class's net cache lists itself, by class object id.
fn own_properties(tables: &Tables) -> Result<HashMap<ObjectId, Vec<(i32, Prop)>>, Error> {
    let tags: HashMap<&str, Tag> = ATTRIBUTES.iter().copied().collect();
    let mut own: HashMap<ObjectId, Vec<(i32, Prop)>> = HashMap::new();
    for cache in &tables.net_cache {
        let entry = own.entry(ObjectId(cache.object_ind)).or_default();
        for p in &cache.properties {
            let name = usize::try_from(p.object_ind)
                .ok()
                .and_then(|i| tables.objects.get(i))
                .ok_or(Error::ObjectIndex {
                    what: "net cache property",
                    index: p.object_ind,
                })?;
            let prop = Prop {
                tag: tags.get(name.as_str()).copied(),
                object: ObjectId(p.object_ind),
            };
            entry.push((p.stream_id, prop));
        }
    }
    Ok(own)
}

/// Fold each class's own properties under its descendants', parent first so a
/// child's definition of a stream id wins.
fn class_properties(
    names: &[String],
    objects: &Objects<'_>,
    own: &HashMap<ObjectId, Vec<(i32, Prop)>>,
) -> HashMap<ObjectId, ClassProps> {
    let mut resolved: HashMap<ObjectId, HashMap<i32, Prop>> = HashMap::new();
    for name in names {
        let mut unresolved = Vec::new();
        let mut inherited: Vec<(i32, Prop)> = Vec::new();
        for id in objects.hierarchy(name) {
            match resolved.get(&id) {
                Some(done) => {
                    inherited.extend(done.iter().map(|(k, v)| (*k, *v)));
                    break;
                }
                None => unresolved.push(id),
            }
        }
        for id in unresolved.into_iter().rev() {
            inherited.extend(own.get(&id).into_iter().flatten().copied());
            resolved.insert(id, inherited.iter().copied().collect());
        }
    }
    resolved
        .into_iter()
        .map(|(id, props)| {
            let max = props.keys().copied().max().map_or(2, i64::from) + 1;
            (
                id,
                ClassProps {
                    max_stream_id: max.max(0) as u64,
                    props,
                },
            )
        })
        .collect()
}

/// Decode every frame of `network`.
pub(crate) fn decode(
    header: &Header,
    tables: &Tables,
    network: &[u8],
) -> Result<Vec<Frame>, Error> {
    let frames_len =
        int_property(header, "NumFrames").ok_or(Error::MissingProperty { name: "NumFrames" })?;
    let frames_len = usize::try_from(frames_len)
        .ok()
        .filter(|&n| n <= network.len())
        .ok_or(Error::BadLength {
            what: "NumFrames",
            offset: 0,
            value: frames_len.into(),
        })?;
    let version = (
        header.engine_version,
        header.licensee_version,
        header.net_version.unwrap_or(0),
    );
    let objects = Objects::new(&tables.objects);
    let product = |name| objects.id(name).unwrap_or(ObjectId(0));
    let decoder = Decoder {
        version,
        products: ProductIds {
            color: product("TAGame.ProductAttribute_UserColor_TA"),
            painted: product("TAGame.ProductAttribute_Painted_TA"),
            title: product("TAGame.ProductAttribute_TitleID_TA"),
            special_edition: product("TAGame.ProductAttribute_SpecialEdition_TA"),
            team_edition: product("TAGame.ProductAttribute_TeamEdition_TA"),
        },
        is_rl_223: text_property(header, "BuildVersion").is_some_and(|b| b >= RL_223_BUILD),
    };
    let run = Run {
        plan: Plan::new(tables)?,
        decoder,
        max_channels: int_property(header, "MaxChannels")
            .map_or(DEFAULT_MAX_CHANNELS, |m| m.max(0) as u64),
        names_ids: version >= (868, 20, 0)
            || (version >= (868, 14, 0) && text_property(header, "MatchType") != Some("Lan")),
    };
    run.frames(network, frames_len)
}

struct Run {
    plan: Plan,
    decoder: Decoder,
    max_channels: u64,
    /// Whether spawns carry a name id.
    names_ids: bool,
}

/// A live actor: the object it spawned as.
type Actors = HashMap<i32, ObjectId>;

impl Run {
    fn frames(&self, network: &[u8], frames_len: usize) -> Result<Vec<Frame>, Error> {
        let mut r = BitReader::new(network);
        let mut actors = Actors::new();
        let mut frames = Vec::new();
        while frames.len() < frames_len {
            let frame = frames.len();
            let at = |bit, fault| Error::Network { frame, bit, fault };
            // A stream that stops before `NumFrames` frames, with no end
            // marker, was cut short.
            if r.is_empty() {
                return Err(at(r.position(), Fault::Truncated { what: "frame" }));
            }
            match self.frame(&mut r, &mut actors) {
                Ok(Some(frame)) => frames.push(frame),
                Ok(None) => break,
                Err(f) => return Err(at(r.position(), f)),
            }
        }
        Ok(frames)
    }

    /// One frame, or `None` at the all-zero end marker.
    fn frame(&self, r: &mut BitReader<'_>, actors: &mut Actors) -> Result<Option<Frame>, Fault> {
        let time = r.read_f32("frame time")?;
        check_time("time", time)?;
        let delta = r.read_f32("frame delta")?;
        check_time("delta", delta)?;
        if time == 0.0 && delta == 0.0 {
            return Ok(None);
        }
        let mut frame = Frame {
            time,
            delta,
            new_actors: Vec::new(),
            deleted_actors: Vec::new(),
            updated_actors: Vec::new(),
        };
        while r.read_bit("actor flag")? {
            let id = r.read_max(self.max_channels, "actor id")? as i32;
            if !r.read_bit("actor alive")? {
                actors.remove(&id);
                frame.deleted_actors.push(ActorId(id));
            } else if r.read_bit("actor is new")? {
                let actor = self.new_actor(r, ActorId(id))?;
                actors.insert(id, actor.object_id);
                frame.new_actors.push(actor);
            } else {
                let object = *actors.get(&id).ok_or(Fault::MissingActor { actor: id })?;
                self.updates(r, id, object, &mut frame.updated_actors)?;
            }
        }
        Ok(Some(frame))
    }

    fn new_actor(&self, r: &mut BitReader<'_>, actor_id: ActorId) -> Result<NewActor, Fault> {
        let name_id = self.names_ids.then(|| r.read_i32("name id")).transpose()?;
        r.read_bit("new actor flag")?;
        let object_id = ObjectId(r.read_i32("object id")?);
        let spawn = usize::try_from(object_id.0)
            .ok()
            .and_then(|i| self.plan.spawns.get(i))
            .ok_or(Fault::ObjectOutOfRange {
                object: object_id.0,
            })?;
        let net = self.decoder.version.2;
        let (location, rotation) = match spawn {
            Spawn::None => (None, None),
            Spawn::Location => (Some(Vector3i::decode(r, net)?), None),
            Spawn::LocationAndRotation => {
                (Some(Vector3i::decode(r, net)?), Some(Rotation::decode(r)?))
            }
        };
        if !self.plan.classes.contains_key(&object_id) {
            return Err(Fault::MissingCache {
                actor: actor_id.0,
                object: object_id.0,
            });
        }
        Ok(NewActor {
            actor_id,
            name_id,
            object_id,
            initial_trajectory: Trajectory { location, rotation },
        })
    }

    fn updates(
        &self,
        r: &mut BitReader<'_>,
        actor: i32,
        object: ObjectId,
        out: &mut Vec<UpdatedAttribute>,
    ) -> Result<(), Fault> {
        let class = self.plan.classes.get(&object).ok_or(Fault::MissingCache {
            actor,
            object: object.0,
        })?;
        while r.read_bit("property flag")? {
            let stream_id = r.read_max(class.max_stream_id, "stream id")? as i32;
            let unknown = Fault::UnknownAttribute {
                actor,
                object: object.0,
                stream_id,
            };
            let prop = class.props.get(&stream_id).ok_or(unknown.clone())?;
            let tag = prop.tag.ok_or(unknown)?;
            out.push(UpdatedAttribute {
                actor_id: ActorId(actor),
                stream_id: StreamId(stream_id),
                object_id: prop.object,
                attribute: self.decoder.decode(tag, r)?,
            });
        }
        Ok(())
    }
}

/// Times are finite, non-negative and either zero or not a denormal.
fn check_time(what: &'static str, v: f32) -> Result<(), Fault> {
    if !v.is_finite() || v < 0.0 || (v > 0.0 && v < 1e-10) {
        return Err(Fault::BadTime {
            what,
            bits: v.to_bits(),
        });
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::attribute::Attribute;
    use crate::bits::BitWriter;

    const MAX_CHANNELS: u64 = 1023;
    const HIDDEN: i32 = 3;
    const SCALE: i32 = 4;

    /// Write `v` as `BitReader::read_max(max)` expects it.
    fn put_max(w: &mut BitWriter, v: u64, max: u64) {
        let bits = (u64::BITS - max.leading_zeros()).max(1) - 1;
        if v < 1 << bits {
            w.put(v, bits);
            if v + (1 << bits) < max {
                w.bit(false);
            }
        } else {
            w.put(v - (1 << bits), bits).bit(true);
        }
    }

    /// A tiny replay: a ball archetype whose class chain ends at
    /// `Engine.Actor`, which replicates a bool (stream 3) and a float (4).
    fn scenario(frames: usize) -> (Header, Tables, Plan) {
        let mut objects = Vec::new();
        let mut name = "Archetypes.Ball.Ball_Default";
        while let Some(parent) = PARENT_CLASSES
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, p)| *p)
        {
            objects.push(name.to_string());
            name = parent;
        }
        objects.push(name.to_string());
        let actor = objects.iter().position(|n| n == "Engine.Actor").unwrap() as i32;
        objects.push("Engine.Actor:bHidden".into());
        objects.push("Engine.Actor:DrawScale".into());
        let n = objects.len() as i32;
        let tables = Tables {
            levels: vec![],
            keyframes: vec![],
            debug_info: vec![],
            tick_marks: vec![],
            packages: vec![],
            objects,
            names: vec![],
            class_indices: vec![],
            net_cache: vec![crate::tables::ClassNetCache {
                object_ind: actor,
                parent_id: 0,
                cache_id: 1,
                properties: vec![
                    crate::tables::CacheProp {
                        object_ind: n - 2,
                        stream_id: HIDDEN,
                    },
                    crate::tables::CacheProp {
                        object_ind: n - 1,
                        stream_id: SCALE,
                    },
                ],
            }],
        };
        let header = Header {
            engine_version: 868,
            licensee_version: 27,
            net_version: Some(10),
            game_type: "TAGame.Replay_Soccar_TA".into(),
            properties: vec![
                ("NumFrames".into(), Property::Int(frames as i32)),
                ("MaxChannels".into(), Property::Int(MAX_CHANNELS as i32)),
            ],
        };
        let plan = Plan::new(&tables).unwrap();
        (header, tables, plan)
    }

    fn frame_start(w: &mut BitWriter, time: f32, delta: f32) {
        w.u32(time.to_bits()).u32(delta.to_bits());
    }

    /// `actor` appears as a ball at the origin, with name id 0.
    fn spawn(w: &mut BitWriter, actor: u64, object: i32) {
        w.bit(true);
        put_max(w, actor, MAX_CHANNELS);
        w.bit(true).bit(true).i32(0).bit(false).i32(object);
        w.put(4, 4).bit(false).put(32, 6).put(32, 6).put(32, 6); // location
        w.bit(false).bit(false).bit(false); // no rotation axes
    }

    fn update(w: &mut BitWriter, actor: u64, props: &[(u64, f32)]) {
        w.bit(true);
        put_max(w, actor, MAX_CHANNELS);
        w.bit(true).bit(false);
        for &(stream, value) in props {
            w.bit(true);
            put_max(w, stream, 5);
            if stream == HIDDEN as u64 {
                w.bit(value != 0.0);
            } else {
                w.u32(value.to_bits());
            }
        }
        w.bit(false);
    }

    fn delete(w: &mut BitWriter, actor: u64) {
        w.bit(true);
        put_max(w, actor, MAX_CHANNELS);
        w.bit(false);
    }

    fn decode_bits(frames: usize, w: &BitWriter) -> Result<Vec<Frame>, Error> {
        let (header, tables, _) = scenario(frames);
        decode(&header, &tables, &w.finish())
    }

    fn fault(r: Result<Vec<Frame>, Error>) -> (usize, Fault) {
        match r.unwrap_err() {
            Error::Network { frame, fault, .. } => (frame, fault),
            other => panic!("{other}"),
        }
    }

    #[test]
    fn spawn_update_and_delete_decode_in_stream_order() {
        let mut w = BitWriter::default();
        frame_start(&mut w, 0.5, 0.5);
        spawn(&mut w, 5, 0);
        update(&mut w, 5, &[(HIDDEN as u64, 1.0), (SCALE as u64, 2.5)]);
        w.bit(false);
        frame_start(&mut w, 1.0, 0.5);
        delete(&mut w, 5);
        w.bit(false);
        let frames = decode_bits(2, &w).unwrap();

        assert_eq!(frames.len(), 2);
        let ball = frames[0].new_actors[0];
        assert_eq!((ball.actor_id, ball.name_id), (ActorId(5), Some(0)));
        assert_eq!(
            ball.initial_trajectory.location,
            Some(Vector3i { x: 0, y: 0, z: 0 })
        );
        assert_eq!(
            ball.initial_trajectory.rotation,
            Some(Rotation {
                yaw: None,
                pitch: None,
                roll: None
            })
        );
        let ups = &frames[0].updated_actors;
        assert_eq!(ups[0].attribute, Attribute::Boolean(true));
        assert_eq!(ups[1].attribute, Attribute::Float(2.5));
        assert_eq!(
            (ups[1].stream_id, ups[1].actor_id),
            (StreamId(SCALE), ActorId(5))
        );
        assert_eq!(frames[1].deleted_actors, vec![ActorId(5)]);
    }

    #[test]
    fn a_recycled_channel_can_spawn_again() {
        let mut w = BitWriter::default();
        for (t, op) in [(0.1f32, 0), (0.2, 1), (0.3, 0), (0.4, 2)] {
            frame_start(&mut w, t, 0.1);
            match op {
                0 => spawn(&mut w, 9, 0),
                1 => delete(&mut w, 9),
                _ => update(&mut w, 9, &[(HIDDEN as u64, 0.0)]),
            }
            w.bit(false);
        }
        assert_eq!(decode_bits(4, &w).unwrap().len(), 4);
    }

    #[test]
    fn an_update_for_a_deleted_actor_names_the_frame_and_actor() {
        let mut w = BitWriter::default();
        frame_start(&mut w, 0.1, 0.1);
        spawn(&mut w, 5, 0);
        w.bit(false);
        frame_start(&mut w, 0.2, 0.1);
        delete(&mut w, 5);
        w.bit(false);
        frame_start(&mut w, 0.3, 0.1);
        update(&mut w, 5, &[(HIDDEN as u64, 1.0)]);
        w.bit(false);
        assert_eq!(
            fault(decode_bits(3, &w)),
            (2, Fault::MissingActor { actor: 5 })
        );
    }

    #[test]
    fn an_unknown_stream_id_is_reported_with_its_class() {
        let mut w = BitWriter::default();
        frame_start(&mut w, 0.1, 0.1);
        spawn(&mut w, 5, 0);
        update(&mut w, 5, &[(2, 0.0)]); // stream 2 is not defined
        w.bit(false);
        let (frame, f) = fault(decode_bits(1, &w));
        assert_eq!(frame, 0);
        assert!(
            matches!(
                f,
                Fault::UnknownAttribute {
                    actor: 5,
                    object: 0,
                    stream_id: 2
                }
            ),
            "{f}"
        );
    }

    #[test]
    fn bad_times_and_objects_are_faults() {
        // (time, delta, the field at fault); the offset is just past that field.
        let cases = [
            (-1.0f32, 0.1f32, "time"),
            (0.1, -0.5, "delta"),
            (1e-12, 0.1, "time"),
            (0.1, 1e-12, "delta"),
            (f32::NAN, 0.1, "time"),
            (f32::INFINITY, 0.1, "time"),
            (f32::NEG_INFINITY, 0.1, "time"),
            (0.1, f32::NAN, "delta"),
            (0.1, f32::INFINITY, "delta"),
            (0.1, f32::NEG_INFINITY, "delta"),
        ];
        for (time, delta, what) in cases {
            let mut w = BitWriter::default();
            frame_start(&mut w, time, delta);
            let Error::Network { frame, bit, fault } = decode_bits(1, &w).unwrap_err() else {
                panic!("{time} {delta}")
            };
            let (value, offset) = if what == "time" {
                (time, 32)
            } else {
                (delta, 64)
            };
            let expected = Fault::BadTime {
                what,
                bits: value.to_bits(),
            };
            assert_eq!((frame, bit, fault), (0, offset, expected), "{time} {delta}");
        }
        let mut w = BitWriter::default();
        frame_start(&mut w, 0.1, 0.1);
        spawn(&mut w, 5, 9999);
        assert_eq!(
            fault(decode_bits(1, &w)).1,
            Fault::ObjectOutOfRange { object: 9999 }
        );
        let mut w = BitWriter::default();
        frame_start(&mut w, 0.1, 0.1);
        spawn(&mut w, 5, -1);
        assert_eq!(
            fault(decode_bits(1, &w)).1,
            Fault::ObjectOutOfRange { object: -1 }
        );
    }

    #[test]
    fn the_error_offset_is_where_the_fault_was_found() {
        let mut w = BitWriter::default();
        frame_start(&mut w, 0.1, 0.1); // exactly 64 bits: the actor flag is missing
        let Error::Network { frame, bit, fault } = decode_bits(1, &w).unwrap_err() else {
            panic!()
        };
        assert_eq!((frame, bit), (0, 64));
        assert_eq!(fault, Fault::Truncated { what: "actor flag" });
    }

    #[test]
    fn a_class_without_a_cache_cannot_spawn() {
        // Object 1 is `Ball_TA`: its chain has no net-cache entry.
        let (_, tables, plan) = scenario(1);
        let ball_ta = tables
            .objects
            .iter()
            .position(|n| n == "TAGame.Ball_TA")
            .unwrap();
        assert!(plan.classes.contains_key(&ObjectId(ball_ta as i32)));
        // `Core.Object` is the root: never yielded, so never given a cache.
        let root = tables
            .objects
            .iter()
            .position(|n| n == "Core.Object")
            .unwrap();
        assert!(!plan.classes.contains_key(&ObjectId(root as i32)));
        let mut w = BitWriter::default();
        frame_start(&mut w, 0.1, 0.1);
        spawn(&mut w, 5, root as i32);
        assert!(matches!(
            fault(decode_bits(1, &w)).1,
            Fault::MissingCache { .. }
        ));
    }

    #[test]
    fn an_end_marker_stops_early_but_a_cut_stream_is_an_error() {
        let mut w = BitWriter::default();
        frame_start(&mut w, 0.1, 0.1);
        w.bit(false);
        frame_start(&mut w, 0.0, 0.0);
        assert_eq!(decode_bits(5, &w).unwrap().len(), 1);

        let mut w = BitWriter::default();
        frame_start(&mut w, 0.1, 0.1);
        w.bit(false);
        // The padding bits of the last byte are all that is left.
        let (frame, f) = fault(decode_bits(2, &w));
        assert_eq!(frame, 1);
        assert!(matches!(f, Fault::Truncated { .. }), "{f}");
    }

    #[test]
    fn header_frame_counts_are_validated() {
        let (mut header, tables, _) = scenario(3);
        assert!(matches!(
            decode(&header, &tables, &[0; 2]),
            Err(Error::BadLength {
                what: "NumFrames",
                ..
            })
        ));
        header.properties.retain(|(k, _)| k != "NumFrames");
        assert!(matches!(
            decode(&header, &tables, &[]),
            Err(Error::MissingProperty { name: "NumFrames" })
        ));
        header
            .properties
            .push(("NumFrames".into(), Property::Int(-1)));
        assert!(matches!(
            decode(&header, &tables, &[]),
            Err(Error::BadLength { value: -1, .. })
        ));
    }

    #[test]
    fn a_net_cache_property_outside_the_object_table_is_an_error() {
        let (_, mut tables, _) = scenario(1);
        tables.net_cache[0].properties[0].object_ind = 10_000;
        assert!(matches!(
            Plan::new(&tables),
            Err(Error::ObjectIndex { index: 10_000, .. })
        ));
    }

    #[test]
    fn every_parent_chain_ends() {
        let parents = parents();
        for start in parents.keys() {
            let mut name = *start;
            for _ in 0..=parents.len() {
                match parents.get(name) {
                    Some(p) => name = p,
                    None => break,
                }
            }
            assert!(!parents.contains_key(name), "{start} loops");
        }
    }

    #[test]
    fn level_instances_share_their_class_entry() {
        assert_eq!(
            normalize("Stadium_P.TheWorld:PersistentLevel.CrowdActor_TA_17"),
            "TheWorld:PersistentLevel.CrowdActor_TA"
        );
        assert_eq!(
            normalize("TheWorld:PersistentLevel.VehiclePickup_Boost_TA_3"),
            "TheWorld:PersistentLevel.VehiclePickup_Boost_TA"
        );
        assert_eq!(normalize("TAGame.Ball_TA"), "TAGame.Ball_TA");
        assert_eq!(
            normalize("TheWorld:PersistentLevel.Other_Actor_Name_1"),
            "TheWorld:PersistentLevel.Other_Actor_Name_1"
        );
    }

    const SAMPLE: &str = "../../rleval/assets/replays/419a.replay";

    fn sample() -> (Header, Tables, Vec<u8>) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE);
        let data = std::fs::read(path).unwrap();
        let replay = crate::parse(&data).unwrap();
        let (tables, network) = crate::tables::parse(replay.content, 0).unwrap();
        (replay.header.clone(), tables, network.to_vec())
    }

    #[test]
    fn a_truncated_sample_stream_is_an_error_at_every_cut_and_never_a_panic() {
        let (header, tables, network) = sample();
        let frames = int_property(&header, "NumFrames").unwrap() as usize;
        let step = (network.len() / 10).max(1);
        let cuts = (frames..network.len())
            .step_by(step)
            .chain(frames..frames + 8);
        for cut in cuts {
            let r = decode(&header, &tables, &network[..cut]);
            assert!(matches!(r, Err(Error::Network { .. })), "cut {cut}: {r:?}");
        }
        assert!(decode(&header, &tables, &network[..frames - 1]).is_err());
    }

    #[test]
    fn corrupted_sample_streams_never_panic() {
        let (header, tables, network) = sample();
        let step = (network.len() / 16).max(1);
        for at in (0..network.len()).step_by(step) {
            for flip in [0x01u8, 0xFF] {
                let mut bad = network.clone();
                bad[at] ^= flip;
                let _ = decode(&header, &tables, &bad);
            }
        }
    }
}
