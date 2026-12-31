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
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Formation {
    #[serde(rename = "type")]
    pub kind: FormationKind,
    /// Connect a channel to a crater or basin, or a terminal basin to a channel.
    pub source: Option<FormationKind>,
    /// Leave empty to sculpt ordinary terrain without a surface layer.
    pub surface: Option<String>,
    /// Distance between independent formations in plots.
    #[schemars(range(min = 12, max = 192))]
    pub spacing: Option<u8>,
    /// Outer radius in plots of a crater or basin.
    #[schemars(range(min = 1, max = 64))]
    pub radius: Option<u8>,
    /// Crater rim above the regional plateau, in Quad layers.
    #[schemars(range(min = 2, max = 96))]
    pub rim_height: Option<u8>,
    /// Drop from the crater crest to the exposed floor, including any surface
    /// tiles in the floor height. Defaults to half rimHeight, rounded up.
    #[schemars(range(min = 1, max = 139))]
    pub depth: Option<u8>,
    /// Channel width in whole plots.
    #[schemars(range(min = 1, max = 16))]
    pub width: Option<u8>,
    /// Channel length in plots. Defaults to 13.
    #[schemars(range(min = 5, max = 64))]
    pub length: Option<u8>,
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

    /// Maximum plot offset of this root and its linked shapes. The profile
    /// warps by less than a plot. Basins add two rows of banks, channels
    /// bend by up to three plots and have two rows of banks on each side.
    pub fn extent(&self, forms: &[Self]) -> u16 {
        let radius = u16::from(self.radius.unwrap_or(0));
        let margin = if self.kind == FormationKind::Basin {
            2
        } else {
            0
        };
        let reach = radius + margin;
        let Some(channel) = forms.iter().find(|f| f.source == Some(self.kind)) else {
            return reach;
        };
        let end = forms
            .iter()
            .find(|f| f.source == Some(FormationKind::Channel))
            .and_then(|b| b.radius)
            .map_or(0, |r| u16::from(r) + 2);
        reach
            .max(u16::from(channel.channel_length()) + end)
            .max(u16::from(channel.width.unwrap_or(0)) / 2 + 5)
    }
}

// Each link targets a single primitive in the same biome. Check graph and
// dimensions once, before the generator samples any plots.
pub(super) fn validate(
    forms: &[Formation],
    plateau: i64,
    surfaces: &BTreeMap<String, SurfaceSettings>,
) -> Result<(), &'static str> {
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
    let find = |kind| forms.iter().find(|f| f.kind == kind);
    for (i, f) in forms.iter().enumerate() {
        if forms[..i].iter().any(|p| p.kind == f.kind) {
            return Err("duplicate formation type");
        }
        if f.surface
            .as_ref()
            .is_some_and(|s| !surfaces.contains_key(s))
        {
            return Err("formation refers to an unknown surface");
        }
        if f.kind != Crater && f.depth.is_some() {
            return Err("only a crater accepts depth");
        }
        let radius = f.radius.unwrap_or(0);
        match (f.kind, f.source) {
            (Crater, None)
                if (6..=64).contains(&radius) && matches!(f.rim_height, Some(2..=96)) =>
            {
                ()
            }
            (Basin, None | Some(Channel))
                if (1..=64).contains(&radius) && f.rim_height.is_none() =>
            {
                ()
            }
            (Channel, Some(Crater | Basin))
                if matches!(f.width, Some(1..=16))
                    && (5..=64).contains(&f.channel_length())
                    && f.radius.is_none()
                    && f.rim_height.is_none() =>
            {
                ()
            }
            _ => return Err("invalid formation type, dimensions or source"),
        }
        if f.kind != Channel && (f.width.is_some() || f.length.is_some()) {
            return Err("only a channel accepts width and length");
        }
        if f.source.is_some() {
            if f.spacing.is_some() {
                return Err("linked formations inherit spacing");
            }
            let mut root = f;
            for _ in 0..forms.len() {
                let Some(source) = root.source else { break };
                root = find(source).ok_or("missing formation source")?;
            }
            if root.source.is_some() {
                return Err("cyclic formation sources");
            }
        } else if !matches!(f.spacing, Some(12..=192)) {
            return Err("independent formations need spacing in 12–192 plots");
        }
    }
    // Leave room for ±2 plots of seeded jitter and the smoothed banks.
    for root in forms.iter().filter(|f| f.source.is_none()) {
        if let Some(depth) = root.depth {
            // Generator 2 has the lower plateau. Reserve room for tiles on
            // the floor or downstream so a channel never has to rise.
            let crest = root.base_elevation(plateau) + i64::from(root.rim_height.unwrap());
            let tiled_outlet = find(Channel).is_some_and(|c| c.source == Some(Crater))
                && forms
                    .iter()
                    .any(|f| f.source.is_some() && f.surface.is_some());
            let min_floor = if root.surface.is_some() || tiled_outlet {
                2
            } else {
                1
            };
            if depth == 0 || crest - i64::from(depth) < min_floor {
                return Err("crater depth must be positive and leave at least one Quad of supporting terrain");
            }
        }
        // A cell with even spacing owns one fewer plot on its positive edge.
        let limit = (root.spacing.unwrap() - 1) / 2 - 2;
        if root.extent(forms) > u16::from(limit) {
            return Err("formation exceeds spacing including its banks");
        }
    }
    Ok(())
}
