// Weather (docs/weather.md), joined after depth.wgsl (its Params, bindings
// and helpers): how open the sky is over a point from the map's open-sky grid,
// how much snow lies there and the light the game's picture shows on it.

const OPEN: i32 = -32768;

// How high the shelter over the map's (x, y) is; OPEN where the sky is open
// (and off the grid).
fn shelter(x: f32, y: f32) -> i32 {
    let i = floor((x - p.sky_x0) / p.sky_cell);
    let j = floor((y - p.sky_y0) / p.sky_cell);
    if (i < 0.0 || j < 0.0 || i >= f32(p.sky_w) || j >= f32(p.sky_h)) {
        return OPEN;
    }
    let k = u32(j) * p.sky_w + u32(i);
    let word = sky[k / 2u];
    return bitcast<i32>(select(word << 16u, word, (k & 1u) == 1u)) >> 16u;
}

// Whether the column at the map's (x, y), `d` units from a point at height
// `z`, shelters it: its cover is higher above the point than it is far
// (weather falls at up to 45 degrees), 2 units' slack; a raised rim beside a
// platform's top doesn't, a roof over it does.
fn covered(x: f32, y: f32, z: f32, d: f32) -> bool {
    let h = shelter(x, y);
    return h != OPEN && f32(h) - z > 2.0 + d;
}

// How open the sky is over a surface at `w` in the map facing `n` (1 open, 0
// sheltered), read where its edge wanders (below). A point is open at or above its column's shelter, read a cell
// and a half out along the surface's facing (a wall goes by the column in
// front of it, not by the roof edge its top meets). Under shelter there or a
// cell around it, it gets none: the solid inside an outer wall has no ceiling
// over it and reads as open, so a floor where it meets the wall would
// otherwise take a line of snow. An open point near cover is
// softened on the open side only, by eight points turned per pixel and frame,
// so the weather thins out towards cover over 24 units plus 0.3 x the
// cover's height (it falls slanted: a high overhang shelters softly, a low
// roof crisply). A sloped surface may climb that far under the cover.
fn open_sky(w: vec3<f32>, n: vec3<f32>, x: i32, y: i32) -> f32 {
    // On surfaces facing up, where the shelter is read wanders up to 14 units
    // on world-space noise (48 units across), so snow ends in an uneven line,
    // not a roof's straight edge: in under cover here, short of it there.
    // Walls don't (blobs of sky on a sheltered pillar).
    let wander = (vec2(value_noise(w / 48.0), value_noise(w / 48.0 + 19.0)) - 0.5) * 28.0 * smoothstep(0.5, 0.9, n.z);
    let base = w.xy + n.xy * 1.5 * p.sky_cell + wander;
    let c = p.sky_cell;
    let d = length(wander);
    if (covered(base.x, base.y, w.z, d) || covered(base.x + c, base.y, w.z, d + c) || covered(base.x - c, base.y, w.z, d + c)
        || covered(base.x, base.y + c, w.z, d + c) || covered(base.x, base.y - c, w.z, d + c)) {
        return 0.0;
    }
    let slope = sqrt(max(1.0 - n.z * n.z, 0.0)) / max(abs(n.z), 0.2);
    let noise = fract(52.9829189 * fract(0.06711056 * f32(x) + 0.00583715 * f32(y)));
    let turn = (noise + f32(p.frame % 64u) * 0.618034) * 6.2831853;
    // How high the cover around is (four ways, 24 units out) decides how far it reaches.
    var high = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let a = turn + f32(k) * 1.5707963;
        let h = shelter(base.x + cos(a) * 24.0, base.y + sin(a) * 24.0);
        high = max(high, select(clamp(f32(h) - w.z, 0.0, 512.0), 0.0, h == OPEN));
    }
    let reach = 24.0 + 0.3 * high;
    var open = 0.0;
    for (var k = 0u; k < 8u; k++) {
        let a = turn + f32(k) * 2.3999632;
        let u = sqrt((f32(k) + 0.5) / 8.0);
        let dir = vec2(cos(a), sin(a));
        let r = reach * u;
        let h = shelter(base.x + dir.x * r, base.y + dir.y * r);
        if (h == OPEN || w.z >= f32(h) - 2.0 - r * slope) {
            open += 0.125;
        }
    }
    return open;
}

fn hash3(c: vec3<i32>) -> f32 {
    var h = (bitcast<u32>(c.x) * 73856093u) ^ (bitcast<u32>(c.y) * 19349663u) ^ (bitcast<u32>(c.z) * 83492791u);
    h = h * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return f32(h >> 8u) / 16777216.0;
}

// Smooth value noise in the map's space, 0-1.
fn value_noise(q: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(q));
    let f = q - floor(q);
    let u = f * f * (3.0 - 2.0 * f);
    var v = 0.0;
    for (var k = 0u; k < 8u; k++) {
        let o = vec3<i32>(i32(k & 1u), i32((k >> 1u) & 1u), i32(k >> 2u));
        let w = mix(1.0 - u, u, vec3<f32>(o));
        v += w.x * w.y * w.z * hash3(i + o);
    }
    return v;
}

fn fbm(q: vec3<f32>) -> f32 {
    return value_noise(q) * 0.55 + value_noise(q * 2.03 + 17.0) * 0.3 + value_noise(q * 4.1 + 31.0) * 0.15;
}

// How much snow covers a surface at `w` facing `n` under `open` sky: on ones
// facing up (from 0.5 to 0.8 of their up part), in patches by noise at two
// scales (72 and 10 units) whose threshold falls as the amount rises, flatter
// surfaces filling first. Towards cover the threshold rises, so the snow
// breaks into thinner patches before it ends, as drifts do, rather than
// fading evenly into a grey band.
fn snow_cover(w: vec3<f32>, n: vec3<f32>, open: f32) -> f32 {
    let up = smoothstep(0.5, 0.8, n.z);
    if (p.snow <= 0.0 || up * open <= 0.0) {
        return 0.0;
    }
    let v = (fbm(w / 72.0) * 0.7 + fbm(w / 10.0) * 0.3) * 0.8 + up * 0.2;
    let edge = 1.05 - p.snow * 0.95 + (1.0 - open) * 0.35;
    return up * smoothstep(0.0, 0.4, open) * smoothstep(edge - 0.06, edge + 0.06, v);
}

// The presented frame's brightness at a pixel (linear).
fn brightness(q: vec2<i32>) -> f32 {
    return dot(frame_linear(q), LUMA);
}

// Where `follow` keeps the scene's brightness: after the weather's points.
fn scene_light_at() -> u32 {
    return p.weather_base + half_size().x * half_size().y;
}

// The light the game's own picture shows around a half-resolution point: its
// brightness over 8x8 pixels, as if the surfaces there were a mid grey
// (0.3, linear), so the game's shadows and shading carry into the snow; by
// brightness alone, as a ratio per channel tints the snow. Only pixels at
// about the point's distance count, so a dark room beyond a doorway or under
// a ledge doesn't grey the snow at its edge. A dark material (a black
// platform) would make dark snow: at least most of the scene's brightness
// counts (0.8). At most what keeps the snow at white.
fn snow_light(x: i32, y: i32, z: f32) -> f32 {
    var sum = 0.0;
    var count = 0.0;
    for (var k = 0; k < 16; k++) {
        let q = vec2(x + k % 4 - 2, y + k / 4 - 2);
        if (abs(view_pos(q.x, q.y).z - z) < 0.1 * z) {
            sum += brightness(vec2(2 * q.x + 1, 2 * q.y + 1));
            count += 1.0;
        }
    }
    let least = 0.8 * look[scene_light_at()].x;
    return min(max(sum / max(count, 1.0), least) / 0.3, 1.0 / 0.86);
}
