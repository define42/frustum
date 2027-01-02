//! Bridge floors and tunnel roofs are independent of the tile mount.
//! All pieces belong to a single plot, including piers below the waterline.
use super::{Deck, Point, Spec, World, CELL_STUDS};
use crate::{absolute_y, Column, Span, TerrainColumn};
use frustum_brick::{
    id::{BrickId, Parameters},
    Height,
};
use frustum_content::Placement;
use std::borrow::Cow;

const GIRDER: i32 = 4;
// Measure eight full bricks of clearance from the top of the paving.
// The lamp is one Quad deep and the lintel above it is one full brick.
const LIGHT_BOTTOM: i32 = 1 + 8 * 4;
const LINTEL_BOTTOM: i32 = LIGHT_BOTTOM + 1;
pub(super) const TUNNEL_HEIGHT: i32 = LINTEL_BOTTOM + 4;
const STONE: u32 = 0x7d8893;
const DARK: u32 = 0x3c4957;
const TRIM: u32 = 0xd7d5c7;
const LIGHT: u32 = 0xffe6a3;
const STEEL: u32 = 0x286679;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Structure {
    #[default]
    Ground,
    Bridge,
    Tunnel,
}

impl Deck {
    // Surface describes the terrain open to the sky. A tile on a bridge
    // or in a tunnel can be well above or below this elevation.
    pub(crate) fn terrain_height(&self, natural: i32, wet: bool) -> i32 {
        match self.structure {
            Structure::Ground => self.base,
            Structure::Tunnel => natural.max(self.base + TUNNEL_HEIGHT + 5),
            Structure::Bridge if wet => natural,
            Structure::Bridge => self.base - GIRDER,
        }
    }

    pub(crate) fn install(&self, world: &World, p: Point, col: &mut Column<'_>) {
        let surface = &mut col.surface;
        surface.elevation = self.terrain_height(surface.elevation, surface.water.is_some());
        col.feature_y = self.base;
        col.feature = None;
        match self.structure {
            Structure::Ground => {
                col.shore = self.shore(col.ground, world.generator.scales.roads);
            }
            Structure::Bridge => {
                if let Some(kind) = surface.water {
                    // Preserve the channel under the deck. A spring pouring
                    // from the original bank would now intersect the girders.
                    col.basin = Some(crate::Basin {
                        depth: super::terrain::water_profile(world.generator, p, kind).depth,
                        spring: None,
                    });
                }
            }
            Structure::Tunnel => {
                col.profile = Some(Cow::Owned(TerrainColumn {
                    top: absolute_y(surface.elevation).unwrap(),
                    cavities: vec![Span {
                        bottom: absolute_y(self.base).unwrap(),
                        top: absolute_y(self.base + TUNNEL_HEIGHT).unwrap(),
                    }],
                    water: vec![],
                }));
            }
        }
    }
}

// Build in (across, up, along) coordinates. Both directions and both
// parapets use the same local brick layout.
struct Builder<'a> {
    parts: &'a mut Vec<Placement>,
    swap: bool,
    flip: bool,
}

impl Builder<'_> {
    fn block(&mut self, [x, mut y, z]: [i32; 3], [w, height, d]: [i32; 3], color: u32) {
        let x = if self.flip { 8 - w - x } else { x };
        let (x, z, w, d) = if self.swap {
            (z, x, d, w)
        } else {
            (x, z, w, d)
        };
        let end = y + height;
        while y < end {
            let mut params = Parameters::new(w as u8, d as u8, color);
            let layers = if y + 4 <= end { 4 } else { 1 };
            if layers == 1 {
                params.height = Height::Quad;
            }
            if color == LIGHT {
                params.emission = 6;
            }
            self.parts.push(Placement {
                key: format!("span-{x}-{y}-{z}"),
                at: [x, y, z],
                brick_id: BrickId::encode(params).unwrap().raw(),
                swing: 0,
            });
            y += layers;
        }
    }

    fn bridge(&mut self, outer: bool, along: i32, bed: i32, lights: bool) {
        self.block(
            [0, -GIRDER, 0],
            [8, GIRDER, 8],
            if outer { STEEL } else { DARK },
        );
        if !outer {
            return;
        }
        // Bearing caps and paired piers leave a continuous clear channel
        // down the middle. Dry banks support the slab directly.
        if bed < -GIRDER && along % 16 == 0 {
            self.block([1, bed, 2], [4, -GIRDER - 4 - bed, 4], STONE);
            self.block([0, -GIRDER - 4, 1], [6, 4, 6], DARK);
        }
        self.block([0, 1, 0], [1, 1, 8], TRIM);
        self.block([0, 2, 0], [1, 4, 1], STEEL);
        self.block([0, 2, 4], [1, 4, 1], STEEL);
        self.block([0, 6, 0], [1, 1, 8], STEEL);
        if lights && along % 16 == 0 {
            self.block([0, 7, 0], [1, 4, 1], DARK);
            self.block([0, 11, 0], [1, 1, 2], LIGHT);
            self.block([0, 12, 0], [1, 1, 2], DARK);
        }
    }

    fn tunnel(&mut self, outer: bool, along: i32, lights: bool) {
        // Recessed stone walls, stepped shoulders and a continuous lintel.
        if outer {
            let shoulder = LINTEL_BOTTOM - 4;
            self.block([0, 1, 0], [1, 4, 8], DARK);
            self.block([0, 5, 0], [1, 1, 8], 0xffb23c);
            self.block([0, 6, 0], [1, shoulder - 6, 8], STONE);
            self.block([0, shoulder, 0], [2, 4, 8], STONE);
            self.block([0, LINTEL_BOTTOM, 0], [4, 4, 8], TRIM);
            self.block([4, LINTEL_BOTTOM, 0], [4, 4, 8], STONE);
        } else {
            self.block([0, LINTEL_BOTTOM, 0], [8, 4, 8], STONE);
            if lights && along % 16 == 0 {
                self.block([1, LIGHT_BOTTOM, 2], [2, 1, 4], LIGHT);
            }
        }
    }
}

pub(super) fn build(spec: &Spec, parts: &mut Vec<Placement>, bed: i32, lights: bool) {
    let swap = spec.exits[0] == 0;
    let across = spec.origin[usize::from(swap)];
    let along = spec.origin[usize::from(!swap)];
    let outer = across == 0 || across == CELL_STUDS - 8;
    let mut builder = Builder {
        parts,
        swap,
        flip: across >= CELL_STUDS / 2,
    };
    if spec.bridge {
        builder.bridge(outer, along, bed, lights);
    } else {
        builder.tunnel(outer, along, lights);
    }
}
