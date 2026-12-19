//! Attribute values and their bit-level decoders.
//!
//! Each replicated property decodes as one [`Attribute`], chosen by the
//! property's [`Tag`] in `data.rs`. The payload structs name their fields as
//! boxcars does (some are `unknown*`: the game writes them, nobody knows what
//! for), so they are documented here once rather than field by field.
#![allow(missing_docs)]

use crate::bits::BitReader;
use crate::error::Fault;
use crate::model::{ActorId, ObjectId, Quaternion, Rotation, Vector3f};
use crate::reader::{decode_utf16le, decode_windows1252};

/// Longest string an attribute may carry, in bytes.
const MAX_TEXT_BYTES: usize = 1024;

/// How a property's value is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tag {
    Boolean,
    Byte,
    AppliedDamage,
    DamageState,
    CamSettings,
    ClubColors,
    Demolish,
    DemolishFx,
    DemolishExtended,
    Enum,
    Explosion,
    ExtendedExplosion,
    FlaggedByte,
    ActiveActor,
    Float,
    GameMode,
    Int,
    Int64,
    Loadout,
    TeamLoadout,
    Location,
    MusicStinger,
    Pickup,
    PickupNew,
    PlayerHistoryKey,
    QWordString,
    Welded,
    RigidBody,
    Title,
    TeamPaint,
    String,
    UniqueId,
    Reservation,
    PartyLeader,
    PrivateMatchSettings,
    LoadoutOnline,
    LoadoutsOnline,
    StatEvent,
    Rotation,
    RepStatTitle,
    PickupInfo,
    Impulse,
    ReplicatedBoost,
    LogoData,
}

/// A decoded property value.
#[derive(Debug, Clone, PartialEq)]
pub enum Attribute {
    Boolean(bool),
    Byte(u8),
    AppliedDamage(AppliedDamage),
    DamageState(DamageState),
    CamSettings(Box<CamSettings>),
    ClubColors(ClubColors),
    Demolish(Box<Demolish>),
    DemolishExtended(Box<DemolishExtended>),
    DemolishFx(Box<DemolishFx>),
    Enum(u16),
    Explosion(Explosion),
    ExtendedExplosion(ExtendedExplosion),
    FlaggedByte(bool, u8),
    ActiveActor(ActiveActor),
    Float(f32),
    GameMode(u8, u8),
    Int(i32),
    Int64(i64),
    Loadout(Box<Loadout>),
    TeamLoadout(Box<TeamLoadout>),
    Location(Vector3f),
    MusicStinger(MusicStinger),
    PlayerHistoryKey(u16),
    Pickup(Pickup),
    PickupNew(PickupNew),
    QWord(u64),
    Welded(Welded),
    Title(bool, bool, u32, u32, u32, u32, u32, bool),
    TeamPaint(TeamPaint),
    RigidBody(RigidBody),
    String(String),
    UniqueId(Box<UniqueId>),
    Reservation(Box<Reservation>),
    PartyLeader(Option<Box<UniqueId>>),
    PrivateMatch(Box<PrivateMatchSettings>),
    LoadoutOnline(Vec<Vec<Product>>),
    LoadoutsOnline(LoadoutsOnline),
    StatEvent(StatEvent),
    Rotation(Rotation),
    RepStatTitle(RepStatTitle),
    PickupInfo(PickupInfo),
    Impulse(Impulse),
    ReplicatedBoost(ReplicatedBoost),
    LogoData(LogoData),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveActor {
    pub active: bool,
    pub actor: ActorId,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CamSettings {
    pub fov: f32,
    pub height: f32,
    pub angle: f32,
    pub distance: f32,
    pub stiffness: f32,
    pub swivel: f32,
    pub transition: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClubColors {
    pub blue_flag: bool,
    pub blue_color: u8,
    pub orange_flag: bool,
    pub orange_color: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppliedDamage {
    pub id: u8,
    pub position: Vector3f,
    pub damage_index: i32,
    pub total_damage: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageState {
    pub tile_state: u8,
    pub damaged: bool,
    pub offender: ActorId,
    pub ball_position: Vector3f,
    pub direct_hit: bool,
    pub unknown1: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Demolish {
    pub attacker_flag: bool,
    pub attacker: ActorId,
    pub victim_flag: bool,
    pub victim: ActorId,
    pub attack_velocity: Vector3f,
    pub victim_velocity: Vector3f,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DemolishExtended {
    pub attacker_pri: ActiveActor,
    pub self_demo: ActiveActor,
    pub self_demolish: bool,
    pub goal_explosion_owner: ActiveActor,
    pub attacker: ActiveActor,
    pub victim: ActiveActor,
    pub attacker_velocity: Vector3f,
    pub victim_velocity: Vector3f,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DemolishFx {
    pub custom_demo_flag: bool,
    pub custom_demo_id: i32,
    pub attacker_flag: bool,
    pub attacker: ActorId,
    pub victim_flag: bool,
    pub victim: ActorId,
    pub attack_velocity: Vector3f,
    pub victim_velocity: Vector3f,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Explosion {
    pub flag: bool,
    pub actor: ActorId,
    pub location: Vector3f,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExtendedExplosion {
    pub explosion: Explosion,
    pub unknown1: bool,
    pub secondary_actor: ActorId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loadout {
    pub version: u8,
    pub body: u32,
    pub decal: u32,
    pub wheels: u32,
    pub rocket_trail: u32,
    pub antenna: u32,
    pub topper: u32,
    pub unknown1: u32,
    pub unknown2: Option<u32>,
    pub engine_audio: Option<u32>,
    pub trail: Option<u32>,
    pub goal_explosion: Option<u32>,
    pub banner: Option<u32>,
    pub product_id: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TeamLoadout {
    pub blue: Loadout,
    pub orange: Loadout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatEvent {
    pub unknown1: bool,
    pub object_id: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicStinger {
    pub flag: bool,
    pub cue: u32,
    pub trigger: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pickup {
    pub instigator: Option<ActorId>,
    pub picked_up: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickupNew {
    pub instigator: Option<ActorId>,
    pub picked_up: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Welded {
    pub active: bool,
    pub actor: ActorId,
    pub offset: Vector3f,
    pub mass: f32,
    pub rotation: Rotation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TeamPaint {
    pub team: u8,
    pub primary_color: u8,
    pub accent_color: u8,
    pub primary_finish: u32,
    pub accent_finish: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigidBody {
    pub sleeping: bool,
    pub location: Vector3f,
    pub rotation: Quaternion,
    pub linear_velocity: Option<Vector3f>,
    pub angular_velocity: Option<Vector3f>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UniqueId {
    pub system_id: u8,
    pub remote_id: RemoteId,
    pub local_id: u8,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Hash)]
pub struct PsyNetId {
    pub online_id: u64,
    pub unknown1: Vec<u8>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Hash)]
pub struct SwitchId {
    pub online_id: u64,
    pub unknown1: Vec<u8>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Hash)]
pub struct Ps4Id {
    pub online_id: u64,
    pub name: String,
    pub unknown1: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RemoteId {
    PlayStation(Ps4Id),
    PsyNet(PsyNetId),
    SplitScreen(u32),
    Steam(u64),
    Switch(SwitchId),
    Xbox(u64),
    QQ(u64),
    Epic(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reservation {
    pub number: u32,
    pub unique_id: UniqueId,
    pub name: Option<String>,
    pub unknown1: bool,
    pub unknown2: bool,
    pub unknown3: Option<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrivateMatchSettings {
    pub mutators: String,
    pub joinable_by: u32,
    pub max_players: u32,
    pub game_name: String,
    pub password: String,
    pub flag: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub unknown: bool,
    pub object_ind: ObjectId,
    pub value: ProductValue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadoutsOnline {
    pub blue: Vec<Vec<Product>>,
    pub orange: Vec<Vec<Product>>,
    pub unknown1: bool,
    pub unknown2: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProductValue {
    NoColor,
    Absent,
    OldColor(u32),
    NewColor(u32),
    OldPaint(u32),
    NewPaint(u32),
    Title(String),
    SpecialEdition(u32),
    OldTeamEdition(u32),
    NewTeamEdition(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepStatTitle {
    pub unknown: bool,
    pub name: String,
    pub unknown2: bool,
    pub index: u32,
    pub value: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickupInfo {
    pub available_pickups: [ActiveActor; 3],
    pub items_are_preview: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Impulse {
    pub compressed_rotation: i32,
    pub speed: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicatedBoost {
    pub grant_count: u8,
    pub boost_amount: u8,
    pub unused1: u8,
    pub unused2: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogoData {
    pub logo_id: u32,
    pub swap_colors: bool,
}

/// Object ids of the product attribute classes, which pick a `ProductValue`'s
/// encoding. A class absent from the object table resolves to id 0, as boxcars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProductIds {
    pub color: ObjectId,
    pub painted: ObjectId,
    pub title: ObjectId,
    pub special_edition: ObjectId,
    pub team_edition: ObjectId,
}

/// What a decode needs to know about the replay.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Decoder {
    /// `(engine, licensee, net)`.
    pub version: (i32, i32, i32),
    pub products: ProductIds,
    /// Builds from 221120.42953.406184 write `QWordString` as text.
    pub is_rl_223: bool,
}

type R<'a, 'b> = &'b mut BitReader<'a>;

impl Decoder {
    fn net(&self) -> i32 {
        self.version.2
    }

    fn vector(&self, r: R) -> Result<Vector3f, Fault> {
        Vector3f::decode(r, self.net())
    }

    /// Decode one value of type `tag`.
    pub(crate) fn decode(&self, tag: Tag, r: R) -> Result<Attribute, Fault> {
        use Attribute as A;
        Ok(match tag {
            Tag::RigidBody => A::RigidBody(self.rigid_body(r)?),
            Tag::Byte => A::Byte(r.read_u8("Byte")?),
            Tag::Boolean => A::Boolean(r.read_bit("Boolean")?),
            Tag::ActiveActor => A::ActiveActor(active_actor(r)?),
            Tag::AppliedDamage => A::AppliedDamage(AppliedDamage {
                id: r.read_u8("AppliedDamage")?,
                position: self.vector(r)?,
                damage_index: r.read_i32("AppliedDamage")?,
                total_damage: r.read_i32("AppliedDamage")?,
            }),
            Tag::DamageState => A::DamageState(DamageState {
                tile_state: r.read_u8("DamageState")?,
                damaged: r.read_bit("DamageState")?,
                offender: actor(r, "DamageState")?,
                ball_position: self.vector(r)?,
                direct_hit: r.read_bit("DamageState")?,
                unknown1: r.read_bit("DamageState")?,
            }),
            Tag::CamSettings => A::CamSettings(Box::new(self.cam_settings(r)?)),
            Tag::ClubColors => A::ClubColors(ClubColors {
                blue_flag: r.read_bit("ClubColors")?,
                blue_color: r.read_u8("ClubColors")?,
                orange_flag: r.read_bit("ClubColors")?,
                orange_color: r.read_u8("ClubColors")?,
            }),
            Tag::Demolish => A::Demolish(Box::new(Demolish {
                attacker_flag: r.read_bit("Demolish")?,
                attacker: actor(r, "Demolish")?,
                victim_flag: r.read_bit("Demolish")?,
                victim: actor(r, "Demolish")?,
                attack_velocity: self.vector(r)?,
                victim_velocity: self.vector(r)?,
            })),
            Tag::DemolishExtended => A::DemolishExtended(Box::new(DemolishExtended {
                attacker_pri: active_actor(r)?,
                self_demo: active_actor(r)?,
                self_demolish: r.read_bit("DemolishExtended")?,
                goal_explosion_owner: active_actor(r)?,
                attacker: active_actor(r)?,
                victim: active_actor(r)?,
                attacker_velocity: self.vector(r)?,
                victim_velocity: self.vector(r)?,
            })),
            Tag::DemolishFx => A::DemolishFx(Box::new(DemolishFx {
                custom_demo_flag: r.read_bit("DemolishFx")?,
                custom_demo_id: r.read_i32("DemolishFx")?,
                attacker_flag: r.read_bit("DemolishFx")?,
                attacker: actor(r, "DemolishFx")?,
                victim_flag: r.read_bit("DemolishFx")?,
                victim: actor(r, "DemolishFx")?,
                attack_velocity: self.vector(r)?,
                victim_velocity: self.vector(r)?,
            })),
            Tag::Enum => A::Enum(r.read_bits(11, "Enum")? as u16),
            Tag::Explosion => A::Explosion(self.explosion(r)?),
            Tag::ExtendedExplosion => A::ExtendedExplosion(ExtendedExplosion {
                explosion: self.explosion(r)?,
                unknown1: r.read_bit("ExtendedExplosion")?,
                secondary_actor: actor(r, "ExtendedExplosion")?,
            }),
            Tag::FlaggedByte => {
                A::FlaggedByte(r.read_bit("FlaggedByte")?, r.read_u8("FlaggedByte")?)
            }
            Tag::Float => A::Float(r.read_f32("Float")?),
            Tag::GameMode => {
                let width: u8 = if self.version < (868, 12, 0) { 2 } else { 8 };
                A::GameMode(width, r.read_bits(u32::from(width), "GameMode")? as u8)
            }
            Tag::Int => A::Int(r.read_i32("Int")?),
            Tag::Int64 => A::Int64(r.read_i64("Int64")?),
            Tag::Loadout => A::Loadout(Box::new(loadout(r)?)),
            Tag::TeamLoadout => A::TeamLoadout(Box::new(TeamLoadout {
                blue: loadout(r)?,
                orange: loadout(r)?,
            })),
            Tag::Location => A::Location(self.vector(r)?),
            Tag::MusicStinger => A::MusicStinger(MusicStinger {
                flag: r.read_bit("MusicStinger")?,
                cue: r.read_u32("MusicStinger")?,
                trigger: r.read_u8("MusicStinger")?,
            }),
            Tag::Pickup => A::Pickup(Pickup {
                instigator: instigator(r, "Pickup")?,
                picked_up: r.read_bit("Pickup")?,
            }),
            Tag::PickupNew => A::PickupNew(PickupNew {
                instigator: instigator(r, "PickupNew")?,
                picked_up: r.read_u8("PickupNew")?,
            }),
            Tag::PlayerHistoryKey => {
                A::PlayerHistoryKey(r.read_bits(14, "PlayerHistoryKey")? as u16)
            }
            Tag::QWordString if self.is_rl_223 => A::String(text(r)?),
            Tag::QWordString => A::QWord(r.read_u64("QWord")?),
            Tag::Welded => A::Welded(Welded {
                active: r.read_bit("Welded")?,
                actor: actor(r, "Welded")?,
                offset: self.vector(r)?,
                mass: r.read_f32("Welded")?,
                rotation: Rotation::decode(r)?,
            }),
            Tag::Title => A::Title(
                r.read_bit("Title")?,
                r.read_bit("Title")?,
                r.read_u32("Title")?,
                r.read_u32("Title")?,
                r.read_u32("Title")?,
                r.read_u32("Title")?,
                r.read_u32("Title")?,
                r.read_bit("Title")?,
            ),
            Tag::TeamPaint => A::TeamPaint(TeamPaint {
                team: r.read_u8("TeamPaint")?,
                primary_color: r.read_u8("TeamPaint")?,
                accent_color: r.read_u8("TeamPaint")?,
                primary_finish: r.read_u32("TeamPaint")?,
                accent_finish: r.read_u32("TeamPaint")?,
            }),
            Tag::String => A::String(text(r)?),
            Tag::UniqueId => A::UniqueId(Box::new(self.unique_id(r)?)),
            Tag::Reservation => A::Reservation(Box::new(self.reservation(r)?)),
            Tag::PartyLeader => {
                let system_id = r.read_u8("PartyLeader")?;
                A::PartyLeader(match system_id {
                    0 => None,
                    id => Some(Box::new(self.unique_id_for(r, id)?)),
                })
            }
            Tag::PrivateMatchSettings => A::PrivateMatch(Box::new(PrivateMatchSettings {
                mutators: text(r)?,
                joinable_by: r.read_u32("PrivateMatch")?,
                max_players: r.read_u32("PrivateMatch")?,
                game_name: text(r)?,
                password: text(r)?,
                flag: r.read_bit("PrivateMatch")?,
            })),
            Tag::LoadoutOnline => A::LoadoutOnline(self.online_loadout(r)?),
            Tag::LoadoutsOnline => A::LoadoutsOnline(LoadoutsOnline {
                blue: self.online_loadout(r)?,
                orange: self.online_loadout(r)?,
                unknown1: r.read_bit("LoadoutsOnline")?,
                unknown2: r.read_bit("LoadoutsOnline")?,
            }),
            Tag::StatEvent => A::StatEvent(StatEvent {
                unknown1: r.read_bit("StatEvent")?,
                object_id: r.read_i32("StatEvent")?,
            }),
            Tag::Rotation => A::Rotation(Rotation::decode(r)?),
            Tag::RepStatTitle => A::RepStatTitle(RepStatTitle {
                unknown: r.read_bit("RepStatTitle")?,
                name: text(r)?,
                unknown2: r.read_bit("RepStatTitle")?,
                index: r.read_u32("RepStatTitle")?,
                value: r.read_u32("RepStatTitle")?,
            }),
            Tag::PickupInfo => A::PickupInfo(PickupInfo {
                available_pickups: [active_actor(r)?, active_actor(r)?, active_actor(r)?],
                items_are_preview: r.read_bit("PickupInfo")?,
            }),
            Tag::Impulse => A::Impulse(Impulse {
                compressed_rotation: r.read_i32("Impulse")?,
                speed: r.read_f32("Impulse")?,
            }),
            Tag::ReplicatedBoost => A::ReplicatedBoost(ReplicatedBoost {
                grant_count: r.read_u8("ReplicatedBoost")?,
                boost_amount: r.read_u8("ReplicatedBoost")?,
                unused1: r.read_u8("ReplicatedBoost")?,
                unused2: r.read_u8("ReplicatedBoost")?,
            }),
            Tag::LogoData => A::LogoData(LogoData {
                logo_id: r.read_u32("LogoData")?,
                swap_colors: r.read_bit("LogoData")?,
            }),
        })
    }

    fn rigid_body(&self, r: R) -> Result<RigidBody, Fault> {
        let sleeping = r.read_bit("RigidBody")?;
        let location = self.vector(r)?;
        let rotation = if self.net() >= 7 {
            Quaternion::decode(r)?
        } else {
            Quaternion::decode_compressed(r)?
        };
        let (linear_velocity, angular_velocity) = if sleeping {
            (None, None)
        } else {
            (Some(self.vector(r)?), Some(self.vector(r)?))
        };
        Ok(RigidBody {
            sleeping,
            location,
            rotation,
            linear_velocity,
            angular_velocity,
        })
    }

    fn cam_settings(&self, r: R) -> Result<CamSettings, Fault> {
        let mut f = || r.read_f32("CamSettings");
        Ok(CamSettings {
            fov: f()?,
            height: f()?,
            angle: f()?,
            distance: f()?,
            stiffness: f()?,
            swivel: f()?,
            transition: if self.version >= (868, 20, 0) {
                Some(f()?)
            } else {
                None
            },
        })
    }

    fn explosion(&self, r: R) -> Result<Explosion, Fault> {
        Ok(Explosion {
            flag: r.read_bit("Explosion")?,
            actor: actor(r, "Explosion")?,
            location: self.vector(r)?,
        })
    }

    fn unique_id(&self, r: R) -> Result<UniqueId, Fault> {
        let system_id = r.read_u8("system id")?;
        self.unique_id_for(r, system_id)
    }

    fn unique_id_for(&self, r: R, system_id: u8) -> Result<UniqueId, Fault> {
        let remote_id = match system_id {
            0 => RemoteId::SplitScreen(r.read_bits(24, "SplitScreen")? as u32),
            1 => RemoteId::Steam(r.read_u64("Steam")?),
            2 => {
                let name = r.read_bytes(16, "PS4 name")?;
                let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
                let unknown_len = if self.net() >= 1 { 16 } else { 8 };
                let unknown1 = r.read_bytes(unknown_len, "PS4 unknown")?;
                RemoteId::PlayStation(Ps4Id {
                    name: decode_windows1252(&name[..end]),
                    unknown1,
                    online_id: r.read_u64("PS4 id")?,
                })
            }
            4 => RemoteId::Xbox(r.read_u64("Xbox")?),
            5 => RemoteId::QQ(r.read_u64("QQ")?),
            6 => RemoteId::Switch(SwitchId {
                online_id: r.read_u64("Switch id")?,
                unknown1: r.read_bytes(24, "Switch unknown")?,
            }),
            7 => {
                let online_id = r.read_u64("PsyNet id")?;
                let unknown1 = if self.net() < 10 {
                    r.read_bytes(24, "PsyNet unknown")?
                } else {
                    Vec::new()
                };
                RemoteId::PsyNet(PsyNetId {
                    online_id,
                    unknown1,
                })
            }
            11 => RemoteId::Epic(text(r)?),
            system_id => return Err(Fault::UnrecognizedRemoteId { system_id }),
        };
        Ok(UniqueId {
            system_id,
            remote_id,
            local_id: r.read_u8("UniqueId local id")?,
        })
    }

    fn reservation(&self, r: R) -> Result<Reservation, Fault> {
        let number = r.read_bits(3, "Reservation")? as u32;
        let unique_id = self.unique_id(r)?;
        let name = if unique_id.system_id != 0 {
            Some(text(r)?)
        } else if unique_id.remote_id != RemoteId::SplitScreen(0) {
            // Rocket host replays: a NUL-terminated string of up to 255 bytes.
            let mut name = String::new();
            while name.len() < 255 {
                match r.read_u8("Reservation")? {
                    0 => break,
                    c => name.push(char::from(c)),
                }
            }
            Some(name)
        } else {
            None
        };
        let unknown1 = r.read_bit("Reservation")?;
        let unknown2 = r.read_bit("Reservation")?;
        let unknown3 = if self.version >= (868, 12, 0) {
            Some(r.read_bits(6, "Reservation")? as u8)
        } else {
            None
        };
        Ok(Reservation {
            number,
            unique_id,
            name,
            unknown1,
            unknown2,
            unknown3,
        })
    }

    fn online_loadout(&self, r: R) -> Result<Vec<Vec<Product>>, Fault> {
        let rows = r.read_u8("LoadoutOnline")?;
        (0..rows)
            .map(|_| {
                let n = r.read_u8("LoadoutOnline")?;
                (0..n).map(|_| self.product(r)).collect()
            })
            .collect()
    }

    fn product(&self, r: R) -> Result<Product, Fault> {
        let unknown = r.read_bit("Product")?;
        let object_ind = ObjectId(r.read_i32("Product")?);
        let value = self.product_value(r, object_ind)?;
        Ok(Product {
            unknown,
            object_ind,
            value,
        })
    }

    fn product_value(&self, r: R, object: ObjectId) -> Result<ProductValue, Fault> {
        let ids = &self.products;
        let v31 = |r: R| r.read_bits(31, "Product").map(|v| v as u32);
        Ok(if object == ids.color {
            if self.version >= (868, 23, 8) {
                ProductValue::NewColor(r.read_u32("Product")?)
            } else {
                r.optional("Product", v31)?
                    .map_or(ProductValue::NoColor, ProductValue::OldColor)
            }
        } else if object == ids.painted {
            if self.version >= (868, 18, 0) {
                ProductValue::NewPaint(v31(r)?)
            } else {
                ProductValue::OldPaint(r.read_max(14, "Product")? as u32)
            }
        } else if object == ids.title {
            ProductValue::Title(text(r)?)
        } else if object == ids.special_edition {
            ProductValue::SpecialEdition(v31(r)?)
        } else if object == ids.team_edition {
            if self.version >= (868, 18, 0) {
                ProductValue::NewTeamEdition(v31(r)?)
            } else {
                ProductValue::OldTeamEdition(r.read_max(14, "Product")? as u32)
            }
        } else {
            ProductValue::Absent
        })
    }
}

fn actor(r: R, what: &'static str) -> Result<ActorId, Fault> {
    r.read_i32(what).map(ActorId)
}

fn active_actor(r: R) -> Result<ActiveActor, Fault> {
    Ok(ActiveActor {
        active: r.read_bit("ActiveActor")?,
        actor: actor(r, "ActiveActor")?,
    })
}

fn instigator(r: R, what: &'static str) -> Result<Option<ActorId>, Fault> {
    r.optional(what, |r| actor(r, what))
}

fn loadout(r: R) -> Result<Loadout, Fault> {
    let version = r.read_u8("Loadout")?;
    let mut word = || r.read_u32("Loadout");
    let (body, decal, wheels) = (word()?, word()?, word()?);
    let (rocket_trail, antenna, topper, unknown1) = (word()?, word()?, word()?, word()?);
    let unknown2 = (version > 10).then(&mut word).transpose()?;
    let (engine_audio, trail, goal_explosion) = if version >= 16 {
        (Some(word()?), Some(word()?), Some(word()?))
    } else {
        (None, None, None)
    };
    let banner = (version >= 17).then(&mut word).transpose()?;
    let product_id = (version >= 19).then(&mut word).transpose()?;
    if version >= 22 {
        (0..3).try_for_each(|_| word().map(drop))?;
    }
    Ok(Loadout {
        version,
        body,
        decal,
        wheels,
        rocket_trail,
        antenna,
        topper,
        unknown1,
        unknown2,
        engine_audio,
        trail,
        goal_explosion,
        banner,
        product_id,
    })
}

/// A length-prefixed string inside the bit stream: a positive length is
/// Windows-1252 bytes, a negative one UTF-16LE units; zero is the empty string.
fn text(r: R) -> Result<String, Fault> {
    let size = r.read_i32("text length")?;
    let bad = Fault::BadText { size };
    let bytes = match size {
        0 => return Ok(String::new()),
        s if s < 0 => s.checked_mul(-2).map_or(usize::MAX, |b| b as usize),
        s => s as usize,
    };
    if bytes > MAX_TEXT_BYTES {
        return Err(bad);
    }
    let raw = r.read_bytes(bytes, "text").map_err(|_| bad)?;
    Ok(if size < 0 {
        decode_utf16le(&raw[..raw.len().saturating_sub(2)])
    } else {
        decode_windows1252(&raw[..raw.len().saturating_sub(1)])
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::bits::BitWriter;

    fn decoder(version: (i32, i32, i32)) -> Decoder {
        let id = |n| ObjectId(n);
        Decoder {
            version,
            products: ProductIds {
                color: id(1),
                painted: id(2),
                title: id(3),
                special_edition: id(4),
                team_edition: id(5),
            },
            is_rl_223: false,
        }
    }

    const NEW: (i32, i32, i32) = (868, 32, 11);

    fn run(d: &Decoder, tag: Tag, w: &BitWriter) -> Result<Attribute, Fault> {
        let bytes = w.finish();
        d.decode(tag, &mut BitReader::new(&bytes))
    }

    fn text_1252(w: &mut BitWriter, s: &str) {
        w.i32(s.len() as i32 + 1).raw(s.as_bytes()).u8(0);
    }

    #[test]
    fn strings_decode_both_encodings_and_the_empty_string() {
        let d = decoder(NEW);
        let mut w = BitWriter::default();
        w.bit(true); // misalign everything after
        text_1252(&mut w, "Rocket");
        let bytes = w.finish();
        let mut r = BitReader::new(&bytes);
        r.read_bit("pad").unwrap();
        assert_eq!(
            d.decode(Tag::String, &mut r),
            Ok(Attribute::String("Rocket".into()))
        );

        let mut w = BitWriter::default();
        w.i32(-3).raw(&[0x23, 0x26, b'D', 0, 0, 0]); // U+2623, 'D', NUL
        assert_eq!(
            run(&d, Tag::String, &w),
            Ok(Attribute::String("\u{2623}D".into()))
        );

        let mut w = BitWriter::default();
        w.i32(0);
        assert_eq!(
            run(&d, Tag::String, &w),
            Ok(Attribute::String(String::new()))
        );
    }

    #[test]
    fn bad_string_lengths_are_faults() {
        let d = decoder(NEW);
        for size in [i32::MIN, -513, 1025, i32::MAX] {
            let mut w = BitWriter::default();
            w.i32(size);
            assert_eq!(
                run(&d, Tag::String, &w),
                Err(Fault::BadText { size }),
                "{size}"
            );
        }
        // Within the limit but longer than the stream.
        let mut w = BitWriter::default();
        w.i32(100).raw(b"short");
        assert_eq!(run(&d, Tag::String, &w), Err(Fault::BadText { size: 100 }));
    }

    #[test]
    fn game_mode_width_depends_on_version() {
        let mut w = BitWriter::default();
        w.put(0b11, 2).put(0, 6);
        assert_eq!(
            run(&decoder((868, 11, 0)), Tag::GameMode, &w),
            Ok(Attribute::GameMode(2, 3))
        );
        assert_eq!(
            run(&decoder((868, 12, 0)), Tag::GameMode, &w),
            Ok(Attribute::GameMode(8, 3))
        );
    }

    #[test]
    fn pickups_have_an_optional_instigator() {
        let d = decoder(NEW);
        let mut w = BitWriter::default();
        w.bit(true).i32(7).bit(true);
        assert_eq!(
            run(&d, Tag::Pickup, &w),
            Ok(Attribute::Pickup(Pickup {
                instigator: Some(ActorId(7)),
                picked_up: true
            }))
        );
        let mut w = BitWriter::default();
        w.bit(false).u8(2);
        assert_eq!(
            run(&d, Tag::PickupNew, &w),
            Ok(Attribute::PickupNew(PickupNew {
                instigator: None,
                picked_up: 2
            }))
        );
    }

    #[test]
    fn loadout_fields_are_gated_by_version() {
        let d = decoder(NEW);
        let loadout_bytes = |version: u8, words: u32| {
            let mut w = BitWriter::default();
            w.u8(version);
            (0..words).for_each(|i| {
                w.u32(100 + i);
            });
            w
        };
        let Attribute::Loadout(old) = run(&d, Tag::Loadout, &loadout_bytes(10, 7)).unwrap() else {
            panic!()
        };
        assert_eq!((old.body, old.unknown1, old.unknown2), (100, 106, None));
        assert_eq!(
            (old.engine_audio, old.banner, old.product_id),
            (None, None, None)
        );

        // Version 22: 7 base + unknown2 + 3 specials + banner + product + 3 skipped.
        let Attribute::Loadout(new) = run(&d, Tag::Loadout, &loadout_bytes(22, 16)).unwrap() else {
            panic!()
        };
        assert_eq!(new.unknown2, Some(107));
        assert_eq!(
            (new.engine_audio, new.trail, new.goal_explosion),
            (Some(108), Some(109), Some(110))
        );
        assert_eq!((new.banner, new.product_id), (Some(111), Some(112)));
        // The three trailing words are consumed: one fewer is a fault.
        assert!(run(&d, Tag::Loadout, &loadout_bytes(22, 15)).is_err());
    }

    #[test]
    fn remote_ids_cover_every_platform() {
        let d = decoder(NEW);
        let id = |system: u8, w: &mut BitWriter| {
            let mut all = BitWriter::default();
            all.u8(system);
            all.raw(&w.finish()).u8(9); // local id
            run(&d, Tag::UniqueId, &all)
        };
        let unique = |r: Result<Attribute, Fault>| match r.unwrap() {
            Attribute::UniqueId(u) => *u,
            other => panic!("{other:?}"),
        };
        let mut w = BitWriter::default();
        w.put(5, 24);
        assert_eq!(unique(id(0, &mut w)).remote_id, RemoteId::SplitScreen(5));
        let mut w = BitWriter::default();
        w.u64(76561198000000000);
        assert_eq!(
            unique(id(1, &mut w)).remote_id,
            RemoteId::Steam(76561198000000000)
        );
        let mut w = BitWriter::default();
        w.u64(42);
        assert_eq!(unique(id(4, &mut w)).remote_id, RemoteId::Xbox(42));
        let mut w = BitWriter::default();
        w.u64(43);
        assert_eq!(unique(id(5, &mut w)).remote_id, RemoteId::QQ(43));
        let mut w = BitWriter::default();
        w.u64(44);
        let psy = unique(id(7, &mut w));
        assert_eq!(psy.local_id, 9);
        assert_eq!(
            psy.remote_id,
            RemoteId::PsyNet(PsyNetId {
                online_id: 44,
                unknown1: vec![]
            })
        );
        let mut w = BitWriter::default();
        text_1252(&mut w, "epic-id");
        assert_eq!(
            unique(id(11, &mut w)).remote_id,
            RemoteId::Epic("epic-id".into())
        );
        let mut w = BitWriter::default();
        w.u64(45).raw(&[7; 24]);
        let RemoteId::Switch(sw) = unique(id(6, &mut w)).remote_id else {
            panic!()
        };
        assert_eq!((sw.online_id, sw.unknown1.len()), (45, 24));
        let mut w = BitWriter::default();
        w.raw(b"PS4 name\0\0\0\0\0\0\0\0").raw(&[1; 16]).u64(46);
        let RemoteId::PlayStation(ps) = unique(id(2, &mut w)).remote_id else {
            panic!()
        };
        assert_eq!(
            (ps.name.as_str(), ps.online_id, ps.unknown1.len()),
            ("PS4 name", 46, 16)
        );
        // Older nets: 8 unknown bytes for PS4, 24 for PsyNet.
        let old = decoder((868, 23, 0));
        let mut all = BitWriter::default();
        all.u8(7).u64(1).raw(&[0; 24]).u8(0);
        let Attribute::UniqueId(u) = run(&old, Tag::UniqueId, &all).unwrap() else {
            panic!()
        };
        assert!(matches!(u.remote_id, RemoteId::PsyNet(p) if p.unknown1.len() == 24));

        let mut w = BitWriter::default();
        assert_eq!(
            id(3, &mut w),
            Err(Fault::UnrecognizedRemoteId { system_id: 3 })
        );
    }

    #[test]
    fn a_reservation_without_a_name_has_no_trailing_text() {
        let d = decoder(NEW);
        let mut w = BitWriter::default();
        w.put(2, 3)
            .u8(0)
            .put(0, 24)
            .u8(0)
            .bit(true)
            .bit(false)
            .put(33, 6);
        let Attribute::Reservation(r) = run(&d, Tag::Reservation, &w).unwrap() else {
            panic!()
        };
        assert_eq!(r.number, 2);
        assert_eq!(r.name, None);
        assert_eq!(
            (r.unknown1, r.unknown2, r.unknown3),
            (true, false, Some(33))
        );
    }

    #[test]
    fn product_values_follow_their_class_and_version() {
        let product = |version, object: i32, body: &dyn Fn(&mut BitWriter)| {
            let mut w = BitWriter::default();
            w.u8(1).u8(1).bit(false).i32(object);
            body(&mut w);
            match run(&decoder(version), Tag::LoadoutOnline, &w).unwrap() {
                Attribute::LoadoutOnline(rows) => rows[0][0].value.clone(),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            product(NEW, 1, &|w| {
                w.u32(77);
            }),
            ProductValue::NewColor(77)
        );
        // Before 868.23.8 a color is a flag plus 31 bits.
        let old = (868, 23, 7);
        assert_eq!(
            product(old, 1, &|w| {
                w.bit(true).put(5, 31);
            }),
            ProductValue::OldColor(5)
        );
        assert_eq!(
            product(old, 1, &|w| {
                w.bit(false);
            }),
            ProductValue::NoColor
        );
        assert_eq!(
            product(NEW, 2, &|w| {
                w.put(9, 31);
            }),
            ProductValue::NewPaint(9)
        );
        assert_eq!(
            product((868, 17, 0), 2, &|w| {
                w.put(3, 3);
            }),
            ProductValue::OldPaint(3)
        );
        assert_eq!(
            product(NEW, 3, &|w| text_1252(w, "Champ")),
            ProductValue::Title("Champ".into())
        );
        assert_eq!(
            product(NEW, 4, &|w| {
                w.put(8, 31);
            }),
            ProductValue::SpecialEdition(8)
        );
        assert_eq!(
            product(NEW, 5, &|w| {
                w.put(6, 31);
            }),
            ProductValue::NewTeamEdition(6)
        );
        assert_eq!(
            product((868, 17, 0), 5, &|w| {
                w.put(1, 3);
            }),
            ProductValue::OldTeamEdition(1)
        );
        assert_eq!(product(NEW, 99, &|_| {}), ProductValue::Absent);
    }

    #[test]
    fn rigid_bodies_carry_velocity_only_while_awake() {
        let d = decoder(NEW);
        let vec = |w: &mut BitWriter| {
            // Net 7+: size 4 (+ a clear extra bit, since 4 + 16 < 22), then
            // 6-bit parts biased by 32: (0, 0, 0).
            w.put(4, 4).bit(false).put(32, 6).put(32, 6).put(32, 6);
        };
        let quat = |w: &mut BitWriter| {
            w.put(3, 2)
                .put(1 << 17, 18)
                .put(1 << 17, 18)
                .put(1 << 17, 18);
        };
        let mut sleeping = BitWriter::default();
        sleeping.bit(true);
        vec(&mut sleeping);
        quat(&mut sleeping);
        let Attribute::RigidBody(b) = run(&d, Tag::RigidBody, &sleeping).unwrap() else {
            panic!()
        };
        assert!(b.sleeping && b.linear_velocity.is_none() && b.angular_velocity.is_none());

        let mut awake = BitWriter::default();
        awake.bit(false);
        vec(&mut awake);
        quat(&mut awake);
        vec(&mut awake);
        vec(&mut awake);
        let Attribute::RigidBody(b) = run(&d, Tag::RigidBody, &awake).unwrap() else {
            panic!()
        };
        assert!(b.linear_velocity.is_some() && b.angular_velocity.is_some());
        // Net versions before 7 use three 16-bit components and no selector.
        let mut compressed = BitWriter::default();
        compressed.bit(true);
        w_vec_old(&mut compressed);
        compressed.put(0, 16).put(0xFFFF, 16).put(0x8000, 16);
        let Attribute::RigidBody(b) =
            run(&decoder((868, 20, 6)), Tag::RigidBody, &compressed).unwrap()
        else {
            panic!()
        };
        assert!((b.rotation.x + 1.0).abs() < 1e-3 && b.rotation.w == 0.0);
    }

    fn w_vec_old(w: &mut BitWriter) {
        w.put(4, 4).put(32, 6).put(32, 6).put(32, 6);
    }

    #[test]
    fn every_tag_decodes_or_faults_on_empty_input_without_panicking() {
        let d = decoder(NEW);
        for (_, tag) in crate::data::ATTRIBUTES {
            assert!(d.decode(*tag, &mut BitReader::new(&[])).is_err(), "{tag:?}");
        }
    }
}
