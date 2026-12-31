//! A particle rule describes a source and the visible lifetime of its sprites.
//! Validate compiled packs as well as drafts before handing rules to the GPU.
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ParticleShape {
    Dot,
    Mist,
    Flake,
    Streak,
    Leaf,
    Glow,
    Ring,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ParticleSource {
    Atmosphere,
    Terrain,
    Water,
    Vegetation,
    Brick,
    Surface,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ParticleTime {
    #[default]
    Always,
    Day,
    Night,
}

// Fixed point keeps equality, packing and JSON round trips deterministic.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, JsonSchema)]
#[schemars(transparent)]
pub struct ParticleValue(#[schemars(with = "f64")] i32);

impl Serialize for ParticleValue {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if s.is_human_readable() {
            s.serialize_f64(f64::from(self.0) / 10000.)
        } else {
            s.serialize_i32(self.0)
        }
    }
}

impl<'de> Deserialize<'de> for ParticleValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        if !d.is_human_readable() {
            return i32::deserialize(d).map(Self);
        }
        let x = f64::deserialize(d)?;
        let units = (x * 10000.).round();
        if !(-64.0..=64.0).contains(&x) || units / 10000. != x {
            return Err(serde::de::Error::custom(
                "expected a particle value with at most four decimals in -64..64",
            ));
        }
        Ok(Self(units as i32))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Particle {
    /// Defaults to atmosphere in world.particles or the deck on a named surface.
    pub source: Option<ParticleSource>,
    /// Required for vegetation. Match one of the biome's vegetation templates.
    pub template: Option<String>,
    /// Required for brick sources. Match the rendered ID, including rotation.
    #[schemars(regex(pattern = "^0[xX][0-9a-fA-F]{16}$"))]
    pub brick_id: Option<String>,
    pub shape: ParticleShape,
    /// sRGB in #RRGGBB form.
    #[schemars(regex(pattern = "^#[0-9a-fA-F]{6}$"))]
    pub color: String,
    /// Probability of activating each candidate source.
    #[serde(default = "one")]
    #[schemars(with = "f64", range(min = 0., max = 1.))]
    pub density: ParticleValue,
    /// Simultaneous sprites at one source.
    #[serde(default = "count")]
    #[schemars(range(min = 1, max = 16))]
    pub count: u8,
    /// Initial radius in studs.
    #[schemars(with = "f64", range(min = 0.01, max = 4.))]
    pub size: ParticleValue,
    /// End radius divided by initial radius.
    #[serde(default = "one")]
    #[schemars(with = "f64", range(min = 0., max = 8.))]
    pub growth: ParticleValue,
    /// X, Y, Z in studs per second.
    #[serde(default)]
    #[schemars(with = "[f64; 3]", inner(range(min = -64., max = 64.)))]
    pub velocity: [ParticleValue; 3],
    /// Maximum sideways sway in studs.
    #[serde(default)]
    #[schemars(with = "f64", range(min = 0., max = 8.))]
    pub wind: ParticleValue,
    /// Horizontal spawn radius in studs.
    #[serde(default)]
    #[schemars(with = "f64", range(min = 0., max = 8.))]
    pub spread: ParticleValue,
    /// Height adjustment in studs.
    #[serde(default)]
    #[schemars(with = "f64", range(min = -64., max = 64.))]
    pub offset: ParticleValue,
    /// Seconds from birth to expiry.
    #[schemars(with = "f64", range(min = 0.1, max = 30.))]
    pub lifetime: ParticleValue,
    #[serde(default = "one")]
    #[schemars(with = "f64", range(min = 0., max = 1.))]
    pub opacity: ParticleValue,
    #[serde(default)]
    pub emissive: bool,
    #[serde(default)]
    pub time: ParticleTime,
}

fn one() -> ParticleValue {
    ParticleValue(10000)
}

fn count() -> u8 {
    6
}

pub(super) fn validate(particles: &[Particle], surface: bool) -> Result<(), &'static str> {
    use ParticleSource::*;
    if particles.len() > 4 {
        return Err("at most four particle rules per biome or surface");
    }
    for p in particles {
        if p.color.len() != 7
            || !p.color.starts_with('#')
            || !p.color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        {
            return Err("expected particle color #RRGGBB");
        }
        if !(1..=16).contains(&p.count)
            || !(0..=10000).contains(&p.density.0)
            || !(0..=10000).contains(&p.opacity.0)
            || !(100..=40000).contains(&p.size.0)
            || !(1000..=300000).contains(&p.lifetime.0)
            || [p.growth, p.wind, p.spread]
                .iter()
                .any(|n| !(0..=80000).contains(&n.0))
            || p.velocity
                .iter()
                .chain([&p.offset])
                .any(|n| n.0.unsigned_abs() > 640000)
        {
            return Err("particle parameters outside supported ranges");
        }
        let source = p
            .source
            .unwrap_or(if surface { Surface } else { Atmosphere });
        if (source == Surface) != surface
            || (source == Brick) != p.brick_id.is_some()
            || (source == Vegetation) != p.template.is_some()
        {
            return Err("particle source does not match location, template or brickId");
        }
        if let Some(hex) = &p.brick_id {
            hex.parse::<frustum_brick::id::BrickId>()
                .map_err(|_| "invalid particle brickId")?
                .brick()
                .map_err(|_| "invalid particle brickId")?;
        }
    }
    Ok(())
}
