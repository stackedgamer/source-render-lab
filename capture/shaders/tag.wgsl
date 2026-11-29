// Name tags (docs/name-tags.md), compiled with trail.wgsl (its Params, buffer and depth): a runner's tag, a picture
// the runner drew, pixel for pixel on screen with its bottom edge centred over the runner's head (`colour.xyz`, the
// world point), hidden where the game drew something nearer. Params as trail.wgsl's, with `radius` and `glow` the
// tag's width and height in pixels, `base` its first texel and `count` its width in texels.

@vertex
fn vs_tag(@builtin(vertex_index) vi: u32) -> Out {
    let c = to_view(p.colour.xyz);
    if (c.z < p.up.w + 1.0) {
        return culled();
    }
    let pc = to_pixels(c);
    // Whole pixels, so the text stays as sharp as it was drawn.
    let left = round(pc.x - p.radius * 0.5);
    let top = round(pc.y - p.glow);
    let xs = array<f32, 6>(0.0, 1.0, 1.0, 0.0, 1.0, 0.0);
    let ys = array<f32, 6>(0.0, 0.0, 1.0, 0.0, 1.0, 1.0);
    let x = left + xs[vi] * p.radius;
    let y = top + ys[vi] * p.glow;
    var o: Out;
    // WGSL's clip space has y up (naga turns it into Vulkan's).
    o.pos = vec4(x / p.fwd.w * 2.0 - 1.0, 1.0 - y / p.colour.w * 2.0, 0.5, 1.0);
    o.a = c;
    o.b = vec3(0.0);
    o.ages = vec2(left, top);
    o.speeds = vec2(0.0);
    return o;
}

fn tag_texel(in: Out, scene: f32) -> vec4<f32> {
    let ix = i32(floor(in.pos.x - in.ages.x));
    let iy = i32(floor(in.pos.y - in.ages.y));
    if (ix < 0 || iy < 0 || ix >= i32(p.radius) || iy >= i32(p.glow)) {
        discard;
    }
    // Hidden behind what the game drew nearer than the runner's head, softly over a few units.
    let shown = 1.0 - smoothstep(0.0, 8.0, in.a.z - scene);
    if (shown <= 0.0) {
        discard;
    }
    return pts[p.base + u32(iy) * p.count + u32(ix)] * shown;
}

@fragment
fn fs_tag_ms(in: Out) -> @location(0) vec4<f32> {
    return tag_texel(in, distance(textureLoad(depth_ms, vec2<i32>(in.pos.xy), 0)));
}

@fragment
fn fs_tag_one(in: Out) -> @location(0) vec4<f32> {
    return tag_texel(in, distance(textureLoad(depth_one, vec2<i32>(in.pos.xy), 0)));
}
