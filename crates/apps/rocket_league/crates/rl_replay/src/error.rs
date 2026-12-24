//! Parse errors. Each one names what was being read and the byte offset into
//! the file, so an unknown or corrupt replay says exactly where it stopped.

use std::fmt;

/// Why a replay could not be parsed. `offset` is in bytes from the start of
/// the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The data ended before `what` could be read.
    Truncated {
        /// What was being read.
        what: &'static str,
        /// Where the read started.
        offset: usize,
        /// Bytes needed.
        needed: usize,
        /// Bytes left.
        available: usize,
    },
    /// A section's stored CRC does not match its data: a corrupt or edited file.
    Crc {
        /// `"header"` or `"content"`.
        section: &'static str,
        /// The CRC stored in the file.
        stored: u32,
        /// The CRC of the data as read.
        actual: u32,
        /// Absolute offset of the section's data.
        offset: usize,
    },
    /// A length or count field is negative or implausibly large.
    BadLength {
        /// What the length was for.
        what: &'static str,
        /// Where the length field starts.
        offset: usize,
        /// The value read.
        value: i64,
    },
    /// A UTF-8 name is not valid UTF-8.
    InvalidUtf8 {
        /// Where the string's bytes start.
        offset: usize,
    },
    /// A header property kind this parser does not know.
    UnknownProperty {
        /// Where the property's kind string starts.
        offset: usize,
        /// The kind as written.
        kind: String,
    },
    /// A nested array or struct would exceed [`crate::MAX_PROPERTY_DEPTH`].
    NestingLimit {
        /// Absolute offset of the rejected property's kind string length.
        offset: usize,
        /// Maximum number of array/struct levels allowed on one path.
        limit: usize,
    },
    /// The replay predates the versions this parser supports
    /// ([`crate::MIN_VERSION`]).
    UnsupportedVersion {
        /// Engine version.
        engine: i32,
        /// Licensee version.
        licensee: i32,
        /// Net version, absent in older replays.
        net: Option<i32>,
        /// Absolute offset of the version triple.
        offset: usize,
    },
    /// Bytes are left over after the header's property map.
    TrailingHeaderData {
        /// Absolute offset of the first leftover byte.
        offset: usize,
        /// Bytes left.
        bytes: usize,
    },
    /// Bytes are left over after the content section.
    TrailingContentData {
        /// Absolute offset of the first leftover byte.
        offset: usize,
        /// Bytes left.
        bytes: usize,
    },
    /// A header property the network decoder needs is absent or not an int.
    MissingProperty {
        /// The property's name.
        name: &'static str,
    },
    /// A table entry refers to an object index outside the object table.
    ObjectIndex {
        /// What referred to the object.
        what: &'static str,
        /// The index as written.
        index: i32,
    },
    /// The network stream could not be decoded. `frame` counts from zero and
    /// `bit` is the offset into the network stream where the fault was found.
    Network {
        /// Index of the frame being decoded.
        frame: usize,
        /// Bit offset into the network stream when the fault was found.
        bit: usize,
        /// What went wrong.
        fault: Fault,
    },
}

/// What went wrong inside the network stream. Wrapped by [`Error::Network`]
/// with the frame and bit offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The stream ended while `what` was being read.
    Truncated {
        /// What was being read.
        what: &'static str,
    },
    /// A frame time or delta is negative or a denormal; `bits` is the raw
    /// IEEE-754 value.
    BadTime {
        /// `"time"` or `"delta"`.
        what: &'static str,
        /// The value's raw `f32` bits.
        bits: u32,
    },
    /// A spawn names an object id outside the object table.
    ObjectOutOfRange {
        /// The object id as written.
        object: i32,
    },
    /// A spawned actor's class has no property cache (the table is incomplete).
    MissingCache {
        /// The actor's channel id.
        actor: i32,
        /// The object id it spawned as.
        object: i32,
    },
    /// An update names an actor channel that has no live actor.
    MissingActor {
        /// The actor's channel id.
        actor: i32,
    },
    /// An update uses a stream id its class does not define, or one whose
    /// attribute type this parser does not decode: add it to `data.rs`.
    UnknownAttribute {
        /// The actor's channel id.
        actor: i32,
        /// The object id the actor spawned as.
        object: i32,
        /// The stream id as written.
        stream_id: i32,
    },
    /// A player id names a platform this parser does not know.
    UnrecognizedRemoteId {
        /// The platform's system id.
        system_id: u8,
    },
    /// A string's length is negative-overflowing, over the 1 KiB limit or
    /// longer than the stream.
    BadText {
        /// The length field as written.
        size: i32,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Truncated {
                what,
                offset,
                needed,
                available,
            } => write!(
                f,
                "truncated at byte {offset}: {what} needs {needed} bytes, {available} left"
            ),
            Error::Crc {
                section,
                stored,
                actual,
                offset,
            } => write!(
                f,
                "{section} CRC mismatch at byte {offset}: stored {stored:#010x}, computed {actual:#010x}"
            ),
            Error::BadLength {
                what,
                offset,
                value,
            } => write!(f, "bad {what} {value} at byte {offset}"),
            Error::InvalidUtf8 { offset } => write!(f, "invalid UTF-8 string at byte {offset}"),
            Error::UnknownProperty { offset, kind } => {
                write!(f, "unknown header property kind {kind:?} at byte {offset}")
            }
            Error::NestingLimit { offset, limit } => {
                write!(
                    f,
                    "header property nesting exceeds {limit} levels at byte {offset}"
                )
            }
            Error::UnsupportedVersion {
                engine,
                licensee,
                net,
                offset,
            } => write!(
                f,
                "unsupported replay version {engine}.{licensee}.{} at byte {offset}: {}.{}.{} or later is required",
                net.map_or_else(|| "-".to_string(), |n| n.to_string()),
                crate::MIN_VERSION.0,
                crate::MIN_VERSION.1,
                crate::MIN_VERSION.2
            ),
            Error::TrailingHeaderData { offset, bytes } => {
                write!(
                    f,
                    "{bytes} bytes left after the header properties, from byte {offset}"
                )
            }
            Error::TrailingContentData { offset, bytes } => {
                write!(
                    f,
                    "{bytes} bytes left after the content section, from byte {offset}"
                )
            }
            Error::MissingProperty { name } => write!(f, "header property {name} is missing"),
            Error::ObjectIndex { what, index } => {
                write!(
                    f,
                    "{what} refers to object {index}, outside the object table"
                )
            }
            Error::Network { frame, bit, fault } => {
                write!(f, "network frame {frame}, bit {bit}: {fault}")
            }
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Truncated { what } => write!(f, "stream ended reading {what}"),
            Fault::BadTime { what, bits } => {
                write!(f, "frame {what} {} out of range", f32::from_bits(*bits))
            }
            Fault::ObjectOutOfRange { object } => {
                write!(f, "spawn of object {object}, outside the object table")
            }
            Fault::MissingCache { actor, object } => write!(
                f,
                "actor {actor} spawned as object {object}, which has no property cache"
            ),
            Fault::MissingActor { actor } => write!(f, "update for unknown actor {actor}"),
            Fault::UnknownAttribute {
                actor,
                object,
                stream_id,
            } => write!(
                f,
                "actor {actor} (object {object}): unknown or unimplemented stream id {stream_id}"
            ),
            Fault::UnrecognizedRemoteId { system_id } => {
                write!(f, "unrecognized player platform {system_id}")
            }
            Fault::BadText { size } => write!(f, "bad string length {size}"),
        }
    }
}

impl std::error::Error for Error {}
impl std::error::Error for Fault {}
