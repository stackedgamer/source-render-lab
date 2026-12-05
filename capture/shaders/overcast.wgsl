// The overcast sky and the snow's light (docs/weather.md), joined after
// weather.wgsl: motion blur's long frame is drawn fullbright (srl_tickrate's
// plain frame), each surface's own colour; `plain_keep` keeps it at half
// resolution with its camera, each blended frame carries it to its own points
// by their place in the map, and the light there is the game's picture over
// that colour. Open surfaces then take a grey sky's light instead of the
// sun's, how much by how open the sky is over them; sheltered ones near an
// opening (under an arch, a doorway) a dimmer share of it, by how much sky is
// near; those deep inside keep the game's (indoor lamps).

// Where the parts start in `look`, after the weather's points and the scene's
// brightness: per point the change to its light (rgb, w 1), per point the
// plain frame's colour (rgb, linear) and distance, the plain frame's camera
// (4 vec4s: right, up, forward with the eye's x, y, z in w; then the tangents
// of half its field of view and 1 once there is one), and the overcast's
// followed values (the average change over open surfaces, rgb; the open
// surfaces' average light, w).
fn relight_base() -> u32 {
    return scene_light_at() + 1u;
}

fn plain_base() -> u32 {
    return relight_base() + half_size().x * half_size().y;
}

fn plain_camera() -> u32 {
    return plain_base() + half_size().x * half_size().y;
}

fn overcast_kept() -> u32 {
    return plain_camera() + 4u;
}

const LUMA = vec3(0.2126, 0.7152, 0.0722);

// The presented frame's colour at a pixel, linear.
fn frame_linear(q: vec2<i32>) -> vec3<f32> {
    var c = textureLoad(frame, clamp(q, vec2(0), vec2(i32(p.width) - 1, i32(p.height) - 1)), 0).rgb;
    if (p.srgb == 0u) {
        c = select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
    }
    return c;
}

// A half-resolution point's colour: its 2x2 pixels at about its distance
// (the top left's), so an edge's far side doesn't mix in.
fn block_colour(x: i32, y: i32) -> vec3<f32> {
    let hs = half_size();
    let px = look[pixels_base() + u32(y) * hs.x + u32(x)];
    let q = vec2(2 * x, 2 * y);
    var sum = frame_linear(q);
    var count = 1.0;
    let near = 0.03 * px.x + 1.0;
    if (abs(px.y - px.x) < near) {
        sum += frame_linear(q + vec2(1, 0));
        count += 1.0;
    }
    if (abs(px.z - px.x) < near) {
        sum += frame_linear(q + vec2(0, 1));
        count += 1.0;
    }
    if (abs(px.w - px.x) < near) {
        sum += frame_linear(q + vec2(1, 1));
        count += 1.0;
    }
    return sum / count;
}

// On the plain frame: keeps each point's colour. Its distance comes with the
// next frame's, one game step later (`look_at`, p.plain 2): the depth seen at
// the plain frame's present is often the frame before's, the fullbright frame
// drawing differently, a long step back (walls facing the camera then missed).
@compute @workgroup_size(8, 8)
fn plain_keep(@builtin(global_invocation_id) id: vec3<u32>) {
    let hs = half_size();
    if (id.x >= hs.x || id.y >= hs.y) {
        return;
    }
    let i = id.y * hs.x + id.x;
    // All four pixels: the distances here are stale too, so they can't pick.
    let q = vec2(2 * i32(id.x), 2 * i32(id.y));
    let c = frame_linear(q) + frame_linear(q + vec2(1, 0)) + frame_linear(q + vec2(0, 1)) + frame_linear(q + vec2(1, 1));
    look[plain_base() + i] = vec4(c * 0.25, 0.0);
}

// The plain frame's colour of the surface at `w` in the map, `z` units ahead
// of this frame's camera, from the plain points around where it was seen
// there, those at its distance only; w how much of them matched (0 where the
// plain frame didn't see it: it came out from behind something, from the
// picture's edge, or moved; under 1 at an edge).
fn plain_colour(w: vec3<f32>) -> vec4<f32> {
    let cam = plain_camera();
    let t = look[cam + 3u];
    if (t.z == 0.0) {
        return vec4(0.0);
    }
    let r0 = look[cam];
    let r1 = look[cam + 1u];
    let r2 = look[cam + 2u];
    let rel = w - vec3(r0.w, r1.w, r2.w);
    let z = dot(rel, r2.xyz);
    if (z < 8.0) {
        return vec4(0.0);
    }
    let sx = dot(rel, r0.xyz) / (z * t.x);
    let sy = dot(rel, r1.xyz) / (z * t.y);
    let hs = vec2<i32>(half_size());
    let at = vec2(((sx + 1.0) * 0.5 * f32(p.width) - 0.5) * 0.5, ((1.0 - sy) * 0.5 * f32(p.height) - 0.5) * 0.5);
    let b = vec2<i32>(floor(at));
    let f = at - floor(at);
    var sum = vec3(0.0);
    var weight = 0.0;
    var all = 0.0;
    for (var k = 0; k < 4; k++) {
        let q = b + vec2(k % 2, k / 2);
        if (any(q < vec2(0)) || any(q >= hs)) {
            continue;
        }
        let s = look[plain_base() + u32(q.y * hs.x + q.x)];
        let wx = select(1.0 - f.x, f.x, k % 2 == 1);
        let wy = select(1.0 - f.y, f.y, k / 2 == 1);
        all += wx * wy + 1e-3;
        if (abs(s.w - z) < 0.03 * z + 1.0) {
            sum += s.rgb * (wx * wy + 1e-3);
            weight += wx * wy + 1e-3;
        }
    }
    if (weight < 0.05) {
        return vec4(0.0);
    }
    return vec4(sum / weight, weight / all);
}

// The light on the surface at `w` facing `n` where the plain frame missed it,
// borrowed from a point beside it the plain frame saw on the same surface (on
// its plane, near), lit as this frame shows that point; w 1 if one was found.
// The plain frame is drawn as the shutter opens: as the camera turns, the
// later blended frames see past its edge, where the open surfaces' average
// left sunlit walls gold (a strip along the picture's edge).
fn borrowed_light(w: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let cam = plain_camera();
    let t = look[cam + 3u];
    if (t.z == 0.0) {
        return vec4(0.0);
    }
    let r0 = look[cam];
    let r1 = look[cam + 1u];
    let r2 = look[cam + 2u];
    let eye = vec3(r0.w, r1.w, r2.w);
    let rel = w - eye;
    let pz = dot(rel, r2.xyz);
    if (pz < 8.0) {
        return vec4(0.0);
    }
    let hs = vec2<i32>(half_size());
    let at = round(vec2(((dot(rel, r0.xyz) / (pz * t.x) + 1.0) * 0.5 * f32(p.width) - 0.5) * 0.5, ((1.0 - dot(rel, r1.xyz) / (pz * t.y)) * 0.5 * f32(p.height) - 0.5) * 0.5));
    let edge = clamp(at, vec2(0.0), vec2<f32>(hs - 1));
    // Only past the edge (inside, thin leaves and far points matched their
    // neighbours by chance: trees and a far temple darkened): the edge's
    // point there and a few further in.
    let inward = vec2<i32>(sign(edge - at));
    if (all(inward == vec2(0))) {
        return vec4(0.0);
    }
    let ax = camera_axes();
    let me = vec3(p.eye_x, p.eye_y, p.eye_z);
    let z = dot(w - me, ax.forward);
    var best = vec4(0.0);
    var nearest = 0.2 * z + 16.0;
    for (var k = 0; k < 4; k++) {
        let q = clamp(vec2<i32>(edge) + inward * (k * k), vec2(0), hs - 1);
        let s = look[plain_base() + u32(q.y * hs.x + q.x)];
        if (s.w <= 0.0 || s.w > SKY || dot(s.rgb, LUMA) < 0.015) {
            continue;
        }
        let u = (f32(2 * q.x) + 0.5) / f32(p.width) * 2.0 - 1.0;
        let v = 1.0 - (f32(2 * q.y) + 0.5) / f32(p.height) * 2.0;
        let at_map = eye + s.w * (r0.xyz * u * t.x + r1.xyz * v * t.y + r2.xyz);
        let d = at_map - w;
        if (abs(dot(d, n)) > 0.02 * z + 2.0 || length(d) >= nearest) {
            continue;
        }
        // Where this frame shows that point: it must be in sight here.
        let c = at_map - me;
        let cz = dot(c, ax.forward);
        if (cz < 8.0) {
            continue;
        }
        let h = vec2<i32>(round(vec2(((dot(c, ax.right) / (cz * p.tan_x) + 1.0) * 0.5 * f32(p.width) - 0.5) * 0.5, ((1.0 - dot(c, ax.up) / (cz * p.tan_y)) * 0.5 * f32(p.height) - 0.5) * 0.5)));
        if (any(h < vec2(0)) || any(h >= hs) || abs(view_pos(h.x, h.y).z - cz) > 0.03 * cz + 1.0) {
            continue;
        }
        nearest = length(d);
        best = vec4(min(block_colour(h.x, h.y) / max(s.rgb, vec3(0.02)), vec3(8.0)), 1.0);
    }
    return best;
}

// How much sky is near a sheltered point at `w` facing `n`: six points turned
// per pixel and frame, 32 to 160 units around it, open or not; under a tree's
// leaves counts as open (the grey sky comes through a crown, the sun under it
// stayed: trunks and the ground gold).
fn sky_near(w: vec3<f32>, n: vec3<f32>, x: i32, y: i32) -> f32 {
    let base = w.xy + n.xy * 1.5 * p.sky_cell;
    let noise = fract(52.9829189 * fract(0.06711056 * f32(x) + 0.00583715 * f32(y)));
    let turn = (noise + f32(p.frame % 64u) * 0.618034) * 6.2831853;
    var near = 0.0;
    for (var k = 0u; k < 6u; k++) {
        let a = turn + f32(k) * 2.3999632;
        let r = 32.0 + 128.0 * (f32(k) + 0.5) / 6.0;
        let at = base + vec2(cos(a), sin(a)) * r;
        let h = shelter(at.x, at.y);
        if (h == OPEN || w.z >= f32(h) - 2.0 || leafy(at.x, at.y, h)) {
            near += 1.0 / 6.0;
        }
    }
    return near;
}

// The light on a point (half-resolution x, y) at `w` in the map facing `n`
// under `open` sky: the game's over the plain colour, per channel; and how to
// change it for the overcast (rgb, the picture is multiplied by it). The grey
// sky's light is the open surfaces' average (so the picture keeps its
// brightness), more on surfaces facing up than on walls. Returns the light
// (rgb) and how far it can be trusted (w, 0-1: not in the plain frame, at an
// edge or on a near-black material, where the ratio runs wild), and writes
// the change and how far it is trusted: past the plain frame's edge the light
// of the point it saw beside it (`borrowed_light`); where the light still
// can't be trusted the open surfaces' average change, at 0.8 of its tint (all of it gave a
// shaded wall a teal cast, half left doorways' sides gold); the recording
// prefers trusted neighbours there.
fn overcast(i: u32, x: i32, y: i32, w: vec3<f32>, n: vec3<f32>, open: f32) -> vec4<f32> {
    let kept = look[overcast_kept()];
    let plain = plain_colour(w);
    // How much the grey sky reaches: open sky, or for a sheltered point near an
    // opening (under an arch, a doorway's sides) a share by how much sky is near.
    var near = 0.0;
    var reach = open;
    if (p.overcast > 0.0 && open < 1.0) {
        near = sky_near(w, n, x, y);
        reach = max(open, (1.0 - open) * smoothstep(0.0, 0.5, near));
    }
    let average = max(dot(kept.rgb, LUMA), 1e-3);
    let fallback = mix(vec3(1.0), average * mix(vec3(1.0), kept.rgb / average, 0.8), reach * p.overcast);
    // Per channel and unclamped: a low sun is so orange that any limit on the
    // light's tint left the walls olive.
    var light = vec3(0.0);
    var trust = 0.0;
    if (plain.w > 0.0) {
        light = min(block_colour(x, y) / max(plain.rgb, vec3(0.02)), vec3(8.0));
        trust = smoothstep(0.6, 1.0, plain.w) * smoothstep(0.015, 0.06, dot(plain.rgb, LUMA));
    }
    // How far the change below replaces the fallback: all of it with a
    // neighbour's light, which the recording still trusts less than a point's own.
    var known = trust;
    if (trust < 1.0) {
        let lent = borrowed_light(w, n);
        if (lent.w > 0.0) {
            light = mix(lent.rgb, light, trust);
            known = 1.0;
            trust = max(trust, 0.7);
        }
    }
    if (known == 0.0) {
        look[relight_base() + i] = vec4(fallback, 0.0);
        return vec4(0.0);
    }
    var change = vec3(1.0);
    if (p.overcast > 0.0 && kept.w > 0.0) {
        let sky = grey_sky(kept.w, n);
        var lit = mix(light, sky, p.overcast * open);
        if (open < 1.0) {
            lit = mix(lit, sky * (0.3 + 0.4 * near), p.overcast * (1.0 - open) * smoothstep(0.0, 0.5, near));
        }
        // At most 4x, scaled evenly: capping each channel left a deep
        // shadow's orange bounce in and multiplied it (doorways' sides gold).
        change = lit / max(light, vec3(0.02));
        change *= min(1.0, 4.0 / max(max(change.r, change.g), max(change.b, 1e-4)));
    }
    look[relight_base() + i] = vec4(mix(fallback, change, known), trust);
    return vec4(light, trust);
}

// The grey sky's light on a surface facing `n`, the open surfaces' average
// light being `average`: more on surfaces facing up than on walls, slightly cool.
fn grey_sky(average: f32, n: vec3<f32>) -> vec3<f32> {
    return vec3(0.96, 1.0, 1.05) * average * (0.6 + 0.4 * n.z) / 0.8;
}

// In `follow`, over a 32x32 grid: the open surfaces' average light and
// change (from the frame before's points), followed over ~1 s.
fn overcast_sums(li: u32) -> vec4<f32> {
    let hs = half_size();
    var acc = vec4(0.0);
    for (var k = 0u; k < 4u; k++) {
        let g = li * 4u + k;
        let x = (g % 32u) * hs.x / 32u + hs.x / 64u;
        let y = (g / 32u) * hs.y / 32u + hs.y / 64u;
        let wv = look[p.weather_base + y * hs.x + x];
        if (wv.w > 0.0 && wv.x > 0.0) {
            acc += vec4(wv.w * wv.x, 0.0, 0.0, wv.x);
        }
    }
    return acc;
}

fn change_sums(li: u32) -> vec4<f32> {
    let hs = half_size();
    var acc = vec4(0.0);
    for (var k = 0u; k < 4u; k++) {
        let g = li * 4u + k;
        let x = (g % 32u) * hs.x / 32u + hs.x / 64u;
        let y = (g / 32u) * hs.y / 32u + hs.y / 64u;
        let i = y * hs.x + x;
        let wv = look[p.weather_base + i];
        if (wv.w > 0.0 && wv.x > 0.5) {
            acc += vec4(look[relight_base() + i].rgb, 1.0);
        }
    }
    return acc;
}
