//! Composite translucent faces in linear light before resolving antialiasing.
//! Project only the faces spanning the current two supersampled rows (one
//! output row). An opaque model doesn't allocate any of these buffers.
use super::{raster, Paint, Pixel, Shadow, Triangle, View, V};

struct Face {
    points: [V; 3],
    paint: u32,
    part: u32,
    last_row: usize,
}

pub(super) struct Layers<'a> {
    scene: &'a [Triangle],
    view: &'a View,
    // Queue only the source triangle and paint indices until the first row.
    starts: Vec<Vec<(u32, u32)>>,
    active: Vec<Face>,
    samples: Vec<Vec<Pixel>>,
}

// Depth order can change within a triangle. At shared edges both triangles
// may contain exactly the same sample, which should tint just once.
fn order(hits: &mut Vec<Pixel>, faces: &[Face]) {
    hits.sort_unstable_by(|a, b| a.depth.total_cmp(&b.depth));
    hits.dedup_by(|a, b| {
        faces[a.paint as usize].part == faces[b.paint as usize].part
            && (a.depth - b.depth).abs() <= 1e-4 + a.depth.abs() * 4. * f32::EPSILON
    });
}

impl<'a> Layers<'a> {
    pub(super) fn new(scene: &'a [Triangle], view: &'a View) -> Self {
        Self {
            scene,
            view,
            starts: Vec::new(),
            active: Vec::new(),
            samples: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, index: usize, paint: u32) {
        let [a, b, c] = self.scene[index]
            .points
            .map(|p| self.view.project_axis(p, 1));
        let low = a.min(b).min(c);
        // Match raster's inclusive integer sample centres. Subpixel faces
        // falling between rows never need a full projection.
        if low.ceil() > a.max(b).max(c).floor() {
            return;
        }
        // Keep the original sweep order for coplanar faces. Rounding up
        // before bucketing can move one half of a tied pair to a later row.
        let first = low as usize / 2;
        if self.starts.len() <= first {
            self.starts.resize_with(first + 1, Vec::new);
        }
        self.starts[first].push((index as u32, paint));
    }

    pub(super) fn prepare(&mut self, y: usize, w: usize, opaque: &[Pixel]) -> bool {
        self.active.retain(|face| face.last_row >= y);
        if let Some(start) = self.starts.get_mut(y / 2) {
            for (index, paint) in std::mem::take(start) {
                let triangle = &self.scene[index as usize];
                let points = triangle.points.map(|p| self.view.project(p));
                let [a, b, c] = points.map(|p| p[1] as usize);
                self.active.push(Face {
                    points,
                    paint,
                    part: triangle.part,
                    last_row: a.max(b).max(c),
                });
            }
        }
        if self.active.is_empty() {
            return false;
        }
        self.samples.resize_with(2 * w, Vec::new);
        for sample in &mut self.samples {
            sample.clear();
        }
        for (index, face) in self.active.iter().enumerate() {
            raster(face.points, 0..w, y..y + 2, |x, row, depth| {
                if depth > opaque[row * w + x].depth {
                    let hits = &mut self.samples[(row - y) * w + x];
                    if hits.len() == 1024 {
                        // Even the clearest visible finish has alpha >= 0.16/7.
                        // After 768 layers the background contributes < 2e-8,
                        // below RGB8 precision. Bound even pathological stacks.
                        order(hits, &self.active);
                        hits.drain(..hits.len().saturating_sub(768));
                    }
                    hits.push(Pixel {
                        depth,
                        paint: index as u32,
                    });
                }
            });
        }
        true
    }

    pub(super) fn blend(
        &mut self,
        [x, y]: [usize; 2],
        w: usize,
        behind: V,
        shadow: &Shadow,
        paints: &[Paint],
    ) -> V {
        let hits = &mut self.samples[(y % 2) * w + x];
        if hits.is_empty() {
            return behind;
        }
        if hits.len() > 1 {
            order(hits, &self.active);
        }
        // Front to back avoids shadow lookups for layers that can no longer
        // contribute a visible amount of light.
        let mut color = [0.; 3];
        let mut remaining = 1.;
        for hit in hits.iter().rev() {
            let paint = &paints[self.active[hit.paint as usize].paint as usize];
            let pos = self.view.world([x as f32, y as f32, hit.depth]);
            let weight = remaining * paint.alpha;
            let tint = paint.shade(shadow.visibility(pos), 1., 0.);
            for i in 0..3 {
                color[i] += weight * tint[i];
            }
            remaining *= 1. - paint.alpha;
            if remaining < 2e-8 {
                break;
            }
        }
        std::array::from_fn(|i| color[i] + remaining * behind[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle(points: [V; 3], part: u32) -> Triangle {
        Triangle {
            points,
            part,
            normal: [0., 0., 1.],
            rgb: 0,
        }
    }

    fn sweep(scene: &[Triangle]) -> Layers<'_> {
        const VIEW: View = View {
            axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            scale: 1.,
            offset: [0.; 3],
        };
        let mut layers = Layers::new(scene, &VIEW);
        for i in 0..scene.len() {
            layers.add(i, i as u32);
        }
        layers
    }

    #[test]
    fn only_active_faces_hold_projected_geometry() {
        let span = |y, end, part| triangle([[0., y, 1.], [1., y, 1.], [0., end, 1.]], part);
        let scene = [
            span(0., 1., 0),
            span(0., 3., 1),
            span(2., 3., 2),
            span(1.25, 1.75, 3), // Between integer sample centres.
            span(6., 7., 4),
        ];
        let mut layers = sweep(&scene);
        let opaque = [Pixel {
            depth: 0.,
            paint: 0,
        }; 16];
        assert!(layers.active.is_empty());
        assert!(layers.prepare(0, 2, &opaque));
        assert_eq!(layers.active.len(), 2);
        assert!(layers.starts[0].is_empty());
        assert!(layers.prepare(2, 2, &opaque));
        // The surviving face moves into slot zero. New samples must use it.
        let paints: Vec<_> = layers.samples[0]
            .iter()
            .map(|hit| layers.active[hit.paint as usize].paint)
            .collect();
        assert_eq!(paints, [1, 2]);
        assert!(!layers.prepare(4, 2, &opaque));
        assert!(layers.active.is_empty());
        assert!(layers.prepare(6, 2, &opaque));
        assert_eq!(layers.active[0].part, 4);
        assert_eq!(layers.samples[0].len(), 1);
    }

    #[test]
    fn shared_edges_tint_once_and_faces_behind_opaque_samples_do_not_tint() {
        let mut scene = Vec::new();
        for z in [0., 2.] {
            let [a, b, c, d] = [[0., 0., z], [0., 1., z], [1., 1., z], [1., 0., z]];
            scene.push(triangle([a, b, c], 0));
            scene.push(triangle([c, d, a], 0));
        }
        let mut layers = sweep(&scene);
        let opaque = [Pixel {
            depth: 1.,
            paint: 0,
        }; 4];
        assert!(layers.prepare(0, 2, &opaque));
        for hits in &mut layers.samples {
            order(hits, &layers.active);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].depth, 2.);
        }
    }

    #[test]
    fn deep_stacks_keep_nearest_faces_and_bound_fragment_storage() {
        let mut scene = Vec::new();
        for part in (0..4096).rev() {
            let z = part as f32;
            scene.push(triangle([[0., 0., z], [2., 0., z], [0., 2., z]], part));
        }
        let mut layers = sweep(&scene);
        let opaque = [Pixel {
            depth: f32::NEG_INFINITY,
            paint: 0,
        }; 8];
        assert!(layers.prepare(0, 2, &opaque));
        for hits in &mut layers.samples {
            assert!((768..=1024).contains(&hits.len()));
            order(hits, &layers.active);
            assert_eq!(hits.last().unwrap().depth, 4095.);
        }
        assert!(layers.prepare(2, 2, &opaque));
        assert!(layers.samples[1..].iter().all(Vec::is_empty));
        assert!(!layers.prepare(4, 2, &opaque));
    }
}
