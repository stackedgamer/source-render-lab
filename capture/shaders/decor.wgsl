// Christmas lights (docs/weather.md), joined after settled.wgsl: per full-resolution pixel, from the map's top surfaces (the open-sky file's planes) like the settled snow, so they stay put in the map and blur with it.

// Strings hang under the edge of a top with at least this drop beside it (a
// roof, a ledge, a wall's top; not a step or a kerb), from hooks this far
// apart, sagging this much between them; bulbs this far apart along them,
// this big, hanging this far under the wire.
const LIP_DROP: f32 = 40.0;
const HOOK: f32 = 48.0;
const SAG: f32 = 4.0;
const BULB_GAP: f32 = 12.0;
const BULB: f32 = 1.4;
const BULB_HANG: f32 = 1.8;
// How far a bulb's light reaches on the wall or the leaves round it.
const BULB_GLOW: f32 = 10.0;
// In a crown a bulb per cell of this side.
const CROWN_CELL: f32 = 16.0;

// A bulb's colour (linear): red, green, blue, amber or warm white.
fn bulb_colour(h: f32) -> vec3<f32> {
    switch (u32(h * 5.0) % 5u) {
        case 0u: { return vec3(1.0, 0.06, 0.04); }
        case 1u: { return vec3(0.08, 0.85, 0.12); }
        case 2u: { return vec3(0.1, 0.22, 1.0); }
        case 3u: { return vec3(1.0, 0.45, 0.05); }
        default: { return vec3(1.0, 0.78, 0.5); }
    }
}

// How bright a bulb is now: most breathe slowly, each at its own pace; one in
// eight blinks.
fn twinkle(h: f32) -> f32 {
    let t = p.decor_time;
    if (h > 0.875) {
        return select(0.12, 1.0, fract(t * 0.6 + h * 7.0) < 0.55);
    }
    return 0.75 + 0.25 * sin(t * (1.2 + 2.0 * h) + h * 40.0);
}

// A bulb `d` units from the point (`unit` the pixel's size there): its hot
// core and its light on what is round it. One smaller than a pixel is drawn a
// pixel wide and fainter by as much, so far ones don't sparkle.
fn bulb_light(d: f32, unit: f32, colour: vec3<f32>, bright: f32) -> vec3<f32> {
    let r = max(BULB, 0.7 * unit);
    let fade = min(1.0, BULB * BULB / (r * r) + 0.5);
    let core = (1.0 - smoothstep(r - 0.5 * unit, r + 0.5 * unit, d)) * fade;
    let glow = 0.45 * exp(-4.0 * d * d / (BULB_GLOW * BULB_GLOW));
    return bright * (colour * (3.0 * core + glow) + vec3(0.8 * core));
}

// The top surface over the map's (x, y), carried along its slope to there.
fn top_at(x: f32, y: f32, at: vec2<f32>) -> vec4<f32> {
    return plane_at(i32(floor((x - p.sky_x0) / p.sky_cell)), i32(floor((y - p.sky_y0) / p.sky_cell)), at.x, at.y);
}

// The lights on an upright face at `at` facing `n` (the map's), just under
// the edge of the top behind it with a drop in front (read a cell and more
// either side, so the cells' centres fall clear of the edge). The string
// runs along the face: its hooks, sag and bulbs from the place along it, so
// each face's string is whole and steady. Which spans hang is by the amount.
// rgb: light, w: the wire's shade.
fn wall_lights(at: vec3<f32>, n: vec3<f32>, unit: f32) -> vec4<f32> {
    if (abs(n.z) > 0.35) {
        return vec4(0.0);
    }
    let d = normalize(n.xy);
    let reach = 0.75 * p.sky_cell + 0.5;
    let back = at.xy - d * reach;
    let inner = top_at(back.x, back.y, at.xy);
    if (inner.w == 0.0 || length(inner.yz) > 0.3) {
        return vec4(0.0);
    }
    let lip = inner.x;
    let under = lip - at.z;
    if (under < -0.5 || under > SAG + BULB_HANG + BULB + BULB_GLOW) {
        return vec4(0.0);
    }
    let front = at.xy + d * (reach + 2.0);
    let outer = top_at(front.x, front.y, at.xy);
    if (outer.w != 0.0 && lip - outer.x < LIP_DROP) {
        return vec4(0.0);
    }
    // Along the face, and which face (its edge's height and heading) for the hashes.
    let s = dot(at.xy, vec2(-d.y, d.x));
    let face = vec2(i32(round(lip)), i32(round(atan2(d.y, d.x) * 2.546)));
    let wire_at = s / HOOK;
    let span = i32(floor(wire_at));
    var out = vec4(0.0);
    if (hash3(vec3(span, face)) < p.lights) {
        let u = fract(wire_at);
        let wire_z = lip - 1.5 - SAG * 4.0 * u * (1.0 - u);
        out.w = 0.75 * (1.0 - smoothstep(0.12, 0.12 + unit, abs(at.z - wire_z))) * min(1.0, 0.25 / unit);
    }
    let b0 = i32(round(s / BULB_GAP));
    for (var k = -1; k <= 1; k++) {
        let sb = f32(b0 + k) * BULB_GAP;
        let bspan = i32(floor(sb / HOOK));
        if (hash3(vec3(bspan, face)) >= p.lights) {
            continue;
        }
        let u = fract(sb / HOOK);
        let bz = lip - 1.5 - SAG * 4.0 * u * (1.0 - u) - BULB_HANG;
        let h = hash3(vec3(b0 + k, face.x, face.y + 7));
        let dist = length(vec2(s - sb, at.z - bz));
        out = vec4(out.rgb + bulb_light(dist, unit, bulb_colour(h), twinkle(fract(h * 13.7))), out.w);
    }
    return out;
}

// The lights through a tree's crown at `at` (a leaf): a bulb in some of the
// crown's cells, lighting the leaves round it; the eight cells nearest.
fn crown_lights(at: vec3<f32>, unit: f32) -> vec3<f32> {
    let g = at / CROWN_CELL;
    let base = vec3<i32>(floor(g - 0.5));
    var light = vec3(0.0);
    for (var k = 0; k < 8; k++) {
        let c = base + vec3(k & 1, (k >> 1) & 1, k >> 2);
        let h = hash3(c + vec3(0, 0, 101));
        if (h >= 0.8 * p.lights) {
            continue;
        }
        let spot = (vec3<f32>(c) + 0.2 + 0.6 * vec3(hash3(c + vec3(1, 0, 0)), hash3(c + vec3(0, 1, 0)), hash3(c + vec3(0, 0, 1)))) * CROWN_CELL;
        light += bulb_light(length(at - spot), unit, bulb_colour(fract(h * 31.0)), twinkle(fract(h * 17.0)));
    }
    return light;
}

// Light (rgb, linear) and the wire's shade (w) packed for nv12.wgsl: square-rooted and a quarter, so dim glow keeps its steps fine.
fn pack_decor(d: vec4<f32>) -> f32 {
    return bitcast<f32>(pack4x8unorm(vec4(sqrt(clamp(d.rgb / 4.0, vec3(0.0), vec3(1.0))), clamp(d.w, 0.0, 1.0))));
}

// The Christmas lights on full-resolution pixel `q`: on walls under roofs'
// edges and in crowns. Only where the sky is open, and never on a player.
fn pixel_decor(q: vec2<i32>, ax: Axes) -> f32 {
    let z = pixel_distance(q);
    if (z > SKY) {
        return pack_decor(vec4(0.0));
    }
    let c = pixel_view(q);
    let at = vec3(p.eye_x, p.eye_y, p.eye_z) + ax.right * c.x + ax.up * c.y + ax.forward * c.z;
    let near = weather_near(q, z);
    if (near.x <= 0.05 || in_player(at)) {
        return pack_decor(vec4(0.0));
    }
    let unit = 2.0 * p.tan_x * z / f32(p.width);
    var out = vec4(0.0);
    let top = map_top(at.x, at.y);
    // Under an edge: the facing costs depth reads, so only near a top.
    if (top != OPEN && at.z <= f32(top) + 0.5 && at.z >= f32(top) - 16.0) {
        let n = world_facing(pixel_facing(q, c, clamp(i32(round(3.0 / unit)), 1, 8)), ax);
        out = wall_lights(at, n, unit);
    }
    let band = crown(at.x, at.y);
    if (band.y >= band.x && at.z >= band.x - 4.0 && at.z <= band.y + 4.0 && foliage(q, z, unit)) {
        out = vec4(out.rgb + crown_lights(at, unit), out.w);
    }
    let open = smoothstep(0.05, 0.4, near.x);
    return pack_decor(vec4(out.rgb * open, out.w * open));
}
