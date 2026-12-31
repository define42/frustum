//! Landforms describe geometry. Named surfaces supply appearance and gameplay.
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
    #[schemars(range(min = 12, max = 192))]
    pub spacing: Option<u8>,
    /// Radius in plots of a crater, basin, mesa or terrace.
    #[schemars(range(min = 1, max = 64))]
    pub radius: Option<u8>,
    /// Crater rim above the regional plateau, in Quad layers.
    #[schemars(range(min = 2, max = 96))]
    pub rim_height: Option<u8>,
    /// Quad layers down from a crater crest or the banks of a canyon or ravine.
    #[schemars(range(min = 1, max = 139))]
    pub depth: Option<u8>,
    /// Width across a linear formation in plots.
    #[schemars(range(min = 1, max = 16))]
    pub width: Option<u8>,
    /// Length of a linear formation in plots. Channels default to 13.
    #[schemars(range(min = 5, max = 64))]
    pub length: Option<u8>,
    /// Rise above local ground in Quad layers.
    #[schemars(range(min = 1, max = 96))]
    pub height: Option<u8>,
    /// Number of concentric levels on a terrace.
    #[schemars(range(min = 2, max = 16))]
    pub steps: Option<u8>,
    /// Multi-plot template providing the piers and span of an arch.
    pub template: Option<String>,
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
    pub particles: Vec<Particle>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ParticleKind {
    Smoke,
    Steam,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Particle {
    #[serde(rename = "type")]
    pub kind: ParticleKind,
    /// Probability per plot, stored in ten-thousandths in the compiled pack.
    #[serde(with = "density")]
    #[schemars(with = "f64", range(min = 0.0, max = 1.0))]
    pub density: u16,
    /// Optional sRGB tint.
    pub color: Option<[u8; 3]>,
}

mod density {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &u16, s: S) -> Result<S::Ok, S::Error> {
        if s.is_human_readable() {
            s.serialize_f64(f64::from(*value) / 10000.)
        } else {
            s.serialize_u16(*value)
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
        if !d.is_human_readable() {
            return u16::deserialize(d);
        }
        let x = f64::deserialize(d)?;
        if !(0.0..=1.0).contains(&x) {
            return Err(serde::de::Error::custom("particle density must be 0–1"));
        }
        Ok((x * 10000.).round() as u16)
    }
}

impl Formation {
    /// Keep room for the crest and banks within the world's height range.
    pub fn base_elevation(&self, plateau: i64) -> i64 {
        plateau.clamp(4, 140 - i64::from(self.rim_height.unwrap_or(0)))
    }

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
    pub extent: i64,
    pub salt: u64,
}

fn dimensions(f: &Formation) -> Result<(), &'static str> {
    use FormationKind::*;
    let kind = f.kind;
    if f.depth.is_some() && !matches!(kind, Crater | Canyon | Ravine) {
        return Err("only a crater, canyon or ravine accepts depth");
    }
    if f.source.is_some() {
        if f.spacing.is_some() {
            return Err("linked formations inherit spacing");
        }
    } else if !matches!(f.spacing, Some(12..=192)) {
        return Err("independent formations need spacing in 12–192 plots");
    }
    // Require exactly the parameters consumed by the selected profile.
    let radial = matches!(kind, Crater | Basin | Mesa | Terrace);
    let linear = matches!(kind, Canyon | Ravine | Dune | Cliff | Ridge);
    let raised = matches!(kind, Mesa | Cliff | Dune | Ridge | Terrace);
    if radial != f.radius.is_some()
        || (kind == Crater) != f.rim_height.is_some()
        || (kind == Arch) != f.template.is_some()
        || (kind == Terrace) != f.steps.is_some()
        || raised != f.height.is_some()
        || (linear || kind == Channel) != f.width.is_some()
        || kind != Channel && linear != f.length.is_some()
        || f.source.is_some() && !matches!(kind, Channel | Basin)
        || (kind == Arch && f.surface.is_some())
    {
        return Err("missing or unsupported formation parameter");
    }
    if f.height.is_some_and(|n| !(1..=96).contains(&n))
        || f.radius.is_some_and(|n| !(1..=64).contains(&n))
        || f.width.is_some_and(|n| !(1..=16).contains(&n))
        || f.length.is_some_and(|n| !(5..=64).contains(&n))
    {
        return Err("formation dimensions outside supported range");
    }
    let valid = match kind {
        Crater => f.radius >= Some(6) && matches!(f.rim_height, Some(2..=96)),
        Channel => f.source.is_some(),
        Canyon | Ravine => matches!(f.depth, Some(1..=139)),
        Terrace => matches!(f.steps, Some(2..=16)) && f.steps <= f.height && f.steps <= f.radius,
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
    plateau: i64,
    surfaces: &BTreeMap<String, SurfaceSettings>,
) -> Result<Vec<FormationGroup>, &'static str> {
    use FormationKind::*;
    for (id, s) in surfaces {
        if !crate::valid_id(id) || !(1..=16).contains(&s.templates.len()) {
            return Err("invalid surface ID or template list (expected 1–16 templates)");
        }
        if s.damage_per_second > 6000 || (s.damage_per_second != 0 && s.allow_spawn) {
            return Err("damagePerSecond must be 0–6000 and a damaging surface cannot allowSpawn");
        }
        if s.particles.len() > 4 || s.particles.iter().any(|p| p.density > 10000) {
            return Err("expected at most four particles with density 0–1");
        }
    }
    if forms.len() > 32 {
        return Err("at most 32 formations per biome");
    }
    let mut ids = BTreeMap::new();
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
            let crest = root.base_elevation(plateau) + i64::from(root.rim_height.unwrap());
            let tiled = [Some(i), channel, outlet]
                .into_iter()
                .flatten()
                .any(|j| forms[j].surface.is_some());
            let depth = i64::from(root.depth.unwrap_or(1));
            if depth == 0 || crest - depth < 1 + i64::from(tiled) {
                return Err("crater depth must be positive and leave at least one Quad of supporting terrain");
            }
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
            Crater | Mesa | Terrace => {
                scale(root.radius.unwrap()).max(i64::from(root.steps.unwrap_or(1)))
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
