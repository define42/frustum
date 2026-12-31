#![doc = include_str!("README.md")]
#![forbid(unsafe_code)]

pub mod architecture;
mod coverage;
mod figure;
mod geometry;
pub mod id;
mod stl;

pub use figure::{Figure, FigurePart, Pose, HAIR_STYLES, POSES};
use std::fmt;

/// Names indexed by the five low bits of a shape 11 ID.
pub const DOOR_DESIGNS: [&str; 5] = ["Classic", "Panelled", "French", "Porthole", "Cottage"];
/// Height of the door opening in Quad layers, including room for an optional tile.
pub const DOOR_HEIGHT: i32 = 20;
/// Pivot offset from the hinge-side edge in studs, on the midplane of the part.
pub const DOOR_INSET: f64 = 0.15;
/// Height of a standard stud above its deck, in units of stud pitch.
pub const DEFAULT_STUD_HEIGHT: f64 = 0.22;

/// Shape codes match version 1 of the Frustum brick ID.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Shape {
    /// Full stud grid on a rectangular body.
    #[default]
    Brick = 0,
    /// Incline rising toward +Z with a rear stud row if space permits.
    Slope = 1,
    /// Two planes meeting along a concave valley.
    InnerCorner = 2,
    /// Smooth top with no studs.
    Tile = 3,
    /// Diagonal ridge with at most one stud at the high corner.
    ConvexCorner = 4,
    /// Full stud grid above an inclined underside.
    InvertedSlope = 5,
    /// Full stud grid above a diagonal ridge and at most one pocket.
    ConvexInvertedSlope = 6,
    /// Full stud grid above two inclines with an L-shaped pocket layout.
    InvertedInnerCorner = 7,
    /// Two studless roof faces meeting along a centred ridge parallel to X.
    RidgeTile = 8,
    /// Circular or elliptical body with square connectors inside the rim.
    RoundBrick = 9,
    /// Full stud grid above a tunnel running along Z.
    ArchBrick = 10,
    /// A four-stud side-mounted door, facing +Z with its hinge on the −X side.
    Door = 11,
    /// A posed toy figure with two boot pockets, facing local +Z.
    Minifigure = 42,
}

impl TryFrom<u8> for Shape {
    type Error = Error;

    fn try_from(code: u8) -> Result<Self, Error> {
        match code {
            0 => Ok(Self::Brick),
            1 => Ok(Self::Slope),
            2 => Ok(Self::InnerCorner),
            3 => Ok(Self::Tile),
            4 => Ok(Self::ConvexCorner),
            5 => Ok(Self::InvertedSlope),
            6 => Ok(Self::ConvexInvertedSlope),
            7 => Ok(Self::InvertedInnerCorner),
            8 => Ok(Self::RidgeTile),
            9 => Ok(Self::RoundBrick),
            10 => Ok(Self::ArchBrick),
            11 => Ok(Self::Door),
            42 => Ok(Self::Minifigure),
            _ => Err(Error::UnsupportedShape(code)),
        }
    }
}

/// Geometry detail for display. Independent of a brick's ID and physical shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Lod {
    /// Original display mesh with all configured connectors.
    #[default]
    Full = 0,
    /// Bare body with simplified curves and articulated figures.
    Medium = 1,
    /// Coarser curves and blocky figures for distant views.
    Low = 2,
}

/// Body height, excluding the studs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Height {
    /// Four thirds of the pitch.
    #[default]
    Full,
    /// One third of the pitch.
    Quad,
}

/// Local geometry settings. All lengths are in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dimensions {
    /// Centre-to-centre distance between studs.
    pub pitch: f64,
    /// Total gap between adjacent parts.
    pub clearance: f64,
    /// Also used as the pocket depth.
    pub stud_height: f64,
    /// Side of a square stud at its base.
    pub base_size: f64,
    /// Stud and pocket taper from vertical.
    pub angle_degrees: f64,
    /// Side of a square pocket at its opening.
    pub pocket_base_size: f64,
    /// Place pockets wherever the underside is level.
    pub include_bottom_pockets: bool,
}

impl Default for Dimensions {
    fn default() -> Self {
        let pitch = 10.0;
        Self {
            pitch,
            clearance: 0.2,
            stud_height: pitch * DEFAULT_STUD_HEIGHT,
            base_size: 6.8,
            angle_degrees: 20.0,
            pocket_base_size: 6.75,
            include_bottom_pockets: true,
        }
    }
}

/// A part specification. Validation happens when generating a mesh or STL.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brick {
    /// Local width in cells, 1–32.
    pub studs_x: u8,
    /// Local length in cells, 1–32.
    pub studs_z: u8,
    /// Body profile and stud arrangement.
    pub shape: Shape,
    /// Height at the thick end of the body.
    pub height: Height,
    /// Clockwise quarter-turns seen from above, from 0 to 3.
    pub direction: u8,
    /// Grid, clearance, stud and pocket settings.
    pub dimensions: Dimensions,
    /// Index into [DOOR_DESIGNS] for shape 11.
    pub door_design: u8,
    /// Index into [id::HANDLE_COLORS] for shape 11. Zero selects brass.
    pub handle_color: u8,
    /// Articulation and secondary colors for shape 42.
    pub figure: Figure,
}

impl Default for Brick {
    fn default() -> Self {
        Self::new(2, 4)
    }
}

impl Brick {
    /// A Full brick with the standard stud and pocket dimensions.
    pub fn new(studs_x: u8, studs_z: u8) -> Self {
        Self {
            studs_x,
            studs_z,
            shape: Shape::Brick,
            height: Height::Full,
            direction: 0,
            dimensions: Dimensions::default(),
            door_design: 0,
            handle_color: 0,
            figure: Figure::default(),
        }
    }

    /// Nominal mounting height in Quad layers. A door spans its full opening,
    /// even when the separate threshold tile is absent.
    pub fn height_layers(&self) -> i32 {
        match (self.shape, self.height) {
            (Shape::Door, _) => DOOR_HEIGHT,
            (_, Height::Full) => 4,
            (_, Height::Quad) => 1,
        }
    }

    /// Is there a stud on this cell of the full-detail top surface?
    /// Indices start at zero in the local grid, before rotation.
    pub fn has_stud(&self, x: u8, z: u8) -> bool {
        if x >= self.studs_x || z >= self.studs_z {
            return false;
        }
        let rear = self.studs_z > 1 && z == self.studs_z - 1;
        let side = self.studs_x > 1 && x == self.studs_x - 1;
        match self.shape {
            Shape::Brick
            | Shape::ArchBrick
            | Shape::InvertedSlope
            | Shape::InvertedInnerCorner
            | Shape::ConvexInvertedSlope => true,
            Shape::Slope => rear,
            Shape::InnerCorner => rear || side,
            Shape::ConvexCorner => rear && side,
            Shape::RoundBrick => self.round_connector(x, z),
            Shape::Tile | Shape::RidgeTile | Shape::Door | Shape::Minifigure => false,
        }
    }

    /// Rotate a local grid cell relative to the minimum corner of the turned
    /// brick. Signed indices allow checking neighbouring wall and hinge cells.
    pub fn rotate_cell(&self, x: i32, z: i32) -> (i32, i32) {
        let (w, d) = (i32::from(self.studs_x), i32::from(self.studs_z));
        match self.direction {
            0 => (x, z),
            1 => (d - 1 - z, x),
            2 => (w - 1 - x, d - 1 - z),
            _ => (z, w - 1 - x),
        }
    }

    /// Build the compact display mesh. Flat regions may contain T-junctions.
    pub fn mesh(&self) -> Result<Mesh, Error> {
        self.mesh_lod(Lod::Full)
    }

    /// Build a full-detail display mesh without covered top studs.
    ///
    /// Bit `dx` of `hidden[dz]` hides the stud at `(dx, dz)`, measured from
    /// the rotated footprint's minimum corner as in [Self::rotate_cell].
    /// Missing rows are zero. Bits outside the footprint or on cells without
    /// studs have no effect. This preserves the body, pockets and physical ID.
    pub fn mesh_with_hidden_studs(&self, hidden: &[u32]) -> Result<Mesh, Error> {
        geometry::generate(self, Lod::Full, true, None, hidden)
    }

    /// Build a display mesh at the requested level of detail.
    ///
    /// Medium and Low omit studs and pockets, preserving the underlying body
    /// profile. Use the original part for connection and clearance queries.
    pub fn mesh_lod(&self, lod: Lod) -> Result<Mesh, Error> {
        geometry::generate(self, lod, true, None, &[])
    }

    /// Full minifigure mesh and one rigid part identifier per triangle, in mesh order.
    pub fn figure_mesh_with_parts(&self) -> Result<(Mesh, Vec<FigurePart>), Error> {
        if self.shape != Shape::Minifigure {
            return Err(Error::InvalidFigure);
        }
        let mut parts = Vec::new();
        let mesh = geometry::generate(self, Lod::Full, true, Some(&mut parts), &[])?;
        Ok((mesh, parts))
    }

    /// Build a closed mesh with fully matched edges for printing.
    pub fn print_mesh(&self) -> Result<Mesh, Error> {
        geometry::generate(self, Lod::Full, false, None, &[])
    }
}

/// A rise along one local axis, before the part's rotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Incline {
    /// Coordinate where the slope reaches the level face or roof ridge, in mm.
    pub ridge: f64,
    /// Horizontal distance from the low edge to the ridge, in mm.
    pub run: f64,
    /// Positive vertical displacement per unit of horizontal run.
    pub grade: f64,
}

impl Incline {
    /// Angle from horizontal.
    pub fn angle_degrees(&self) -> f64 {
        self.grade.atan().to_degrees()
    }
}

/// Profile of the inclined faces in the part's local coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slope {
    /// Body thickness at the thin end, in mm.
    pub toe: f64,
    /// Primary incline. On a Ridge Tile this describes the half from −Z to the ridge.
    pub z: Incline,
    /// A second incline for corner shapes.
    pub x: Option<Incline>,
    /// Whether the inclines form the underside.
    pub inverted: bool,
    /// Whether the two corner planes meet at a convex diagonal ridge.
    pub convex: bool,
}

/// Flat-shaded triangles in millimetres with Y up, after applying direction.
#[derive(Clone, Debug)]
pub struct Mesh {
    /// Three consecutive vertices per triangle.
    pub positions: Vec<[f32; 3]>,
    /// Outward unit vector at each vertex.
    pub normals: Vec<[f32; 3]>,
    /// Texture coordinates at each vertex.
    pub uvs: Vec<[f32; 2]>,
    /// Figure and door sRGB overrides per triangle. None uses the primary color.
    /// Uniform parts leave this vector empty.
    pub colors: Vec<Option<u32>>,
    /// Number of raised studs.
    pub stud_count: usize,
    /// Number of full tapered pockets that accept a stud connection.
    pub pocket_count: usize,
    /// Number of straight-sided recesses that provide stud clearance only.
    pub partial_pocket_count: usize,
    /// Local profile for slopes and corners.
    pub slope: Option<Slope>,
}

impl Mesh {
    /// Number of complete triangles in the position buffer.
    pub fn triangle_count(&self) -> usize {
        self.positions.len() / 3
    }
}

/// Failures detected before returning a mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The local footprint is outside 1–32 cells per side.
    InvalidSize,
    /// A direction exceeds three quarter-turns.
    InvalidDirection,
    /// The specified code has no associated geometry.
    UnsupportedShape(u8),
    /// A linear dimension, clearance or taper is invalid.
    InvalidDimensions,
    /// A stud would collapse or extend to the edge of a cell.
    StudFit,
    /// A pocket would collapse or intersect the top or side.
    PocketFit,
    /// A figure requires a 2×1 Full body and valid colors and joint angles.
    InvalidFigure,
    /// A door requires a 4×1 Full mounting grid, a supported design and a handle colour.
    InvalidDoor,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidDoor => "use a 4×1 Full door with a supported design and handle color",
            Self::InvalidFigure => "use a 2×1 Full minifigure with valid colors and joint angles",
            Self::InvalidSize => "each side must be between 1 and 32 studs",
            Self::InvalidDirection => "direction must be between 0 and 3",
            Self::UnsupportedShape(code) => return write!(f, "no geometry for shape {code}"),
            Self::InvalidDimensions => "check pitch, clearance, stud dimensions and taper",
            Self::StudFit => "leave a rim around each stud and a flat top",
            Self::PocketFit => "leave a rim around each pocket and a ceiling below the top face",
        })
    }
}

impl std::error::Error for Error {}
