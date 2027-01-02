//! Both authored and procedural buildings use the same local coordinates,
//! entrance poses and plot ownership rules.
use crate::{building_parts, DoorLayout, DoorOverride, Plan, PLOT_STUDS, STUDS};
use frustum_architecture::{generate_at, Building};
use frustum_brick::{id::BrickId, Shape};
use frustum_content::{Footprint, Pack, Placement};

/// Templates are authored facing +Z. A leaf rotated 180 degrees has its
/// hinge on the right. Resolve by orientation so part order is immaterial.
struct Entrance {
    left: Option<usize>,
    right: Option<usize>,
    layout: DoorLayout,
}

impl Entrance {
    fn find(parts: &[Placement]) -> Result<Self, String> {
        let [mut left, mut right] = [None; 2];
        for (i, p) in parts.iter().enumerate() {
            let id = BrickId::try_from(p.brick_id).unwrap().decode();
            if id.shape_type != Shape::Door as u8 {
                continue;
            }
            let slot = match id.direction {
                0 => &mut left,
                2 => &mut right,
                _ => return Err("Building doors must face +Z (direction 0 or 2)".into()),
            };
            if slot.replace(i).is_some() {
                return Err("A building supports one entrance with up to two leaves".into());
            }
        }
        let layout = match (left, right) {
            (Some(l), Some(r)) => {
                let [x, y, z] = parts[l].at;
                if parts[r].at != [x + 4, y, z] {
                    return Err("Double doors must be adjacent with hinges on the outside".into());
                }
                DoorLayout::Double
            }
            (Some(_), None) => DoorLayout::Left,
            (None, Some(_)) => DoorLayout::Right,
            (None, None) => DoorLayout::Auto,
        };
        Ok(Self {
            left,
            right,
            layout,
        })
    }

    fn plan(&self, parts: &[Placement]) -> Plan {
        let mut plan = Plan {
            door_layout: self.layout,
            open: false,
            ..Plan::default()
        };
        let settings = |i: usize| {
            let part = &parts[i];
            let id = BrickId::try_from(part.brick_id).unwrap().decode();
            DoorOverride {
                open: false,
                outward: false,
                design: id.door_design,
                handle_color: id.handle_color,
                tile: parts.iter().any(|p| {
                    p.at == part.at
                        && BrickId::try_from(p.brick_id).unwrap().decode().shape_type
                            == Shape::Tile as u8
                }),
            }
        };
        if let Some(i) = self.left.or(self.right) {
            let primary = settings(i);
            plan.door_design = primary.design;
            plan.handle_color = primary.handle_color;
            plan.door_tiles = primary.tile;
            plan.right_door = self.right.map(settings).filter(|r| *r != primary);
        }
        plan
    }

    fn pose(&self, b: &mut Building, plan: &Plan) -> Result<(), String> {
        let Some(i) = self.left.or(self.right) else {
            return Ok(());
        };
        let double = self.layout == DoorLayout::Double;
        if plan.entrance_layout() != self.layout || (!double && plan.right_door.is_some()) {
            return Err("Door layout does not match the building template".into());
        }
        let [x, _, z] = b.parts[i].at;
        b.door = [x + if double { 4 } else { 2 }, z + 1];
        let primary = plan.primary_door();
        if let Some(l) = self.left {
            b.parts[l].swing = primary.swing(false);
        }
        if let Some(r) = self.right {
            b.parts[r].swing = plan.right_door.unwrap_or(primary).swing(true);
        }
        Ok(())
    }
}

pub(super) fn plan(pack: &Pack, name: &str, direction: u8, roll: u64) -> Result<Plan, String> {
    if direction > 3 {
        return Err("Building direction must be 0–3".into());
    }
    let mut plan = if let Some(generator) = pack.generator(name) {
        generator.plan(roll)
    } else {
        let parts = pack.resolve(name)?;
        Entrance::find(parts)?.plan(parts)
    };
    plan.direction = direction;
    Ok(plan)
}

pub(super) fn model(
    pack: &Pack,
    name: Option<&str>,
    plan: &Plan,
    plot: [i32; 2],
) -> Result<Building, String> {
    let model = if let Some(name) = name.filter(|id| pack.generator(id).is_none()) {
        if plan.direction > 3 {
            return Err("Building direction must be 0–3".into());
        }
        let bounds = pack.footprint(name)?;
        let size = bounds.size.map(|n| n * PLOT_STUDS);
        let entrance = match pack.placement(name).entrance_x {
            Some(x) => x
                .checked_add(bounds.offset[0])
                .filter(|&x| (0..size[0]).contains(&x))
                .ok_or("entranceX outside building footprint")?,
            None => size[0] / 2,
        };
        let mut b = Building {
            size,
            door: [entrance, size[1]],
            parts: pack.resolve(name)?.to_vec(),
        };
        for part in &mut b.parts {
            part.at[0] += bounds.offset[0];
            part.at[2] += bounds.offset[1];
        }
        Entrance::find(&b.parts)?.pose(&mut b, plan)?;
        let mut b = b.turned(plan.direction)?;
        // Keep authored sizes on small buildings. On larger sites, keep
        // each deck within one 8×8 contact mask to cull buried studs.
        let bounds = Footprint {
            size: b.size.map(|v| v / PLOT_STUDS),
            offset: [0; 2],
        };
        let limit = if b.size.iter().any(|&v| v > STUDS / 2) {
            PLOT_STUDS
        } else {
            STUDS
        };
        b.parts = building_parts::split(b.parts.into_iter(), plot, limit)?;
        building_parts::check_parts(bounds, &b.parts, |_, _| {})?;
        b
    } else {
        if let Some(generator) = name.and_then(|id| pack.generator(id)) {
            if generator.kind != plan.kind {
                return Err("Building kind does not match the template generator".into());
            }
        }
        generate_at(plan, plot)?
    };
    if (0..2).any(|i| {
        plot[i]
            .checked_add(model.size[i] / PLOT_STUDS - 1)
            .is_none()
    }) {
        return Err("Building outside the signed plot grid".into());
    }
    Ok(model)
}

#[cfg(test)]
mod tests {
    use super::*;
    use frustum_brick::id::Parameters;
    use frustum_content::{Asset, Reference, Registry};

    fn pack(doors: &[(i32, u8)]) -> Pack {
        // A 16×8 deck at a signed offset, straddling a chunk joint in
        // either rotation when positioned one plot before the origin.
        let deck = BrickId::encode(Parameters::new(16, 8, 0x553322)).unwrap();
        let mut parts = vec![Reference::brick("deck", deck.to_string(), [-21, 0, 9], 0)];
        for &(x, turn) in doors {
            let mut p = Parameters::new(4, 1, 0x444444);
            p.shape_type = Shape::Door as u8;
            p.door_design = turn;
            let door = BrickId::encode(p).unwrap();
            parts.push(Reference::brick(
                format!("door-{x}"),
                door.to_string(),
                [x - 21, 4, 15],
                turn,
            ));
        }
        let registry = Registry::new([Asset::Template {
            placement: Default::default(),
            blueprint: Default::default(),
            id: "hall".into(),
            version: 1,
            parts,
            generator: None,
        }])
        .unwrap();
        Pack::from_bytes(&registry.compile().unwrap()).unwrap()
    }

    #[test]
    fn procedural_template_keeps_its_variants_and_uses_the_actual_chunk_joints() {
        use frustum_architecture::{Kind, Palette};
        let registry = Registry::new([Asset::Template {
            placement: Default::default(),
            blueprint: Default::default(),
            id: "bakery".into(),
            version: 1,
            parts: Vec::new(),
            generator: Some(frustum_content::Generator {
                kind: Kind::Shop,
                palette: Palette::Orchard,
                door_designs: vec![4, 2],
            }),
        }])
        .unwrap();
        let pack = Pack::from_bytes(&registry.compile().unwrap()).unwrap();
        let p = plan(&pack, "bakery", 3, 5).unwrap();
        assert_eq!(
            (p.kind, p.palette, p.door_design),
            (Kind::Shop, Palette::Orchard, 2)
        );
        let b = model(&pack, Some("bakery"), &p, [-1, -2]).unwrap();
        assert_eq!(b.size, [16, 24]);
        assert_eq!(b, generate_at(&p, [-1, -2]).unwrap());
        assert!(model(&pack, Some("bakery"), &Plan::default(), [0; 2]).is_err());
    }

    #[test]
    fn double_entrance_rotates_and_keeps_each_leaf_on_its_own_side_of_a_chunk_edge() {
        let pack = pack(&[(4, 0), (8, 2)]);
        for turn in 0..4 {
            let mut p = plan(&pack, "hall", turn, 0).unwrap();
            assert_eq!(p.door_layout, DoorLayout::Double);
            assert!(!p.open);
            assert_eq!(p.right_door.unwrap().design, 2);
            p.open = true;
            let b = model(&pack, Some("hall"), &p, [-1; 2]).unwrap();
            assert_eq!(b.door, [[8, 7], [1, 8], [8, 1], [7, 8]][turn as usize]);
            assert_eq!(b.parts.len(), 4);
            for part in b.parts {
                let id = BrickId::try_from(part.brick_id).unwrap().decode();
                if part.key.starts_with("deck") {
                    assert_eq!([id.studs_x, id.studs_z], [8; 2]);
                } else if part.key == "door-4" {
                    assert_eq!((id.direction, part.swing), (turn, -1));
                } else {
                    assert_eq!((id.direction, part.swing), ((turn + 2) % 4, 0));
                }
            }
        }
    }

    #[test]
    fn single_right_hinge_swings_and_a_door_cannot_be_cut() {
        let pack = pack(&[(6, 2)]);
        let mut p = plan(&pack, "hall", 0, 0).unwrap();
        assert_eq!(p.door_layout, DoorLayout::Right);
        p.open = true;
        let b = model(&pack, Some("hall"), &p, [0; 2]).unwrap();
        assert_eq!(b.door, [8, 7]);
        assert_eq!(b.parts.iter().find(|p| p.key == "door-6").unwrap().swing, 1);
        assert!(model(&pack, Some("hall"), &p, [-1; 2]).is_err());
    }

    #[test]
    fn doorless_site_has_a_clearance_point_and_checks_the_signed_grid() {
        let pack = pack(&[]);
        let p = plan(&pack, "hall", 1, 0).unwrap();
        let b = model(&pack, Some("hall"), &p, [i32::MAX, i32::MIN]).unwrap();
        assert_eq!((b.size, b.door), ([8, 16], [0, 8]));
        assert!(model(&pack, Some("hall"), &p, [i32::MAX; 2]).is_err());
    }

    #[test]
    fn reject_ambiguous_or_misaligned_entrances() {
        for doors in [&[(0, 0), (8, 0)][..], &[(0, 0), (8, 2)], &[(0, 1)]] {
            assert!(plan(&pack(doors), "hall", 0, 0).is_err());
        }
    }

    fn courtyard(extra: Vec<Reference>) -> Pack {
        let brick = BrickId::encode(Parameters::new(1, 1, 0))
            .unwrap()
            .to_string();
        let mut p = Parameters::new(4, 17, 0x123456);
        let deck = BrickId::encode(p).unwrap().to_string();
        p.shape_type = Shape::Slope as u8;
        let roof = BrickId::encode(p).unwrap().to_string();
        let mut parts = vec![
            Reference::brick("nw", &brick, [-100, 0, -32], 0),
            Reference::brick("se", &brick, [43, 0, 47], 0),
            Reference::brick("deck", deck, [-26, 0, 23], 1),
            Reference::brick("roof", roof, [-26, 4, 23], 1),
        ];
        parts.extend(extra);
        let registry = Registry::new([Asset::Template {
            id: "courtyard".into(),
            version: 1,
            parts,
            placement: frustum_content::BuildingPlacement {
                entrance_x: Some(-26),
                ..Default::default()
            },
            blueprint: None,
            generator: None,
        }])
        .unwrap();
        Pack::from_bytes(&registry.compile().unwrap()).unwrap()
    }

    #[test]
    fn large_building_rotates_the_authored_entrance_and_keeps_roofs_across_chunks() {
        use crate::{PLOTS, STUDS};
        use frustum_brick::architecture::Piece;
        let pack = courtyard(vec![]);
        let anchor = [-2, 1];
        let at = |turn, plot| {
            let p = plan(&pack, "courtyard", turn, 0).unwrap();
            model(&pack, Some("courtyard"), &p, plot)
        };
        assert!(at(0, [i32::MAX - 16, 0]).is_err());
        for (turn, door) in [[74, 80], [0, 74], [70, 0], [80, 70]]
            .into_iter()
            .enumerate()
        {
            assert_eq!(at(turn as u8, anchor).unwrap().door, door);
        }
        let building = at(0, anchor).unwrap();
        assert_eq!(building.size, [144, 80]);
        let plots = building_parts::partition(building.size, building.parts);
        // The rotated 17×4 deck crosses the second X seam and the first Z seam.
        let [ox, oz] = anchor.map(|p| p.rem_euclid(PLOTS) * PLOT_STUDS);
        let (mut area, mut roofs) = (0, 0);
        for (i, plot) in plots.iter().enumerate() {
            let i = i as i32;
            for (p, mask) in plot.owned.iter().zip(&plot.coverage.parts) {
                if p.key == "roof" {
                    roofs += 1;
                    assert_eq!(*mask, 0);
                } else if p.key.starts_with("deck") {
                    let brick = BrickId::try_from(p.brick_id).unwrap().brick().unwrap();
                    let [w, d] = Piece::new(p.at, brick).footprint();
                    assert!(w <= PLOT_STUDS && d <= PLOT_STUDS);
                    let x = ox + i % 18 * PLOT_STUDS + p.at[0];
                    let z = oz + i / 18 * PLOT_STUDS + p.at[2];
                    assert!(x % STUDS + w <= STUDS && z % STUDS + d <= STUDS);
                    assert_eq!(*mask, u64::MAX);
                    area += w * d;
                }
            }
        }
        assert_eq!((area, roofs), (17 * 4, 1));
        let next = &plots[7 * 18 + 10];
        assert_eq!(next.coverage.ground, 0xff_ffff);
        assert!(next
            .incoming
            .iter()
            .any(|p| p.at == [-6, 4, -1] && p.key == "roof"));
    }

    #[test]
    fn large_building_rejects_duplicate_anchors_created_by_a_chunk_cut() {
        let id = BrickId::encode(Parameters::new(1, 1, 0)).unwrap();
        let pack = courtyard(vec![Reference::brick(
            "extra",
            id.to_string(),
            [-20, 0, 24],
            0,
        )]);
        let p = plan(&pack, "courtyard", 0, 0).unwrap();
        let error = model(&pack, Some("courtyard"), &p, [-2, 1]).unwrap_err();
        assert!(error.contains("duplicate brick anchor"), "{error}");
        model(&pack, Some("courtyard"), &p, [0; 2]).unwrap();
    }
}
