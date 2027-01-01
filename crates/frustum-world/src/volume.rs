//! Absolute terrain boundaries in Quads. Physics and authored offsets use
//! signed, sea-relative coordinates. Never subtract two u16 heights directly.
use crate::{Column, World, PLOT_STUDS};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const BEDROCK: u16 = 0;
pub const STREET_LEVEL: u16 = 1 << 15;
pub const SEA_LEVEL: u16 = (-crate::MIN_ELEVATION) as u16;
pub const SKY_LIMIT: u16 = u16::MAX;
pub const SECTION_HEIGHT: u16 = 96;
pub const MAX_INTERVALS: usize = 32;

pub const fn elevation(y: u16) -> i32 {
    y as i32 - SEA_LEVEL as i32
}

pub fn absolute_y(y: i32) -> Option<u16> {
    u16::try_from(y.checked_add(SEA_LEVEL.into())?).ok()
}

/// Half-open interval [bottom, top) in absolute Quad layers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub bottom: u16,
    pub top: u16,
}

impl Span {
    pub fn contains(self, y: u16) -> bool {
        (self.bottom..self.top).contains(&y)
    }

    pub(super) fn intersect(self, other: Self) -> Option<Self> {
        let bottom = self.bottom.max(other.bottom);
        let top = self.top.min(other.top);
        (bottom < top).then_some(Self { bottom, top })
    }
}

/// One implicit solid from bedrock to top, minus any internal voids.
/// Independent water intervals can fill a void or sit above the terrain.
/// A flat, dry column allocates no heap storage regardless of its height.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TerrainColumn {
    pub top: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = MAX_INTERVALS))]
    pub cavities: Vec<Span>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = MAX_INTERVALS))]
    pub water: Vec<Span>,
}

impl TerrainColumn {
    pub fn flat(top: u16) -> Self {
        Self {
            top,
            cavities: vec![],
            water: vec![],
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        for spans in [&self.cavities, &self.water] {
            if spans.len() > MAX_INTERVALS
                || spans.iter().any(|s| s.bottom >= s.top)
                || spans.windows(2).any(|p| p[0].top >= p[1].bottom)
            {
                return Err(format!(
                    "Expected at most {MAX_INTERVALS} ordered, nonempty intervals with gaps"
                ));
            }
        }
        if self.cavities.last().is_some_and(|s| s.top >= self.top) {
            return Err("Cavities must end below the terrain top".into());
        }
        if self.water.iter().any(|w| {
            w.bottom < self.top
                && !self
                    .cavities
                    .iter()
                    .any(|c| c.bottom <= w.bottom && w.top <= c.top)
        }) {
            return Err("Water intersects solid terrain".into());
        }
        Ok(())
    }

    pub fn solids(&self) -> impl Iterator<Item = Span> + '_ {
        let mut bottom = BEDROCK;
        self.cavities
            .iter()
            .copied()
            .chain(std::iter::once(Span {
                bottom: self.top,
                top: self.top,
            }))
            .filter_map(move |gap| {
                let solid = Span {
                    bottom,
                    top: gap.bottom,
                };
                bottom = gap.top;
                (solid.bottom < solid.top).then_some(solid)
            })
    }

    pub fn is_solid(&self, y: u16) -> bool {
        y < self.top && !self.cavities.iter().any(|s| s.contains(y))
    }

    /// The open space containing a point, including its floor and optional roof.
    /// A point in solid rock has no usable clearance.
    pub fn clearance(&self, y: u16) -> Option<(u16, Option<u16>)> {
        if y >= self.top {
            return Some((self.top, None));
        }
        self.cavities
            .iter()
            .find(|s| s.contains(y))
            .map(|s| (s.bottom, Some(s.top)))
    }

    pub fn water_at(&self, y: u16) -> Option<Span> {
        self.water.iter().copied().find(|s| s.contains(y))
    }
}

impl Column<'_> {
    pub(super) fn terrain_at(&self, [x, z]: [i32; 2]) -> std::borrow::Cow<'_, TerrainColumn> {
        if let Some(cells) = &self.shore_profiles {
            return std::borrow::Cow::Borrowed(&cells[(z / 2 * 4 + x / 2) as usize]);
        }
        if let Some(column) = self.profile.as_deref() {
            return std::borrow::Cow::Borrowed(column);
        }
        let y = self
            .shore
            .map_or_else(|| self.floor(), |s| s.heights[(z / 2 * 4 + x / 2) as usize]);
        let mut column = TerrainColumn::flat(absolute_y(y).expect("generated terrain in range"));
        if y < 0 && (self.shore.is_some() || self.basin.is_some()) {
            column.water.push(Span {
                bottom: column.top,
                top: SEA_LEVEL,
            });
        }
        std::borrow::Cow::Owned(column)
    }
}

impl World {
    /// Water at a sea-relative position in studs. Include both contact planes,
    /// matching the movement controller at the surface and on the bed.
    pub fn water_at(&self, [x, y, z]: [f64; 3]) -> Option<Span> {
        let plot = [x, z].map(|v| (v / f64::from(PLOT_STUDS)).floor() as i32);
        let col = self.column(plot).ok()?;
        let height = y * 3. + f64::from(SEA_LEVEL);
        if let Some(profile) = col.profile {
            return profile
                .water
                .iter()
                .copied()
                .find(|s| height >= f64::from(s.bottom) && height <= f64::from(s.top));
        }
        let bed = col
            .shore
            .map_or_else(|| col.floor(), |shore| shore.height_at([x, z]));
        (bed < 0
            && (col.shore.is_some() || col.basin.is_some())
            && (f64::from(bed) / 3. ..=0.).contains(&y))
        .then(|| Span {
            bottom: absolute_y(bed).unwrap(),
            top: SEA_LEVEL,
        })
    }

    /// Resolve a stud in world coordinates, including shore subcells.
    pub fn terrain_at(&self, studs: [i64; 2]) -> Result<TerrainColumn, String> {
        let side = i64::from(PLOT_STUDS);
        let [Ok(x), Ok(z)] = studs.map(|p| i32::try_from(p.div_euclid(side))) else {
            return Err("Terrain query is outside the signed plot grid".into());
        };
        Ok(self
            .column([x, z])?
            .terrain_at(studs.map(|p| p.rem_euclid(side) as i32))
            .into_owned())
    }

    pub fn edit_column(&mut self, plot: [i32; 2], column: TerrainColumn) -> Result<(), String> {
        self.change_site(false, |world| {
            world.replace(crate::Edit {
                plot,
                column: Some(column),
                elevation: None,
                template: None,
                paving: None,
            })
        })
    }
}
