//! The decoded network stream's value types: ids, vectors, rotations and the
//! frame shape. Names and field order follow boxcars so the differential test
//! can compare the two decoders' output as text.

use std::fmt;

use crate::bits::BitReader;
use crate::error::Fault;

macro_rules! id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, PartialOrd, Eq, Ord, Debug, Hash)]
        pub struct $name(pub i32);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

id!(
    /// An actor's replication channel; recycled once its actor is deleted.
    ActorId
);
id!(
    /// An index into the content section's object table.
    ObjectId
);
id!(
    /// A compact per-class property id, resolved through the net cache.
    StreamId
);

/// A position in raw fixed-point units (hundredths of an unreal unit).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vector3i {
    /// X.
    pub x: i32,
    /// Y.
    pub y: i32,
    /// Z.
    pub z: i32,
}

impl Vector3i {
    /// A 4-bit-capped size prefix, then three de-biased components of
    /// `size + 2` bits each.
    pub(crate) fn decode(r: &mut BitReader<'_>, net: i32) -> Result<Self, Fault> {
        let max = if net >= 7 { 22 } else { 20 };
        let size = r.read_max(max, "vector size")? as u32;
        let bias = 1i32 << (size + 1);
        let bits = size + 2;
        let mut part = || r.read_bits(bits, "vector").map(|v| v as i32 - bias);
        Ok(Vector3i {
            x: part()?,
            y: part()?,
            z: part()?,
        })
    }
}

/// A position in unreal units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vector3f {
    /// X.
    pub x: f32,
    /// Y.
    pub y: f32,
    /// Z.
    pub z: f32,
}

impl Vector3f {
    pub(crate) fn decode(r: &mut BitReader<'_>, net: i32) -> Result<Self, Fault> {
        let v = Vector3i::decode(r, net)?;
        Ok(Vector3f {
            x: v.x as f32 / 100.0,
            y: v.y as f32 / 100.0,
            z: v.z as f32 / 100.0,
        })
    }
}

/// A unit quaternion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quaternion {
    /// X.
    pub x: f32,
    /// Y.
    pub y: f32,
    /// Z.
    pub z: f32,
    /// W.
    pub w: f32,
}

impl Quaternion {
    fn unpack(v: u64) -> f32 {
        let max = ((1u32 << 18) - 1) as f32;
        ((v as f32 / max) - 0.5) * 2.0 * std::f32::consts::FRAC_1_SQRT_2
    }

    /// Net versions 7 and later: a 2-bit index of the largest component, then
    /// the other three at 18 bits each; the largest is recovered from them.
    pub(crate) fn decode(r: &mut BitReader<'_>) -> Result<Self, Fault> {
        let largest = r.read_bits(2, "quaternion")?;
        let a = Self::unpack(r.read_bits(18, "quaternion")?);
        let b = Self::unpack(r.read_bits(18, "quaternion")?);
        let c = Self::unpack(r.read_bits(18, "quaternion")?);
        let extra = c.mul_add(-c, b.mul_add(-b, a.mul_add(-a, 1.0))).sqrt();
        Ok(match largest {
            0 => Quaternion {
                x: extra,
                y: a,
                z: b,
                w: c,
            },
            1 => Quaternion {
                x: a,
                y: extra,
                z: b,
                w: c,
            },
            2 => Quaternion {
                x: a,
                y: b,
                z: extra,
                w: c,
            },
            _ => Quaternion {
                x: a,
                y: b,
                z: c,
                w: extra,
            },
        })
    }

    /// Older nets: three 16-bit components in `[-1, 1]`, `w` unset.
    pub(crate) fn decode_compressed(r: &mut BitReader<'_>) -> Result<Self, Fault> {
        let mut part = || {
            r.read_bits(16, "quaternion")
                .map(|v| ((v as i32 + i32::from(i16::MIN)) as f32) * f32::from(i16::MAX).recip())
        };
        Ok(Quaternion {
            x: part()?,
            y: part()?,
            z: part()?,
            w: 0.0,
        })
    }
}

/// Euler rotation; an axis is absent when it is zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rotation {
    /// Yaw, in 1/256 turns.
    pub yaw: Option<i8>,
    /// Pitch, in 1/256 turns.
    pub pitch: Option<i8>,
    /// Roll, in 1/256 turns.
    pub roll: Option<i8>,
}

impl Rotation {
    pub(crate) fn decode(r: &mut BitReader<'_>) -> Result<Self, Fault> {
        let mut axis = || r.optional("rotation", |r| r.read_i8("rotation"));
        Ok(Rotation {
            yaw: axis()?,
            pitch: axis()?,
            roll: axis()?,
        })
    }
}

/// Where a new actor appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trajectory {
    /// Spawn position, for classes that carry one.
    pub location: Option<Vector3i>,
    /// Spawn rotation, for classes that carry one.
    pub rotation: Option<Rotation>,
}

/// An actor that appeared in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewActor {
    /// Its channel.
    pub actor_id: ActorId,
    /// Index into the name table, in versions that write one.
    pub name_id: Option<i32>,
    /// Its archetype, an index into the object table.
    pub object_id: ObjectId,
    /// Where it spawned.
    pub initial_trajectory: Trajectory,
}

/// One attribute of one actor changing in a frame.
#[derive(Debug, Clone, PartialEq)]
pub struct UpdatedAttribute {
    /// The actor's channel.
    pub actor_id: ActorId,
    /// The class-local property id as written.
    pub stream_id: StreamId,
    /// The property, an index into the object table.
    pub object_id: ObjectId,
    /// The new value.
    pub attribute: crate::attribute::Attribute,
}

/// One tick of the match.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Seconds since the match started.
    pub time: f32,
    /// Seconds since the previous frame.
    pub delta: f32,
    /// Actors that appeared.
    pub new_actors: Vec<NewActor>,
    /// Channels that closed.
    pub deleted_actors: Vec<ActorId>,
    /// Attributes that changed, in stream order.
    pub updated_actors: Vec<UpdatedAttribute>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn vector_decodes_size_prefix_and_biased_components() {
        // size 4 -> 6-bit parts, bias 32: raw 32 + dx => dx. net 5 (max 20).
        // bits: size=4 (4 bits, top bit not needed: 4+16>=20), 32, 32, 32+93.
        let mut w = 0u128;
        let mut n = 0;
        for (v, bits) in [(4u128, 4), (32, 6), (32, 6), (32 + 31, 6)] {
            w |= v << n;
            n += bits;
        }
        let bytes = w.to_le_bytes();
        let v = Vector3i::decode(&mut BitReader::new(&bytes), 5).unwrap();
        assert_eq!(v, Vector3i { x: 0, y: 0, z: 31 });
    }

    #[test]
    fn vector_size_limit_depends_on_net_version() {
        // size field 4: with max 20 no extra bit; with max 22 (4+16<22) one.
        let a = Vector3i::decode(&mut BitReader::new(&[4, 0, 0, 0, 0, 0]), 5).unwrap();
        let b = Vector3i::decode(&mut BitReader::new(&[4, 0, 0, 0, 0, 0]), 7).unwrap();
        assert_eq!((a.x, b.x), (-32, -32));
        // 6-bit parts (size 4) vs 6-bit parts: same here, so check positions.
        let mut ra = BitReader::new(&[4, 0, 0, 0, 0, 0]);
        let mut rb = BitReader::new(&[4, 0, 0, 0, 0, 0]);
        Vector3i::decode(&mut ra, 5).unwrap();
        Vector3i::decode(&mut rb, 7).unwrap();
        assert_eq!((ra.position(), rb.position()), (22, 23));
    }

    #[test]
    fn rotation_reads_only_the_present_axes() {
        // yaw present = 2, pitch absent, roll absent.
        let r = Rotation::decode(&mut BitReader::new(&[0b0000_0101, 0])).unwrap();
        assert_eq!(
            r,
            Rotation {
                yaw: Some(2),
                pitch: None,
                roll: None
            }
        );
    }

    #[test]
    fn truncated_geometry_is_a_fault() {
        assert!(Vector3i::decode(&mut BitReader::new(&[4]), 5).is_err());
        assert!(Quaternion::decode(&mut BitReader::new(&[0; 6])).is_err());
        assert!(Quaternion::decode_compressed(&mut BitReader::new(&[0; 5])).is_err());
        assert!(Rotation::decode(&mut BitReader::new(&[0b1])).is_err());
    }

    #[test]
    fn quaternion_selector_places_the_recovered_component() {
        // All-zero components unpack to -1/sqrt2 each, so the recovered one is
        // sqrt(1 - 1.5) = NaN: it shows which slot the selector picked.
        let q = Quaternion::decode(&mut BitReader::new(&[0; 7])).unwrap();
        assert!(q.x.is_nan() && q.y < 0.0 && q.z < 0.0 && q.w < 0.0);
        let q = Quaternion::decode(&mut BitReader::new(&[3, 0, 0, 0, 0, 0, 0])).unwrap();
        assert!(q.w.is_nan() && q.x < 0.0);
    }
}
