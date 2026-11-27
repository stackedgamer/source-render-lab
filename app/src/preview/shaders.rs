// The live preview's shaders (GLSL 3.30 / ES 3.00; gpu.rs adds the version line).

pub(crate) const SCENE_VS: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_n;
layout(location = 2) in vec3 i_min;
layout(location = 3) in vec3 i_max;
layout(location = 4) in vec4 i_col;   // linear colour; w: 0 the corridor, 1 pillar, 2 block
uniform mat4 u_vp;
out vec3 v_p;
out vec3 v_n;
flat out vec4 v_col;
flat out vec3 v_min;
flat out vec3 v_max;
invariant gl_Position;   // the depth pass and the colour pass must agree exactly
void main() {
    vec3 p = i_min + a_pos * (i_max - i_min);
    v_p = p;
    // The corridor is seen from inside: its x ends come swapped (min > max),
    // which mirrors the box, so its inner faces are the front faces; its
    // normals point inwards.
    v_n = i_col.w < 0.5 ? -a_n * sign(i_max - i_min) : a_n;
    v_col = i_col;
    v_min = i_min;
    v_max = i_max;
    gl_Position = u_vp * vec4(p, 1.0);
}
"#;

pub(crate) const SCENE_FS: &str = r#"
in vec3 v_p;
in vec3 v_n;
flat in vec4 v_col;
flat in vec3 v_min;
flat in vec3 v_max;
uniform vec3 u_cam;
// Ambient occlusion (the render's is worked out from the game's depth): its
// strength, 0 = off, and the pillars and blocks near the camera.
uniform float u_ao;
uniform int u_nbox;
uniform vec3 u_bmin[AO_BOXES];
uniform vec3 u_bmax[AO_BOXES];
// Bounced light (the render's gathers it from the screen): its strength, 0 =
// off, from the boxes' colours (linear).
uniform float u_bounce;
uniform vec3 u_bcol[AO_BOXES];
// Distance haze: density (0 off) and start in game units; its colour, linear.
uniform vec2 u_haze;
uniform vec3 u_haze_col;
// 1 while light shafts are on: the ceiling's lights are openings to the sky
// (the final pass's shafts shine from the sky, as the render's do).
uniform float u_sky;
// Alpha: the distance in thousands of units, summed with the colour, for the
// final pass's depth of field.
out vec4 o;

vec3 srgb(vec3 c) { return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), c)); }
vec3 hex(float r, float g, float b) { return srgb(vec3(r, g, b) / 255.0); }
// 1 on a line every `period` units, softened by the pixel's size there.
float line(float u, float period, float width) {
    float fw = max(fwidth(u), 1e-3);
    float d = abs(u - period * floor(u / period + 0.5));
    float w = max(width, fw);
    return clamp((w - d) / fw, 0.0, 1.0) * min(width / w, 1.0);
}
vec3 shade(vec3 base, vec3 n) {
    vec3 L = normalize(vec3(0.45, 0.25, 0.86));
    return base * (0.42 + 0.58 * max(dot(n, L), 0.0));
}
vec3 accent(int i) {
    i = i - 6 * (i / 6);
    if (i == 0) return hex(224.0, 138.0, 60.0);
    if (i == 1) return hex(79.0, 179.0, 169.0);
    if (i == 2) return hex(143.0, 111.0, 209.0);
    if (i == 3) return hex(214.0, 95.0, 95.0);
    if (i == 4) return hex(95.0, 143.0, 214.0);
    return hex(216.0, 178.0, 58.0);
}
// How much of a surface at distance d hides the light, within the render's
// default radius (48 units).
float near_face(float d) { float t = clamp(1.0 - d / 48.0, 0.0, 1.0); return t * t; }
// The scene is boxes, so the shadow in its corners is worked out from them:
// the corridor's faces across from this one, and the boxes close by that
// aren't behind the surface (nor the one it is on).
float occlusion(vec3 p, vec3 n) {
    float occ = abs(n.z) > 0.5 ? near_face(CW - abs(p.y)) : near_face(p.z) + near_face(CH - p.z);
    for (int i = 0; i < u_nbox; i++) {
        vec3 q = clamp(p, u_bmin[i], u_bmax[i]);
        float d = length(q - p);
        if (d > 0.5 && dot(q - p, n) > -0.1 * d) occ += near_face(d);
    }
    return clamp(1.0 - 0.3 * u_ao * occ, 0.0, 1.0);
}
// What the boxes near p throw onto it, lit as the scene lights them, by the
// render's falloff over its default reach (128 units).
vec3 bounced(vec3 p, vec3 n) {
    vec3 sum = vec3(0.0);
    for (int i = 0; i < u_nbox; i++) {
        vec3 q = clamp(p, u_bmin[i], u_bmax[i]);
        vec3 v = q - p;
        float d2 = dot(v, v);
        if (d2 < 0.25 || d2 > 16384.0) continue;
        vec3 dir = v * inversesqrt(d2);
        float w = max(dot(n, dir), 0.0) * 16384.0 / (d2 + 4096.0) * (1.0 - d2 / 16384.0);
        sum += shade(u_bcol[i], -dir) * w;
    }
    return sum * 0.5;
}
void main() {
    vec3 n = normalize(v_n);
    vec3 p = v_p;
    vec3 c;
    if (v_col.w > 0.5) {
        // a pillar or block: darker edges, fine ribs on pillars
        vec3 base = v_col.rgb;
        vec2 uv; vec2 lo; vec2 hi;
        if (abs(n.z) > 0.5) { uv = p.xy; lo = v_min.xy; hi = v_max.xy; }
        else if (abs(n.x) > 0.5) { uv = p.yz; lo = v_min.yz; hi = v_max.yz; }
        else { uv = p.xz; lo = v_min.xz; hi = v_max.xz; }
        float e = min(min(uv.x - lo.x, hi.x - uv.x), min(uv.y - lo.y, hi.y - uv.y));
        float fw = max(fwidth(e), 0.5);
        base = mix(base, base * 0.55, clamp((max(3.0, fw) - e) / fw, 0.0, 1.0));
        if (v_col.w < 1.5 && abs(n.z) < 0.5) {
            base = mix(base, base * 0.78, line(p.z, 128.0, 2.0));
            base = mix(base, base * 0.85, line(uv.x, 32.0, 1.0));
        }
        c = shade(base, n);
    } else if (n.z > 0.5) {
        // floor: a lane down the middle, a grid, small marks to show the smear close by
        vec3 base = abs(p.y) < 48.0 ? hex(109.0, 122.0, 138.0) : hex(141.0, 145.0, 151.0);
        base = mix(base, base * 0.72, max(line(p.x, 64.0, 1.5), line(p.y, 64.0, 1.5)));
        base = mix(base, base * 0.55, max(line(p.x, 256.0, 3.0), line(p.y, 256.0, 3.0)));
        vec2 m = mod(p.xy + 32.0, 128.0) - 64.0;
        float mark = 1.0 - smoothstep(9.0, 11.0, max(abs(m.x), abs(m.y)));
        base = mix(base, hex(232.0, 226.0, 208.0), mark);
        c = shade(base, vec3(0.0, 0.0, 1.0));
    } else if (n.z < -0.5) {
        // ceiling: rows of lights (brighter than white, so they streak brightly)
        vec2 m = mod(p.xy + vec2(0.0, 128.0), 256.0);
        bool cell = m.x > 80.0 && m.x < 176.0 && m.y > 80.0 && m.y < 176.0;
        c = cell ? hex(255.0, 246.0, 228.0) * 2.2 : hex(59.0, 64.0, 71.0);
        if (cell && u_sky > 0.5) {
            // the sky: pale, brighter toward the sun ahead, far away
            o = vec4(mix(hex(170.0, 196.0, 228.0), hex(255.0, 246.0, 228.0), 0.5 + 0.5 * normalize(p - u_cam).x) * 1.4, 100.0);
            return;
        }
    } else {
        // walls: grey panels, some coloured, a light stripe at knee height
        float u = abs(n.y) > 0.5 ? p.x * sign(-n.y) : p.y;
        float side = n.y > 0.5 ? 3.0 : 5.0;
        float panel = floor(u / 256.0) + side * 7.0;
        float mm = mod(u, 256.0);
        vec3 base = hex(107.0, 116.0, 128.0);
        if (mod(panel, 3.0) < 0.5 && p.z > 140.0 && p.z < 380.0 && mm > 40.0 && mm < 216.0) {
            base = accent(int(abs(panel) / 3.0));
        }
        if (p.z > 96.0 && p.z < 112.0) base = hex(201.0, 204.0, 209.0);
        base = mix(base, base * 0.6, line(u, 128.0, 2.0));
        base *= 0.75 + 0.25 * min(p.z / 200.0, 1.0);
        c = shade(base, n);
    }
    if (u_ao > 0.0) c *= occlusion(p, n);
    if (u_bounce > 0.0 && v_col.w < 0.5) {
        // tinted by the surface's own hue, as the render's
        vec3 tint = min(c / max(max(c.r, max(c.g, c.b)), 0.04), vec3(1.0)) * 0.75;
        c += u_bounce * bounced(p, n) * tint;
    }
    float d = length(p - u_cam);
    c = mix(c, hex(42.0, 46.0, 52.0), 1.0 - exp(-d / 9000.0));
    if (u_haze.x > 0.0) c = mix(c, u_haze_col, 1.0 - exp2(-u_haze.x * max(d - u_haze.y, 0.0) / 1000.0));
    o = vec4(c, d / 1000.0);
}
"#;

pub(crate) const TRI_VS: &str = r#"
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

/// The depth pass: no colour.
pub(crate) const DEPTH_FS: &str = r#"
void main() {}
"#;

/// The average, back to sRGB for the screen, with rounded corners cut out
/// (transparent). u_round: radius in pixels, x for the top corners, y for the
/// bottom ones (the texture's origin is bottom left). Depth of field as the
/// render's (nv12.wgsl): each pixel gathers those whose blur reaches it.
pub(crate) const FINAL_FS: &str = r#"
uniform sampler2D u_tex;
uniform float u_scale;
uniform vec2 u_size;
uniform vec2 u_round;
// Depth of field: the largest blur in pixels (0 off), the focus in game units
// (0: what is at the picture's centre).
uniform vec2 u_dof;
// Light shafts: strength (0 off) and length (a share of the way to the sun),
// their colour (linear), the sun in pixels and how much of them shows.
uniform vec2 u_shafts;
uniform vec3 u_shaft_col;
uniform vec3 u_sun;
out vec4 o;
vec3 to_srgb(vec3 c) { return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c)); }
vec4 at(ivec2 q) {
    vec4 t = texelFetch(u_tex, clamp(q, ivec2(0), ivec2(u_size) - 1), 0) * u_scale;
    return vec4(t.rgb, t.a * 1000.0);
}
// Signed blur radius in pixels, near negative: a thin lens with the band
// around the focus kept sharp.
float blur(float d, float focus) {
    float t = 1.0 - focus / max(d, 1.0);
    return sign(t) * clamp((abs(t) - 0.2) / 0.8, 0.0, 1.0) * u_dof.x;
}
vec3 dof(ivec2 p) {
    float focus = u_dof.y > 0.0 ? u_dof.y : at(ivec2(u_size * 0.5)).a;
    vec4 me = at(p);
    float mb = blur(me.a, focus);
    vec3 sum = me.rgb;
    float weight = 1.0;
    for (int k = 0; k < 32; k++) {
        float r = u_dof.x * sqrt((float(k) + 0.5) / 32.0);
        float a = float(k) * 2.3999632;
        vec4 s = at(p + ivec2(round(r * vec2(cos(a), sin(a)))));
        float sb = blur(s.a, focus);
        float reach = sb > mb ? min(abs(sb), abs(mb)) : abs(sb);
        float w = clamp(reach - r + 1.0, 0.0, 1.0);
        sum += s.rgb * w;
        weight += w;
    }
    return sum / weight;
}
// As the render's (nv12.wgsl): the sky's bright parts near the sun, gathered
// along the line toward it, the far end weaker.
float shine(vec2 q) {
    vec4 t = at(ivec2(q));
    float sky = clamp(t.a / 100000.0, 0.0, 1.0);
    float lum = clamp(dot(t.rgb, vec3(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    float near = pow(max(1.0 - length(q - u_sun.xy) / u_size.y / 1.2, 0.0), 2.0);
    return sky * lum * lum * near;
}
vec3 shafts(vec2 p) {
    vec2 step = (u_sun.xy - p) * u_shafts.y / 48.0;
    float jitter = fract(52.9829189 * fract(0.06711056 * p.x + 0.00583715 * p.y));
    float sum = 0.0;
    float weight = 0.0;
    for (int k = 0; k < 48; k++) {
        float t = (float(k) + jitter) / 48.0;
        sum += shine(p + step * (float(k) + jitter)) * (1.0 - t);
        weight += 1.0 - t;
    }
    return sum / weight * u_sun.z * u_shafts.x * u_shaft_col;
}
void main() {
    vec2 p = gl_FragCoord.xy;
    vec3 c = u_dof.x > 0.0 ? dof(ivec2(p)) : texelFetch(u_tex, ivec2(p), 0).rgb * u_scale;
    if (u_shafts.x > 0.0 && u_sun.z > 0.0) c += shafts(p);
    c = clamp(c, 0.0, 1.0);
    bool top = p.y > u_size.y * 0.5;
    float r = top ? u_round.x : u_round.y;
    vec2 q = vec2(min(p.x, u_size.x - p.x), min(p.y, u_size.y - p.y));
    float a = 1.0;
    if (r > 0.0 && q.x < r && q.y < r) a = clamp(r - length(vec2(r) - q) + 0.5, 0.0, 1.0);
    o = vec4(to_srgb(c), a);
}
"#;
