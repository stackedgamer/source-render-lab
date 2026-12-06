// Converts the presented frame to NV12 (BT.709, limited range), the format
// hardware encoders take directly, so the CPU never touches pixels and the
// readback is 1.5 bytes per pixel instead of 4. With `deep` set, P010 instead
// (the same layout with 16-bit samples, 10 bits used: 3 bytes per pixel), so
// the blended buffer's smooth gradients reach the encoder without 8-bit steps.
//
// Each invocation handles a 4x2 pixel block: two 32-bit words of luma (one per
// row) and one word holding the two U/V pairs of its 2x2 chroma blocks (P010:
// a 2x2 block, the same three words, so neighbouring invocations still write
// neighbouring words: half-filled writes to the readback memory made a frame
// 40 ms slower). Needs width % 4 == 0 and height % 2 == 0.

//
// Motion blur (SVR-style frame blending): the game renders N frames per video
// frame, `accumulate` adds each one that falls inside the exposure to a
// floating-point buffer (in linear light, so bright things streak the way they
// do on a camera), and `resolve` converts that buffer to NV12 instead of the
// presented frame. Without blur only `main` runs.
//
// The effects from the game's depth (depth.wgsl, all off by default):
// ambient occlusion and haze are applied to each game frame as it is
// converted or blended; depth of field and light shafts once per video frame,
// on the blended buffer (`dof_down`, `dof_gather`; `shaft_mask`,
// `shaft_long`, `shaft_short`; `bounce_down`, `bounce_gather`,
// `bounce_smooth` in bounce.wgsl; then `resolve` mixes them in).
//
// The picture's colour (off by default; the editor's maths, the runner's
// `colour`): `grade` on each output pixel as the video gets it, sRGB-encoded.
//
// Motion blur's gap fill (off by default): `accumulate` smears each game frame
// toward the next along how far each point moved on screen in one game step
// (depth.wgsl `screen_motion`, the step before standing in for the one after,
// so the streak stays inside the shutter), so a fast turn's copies join up.
// A pixel gathers the frame along its own motion, skipping taps whose motion
// differs (another surface at another distance), so nothing is dragged
// across a depth edge; what doesn't move isn't touched.

struct Params {
    width: u32,
    height: u32,
    srgb: u32,  // 1 if the swapchain view returns linear values (an _SRGB format)
    first: u32, // accumulate: 1 on the first frame of an exposure (overwrite, don't add)
    weight: f32, // accumulate: 1 / frames in the exposure
    // The effects in `look` to apply: 1 ambient occlusion, 2 show only it,
    // 4 haze, 8 depth of field, 16 light shafts, 32 bounced light (resolve),
    // 64 show only the bounced light, 128 gap fill (accumulate), 256 the colour (`tone`),
    // 512 sheltered surfaces tinted blue (the weather's open-sky check), 1024 settled snow,
    // 2048 the overcast (each point's change to its light after the weather's, depth.wgsl),
    // 4096 falling snow, 8192 falling rain (falling.wgsl), 16384 Christmas lights (decor.wgsl).
    look: u32,
    dof_radius: f32, // the depth of field's largest blur, in half-resolution pixels
    // Light shafts: strength, length (share of the way to the sun), colour (linear).
    shaft_strength: f32,
    shaft_length: f32,
    shaft_r: f32,
    shaft_g: f32,
    shaft_b: f32,
    deep: u32, // 1: P010 (10-bit) instead of NV12; the viewfinder's picture: 2 BGRA bytes, 3 RGBA

    // Bounced light: strength, reach in game units.
    bounce_light: f32,
    bounce_radius: f32,
    gap_base: u32, // where the gap fill's per-point motion starts in `look` (after its camera)
    pixels_base: u32, // where the per-point 2x2 pixel distances start in `look` (depth of field, weather)
    // The viewfinder's note (clock_link.rs `note_boxes`), left out of the effects: its left and first
    // line's top, line pitch and height (16 bits each), the 8 lines' widths (two a word; all 0: none).
    note_at: u32,
    note_rows: u32,
    note_w01: u32,
    note_w23: u32,
    note_w45: u32,
    note_w67: u32,
    trails: u32, // 1: this game frame's path trails are in `trail`, premultiplied, to go over it
    weather_base: u32, // where the weather's per-point values start in `look` (x: how open the sky is above, y in a tree's crown, z the snow's light); before them its per-pixel parts (`snow_over`)
    falling_base: u32, // where falling snow and rain's coverage of each point's 2x2 pixels starts in `look`
    decor_base: u32, // where the Christmas lights on each point's 2x2 pixels start in `look`
}

var<immediate> p: Params;
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<u32>;
@group(0) @binding(2) var<storage, read_write> acc: array<vec4<f32>>;
// Per half-resolution point: occlusion, haze amount, signed blur radius, sky;
// then the haze's colour, the focus and the sun on screen (depth.wgsl `look`).
@group(0) @binding(3) var<storage, read> look: array<vec4<f32>>;
// The effects once per video frame, at half resolution, a picture's worth of
// points each: depth of field's blended frame with its blur radius, then its
// blurred frame with how much of it to show; the light shafts' two passes;
// bounced light's: the blended frame, the light gathered, the same smoothed.
@group(0) @binding(4) var<storage, read_write> dof: array<vec4<f32>>;
// Path trails (trail.wgsl), linear and premultiplied.
@group(0) @binding(5) var trail: texture_2d<f32>;
// The colour (capture/src/tone.rs): saturation, vibrance, two unused, then
// red's, green's and blue's curve at 256 points over 0-1.
@group(0) @binding(6) var<storage, read> tone: array<f32>;

// The trails over a game frame's pixel, in linear light.
fn add_trails(c: vec3<f32>, x: u32, y: u32) -> vec3<f32> {
    if (p.trails == 0u) {
        return c;
    }
    let t = textureLoad(trail, vec2<i32>(i32(x), i32(y)), 0);
    return c * (1.0 - t.a) + t.rgb;
}

fn half_w() -> u32 {
    return (p.width + 1u) / 2u;
}

fn half_h() -> u32 {
    return (p.height + 1u) / 2u;
}

// Half-resolution values sit at the top left pixel of their 2x2: the pixels
// between get the average of their neighbours.
fn up_look(x: u32, y: u32) -> vec4<f32> {
    return up_from(0u, x, y);
}

// The same for the per-point values that start at `b` in `look`.
fn up_from(b: u32, x: u32, y: u32) -> vec4<f32> {
    let hw = half_w();
    let x0 = x / 2u;
    let y0 = y / 2u;
    let x1 = min(x0 + (x & 1u), hw - 1u);
    let y1 = min(y0 + (y & 1u), half_h() - 1u);
    return 0.25 * (look[b + y0 * hw + x0] + look[b + y0 * hw + x1] + look[b + y1 * hw + x0] + look[b + y1 * hw + x1]);
}

fn nearest(px: vec4<f32>) -> f32 {
    return min(min(px.x, px.y), min(px.z, px.w));
}

// Depth of field's blurred frame at a full-resolution pixel, from the 3x3
// half-resolution points around it (each taken at its block's nearest
// distance), the ones at the pixel's own distance counting most: an in-focus
// pixel next to a blurred background takes the sharp points' result, so the
// edge is sharp at full resolution and no far blur crosses it.
fn dof_at(x: u32, y: u32) -> vec4<f32> {
    let hw = half_w();
    let hh = half_h();
    let b = vec2(i32(min(x / 2u, hw - 1u)), i32(min(y / 2u, hh - 1u)));
    let z = look[p.pixels_base + u32(b.y) * hw + u32(b.x)][(x & 1u) + 2u * (y & 1u)];
    let at = (vec2(f32(x), f32(y)) + 0.5) * 0.5;
    var sum = vec4(0.0);
    var weight = 0.0;
    for (var k = 0u; k < 9u; k++) {
        let q = clamp(b + vec2(i32(k % 3u) - 1, i32(k / 3u) - 1), vec2(0), vec2(i32(hw) - 1, i32(hh) - 1));
        let off = abs(at - (vec2<f32>(q) + 0.5));
        let near = max(vec2(1.0) - off, vec2(0.0));
        let qi = u32(q.y) * hw + u32(q.x);
        let rel = abs(nearest(look[p.pixels_base + qi]) - z) / max(z, 1.0) / 0.05;
        let w = near.x * near.y / (1.0 + rel * rel);
        sum += dof[hw * hh + qi] * w;
        weight += w;
    }
    return sum / max(weight, 1e-12);
}

// The weather's values at a full-resolution pixel (depth.wgsl `look_at`).
fn weather_at(x: u32, y: u32) -> vec4<f32> {
    return up_by_depth(p.weather_base, x, y, 2u);
}

// The per-point values that start at `base` at a full-resolution pixel, from
// the 3x3 half-resolution points around it, the ones that looked at the
// pixel's own distance counting most (each point worked at its block's top
// left pixel), so snow and the overcast's light don't smear across a doorway's
// or a ledge's edge. `trust` 1: also by each point's w (the overcast's trust
// in its light), so a doorway's side or an edge takes its trusted neighbours'
// change; 2: by whether its w is set (the weather's: the light there is
// known), so an edge's snow takes its neighbours' light.
fn up_by_depth(base: u32, x: u32, y: u32, trust: u32) -> vec4<f32> {
    let hw = half_w();
    let hh = half_h();
    let b = vec2(i32(min(x / 2u, hw - 1u)), i32(min(y / 2u, hh - 1u)));
    let z = look[p.pixels_base + u32(b.y) * hw + u32(b.x)][(x & 1u) + 2u * (y & 1u)];
    let at = vec2(f32(x), f32(y)) * 0.5;
    var sum = vec4(0.0);
    var weight = 0.0;
    for (var k = 0u; k < 9u; k++) {
        let q = clamp(b + vec2(i32(k % 3u) - 1, i32(k / 3u) - 1), vec2(0), vec2(i32(hw) - 1, i32(hh) - 1));
        let off = abs(at - vec2<f32>(q));
        let near = max(vec2(1.0) - off, vec2(0.0));
        let qi = u32(q.y) * hw + u32(q.x);
        let rel = abs(look[p.pixels_base + qi].x - z) / max(z, 1.0) / 0.03;
        let w = (near.x * near.y + 1e-4) / (1.0 + rel * rel * rel * rel);
        let v = look[base + qi];
        // By trust the nearness counts at least 0.05, so trusted neighbours
        // outweigh an untrusted point under the pixel.
        let known = select(min(v.w, 1.0), select(0.0, 1.0, v.w > 0.0), trust == 2u);
        let wt = select(max(near.x * near.y, 0.05) / (1.0 + rel * rel * rel * rel) * (0.02 + known), w, trust == 0u);
        sum += v * wt;
        weight += wt;
    }
    return sum / max(weight, 1e-12);
}

// A full-resolution pixel's (its first sample's) distance and its part of `look` at `base`.
fn pixel_block(x: u32, y: u32) -> vec2<u32> {
    let hw = half_w();
    return vec2(min(y / 2u, half_h() - 1u) * hw + min(x / 2u, hw - 1u), (x & 1u) + 2u * (y & 1u));
}

// The settled snow over a full-resolution pixel `o` (`change` the overcast's
// change to it, per channel), `snow` its colour lit (settled.wgsl
// `snow_pixels`). Where its samples show two surfaces (an antialiased edge)
// each takes its own: the first sample's surface's colour from the pixels
// beside it wholly on it, the other's the rest of the pixel's, its snow from
// the pixels beside it at its distance; so a snowy block's top over bare rock
// keeps no line of its own colour, and a dark pole in front of snow a smooth
// edge.
fn snow_over(o: vec3<f32>, change: vec3<f32>, x: u32, y: u32, snow: vec3<f32>) -> vec3<f32> {
    let n = half_w() * half_h();
    let at = pixel_block(x, y);
    let own = look[p.pixels_base + 2u * n + at.x][at.y];
    let bits = bitcast<u32>(look[p.pixels_base + n + at.x][at.y]);
    if ((bits & 7u) == 0u) {
        return o * (1.0 - own) + snow * own;
    }
    let far = bitcast<f32>(bits & ~7u);
    let z0 = look[p.pixels_base + at.x][at.y];
    var sum = own * 0.02;
    var weight = 0.02;
    var mine = vec3(0.0);
    var count = 0.0;
    for (var k = 0u; k < 9u; k++) {
        let qx = u32(clamp(i32(x) + i32(k % 3u) - 1, 0, i32(p.width) - 1));
        let qy = u32(clamp(i32(y) + i32(k / 3u) - 1, 0, i32(p.height) - 1));
        let q = pixel_block(qx, qy);
        let z = look[p.pixels_base + q.x][q.y];
        let rel = abs(z - far) / max(far, 1.0) / 0.03;
        let w = 1.0 / (1.0 + rel * rel * rel * rel);
        sum += look[p.pixels_base + 2u * n + q.x][q.y] * w;
        weight += w;
        if (k != 4u && (bitcast<u32>(look[p.pixels_base + n + q.x][q.y]) & 7u) == 0u && abs(z - z0) < 0.03 * z0) {
            mine += frame_raw(qx, qy);
            count += 1.0;
        }
    }
    let other = sum / weight;
    let f = f32(bits & 7u) / 8.0;
    if (count == 0.0) {
        let cover = mix(own, other, f);
        return o * (1.0 - cover) + snow * cover;
    }
    let first = mine / count * change;
    let rest = max(o - (1.0 - f) * first, vec3(0.0));
    return (1.0 - f) * (first * (1.0 - own) + snow * own) + rest * (1.0 - other) + f * snow * other;
}

fn up_part(part: u32, x: u32, y: u32) -> vec4<f32> {
    let hw = half_w();
    let base = part * hw * half_h();
    let x0 = x / 2u;
    let y0 = y / 2u;
    let x1 = min(x0 + (x & 1u), hw - 1u);
    let y1 = min(y0 + (y & 1u), half_h() - 1u);
    return 0.25 * (dof[base + y0 * hw + x0] + dof[base + y0 * hw + x1] + dof[base + y1 * hw + x0] + dof[base + y1 * hw + x1]);
}

// Whether a pixel is in the viewfinder's note's boxes (the game draws it into the frame; blurred or hazed it
// can't be read): where `note_ink` looks for its letters.
fn in_note(x: u32, y: u32) -> bool {
    let x0 = p.note_at & 0xffffu;
    let y0 = p.note_at >> 16u;
    let pitch = max(p.note_rows & 0xffffu, 1u);
    if (y < y0 || x < x0 || (y - y0) % pitch >= (p.note_rows >> 16u)) {
        return false;
    }
    let row = (y - y0) / pitch;
    var words = array(p.note_w01, p.note_w23, p.note_w45, p.note_w67);
    if (row >= 8u) {
        return false;
    }
    let width = (words[row / 2u] >> (16u * (row % 2u))) & 0xffffu;
    return x < x0 + width;
}

// A note letter's pixel in the game frame: white or yellow (255 210 120).
fn note_letter(x: i32, y: i32) -> bool {
    var c = textureLoad(src, vec2<i32>(x, y), 0).rgb;
    if (p.srgb == 0u) {
        c = to_linear(c);
    }
    return c.r > 0.79 && c.g > 0.52 && c.b > 0.13;
}

// The note's ink, which every effect leaves alone: a pixel within 2 px of a letter pixel, so the letters,
// their black outline and their soft edges. The rest of its boxes keeps every effect, so no strip shows
// where a line is (skipping the whole box left a sharp one, and taking any near-black pixel for outline
// a dark one, in a dark scene).
fn note_ink(x: u32, y: u32) -> bool {
    if (!in_note(x, y)) {
        return false;
    }
    for (var dy = -2; dy <= 2; dy++) {
        for (var dx = -2; dx <= 2; dx++) {
            let q = vec2<i32>(i32(x) + dx, i32(y) + dy);
            if (all(q >= vec2(0)) && q.x < i32(p.width) && q.y < i32(p.height) && note_letter(q.x, q.y)) {
                return true;
            }
        }
    }
    return false;
}

// Snow's colour, linear (docs/weather.md); falling flakes' and raindrops'
// (at least), raindrops at 0.8 of their coverage (near white streaks read as
// scratches on dark walls).
const SNOW = vec3(0.8, 0.82, 0.86);
const FLAKE = vec3(0.62, 0.64, 0.68);
const DROP = vec3(0.42, 0.44, 0.47);

// The weather, ambient occlusion and haze on a game frame's pixel, in linear light.
fn apply_look(c: vec3<f32>, x: u32, y: u32) -> vec3<f32> {
    if ((p.look & 32263u) == 0u || note_ink(x, y)) {
        return c;
    }
    let l = up_look(x, y);
    var o = c;
    if ((p.look & 2u) != 0u) {
        return vec3(0.5) * l.x;
    }
    if ((p.look & 2048u) != 0u) {
        // The overcast: the light changed to a grey sky's on open surfaces
        // (after the weather's points and the scene's brightness). The sky and
        // the 3D skybox's scenery, all at one distance, go grey by each pixel's
        // own colour (their points carry the amount, depth.wgsl): a point's
        // change spread over its 2x2 pixels drew orange lines where a cloud or
        // a skybox building met a teal sky.
        let change = up_by_depth(p.weather_base + half_w() * half_h() + 1u, x, y, 1u);
        let b = pixel_block(x, y);
        if (look[p.pixels_base + b.x][b.y] > SKY_Z) {
            o = mix(o, vec3(0.96, 1.0, 1.05) * dot(o, vec3(0.2126, 0.7152, 0.0722)), change.x);
        } else {
            o *= change.rgb;
        }
    }
    if ((p.look & 1024u) != 0u) {
        // Settled snow over the surface, lit as the video lights it there.
        o = snow_over(o, o / max(c, vec3(1e-6)), x, y, SNOW * weather_at(x, y).z);
    }
    if ((p.look & 1u) != 0u) {
        o *= l.x;
    }
    if ((p.look & 16384u) != 0u) {
        // Christmas lights: the wire's shade, then the bulbs' light
        // (decor.wgsl `pack_decor`: square-rooted, a quarter).
        let b = pixel_block(x, y);
        let d = unpack4x8unorm(bitcast<u32>(look[p.decor_base + b.x][b.y]));
        o = o * (1.0 - d.w) + d.rgb * d.rgb * 4.0;
    }
    if ((p.look & 4u) != 0u) {
        o = mix(o, look[half_w() * half_h()].rgb, l.y);
    }
    if ((p.look & 12288u) != 0u) {
        // Falling snow or rain in front of it all, dimmed in a dark scene (its
        // brightness after the weather's points, depth.wgsl `scene_light_at`;
        // a daylit picture averages about 0.1), so a dark map's don't glow.
        let hw = half_w();
        let cover = look[p.falling_base + min(y / 2u, half_h() - 1u) * hw + min(x / 2u, hw - 1u)][(x & 1u) + 2u * (y & 1u)];
        let light = clamp(look[p.weather_base + hw * half_h()].x / 0.08, 0.3, 1.0);
        // Raindrops at least 0.3 lighter than what is behind them, so they
        // read on bright sand and an overcast sky as on dark walls.
        let rain = (p.look & 8192u) != 0u;
        let colour = select(FLAKE * light, max(DROP * light, min(o + 0.3, vec3(1.0))), rain);
        o = mix(o, colour, cover * select(1.0, 0.8, rain));
    }
    if ((p.look & 512u) != 0u) {
        o *= mix(vec3(0.35, 0.5, 1.0), vec3(1.0), weather_at(x, y).x);
    }
    return o;
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3(0.0031308));
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3(2.4));
    return select(hi, lo, c <= vec3(0.04045));
}

// A channel's value (0-1) through its curve, read between the points.
fn tone_curve(ch: u32, v: f32) -> f32 {
    let at = clamp(v, 0.0, 1.0) * 255.0;
    let i = min(u32(at), 254u);
    let base = 4u + ch * 256u + i;
    return mix(tone[base], tone[base + 1u], at - f32(i));
}

// The colour as the editor grades (editor/src/compose/grade.rs `tone`): the
// curves, then saturation and vibrance about the pixel's brightness,
// vibrance strongest on dull colours.
fn grade(c: vec3<f32>) -> vec3<f32> {
    let t = vec3(tone_curve(0u, c.r), tone_curve(1u, c.g), tone_curve(2u, c.b));
    let y = dot(t, vec3(54.0, 183.0, 19.0) / 256.0);
    let spread = max(t.r, max(t.g, t.b)) - min(t.r, min(t.g, t.b));
    let k = tone[0] * (1.0 + tone[1] * (1.0 - spread));
    return clamp(vec3(y) + (t - vec3(y)) * k, vec3(0.0), vec3(1.0));
}

// A pixel as the video gets it: its effects and the colour (not on the viewfinder's note).
fn pixel(x: u32, y: u32, blended: bool) -> vec3<f32> {
    let c = pixel_effects(x, y, blended);
    if ((p.look & 256u) == 0u || note_ink(x, y)) {
        return c;
    }
    return grade(c);
}

// A pixel as sRGB-encoded values, from the blended buffer or the presented frame.
fn pixel_effects(x: u32, y: u32, blended: bool) -> vec3<f32> {
    if (blended) {
        var b = acc[y * p.width + x].rgb;
        // In the viewfinder the blend is the one game frame in `src`, so its letters are where the ink is.
        if (note_ink(x, y)) {
            return to_srgb(b);
        }
        if ((p.look & 8u) != 0u) {
            let f = dof_at(x, y);
            b = mix(b, f.rgb, f.a);
        }
        if ((p.look & 32u) != 0u) {
            b = add_bounce(b, x, y);
        }
        if ((p.look & 16u) != 0u) {
            let sun = look[half_w() * half_h() + 2u];
            b += up_part(2u, x, y).x * sun.z * p.shaft_strength * vec3(p.shaft_r, p.shaft_g, p.shaft_b);
        }
        return to_srgb(b);
    }
    var c = textureLoad(src, vec2<i32>(i32(x), i32(y)), 0).rgb;
    if (p.srgb != 0u) {
        c = to_srgb(c);
    }
    if ((p.look & 1543u) != 0u || p.trails != 0u) {
        c = to_srgb(add_trails(apply_look(to_linear(c), x, y), x, y));
    }
    return c;
}

fn byte(v: f32) -> u32 {
    return u32(clamp(v + 0.5, 0.0, 255.0));
}

fn luma(c: vec3<f32>) -> u32 {
    return byte(16.0 + 219.0 * dot(c, vec3(0.2126, 0.7152, 0.0722)));
}

// A 10-bit value (on the 8-bit scale, so 4 steps per 8-bit one) as P010's
// 16-bit sample: the 10 bits at the top.
fn sample10(v: f32) -> u32 {
    return u32(clamp(v * 4.0 + 0.5, 0.0, 1023.0)) << 6u;
}

fn luma_value(c: vec3<f32>) -> f32 {
    return 16.0 + 219.0 * dot(c, vec3(0.2126, 0.7152, 0.0722));
}

fn chroma(c: vec3<f32>) -> vec2<f32> {
    return vec2(128.0 + 224.0 * dot(c, vec3(-0.1146, -0.3854, 0.5)), 128.0 + 224.0 * dot(c, vec3(0.5, -0.4542, -0.0458)));
}

// A game frame's pixel in linear light, its effects applied.
fn frame_linear(x: u32, y: u32) -> vec3<f32> {
    return apply_look(frame_raw(x, y), x, y);
}

// The game frame's pixel as the game drew it, linear.
fn frame_raw(x: u32, y: u32) -> vec3<f32> {
    var c = textureLoad(src, vec2<i32>(i32(x), i32(y)), 0).rgb;
    if (p.srgb == 0u) {
        c = to_linear(c);
    }
    return c;
}

// How far the point at a pixel moved on screen since the game frame before
// (full-resolution pixels; z its distance), from its half-resolution point.
fn gap_motion(x: u32, y: u32) -> vec4<f32> {
    let hx = min(x / 2u, half_w() - 1u);
    let hy = min(y / 2u, half_h() - 1u);
    return look[p.gap_base + hy * half_w() + hx];
}

// The frame smeared over the gap to the next: the pixels behind this one along
// its motion whose own motion matches (the same surface), averaged.
// Under half a pixel of motion: the pixel as it is.
fn gap_fill(x: u32, y: u32) -> vec3<f32> {
    let m = gap_motion(x, y).xy;
    let len = length(m);
    if (len < 0.5) {
        return frame_linear(x, y);
    }
    let taps = u32(min(ceil(len), 32.0));
    let q = vec2(f32(x), f32(y));
    var sum = vec3(0.0);
    var count = 0.0;
    for (var j = 0u; j < taps; j++) {
        let at = round(q - m * ((f32(j) + 0.5) / f32(taps)));
        if (at.x < 0.0 || at.y < 0.0 || at.x >= f32(p.width) || at.y >= f32(p.height)) {
            continue;
        }
        let tx = u32(at.x);
        let ty = u32(at.y);
        if (length(gap_motion(tx, ty).xy - m) > 0.25 * len + 1.0) {
            continue;
        }
        sum += frame_linear(tx, ty);
        count += 1.0;
    }
    if (count == 0.0) {
        return frame_linear(x, y);
    }
    return sum / count;
}

@compute @workgroup_size(8, 8)
fn accumulate(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.width || id.y >= p.height) {
        return;
    }
    var c = textureLoad(src, vec2<i32>(i32(id.x), i32(id.y)), 0).rgb;
    if (p.srgb == 0u) {
        c = to_linear(c);
    }
    let i = id.y * p.width + id.x;
    if ((p.look & 128u) != 0u) {
        c = gap_fill(id.x, id.y);
    } else {
        c = apply_look(c, id.x, id.y);
    }
    c = add_trails(c, id.x, id.y);
    var sum = c * p.weight;
    if (p.first == 0u) {
        sum += acc[i].rgb;
    }
    acc[i] = vec4(sum, 1.0);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    nv12_block(id, false);
}

@compute @workgroup_size(8, 8)
fn resolve(@builtin(global_invocation_id) id: vec3<u32>) {
    nv12_block(id, true);
}

fn nv12_block(id: vec3<u32>, blended: bool) {
    if (p.deep >= 2u) {
        view_block(id, blended);
        return;
    }
    if (p.deep != 0u) {
        p010_block(id, blended);
        return;
    }
    let bx = id.x * 4u;
    let by = id.y * 2u;
    if (bx >= p.width || by >= p.height) {
        return;
    }
    var y0 = 0u;
    var y1 = 0u;
    var uv = 0u;
    for (var i = 0u; i < 2u; i++) {
        var sum = vec3(0.0);
        for (var dx = 0u; dx < 2u; dx++) {
            let x = bx + i * 2u + dx;
            let a = pixel(x, by, blended);
            let b = pixel(x, by + 1u, blended);
            let shift = 8u * (i * 2u + dx);
            y0 |= luma(a) << shift;
            y1 |= luma(b) << shift;
            sum += a + b;
        }
        let c = sum * 0.25;
        let u = 128.0 + 224.0 * dot(c, vec3(-0.1146, -0.3854, 0.5));
        let v = 128.0 + 224.0 * dot(c, vec3(0.5, -0.4542, -0.0458));
        uv |= (byte(u) | (byte(v) << 8u)) << (16u * i);
    }
    let row_words = p.width / 4u;
    dst[by * row_words + id.x] = y0;
    dst[(by + 1u) * row_words + id.x] = y1;
    // The interleaved U/V plane follows the luma plane: width bytes per row, height/2 rows.
    dst[p.width * p.height / 4u + id.y * row_words + id.x] = uv;
}

// A 2x2 block as P010: each row's two luma samples in one word, the chroma
// pair in one; rows are `width` samples (width / 2 words), the chroma plane
// follows the luma plane.
fn p010_block(id: vec3<u32>, blended: bool) {
    let bx = id.x * 2u;
    let by = id.y * 2u;
    if (bx >= p.width || by >= p.height) {
        return;
    }
    let row_words = p.width / 2u;
    let a0 = pixel(bx, by, blended);
    let a1 = pixel(bx + 1u, by, blended);
    let b0 = pixel(bx, by + 1u, blended);
    let b1 = pixel(bx + 1u, by + 1u, blended);
    dst[by * row_words + id.x] = sample10(luma_value(a0)) | (sample10(luma_value(a1)) << 16u);
    dst[(by + 1u) * row_words + id.x] = sample10(luma_value(b0)) | (sample10(luma_value(b1)) << 16u);
    let uv = chroma((a0 + a1 + b0 + b1) * 0.25);
    dst[p.width * p.height / 2u + id.y * row_words + id.x] = sample10(uv.x) | (sample10(uv.y) << 16u);
}

// Depth of field, first: the blended frame at half resolution with each
// point's blur radius. A point stands for its 2x2's nearest surface (as its
// radius does), so only the pixels at that distance are averaged: an edge
// block of the player is the player, without the background mixed in.
@compute @workgroup_size(8, 8)
fn dof_down(@builtin(global_invocation_id) id: vec3<u32>) {
    let hw = half_w();
    if (id.x >= hw || id.y >= half_h()) {
        return;
    }
    let x = min(id.x * 2u, p.width - 2u);
    let y = min(id.y * 2u, p.height - 2u);
    let i = id.y * hw + id.x;
    let px = look[p.pixels_base + i];
    let keep = select(vec4(0.0), vec4(1.0), px <= vec4(nearest(px) * 1.05 + 1.0));
    let c = acc[y * p.width + x].rgb * keep.x + acc[y * p.width + x + 1u].rgb * keep.y
        + acc[(y + 1u) * p.width + x].rgb * keep.z + acc[(y + 1u) * p.width + x + 1u].rgb * keep.w;
    dof[i] = vec4(c / dot(keep, vec4(1.0)), look[i].z);
}

const DOF_TAPS: u32 = 40u;

// Then each point gathers the points whose blur reaches it, on a spiral (a
// disc's worth of taps, turned per pixel). Farther points don't spread over a
// sharper nearer one (the background stays behind the sharp player), nearer
// blurred ones do (a blurred foreground covers what is behind it).
@compute @workgroup_size(8, 8)
fn dof_gather(@builtin(global_invocation_id) id: vec3<u32>) {
    let hw = half_w();
    let hh = half_h();
    if (id.x >= hw || id.y >= hh) {
        return;
    }
    let i = id.y * hw + id.x;
    let me = dof[i];
    var sum = me.rgb;
    var weight = 1.0;
    var cover = abs(me.a);
    let turn = 6.2831853 * fract(52.9829189 * fract(0.06711056 * f32(id.x) + 0.00583715 * f32(id.y)));
    for (var k = 0u; k < DOF_TAPS; k++) {
        let r = p.dof_radius * sqrt((f32(k) + 0.5) / f32(DOF_TAPS));
        let a = turn + f32(k) * 2.3999632;
        let q = vec2<i32>(round(vec2(f32(id.x), f32(id.y)) + r * vec2(cos(a), sin(a))));
        let qc = clamp(q, vec2(0), vec2(i32(hw) - 1, i32(hh) - 1));
        let s = dof[u32(qc.y) * hw + u32(qc.x)];
        var reach = abs(s.a);
        if (s.a > me.a) {
            reach = min(reach, abs(me.a));
        }
        let w = clamp(reach - r + 1.0, 0.0, 1.0);
        sum += s.rgb * w;
        weight += w;
        if (s.a < me.a) {
            cover = max(cover, w * min(abs(s.a), 1.0));
        }
    }
    dof[hw * hh + i] = vec4(sum / weight, clamp(cover, 0.0, 1.0));
}

// Light shafts (GPU Gems 3, ch. 13, in two passes): the sky's bright parts
// near the sun, blurred along the lines toward the sun, added to the frame.
// The sun at half resolution: where it is and how much the shafts show.
fn sun_point() -> vec3<f32> {
    let sun = look[half_w() * half_h() + 2u];
    return vec3((sun.x * 0.5 + 0.5) * f32(half_w()), (0.5 - sun.y * 0.5) * f32(half_h()), sun.z);
}

// First what shines: the sky (by the depth) as bright as it is, most near the
// sun, nothing far from it.
@compute @workgroup_size(8, 8)
fn shaft_mask(@builtin(global_invocation_id) id: vec3<u32>) {
    let hw = half_w();
    let hh = half_h();
    if (id.x >= hw || id.y >= hh) {
        return;
    }
    let i = id.y * hw + id.x;
    let x = min(id.x * 2u, p.width - 2u);
    let y = min(id.y * 2u, p.height - 2u);
    let c = 0.25 * (acc[y * p.width + x].rgb + acc[y * p.width + x + 1u].rgb + acc[(y + 1u) * p.width + x].rgb
        + acc[(y + 1u) * p.width + x + 1u].rgb);
    let lum = clamp(dot(c, vec3(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    let sun = sun_point();
    // Distance to the sun in picture heights.
    let d = length(vec2(f32(id.x), f32(id.y)) - sun.xy) / f32(hh);
    let near = pow(max(1.0 - d / 1.2, 0.0), 2.0);
    dof[2u * hw * hh + i] = vec4(look[i].w * lum * lum * near, 0.0, 0.0, 0.0);
}

// A part of the buffer between its points (bilinear), 0 off the picture.
fn part_at(part: u32, q: vec2<f32>) -> f32 {
    let hw = half_w();
    let hh = half_h();
    let f = q - 0.5;
    let a = vec2<i32>(floor(f));
    let t = f - floor(f);
    var v = vec4(0.0);
    for (var k = 0u; k < 4u; k++) {
        let o = a + vec2(i32(k & 1u), i32(k >> 1u));
        if (o.x >= 0 && o.y >= 0 && o.x < i32(hw) && o.y < i32(hh)) {
            v[k] = dof[part * hw * hh + u32(o.y) * hw + u32(o.x)].x;
        }
    }
    return mix(mix(v.x, v.y, t.x), mix(v.z, v.w, t.x), t.y);
}

const SHAFT_TAPS: u32 = 24u;

// Each point gathers what shines on the line toward the sun, `span` of the
// way there, the far end weaker; `src_part` and `dst_part` are parts of the buffer.
fn shaft_pass(id: vec3<u32>, src_part: u32, dst_part: u32, span: f32, fade: bool) {
    let hw = half_w();
    let hh = half_h();
    if (id.x >= hw || id.y >= hh) {
        return;
    }
    let me = vec2(f32(id.x), f32(id.y)) + 0.5;
    let step = (sun_point().xy + 0.5 - me) * span / f32(SHAFT_TAPS);
    var sum = 0.0;
    var weight = 0.0;
    for (var k = 0u; k < SHAFT_TAPS; k++) {
        let t = f32(k) / f32(SHAFT_TAPS);
        let w = select(1.0, 1.0 - t, fade);
        sum += part_at(src_part, me + step * f32(k)) * w;
        weight += w;
    }
    dof[dst_part * hw * hh + id.y * hw + id.x] = vec4(sum / weight, 0.0, 0.0, 0.0);
}

// The long pass: taps spread over the whole length (the mask, into part 3).
@compute @workgroup_size(8, 8)
fn shaft_long(@builtin(global_invocation_id) id: vec3<u32>) {
    shaft_pass(id, 2u, 3u, p.shaft_length, true);
}

// The short pass fills the gaps between the long pass's taps (back into part 2).
@compute @workgroup_size(8, 8)
fn shaft_short(@builtin(global_invocation_id) id: vec3<u32>) {
    shaft_pass(id, 3u, 2u, p.shaft_length / f32(SHAFT_TAPS), false);
}

// The live viewfinder: the 4x2 pixels with their effects as the window's own
// bytes (sRGB-encoded, as an _SRGB image stores them too), copied back into it.
fn view_block(id: vec3<u32>, blended: bool) {
    for (var dy = 0u; dy < 2u; dy++) {
        for (var dx = 0u; dx < 4u; dx++) {
            let x = id.x * 4u + dx;
            let y = id.y * 2u + dy;
            if (x >= p.width || y >= p.height) {
                continue;
            }
            let c = pixel(x, y, blended);
            var word = byte(c.r * 255.0) | (byte(c.g * 255.0) << 8u) | (byte(c.b * 255.0) << 16u) | (255u << 24u);
            if (p.deep == 2u) {
                word = byte(c.b * 255.0) | (byte(c.g * 255.0) << 8u) | (byte(c.r * 255.0) << 16u) | (255u << 24u);
            }
            dst[y * p.width + x] = word;
        }
    }
}
