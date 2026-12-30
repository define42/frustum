//! Read-only measurements, tentative edits and session snapshots.
use super::{
    groups::check_name, origin_mm, Add, Body, Editor, NewBrick, Remove, Update, MAX_PARTS,
};
use crate::{analysis, render};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveCheckpoint {
    name: String,
    /// Set true to replace a checkpoint of the same name.
    replace: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    /// Start instance ID.
    from: u64,
    /// End instance ID.
    to: u64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    /// Optional remove_bricks arguments. Applied first.
    remove: Option<Remove>,
    /// Optional update_bricks arguments. Applied second.
    update: Option<Update>,
    /// Optional add_bricks arguments. Applied last.
    add: Option<Add>,
    /// Optional render_model arguments.
    camera: Option<render::Camera>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Fill {
    /// Minimum [x, layer, z] corner.
    #[schemars(inner(range(min = -32800, max = 32800)))]
    at: [i32; 3],
    /// Total width and depth in studs.
    size: [u16; 2],
    /// Maximum brick footprint, 1–32 cells per side. Ends are trimmed to fit.
    brick_size: [u8; 2],
    /// Defaults to full.
    height: Option<Body>,
    color: String,
    #[serde(default, deserialize_with = "super::optional_material")]
    #[schemars(with = "super::Material")]
    material: Option<super::Material>,
}

impl Editor {
    pub fn validate(&mut self) -> Result<Value, String> {
        if let Some(report) = &self.cached_validation {
            return Ok(report.clone());
        }
        let report = super::validate_draft(&mut self.index, &self.model)?;
        self.cached_validation = Some(report.clone());
        Ok(report)
    }

    pub fn optimize(&mut self, args: analysis::Optimize) -> Result<Value, String> {
        let protected = self.groups.values().flatten().copied().collect();
        let mut draft = self.model.clone();
        let report = analysis::optimize(&mut draft, args, &protected)?;
        if draft != self.model {
            self.commit(draft)?;
        }
        Ok(report)
    }

    pub fn save_checkpoint(&mut self, args: SaveCheckpoint) -> Result<Value, String> {
        check_name(&args.name)?;
        if self.checkpoints.contains_key(&args.name) {
            if !args.replace.unwrap_or(false) {
                return Err(
                    "Checkpoint already exists. Supply replace:true to overwrite it".into(),
                );
            }
        } else if self.checkpoints.len() >= 8 {
            return Err("Eight checkpoints saved. Replace one by name".into());
        }
        self.checkpoints
            .insert(args.name, (self.model.clone(), self.groups.clone()));
        Ok(self.statistics())
    }

    pub fn restore_checkpoint(&mut self, args: Checkpoint) -> Result<Value, String> {
        let (draft, groups) = self
            .checkpoints
            .get(&args.name)
            .ok_or("Unknown checkpoint")?
            .clone();
        self.commit_grouped(draft, groups)
    }

    pub fn inventory(&self) -> Value {
        let mut counts = BTreeMap::new();
        for p in &self.model.parts {
            let id = p.id(&self.model.palette).to_string();
            *counts.entry(id).or_insert(0usize) += 1;
        }
        json!({"brickCount":self.model.parts.len(), "uniqueDesigns":counts.len(), "byBrickId":counts})
    }

    pub fn measure(&self, args: Measure) -> Result<Value, String> {
        let find = |id| {
            self.model
                .parts
                .iter()
                .find(|p| p.instance_id == Some(id))
                .ok_or_else(|| format!("Unknown instanceId {id}"))
        };
        let (a, b) = (find(args.from)?, find(args.to)?);
        let (u, v) = (origin_mm(a), origin_mm(b));
        let delta = [0, 1, 2].map(|i| v[i] - u[i]);
        let length = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
        let (_, amin, amax) = super::mesh_stats(a.brick)?;
        let (_, bmin, bmax) = super::mesh_stats(b.brick)?;
        let gaps = [0, 1, 2].map(|i| {
            (amin[i] - bmax[i] - delta[i])
                .max(bmin[i] - amax[i] + delta[i])
                .max(0.)
        });
        Ok(
            json!({"from":args.from,"to":args.to,"deltaGrid":([0,1,2].map(|i| b.pos[i]-a.pos[i])),
            "baseCenterDeltaMm":delta,"baseCenterDistanceMm":length(delta),
            "boundsGapMm":gaps,"boundsDistanceMm":length(gaps)}),
        )
    }

    // Isolate speculative changes without cloning the history or checkpoints.
    fn scratch(&self) -> Self {
        Self {
            content: None,
            world: None,
            model: self.model.clone(),
            groups: self.groups.clone(),
            revision: self.revision,
            next_id: self.next_id,
            summary: self.summary.clone(),
            history: Default::default(),
            checkpoints: Default::default(),
            cached_glb: None,
            index: Default::default(),
            cached_validation: None,
        }
    }

    pub fn preview(&self, args: Preview) -> Result<(Value, Option<Vec<u8>>), String> {
        let mut draft = self.scratch();
        if let Some(remove) = args.remove {
            draft.remove(remove)?;
        }
        if let Some(update) = args.update {
            draft.update(update)?;
        }
        let mut added = json!([]);
        if let Some(add) = args.add {
            added = draft.add(add)?["instanceIds"].take();
        }
        if draft.history.is_empty() {
            return Err("Supply at least one of remove, update or add".into());
        }
        let png = if draft.model.parts.is_empty() {
            None
        } else {
            Some(render::camera(
                &draft.model,
                args.camera.unwrap_or_default(),
            )?)
        };
        Ok((
            json!({"revision":self.revision,"statistics":draft.summary,
            "addedInstanceIds":added,"validation":draft.validate()?}),
            png,
        ))
    }

    pub fn fill(&mut self, args: Fill) -> Result<Value, String> {
        if args.size.contains(&0) || !args.brick_size.iter().all(|v| (1..=32).contains(v)) {
            return Err("Use positive size and a brickSize of 1–32 per axis".into());
        }
        let [w, d] = args.size.map(usize::from);
        let [bw, bd] = args.brick_size.map(usize::from);
        if w.div_ceil(bw) * d.div_ceil(bd) > MAX_PARTS - self.model.parts.len() {
            return Err("Region exceeds brick count limit".into());
        }
        let mut bricks = Vec::new();
        for z in (0..d).step_by(bd) {
            for x in (0..w).step_by(bw) {
                let mut at = args.at;
                at[0] = at[0]
                    .checked_add_unsigned(x as u32)
                    .ok_or("Region exceeds grid")?;
                at[2] = at[2]
                    .checked_add_unsigned(z as u32)
                    .ok_or("Region exceeds grid")?;
                bricks.push(NewBrick {
                    at,
                    design: super::Design {
                        size: Some([bw.min(w - x) as u8, bd.min(d - z) as u8]),
                        height: args.height,
                        color: Some(args.color.clone()),
                        material: args.material,
                        ..Default::default()
                    },
                });
            }
        }
        self.add_checked(Add { bricks }, super::Checks::NoOverlap)
    }
}
