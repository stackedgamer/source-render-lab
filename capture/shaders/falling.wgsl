// Falling snow and rain (docs/weather.md), joined after weather.wgsl (its
// open-sky grid): particles in a world grid, the whole field falling and
// blowing with the wind, only where the sky above them is open; per
// half-resolution point its 2x2 pixels' coverage, 0-1, for the recording to
// lay the particles' colour over the picture by (nv12.wgsl `apply_look`).

// None nearer (fading in over as far again): a flake passing the lens was
// drawn huge and blurred, a white smear across a quarter of the picture.
const FALL_NEAR: f32 = 48.0;
// A raindrop's streak up from it along its fall, in units, and how much it hides.
const RAIN_STREAK: f32 = 18.0;
const RAIN_OPACITY: f32 = 0.35;

fn fall_hash(c: vec3<i32>, k: u32) -> u32 {
    var h = (bitcast<u32>(c.x) * 73856093u) ^ (bitcast<u32>(c.y) * 19349663u) ^ (bitcast<u32>(c.z) * 83492791u)
        ^ (k * 2654435761u);
    h = h * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    return (h >> 22u) ^ h;
}

fn fall_unit(h: u32) -> f32 {
    return f32(h >> 8u) / 16777216.0;
}

// The view ray through a full-resolution pixel, in the camera's space (z 1).
fn pixel_ray(q: vec2<f32>) -> vec3<f32> {
    let u = (q.x + 0.5) / f32(p.width) * 2.0 - 1.0;
    let v = 1.0 - (q.y + 0.5) / f32(p.height) * 2.0;
    return vec3(u * p.tan_x, v * p.tan_y, 1.0);
}

// The coverage of the point's 2x2 pixels (top left, top right, bottom left,
// bottom right), each up to the surface it shows. The grid is walked cell by
// cell along the block's middle ray, each cell's particles tested against the
// four pixels' rays. Snow: round flakes (0.9 units, varied) swaying a little,
// one a 48-unit cell, falling 60 units a second; rain: thin streaks (0.15) up
// along their fall, 1.5 a 40x40x64 cell, 450 a second, partly see-through.
// A particle smaller than a pixel is drawn a pixel wide and fainter by as
// much, so far ones don't sparkle. The camera is rain's pulled toward the
// shutter's middle (falling.rs), so its streaks blur over a quarter of it.
fn falling_cover(x: i32, y: i32) -> vec4<f32> {
    let rain = p.falling == 2u;
    let ax = axes_of(p.fall_pitch, p.fall_yaw, p.fall_roll);
    let size = select(vec3(48.0), vec3(40.0, 40.0, 64.0), rain);
    let density = p.fall_amount * select(1.0, 1.5, rain);
    let radius = select(0.9, 0.15, rain);
    let fall = vec3(p.wind_x, p.wind_y, -select(60.0, 450.0, rain));
    let shift = fall * p.fall_time;
    let o = vec3(p.fall_x, p.fall_y, p.fall_z) - shift;
    let back = -normalize(fall);
    let per = u32(ceil(density));
    let zs = look[pixels_base() + u32(y) * half_size().x + u32(x)];
    var dirs: array<vec3<f32>, 4>;
    var reach = vec4(0.0);
    var mid = vec3(0.0);
    let most = select(900.0, 700.0, rain);
    for (var k = 0u; k < 4u; k++) {
        let c = pixel_ray(vec2(f32(2 * x + i32(k % 2u)), f32(2 * y + i32(k / 2u))));
        dirs[k] = normalize(ax.right * c.x + ax.up * c.y + ax.forward * c.z);
        reach[k] = min(zs[k] * length(c), most);
        mid += dirs[k];
    }
    let far = max(max(reach.x, reach.y), max(reach.z, reach.w));
    if (far <= FALL_NEAR) {
        return vec4(0.0);
    }
    // A pixel's width per unit of distance.
    let pix = 2.0 * p.tan_y / f32(p.height);
    let d = normalize(mid);
    var cell = vec3<i32>(floor(o / size));
    let step = vec3<i32>(sign(d));
    let inv = 1.0 / select(d, vec3(1e-9), abs(d) < vec3(1e-9));
    let tdelta = abs(size * inv);
    var tnext = (vec3<f32>(cell + max(step, vec3(0))) * size - o) * inv;
    var t = 0.0;
    var cover = vec4(0.0);
    for (var it = 0u; it < 96u && t < far; it++) {
        for (var k = 0u; k < per; k++) {
            let hh = fall_hash(cell, k);
            if (fall_unit(hh ^ 0x51ed27u) > density - f32(k)) {
                continue;
            }
            let r3 = vec3(fall_unit(hh), fall_unit(hh * 2891336453u), fall_unit(hh * 1597334677u));
            var at = (vec3<f32>(cell) + vec3(0.1) + 0.8 * r3) * size;
            if (rain) {
                // Low in its cell, so the streak above stays inside it.
                at.z = (f32(cell.z) + 0.05 + 0.55 * r3.z) * size.z;
            } else {
                let ph = fall_unit(hh ^ 0x2545f491u) * 6.2831853;
                at += 3.0 * vec3(sin(p.fall_time * 1.3 + ph), cos(p.fall_time * 1.1 + ph * 1.7), 0.0);
            }
            let world = at + shift;
            let h = shelter(world.x, world.y);
            if (h != OPEN && world.z < f32(h)) {
                continue;
            }
            let sz = radius * (0.6 + 0.8 * fall_unit(hh ^ 0x68e31da4u));
            let w0 = o - at;
            for (var j = 0u; j < 4u; j++) {
                let dj = dirs[j];
                var q = at;
                if (rain) {
                    // The streak's point nearest the ray.
                    let b = dot(dj, back);
                    let e = 1.0 - b * b;
                    q = at + back * clamp(select(0.0, (dot(w0, back) - b * dot(w0, dj)) / e, e > 1e-6), 0.0, RAIN_STREAK);
                }
                let tc = dot(q - o, dj);
                if (tc < FALL_NEAR || tc > reach[j]) {
                    continue;
                }
                let off = length(o + dj * tc - q);
                let fp = tc * pix;
                let r = max(sz, 0.7 * fp);
                // A flake's coverage shrinks with its area, a streak's with its width.
                let faint = select((sz / r) * (sz / r), sz / r, rain);
                let hit = faint * (1.0 - smoothstep(r - 0.5 * fp, r + 0.5 * fp, off));
                // In from the lens, and out over the last third of the reach, so
                // the weather thins into the distance instead of stopping at a line.
                let fade = clamp((tc - FALL_NEAR) / FALL_NEAR, 0.0, 1.0) * (1.0 - smoothstep(0.67 * most, most, tc));
                cover[j] += (1.0 - cover[j]) * hit * fade * select(1.0, RAIN_OPACITY, rain);
            }
        }
        if (all(cover > vec4(0.99))) {
            return vec4(1.0);
        }
        // On to the next cell along the ray.
        if (tnext.x < tnext.y && tnext.x < tnext.z) {
            t = tnext.x;
            tnext.x += tdelta.x;
            cell.x += step.x;
        } else if (tnext.y < tnext.z) {
            t = tnext.y;
            tnext.y += tdelta.y;
            cell.y += step.y;
        } else {
            t = tnext.z;
            tnext.z += tdelta.z;
            cell.z += step.z;
        }
    }
    return cover;
}
