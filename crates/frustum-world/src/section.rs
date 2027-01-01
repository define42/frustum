//! Mesh only the boundaries of occupied spans. Section cuts never add caps.
//! X/Z are local studs, Y is an absolute Quad boundary.
use crate::{
    origin, Column, Span, TerrainColumn, World, BEDROCK, PLOTS, PLOT_STUDS, SEA_LEVEL,
    SECTION_HEIGHT, SKY_LIMIT,
};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SectionKind {
    Empty,
    Solid,
    Mixed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct TerrainFace {
    pub min: [u16; 3],
    pub max: [u16; 3],
    pub normal: [i8; 3],
    pub water: bool,
    /// The exposed side below sea level is outside the ocean, lakes and rivers.
    #[serde(rename = "ignoreSeaTint", skip_serializing_if = "std::ops::Not::not")]
    pub ignore_sea_tint: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TerrainSection {
    pub chunk: [i32; 2],
    pub section: u16,
    pub bounds: Span,
    pub kind: SectionKind,
    pub modified: bool,
    pub faces: Vec<TerrainFace>,
}

pub(super) fn bounds(section: u16) -> Result<Span, String> {
    let bottom = section
        .checked_mul(SECTION_HEIGHT)
        .filter(|&y| y < SKY_LIMIT)
        .ok_or("Section exceeds the sky limit")?;
    Ok(Span {
        bottom,
        top: bottom.saturating_add(SECTION_HEIGHT),
    })
}

pub(super) const DIRECTIONS: [[i32; 2]; 4] = [[-1, 0], [1, 0], [0, -1], [0, 1]];

/// Borrow every interior column from this batch. The four edge strips
/// supply its only missing neighbours, including across chunk/page seams.
/// This cache never outlives the immutable snapshot that produced it.
pub(super) struct Profiles<'a> {
    columns: Vec<&'a Column<'a>>,
    width: usize,
    border: Vec<Option<Column<'a>>>,
}

impl<'a> Profiles<'a> {
    pub fn new(
        column: impl Fn([i32; 2]) -> Result<Column<'a>, String>,
        origin: [i32; 2],
        width: usize,
        columns: impl Iterator<Item = &'a Column<'a>>,
    ) -> Result<Self, String> {
        let columns: Vec<_> = columns.collect();
        let height = columns.len() / width;
        let mut border = Vec::with_capacity(2 * (width + height));
        let mut push = |d| -> Result<(), String> {
            border.push(neighbour(origin, d).map(&column).transpose()?);
            Ok(())
        };
        for z in 0..height as i32 {
            push([-1, z])?;
            push([width as i32, z])?;
        }
        for x in 0..width as i32 {
            push([x, -1])?;
            push([x, height as i32])?;
        }
        Ok(Self {
            columns,
            width,
            border,
        })
    }

    pub fn adjacent(&self, i: usize) -> [Option<&Column<'_>>; 4] {
        let w = self.width;
        let x = i % w;
        let z = i / w;
        let row = 2 * z;
        let col = 2 * (self.columns.len() / w + x);
        [
            if x == 0 {
                self.border[row].as_ref()
            } else {
                Some(self.columns[i - 1])
            },
            if x + 1 == w {
                self.border[row + 1].as_ref()
            } else {
                Some(self.columns[i + 1])
            },
            if z == 0 {
                self.border[col].as_ref()
            } else {
                Some(self.columns[i - w])
            },
            if i + w >= self.columns.len() {
                self.border[col + 1].as_ref()
            } else {
                Some(self.columns[i + w])
            },
        ]
    }
}

/// A single render's irregular selection of plots, such as a first-person
/// view. Generate only requested columns and their shared neighbours.
pub struct TerrainSampler<'a> {
    world: &'a World,
    columns: std::collections::HashMap<[i32; 2], Column<'a>>,
}

impl<'a> TerrainSampler<'a> {
    pub fn world(&self) -> &'a World {
        self.world
    }

    pub fn plot(
        &mut self,
        plot: [i32; 2],
    ) -> Result<(crate::VisiblePlot<'a>, Option<Vec<TerrainFace>>), String> {
        let neighbours = DIRECTIONS.map(|d| neighbour(plot, d));
        for p in std::iter::once(plot).chain(neighbours.into_iter().flatten()) {
            if let std::collections::hash_map::Entry::Vacant(slot) = self.columns.entry(p) {
                slot.insert(self.world.render_column(p)?);
            }
        }
        let col = &self.columns[&plot];
        let sides = neighbours.map(|p| p.map(|p| &self.columns[&p]));
        Ok((
            self.world.visible_column(plot, col)?,
            World::faces_for(col, sides),
        ))
    }
}

impl World {
    // Native renderers and section inspection see the same water as physics.
    // Keep authoritative sources separate in the underlying column. The
    // browser overlays water in JS to avoid resending the terrain to workers.
    fn render_column(&self, plot: [i32; 2]) -> Result<Column<'_>, String> {
        let mut col = self.column(plot)?;
        if let Some(spans) = self.flow.get(&plot) {
            let [x, z] = plot.map(|n| i64::from(n) * i64::from(PLOT_STUDS));
            col.shore_profiles = Some(std::sync::Arc::new(std::array::from_fn(|i| {
                let [u, v] = [(i % 4) as i32 * 2, (i / 4) as i32 * 2];
                let mut profile = col.terrain_at([u, v]).into_owned();
                profile.add_flow(spans, [x + i64::from(u), z + i64::from(v)]);
                profile
            })));
        }
        Ok(col)
    }

    pub fn terrain_sampler(&self) -> TerrainSampler<'_> {
        TerrainSampler {
            world: self,
            columns: Default::default(),
        }
    }

    pub(super) fn faces_for(
        col: &Column<'_>,
        adjacent: [Option<&Column<'_>>; 4],
    ) -> Option<Vec<TerrainFace>> {
        let sparse = |c: &Column<'_>| c.profile.is_some() || c.shore_profiles.is_some();
        if !sparse(col) && !adjacent.iter().flatten().any(|c| sparse(c)) {
            return None;
        }
        let mut faces = Vec::new();
        World::emit_terrain(
            col,
            adjacent,
            Span {
                bottom: BEDROCK,
                top: SKY_LIMIT,
            },
            [0, 0],
            &mut faces,
            |_| {},
        );
        // The bank is sampled every two studs, but the opposite wall is
        // one plot wide. Avoid bevels between matching strips of that wall.
        if col.shore.is_none()
            && adjacent.iter().flatten().any(|c| {
                c.shore_profiles.is_some() || c.shore.is_some_and(|s| s.smoothing.is_some())
            })
        {
            faces.sort_unstable_by_key(|f| {
                (
                    f.normal,
                    f.water,
                    f.ignore_sea_tint,
                    f.min[1],
                    f.max[1],
                    f.min,
                )
            });
            faces.dedup_by(|next, prev| {
                if prev.normal[1] != 0
                    || prev.normal != next.normal
                    || prev.water != next.water
                    || prev.ignore_sea_tint != next.ignore_sea_tint
                    || prev.min[1] != next.min[1]
                    || prev.max[1] != next.max[1]
                {
                    return false;
                }
                let along = if prev.normal[0] == 0 { 0 } else { 2 };
                if prev.max[along] != next.min[along] {
                    return false;
                }
                prev.max[along] = next.max[along];
                true
            });
        }
        Some(faces)
    }

    /// Address a 64 × 64 stud chunk by a 96-Quad vertical section.
    /// The last section ends at the sky boundary. No intervening sections
    /// are allocated, including when a cave lies far below the surface.
    pub fn terrain_section(&self, chunk: [i32; 2], section: u16) -> Result<TerrainSection, String> {
        let bounds = bounds(section)?;
        let [x, z] = origin(chunk)?;
        let columns = (0..PLOTS * PLOTS)
            .map(|i| self.render_column([x + i % PLOTS, z + i / PLOTS]))
            .collect::<Result<Vec<_>, _>>()?;
        let profiles = Profiles::new(
            |p| self.render_column(p),
            [x, z],
            PLOTS as usize,
            columns.iter(),
        )?;
        let mut faces = Vec::new();
        let mut full = true;
        let mut occupied = false;
        let mut modified = self.mining_index(chunk, section).is_ok();
        for v in 0..PLOTS {
            for u in 0..PLOTS {
                let p = [x + u, z + v];
                let i = (v * PLOTS + u) as usize;
                modified |= self.edit(p).is_some();
                if let (Some(shore), Some(cells)) = (columns[i].shore, &columns[i].shore_profiles) {
                    modified |= cells.iter().zip(shore.heights).any(|(cell, height)| {
                        let top = crate::absolute_y(height).expect("valid shore height");
                        cell.cavities
                            .iter()
                            .any(|gap| gap.intersect(bounds).is_some())
                            || (cell.top < top && cell.top < bounds.top && top > bounds.bottom)
                    });
                }
                Self::emit_terrain(
                    &columns[i],
                    profiles.adjacent(i),
                    bounds,
                    [u * PLOT_STUDS, v * PLOT_STUDS],
                    &mut faces,
                    |profile| {
                        full &= profile
                            .solids()
                            .any(|s| s.bottom <= bounds.bottom && s.top >= bounds.top);
                        occupied |= profile
                            .solids()
                            .chain(profile.water.iter().copied())
                            .any(|s| s.intersect(bounds).is_some());
                    },
                );
            }
        }
        let kind = if full {
            SectionKind::Solid
        } else if occupied {
            SectionKind::Mixed
        } else {
            SectionKind::Empty
        };
        Ok(TerrainSection {
            chunk,
            section,
            bounds,
            kind,
            modified,
            faces,
        })
    }

    /// The ordinary terrain path already has fast shared caps and supports.
    /// Rebuild sparse plots and their four neighbours using the same span
    /// subtraction as the section query. Never iterate over vertical slices.
    pub fn terrain_faces(&self, plot: [i32; 2]) -> Result<Option<Vec<TerrainFace>>, String> {
        let col = self.render_column(plot)?;
        let profiles = Profiles::new(|p| self.render_column(p), plot, 1, std::iter::once(&col))?;
        Ok(Self::faces_for(&col, profiles.adjacent(0)))
    }

    fn emit_terrain(
        col: &Column<'_>,
        adjacent: [Option<&Column<'_>>; 4],
        range: Span,
        offset: [i32; 2],
        faces: &mut Vec<TerrainFace>,
        mut visit: impl FnMut(&TerrainColumn),
    ) {
        // Below an intact slope the shared foundation has one solid profile.
        // Keep deep walls whole even where the surface has multiple steps.
        let detailed = |c: &Column<'_>| {
            c.shore_profiles.is_some()
                || c.shore.is_some_and(|s| {
                    s.smoothing.is_none() || crate::elevation(range.top) > s.base()
                })
        };
        let size = if detailed(col) { 2 } else { PLOT_STUDS };
        for z in (0..PLOT_STUDS).step_by(size as usize) {
            for x in (0..PLOT_STUDS).step_by(size as usize) {
                let profile = col.terrain_at([x, z]);
                visit(&profile);
                let u = (offset[0] + x) as u16;
                let v = (offset[1] + z) as u16;
                let end = [u + size as u16, v + size as u16];
                let natural_water =
                    (col.profile.is_none() || col.basin.is_some()) && !profile.water.is_empty();
                let mut cap = |y, sign, water| {
                    faces.push(TerrainFace {
                        min: [u, y, v],
                        max: [end[0], y, end[1]],
                        normal: [0, sign, 0],
                        water,
                        ignore_sea_tint: !water && !natural_water && y < SEA_LEVEL,
                    })
                };
                if range.bottom == BEDROCK && !profile.is_solid(BEDROCK) {
                    cap(BEDROCK, 1, false);
                }
                for (s, water) in intervals(&profile) {
                    if s.top > range.bottom
                        && s.top <= range.top
                        && !(water && profile.is_solid(s.top))
                    {
                        cap(s.top, 1, water);
                    }
                    if s.bottom > BEDROCK
                        && range.contains(s.bottom)
                        && !(water && profile.is_solid(s.bottom - 1))
                    {
                        cap(s.bottom, -1, water);
                    }
                }
                if !intervals(&profile).any(|(s, _)| s.intersect(range).is_some()) {
                    continue;
                }
                for (i, [dx, dz]) in DIRECTIONS.into_iter().enumerate() {
                    let [a, b] = [x + size * dx, z + size * dz];
                    let other = if (0..PLOT_STUDS).contains(&a) && (0..PLOT_STUDS).contains(&b) {
                        col
                    } else {
                        let Some(other) = adjacent[i] else {
                            continue;
                        };
                        other
                    };
                    let step = if detailed(other) { 2 } else { size };
                    for j in (0..size).step_by(step as usize) {
                        let along = if dx == 0 { x } else { z } + j;
                        let across =
                            (if dx == 0 { z } else { x }) + if dx + dz > 0 { size } else { 0 };
                        let near = (across - i32::from(dx + dz < 0)).rem_euclid(PLOT_STUDS);
                        let side = other.terrain_at(if dx == 0 {
                            [along, near]
                        } else {
                            [near, along]
                        });
                        let natural_water = (other.profile.is_none() || other.basin.is_some())
                            && !side.water.is_empty();
                        let point = |n: i32, y| {
                            let [a, b] = if dx == 0 {
                                [along + n, across]
                            } else {
                                [across, along + n]
                            };
                            [(offset[0] + a) as u16, y, (offset[1] + b) as u16]
                        };
                        for (s, water) in intervals(&profile) {
                            let Some(span) = s.intersect(range) else {
                                continue;
                            };
                            exposed(span, &side, water, |part| {
                                faces.push(TerrainFace {
                                    min: point(0, part.bottom),
                                    max: point(step, part.top),
                                    normal: [dx as i8, 0, dz as i8],
                                    water,
                                    ignore_sea_tint: !water
                                        && !natural_water
                                        && part.bottom < SEA_LEVEL,
                                })
                            });
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn neighbour(p: [i32; 2], d: [i32; 2]) -> Option<[i32; 2]> {
    Some([p[0].checked_add(d[0])?, p[1].checked_add(d[1])?])
}

fn intervals(profile: &TerrainColumn) -> impl Iterator<Item = (Span, bool)> + '_ {
    profile
        .solids()
        .map(|s| (s, false))
        .chain(profile.water.iter().map(|&s| (s, true)))
}

// Opaque walls remain visible through water. A water boundary disappears
// against either solid rock or more water. Both blocker lists are sorted.
fn exposed(span: Span, side: &TerrainColumn, water: bool, mut emit: impl FnMut(Span)) {
    fn subtract(mut s: Span, blockers: impl Iterator<Item = Span>, mut emit: impl FnMut(Span)) {
        for b in blockers {
            if b.bottom >= s.top {
                break;
            }
            if s.bottom < b.bottom {
                emit(Span {
                    bottom: s.bottom,
                    top: b.bottom,
                });
            }
            s.bottom = s.bottom.max(b.top);
            if s.bottom >= s.top {
                return;
            }
        }
        emit(s);
    }
    subtract(span, side.solids(), |part| {
        if water {
            subtract(part, side.water.iter().copied(), &mut emit);
        } else {
            emit(part);
        }
    });
}
