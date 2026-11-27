// The editor viewer's shaders: each the processor's arithmetic from
// srl_editor::compose (grade.rs, look/, draw.rs) line for line, on whole 8-bit
// values where it works on them and with its own tables, so the viewer shows
// what the export makes. Pixels are RGBA8 textures read with texelFetch; row 0
// is the picture's top row; one fragment per pixel, by gl_FragCoord.

/// One triangle covering the target.
pub(super) const TRI_VS: &str = r#"
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

/// Shared by every pass: reading and writing whole 8-bit values, and where a
/// full-size position falls between the points of a smaller grid (soft.rs `Up::between`).
const COMMON: &str = r#"
out vec4 o_col;
ivec2 here() { return ivec2(gl_FragCoord.xy); }
ivec4 px(sampler2D t, ivec2 p) { return ivec4(texelFetch(t, p, 0) * 255.0 + 0.5); }
void put(ivec4 v) { o_col = vec4(v) / 255.0; }
int luma8(ivec4 c) { return (54 * c.r + 183 * c.g + 19 * c.b) >> 8; }
// (low, high, how far) for position i of n among m.
vec3 between(int i, int n, int m) {
    float f = clamp((float(i) + 0.5) * float(m) / float(n) - 0.5, 0.0, float(m - 1));
    float lo = floor(f);
    return vec3(lo, min(lo + 1.0, float(m - 1)), f - lo);
}
// A small plane at full-size pixel p (bilinear: down first, then across, as Up does).
vec4 up(sampler2D s, ivec2 p, ivec2 full) {
    ivec2 n = textureSize(s, 0);
    vec3 bx = between(p.x, full.x, n.x);
    vec3 by = between(p.y, full.y, n.y);
    vec4 a0 = texelFetch(s, ivec2(int(bx.x), int(by.x)), 0);
    vec4 a1 = texelFetch(s, ivec2(int(bx.x), int(by.y)), 0);
    vec4 b0 = texelFetch(s, ivec2(int(bx.y), int(by.x)), 0);
    vec4 b1 = texelFetch(s, ivec2(int(bx.y), int(by.y)), 0);
    vec4 r0 = a0 + (a1 - a0) * by.z;
    vec4 r1 = b0 + (b1 - b0) * by.z;
    return r0 + (r1 - r0) * bx.z;
}
int whole(float x) { return int(x + 256.5) - 256; }
ivec4 add_rgb(ivec4 c, int d) { return ivec4(clamp(c.rgb + d, 0, 255), c.a); }
"#;

/// Colour without sharpness (grade.rs `tone`): u_tab is 256 × 4, rows the
/// red, green and blue tables and the saturation factor.
const TONE: &str = r#"
uniform sampler2D u_src;
uniform sampler2D u_tab;
uniform int u_only;
int tab(int row, int v) { return int(texelFetch(u_tab, ivec2(v, row), 0).r); }
void main() {
    ivec4 c = px(u_src, here());
    int r = tab(0, c.r), g = tab(1, c.g), b = tab(2, c.b);
    if (u_only == 0) {
        int y = (54 * r + 183 * g + 19 * b + 128) >> 8;
        int k = tab(3, (max(r, max(g, b)) - min(r, min(g, b))) & 255);
        r = clamp(y + (((r - y) * k + 128) >> 8), 0, 255);
        g = clamp(y + (((g - y) * k + 128) >> 8), 0, 255);
        b = clamp(y + (((b - y) * k + 128) >> 8), 0, 255);
    }
    put(ivec4(r, g, b, c.a));
}
"#;

/// Sharpness (grade.rs `sharpen`): the outermost pixels stay.
const SHARPEN: &str = r#"
uniform sampler2D u_src;
uniform int u_k;
void main() {
    ivec2 p = here();
    ivec2 s = textureSize(u_src, 0);
    ivec4 c = px(u_src, p);
    if (p.x == 0 || p.y == 0 || p.x == s.x - 1 || p.y == s.y - 1) { put(c); return; }
    ivec4 around = px(u_src, p + ivec2(0, 1)) + px(u_src, p - ivec2(0, 1))
        + px(u_src, p + ivec2(1, 0)) + px(u_src, p - ivec2(1, 0));
    put(clamp(c + ((u_k * (4 * c - around) + 512) >> 10), 0, 255));
}
"#;

/// The small copy (soft.rs `shrink`): each small pixel the average over its
/// area. u_kind 0: clarity's brightness and its square; 1: glow's bright
/// parts in linear light (u_tab row 0 how much glows, row 1 linear light).
const SHRINK: &str = r#"
uniform sampler2D u_src;
uniform sampler2D u_tab;
uniform int u_kind;
uniform ivec2 u_small;
void main() {
    ivec2 q = here();
    ivec2 s = textureSize(u_src, 0);
    int x0 = q.x * s.x / u_small.x, x1 = (q.x + 1) * s.x / u_small.x;
    int y0 = q.y * s.y / u_small.y, y1 = (q.y + 1) * s.y / u_small.y;
    vec3 acc = vec3(0.0);
    for (int y = y0; y < y1; y++) {
        for (int x = x0; x < x1; x++) {
            ivec4 c = px(u_src, ivec2(x, y));
            if (u_kind == 0) {
                float l = float(54 * c.r + 183 * c.g + 19 * c.b) / (256.0 * 255.0);
                acc.xy += vec2(l, l * l);
            } else {
                float k = texelFetch(u_tab, ivec2(luma8(c), 0), 0).r;
                if (k != 0.0) {
                    vec3 lin = vec3(texelFetch(u_tab, ivec2(c.r, 1), 0).r, texelFetch(u_tab, ivec2(c.g, 1), 0).r,
                        texelFetch(u_tab, ivec2(c.b, 1), 0).r);
                    acc += lin * k;
                }
            }
        }
    }
    float k = 1.0 / float(max((y1 - y0) * (x1 - x0), 1));
    o_col = vec4(acc * k, 0.0);
}
"#;

/// A box blur of radius u_r (fractional) along u_dir, the ends held (soft.rs `box_line`).
const BLUR: &str = r#"
uniform sampler2D u_src;
uniform ivec2 u_dir;
uniform float u_r;
vec4 at(ivec2 p) {
    ivec2 s = textureSize(u_src, 0);
    return texelFetch(u_src, clamp(p, ivec2(0), s - 1), 0);
}
void main() {
    ivec2 p = here();
    int whole_r = int(floor(u_r));
    float frac = u_r - float(whole_r);
    float norm = 1.0 / (2.0 * float(whole_r) + 1.0 + 2.0 * frac);
    vec4 sum = vec4(0.0);
    for (int i = -whole_r; i <= whole_r; i++) sum += at(p + u_dir * i);
    o_col = (sum + frac * (at(p - u_dir * (whole_r + 1)) + at(p + u_dir * (whole_r + 1)))) * norm;
}
"#;

/// Clarity's guided filter fit from the blurred mean and mean square.
const FIT: &str = r#"
uniform sampler2D u_src;
uniform float u_eps;
void main() {
    vec4 s = texelFetch(u_src, here(), 0);
    float v = max(s.y - s.x * s.x, 0.0);
    float a = v / (v + u_eps);
    o_col = vec4(a, s.x * (1.0 - a), 0.0, 0.0);
}
"#;

/// Clarity on the full picture (soft.rs `clarity`).
const CLARITY: &str = r#"
uniform sampler2D u_src;
uniform sampler2D u_fit;
uniform float u_k;
void main() {
    ivec2 p = here();
    ivec4 c = px(u_src, p);
    vec4 f = up(u_fit, p, textureSize(u_src, 0));
    float y = float(54 * c.r + 183 * c.g + 19 * c.b) / (256.0 * 255.0);
    float base = f.x * y + f.y;
    float e = 2.0 * y - 1.0;
    float ends = (e * e) * (e * e);
    int d = whole(u_k * (y - base) * (1.0 - ends) * 255.0);
    put(add_rgb(c, d));
}
"#;

/// The glow on the small copy from its two blurs: its square root in 0-255.
const GLOW_MIX: &str = r#"
uniform sampler2D u_narrow;
uniform sampler2D u_wide;
uniform float u_strength;
void main() {
    vec3 a = texelFetch(u_narrow, here(), 0).rgb;
    vec3 b = texelFetch(u_wide, here(), 0).rgb;
    o_col = vec4(sqrt(min((0.6 * a + 0.4 * b) * u_strength * 3.0, vec3(1.0))) * 255.0, 0.0);
}
"#;

/// After clarity, each pixel by itself (look/mod.rs order): the glow laid
/// over (u_screen: soft.rs `screen_table`, 256 × 256), the vignette, the
/// grain (grain.rs), then the bars.
const FINISH: &str = r#"
uniform sampler2D u_src;
uniform sampler2D u_glow;
uniform sampler2D u_screen;
uniform sampler2D u_vig;
uniform sampler2D u_weight;
uniform int u_has_glow;
uniform int u_has_vig;
uniform int u_has_grain;
uniform ivec2 u_grid;
uniform uint u_seed;
uniform int u_bars;
uint hash(uint x, uint y, uint seed) {
    uint h = (x * 0x8da6b343u) ^ (y * 0xd8163841u) ^ (seed * 0xcb1ab31fu);
    h ^= h >> 16;
    h *= 0x7feb352du;
    h ^= h >> 15;
    h *= 0x846ca68bu;
    return h ^ (h >> 16);
}
float speck(int x, int y) {
    uint h = hash(uint(x), uint(y), u_seed);
    return (float(h & 0xffffu) + float(h >> 16)) / 65535.0 - 1.0;
}
float along(int i, int n) {
    float v = (float(i) + 0.5) / float(n) * 2.0 - 1.0;
    return v * v / 2.0;
}
void main() {
    ivec2 p = here();
    ivec2 s = textureSize(u_src, 0);
    ivec4 c = px(u_src, p);
    if (u_has_glow == 1) {
        vec4 g = up(u_glow, p, s);
        for (int ch = 0; ch < 3; ch++) {
            if (g[ch] >= 0.5) c[ch] = int(texelFetch(u_screen, ivec2(int(g[ch] + 0.5), c[ch]), 0).r * 255.0 + 0.5);
        }
    }
    if (u_has_vig == 1) {
        int k = int(texelFetch(u_vig, ivec2(int((along(p.x, s.x) + along(p.y, s.y)) * 1023.0), 0), 0).r);
        if (k < 256) c.rgb = (c.rgb * k + 128) >> 8;
    }
    if (u_has_grain == 1) {
        float n;
        if (u_grid.x == 0) {
            n = speck(p.x, p.y);
        } else {
            vec3 bx = between(p.x, s.x, u_grid.x);
            vec3 by = between(p.y, s.y, u_grid.y);
            float a0 = speck(int(bx.x), int(by.x)), a1 = speck(int(bx.x), int(by.y));
            float b0 = speck(int(bx.y), int(by.x)), b1 = speck(int(bx.y), int(by.y));
            float r0 = a0 + (a1 - a0) * by.z;
            float r1 = b0 + (b1 - b0) * by.z;
            n = r0 + (r1 - r0) * bx.z;
        }
        int d = whole(n * texelFetch(u_weight, ivec2(luma8(c), 0), 0).r);
        if (d != 0) c = add_rgb(c, d);
    }
    if (p.y < u_bars || p.y >= s.y - u_bars) c.rgb = ivec3(0);
    put(c);
}
"#;

/// Half as wide and high from u_at onwards: each pixel the average of four (draw.rs `halve`).
const HALVE: &str = r#"
uniform sampler2D u_src;
uniform ivec2 u_at;
void main() {
    ivec2 p = u_at + 2 * here();
    ivec4 sum = px(u_src, p) + px(u_src, p + ivec2(1, 0)) + px(u_src, p + ivec2(0, 1)) + px(u_src, p + ivec2(1, 1));
    put((sum + 2) >> 2);
}
"#;

/// A layer onto the canvas (draw.rs `draw`): u_cols and u_rows hold each
/// target pixel's taps (the two source pixels, how far between, how much
/// covered; cover 0: untouched). u_mode 0 in front, 1 added.
const DRAW: &str = r#"
uniform sampler2D u_dst;
uniform sampler2D u_src;
uniform sampler2D u_cols;
uniform sampler2D u_rows;
uniform ivec2 u_at;
uniform int u_k;
uniform int u_mode;
void main() {
    ivec2 p = here();
    ivec4 o = px(u_dst, p);
    ivec4 cx = ivec4(texelFetch(u_cols, ivec2(p.x, 0), 0));
    ivec4 cy = ivec4(texelFetch(u_rows, ivec2(p.y, 0), 0));
    int k = (u_k * cx.w * cy.w + 32768) >> 16;
    if (cx.w == 0 || cy.w == 0 || k == 0) { put(o); return; }
    ivec4 s00 = px(u_src, u_at + ivec2(cx.x, cy.x)), s10 = px(u_src, u_at + ivec2(cx.y, cy.x));
    ivec4 s01 = px(u_src, u_at + ivec2(cx.x, cy.y)), s11 = px(u_src, u_at + ivec2(cx.y, cy.y));
    ivec4 a = s00 * (256 - cx.z) + s10 * cx.z;
    ivec4 b = s01 * (256 - cx.z) + s11 * cx.z;
    ivec4 v = (a * (256 - cy.z) + b * cy.z + 32768) >> 16;
    if (u_mode == 0) {
        int ka = (v.a * k + 127) / 255;
        put(min((v * k + o * (256 - ka) + 128) >> 8, ivec4(255)));
    } else {
        put(min(o + ((v * k + 128) >> 8), ivec4(255)));
    }
}
"#;

/// A crossfade's added-up layer in front of the canvas (draw.rs `over_all`).
const OVER_ALL: &str = r#"
uniform sampler2D u_dst;
uniform sampler2D u_layer;
void main() {
    ivec4 o = px(u_dst, here());
    ivec4 l = px(u_layer, here());
    int keep = 256 - (l.a * 256 + 127) / 255;
    put(min(l + ((o * keep + 128) >> 8), ivec4(255)));
}
"#;

/// The finished picture into the texture the window shows (scaled if its size differs).
const SHOW: &str = r#"
uniform sampler2D u_src;
uniform vec2 u_size;
void main() {
    o_col = vec4(texture(u_src, gl_FragCoord.xy / u_size).rgb, 1.0);
}
"#;

/// Every pass's fragment shader, by name.
pub(super) fn all() -> [(&'static str, String); 12] {
    let f = |s: &str| format!("{COMMON}{s}");
    [
        ("tone", f(TONE)),
        ("sharpen", f(SHARPEN)),
        ("shrink", f(SHRINK)),
        ("blur", f(BLUR)),
        ("fit", f(FIT)),
        ("clarity", f(CLARITY)),
        ("glow_mix", f(GLOW_MIX)),
        ("finish", f(FINISH)),
        ("halve", f(HALVE)),
        ("draw", f(DRAW)),
        ("over_all", f(OVER_ALL)),
        ("show", f(SHOW)),
    ]
}
