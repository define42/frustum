//! Bounded edits to the same sparse columns used by collision and meshing.
use crate::{origin, Edit, Span, TerrainColumn, World, BEDROCK, MAX_EDITS, PLOT_STUDS, STUDS};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TerrainFill {
    Air,
    Solid,
    Water,
}

/// Replace a half-open box inside one terrain section. X/Z are local studs
/// aligned to plot boundaries. Y counts Quad layers from the section bottom.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SectionEdit {
    pub chunk: [i32; 2],
    /// Vertical section number from bedrock, 0 to 682.
    pub section: u16,
    /// Inclusive [x,y,z]. X/Z must be multiples of 8.
    pub min: [u16; 3],
    /// Exclusive [x,y,z], at most [64,96,64] or [64,63,64] in the last section.
    pub max: [u16; 3],
    pub fill: TerrainFill,
}

// Subtract the edited range from an ordered union, or add it and coalesce
// touching spans. Neither operation depends on the distance to bedrock.
fn paint(spans: impl Iterator<Item = Span>, mut range: Span, add: bool) -> Vec<Span> {
    let mut result = Vec::new();
    for span in spans {
        if add && span.bottom <= range.top && range.bottom <= span.top {
            range.bottom = range.bottom.min(span.bottom);
            range.top = range.top.max(span.top);
        } else if !add && span.intersect(range).is_some() {
            if span.bottom < range.bottom {
                result.push(Span {
                    bottom: span.bottom,
                    top: range.bottom,
                });
            }
            if range.top < span.top {
                result.push(Span {
                    bottom: range.top,
                    top: span.top,
                });
            }
        } else {
            result.push(span);
        }
    }
    if add {
        let i = result.partition_point(|s| s.bottom < range.bottom);
        result.insert(i, range);
    }
    result
}

impl TerrainColumn {
    fn painted(&self, range: Span, fill: TerrainFill) -> Result<Self, String> {
        let mut next = Self::flat(BEDROCK);
        for solid in paint(self.solids(), range, fill == TerrainFill::Solid) {
            if next.top < solid.bottom {
                next.cavities.push(Span {
                    bottom: next.top,
                    top: solid.bottom,
                });
            }
            next.top = solid.top;
        }
        next.water = paint(
            self.water.iter().copied(),
            range,
            fill == TerrainFill::Water,
        );
        next.validate()?;
        Ok(next)
    }
}

impl World {
    /// Apply all touched plots atomically. Returns the number of changed plots.
    pub fn edit_section(&mut self, edit: SectionEdit) -> Result<usize, String> {
        let [x, z] = origin(edit.chunk)?;
        let bounds = crate::section::bounds(edit.section)?;
        let [x0, y0, z0] = edit.min;
        let [x1, y1, z1] = edit.max;
        if x0 >= x1
            || y0 >= y1
            || z0 >= z1
            || y1 > bounds.top - bounds.bottom
            || [x0, x1, z0, z1]
                .iter()
                .any(|&v| i32::from(v) > STUDS || i32::from(v) % PLOT_STUDS != 0)
        {
            return Err(
                "Expected a nonempty box inside the section with X/Z aligned to 8 studs".into(),
            );
        }
        let range = Span {
            bottom: bounds.bottom + y0,
            top: bounds.bottom + y1,
        };
        let mut pending = Vec::new();
        let mut added = 0;
        // Read every plot from the original world. An edit must never change
        // the procedural scenery selected for the next plot in this request.
        for dz in i32::from(z0) / PLOT_STUDS..i32::from(z1) / PLOT_STUDS {
            for dx in i32::from(x0) / PLOT_STUDS..i32::from(x1) / PLOT_STUDS {
                let plot = [x + dx, z + dz];
                let col = self.column(plot)?;
                if col.shore.is_some() {
                    return Err(format!("Plot {plot:?} has a subdivided shoreline"));
                }
                let old = col.terrain_at([0, 0]);
                let next = old.painted(range, edit.fill)?;
                if next == *old {
                    continue;
                }
                if col.building.is_some()
                    || col.road.is_some()
                    || self.edit(plot).is_some_and(|e| e.paving.is_some())
                {
                    return Err(format!(
                        "Plot {plot:?} is reserved by a building, scenery or paving"
                    ));
                }
                // A column override normally clears natural features. Retain
                // single-plot templates in place when digging underneath.
                let template = if let Some(feature) = col.feature {
                    if old.top != next.top || col.basin.is_some() {
                        return Err(format!("Section edit would displace a feature at {plot:?}"));
                    }
                    Some(feature.id.to_owned())
                } else {
                    None
                };
                let replacement = Edit {
                    plot,
                    column: Some(next),
                    elevation: None,
                    template,
                    paving: None,
                };
                self.check_edit(&replacement)?;
                added += usize::from(self.edit(plot).is_none());
                pending.push(replacement);
            }
        }
        if self.changes.edits.len() + added > MAX_EDITS {
            return Err(format!("Limit is {MAX_EDITS} plot edits"));
        }
        let count = pending.len();
        if count > 0 {
            self.change_site(false, |world| {
                for replacement in pending {
                    world.store_checked_edit(replacement);
                }
                Ok(())
            })?;
        }
        Ok(count)
    }
}
