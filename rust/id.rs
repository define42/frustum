//! Frustum v1 IDs. The six-bit shape field preserves unassigned codes until
//! [`BrickId::brick`] is asked to construct a supported shape.

use crate::{Brick, Error, Height, Shape};
use std::{fmt, str::FromStr};

const VERSION: u64 = 1;
const RESERVED: u64 = 0x0888_8800_0000_0800;

/// A validated 64-bit ID. Its text form is `0x` followed by 16 hex digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BrickId(u64);

/// Invalid ID syntax, version, reserved bits or parameter value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdError(&'static str);

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for IdError {}

/// Local footprint, placement and material codes stored in a v1 ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parameters {
    /// Local X grid count, 1–32.
    pub studs_x: u8,
    /// Local Z grid count, 1–32.
    pub studs_z: u8,
    /// Body height at the high end.
    pub height: Height,
    /// Shape code, 0–63.
    pub shape_type: u8,
    /// Clockwise quarter turns viewed from above, 0–3.
    pub direction: u8,
    /// 24-bit sRGB (`0xRRGGBB`). The ID stores six bits per channel.
    pub color: u32,
    /// Roughness table index, 0–15.
    pub roughness: u8,
    /// Nonmetal (0) or metal (1).
    pub metalness: u8,
    /// Transmission code, 0–7.
    pub transmission: u8,
    /// Refractive index table entry, 0–7.
    pub ior_code: u8,
    /// Opacity code, 0–7.
    pub opacity: u8,
    /// Emission code, 0–7.
    pub emission: u8,
}

impl Parameters {
    /// A Full brick with direction zero and the default material codes.
    /// [`BrickId::encode`] validates all fields after edits.
    pub fn new(studs_x: u8, studs_z: u8, color: u32) -> Self {
        Self {
            studs_x,
            studs_z,
            height: Height::Full,
            shape_type: Shape::Brick as u8,
            direction: 0,
            color,
            roughness: 8,
            metalness: 0,
            transmission: 0,
            ior_code: 3,
            opacity: 7,
            emission: 0,
        }
    }
}

impl BrickId {
    /// The packed unsigned integer. Use `to_be_bytes()` for binary interchange.
    pub fn raw(self) -> u64 {
        self.0
    }

    /// Check the field ranges and round each sRGB channel to its nearest RGB666 level.
    pub fn encode(p: Parameters) -> Result<Self, IdError> {
        if !(1..=32).contains(&p.studs_x) || !(1..=32).contains(&p.studs_z) {
            return Err(IdError("grid counts must be between 1 and 32"));
        }
        if p.color > 0xff_ffff {
            return Err(IdError("expected a 24-bit sRGB color"));
        }
        // Adding half the divisor gives the same rounding as Math.round in JS.
        let channel = |shift: u32| (u64::from((p.color >> shift) & 255) * 63 + 127) / 255;
        let mut raw = (VERSION << 60)
            | (channel(16) << 28)
            | (channel(8) << 22)
            | (channel(0) << 16)
            | (u64::from(p.height == Height::Quad) << 10)
            | (u64::from(p.studs_z - 1) << 5)
            | u64::from(p.studs_x - 1);
        for (code, max, shift, message) in [
            (p.opacity, 7, 56, "opacity must be 0–7"),
            (p.ior_code, 7, 52, "ior_code must be 0–7"),
            (p.emission, 7, 48, "emission must be 0–7"),
            (p.direction, 3, 45, "direction must be 0–3"),
            (p.metalness, 1, 44, "metalness must be 0 or 1"),
            (p.transmission, 7, 40, "transmission must be 0–7"),
            (p.shape_type, 63, 34, "shape_type must be 0–63"),
            (p.roughness, 15, 12, "roughness must be 0–15"),
        ] {
            if code > max {
                return Err(IdError(message));
            }
            raw |= u64::from(code) << shift;
        }
        Ok(Self(raw))
    }

    /// Decode all codes and expand the stored RGB666 color to 24-bit sRGB.
    pub fn decode(self) -> Parameters {
        let field = |shift: u32, mask: u64| ((self.0 >> shift) & mask) as u8;
        let channel = |shift| (u32::from(field(shift, 63)) * 255 + 31) / 63;
        Parameters {
            studs_x: field(0, 31) + 1,
            studs_z: field(5, 31) + 1,
            height: if field(10, 1) == 0 {
                Height::Full
            } else {
                Height::Quad
            },
            shape_type: field(34, 63),
            direction: field(45, 3),
            color: (channel(28) << 16) | (channel(22) << 8) | channel(16),
            roughness: field(12, 15),
            metalness: field(44, 1),
            transmission: field(40, 7),
            ior_code: field(52, 7),
            opacity: field(56, 7),
            emission: field(48, 7),
        }
    }

    /// Build a standard part with its stored direction. Unassigned shapes return an error.
    /// Use [`Self::decode`] for color and material codes.
    pub fn brick(self) -> Result<Brick, Error> {
        let p = self.decode();
        Ok(Brick {
            shape: Shape::try_from(p.shape_type)?,
            height: p.height,
            direction: p.direction,
            ..Brick::new(p.studs_x, p.studs_z)
        })
    }
}

impl TryFrom<u64> for BrickId {
    type Error = IdError;

    fn try_from(raw: u64) -> Result<Self, IdError> {
        if raw >> 60 != VERSION {
            return Err(IdError("expected a version 1 brick ID"));
        }
        if raw & RESERVED != 0 {
            return Err(IdError("reserved bits must be zero"));
        }
        Ok(Self(raw))
    }
}

impl FromStr for BrickId {
    type Err = IdError;

    fn from_str(text: &str) -> Result<Self, IdError> {
        let invalid = IdError("expected 0x and exactly 16 hexadecimal digits");
        let digits = text
            .strip_prefix("0x")
            .or_else(|| text.strip_prefix("0X"))
            .ok_or(invalid)?;
        if digits.len() != 16 || !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid);
        }
        Self::try_from(u64::from_str_radix(digits, 16).map_err(|_| invalid)?)
    }
}

impl fmt::Display for BrickId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:016X}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn javascript_slope_and_rotated_gold() {
        let mut p = Parameters::new(4, 3, 0xd92323);
        p.shape_type = Shape::Slope as u8;
        let id = BrickId::encode(p).unwrap();
        assert_eq!(id.raw(), 0x1730_0007_6249_8043);
        assert_eq!(id.decode().color, 0xdb2424);
        assert_eq!(id.brick().unwrap().shape, Shape::Slope);
        let gold: BrickId = "0X17303003fd407461".parse().unwrap();
        assert_eq!(gold.to_string(), "0x17303003FD407461");
        let part = gold.brick().unwrap();
        assert_eq!((part.studs_x, part.studs_z, part.direction), (2, 4, 1));
        assert_eq!(part.height, Height::Quad);
        assert_eq!(BrickId::encode(gold.decode()), Ok(gold));
    }

    #[test]
    fn inverted_inner_corner_id() {
        let mut p = Parameters::new(2, 2, 0x008f4c);
        p.shape_type = Shape::InvertedInnerCorner as u8;
        let id = BrickId::encode(p).unwrap();
        assert_eq!(id.raw(), 0x1730_001c_08d3_8021);
        assert_eq!(id.brick().unwrap().shape, Shape::InvertedInnerCorner);
    }

    #[test]
    fn ridge_tile_id() {
        let mut p = Parameters::new(3, 3, 0xc45a2a);
        p.shape_type = Shape::RidgeTile as u8;
        let id = BrickId::encode(p).unwrap();
        assert_eq!(id.raw(), 0x1730_0023_058a_8042);
        assert_eq!(id.brick().unwrap().shape, Shape::RidgeTile);
    }

    #[test]
    fn round_brick_id() {
        let mut p = Parameters::new(3, 3, 0x2576c2);
        p.shape_type = Shape::RoundBrick as u8;
        let id = BrickId::encode(p).unwrap();
        assert_eq!(id.raw(), 0x1730_0024_9770_8042);
        assert_eq!(id.brick().unwrap().shape, Shape::RoundBrick);
    }

    #[test]
    fn arch_brick_id() {
        let mut p = Parameters::new(4, 1, 0xe5ad52);
        p.shape_type = Shape::ArchBrick as u8;
        let id = BrickId::encode(p).unwrap();
        assert_eq!(id.raw(), 0x1730_002b_9ad4_8003);
        assert_eq!(id.brick().unwrap().shape, Shape::ArchBrick);
        assert_eq!(Shape::try_from(11), Err(Error::UnsupportedShape(11)));
    }

    #[test]
    fn unassigned_codes_round_trip_without_geometry() {
        let id: BrickId = "0x134512940A93B023".parse().unwrap();
        let p = id.decode();
        assert_eq!((p.shape_type, p.color), (37, 0x00aa4d));
        assert_eq!((p.roughness, p.metalness, p.transmission), (11, 1, 2));
        assert_eq!((p.ior_code, p.opacity, p.emission), (4, 3, 5));
        assert_eq!(BrickId::encode(p), Ok(id));
        assert_eq!(id.brick(), Err(Error::UnsupportedShape(37)));
    }

    #[test]
    fn rgb666_levels_round_trip() {
        for rgb in 0..=0x3ffff {
            let id = BrickId::try_from(0x1730_0000_0000_8061 | (rgb << 16)).unwrap();
            assert_eq!(BrickId::encode(id.decode()), Ok(id));
        }
    }

    #[test]
    fn invalid_ids_and_overflowing_fields() {
        let base = 1u64 << 60;
        for bit in [59, 55, 51, 47, 43, 11] {
            assert!(BrickId::try_from(base | (1 << bit)).is_err());
        }
        for text in [
            "0x1000",
            "0x2000000000000000",
            "1000000000000000",
            "0x1000000000000000 ",
        ] {
            assert!(text.parse::<BrickId>().is_err());
        }
        assert!(BrickId::encode(Parameters::new(0, 1, 0)).is_err());
        assert!(BrickId::encode(Parameters::new(1, 1, 0x1000000)).is_err());
        let mut p = Parameters::new(32, 32, 0);
        p.metalness = 2;
        assert!(BrickId::encode(p).is_err());
    }
}
