// Settled snow (docs/weather.md), joined after weather.wgsl: how much lies on each full-resolution pixel, from the map's top surfaces (the open-sky file's planes) and the pixel's place in the map.

// The snow's patches at `w` in the map: noise at two scales (72 and 10
// units); in a tree's crown (`leaf` 1) clumps of the small rather than the large.
fn snow_noise(w: vec3<f32>, leaf: f32) -> f32 {
    let small = mix(0.3, 0.8, leaf);
    return fbm(w / 72.0) * (1.0 - small) + fbm(w / 10.0) * small;
}

// How much snow covers a surface with the patches' `noise` under `open` sky,
// `n` its facing there and `slope` the facing over 24 units around: on ones
// facing up (from 0.5 to 0.8 of the slope's up part), in patches whose
// threshold falls as the amount rises; in a crown on anything not facing down
// (the facing read off leaf cards is rough). A steeper slope takes fewer
// patches, whole ones, not a thinner layer (a see-through sheet shifted as the
// camera neared); by the slope's facing, so a rock's triangles don't cut its
// snow into their shapes. The facing there only keeps walls and a block's
// sides bare. Towards cover the threshold rises, so the snow breaks into
// thinner patches before it ends, as drifts do, rather than fading evenly
// into a grey band.
fn snow_amount(noise: f32, n: vec3<f32>, slope: vec3<f32>, open: f32, leaf: f32) -> f32 {
    let up = max(smoothstep(0.5, 0.8, slope.z), leaf * smoothstep(-0.2, 0.6, slope.z));
    if (up * open <= 0.0 || n.z < mix(0.3, -0.2, leaf)) {
        return 0.0;
    }
    let v = noise * 0.8 + up * 0.2 - (1.0 - up) * 0.5;
    let edge = 1.05 - p.snow * 0.95 + (1.0 - open) * 0.35;
    return smoothstep(0.0, 0.4, open) * smoothstep(edge - 0.06, edge + 0.06, v);
}

// A full-resolution pixel's place, from the camera, in game units.
fn pixel_view(q: vec2<i32>) -> vec3<f32> {
    let c = clamp(q, vec2(0), vec2(i32(p.width) - 1, i32(p.height) - 1));
    return pixel_ray(vec2<f32>(c)) * pixel_distance(c);
}

// How open the sky is over a full-resolution pixel at distance `z` and
// whether it is in a crown: the 3x3 points around (`look_at`'s), the ones at
// its own distance counting most, so the sky's edge runs smooth across them.
fn weather_near(q: vec2<i32>, z: f32) -> vec2<f32> {
    let hs = vec2<i32>(half_size());
    let b = min(q / 2, hs - 1);
    let at = vec2<f32>(q) * 0.5;
    var sum = vec2(0.0);
    var weight = 0.0;
    for (var k = 0; k < 9; k++) {
        let o = clamp(b + vec2(k % 3 - 1, k / 3 - 1), vec2(0), hs - 1);
        let near = max(vec2(1.0) - abs(at - vec2<f32>(o)), vec2(0.0));
        let qi = u32(o.y) * u32(hs.x) + u32(o.x);
        let rel = abs(look[pixels_base() + qi].x - z) / max(z, 1.0) / 0.03;
        let w = (near.x * near.y + 1e-4) / (1.0 + rel * rel * rel * rel);
        sum += look[p.weather_base + qi].xy * w;
        weight += w;
    }
    return sum / max(weight, 1e-12);
}

// How deep the snow lies, in units: a surface this far under a snowy one
// beside it is buried (a bevel round a block's top), and the snow's edge over
// an upright face hangs down unevenly up to about this far.
const SNOW_DEPTH: f32 = 4.0;
// How high snow drifts up an upright face from the snowy ground at its foot, at most.
const DRIFT: f32 = 14.0;
// How much sparser the snow's clumps on leaves are than its patches on the ground (in the noise's range).
const LEAF_SPARSE: f32 = 0.27;

// The top surface of cell (i, j) (the open-sky file's planes): its height at
// the map's (x, y), carried along its slope (y, z: rise per unit along x and
// y); w 0 where the cell has none.
fn plane_at(i: i32, j: i32, x: f32, y: f32) -> vec4<f32> {
    if (i < 0 || j < 0 || i >= i32(p.sky_w) || j >= i32(p.sky_h)) {
        return vec4(0.0);
    }
    let half = (p.sky_w * p.sky_h + 1u) / 2u;
    let bands = ((p.sky_w + 1u) / 2u) * ((p.sky_h + 1u) / 2u);
    let word = sky[2u * half + bands + u32(j) * p.sky_w + u32(i)];
    let h = bitcast<i32>(word << 16u) >> 16u;
    if (h == OPEN) {
        return vec4(0.0);
    }
    let g = vec2(f32(bitcast<i32>(word << 8u) >> 24u), f32(bitcast<i32>(word) >> 24u)) / 64.0;
    let centre = vec2(p.sky_x0 + (f32(i) + 0.5) * p.sky_cell, p.sky_y0 + (f32(j) + 0.5) * p.sky_cell);
    return vec4(f32(h) * 0.5 + dot(g, vec2(x, y) - centre), g, 1.0);
}

// The settled snow on full-resolution pixel `q`, from the map's own shape, so
// it doesn't change as the camera moves (read from the screen's depth, a
// block's top far away or a slope gained snow as the camera neared). The
// pixel's place in the map against the top surfaces of its cell and the eight
// A pixel's point of the 3D skybox's scenery, in its miniature's units from
// its camera (x right, y up, z ahead), and its distance (0: not scenery).
fn scenery_point(q: vec2<i32>) -> vec4<f32> {
    let c = clamp(q, vec2(0), vec2(i32(p.width) - 1, i32(p.height) - 1));
    let s = scenery(pixel_distance(c));
    return vec4(pixel_ray(vec2<f32>(c)) * s, s);
}

// The step from `c` toward its neighbour on one axis: the side `a` (+1) or
// `b` (-1) nearer in distance, so an edge doesn't bend the facing.
fn scenery_step(c: vec4<f32>, a: vec4<f32>, b: vec4<f32>) -> vec3<f32> {
    let ga = select(1e9, abs(a.w - c.w), a.w > 0.0);
    let gb = select(1e9, abs(b.w - c.w), b.w > 0.0);
    if (min(ga, gb) > 0.1 * c.w) {
        return vec3(0.0);
    }
    return select(c.xyz - b.xyz, a.xyz - c.xyz, ga <= gb);
}

// Settled snow on the 3D skybox's scenery (distance `s`, 0: none). Its
// miniature has no open-sky grid, but seen this far off its facing alone
// tells a top from a wall: from its distances at the pixels around, snow on
// what faces up, in patches at the miniature's own scale (so they read as
// the world's from afar and don't sparkle), at the snow's amount. The
// patches' place: the skybox camera's (the sky_camera's origin, a constant
// the noise doesn't need, plus the eye over the scale) and the point's.
fn scenery_snow(q: vec2<i32>, s: f32, ax: Axes) -> f32 {
    if (s <= 0.0 || p.skybox_scale <= 0.0) {
        return 0.0;
    }
    let c = scenery_point(q);
    let dx = scenery_step(c, scenery_point(q + vec2(1, 0)), scenery_point(q - vec2(1, 0)));
    let dy = scenery_step(c, scenery_point(q - vec2(0, 1)), scenery_point(q + vec2(0, 1)));
    if (dot(dx, dx) == 0.0 || dot(dy, dy) == 0.0) {
        return 0.0;
    }
    var n = normalize(cross(dx, dy));
    if (dot(n, c.xyz) > 0.0) {
        n = -n;
    }
    let up = ax.right * n.x + ax.up * n.y + ax.forward * n.z;
    let eye = vec3(p.eye_x, p.eye_y, p.eye_z) / p.skybox_scale;
    let w = eye + ax.right * c.x + ax.up * c.y + ax.forward * c.z;
    return snow_amount(snow_noise(w, 0.0), up, up, 1.0, 0.0);
}

// around (each carried along its slope, so edges follow the map, not the
// cells): on a surface facing up, covered within the snow's depth under one
// and up to half a unit over, faded over a unit and a half (or a pixel), in
// that surface's patches by its facing; whichever counts most. An upright face
// (by the depth's facing, which tells a wall from a floor well, a slope from a
// flat badly) takes the snow's edge hanging over from a top above it and a
// drift up from the snowy ground at its foot, both breaking up unevenly on
// world-space noise, never a solid band. Never on a player (`in_player`).
// Only what is on the map: a point
// more than a unit and a half over the highest thing in its cell is a player
// or another model standing in the air, which takes none. In a tree's crown,
// the leaves in its upper part (by how far under the leaves' top they are).
fn pixel_snow(q: vec2<i32>, ax: Axes) -> f32 {
    let z = pixel_distance(q);
    if (z > SKY) {
        return scenery_snow(q, scenery(z), ax);
    }
    let c = pixel_view(q);
    let at = vec3(p.eye_x, p.eye_y, p.eye_z) + ax.right * c.x + ax.up * c.y + ax.forward * c.z;
    if (in_player(at)) {
        return 0.0;
    }
    let near = weather_near(q, z);
    if (near.x <= 0.0) {
        return 0.0;
    }
    let unit = 2.0 * p.tan_x * z / f32(p.width);
    let soft = max(1.5, unit);
    // The facing costs depth reads: worked out only where snow can lie.
    let facing_reach = clamp(i32(round(3.0 / unit)), 1, 8);
    var cover = 0.0;
    let top = map_top_near(at.x, at.y);
    let on_map = top != OPEN && at.z <= f32(top) + soft;
    if (on_map) {
        let cell = p.sky_cell;
        let i = i32(floor((at.x - p.sky_x0) / cell));
        let j = i32(floor((at.y - p.sky_y0) / cell));
        var planes: array<vec4<f32>, 9>;
        // The facing of the surfaces at about the point's height, together:
        // a rock's triangles don't cut its patches into their shapes.
        var g = vec2(0.0);
        var gw = 0.0;
        // Only a surface this far under to this far over the point can give
        // it snow (buried, a lip, a drift); with none near, the noise and the
        // facing below aren't worked out.
        let below = -SNOW_DEPTH - max(soft, 0.5);
        let above = max(0.5 + soft, DRIFT);
        var any = false;
        for (var k = 0; k < 9; k++) {
            planes[k] = plane_at(i + k % 3 - 1, j + k / 3 - 1, at.x, at.y);
            let dz = at.z - planes[k].x;
            let w = planes[k].w * (1.0 - smoothstep(SNOW_DEPTH, SNOW_DEPTH + 4.0, abs(dz)));
            g += planes[k].yz * w;
            gw += w;
            any = any || (planes[k].w != 0.0 && dz > below && dz < above);
        }
        if (any) {
            let n = world_facing(pixel_facing(q, c, facing_reach), ax);
            // How much an upright face's lip and drift count against lying snow.
            let upright = 1.0 - smoothstep(0.25, 0.55, n.z);
            let together = normalize(vec3(-g / max(gw, 1e-6), 1.0));
            let noise = snow_noise(at, 0.0);
            // Uneven edges on upright faces: fine noise, and how high drifts
            // reach here (not needed on a face up).
            var rough = 0.0;
            var reach = 0.0;
            if (upright > 0.0) {
                rough = fbm(at / 5.0);
                reach = DRIFT * smoothstep(0.3, 0.7, fbm(at / 48.0 + 5.0));
            }
            var fleck = -1.0;
            var lie = 0.0;
            var hang = 0.0;
            for (var k = 0; k < 9; k++) {
                let dz = at.z - planes[k].x;
                if (planes[k].w == 0.0 || dz <= below || dz >= above) {
                    continue;
                }
                var up = normalize(vec3(-planes[k].yz, 1.0));
                up = normalize(mix(up, together, smoothstep(0.9, 0.98, dot(up, together))));
                let amount = snow_amount(noise, up, up, near.x, 0.0);
                if (amount <= 0.0) {
                    continue;
                }
                let over = 1.0 - smoothstep(0.5, 0.5 + soft, dz);
                lie = max(lie, amount * over * smoothstep(-SNOW_DEPTH - soft, -SNOW_DEPTH, dz));
                if (upright > 0.0) {
                    // Hanging over an upright face from the top above it: 0.5 to 4 units, uneven.
                    let lip = SNOW_DEPTH * (0.1 + 0.9 * smoothstep(0.25, 0.75, rough));
                    hang = max(hang, amount * over * smoothstep(-lip - 0.5, -lip + 0.5, dz));
                    // Drifted up from the ground at its foot: thinning out into flecks with height.
                    let f = dz / max(reach, 1.0);
                    if (dz > 0.0 && f < 1.0) {
                        if (fleck < 0.0) {
                            fleck = fbm(at / 3.0 + 11.0);
                        }
                        hang = max(hang, amount * smoothstep(f * 0.9 - 0.08, f * 0.9 + 0.08, fleck) * (1.0 - f));
                    }
                }
            }
            cover = mix(lie, hang, upright);
        }
    }
    // A crown: snow on its leaves not facing down, in fewer clumps further in
    // (as if half as open at its bottom: a bush under a tree shares the
    // tree's crown and takes some), never a thinner, see-through layer. Only
    // leaves: in the air (a wall, a fence or a beam in the crown's columns
    // took it in blocks) and broken up in depth (a trunk or a player there
    // is smooth).
    let band = crown(at.x, at.y);
    if (!on_map && in_crown(band, at.z)) {
        let leafy = foliage(q, z, unit);
        if (leafy <= 0.0) {
            return cover;
        }
        let deep = mix(1.0, 0.5, smoothstep(0.0, 1.0, (band.y - at.z) / max(band.y - band.x, 16.0)));
        let up = vec3(0.0, 0.0, 1.0);
        // Fewer clumps than on the ground (each leaf's facing used to leave about half bare): green between them.
        let leaves = snow_amount(snow_noise(at, 1.0) - LEAF_SPARSE, up, up, near.x * deep, 1.0);
        // Seen from under the crown its leaves' undersides show, which take
        // none. By the view's slope, not each leaf's facing: read off cards
        // full of gaps that was noise pixel to pixel, and the snow on a bush
        // speckled and swapped as the view moved.
        let from_below = smoothstep(0.1, 0.6, normalize(at - vec3(p.eye_x, p.eye_y, p.eye_z)).z);
        cover = max(cover, leafy * (1.0 - from_below) * leaves);
    }
    return cover;
}

// Whether a point at height `z` is in a crown's band (`crown`: its lowest and highest leaf).
fn in_crown(band: vec2<f32>, z: f32) -> bool {
    return band.y >= band.x && z >= band.x - 4.0 && z <= band.y + 4.0;
}

// A player's room: an upright cylinder around where each stands, 60 units
// across (a crouch-jump's knees and held gun reach well past the game's
// 32-unit box), from just over the feet to over the head standing. Leaves in a crown and the snow's
// drifts up upright faces can't tell a player's limbs from the map's.
const PLAYER_RADIUS: f32 = 30.0;
const PLAYER_HEIGHT: f32 = 76.0;

// Whether the point `at` is on a player (the clock's, `look` at
// `players_base`) rather than the ground under them: more than a unit over
// the feet and over the top surface there, so the snow they stand in (or on
// a slope or ledge beside them) stays.
fn in_player(at: vec3<f32>) -> bool {
    if (p.players_base == 0u) {
        return false;
    }
    let n = min(u32(look[p.players_base].x), 64u);
    for (var k = 0u; k < n; k++) {
        let feet = look[p.players_base + 1u + k].xyz;
        let d = at - feet;
        if (dot(d.xy, d.xy) < PLAYER_RADIUS * PLAYER_RADIUS && d.z > 1.0 && d.z < PLAYER_HEIGHT) {
            // The top surface there, or a unit and a half either side: a
            // block's side on the cells' boundary read the ground outside
            // and counted as the player beside it (`map_top_near`).
            var ground = -1.0e9;
            for (var m = 0; m < 5; m++) {
                let d = select(select(vec2(0.0, 1.5), vec2(1.5, 0.0), m < 3) * select(-1.0, 1.0, m % 2 == 0), vec2(0.0), m == 0);
                let g = plane_at(i32(floor((at.x + d.x - p.sky_x0) / p.sky_cell)), i32(floor((at.y + d.y - p.sky_y0) / p.sky_cell)), at.x, at.y);
                if (g.w != 0.0) {
                    ground = max(ground, g.x);
                }
            }
            return at.z > ground + 1.5;
        }
    }
    return false;
}

// How much full-resolution pixel `q` (at distance `z`, `unit` across) looks
// like foliage, 0-1: of eight lines through it (four directions, the pixels 3
// and 6 units either side), how many don't lie on one surface with it (1 /
// distance runs straight across a flat face on screen; leaf cards break it
// with gaps and edges). A share, not a yes or no: one radius's few lines
// flipped as the camera moved, gaps lining up or not, and snow and lights
// in crowns and on a lattice blinked frame to frame.
fn foliage(q: vec2<i32>, z: f32, unit: f32) -> f32 {
    var lines = array(vec2(1, 0), vec2(0, 1), vec2(1, 1), vec2(1, -1));
    var broken = 0.0;
    for (var s = 1; s <= 2; s++) {
        let r = clamp(i32(round(3.0 * f32(s) / unit)), 2 * s, 12 * s);
        for (var k = 0; k < 4; k++) {
            let a = pixel_distance(q + lines[k] * r);
            let b = pixel_distance(q - lines[k] * r);
            if (a > SKY || b > SKY || abs(2.0 / (1.0 / a + 1.0 / b) - z) > max(1.0, 0.004 * z)) {
                broken += 1.0;
            }
        }
    }
    return smoothstep(0.25, 0.625, broken / 8.0);
}

// A facing from the camera's axes into the map's.
fn world_facing(n: vec3<f32>, ax: Axes) -> vec3<f32> {
    return ax.right * n.x + ax.up * n.y + ax.forward * n.z;
}

// The facing at full-resolution pixel `q` (at `c`) from the pixels `k` away,
// on each axis from a side whose surface runs flat to it (the pixel halfway
// lies on the line: not across a block's edge, where a little of the side
// beyond tilted a top's facing near its far edge and thinned its snow), the
// nearer in depth if both; failing both, from the pixels beside; toward the camera.
fn pixel_facing(q: vec2<i32>, c: vec3<f32>, k: i32) -> vec3<f32> {
    var d: array<vec3<f32>, 2>;
    for (var a = 0; a < 2; a++) {
        let step = select(vec2(0, 1), vec2(1, 0), a == 0);
        let last = select(i32(p.height) - 1, i32(p.width) - 1, a == 0);
        var best = vec3(0.0);
        var found = false;
        for (var side = -1; side <= 1; side += 2) {
            let far = q[a] + side * k;
            if (far < 0 || far > last) {
                continue;
            }
            let e = (pixel_view(q + side * k * step) - c) * f32(side);
            let mid = (pixel_view(q + side * (k / 2) * step) - c) * f32(side);
            let flat = k < 2 || length(mid - e * (f32(k / 2) / f32(k))) < 0.1 * length(e);
            if (flat && (!found || abs(e.z) < abs(best.z))) {
                best = e;
                found = true;
            }
        }
        if (!found) {
            let lo = c - pixel_view(q - step);
            let hi = pixel_view(q + step) - c;
            best = select(lo, hi, q[a] == 0 || (q[a] < last && abs(hi.z) < abs(lo.z)));
        }
        d[a] = best;
    }
    var n = normalize(cross(d[0], d[1]));
    if (dot(n, c) > 0.0) {
        n = -n;
    }
    return n;
}

// Per point the settled snow on its 2x2 pixels (top left, top right, bottom
// left, bottom right), after `look_at`: at full resolution, so its edges are
// as fine as the picture's (nv12.wgsl `snow_over` blends them over the game's
// own antialiased edges). On a video frame's first blended frame worked out
// whole and kept (`p.snow_pass` 1), on its others carried from that (2).
@compute @workgroup_size(8, 8)
fn snow_pixels(@builtin(global_invocation_id) id: vec3<u32>) {
    let hs = half_size();
    if (p.weather_base == 0u || id.x >= hs.x || id.y >= hs.y) {
        return;
    }
    let i = id.y * hs.x + id.x;
    var cover = vec4(0.0);
    if (p.snow > 0.0) {
        let ax = camera_axes();
        var carried = vec4(-1.0);
        if (p.snow_pass == 2u) {
            carried = kept_snow(id.xy, ax);
        }
        for (var k = 0; k < 4; k++) {
            cover[k] = carried[k];
            if (cover[k] < 0.0) {
                cover[k] = pixel_snow(vec2(2 * i32(id.x) + k % 2, 2 * i32(id.y) + k / 2), ax);
            }
        }
    }
    look[snow_pixels_base() + i] = cover;
    if (p.lights > 0.0) {
        let ax = camera_axes();
        var decor = vec4(0.0);
        for (var k = 0; k < 4; k++) {
            decor[k] = pixel_decor(vec2(2 * i32(id.x) + k % 2, 2 * i32(id.y) + k / 2), ax);
        }
        look[p.decor_base + i] = decor;
    }
    if (p.snow_pass == 1u) {
        let n = hs.x * hs.y;
        look[p.snow_keep + 4u + i] = cover;
        look[p.snow_keep + 4u + n + i] = look[pixels_base() + i];
    }
}

// The kept frame's snow (`snow_pixels`) on point `b`'s 2x2 pixels: each where
// its place in the map was seen there, read between the four kept pixels
// around it, which lie on one surface with it (their distances blended give
// its own, none far off) and show no sharp edge in the snow; below 0 where
// not (an edge in the snow or the picture, something come out from behind
// another, the picture's edge, a camera the clock didn't tell), to be worked
// out whole. Players move: never on one. The kept pixels the four need lie
// in the 4x4 around where the first lands (the camera moves little in a
// shutter), read once, two points by two.
fn kept_snow(b: vec2<u32>, ax: Axes) -> vec4<f32> {
    var out = vec4(-1.0);
    let cam = p.snow_keep;
    let t = look[cam + 3u];
    if (t.z == 0.0) {
        return out;
    }
    let r0 = look[cam];
    let r1 = look[cam + 1u];
    let r2 = look[cam + 2u];
    let hs = vec2<i32>(half_size());
    let n = u32(hs.x * hs.y);
    let dist = look[pixels_base() + u32(b.y) * u32(hs.x) + u32(b.x)];
    var spot: array<vec3<f32>, 4>;
    for (var k = 0; k < 4; k++) {
        let q = vec2(2 * i32(b.x) + k % 2, 2 * i32(b.y) + k / 2);
        let z = dist[k];
        if (z > SKY) {
            // The 3D skybox's scenery is worked out afresh (cheap), the sky takes none.
            if (scenery(z) == 0.0) {
                out[k] = 0.0;
            }
            continue;
        }
        let c = pixel_ray(vec2<f32>(q)) * z;
        let at = vec3(p.eye_x, p.eye_y, p.eye_z) + ax.right * c.x + ax.up * c.y + ax.forward * c.z;
        if (in_player(at)) {
            out[k] = 0.0;
            continue;
        }
        let rel = at - vec3(r0.w, r1.w, r2.w);
        let zk = dot(rel, r2.xyz);
        if (zk < 8.0) {
            continue;
        }
        let sx = dot(rel, r0.xyz) / (zk * t.x);
        let sy = dot(rel, r1.xyz) / (zk * t.y);
        spot[k] = vec3((sx + 1.0) * 0.5 * f32(p.width) - 0.5, (1.0 - sy) * 0.5 * f32(p.height) - 0.5, zk);
    }
    // The 2x2 kept points from where the first pixel lands (else the first one that does).
    var first = -1;
    for (var k = 3; k >= 0; k--) {
        if (out[k] < 0.0 && spot[k].z >= 8.0) {
            first = k;
        }
    }
    if (first < 0) {
        return out;
    }
    let corner = vec2<i32>(floor(spot[first].xy * 0.5));
    var kz: array<vec4<f32>, 4>;
    var kc: array<vec4<f32>, 4>;
    for (var m = 0; m < 4; m++) {
        let o = corner + vec2(m % 2, m / 2);
        if (any(o < vec2(0)) || any(o >= hs)) {
            kz[m] = vec4(-1.0e9);
            continue;
        }
        let at = u32(o.y * hs.x + o.x);
        kc[m] = look[cam + 4u + at];
        kz[m] = look[cam + 4u + n + at];
    }
    let lo_px = corner * 2;
    for (var k = 0; k < 4; k++) {
        if (out[k] >= 0.0 || spot[k].z < 8.0) {
            continue;
        }
        let e0 = vec2<i32>(floor(spot[k].xy)) - lo_px;
        if (any(e0 < vec2(0)) || any(e0 > vec2(2))) {
            continue;
        }
        let f = spot[k].xy - floor(spot[k].xy);
        let zk = spot[k].z;
        var zi = 0.0;
        var sum = 0.0;
        var zlo = 1.0e9;
        var zhi = -1.0e9;
        var lo = 1.0;
        var hi = 0.0;
        for (var j = 0; j < 4; j++) {
            let e = e0 + vec2(j % 2, j / 2);
            let m = (e.y / 2) * 2 + e.x / 2;
            let part = (e.x & 1) + 2 * (e.y & 1);
            let z = kz[m][part];
            let v = kc[m][part];
            let w = select(1.0 - f.x, f.x, j % 2 == 1) * select(1.0 - f.y, f.y, j / 2 == 1);
            zi += z * w;
            sum += v * w;
            zlo = min(zlo, z);
            zhi = max(zhi, z);
            lo = min(lo, v);
            hi = max(hi, v);
        }
        if (abs(zi - zk) < 0.003 * zk + 0.5 && zhi - zlo < 0.05 * zk && hi - lo <= 0.3) {
            out[k] = sum;
        }
    }
    return out;
}
