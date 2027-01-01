//! Castles of a siege, `castle.<alignment>.<fort|citadel|castle>.h4d` and
//! `castle.garrison.garrison.h4d`: which walls, towers, gates and pieces of ground stand on
//! the battlefield, and where. (The town screen is something else: `layers.town.*` and
//! `animation.town.*`.)
//!
//! Layout (reader rva `1e8690`): u8 version, u16 number of parts; a part is the name of a
//! `combat_object` (u16 length + characters, without the `combat_object.` prefix) and two i32,
//! its place. The game also accepts version 0, whose names it converts (`47a300`); no file
//! has it, so we refuse it instead of guessing.

use crate::reader::{bad, Reader, Result};

/// The units of a place in one cell of the battlefield.
pub const UNITS_PER_CELL: i32 = 16;

/// One wall, tower, gate or piece of ground.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastlePart {
    /// Name of the model without `combat_object.`, such as `castle.life.fort.gate.intact`.
    pub model: String,
    /// The upper corner of the model as (x, y) of the battlefield, in sixteenths of a cell.
    /// The units and the axes come from the pictures: drawn this way the walls close up
    /// (`examples/dump_castles.rs`). One part sticks out of the field: a value may be
    /// negative.
    pub position: (i32, i32),
}

/// All parts of a castle, in the order of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastleLayout {
    pub parts: Vec<CastlePart>,
}

impl CastleLayout {
    /// Parse a `castle.*.h4d` file, which has to end with the last part.
    pub fn read(data: &[u8]) -> Result<CastleLayout> {
        let mut r = Reader::new(data);
        let version = r.u8()?;
        if version != 1 {
            return bad(format!("castle version {version}, only 1 is known"));
        }
        // No `with_capacity(count)`: the count of a damaged file is not to be trusted.
        let count = r.u16()?;
        let mut parts = Vec::new();
        for _ in 0..count {
            parts.push(CastlePart { model: r.str16()?, position: (r.i32()?, r.i32()?) });
        }
        if r.remaining() != 0 {
            return bad(format!("{} bytes left after {count} castle parts", r.remaining()));
        }
        Ok(CastleLayout { parts })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(version: u8, parts: &[(&str, i32, i32)]) -> Vec<u8> {
        let mut out = vec![version];
        out.extend((parts.len() as u16).to_le_bytes());
        for (name, x, y) in parts {
            out.extend((name.len() as u16).to_le_bytes());
            out.extend(name.as_bytes());
            out.extend(x.to_le_bytes());
            out.extend(y.to_le_bytes());
        }
        out
    }

    #[test]
    fn reads_parts_in_order() {
        let data = encode(1, &[("castle.test.gate", 768, 736), ("castle.test.ground", -16, 0)]);
        let castle = CastleLayout::read(&data).unwrap();
        assert_eq!(castle.parts.len(), 2);
        assert_eq!(castle.parts[0], CastlePart { model: "castle.test.gate".into(), position: (768, 736) });
        assert_eq!(castle.parts[1].position, (-16, 0));
    }

    #[test]
    fn rejects_damaged_files() {
        let good = encode(1, &[("castle.test.gate", 768, 736)]);
        for cut in 0..good.len() {
            assert!(CastleLayout::read(&good[..cut]).is_err(), "cut at {cut}");
        }
        let mut long = good.clone();
        long.push(0);
        assert!(CastleLayout::read(&long).is_err(), "a byte too many");
        let mut many = good.clone();
        many[1..3].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(CastleLayout::read(&many).is_err(), "more parts than data");
        for version in [0, 2, 255] {
            assert!(CastleLayout::read(&encode(version, &[])).is_err(), "version {version}");
        }
    }
}
