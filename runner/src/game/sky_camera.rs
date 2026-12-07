// The map's 3D skybox, for haze and settled snow on its scenery: the sky_camera entity in the BSP's entity lump (its scale).

use crate::game::map_entities::{key, read, Entity};
use std::path::Path;

/// The scale of the map in `bsp`'s 3D skybox, as the layer takes it
/// (`SRL_CAPTURE_SKYBOX`). None if the map has no sky_camera.
pub fn map_skybox_scale(bsp: &Path) -> Option<f64> {
    read(bsp)?.iter().find(|e| key(e, "classname") == Some("sky_camera")).map(scale)
}

/// Source's default 16: the skybox is the world at 1/16.
fn scale(e: &Entity) -> f64 {
    key(e, "scale").and_then(|v| v.trim().parse::<f64>().ok()).filter(|s| *s >= 1.0).unwrap_or(16.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::map_entities::entities;

    #[test]
    fn reads_the_scale() {
        let e = entities(r#"{ "classname" "sky_camera" "origin" "-1200 300 -8000" "scale" "32" }"#);
        assert_eq!(scale(&e[0]), 32.0);
        let e = entities(r#"{ "classname" "sky_camera" "origin" "0 0 100" }"#);
        assert_eq!(scale(&e[0]), 16.0);
        let e = entities(r#"{ "classname" "sky_camera" "scale" "0" }"#);
        assert_eq!(scale(&e[0]), 16.0);
    }
}
