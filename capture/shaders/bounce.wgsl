// Bounced light (docs/capture.md): appended to nv12.wgsl by build.rs, whose
// bindings, Params and helpers it uses; `add_bounce` is called from its `pixel`.

// Bounced light, once per video frame on the blended frame, at half
// resolution, with each point's surface from the last blended game frame's
// depth (depth.wgsl): each point gathers the colour of nearby surfaces that
// face it (one bounce, no shadowing), so a lit orange wall tints the grey
// floor next to it. Parts of the `dof` buffer: 4 the blended frame, 5 the
// bounced light, 6 the same smoothed.
const SKY_Z: f32 = 1e6;

fn points() -> u32 {
    return half_w() * half_h();
}

// The camera: tan_x, tan_y (depth.wgsl `follow`).
fn camera() -> vec4<f32> {
    return look[points() + 3u];
}

// A point's surface: the direction it faces (x right, y up, z ahead), w its distance.
fn surface(q: vec2<i32>) -> vec4<f32> {
    let c = clamp(q, vec2(0), vec2(i32(half_w()) - 1, i32(half_h()) - 1));
    return look[points() + 4u + u32(c.y) * half_w() + u32(c.x)];
}

// Where a half-resolution point's surface is, in game units from the camera.
fn place(q: vec2<i32>, z: f32) -> vec3<f32> {
    let cam = camera();
    let u = (f32(2 * q.x) + 0.5) / f32(p.width) * 2.0 - 1.0;
    let v = 1.0 - (f32(2 * q.y) + 0.5) / f32(p.height) * 2.0;
    return vec3(u * cam.x * z, v * cam.y * z, z);
}

fn half_colour(q: vec2<i32>) -> vec3<f32> {
    let c = clamp(q, vec2(0), vec2(i32(half_w()) - 1, i32(half_h()) - 1));
    return dof[4u * points() + u32(c.y) * half_w() + u32(c.x)].rgb;
}

@compute @workgroup_size(8, 8)
fn bounce_down(@builtin(global_invocation_id) id: vec3<u32>) {
    let hw = half_w();
    if (id.x >= hw || id.y >= half_h()) {
        return;
    }
    let x = min(id.x * 2u, p.width - 2u);
    let y = min(id.y * 2u, p.height - 2u);
    let c = acc[y * p.width + x].rgb + acc[y * p.width + x + 1u].rgb + acc[(y + 1u) * p.width + x].rgb
        + acc[(y + 1u) * p.width + x + 1u].rgb;
    dof[4u * points() + id.y * hw + id.x] = vec4(c * 0.25, 0.0);
}

const BOUNCE_TAPS: u32 = 16u;

fn bounced_light(q: vec2<i32>, c: vec3<f32>, n: vec3<f32>, noise: f32) -> vec3<f32> {
    let hh = f32(half_h());
    let rp = min(p.bounce_radius * hh * 0.5 / (camera().y * c.z), hh * 0.15);
    if (rp < 1.0) {
        return vec3(0.0);
    }
    let r2 = p.bounce_radius * p.bounce_radius;
    var sum = vec3(0.0);
    for (var k = 0u; k < BOUNCE_TAPS; k++) {
        let t = (f32(k) + 0.5) / f32(BOUNCE_TAPS);
        let a = (noise + f32(k) * 0.618034) * 6.2831853;
        let sq = q + vec2<i32>(round(vec2(cos(a), sin(a)) * rp * sqrt(t)));
        let g = surface(sq);
        if (g.w > SKY_Z) {
            continue;
        }
        let v = place(sq, g.w) - c;
        let d2 = dot(v, v);
        let dir = v * inverseSqrt(d2 + 1e-4);
        // Each tap stands for a share of the disc's area (radius^2 / taps),
        // lighting this point by cos x cos / distance^2.
        // Capped near the point, else inside corners (where the two surfaces
        // gather from each other at no distance) light up as bright seams.
        let near = r2 / (d2 + 0.25 * r2);
        let w = max(dot(n, dir), 0.0) * max(dot(g.xyz, -dir), 0.0) * near * max(1.0 - d2 / r2, 0.0);
        sum += half_colour(sq) * w;
    }
    // Scaled so strength 1 shows: the taps see a disc, not the whole hemisphere.
    return sum * (2.0 / f32(BOUNCE_TAPS));
}

@compute @workgroup_size(8, 8)
fn bounce_gather(@builtin(global_invocation_id) id: vec3<u32>) {
    let hw = half_w();
    if (id.x >= hw || id.y >= half_h()) {
        return;
    }
    let q = vec2<i32>(id.xy);
    let g = surface(q);
    var light = vec3(0.0);
    if (g.w < SKY_Z) {
        let noise = fract(52.9829189 * fract(0.06711056 * f32(id.x) + 0.00583715 * f32(id.y)));
        light = bounced_light(q, place(q, g.w), g.xyz, noise);
    }
    dof[5u * points() + id.y * hw + id.x] = vec4(light, 0.0);
}

// Smoothed over 5x5 points, only across the same surface (near in distance
// and facing the same way), so the gathering's grain goes and edges stay.
@compute @workgroup_size(8, 8)
fn bounce_smooth(@builtin(global_invocation_id) id: vec3<u32>) {
    let hw = half_w();
    let hh = half_h();
    if (id.x >= hw || id.y >= hh) {
        return;
    }
    let q = vec2<i32>(id.xy);
    let me = surface(q);
    var light = vec4(0.0);
    var weight = 0.0;
    for (var dy = -2; dy <= 2; dy++) {
        for (var dx = -2; dx <= 2; dx++) {
            let o = q + vec2(dx, dy);
            if (o.x < 0 || o.y < 0 || o.x >= i32(hw) || o.y >= i32(hh)) {
                continue;
            }
            let s = surface(o);
            let near = exp(-abs(s.w - me.w) / (0.03 * me.w + 1.0));
            let w = near * pow(max(dot(s.xyz, me.xyz), 0.0), 8.0) + select(0.0, 1e-3, dx == 0 && dy == 0);
            light += dof[5u * points() + u32(o.y) * hw + u32(o.x)] * w;
            weight += w;
        }
    }
    dof[6u * points() + id.y * hw + id.x] = light / weight;
}

// The smoothed light at a full-size pixel: of the four half-resolution
// points around it, mostly those whose colour is like the pixel's, so light
// gathered on one side of an edge doesn't bleed across it as a seam.
fn bounce_at(b: vec3<f32>, x: u32, y: u32) -> vec3<f32> {
    let hw = half_w();
    let x0 = x / 2u;
    let y0 = y / 2u;
    let x1 = min(x0 + (x & 1u), hw - 1u);
    let y1 = min(y0 + (y & 1u), half_h() - 1u);
    let me = dot(b, vec3(0.2126, 0.7152, 0.0722));
    var sum = vec3(0.0);
    var weight = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let j = select(y0, y1, k >= 2u) * hw + select(x0, x1, (k & 1u) == 1u);
        let c = dot(dof[4u * points() + j].rgb, vec3(0.2126, 0.7152, 0.0722));
        let w = 1.0 / (1e-3 + abs(c - me) / (me + 0.02));
        sum += dof[6u * points() + j].rgb * w;
        weight += w;
    }
    return sum / weight;
}

// Into the blended frame (linear light), tinted by the surface's own colour
// (its hue, as bright as a lit surface; near black stays dark).
fn add_bounce(b: vec3<f32>, x: u32, y: u32) -> vec3<f32> {
    let tint = min(b / max(max(b.r, max(b.g, b.b)), 0.04), vec3(1.0)) * 0.75;
    let light = p.bounce_light * bounce_at(b, x, y) * tint;
    if ((p.look & 64u) != 0u) {
        return light;
    }
    return b + light;
}
