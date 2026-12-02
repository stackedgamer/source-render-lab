// Whether a Momentum map can show volumetric light or fog: without any, a render turns Strata's volumetrics off, which changes nothing in the picture and saves much of each frame.

use crate::game::map_entities::{read, Entity};
use std::path::Path;

/// False only when the map in `bsp` was read and nothing in it asks for
/// volumetrics; a map that can't be read counts as showing them.
///
/// Volumetrics come from lights and projected textures with volumetric keys
/// (`_volumetricmode`, `volumetric`, `volumetric_density`, ...) and from fog
/// volumes. The quality level the game picked for the player's card costs
/// the same whether a map has any or not: at level 3 on a fast card about
/// half of every game frame (`docs/decisions/0034`).
pub fn map_shows_volumetrics(bsp: &Path) -> bool {
    read(bsp).is_none_or(|e| shows_volumetrics(&e))
}

fn shows_volumetrics(entities: &[Entity]) -> bool {
    let off = |v: &str| matches!(v.trim(), "" | "0" | "0.0" | "0.000000");
    entities.iter().any(|e| {
        e.iter().any(|(k, v)| {
            let (k, v) = (k.to_ascii_lowercase(), v.to_ascii_lowercase());
            (k.contains("volumetric") && !off(&v))
                || (k == "classname"
                    && (v.contains("volumefog") || v.contains("fog_volume") || v.contains("volumetric")))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::map_entities::entities;

    fn shows(text: &str) -> bool {
        shows_volumetrics(&entities(text))
    }

    #[test]
    fn volumetric_keys_and_fog_volumes_count() {
        // A legacy map's baked lights, and a Strata light kept at runtime: none.
        assert!(!shows(r#"{ "classname" "worldspawn" } { "classname" "light" "style" "0" }"#));
        assert!(!shows(r#"{ "classname" "light" "_castentityshadow" "1" "_volumetricmode" "0" }"#));
        assert!(shows(r#"{ "classname" "light_spot" "_volumetricmode" "2" }"#));
        assert!(shows(r#"{ "classname" "env_projectedtexture" "Volumetric" "1" }"#));
        assert!(shows(r#"{ "classname" "light" "volumetric_density" "0.5" }"#));
        assert!(shows(r#"{ "classname" "obb_volumefog" }"#));
        assert!(shows(r#"{ "classname" "fog_volume" }"#));
    }

    #[test]
    fn an_unreadable_map_counts_as_showing_them() {
        assert!(map_shows_volumetrics(Path::new("no such map.bsp")));
    }
}
