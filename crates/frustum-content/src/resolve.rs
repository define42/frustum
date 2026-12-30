//! Resolve named assets into placements without baking or copying their meshes.
//! A brick reference's `at` is the minimum corner **after** rotation. A template
//! reference instead places its local grid origin at `at`. Its signed offsets
//! rotate around that origin, without recentering on a bounding box.

use crate::{valid_id, Asset, Assets, Placement, Reference, Resolved, MAX_PARTS};
use frustum_brick::{architecture::Piece, id::BrickId, Figure};
use std::collections::{BTreeMap, HashSet};

const MAX_DEPTH: usize = 32; // template levels, excluding the terminal brick
const MAX_CACHED: usize = 5 * MAX_PARTS;
const MAX_KEY_BYTES: usize = 64 * 1024 * 1024;
const GRID: i32 = 32_800;

fn in_grid(at: [i32; 3]) -> bool {
    at.into_iter().all(|v| (-GRID..=GRID).contains(&v))
}

fn place(part: &Reference, leaf: &Placement, nested: bool) -> Result<Placement, String> {
    let mut at = leaf.at;
    let mut brick_id = leaf.brick_id;
    if part.direction != 0 {
        let id = BrickId::try_from(brick_id).map_err(|e| e.to_string())?;
        let mut p = id.decode();
        if nested {
            // A quarter turn uses the old far Z edge for the new minimum X.
            let brick = id.brick().map_err(|e| e.to_string())?;
            at = Piece::new(at, brick).turned(part.direction).at;
        }
        p.direction = (p.direction + part.direction) % 4;
        brick_id = BrickId::encode(p).map_err(|e| e.to_string())?.raw();
    }
    // Both endpoints are bounded to the blueprint grid before composition.
    let at = std::array::from_fn(|i| part.at[i] + at[i]);
    if !in_grid(at) {
        return Err(format!("expanded position {at:?} outside ±{GRID}"));
    }
    let key = if nested {
        format!("{}/{}", part.key, leaf.key)
    } else {
        part.key.clone()
    };
    Ok(Placement {
        key,
        brick_id,
        at,
        swing: leaf.swing,
    })
}

#[derive(Default)]
struct Resolver<'a> {
    cache: Resolved,
    // A cached subtree still counts towards the depth of a new caller.
    depth: BTreeMap<&'a str, usize>,
    stack: Vec<&'a str>,
    designs: HashSet<(u8, u8, u8, u8, u8, Figure)>,
    budget: Budget,
}

#[derive(Default)]
struct Budget {
    placements: usize,
    key_bytes: usize,
}

impl Budget {
    // Charge staged parent placements too, even while their children resolve.
    fn charge(&mut self, p: &Placement) -> Result<(), String> {
        self.placements += 1;
        self.key_bytes += p.key.len();
        if self.placements > MAX_CACHED || self.key_bytes > MAX_KEY_BYTES {
            return Err(format!(
                "expanded catalogue exceeds {MAX_CACHED} placements or 64 MiB of keys"
            ));
        }
        Ok(())
    }
}

impl<'a> Resolver<'a> {
    fn visit(&mut self, assets: &'a Assets, id: &'a str) -> Result<usize, String> {
        if let Some(&depth) = self.depth.get(id) {
            if depth + self.stack.len() > MAX_DEPTH {
                return Err(format!("template depth exceeds {MAX_DEPTH} at {id}"));
            }
            return Ok(depth);
        }
        if self.stack.contains(&id) {
            return Err(format!(
                "template cycle: {} -> {id}",
                self.stack.join(" -> ")
            ));
        }
        let (parts, depth) = match assets.get(id) {
            Some(Asset::Brick { brick_id, .. }) => {
                let code = brick_id
                    .parse::<BrickId>()
                    .map_err(|e| format!("{id}: {e}"))?;
                let b = code.brick().map_err(|e| format!("{id}: {e}"))?;
                // Materials and yaw do not affect whether the local mesh fits.
                if self.designs.insert((
                    b.shape as u8,
                    b.height as u8,
                    b.studs_x,
                    b.studs_z,
                    b.door_design,
                    b.figure,
                )) {
                    b.mesh().map_err(|e| format!("{id}: {e}"))?;
                }
                let p = Placement {
                    swing: 0,
                    key: id.to_owned(),
                    brick_id: code.raw(),
                    at: [0; 3],
                };
                self.budget.charge(&p)?;
                (vec![p], 0)
            }
            Some(Asset::Template { parts, .. }) => {
                if self.stack.len() >= MAX_DEPTH {
                    return Err(format!("template depth exceeds {MAX_DEPTH} at {id}"));
                }
                if parts.is_empty() || parts.len() > MAX_PARTS {
                    return Err(format!("{id}: expected 1–{MAX_PARTS} parts"));
                }
                self.stack.push(id);
                let mut keys = HashSet::new();
                let mut depth = 1;
                let mut out = Vec::new();
                for part in parts {
                    if !valid_id(&part.key) || !valid_id(&part.asset) {
                        return Err(format!("{id}: invalid part key or asset reference"));
                    }
                    if !keys.insert(&part.key) {
                        return Err(format!("{id}: duplicate part key {}", part.key));
                    }
                    if part.direction > 3 || !in_grid(part.at) {
                        return Err(format!(
                            "{id}/{}: expected direction 0–3 and position within ±{GRID}",
                            part.key
                        ));
                    }
                    let child_depth = self
                        .visit(assets, &part.asset)
                        .map_err(|why| format!("{id}/{}: {why}", part.key))?;
                    depth = depth.max(child_depth + 1);
                    let child = &self.cache[&part.asset];
                    if child.len() > MAX_PARTS - out.len() {
                        return Err(format!("{id}: expanded template exceeds {MAX_PARTS} parts"));
                    }
                    for leaf in child {
                        let p = place(part, leaf, child_depth != 0)
                            .map_err(|e| format!("{id}/{}: {e}", part.key))?;
                        self.budget.charge(&p)?;
                        out.push(p);
                    }
                }
                self.stack.pop();
                out.sort_unstable_by(|a, b| a.key.cmp(&b.key));
                (out, depth)
            }
            Some(Asset::Biome { .. }) => return Err(format!("cannot place biome {id}")),
            None => return Err(format!("unknown asset {id}")),
        };
        self.cache.insert(id.to_owned(), parts);
        self.depth.insert(id, depth);
        Ok(depth)
    }
}

pub(crate) fn resolve(assets: &Assets) -> Result<Resolved, String> {
    let mut resolver = Resolver::default();
    for (id, asset) in assets {
        if !matches!(asset, Asset::Biome { .. }) {
            if !valid_id(id) {
                return Err(format!("invalid asset ID {id}"));
            }
            resolver.visit(assets, id)?;
        }
    }
    Ok(resolver.cache)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLD: &str = "0x17303003FD407461"; // 2×4 Quad, direction 1

    fn brick(code: &str) -> Asset {
        Asset::Brick {
            id: "gold".into(),
            version: 1,
            brick_id: code.into(),
        }
    }

    fn reference(key: &str, asset: &str) -> Reference {
        Reference {
            key: key.into(),
            asset: asset.into(),
            at: [0; 3],
            direction: 0,
        }
    }

    fn template(id: &str, parts: Vec<Reference>) -> Asset {
        Asset::Template {
            id: id.into(),
            version: 1,
            parts,
        }
    }

    #[test]
    fn signed_offsets_turn_about_the_template_origin_preserving_the_finish() {
        let direct = Reference {
            at: [-5, -3, 2],
            direction: 1,
            ..reference("post", "gold")
        };
        let row = template("row", vec![direct]);
        let parts = (0..4)
            .rev()
            .map(|direction| Reference {
                at: [9, 5, -11],
                direction,
                ..reference(&format!("r{direction}"), "row")
            })
            .collect();
        let assets = BTreeMap::from([
            ("gold".into(), brick(GOLD)),
            ("row".into(), row),
            ("gate".into(), template("gate", parts)),
        ]);
        let out = resolve(&assets).unwrap();
        assert_eq!(out["gold"][0].key, "gold");
        assert_eq!(out["row"][0].at, [-5, -3, 2]);
        let expected = [[4, 2, -9], [3, 2, -16], [12, 2, -17], [11, 2, -8]];
        let original = GOLD.parse::<BrickId>().unwrap().decode();
        for (i, p) in out["gate"].iter().enumerate() {
            assert_eq!(p.key, format!("r{i}/post"));
            assert_eq!(p.at, expected[i]);
            let mut params = original;
            params.direction = (2 + i as u8) % 4;
            assert_eq!(p.brick_id, BrickId::encode(params).unwrap().raw());
        }
    }

    #[test]
    fn rejects_invalid_and_unimplemented_designs_even_when_unused() {
        for code in [
            "wrong",
            "0x27303003FD407461",
            "0x17303003FD407C61",
            "0x134512940A93B023",
        ] {
            assert!(
                resolve(&BTreeMap::from([("gold".into(), brick(code))])).is_err(),
                "{code}"
            );
        }
    }

    #[test]
    fn rejects_invalid_references_and_cycles() {
        let row = reference("item", "gold");
        for parts in [
            vec![],
            vec![reference("x", "missing")],
            vec![reference("bad/path", "gold")],
            vec![row.clone(), row.clone()],
            vec![Reference {
                direction: 4,
                ..row.clone()
            }],
            vec![Reference {
                at: [i32::MIN, 0, 0],
                ..row.clone()
            }],
            vec![reference("loop", "nested")],
        ] {
            let assets = BTreeMap::from([
                ("gold".into(), brick(GOLD)),
                ("row".into(), template("row", parts)),
                (
                    "nested".into(),
                    template("nested", vec![reference("inner", "row")]),
                ),
            ]);
            assert!(resolve(&assets).is_err());
        }
    }

    #[test]
    fn biomes_are_neither_flattened_nor_placeable() {
        let biome = Asset::Biome {
            id: "desert".into(),
            version: 1,
            ground: "sand".into(),
            temperature: [25, 45],
            moisture: [0, 20],
            density: 0,
            house_chance: 0,
            vegetation: vec![],
            buildings: vec![],
        };
        let mut assets = Assets::from([("desert".into(), biome)]);
        assert!(resolve(&assets).unwrap().is_empty());
        assets.insert(
            "bad".into(),
            template("bad", vec![reference("plot", "desert")]),
        );
        assert!(resolve(&assets).unwrap_err().contains("cannot place biome"));
    }

    #[test]
    fn aggregate_limits_include_already_cached_siblings() {
        let p = Placement {
            swing: 0,
            key: "a".into(),
            brick_id: GOLD.parse::<BrickId>().unwrap().raw(),
            at: [0; 3],
        };
        for mut budget in [
            Budget {
                placements: MAX_CACHED - 1,
                key_bytes: 0,
            },
            Budget {
                placements: 0,
                key_bytes: MAX_KEY_BYTES - 1,
            },
        ] {
            assert!(budget.charge(&p).is_ok());
            assert!(budget.charge(&p).is_err());
        }
    }

    #[test]
    fn checks_grid_limits_after_rotation_and_translation() {
        let child = Reference {
            at: [-GRID, 0, GRID],
            ..reference("end", "gold")
        };
        let mut assets = BTreeMap::from([
            ("gold".into(), brick(GOLD)),
            ("edge".into(), template("edge", vec![child])),
        ]);
        assert!(resolve(&assets).is_ok());
        for (direction, at) in [(0, [-1, 0, 0]), (1, [0; 3])] {
            let p = Reference {
                direction,
                at,
                ..reference("corner", "edge")
            };
            assets.insert("outer".into(), template("outer", vec![p]));
            assert!(resolve(&assets).is_err());
        }
    }

    #[test]
    fn cached_templates_cannot_bypass_depth_or_expansion_limits() {
        let mut assets = BTreeMap::from([("gold".into(), brick(GOLD))]);
        let mut previous = "gold".to_owned();
        for n in 0..MAX_DEPTH {
            let id = format!("t{n:02}");
            assets.insert(id.clone(), template(&id, vec![reference("p", &previous)]));
            previous = id;
        }
        assert!(resolve(&assets).is_ok());
        assets.insert("z".into(), template("z", vec![reference("p", &previous)]));
        assert!(resolve(&assets).is_err());

        let mut expanded = BTreeMap::from([("gold".into(), brick(GOLD))]);
        for (parent, child) in [("rows", "gold"), ("block", "rows"), ("city", "block")] {
            let parts = (0..100)
                .map(|i| reference(&format!("p{i}"), child))
                .collect();
            expanded.insert(parent.into(), template(parent, parts));
        }
        assert!(resolve(&expanded).is_err());
    }
}
