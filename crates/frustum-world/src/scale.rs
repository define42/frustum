//! World-space multipliers. Store hundredths so native and Wasm evaluate
//! the same coordinates, including negative plots and chunk boundaries.
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Eq, PartialEq, JsonSchema)]
#[schemars(transparent)]
pub struct Scale(#[schemars(with = "f64", range(min = 0.5, max = 2.0))] u16);

impl Default for Scale {
    fn default() -> Self {
        Self(100)
    }
}

impl Scale {
    pub fn percent(self) -> u16 {
        self.0
    }

    pub(crate) fn length(self, n: impl Into<i64>) -> i64 {
        (n.into() * i64::from(self.0) + 50) / 100
    }
}

impl Serialize for Scale {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(f64::from(self.0) / 100.)
    }
}

impl<'de> Deserialize<'de> for Scale {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = f64::deserialize(d)?;
        let percent = (v * 100.).round();
        if !(0.5..=2.).contains(&v) || percent / 100. != v {
            return Err(serde::de::Error::custom(
                "scale must be 0.50–2.00 in steps of 0.01",
            ));
        }
        Ok(Self(percent as u16))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct WorldScales {
    /// Horizontal size of climate regions and their transition bands.
    pub biome_scale: Scale,
    /// Horizontal size of oceans, lakes and rivers.
    pub water_scale: Scale,
    /// Footprint and spacing of terrain formations. Heights stay in Quad layers.
    pub formation_scale: Scale,
}

impl WorldScales {
    /// The starter profile is shared by the viewer, server and MCP.
    pub fn configured() -> Result<Self, String> {
        serde_json::from_str(include_str!("../../../examples/world/generation.json"))
            .map_err(|e| format!("Invalid generation.json: {e}"))
    }

    pub(crate) fn is_unit(&self) -> bool {
        *self == Self::default()
    }
}
