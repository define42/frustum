//! Keep the last checked draft, even if an edit is rejected. A rollback is
//! another placement diff. IDs, never the transient layer order, key contacts.
use super::{cells, report, validate, Brick, DoorColumns, DoorSpan, Key, Model};
use serde_json::Value;
use std::collections::{hash_map::Entry, HashMap, HashSet};

struct Placement {
    pos: [i32; 3],
    brick: Brick,
    footprint: Vec<Key>,
}

struct Span {
    id: u64,
    bottom: i64,
    top: i64,
    stud: bool,
    pocket: bool,
    blocks_stud: bool,
}

#[derive(Default)]
struct Column {
    spans: Vec<Span>,
    // None marks a collision. Keep that state until this column changes.
    contacts: Option<Vec<[u64; 2]>>,
}

impl Column {
    fn refresh(&mut self) {
        self.spans.sort_unstable_by_key(|s| s.bottom);
        let contacts = self.contacts.get_or_insert_with(Vec::new);
        contacts.clear();
        // In a disjoint column only immediate neighbors can connect. Any
        // overlap also has an overlapping adjacent pair in bottom order.
        for pair in self.spans.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let stud = a.top == b.bottom && a.stud;
            if a.top > b.bottom || (stud && b.blocks_stud) {
                self.contacts = None;
                return;
            }
            if stud && b.pocket {
                contacts.push([a.id, b.id]);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Index {
    placements: HashMap<u64, Placement>,
    columns: HashMap<Key, Column>,
}

impl Index {
    pub fn check(&mut self, model: &Model, ids: &[u64]) -> Result<Value, String> {
        let order: HashMap<_, _> = ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        if ids.len() != model.parts.len() || order.len() != ids.len() {
            return Err("Expected one unique instance ID per part".into());
        }

        // Remove all obsolete spans before inserting replacements. Filtering
        // each column once also handles bulk removal from a tall stack.
        let mut dirty = HashSet::new();
        self.placements.retain(|id, old| {
            let keep = order.get(id).is_some_and(|&i| {
                let p = &model.parts[i];
                old.pos == p.pos && old.brick == p.brick
            });
            if !keep {
                dirty.extend(old.footprint.iter().copied());
            }
            keep
        });
        for key in &dirty {
            self.columns
                .get_mut(key)
                .unwrap()
                .spans
                .retain(|s| self.placements.contains_key(&s.id));
        }

        for (&id, p) in ids.iter().zip(&model.parts) {
            let Entry::Vacant(slot) = self.placements.entry(id) else {
                continue;
            };
            let layout = match cells(p.brick) {
                Ok(layout) => layout,
                Err(err) => {
                    // Partial updates have not refreshed their contacts yet.
                    *self = Self::default();
                    return Err(err);
                }
            };
            let mut footprint = Vec::with_capacity(layout.len());
            let [x, y, z] = p.pos.map(i64::from);
            for c in layout {
                let key = [x + i64::from(c.dx), z + i64::from(c.dz)];
                self.columns.entry(key).or_default().spans.push(Span {
                    id,
                    bottom: y + i64::from(c.bottom),
                    top: y + i64::from(c.top),
                    stud: c.stud,
                    pocket: c.pocket,
                    blocks_stud: c.blocks_stud,
                });
                dirty.insert(key);
                footprint.push(key);
            }
            slot.insert(Placement {
                pos: p.pos,
                brick: p.brick,
                footprint,
            });
        }
        for key in dirty {
            let col = self.columns.get_mut(&key).unwrap();
            if col.spans.is_empty() {
                self.columns.remove(&key);
            } else {
                col.refresh();
            }
        }

        // Recreate the graph in current model order for component tie breaks.
        // Overlapping models need the full sweep's ordered, bounded diagnostics.
        let mut neighbors = vec![Vec::new(); ids.len()];
        for col in self.columns.values() {
            let Some(contacts) = &col.contacts else {
                return validate(model, ids);
            };
            for [lower, upper] in contacts {
                let (i, j) = (order[lower], order[upper]);
                neighbors[i].push(j);
                neighbors[j].push(i);
            }
        }
        // The refreshed columns already contain the sorted occupied spans.
        // Read only hinge and lintel columns, including unchanged placements.
        let mut doors = DoorColumns::new(model);
        for (key, selected) in &mut doors.columns {
            if let Some(col) = self.columns.get(key) {
                selected.extend(col.spans.iter().map(|s| DoorSpan {
                    part: order[&s.id],
                    bottom: s.bottom,
                    top: s.top,
                }));
            }
        }
        doors.connect(model, &mut neighbors);
        Ok(report(ids, &neighbors, Vec::new(), false))
    }
}
