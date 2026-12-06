// Weather (docs/weather.md), joined after depth.wgsl (its Params, bindings
// and helpers): how open the sky is over a point from the map's open-sky grid,
// and the light the game's picture shows on settled snow (how much lies: settled.wgsl).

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

// A tree's crown over the map's (x, y): its lowest and highest leaf (per two
// by two cells, where leaves are the top), or x > y where there is none.
fn crown(x: f32, y: f32) -> vec2<f32> {
    let i = floor((x - p.sky_x0) / (2.0 * p.sky_cell));
    let j = floor((y - p.sky_y0) / (2.0 * p.sky_cell));
    let bw = (p.sky_w + 1u) / 2u;
    if (i < 0.0 || j < 0.0 || i >= f32(bw) || j >= f32((p.sky_h + 1u) / 2u)) {
        return vec2(1.0, 0.0);
    }
    let word = sky[(p.sky_w * p.sky_h + 1u) / 2u + u32(j) * bw + u32(i)];
    let lo = bitcast<i32>(word << 16u) >> 16u;
    if (lo == OPEN) {
        return vec2(1.0, 0.0);
    }
    return vec2(f32(lo), f32(bitcast<i32>(word) >> 16u));
}

// The highest point of the map's own surfaces (but trees) anywhere in the
// cell of (x, y); OPEN where there is none.
fn map_top(x: f32, y: f32) -> i32 {
    let i = floor((x - p.sky_x0) / p.sky_cell);
    let j = floor((y - p.sky_y0) / p.sky_cell);
    if (i < 0.0 || j < 0.0 || i >= f32(p.sky_w) || j >= f32(p.sky_h)) {
        return OPEN;
    }
    let bands = ((p.sky_w + 1u) / 2u) * ((p.sky_h + 1u) / 2u);
    let c = u32(j) * p.sky_w + u32(i);
    let word = sky[(p.sky_w * p.sky_h + 1u) / 2u + bands + c / 2u];
    return bitcast<i32>(select(word << 16u, word, (c & 1u) == 1u)) >> 16u;
}

// The highest top (`map_top`) at the map's (x, y) or a unit and a half
// either side: a point on a block's side lies on the cells' boundary when the
// block is on the grid (japan's jump blocks), and the depth put it in the
// cell outside (only ground) or inside by a hair, so its snow and lights
// came and went with the distance and were gone close up.
fn map_top_near(x: f32, y: f32) -> i32 {
    var top = map_top(x, y);
    for (var k = 0; k < 4; k++) {
        let d = select(vec2(0.0, 1.5), vec2(1.5, 0.0), k < 2) * select(-1.0, 1.0, k % 2 == 0);
        top = max(top, map_top(x + d.x, y + d.y));
    }
    return top;
}

// Whether the cover `h` over the map's (x, y) is a tree's leaves (within its crown).
fn leafy(x: f32, y: f32, h: i32) -> bool {
    let band = crown(x, y);
    return band.y >= band.x && f32(h) >= band.x - 2.0 && f32(h) <= band.y + 2.0;
}

// Whether a column whose shelter is `h`, `d` units from a point at height `z`,
// shelters it: its cover is higher above the point than it is far (weather
// falls at up to 45 degrees), 2 units' slack; a raised rim beside a
// platform's top doesn't, a roof over it does.
fn covers(h: i32, z: f32, d: f32) -> bool {
    return h != OPEN && f32(h) - z > 2.0 + d;
}

// How far a point at the map's (x, y), height `z`, is under shelter (x) and
// under a tree's leaves only (y), 0-1, `d` units from where it was asked: the
// cells around it, each sheltered if it or a cell beside it covers the point
// (the solid inside an outer wall reads as open), blended by where the point
// lies between their centres. Cut at a half, the shelter's edge runs as a
// smooth line, not the cells' steps.
fn sheltered(x: f32, y: f32, z: f32, d: f32) -> vec2<f32> {
    let c = p.sky_cell;
    let g = vec2((x - p.sky_x0) / c - 0.5, (y - p.sky_y0) / c - 0.5);
    let g0 = floor(g);
    let f = g - g0;
    // The 4x4 cells around: the two by two whose centres surround the point, and their neighbours.
    var h: array<i32, 16>;
    var leaf: array<bool, 16>;
    for (var k = 0; k < 16; k++) {
        let at = vec2(p.sky_x0 + (g0.x + f32(k % 4) + 0.5) * c, p.sky_y0 + (g0.y + f32(k / 4) + 0.5) * c) - c;
        h[k] = shelter(at.x, at.y);
        leaf[k] = covers(h[k], z, 0.0) && leafy(at.x, at.y, h[k]);
    }
    // Each centre's cell and the four beside it.
    var beside = array<i32, 5>(0, -1, 1, -4, 4);
    var s = vec2(0.0);
    for (var k = 0; k < 4; k++) {
        let at = (1 + k / 2) * 4 + 1 + k % 2;
        var solid = false;
        var leaves = false;
        for (var m = 0; m < 5; m++) {
            let o = beside[m];
            if (covers(h[at + o], z, select(d + c, d, m == 0))) {
                solid = solid || !leaf[at + o];
                leaves = leaves || leaf[at + o];
            }
        }
        let wx = select(1.0 - f.x, f.x, k % 2 == 1);
        let wy = select(1.0 - f.y, f.y, k / 2 == 1);
        s += wx * wy * vec2(select(0.0, 1.0, solid), select(0.0, 1.0, leaves && !solid));
    }
    return s;
}

// How open the sky is over a surface at `w` in the map facing `n` (x: 1 open,
// 0 sheltered) and whether it is in a tree's crown (y 1), read where its edge
// wanders (below). In a crown snow comes through the gaps between the leaves:
// open at its top, less further in (0.4 at its bottom); under it, open 0.4. A
// point is open at or above its column's shelter, read a cell and a half out
// along the surface's facing (a wall goes by the column in front of it, not by
// the roof edge its top meets). Under shelter there or a cell around it, it
// gets none: the solid inside an outer wall has no ceiling over it and reads
// as open, so a floor where it meets the wall would otherwise take a line of
// snow. An open point near cover is softened on the open side only, by eight
// points turned per pixel and frame, so the weather thins out towards cover
// over 24 units plus 0.3 x the cover's height (it falls slanted: a high
// overhang shelters softly, a low roof crisply). A sloped surface may climb
// that far under the cover.
fn open_sky(w: vec3<f32>, n: vec3<f32>, x: i32, y: i32) -> vec2<f32> {
    let band = crown(w.x, w.y);
    if (band.y >= band.x && w.z >= band.x - 4.0 && w.z <= band.y + 4.0 && shelter(w.x, w.y) <= i32(band.y) + 4) {
        return vec2(mix(1.0, 0.4, clamp((band.y - w.z) / max(band.y - band.x, 16.0), 0.0, 1.0)), 1.0);
    }
    // On surfaces facing up, where the shelter is read wanders up to 14 units
    // on world-space noise (48 units across), so snow ends in an uneven line,
    // not a roof's straight edge: in under cover here, short of it there.
    // Walls don't (blobs of sky on a sheltered pillar).
    let wander = (vec2(value_noise(w / 48.0), value_noise(w / 48.0 + 19.0)) - 0.5) * 28.0 * smoothstep(0.5, 0.9, n.z);
    let base = w.xy + n.xy * 1.5 * p.sky_cell + wander;
    let shut = sheltered(base.x, base.y, w.z, length(wander));
    if (shut.x >= 0.5) {
        return vec2(0.0);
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
        let at = base + vec2(cos(a), sin(a)) * reach * u;
        let h = shelter(at.x, at.y);
        // Leaves count as open here: under them is `shut.y`'s.
        if (h == OPEN || w.z >= f32(h) - 2.0 - reach * u * slope || leafy(at.x, at.y, h)) {
            open += 0.125;
        }
    }
    // Eased out over the last bit before the cut, so the line isn't a pixel
    // step; under leaves 0.4 of it.
    return vec2(open * (1.0 - smoothstep(0.3, 0.5, shut.x)) * (1.0 - 0.6 * smoothstep(0.1, 0.6, shut.y)), 0.0);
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
