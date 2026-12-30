//! Frustum v1 IDs. The six-bit shape field preserves unassigned codes until
//! [`BrickId::brick`] is asked to construct a supported shape.

use crate::{Brick, Error, Figure, Height, Pose, Shape};
use std::{fmt, str::FromStr};

const VERSION: u64 = 1;
const RESERVED: u64 = 0x0888_8800_0000_0800;

/// Refractive indices by v1 IOR code, matching `src/brick-id.mjs`.
pub const IOR_VALUES: [f32; 8] = [1.00, 1.33, 1.49, 1.50, 1.52, 1.59, 1.65, 2.33];

/// Surface roughness by v1 roughness code, matching `src/brick-id.mjs`.
pub const ROUGHNESS_VALUES: [f32; 16] = [
    0., 0.01, 0.02, 0.05, 0.08, 0.12, 0.15, 0.20, 0.25, 0.30, 0.35, 0.40, 0.50, 0.65, 0.80, 1.,
];

/// Handle palette for shape 11, in order of the five-bit code in bits 9–5.
/// Entries are 24-bit sRGB, matching the Studio palette. Zero selects brass.
pub const HANDLE_COLORS: [u32; 32] = [
    0xffb32e, 0xc4cbd3, 0x272d35, 0xfafaf6, 0x7e8c99, 0x515b66, 0xb56a3d, 0x815337, 0xe5c49b,
    0xda9183, 0xf6d875, 0xfff1cf, 0xa57c55, 0x633d2d, 0x412723, 0x812b3a, 0xcc3032, 0xed7025,
    0xfadc28, 0xa2c948, 0x3d9457, 0x215f49, 0x207e7d, 0x4dc7c4, 0x62c3ec, 0x2475c8, 0x24455d,
    0x51418f, 0x9658ad, 0xcb4f88, 0xf9a4ba, 0xc4a5e6,
];

/// Hair palette for shape 42, in order of the five-bit code in bits 9–5.
/// Entries are 24-bit sRGB, matching the Studio palette.
pub const HAIR_COLORS: [u32; 32] = [
    0x211c1a, 0x38241e, 0x462e25, 0x663d2a, 0x805133, 0xa46e45, 0xc28b5b, 0xe9b880, 0x582228,
    0x812d22, 0xab4126, 0xd4672f, 0xe49d37, 0xf3c559, 0xf8da8e, 0xffebbd, 0x101927, 0x384353,
    0x636270, 0x908780, 0xb4bdc9, 0xdedbd5, 0xfff5e3, 0xffffff, 0xb73660, 0xf17caa, 0x693987,
    0xa486da, 0x3157ad, 0x41b5cd, 0x137368, 0x68a33a,
];

/// Nearest hair shade by squared sRGB distance, preferring the lower index on ties.
pub fn hair_color_index(rgb: u32) -> u8 {
    (0..32)
        .min_by_key(|&i| {
            let color = HAIR_COLORS[i as usize];
            [16, 8, 0]
                .into_iter()
                .map(|shift| {
                    ((rgb >> shift) & 255u32)
                        .abs_diff((color >> shift) & 255u32)
                        .pow(2)
                })
                .sum::<u32>()
        })
        .unwrap()
}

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
    /// Raw design index for shape 11, including unassigned codes 5–31.
    pub door_design: u8,
    /// Door handle palette index into [HANDLE_COLORS], 0–31.
    pub handle_color: u8,
    /// For type 42 the ID stores the hair codes and whether both legs are at 90°.
    /// Other joint angles and secondary colours are per-instance settings.
    pub figure: Figure,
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
    /// Pack the six validated v1 material codes into 17 contiguous bits.
    /// The result fits exactly in the renderer's single f32 material slot.
    pub fn material_bits(&self) -> u32 {
        u32::from(self.roughness)
            | u32::from(self.ior_code) << 4
            | u32::from(self.metalness) << 7
            | u32::from(self.emission) << 8
            | u32::from(self.transmission) << 11
            | u32::from(self.opacity) << 14
    }

    /// A Full brick with direction zero and the default material codes.
    /// [`BrickId::encode`] validates all fields after edits.
    pub fn new(studs_x: u8, studs_z: u8, color: u32) -> Self {
        Self {
            studs_x,
            studs_z,
            height: Height::Full,
            shape_type: Shape::Brick as u8,
            door_design: 0,
            handle_color: 0,
            figure: Figure::default(),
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
        if p.shape_type != Shape::Door as u8 && (p.door_design != 0 || p.handle_color != 0) {
            return Err(IdError(
                "only a door can select a door design or handle color",
            ));
        }
        let lower = if p.shape_type == Shape::Door as u8 {
            if (p.studs_x, p.studs_z, p.height) != (4, 1, Height::Full) {
                return Err(IdError("a door uses a 4×1 Full mounting grid"));
            }
            if p.door_design > 31 {
                return Err(IdError("door design must be 0–31"));
            }
            if p.handle_color as usize >= HANDLE_COLORS.len() {
                return Err(IdError("handle color must be 0–31"));
            }
            (u64::from(p.handle_color) << 5) | u64::from(p.door_design)
        } else if p.shape_type == Shape::Minifigure as u8 {
            if (p.studs_x, p.studs_z, p.height) != (2, 1, Height::Full) {
                return Err(IdError("a minifigure uses a 2×1 Full mounting grid"));
            }
            let f = p.figure;
            f.validate_id()
                .map_err(|_| IdError("invalid minifigure settings"))?;
            let sitting = f.pose.left_leg == 90 && f.pose.right_leg == 90;
            (u64::from(sitting) << 10) | (u64::from(f.hair_color) << 5) | u64::from(f.hair_style)
        } else {
            (u64::from(p.height == Height::Quad) << 10)
                | (u64::from(p.studs_z - 1) << 5)
                | u64::from(p.studs_x - 1)
        };
        // Adding half the divisor gives the same rounding as Math.round in JS.
        let channel = |shift: u32| (u64::from((p.color >> shift) & 255) * 63 + 127) / 255;
        let mut raw =
            (VERSION << 60) | (channel(16) << 28) | (channel(8) << 22) | (channel(0) << 16) | lower;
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
        let shape_type = field(34, 63);
        let mut figure = Figure::default();
        let mut door_design = 0;
        let mut handle_color = 0;
        let (studs_x, studs_z, height) = if shape_type == Shape::Door as u8 {
            door_design = field(0, 31);
            handle_color = field(5, 31);
            (4, 1, Height::Full)
        } else if shape_type == Shape::Minifigure as u8 {
            figure.hair_style = field(0, 31);
            figure.hair_color = field(5, 31);
            if field(10, 1) != 0 {
                figure.pose = Pose::named("sitting").expect("built-in pose");
            }
            (2, 1, Height::Full)
        } else {
            let height = if field(10, 1) == 0 {
                Height::Full
            } else {
                Height::Quad
            };
            (field(0, 31) + 1, field(5, 31) + 1, height)
        };
        Parameters {
            studs_x,
            studs_z,
            height,
            shape_type,
            door_design,
            handle_color,
            figure,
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
        let shape = Shape::try_from(p.shape_type)?;
        if shape == Shape::Minifigure {
            p.figure.validate()?;
        }
        if shape == Shape::Door && p.door_design as usize >= crate::DOOR_DESIGNS.len() {
            return Err(Error::InvalidDoor);
        }
        Ok(Brick {
            shape,
            door_design: p.door_design,
            handle_color: p.handle_color,
            figure: p.figure,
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
        if (raw >> 34) & 63 == Shape::Door as u64 && raw & (1 << 10) != 0 {
            return Err(IdError("bit 10 must be zero for a door"));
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
        assert_eq!(Shape::try_from(12), Err(Error::UnsupportedShape(12)));
    }

    #[test]
    fn door_ids_keep_the_footprint_separate_from_design_and_handle_bits() {
        for direction in 0..4 {
            for fields in 0..1024_u64 {
                let design = (fields & 31) as u8;
                let handle_color = (fields >> 5) as u8;
                let p = Parameters {
                    shape_type: Shape::Door as u8,
                    door_design: design,
                    handle_color,
                    direction,
                    ..Parameters::new(4, 1, 0x287da1)
                };
                let id = BrickId::encode(p).unwrap();
                let raw = 0x1730_002c_a7e8_8000 | (u64::from(direction) << 45) | fields;
                assert_eq!(id.raw(), raw);
                assert_eq!(BrickId::try_from(raw), Ok(id));
                assert_eq!(
                    id.decode(),
                    Parameters {
                        color: 0x287da2,
                        ..p
                    }
                );
                assert_eq!(BrickId::encode(id.decode()), Ok(id));
                if (design as usize) < crate::DOOR_DESIGNS.len() {
                    let door = id.brick().unwrap();
                    assert_eq!(door.shape, Shape::Door);
                    assert_eq!(door.door_design, design);
                    assert_eq!(door.handle_color, handle_color);
                } else {
                    assert_eq!(id.brick(), Err(Error::InvalidDoor));
                }
            }
        }
        let base = 0x1730_002c_a7e8_8000;
        assert!(BrickId::try_from(base | (1 << 10)).is_err());
        let p = BrickId::try_from(base).unwrap().decode();
        for invalid in [
            Parameters { studs_x: 3, ..p },
            Parameters { studs_z: 2, ..p },
            Parameters {
                height: Height::Quad,
                ..p
            },
            Parameters {
                door_design: 32,
                ..p
            },
            Parameters {
                handle_color: 32,
                ..p
            },
            Parameters {
                shape_type: Shape::Brick as u8,
                handle_color: 1,
                ..p
            },
        ] {
            assert!(BrickId::encode(invalid).is_err());
        }
    }

    #[test]
    fn unassigned_codes_round_trip_without_geometry() {
        let id: BrickId = "0x134512940A93B023".parse().unwrap();
        let p = id.decode();
        assert_eq!((p.shape_type, p.color), (37, 0x00aa4d));
        assert_eq!((p.roughness, p.metalness, p.transmission), (11, 1, 2));
        assert_eq!((p.ior_code, p.opacity, p.emission), (4, 3, 5));
        assert_eq!(p.material_bits(), 0xd5cb);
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
