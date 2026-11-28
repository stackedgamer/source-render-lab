// Path trails (trails.rs): each runner's path drawn into every blended game
// frame as a lit tube in the world, hidden behind what the game's depth says is
// nearer, so walls hide it and the blur streaks it like the world.
//
// One draw per runner: an instance per segment (two recorded ticks), its
// screen-space box covering the tube; the fragment finds how near its view ray
// passes the segment and how far the segment is, and compares that with the
// game's depth. Jump markers: a ring on the ground where a jump left it, one
// instance each. Written premultiplied into a picture the blend adds over the
// frame (nv12.wgsl), joined with MAX so where segments overlap nothing doubles.

struct Params {
    origin: vec4<f32>, // the camera, w = tan of half the horizontal field of view
    right: vec4<f32>,  // w = tan of half the vertical one
    up: vec4<f32>,     // w = the near plane
    fwd: vec4<f32>,    // w = the picture's width in pixels
    colour: vec4<f32>, // the runner's (linear), w = the picture's height
    head: f32,         // where the runner is, as a point index (with its fraction) from `base`
    base: u32,         // the runner's first point in `pts` (markers: its first jump)
    count: u32,        // its points
    rate: f32,         // ticks per second
    radius: f32,       // half the line's width, in game units
    glow: f32,         // the halo's strength, 0 none
    behind: f32,       // seconds shown behind the runner (and faded over)
    ahead: f32,        // seconds shown ahead, dimmer
    flags: u32,        // 1 fade behind, 2 colour by speed, 4 markers
    slow: f32,         // speeds coloured from here (blue)...
    fast: f32,         // ...to here (red), units a second
    ring: f32,         // a marker's radius, units
}

var<immediate> p: Params;
@group(0) @binding(0) var depth_ms: texture_depth_multisampled_2d;
@group(0) @binding(1) var depth_one: texture_depth_2d;
// Per point: x, y, z (at the trail's height), its speed (negative: a teleport
// ends here, no segment to it); after them per jump: x, y, z of the feet, its
// point (with its fraction), then its speed.
@group(0) @binding(2) var<storage, read> pts: array<vec4<f32>>;

struct Out {
    @builtin(position) pos: vec4<f32>,
    // The segment's ends in view space (markers: the ring's centre and the ground's normal).
    @location(0) @interpolate(flat) a: vec3<f32>,
    @location(1) @interpolate(flat) b: vec3<f32>,
    // Ages (s) and speeds at both ends.
    @location(2) @interpolate(flat) ages: vec2<f32>,
    @location(3) @interpolate(flat) speeds: vec2<f32>,
}

fn to_view(w: vec3<f32>) -> vec3<f32> {
    let d = w - p.origin.xyz;
    return vec3(dot(d, p.right.xyz), dot(d, p.up.xyz), dot(d, p.fwd.xyz));
}

fn to_pixels(v: vec3<f32>) -> vec2<f32> {
    let u = v.x / (v.z * p.origin.w);
    let w = v.y / (v.z * p.right.w);
    return vec2((u + 1.0) * 0.5 * p.fwd.w, (1.0 - w) * 0.5 * p.colour.w);
}

fn culled() -> Out {
    var o: Out;
    o.pos = vec4(2.0, 2.0, 0.5, 1.0);
    return o;
}

fn age_of(i: f32) -> f32 {
    return (p.head - i) / p.rate;
}

// How far the halo reaches, in radii.
fn reach() -> f32 {
    return select(1.0, 4.0, p.glow > 0.0);
}

// The six corners of a box round two points on screen, `r` pixels out.
fn corner(vi: u32, pa: vec2<f32>, pb: vec2<f32>, r: f32) -> vec4<f32> {
    var dir = pb - pa;
    let len = length(dir);
    dir = select(vec2(1.0, 0.0), dir / len, len > 1e-3);
    let n = vec2(-dir.y, dir.x);
    let ends = array<f32, 6>(0.0, 1.0, 1.0, 0.0, 1.0, 0.0);
    let sides = array<f32, 6>(-1.0, -1.0, 1.0, -1.0, 1.0, 1.0);
    let e = ends[vi];
    let at = select(pa - dir * r, pb + dir * r, e > 0.5) + n * sides[vi] * r;
    // WGSL's clip space has y up (naga turns it into Vulkan's).
    return vec4(at.x / p.fwd.w * 2.0 - 1.0, 1.0 - at.y / p.colour.w * 2.0, 0.5, 1.0);
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> Out {
    if ((p.flags & 4u) != 0u) {
        return marker(vi, ii);
    }
    if (ii + 1u >= p.count) {
        return culled();
    }
    let qa = pts[p.base + ii];
    let qb = pts[p.base + ii + 1u];
    var ages = vec2(age_of(f32(ii)), age_of(f32(ii + 1u)));
    if (qb.w < 0.0 || min(ages.x, ages.y) > p.behind || max(ages.x, ages.y) < -p.ahead) {
        return culled();
    }
    var a = to_view(qa.xyz);
    var b = to_view(qb.xyz);
    let near = p.up.w + 1.0;
    if (a.z < near && b.z < near) {
        return culled();
    }
    // Cut at the near plane, the ages with it.
    if (a.z < near) {
        let s = (near - a.z) / (b.z - a.z);
        a = mix(a, b, s);
        ages.x = mix(ages.x, ages.y, s);
    } else if (b.z < near) {
        let s = (near - b.z) / (a.z - b.z);
        b = mix(b, a, s);
        ages.y = mix(ages.y, ages.x, s);
    }
    let focal = p.fwd.w / (2.0 * p.origin.w);
    let r = p.radius * reach() * focal / min(a.z, b.z) + 2.0;
    var o: Out;
    o.pos = corner(vi, to_pixels(a), to_pixels(b), r);
    o.a = a;
    o.b = b;
    o.ages = ages;
    o.speeds = vec2(abs(qa.w), abs(qb.w));
    return o;
}

fn marker(vi: u32, ii: u32) -> Out {
    let j = pts[p.base + 2u * ii];
    let age = age_of(j.w);
    if (age > p.behind || age < -p.ahead) {
        return culled();
    }
    let c = to_view(j.xyz + vec3(0.0, 0.0, 1.0));
    let span = p.ring + p.radius * 2.0;
    if (c.z < p.up.w + span) {
        return culled();
    }
    let focal = p.fwd.w / (2.0 * p.origin.w);
    let pc = to_pixels(c);
    var o: Out;
    o.pos = corner(vi, pc, pc, span * focal / (c.z - span) + 2.0);
    o.a = c;
    o.b = vec3(p.right.z, p.up.z, p.fwd.z);
    o.ages = vec2(age, age);
    let speed = pts[p.base + 2u * ii + 1u].x;
    o.speeds = vec2(speed, speed);
    return o;
}

// Blue through cyan, green and yellow to red.
fn by_speed(k: f32) -> vec3<f32> {
    let stops = array<vec3<f32>, 5>(vec3(0.02, 0.1, 1.0), vec3(0.0, 0.8, 1.0), vec3(0.05, 1.0, 0.1), vec3(1.0, 0.85, 0.0), vec3(1.0, 0.04, 0.02));
    let x = clamp(k, 0.0, 1.0) * 4.0;
    let i = min(u32(x), 3u);
    return mix(stops[i], stops[i + 1u], x - f32(i));
}

fn shade(in: Out, scene: f32) -> vec4<f32> {
    let u = in.pos.x / p.fwd.w * 2.0 - 1.0;
    let v = 1.0 - in.pos.y / p.colour.w * 2.0;
    let d = vec3(u * p.origin.w, v * p.right.w, 1.0);
    var dist: f32;
    var at: vec3<f32>;
    var s = 0.0;
    var line_r = p.radius;
    if ((p.flags & 4u) != 0u) {
        // The ray meets the ground's plane; how far from the ring's line.
        let n = in.b;
        let t = dot(in.a, n) / dot(d, n);
        if (t <= 0.0) {
            discard;
        }
        at = d * t;
        dist = abs(length(at - in.a) - p.ring);
        line_r = max(p.radius * 0.6, 1.0);
    } else {
        // The nearest the ray comes to the segment.
        let e = in.b - in.a;
        let a = dot(d, d);
        let b = dot(d, e);
        let c = dot(e, e);
        let den = b * b - a * c;
        if (abs(den) > 1e-6 * a * c) {
            s = clamp((dot(e, in.a) * a - dot(d, in.a) * b) / den, 0.0, 1.0);
        }
        let seg = in.a + e * s;
        let t = max(dot(d, seg) / a, 0.0);
        at = seg;
        dist = length(d * t - seg);
    }
    let age = mix(in.ages.x, in.ages.y, s);
    if (age > p.behind || age < -p.ahead) {
        discard;
    }
    // Hidden behind what the game drew nearer, softly over a few units.
    let shown = 1.0 - smoothstep(0.0, 6.0, at.z - scene);
    if (shown <= 0.0) {
        discard;
    }
    let pixel = at.z * 2.0 * p.origin.w / p.fwd.w;
    let core = 1.0 - smoothstep(line_r - pixel * 0.5, line_r + pixel * 0.75, dist);
    let halo = p.glow * pow(1.0 - smoothstep(line_r, line_r * reach(), dist), 2.0);
    var alpha = core + (1.0 - core) * halo * 0.7;
    if (age < 0.0) {
        alpha *= 0.35;
    } else if ((p.flags & 1u) != 0u) {
        alpha *= 1.0 - smoothstep(0.0, 1.0, age / max(p.behind, 1e-3));
    }
    alpha *= shown;
    var rgb = p.colour.rgb;
    if ((p.flags & 2u) != 0u) {
        rgb = by_speed((mix(in.speeds.x, in.speeds.y, s) - p.slow) / max(p.fast - p.slow, 1.0));
    }
    // The core runs toward white, as a bright line does.
    rgb = mix(rgb, vec3(1.0), core * 0.35);
    return vec4(rgb * alpha, alpha);
}

fn distance(d: f32) -> f32 {
    return p.up.w / max(1.0 - d, 1e-6);
}

@fragment
fn fs_ms(in: Out) -> @location(0) vec4<f32> {
    return shade(in, distance(textureLoad(depth_ms, vec2<i32>(in.pos.xy), 0)));
}

@fragment
fn fs_one(in: Out) -> @location(0) vec4<f32> {
    return shade(in, distance(textureLoad(depth_one, vec2<i32>(in.pos.xy), 0)));
}
