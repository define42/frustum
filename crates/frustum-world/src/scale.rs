//! Generation settings shared by native and Wasm worlds. Store scales in
//! hundredths so both evaluate the same coordinates across chunk boundaries.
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

/// Generated routes use the same dimensions on both sides of a biome border.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RoadSettings {
    pub enabled: bool,
    /// Full width of a main road including sidewalks, in studs.
    #[schemars(schema_with = "main_widths")]
    pub main_road_width: u8,
    /// A local street occupies one plot.
    #[schemars(range(min = 8, max = 8))]
    pub local_road_width: u8,
    /// Width of paths from building entrances, in studs.
    #[schemars(schema_with = "path_widths")]
    pub path_width: u8,
    /// Maximum rise between consecutive steps, in Quad layers.
    #[schemars(range(min = 1, max = 3))]
    pub max_step_height: u8,
    pub merge_flat_tiles: bool,
    /// Span short river and lake crossings on full-width main roads.
    pub bridges: bool,
    /// Try a longer zigzag when a mountain climb is too steep.
    pub switchbacks: bool,
    /// Replace suitable main-road junctions with traffic circles.
    pub roundabouts: bool,
    /// Bore through short ridges on full-width main roads.
    pub tunnels: bool,
    /// Place emissive lamps beside the road and inside tunnels.
    pub streetlights: bool,
    /// Place directional and warning signs beside the road.
    pub signs: bool,
}

fn main_widths(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type": "integer", "enum": [8, 16, 24, 32]})
}

fn path_widths(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type": "integer", "enum": [2, 4, 6, 8]})
}

impl Default for RoadSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            main_road_width: 32,
            local_road_width: 8,
            path_width: 4,
            max_step_height: 1,
            merge_flat_tiles: true,
            bridges: true,
            switchbacks: true,
            roundabouts: true,
            tunnels: true,
            streetlights: true,
            signs: true,
        }
    }
}

impl RoadSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        if !matches!(self.main_road_width, 8 | 16 | 24 | 32) || self.local_road_width != 8 {
            return Err("roads require mainRoadWidth of 8, 16, 24 or 32 and localRoadWidth of 8");
        }
        if !matches!(self.path_width, 2 | 4 | 6 | 8) {
            return Err("roads require pathWidth of 2, 4, 6 or 8");
        }
        if !(1..=3).contains(&self.max_step_height) {
            return Err("roads require maxStepHeight of 1..3 Quads");
        }
        Ok(())
    }
}

fn read_roads<'de, D: Deserializer<'de>>(d: D) -> Result<RoadSettings, D::Error> {
    let roads = RoadSettings::deserialize(d)?;
    roads.validate().map_err(serde::de::Error::custom)?;
    Ok(roads)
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
    /// Omitted for authored worlds without generated roads.
    #[serde(
        deserialize_with = "read_roads",
        skip_serializing_if = "RoadSettings::is_default"
    )]
    pub roads: RoadSettings,
}

impl WorldScales {
    /// The starter profile is shared by the viewer, server and MCP.
    pub fn configured() -> Result<Self, String> {
        serde_json::from_str(include_str!("../../../content/world/generation.json"))
            .map_err(|e| format!("Invalid generation.json: {e}"))
    }

    pub(crate) fn is_unit(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn fresh_games_include_road_settings_and_authored_profiles_opt_in() {
        let profile = WorldScales::configured().unwrap();
        assert!(profile.roads.enabled);
        assert_eq!(profile.roads.main_road_width, 32);
        assert_eq!(
            profile.roads,
            RoadSettings {
                enabled: true,
                ..Default::default()
            }
        );
        assert_eq!(
            from_value::<WorldScales>(to_value(profile).unwrap()).unwrap(),
            profile
        );
        let authored: WorldScales = from_value(json!({"biomeScale":0.5})).unwrap();
        assert!(!authored.roads.enabled);
        assert!(to_value(authored).unwrap().get("roads").is_none());
        let narrow: WorldScales = from_value(json!({
            "roads":{"enabled":true, "mainRoadWidth":8, "pathWidth":2, "mergeFlatTiles":false}
        }))
        .unwrap();
        assert_eq!(narrow.roads.main_road_width, 8);
        assert_eq!(narrow.roads.max_step_height, 1);
        assert!(!narrow.roads.merge_flat_tiles);
        for roads in [
            json!({"mainRoadWidth":12}),
            json!({"mainRoadWidth":40}),
            json!({"localRoadWidth":16}),
            json!({"pathWidth":3}),
            json!({"maxStepHeight":0}),
            json!({"maxStepHeight":4}),
            json!({"width":16}),
        ] {
            assert!(from_value::<WorldScales>(json!({"roads":roads})).is_err());
        }
    }
}
