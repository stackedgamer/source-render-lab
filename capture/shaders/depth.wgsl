// The game's depth (docs/capture.md): `depth_ms` / `depth_one` read the copied
// depth buffer, one sample per pixel (MSAA on / off), into a float buffer, and
// with `colour` set the presented frame packed as RGBA8 after it, so both can
// be saved as pictures. With `half` set they instead write the distance at
// half resolution (one sample per 2x2 pixels), from which `follow` updates the
// values kept from frame to frame (the depth of field's focus, the haze's
// colour) and `look` works out, per half-resolution point, ambient occlusion
// (how much of the light around it nearby surfaces block, 1 = none), the
// haze's amount, the depth of field's blur size and whether it is sky (for
// the light shafts); the recording interpolates them up. `follow` also places
// the sun on screen for the light shafts. For bounced light `look_at` also
// keeps each point's surface (its direction and distance) and `follow` the
// camera, for the recording's passes on the blended frame. For motion blur's
// gap fill `look_at` works out how far each point moved on screen since the
// game frame before, from its distance and the camera's motion (gap.rs).
// For weather `look_at` works out how open the sky is over each point and the
// light the game's own picture shows there, `snow_pixels` how much snow lies on
// each pixel (docs/weather.md).

struct Params {
    width: u32,
    height: u32,
    colour: u32,
    half: u32,
    // The camera: tangents of half the field of view, near plane in game
    // units, pitch in radians (down positive).
    tan_x: f32,
    tan_y: f32,
    near: f32,
    pitch: f32,
    // Ambient occlusion: the radius it looks within (units), its strength (0
    // off), and a frame count that turns the sample pattern so the blur
    // samples average its noise.
    ao_radius: f32,
    ao_strength: f32,
    frame: u32,
    // The frame's view returns linear values.
    srgb: u32,
    // Haze: density (0 off), start (units), a fixed linear colour (r < 0:
    // follow the sky's), and how fast the sky's colour is followed per read.
    haze_density: f32,
    haze_start: f32,
    haze_r: f32,
    haze_g: f32,
    haze_b: f32,
    sky_rate: f32,
    // Depth of field: the largest blur radius in half-resolution pixels (0
    // off), the focus distance (0: what is at the screen centre), how fast
    // the focus follows it per read.
    dof_radius: f32,
    dof_focus: f32,
    focus_rate: f32,
    // The camera's yaw in radians (0 along +x, left positive), and the light
    // shafts: toward the sun in the map's coordinates (z up), on (1) or off.
    yaw: f32,
    sun_x: f32,
    sun_y: f32,
    sun_z: f32,
    shafts: u32,
    // Bounced light: on (1) or off.
    bounce: u32,
    // The camera's roll in radians (Source's: the picture turned clockwise).
    roll: f32,
    // Motion blur's gap fill: on (1) or off.
    gap: u32,
    // The camera's position in the map (the clock's).
    eye_x: f32,
    eye_y: f32,
    eye_z: f32,
    // The map's open-sky grid (capture/src/depth/open_sky.rs): the first
    // cell's corner, the cell's side in units, columns, rows.
    sky_x0: f32,
    sky_y0: f32,
    sky_cell: f32,
    sky_w: u32,
    sky_h: u32,
    // Where the weather's per-point values start in `look`; 0: weather off.
    weather_base: u32,
    // How much snow lies, 0-1, at this frame (it can build up over the recording).
    snow: f32,
    // The overcast sky, 0-1 (overcast.wgsl), and whether the plain frame's
    // parts are in `look` (1; 2: this frame's distances are the plain frame's).
    overcast: f32,
    plain: u32,
    // Falling snow or rain (falling.wgsl): 0 none, 1 snow, 2 rain; how many
    // (1 the usual); the wind (units a second); their moment (seconds) and
    // camera (rain's pulled toward the shutter's middle: position, pitch, yaw,
    // roll); where each point's coverage goes in `look`.
    falling: u32,
    fall_amount: f32,
    wind_x: f32,
    wind_y: f32,
    fall_time: f32,
    fall_x: f32,
    fall_y: f32,
    fall_z: f32,
    fall_pitch: f32,
    fall_yaw: f32,
    fall_roll: f32,
    falling_base: u32,
    // The far plane in game units (the clock's, else Source's usual).
    far: f32,
    // Where the players' places start in `look` (settled.wgsl `in_player`), 0 without weather.
    players_base: u32,
    // Where the kept settled snow starts in `look` (settled.wgsl `kept_snow`), 0 without weather.
    snow_keep: u32,
    // 0: snow worked out whole, 1: and kept, 2: carried from the kept (params.rs `SnowPass`).
    snow_pass: u32,
    // Christmas lights (decor.wgsl): how many strings hang, 0-1 (0 none);
    // their moment (seconds), for twinkling; where each point's go in `look`.
    lights: f32,
    decor_time: f32,
    decor_base: u32,
    // How much of the sky overhead the haze covers (0: clear above the horizon, 1: all of it).
    haze_sky: f32,
    // The 3D skybox's scenery: how many units of the world one of its
    // miniature's stands for in the haze (1 its own size, up to the
    // sky_camera's scale: its real distance); 0: taken as sky.
    skybox_reach: f32,
    // The 3D skybox's sky_camera's scale (0: no 3D skybox).
    skybox_scale: f32,
}

var<immediate> p: Params;
@group(0) @binding(0) var ms: texture_depth_multisampled_2d;
@group(0) @binding(1) var one: texture_depth_2d;
@group(0) @binding(2) var<storage, read_write> dst: array<f32>;
@group(0) @binding(3) var frame: texture_2d<f32>;
// Per half-resolution point (occlusion, haze amount, signed blur radius: near
// negative, 1 if sky), then values kept between frames: the haze colour (rgb,
// w = 1 once the sky was seen), the focus (x = 1 / distance, y = 1 once set)
// and the sun on screen (x, y from -1 to 1, y up; z how much the shafts show);
// with bounced light then the camera (tan_x, tan_y) and per point its
// surface (the direction it faces, x right, y up, z ahead; w its distance).
// With the gap fill then (`gap_base`) the camera's motion since the frame
// before (gap.rs `header`, 4 vec4s) and per point how far it moved on screen
// since then (x right, y down, in full-resolution pixels; z its distance).
// With depth of field or weather then (`pixels_base`) per point its 2x2 pixels'
// distances; with weather their other surfaces (`other_base`) and settled snow
// (`snow_pixels_base`), then (weather_base) per point how open the sky is over
// it from the map's open-sky grid (binding 5), whether it is in a tree's crown,
// and the snow's light.
// With the plain frame then the overcast's parts (overcast.wgsl `relight_base`).
@group(0) @binding(4) var<storage, read_write> look: array<vec4<f32>>;
// The open-sky grid's heights, two to a word (the first in the low half),
// OPEN where nothing shelters the cell.
@group(0) @binding(5) var<storage, read> sky: array<u32>;
// The 3D skybox's depth (track.rs `sky_due`), as bindings 0 and 1; the
// scene's own where there is none this frame (then no scenery is found).
@group(0) @binding(6) var sky_ms: texture_depth_multisampled_2d;
@group(0) @binding(7) var sky_one: texture_depth_2d;

// The half-resolution grid ambient occlusion works on.
fn half_size() -> vec2<u32> {
    return vec2((p.width + 1u) / 2u, (p.height + 1u) / 2u);
}

// D3D9 depth: d = f/(f-n) (1 - n/z), so z = n / (1 - d (f-n)/f); taking the
// far plane as endless put points a few percent too far (35 units at 1000),
// which the settled snow's heights can't take. The sky and anything cleared
// (d = 1) land millions of units away.
fn distance(d: f32) -> f32 {
    if (d >= 1.0) {
        return p.near * 1e6;
    }
    return p.near / max(1.0 - d * (1.0 - p.near / p.far), 1e-6);
}

// A half-resolution point's distance. Where the world shows sky but the 3D
// skybox drew something, the sky's plus the skybox's own distance (in its
// miniature's units): haze reads it (`scenery`), everything else takes it as
// sky.
fn scene_distance(d: f32, sky_d: f32) -> f32 {
    if (d >= 1.0 && sky_d < 1.0) {
        return p.near * 1e6 + distance(sky_d);
    }
    return distance(d);
}

// The skybox scenery's distance in its miniature's units at a point whose
// z is `z`; 0 for the sky itself and anything in the world.
fn scenery(z: f32) -> f32 {
    return max(z - p.near * 1e6, 0.0);
}

// The depth pixel a half-resolution point reads: the top left of its 2x2.
fn half_source(id: vec2<u32>) -> vec2<i32> {
    return vec2<i32>(min(id * 2u, vec2(p.width - 1u, p.height - 1u)));
}

// The bottom right pixel of the 2x2 whose top left is `q`, kept on the picture.
fn block_corner(q: vec2<i32>) -> vec2<i32> {
    return min(q + 1, vec2(i32(p.width) - 1, i32(p.height) - 1));
}

fn store(id: vec2<u32>, d: f32) {
    let i = id.y * p.width + id.x;
    dst[i] = d;
    if (p.colour != 0u) {
        let c = textureLoad(frame, vec2<i32>(id), 0);
        dst[p.width * p.height + i] = bitcast<f32>(pack4x8unorm(c));
    }
}

// A full-resolution pixel's other surface among its samples, for the snow's
// edges (nv12.wgsl `snow_over`): the distance of the sample farthest from sample
// 0's, with the share of samples at it in eighths (1-7) in its lowest three
// bits; 0 where all are one surface.
fn other_surface(q: vec2<i32>) -> f32 {
    let n = i32(textureNumSamples(ms));
    let z0 = distance(textureLoad(ms, q, 0));
    var far = z0;
    var gap = 0.0;
    for (var s = 1; s < n; s++) {
        let z = distance(textureLoad(ms, q, s));
        let g = abs(z - z0) / min(z, z0);
        if (g > gap) {
            gap = g;
            far = z;
        }
    }
    if (gap < 0.03) {
        return 0.0;
    }
    var count = 0.0;
    for (var s = 1; s < n; s++) {
        let z = distance(textureLoad(ms, q, s));
        if (abs(z - far) / min(z, far) < 0.03) {
            count += 1.0;
        }
    }
    let share = u32(clamp(round(count / f32(n) * 8.0), 1.0, 7.0));
    return bitcast<f32>((bitcast<u32>(far) & ~7u) | share);
}

@compute @workgroup_size(8, 8)
fn depth_ms(@builtin(global_invocation_id) id: vec3<u32>) {
    let hs = half_size();
    if (p.half != 0u) {
        if (id.x < hs.x && id.y < hs.y) {
            let q = half_source(id.xy);
            dst[id.y * hs.x + id.x] = scene_distance(textureLoad(ms, q, 0), textureLoad(sky_ms, q, 0));
            if (p.dof_radius > 0.0 || p.weather_base != 0u) {
                let e = block_corner(q);
                look[pixels_base() + id.y * hs.x + id.x] = vec4(
                    scene_distance(textureLoad(ms, q, 0), textureLoad(sky_ms, q, 0)),
                    scene_distance(textureLoad(ms, vec2(e.x, q.y), 0), textureLoad(sky_ms, vec2(e.x, q.y), 0)),
                    scene_distance(textureLoad(ms, vec2(q.x, e.y), 0), textureLoad(sky_ms, vec2(q.x, e.y), 0)),
                    scene_distance(textureLoad(ms, e, 0), textureLoad(sky_ms, e, 0)));
            }
            if (p.weather_base != 0u) {
                let e = block_corner(q);
                look[other_base() + id.y * hs.x + id.x] = vec4(
                    other_surface(q), other_surface(vec2(e.x, q.y)), other_surface(vec2(q.x, e.y)), other_surface(e));
            }
        }
        return;
    }
    if (id.x >= p.width || id.y >= p.height) {
        return;
    }
    store(id.xy, textureLoad(ms, vec2<i32>(id.xy), 0));
}

@compute @workgroup_size(8, 8)
fn depth_one(@builtin(global_invocation_id) id: vec3<u32>) {
    let hs = half_size();
    if (p.half != 0u) {
        if (id.x < hs.x && id.y < hs.y) {
            let q = half_source(id.xy);
            dst[id.y * hs.x + id.x] = scene_distance(textureLoad(one, q, 0), textureLoad(sky_one, q, 0));
            if (p.dof_radius > 0.0 || p.weather_base != 0u) {
                let e = block_corner(q);
                look[pixels_base() + id.y * hs.x + id.x] = vec4(
                    scene_distance(textureLoad(one, q, 0), textureLoad(sky_one, q, 0)),
                    scene_distance(textureLoad(one, vec2(e.x, q.y), 0), textureLoad(sky_one, vec2(e.x, q.y), 0)),
                    scene_distance(textureLoad(one, vec2(q.x, e.y), 0), textureLoad(sky_one, vec2(q.x, e.y), 0)),
                    scene_distance(textureLoad(one, e, 0), textureLoad(sky_one, e, 0)));
            }
            if (p.weather_base != 0u) {
                look[other_base() + id.y * hs.x + id.x] = vec4(0.0);
            }
        }
        return;
    }
    if (id.x >= p.width || id.y >= p.height) {
        return;
    }
    store(id.xy, textureLoad(one, vec2<i32>(id.xy), 0));
}

// The point a half-resolution pixel shows, in game units from the camera (x
// right, y up, z ahead).
fn view_pos(x: i32, y: i32) -> vec3<f32> {
    let hs = vec2<i32>(half_size());
    let cx = clamp(x, 0, hs.x - 1);
    let cy = clamp(y, 0, hs.y - 1);
    let z = dst[u32(cy * hs.x + cx)];
    let u = (f32(2 * cx) + 0.5) / f32(p.width) * 2.0 - 1.0;
    let v = 1.0 - (f32(2 * cy) + 0.5) / f32(p.height) * 2.0;
    return vec3(u * p.tan_x * z, v * p.tan_y * z, z);
}

// Where the gap fill's part of `look` starts.
fn gap_base() -> u32 {
    let n = half_size().x * half_size().y;
    return select(n + 3u, 2u * n + 4u, p.bounce != 0u);
}

// Where the per-pixel distances start in `look`: per point the distances of
// its 2x2 pixels (top left, top right, bottom left, bottom right), so the
// recording can keep in-focus pixels and the snow's edges sharp at full
// resolution.
fn pixels_base() -> u32 {
    let n = half_size().x * half_size().y;
    return gap_base() + select(0u, 4u + n, p.gap != 0u);
}

// With weather, after the per-pixel distances: per point its 2x2 pixels'
// other surface (`other_surface`), then their settled snow (settled.wgsl
// `snow_pixels`).
fn other_base() -> u32 {
    return pixels_base() + half_size().x * half_size().y;
}

fn snow_pixels_base() -> u32 {
    return other_base() + half_size().x * half_size().y;
}

// A full-resolution pixel's distance (its first sample), kept on the picture.
fn pixel_distance(q: vec2<i32>) -> f32 {
    let c = clamp(q, vec2(0), vec2(i32(p.width) - 1, i32(p.height) - 1));
    return look[pixels_base() + u32(c.y / 2) * half_size().x + u32(c.x / 2)][(c.x & 1) + 2 * (c.y & 1)];
}

// How far the point `c` (seen at half-resolution point x, y) moved on screen
// since the frame before, in full-resolution pixels; nothing for a point the
// camera before couldn't see or a camera the clock didn't tell.
fn screen_motion(c: vec3<f32>) -> vec2<f32> {
    let g = gap_base();
    let cam = look[g + 3u];
    if (cam.z == 0.0) {
        return vec2(0.0);
    }
    let r0 = look[g];
    let r1 = look[g + 1u];
    let r2 = look[g + 2u];
    let b = vec3(dot(r0.xyz, c) + r0.w, dot(r1.xyz, c) + r1.w, dot(r2.xyz, c) + r2.w);
    if (b.z < 1.0) {
        return vec2(0.0);
    }
    let now = vec2(c.x / (c.z * p.tan_x), c.y / (c.z * p.tan_y));
    let then = vec2(b.x / (b.z * cam.x), b.y / (b.z * cam.y));
    return (now - then) * vec2(0.5 * f32(p.width), -0.5 * f32(p.height));
}

const SAMPLES: u32 = 6u;
const SKY: f32 = 1e6;

// The direction a surface faces, from its neighbours, taking on each axis the
// one nearer in depth so edges don't bend it; toward the camera.
fn normal_at(x: i32, y: i32, c: vec3<f32>) -> vec3<f32> {
    return normal_over(x, y, c, 1);
}

// The same from the neighbours `k` points away: over a wider patch small
// bumps (lego studs) don't count.
fn normal_over(x: i32, y: i32, c: vec3<f32>, k: i32) -> vec3<f32> {
    let hs = vec2<i32>(half_size());
    let l = view_pos(x - k, y);
    let r = view_pos(x + k, y);
    let u = view_pos(x, y - k);
    let b = view_pos(x, y + k);
    // A neighbour off the picture is the point itself (a zero difference, no
    // facing: the picture's edges took no snow and its corners no colour).
    let dx = select(c - l, r - c, x - k < 0 || (x + k < hs.x && abs(r.z - c.z) < abs(c.z - l.z)));
    let dy = select(c - u, b - c, y - k < 0 || (y + k < hs.y && abs(b.z - c.z) < abs(c.z - u.z)));
    var n = normalize(cross(dx, dy));
    if (dot(n, c) > 0.0) {
        n = -n;
    }
    return n;
}

fn ambient_occlusion(x: i32, y: i32, c: vec3<f32>, n: vec3<f32>) -> f32 {
    let hs = half_size();
    // The radius in half-resolution pixels at this distance, kept to a tenth
    // of the picture.
    let rp = min(p.ao_radius * f32(hs.y) * 0.5 / (p.tan_y * c.z), f32(hs.y) * 0.1);
    if (rp < 1.0) {
        return 1.0;
    }
    // A spiral of samples, turned per pixel (interleaved gradient noise) and per frame.
    let noise = fract(52.9829189 * fract(0.06711056 * f32(x) + 0.00583715 * f32(y)));
    let turn = (noise + f32(p.frame % 64u) * 0.618034) * 6.2831853;
    let r2 = p.ao_radius * p.ao_radius;
    var occ = 0.0;
    for (var k = 0u; k < SAMPLES; k++) {
        let t = (f32(k) + 0.5) / f32(SAMPLES);
        let a = turn + f32(k) * 2.3999632;
        let s = view_pos(x + i32(round(cos(a) * rp * t)), y + i32(round(sin(a) * rp * t)));
        let v = s - c;
        let dist2 = dot(v, v);
        let cosine = dot(v, n) * inverseSqrt(dist2 + 1e-4);
        occ += max(cosine - 0.15, 0.0) * max(1.0 - dist2 / r2, 0.0);
    }
    return clamp(1.0 - p.ao_strength * occ / f32(SAMPLES) * 2.0, 0.0, 1.0);
}

// How high a half-resolution point's direction points above the horizon:
// the sine of its elevation.
fn elevation(x: i32, y: i32) -> f32 {
    let u = (f32(2 * x) + 0.5) / f32(p.width) * 2.0 - 1.0;
    let v = 1.0 - (f32(2 * y) + 0.5) / f32(p.height) * 2.0;
    let d = normalize(vec3(u * p.tan_x, v * p.tan_y, 1.0));
    let cp = cos(p.pitch);
    return -d.x * sin(p.roll) * cp + d.y * cos(p.roll) * cp - d.z * sin(p.pitch);
}

// The haze's amount at a distance; the sky takes the amount far away, fading
// out above the horizon the way the sky clears overhead, less so by haze_sky
// (a snowstorm hides it all). The 3D skybox's scenery fades by its own
// distance, so it stays part of the world in the haze (`skybox_reach`).
fn haze_amount(x: i32, y: i32, c: vec3<f32>) -> f32 {
    let s = scenery(c.z);
    if (s > 0.0 && p.skybox_reach > 0.0) {
        return 1.0 - exp2(-p.haze_density * max(s * p.skybox_reach - p.haze_start, 0.0) / 1000.0);
    }
    if (c.z > SKY) {
        let far = 1.0 - exp2(-p.haze_density * max(16384.0 - p.haze_start, 0.0) / 1000.0);
        return far * mix(1.0 - smoothstep(0.0, 0.35, elevation(x, y)), 1.0, p.haze_sky);
    }
    return 1.0 - exp2(-p.haze_density * max(length(c) - p.haze_start, 0.0) / 1000.0);
}

// The depth of field's blur radius in half-resolution pixels, negative in
// front of the focus: a thin lens (in proportion to 1 - focus / distance),
// with the band around the focus kept sharp.
fn blur_radius(z: f32, focus_inverse: f32) -> f32 {
    let t = 1.0 - z * focus_inverse;
    let sharp = 0.2;
    let amount = clamp((abs(t) - sharp) / (1.0 - sharp), 0.0, 1.0);
    return sign(t) * amount * p.dof_radius;
}

var<workgroup> sums: array<vec4<f32>, 256>;

// The camera's right, up and ahead in the map's coordinates (Source's AngleVectors).
struct Axes {
    right: vec3<f32>,
    up: vec3<f32>,
    forward: vec3<f32>,
}

fn camera_axes() -> Axes {
    return axes_of(p.pitch, p.yaw, p.roll);
}

// The axes of a camera turned by `pitch`, `yaw` and `roll` (radians).
fn axes_of(pitch: f32, yaw: f32, roll: f32) -> Axes {
    let cp = cos(pitch);
    let sp = sin(pitch);
    let cy = cos(yaw);
    let sy = sin(yaw);
    let cr = cos(roll);
    let sr = sin(roll);
    return Axes(
        vec3(-sr * sp * cy + cr * sy, -sr * sp * sy - cr * cy, -sr * cp),
        vec3(cr * sp * cy + sr * sy, cr * sp * sy - sr * cy, cr * cp),
        vec3(cp * cy, cp * sy, -sp),
    );
}

// One workgroup: the values kept from frame to frame.
// Where the sun is on screen, and how much of the light shafts to show: all
// while it is on screen, fading out as it moves a picture's half-width past
// the edge, none behind the camera.
fn sun_on_screen() -> vec4<f32> {
    let ax = camera_axes();
    let forward = ax.forward;
    let right = ax.right;
    let up = ax.up;
    let sun = vec3(p.sun_x, p.sun_y, p.sun_z);
    let z = dot(sun, forward);
    if (z <= 0.02) {
        return vec4(0.0);
    }
    let u = dot(sun, right) / (z * p.tan_x);
    let v = dot(sun, up) / (z * p.tan_y);
    let out = max(abs(u), abs(v));
    return vec4(u, v, (1.0 - smoothstep(1.0, 2.0, out)) * smoothstep(0.02, 0.15, z), 0.0);
}

@compute @workgroup_size(256)
fn follow(@builtin(local_invocation_index) li: u32) {
    let hs = half_size();
    let n = hs.x * hs.y;
    if (li == 0u && p.shafts != 0u) {
        look[n + 2u] = sun_on_screen();
    }
    if (li == 0u && p.bounce != 0u) {
        look[n + 3u] = vec4(p.tan_x, p.tan_y, 0.0, 0.0);
    }
    // The haze's colour, on a 32x32 grid: the sky's from just above the
    // horizon up (lower down the depth's sky is often the 3D skybox's
    // scenery), and the scene's own as far as the haze covers it, at a tenth
    // of the weight: outdoors the sky decides, indoors the far walls do.
    if (p.haze_density > 0.0) {
        var acc = vec4(0.0);
        if (p.haze_r < 0.0) {
            for (var k = 0u; k < 4u; k++) {
                let g = li * 4u + k;
                let x = i32((g % 32u) * hs.x / 32u + hs.x / 64u);
                let y = i32((g / 32u) * hs.y / 32u + hs.y / 64u);
                var c = textureLoad(frame, vec2(2 * x, 2 * y), 0).rgb;
                if (p.srgb == 0u) {
                    c = select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
                }
                let at = view_pos(x, y);
                var w = 0.1 * haze_amount(x, y, at);
                if (at.z > SKY) {
                    w = smoothstep(0.03, 0.25, elevation(x, y));
                }
                acc += vec4(c * w, w);
            }
        }
        sums[li] = acc;
    }
    workgroupBarrier();
    for (var step = 128u; step > 0u; step = step / 2u) {
        if (li < step) {
            sums[li] += sums[li + step];
        }
        workgroupBarrier();
    }
    if (li == 0u && p.haze_density > 0.0) {
        // w: the sky and far scene seen so far (their weight); until then a light grey-blue.
        var kept = look[n];
        let seen = sums[0].w;
        if (p.haze_r >= 0.0) {
            kept = vec4(p.haze_r, p.haze_g, p.haze_b, 1.0);
        } else if (seen > 0.0) {
            // The average of all seen at first, later following it slowly;
            // a sliver of sky moves it less than a sky-filled frame.
            let r = max(seen / (kept.w + seen), p.sky_rate * min(seen / 32.0, 1.0));
            kept = vec4(mix(kept.rgb, sums[0].rgb / seen, r), min(kept.w + seen, 1e9));
        } else if (kept.w == 0.0) {
            kept = vec4(0.45, 0.5, 0.56, 0.0);
        }
        look[n] = kept;
    }
    workgroupBarrier();
    // The focus: what is at the screen centre (a patch 6% of the height across,
    // 8x8 points, averaged as 1 / distance so the sky counts as very far).
    if (p.dof_radius > 0.0) {
        var inv = 0.0;
        if (li < 64u) {
            let side = max(hs.y * 6u / 100u, 8u);
            let x = hs.x / 2u - side / 2u + (li % 8u) * side / 8u;
            let y = hs.y / 2u - side / 2u + (li / 8u) * side / 8u;
            inv = 1.0 / max(dst[y * hs.x + x], 1.0);
        }
        sums[li] = vec4(inv, 0.0, 0.0, 0.0);
    }
    workgroupBarrier();
    for (var step = 128u; step > 0u; step = step / 2u) {
        if (li < step) {
            sums[li] += sums[li + step];
        }
        workgroupBarrier();
    }
    if (li == 0u && p.dof_radius > 0.0) {
        var kept = look[n + 1u];
        var want = max(sums[0].x / 64.0, 1.0 / 8192.0);
        if (p.dof_focus > 0.0) {
            want = 1.0 / p.dof_focus;
        }
        let r = select(p.focus_rate, 1.0, kept.y == 0.0 || p.dof_focus > 0.0);
        look[n + 1u] = vec4(mix(kept.x, want, r), 1.0, 0.0, 0.0);
    }
    workgroupBarrier();
    // The scene's brightness for the snow's light (`snow_light`) and falling
    // snow and rain's: the average over a 32x32 grid of what isn't sky,
    // followed over ~1 s.
    let scene_light = p.snow > 0.0 || p.falling != 0u;
    if (scene_light) {
        var acc = vec2(0.0);
        for (var k = 0u; k < 4u; k++) {
            let g = li * 4u + k;
            let x = i32((g % 32u) * hs.x / 32u + hs.x / 64u);
            let y = i32((g / 32u) * hs.y / 32u + hs.y / 64u);
            if (view_pos(x, y).z <= SKY) {
                acc += vec2(brightness(vec2(2 * x, 2 * y)), 1.0);
            }
        }
        sums[li] = vec4(acc, 0.0, 0.0);
    }
    workgroupBarrier();
    for (var step = 128u; step > 0u; step = step / 2u) {
        if (li < step) {
            sums[li] += sums[li + step];
        }
        workgroupBarrier();
    }
    if (li == 0u && scene_light && sums[0].y > 0.0) {
        let kept = look[scene_light_at()];
        let now = sums[0].x / sums[0].y;
        look[scene_light_at()] = vec4(select(mix(kept.x, now, p.sky_rate), now, kept.y == 0.0), 1.0, 0.0, 0.0);
    }
    // The overcast's: the open surfaces' average light, then their average change.
    let overcast_on = p.plain != 0u && p.weather_base != 0u;
    workgroupBarrier();
    if (overcast_on) {
        sums[li] = overcast_sums(li);
    }
    workgroupBarrier();
    for (var step = 128u; step > 0u; step = step / 2u) {
        if (li < step) {
            sums[li] += sums[li + step];
        }
        workgroupBarrier();
    }
    var light = -1.0;
    if (li == 0u && overcast_on && sums[0].w > 0.0) {
        light = sums[0].x / sums[0].w;
    }
    workgroupBarrier();
    if (overcast_on) {
        sums[li] = change_sums(li);
    }
    workgroupBarrier();
    for (var step = 128u; step > 0u; step = step / 2u) {
        if (li < step) {
            sums[li] += sums[li + step];
        }
        workgroupBarrier();
    }
    if (li == 0u && overcast_on) {
        var kept = look[overcast_kept()];
        if (light > 0.0) {
            kept.w = select(mix(kept.w, light, p.sky_rate), light, kept.w == 0.0);
        }
        if (sums[0].w > 0.0) {
            let change = sums[0].rgb / sums[0].w;
            kept = vec4(select(mix(kept.rgb, change, p.sky_rate), change, all(kept.rgb == vec3(0.0))), kept.w);
        } else if (all(kept.rgb == vec3(0.0))) {
            kept = vec4(1.0, 1.0, 1.0, kept.w);
        }
        look[overcast_kept()] = kept;
    }
}

@compute @workgroup_size(8, 8)
fn look_at(@builtin(global_invocation_id) id: vec3<u32>) {
    let hs = half_size();
    if (id.x >= hs.x || id.y >= hs.y) {
        return;
    }
    let i = id.y * hs.x + id.x;
    let x = i32(id.x);
    let y = i32(id.y);
    let c = view_pos(x, y);
    let sky = c.z > SKY;
    if (p.plain == 2u) {
        look[plain_base() + i].w = c.z;
    }
    var occ = 1.0;
    var normal = vec3(0.0, 0.0, -1.0);
    if ((p.ao_strength > 0.0 || p.bounce != 0u || p.weather_base != 0u) && !sky) {
        normal = normal_at(x, y, c);
    }
    if (p.ao_strength > 0.0 && !sky) {
        occ = ambient_occlusion(x, y, c, normal);
    }
    if (p.bounce != 0u) {
        look[hs.x * hs.y + 4u + i] = vec4(normal, c.z);
    }
    var haze = 0.0;
    if (p.haze_density > 0.0) {
        haze = haze_amount(x, y, c);
    }
    var blur = 0.0;
    if (p.dof_radius > 0.0) {
        // The block's nearest pixel decides, so a block an in-focus edge
        // touches stays sharp and no far blur is gathered over it.
        let px = look[pixels_base() + i];
        blur = blur_radius(min(min(px.x, px.y), min(px.z, px.w)), look[hs.x * hs.y + 1u].x);
    }
    look[i] = vec4(occ, haze, blur, select(0.0, 1.0, sky));
    if (p.gap != 0u) {
        look[gap_base() + 4u + i] = vec4(screen_motion(c), c.z, 0.0);
    }
    if (p.weather_base != 0u) {
        // How open the sky is, whether in a tree's crown, and the snow's
        // light: the snow itself is worked out per pixel (`snow_pixels`).
        // (w: the game's light there, with the plain frame; 0 not known.)
        var v = vec4(1.0, 0.0, 0.0, 0.0);
        if (!sky) {
            let ax = camera_axes();
            let at = vec3(p.eye_x, p.eye_y, p.eye_z) + ax.right * c.x + ax.up * c.y + ax.forward * c.z;
            let n = ax.right * normal.x + ax.up * normal.y + ax.forward * normal.z;
            let open = open_sky(at, n, x, y);
            v.x = open.x;
            v.y = open.y;
            var light = vec4(0.0);
            if (p.plain != 0u) {
                light = overcast(i, x, y, at, n, v.x);
            }
            if (light.w > 0.5) {
                v.w = max(dot(light.rgb, LUMA), 1e-4);
            }
            if (p.snow > 0.0) {
                // The snow takes the light as the video shows it: the
                // overcast's, the game's, or where that isn't known (an
                // edge, out of the plain frame) the open surfaces' average,
                // turned to the grey sky's as the overcast turns the
                // surfaces' (the picture's brightness as a mid grey's drew
                // white lines along blocks' edges and tiles' seams); without
                // the plain frame that guess.
                var lit = snow_light(x, y, c.z);
                let kept = look[overcast_kept()].w;
                if (light.w > 0.5) {
                    lit = dot(light.rgb * look[relight_base() + i].rgb, LUMA);
                } else if (p.plain != 0u && kept > 0.0) {
                    lit = mix(kept, dot(grey_sky(kept, n), LUMA), p.overcast * v.x);
                }
                v.z = min(lit, 1.0 / 0.86);
            }
        } else {
            if (p.plain != 0u) {
                // The sky: the overcast's amount; each pixel goes grey by its own colour (nv12.wgsl `apply_look`).
                look[relight_base() + i] = vec4(vec3(p.overcast), 1.0);
            }
            if (p.snow > 0.0 && scenery(c.z) > 0.0) {
                // Snow on the 3D skybox's scenery (settled.wgsl `scenery_snow`)
                // takes the open surfaces' light, as the world's does where its
                // own isn't known; without the plain frame most of the scene's.
                let kept = look[overcast_kept()].w;
                var lit = 0.8 * look[scene_light_at()].x / 0.3;
                if (p.plain != 0u && kept > 0.0) {
                    lit = mix(kept, dot(grey_sky(kept, vec3(0.0, 0.0, 1.0)), LUMA), p.overcast);
                }
                v.z = min(lit, 1.0 / 0.86);
            }
        }
        look[p.weather_base + i] = v;
    }
    if (p.falling != 0u) {
        look[p.falling_base + i] = falling_cover(x, y);
    }
}
