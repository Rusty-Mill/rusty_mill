//! The content section's length-prefixed tables around the network stream
//! (`replay-file-format.md` §4).

use crate::error::Error;
use crate::reader::Reader;

/// A seek point into the network stream.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyFrame {
    /// Match time in seconds.
    pub time: f32,
    /// Frame index.
    pub frame: i32,
    /// Byte position of the frame in the network data.
    pub position: i32,
}

/// A debug log line the game recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct DebugInfo {
    /// Frame it was logged on.
    pub frame: i32,
    /// Who logged it.
    pub user: String,
    /// The message.
    pub text: String,
}

/// A highlight marker (goal, save, ...).
#[derive(Debug, Clone, PartialEq)]
pub struct TickMark {
    /// What happened.
    pub description: String,
    /// Frame it happened on.
    pub frame: i32,
}

/// A class's index in the object table.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassIndex {
    /// Class name.
    pub class: String,
    /// Its object index.
    pub index: i32,
}

/// One property a class can replicate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CacheProp {
    /// The property's object index.
    pub object_ind: i32,
    /// The compact id the stream uses for it.
    pub stream_id: i32,
}

/// A class's replicated properties; subclasses inherit their parents'.
#[derive(Debug, Clone, PartialEq)]
pub struct ClassNetCache {
    /// The class's object index.
    pub object_ind: i32,
    /// Parent cache id.
    pub parent_id: i32,
    /// This cache's id.
    pub cache_id: i32,
    /// The class's own properties.
    pub properties: Vec<CacheProp>,
}

/// Everything in the content section except the network stream itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Tables {
    /// Map packages.
    pub levels: Vec<String>,
    /// Seek index.
    pub keyframes: Vec<KeyFrame>,
    /// Debug log.
    pub debug_info: Vec<DebugInfo>,
    /// Highlight markers.
    pub tick_marks: Vec<TickMark>,
    /// Packages.
    pub packages: Vec<String>,
    /// Object id to name: classes, archetypes and properties.
    pub objects: Vec<String>,
    /// Name id to name.
    pub names: Vec<String>,
    /// Class to object index.
    pub class_indices: Vec<ClassIndex>,
    /// Property dispatch, per class.
    pub net_cache: Vec<ClassNetCache>,
}

/// Split a content section into its tables and the bit-packed network data.
pub(crate) fn parse(content: &[u8], base: usize) -> Result<(Tables, &[u8]), Error> {
    let mut r = Reader::new(content, base);
    let levels = list(&mut r, "levels", |r| r.text("level"))?;
    let keyframes = list(&mut r, "keyframes", |r| {
        Ok(KeyFrame {
            time: r.f32("keyframe time")?,
            frame: r.i32("keyframe frame")?,
            position: r.i32("keyframe position")?,
        })
    })?;
    let network_len = r.len("network size")?;
    let network = r.take(network_len, "network data")?;
    let debug_info = list(&mut r, "debug info", |r| {
        Ok(DebugInfo {
            frame: r.i32("debug frame")?,
            user: r.text("debug user")?,
            text: r.text("debug text")?,
        })
    })?;
    let tick_marks = list(&mut r, "tick marks", |r| {
        Ok(TickMark {
            description: r.text("tick mark")?,
            frame: r.i32("tick mark frame")?,
        })
    })?;
    let packages = list(&mut r, "packages", |r| r.text("package"))?;
    let objects = list(&mut r, "objects", |r| r.text("object"))?;
    let names = list(&mut r, "names", |r| r.text("name"))?;
    let class_indices = list(&mut r, "class indices", |r| {
        Ok(ClassIndex {
            class: r.name("class name")?,
            index: r.i32("class index")?,
        })
    })?;
    let net_cache = list(&mut r, "net cache", |r| {
        Ok(ClassNetCache {
            object_ind: r.i32("cache object")?,
            parent_id: r.i32("cache parent")?,
            cache_id: r.i32("cache id")?,
            properties: list(r, "cache properties", |r| {
                Ok(CacheProp {
                    object_ind: r.i32("property object")?,
                    stream_id: r.i32("property stream id")?,
                })
            })?,
        })
    })?;
    let tables = Tables {
        levels,
        keyframes,
        debug_info,
        tick_marks,
        packages,
        objects,
        names,
        class_indices,
        net_cache,
    };
    Ok((tables, network))
}

/// A count, then that many items. The count is not trusted to size an
/// allocation: every item consumes at least four bytes, so a lying count runs
/// out of data long before it runs out of memory.
fn list<T>(
    r: &mut Reader<'_>,
    what: &'static str,
    mut item: impl FnMut(&mut Reader<'_>) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let n = r.len(what)?;
    let mut out = Vec::new();
    for _ in 0..n {
        out.push(item(r)?);
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn le(v: i32) -> [u8; 4] {
        v.to_le_bytes()
    }

    fn empty_tables(network: &[u8]) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend(le(0)); // levels
        c.extend(le(0)); // keyframes
        c.extend(le(network.len() as i32));
        c.extend(network);
        for _ in 0..7 {
            c.extend(le(0)); // debug, ticks, packages, objects, names, classes, cache
        }
        c
    }

    #[test]
    fn empty_tables_leave_the_network_bytes() {
        let content = empty_tables(b"\x01\x02\x03");
        let (t, net) = parse(&content, 0).unwrap();
        assert_eq!(net, b"\x01\x02\x03");
        assert!(t.objects.is_empty() && t.net_cache.is_empty());
    }

    #[test]
    fn a_lying_count_is_truncation_not_an_allocation() {
        let mut c = Vec::new();
        c.extend(le(i32::MAX)); // a billion levels
        let err = parse(&c, 40).unwrap_err();
        assert!(matches!(err, Error::Truncated { offset: 44, .. }), "{err}");
    }

    #[test]
    fn a_negative_network_size_is_a_bad_length() {
        let mut c = Vec::new();
        c.extend(le(0));
        c.extend(le(0));
        c.extend(le(-1));
        assert!(matches!(
            parse(&c, 0),
            Err(Error::BadLength {
                what: "network size",
                value: -1,
                ..
            })
        ));
    }

    #[test]
    fn every_truncation_of_a_good_section_is_an_error() {
        let full = empty_tables(b"net");
        for cut in 0..full.len() {
            assert!(parse(&full[..cut], 0).is_err(), "cut {cut}");
        }
        assert!(parse(&full, 0).is_ok());
    }
}
