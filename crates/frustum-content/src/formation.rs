//! Landforms describe geometry. Named surfaces supply appearance and gameplay.
use crate::{MAX_ELEVATION, MIN_ELEVATION};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(
    Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum FormationKind {
    Crater,
    Channel,
    Basin,
    Canyon,
    Cliff,
    Mesa,
    Dune,
    Ridge,
    Ravine,
    Terrace,
    Arch,
    Cave,
    #[serde(rename = "dry-basin")]
    DryBasin,
    Lake,
}

impl FormationKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Crater => "crater",
            Self::Channel => "channel",
            Self::Basin => "basin",
            Self::Canyon => "canyon",
            Self::Cliff => "cliff",
            Self::Mesa => "mesa",
            Self::Dune => "dune",
            Self::Ridge => "ridge",
            Self::Ravine => "ravine",
            Self::Terrace => "terrace",
            Self::Arch => "arch",
            Self::Cave => "cave",
            Self::DryBasin => "dry-basin",
            Self::Lake => "lake",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Formation {
    #[serde(rename = "type")]
    pub kind: FormationKind,
    /// Unique within the biome. Defaults to the type name.
    pub id: Option<String>,
    /// ID of a source crater or basin for a channel, or a channel for a terminal basin.
    pub source: Option<String>,
    /// Leave empty to sculpt ordinary terrain without a surface layer.
    pub surface: Option<String>,
    /// Distance between independent formations in plots.
    #[schemars(range(min = 12))]
    pub spacing: Option<u16>,
    /// Radius in plots of a crater, basin, dry basin, mesa or terrace.
    #[schemars(range(min = 1, max = 64))]
    pub radius: Option<u8>,
    /// Crater rim above the regional plateau, in Quad layers.
    #[schemars(range(min = 2))]
    pub rim_height: Option<u16>,
    /// Descent in Quads for a crater, canyon, ravine or cave. A dry basin
    /// measures its depth below sea level.
    #[schemars(range(min = 1))]
    pub depth: Option<u16>,
    /// Width across a linear formation in plots.
    #[schemars(range(min = 1, max = 16))]
    pub width: Option<u8>,
    /// Length of a linear formation in plots. A cave measures its covered
    /// passage and adds the entrance separately. Channels default to 13.
    #[schemars(range(min = 5, max = 64))]
    pub length: Option<u8>,
    /// Rise above local ground or cave passage clearance in Quad layers.
    #[schemars(range(min = 1))]
    pub height: Option<u16>,
    /// Number of concentric levels on a terrace.
    #[schemars(range(min = 2, max = 16))]
    pub steps: Option<u8>,
    /// Multi-plot template providing the piers and span of an arch.
    pub template: Option<String>,
    /// Inclusive lake surface bounds, in Quads relative to the ocean.
    pub min_elevation: Option<i32>,
    pub max_elevation: Option<i32>,
    /// Lake depth at the centre, excluding an optional dive entrance.
    #[schemars(range(min = 1))]
    pub max_depth: Option<u16>,
    pub cave: Option<LakeCave>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LakeCave {
    /// Passage clearance in Quads.
    #[schemars(range(min = 22))]
    pub height: u16,
    /// Intact rock between the ceiling and the deepest lakebed.
    #[schemars(range(min = 1))]
    pub min_rock_thickness: u16,
    /// Percentage of sites with a submerged entrance instead of a dry staircase.
    #[schemars(range(max = 100))]
    pub flooded_percent: u8,
    /// Extra depth of a side pool on dry routes. Zero keeps the chamber dry.
    #[serde(default)]
    pub underground_lake_depth: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SurfaceSettings {
    /// Seeded choices of full-plot Quad tile decks.
    #[schemars(length(min = 1, max = 16))]
    pub templates: Vec<String>,
    pub map_color: [u8; 3],
    #[serde(default)]
    #[schemars(range(max = 6000))]
    pub damage_per_second: u16,
    /// Only harmless surfaces can be used as spawn points and checkpoints.
    #[serde(default)]
    pub allow_spawn: bool,
    #[serde(default)]
    #[schemars(length(max = 4))]
    pub particles: Vec<crate::Particle>,
}

impl Formation {
    /// The one-Quad surface, when present, sits on top of the terrain.
    pub fn surface_height(&self) -> i64 {
        i64::from(self.surface.is_some())
    }

    pub fn channel_length(&self) -> u8 {
        self.length.unwrap_or(13)
    }

    pub fn id(&self) -> &str {
        self.id.as_deref().unwrap_or_else(|| self.kind.name())
    }

    // Give named sites a stable, independent grid regardless of JSON order.
    pub(crate) fn salt(&self) -> u64 {
        match (self.kind, &self.id) {
            (FormationKind::Crater, None) => 61,
            (FormationKind::Basin, None) => 64,
            _ => self.id().bytes().fold(0xcbf29ce484222325, |h, c| {
                (h ^ u64::from(c)).wrapping_mul(0x100000001b3)
            }),
        }
    }
}

/// Indices into one biome's formation list, resolved once at pack load.
#[derive(Clone, Debug)]
pub struct FormationGroup {
    pub root: usize,
    pub channel: Option<usize>,
    pub outlet: Option<usize>,
    /// One site decision for the entire chain.
    pub chance: u8,
    pub extent: i64,
    pub salt: u64,
}

fn dimensions(f: &Formation) -> Result<(), &'static str> {
    use FormationKind::*;
    let kind = f.kind;
    if f.depth.is_some() && !matches!(kind, Crater | Canyon | Ravine | Cave | DryBasin) {
        return Err("formation does not accept depth");
    }
    if f.source.is_some() {
        if f.spacing.is_some() {
            return Err("linked formations inherit spacing");
        }
    } else if !matches!(f.spacing, Some(12..)) {
        return Err("independent formations need spacing of at least 12 plots");
    }
    // Require exactly the parameters consumed by the selected profile.
    let radial = matches!(kind, Crater | Basin | DryBasin | Lake | Mesa | Terrace);
    let linear = matches!(kind, Canyon | Ravine | Dune | Cliff | Ridge | Cave);
    let has_height = matches!(kind, Mesa | Cliff | Dune | Ridge | Terrace | Cave);
    if radial != f.radius.is_some()
        || (kind == Crater) != f.rim_height.is_some()
        || (kind == Arch) != f.template.is_some()
        || (kind == Terrace) != f.steps.is_some()
        || has_height != f.height.is_some()
        || (linear || kind == Channel) != f.width.is_some()
        || kind != Channel && linear != f.length.is_some()
        || f.source.is_some() && !matches!(kind, Channel | Basin)
        || (matches!(kind, Arch | Cave | DryBasin | Lake) && f.surface.is_some())
        || (kind == Lake) != f.min_elevation.is_some()
        || (kind == Lake) != f.max_elevation.is_some()
        || (kind == Lake) != f.max_depth.is_some()
        || (kind != Lake && f.cave.is_some())
    {
        return Err("missing or unsupported formation parameter");
    }
    if f.height == Some(0)
        || f.radius.is_some_and(|n| !(1..=64).contains(&n))
        || f.width.is_some_and(|n| !(1..=16).contains(&n))
        || f.length.is_some_and(|n| !(5..=64).contains(&n))
    {
        return Err("formation dimensions outside supported range");
    }
    let valid = match kind {
        Crater => f.radius >= Some(6) && matches!(f.rim_height, Some(2..)),
        Channel => f.source.is_some(),
        Canyon | Ravine => matches!(f.depth, Some(1..)),
        Cave => {
            matches!(f.depth, Some(6..))
                && matches!(f.height, Some(22..))
                && matches!(f.width, Some(1..=4))
                && matches!(f.length, Some(5..=24))
        }
        Lake => {
            let lo = f.min_elevation.unwrap();
            let hi = f.max_elevation.unwrap();
            let depth = i32::from(f.max_depth.unwrap());
            lo >= MIN_ELEVATION
                && lo <= hi
                && hi <= MAX_ELEVATION - 3
                && depth > 0
                && lo - depth >= MIN_ELEVATION
                && matches!(f.radius, Some(4..=12))
                && f.cave.as_ref().is_none_or(|c| {
                    let floor = lo - depth - i32::from(c.min_rock_thickness) - i32::from(c.height);
                    c.min_rock_thickness > 0
                        && c.height >= 22
                        && c.flooded_percent <= 100
                        && floor - i32::from(c.underground_lake_depth) >= MIN_ELEVATION
                        && (c.flooded_percent != 100 || c.underground_lake_depth == 0)
                        && f.lake_steps() <= 32
                })
        }
        DryBasin => {
            f.depth
                .is_some_and(|d| d > 0 && i32::from(d) <= -MIN_ELEVATION)
                && f.radius >= Some(6)
        }
        Terrace => {
            matches!(f.steps, Some(2..=16))
                && f.steps.map(u16::from) <= f.height
                && f.steps <= f.radius
        }
        Arch => f.template.as_deref().is_some_and(crate::valid_id),
        _ => true,
    };
    if !valid {
        return Err("invalid formation dimensions or source");
    }
    Ok(())
}

// Each link targets a single primitive in the same biome. Check graph and
// dimensions once, before the generator samples any plots.
pub(super) fn validate(
    forms: &[Formation],
    chance: u8,
    plateau: i64,
    surfaces: &BTreeMap<String, SurfaceSettings>,
) -> Result<Vec<FormationGroup>, &'static str> {
    use FormationKind::*;
    if chance > 100 {
        return Err("formationChance must be 0..100");
    }
    for (id, s) in surfaces {
        if !crate::valid_id(id) || !(1..=16).contains(&s.templates.len()) {
            return Err("invalid surface ID or template list (expected 1–16 templates)");
        }
        if s.damage_per_second > 6000 || (s.damage_per_second != 0 && s.allow_spawn) {
            return Err("damagePerSecond must be 0–6000 and a damaging surface cannot allowSpawn");
        }
        crate::particle::validate(&s.particles, true)?;
    }
    if forms.len() > 32 {
        return Err("at most 32 formations per biome");
    }
    let mut ids = BTreeMap::new();
    if forms.iter().filter(|f| f.kind == Lake).count() > 1 {
        return Err("a biome can define one lake profile");
    }
    if forms.iter().filter(|f| f.kind == Cave).count() > 1 {
        return Err("a biome can define one cave profile");
    }
    for (i, f) in forms.iter().enumerate() {
        if !crate::valid_id(f.id()) || ids.insert(f.id(), i).is_some() {
            return Err("invalid or duplicate formation ID");
        }
        if f.surface
            .as_ref()
            .is_some_and(|s| !surfaces.contains_key(s))
        {
            return Err("formation refers to an unknown surface");
        }
        dimensions(f)?;
    }
    let mut next = vec![None; forms.len()];
    for (i, f) in forms.iter().enumerate() {
        let Some(id) = f.source.as_deref() else {
            continue;
        };
        let &j = ids.get(id).ok_or("missing formation source")?;
        if !matches!(
            (forms[j].kind, f.kind),
            (Crater | Basin, Channel) | (Channel, Basin)
        ) {
            return Err("invalid formation source type");
        }
        if next[j].replace(i).is_some() {
            return Err("a formation can feed only one outlet");
        }
        let mut current = Some(j);
        for _ in 0..forms.len() {
            let Some(k) = current else { break };
            current = forms[k].source.as_deref().and_then(|s| ids.get(s).copied());
        }
        if current.is_some() {
            return Err("cyclic formation sources");
        }
    }
    let mut groups = Vec::new();
    for (i, root) in forms.iter().enumerate().filter(|(_, f)| f.source.is_none()) {
        let channel = next[i];
        let outlet = channel.and_then(|c| next[c]);
        if outlet.is_some_and(|b| next[b].is_some()) {
            return Err("a terminal basin cannot feed a channel");
        }
        if root.kind == Crater {
            let crest = plateau + i64::from(root.rim_height.unwrap());
            let tiled = [Some(i), channel, outlet]
                .into_iter()
                .flatten()
                .any(|j| forms[j].surface.is_some());
            let depth = i64::from(root.depth.unwrap_or(root.rim_height.unwrap().div_ceil(2)));
            if crest > i64::from(MAX_ELEVATION) {
                return Err("crater rim exceeds the sky limit");
            }
            if depth == 0 || crest - depth < i64::from(MIN_ELEVATION) + i64::from(tiled) {
                return Err(
                    "crater depth must be positive and leave room for the floor above bedrock",
                );
            }
        }
        if root.kind == Cave && u32::from(root.height.unwrap()) + 3 > u32::from(u16::MAX) {
            return Err("cave clearance must leave room for the roof");
        }
        // Keep the entire footprint, including bends, banks and two plots
        // of centre jitter, inside the cell sampled by the world generator.
        if root.kind == Arch {
            continue;
        }
        let mut group = FormationGroup {
            root: i,
            channel,
            outlet,
            chance,
            extent: 0,
            salt: root.salt(),
        };
        let extent = group.scaled_extent(forms, i64::from);
        if extent > (i64::from(root.spacing.unwrap()) - 1) / 2 - 2 {
            return Err("formation exceeds spacing including its banks");
        }
        group.extent = extent;
        groups.push(group);
    }
    Ok(groups)
}

impl FormationGroup {
    /// Round each piece separately before reserving room for the entire chain.
    /// The bank, bend and jitter margins are physical plot counts.
    pub fn scaled_extent(&self, forms: &[Formation], scale: impl Fn(u8) -> i64) -> i64 {
        use FormationKind::*;
        let root = &forms[self.root];
        let (channel, outlet) = (self.channel, self.outlet);
        let mut extent = match root.kind {
            Basin => scale(root.radius.unwrap()) + 2,
            Lake => scale(root.radius.unwrap()).max(4) + 2 + root.lake_steps(),
            Crater | Mesa | Terrace | DryBasin => {
                scale(root.radius.unwrap()).max(i64::from(root.steps.unwrap_or(1)))
            }
            Cave => {
                let [run, width] = root.cave_size(&scale);
                // Include one plot outside the entrance when surveying access.
                (run / 2 + 1).max(width / 2)
            }
            Arch => unreachable!("arches use their template footprint"),
            _ => (scale(root.length.unwrap()).max(5) / 2).max(scale(root.width.unwrap()) / 2 + 3),
        };
        if let Some(c) = channel {
            let extra = outlet.map_or(0, |b| scale(forms[b].radius.unwrap()) + 2);
            extent = extent
                .max(scale(forms[c].channel_length()).max(5) + extra)
                .max(scale(forms[c].width.unwrap()) / 2 + 5);
        }
        extent
    }
}

impl Formation {
    /// Allow a three-Quad bank and no more than five Quads per dry step.
    pub fn lake_steps(&self) -> i64 {
        self.cave
            .as_ref()
            .filter(|c| c.flooded_percent < 100)
            .map_or(0, |c| {
                (3 + i64::from(self.max_depth.unwrap())
                    + i64::from(c.min_rock_thickness)
                    + i64::from(c.height)
                    + 4)
                    / 5
            })
    }

    /// Number of entrance steps at no more than five Quad layers per step.
    pub fn cave_steps(&self) -> i64 {
        i64::from(self.depth.unwrap().div_ceil(5))
    }

    /// Dimensions including a level landing and the descending entrance.
    pub fn cave_size(&self, scale: impl Fn(u8) -> i64) -> [i64; 2] {
        [
            1 + self.cave_steps() + scale(self.length.unwrap()).max(5),
            scale(self.width.unwrap()),
        ]
    }
}
