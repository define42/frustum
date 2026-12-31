//! Pack compact designs once so each shadow draw can skip back faces with
//! a single vertex range. The original order remains intact for all other passes.
use super::Vertex;
use crate::lighting::{Lighting, DAY};
use glam::Vec3;
use std::{ops::Range, sync::LazyLock};

const SECTORS: usize = 16;
const STEP: u32 = DAY / 2 / SECTORS as u32;
// Keep the full mesh close to sunrise and sunset, where downward faces
// become grazing at both ends of the sun's arc.
const HORIZON: u32 = 32;
const MAX_VERTICES: usize = 96;
const _: () = assert!(2 * MAX_VERTICES <= u8::MAX as usize && DAY / 2 == SECTORS as u32 * STEP);

static RAYS: LazyLock<[Vec3; SECTORS + 1]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let tick = (i as u32 * STEP).clamp(HORIZON, DAY / 2 - HORIZON);
        Vec3::from_slice(&Lighting::new(tick, true, false).sun)
    })
});

pub(crate) struct Ranges([Range<u8>; SECTORS]);

impl Ranges {
    pub fn pack(vertices: &mut Vec<Vertex>) -> Option<Box<Self>> {
        let count = vertices.len();
        if count > MAX_VERTICES || !count.is_multiple_of(3) {
            return None;
        }
        let mut order = Vec::with_capacity(count / 3);
        for (i, tri) in vertices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = tri.map(|v| Vec3::from(v.position));
            // Winding determines culling, even on designs with smoothed normals.
            // Retain grazing and thin triangles near the rasterizer's precision.
            let n = (b - a).cross(c - a);
            let edge = (b - a).length().max((c - b).length()).max((a - c).length());
            let margin = -0.005 * n.length().max(edge);
            // Every direction within the sector is a positive combination of
            // the two boundary rays. Only drop faces pointing away from both.
            let mut visible = RAYS.windows(2).enumerate().filter_map(|(sector, rays)| {
                (!(n.dot(rays[0]) < margin && n.dot(rays[1]) < margin)).then_some(sector)
            });
            if let Some(first) = visible.next() {
                order.push((first, visible.next_back().unwrap_or(first), i));
            }
        }
        // Faces that turn away first, then common faces, then faces turning
        // toward the light. Any gaps inside a sector's span are safe to draw.
        order.sort_unstable();
        let ranges = std::array::from_fn(|sector| {
            let end = order.partition_point(|&(first, _, _)| first <= sector);
            let start = order[..end]
                .iter()
                .position(|&(_, last, _)| last >= sector)
                .unwrap_or(end);
            (count + 3 * start) as u8..(count + 3 * end) as u8
        });
        if ranges.iter().all(|r| r.len() == count) {
            return None;
        }
        vertices.reserve(order.len() * 3);
        for (_, _, i) in order {
            vertices.extend_from_within(3 * i..3 * i + 3);
        }
        Some(Box::new(Self(ranges)))
    }

    pub fn vertices(&self, tick: u32, count: u32) -> Range<u32> {
        let tick = tick % (DAY / 2);
        if !(HORIZON..=DAY / 2 - HORIZON).contains(&tick) {
            return 0..count;
        }
        let range = &self.0[(tick / STEP) as usize];
        u32::from(range.start)..u32::from(range.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::cube;

    #[test]
    fn shadow_ranges_cover_every_front_face_at_every_sun_and_moon_tick() {
        let mut original = cube();
        let rotation = glam::Quat::from_euler(glam::EulerRot::XYZ, 1.2, 0.7, 0.3);
        original.extend(cube().into_iter().map(|mut v| {
            v.position = (rotation * Vec3::from(v.position)).into();
            v // Intentionally leave shading normals unrotated.
        }));
        let count = original.len() as u32;
        let mut packed = original.clone();
        let ranges = Ranges::pack(&mut packed).unwrap();
        assert!(packed.len() <= 2 * original.len());
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&packed[..original.len()]),
            bytemuck::cast_slice::<_, u8>(&original)
        );
        assert!(ranges.vertices(DAY / 8, count).len() < original.len());
        for tick in 0..DAY {
            let light = Vec3::from_slice(&Lighting::new(tick, true, false).sun);
            let range = ranges.vertices(tick, count);
            let selected = &packed[range.start as usize..range.end as usize];
            for tri in original.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|v| Vec3::from(v.position));
                if (b - a).cross(c - a).dot(light) >= -0.004 {
                    assert!(
                        selected
                            .as_chunks::<3>()
                            .0
                            .iter()
                            .any(|t| t.map(|v| v.position) == tri.map(|v| v.position)),
                        "Missing caster at tick {tick}"
                    );
                }
            }
        }
    }

    #[test]
    fn back_facing_plane_can_skip_draw_and_unhelpful_meshes_keep_original_storage() {
        let mut down = cube()[30..36].to_vec();
        let ranges = Ranges::pack(&mut down).unwrap();
        assert_eq!(down.len(), 6);
        assert!(ranges.vertices(DAY / 4, 6).is_empty());
        assert_eq!(ranges.vertices(0, 6), 0..6);
        let mut up = cube()[24..30].to_vec();
        assert!(Ranges::pack(&mut up).is_none());
        let mut large = cube().repeat(3);
        assert!(Ranges::pack(&mut large).is_none());
        assert_eq!(large.len(), 108);
    }
}
