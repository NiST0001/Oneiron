// SPDX-License-Identifier: MITNC-1.0
// The compositor owns everything behind the window. Only the current GPUI
// color attachment participates in these lookups, in premultiplied display RGB.
@group(0) @binding(0) var backdrop: texture_2d<f32>;
@group(0) @binding(1) var bilinear: sampler;

struct Pane {
    @location(0) bounds: vec4f,
    @location(1) clip: vec4f,
    @location(2) radii: vec4f,
    @location(3) pointer_origin: vec4f,
    @location(4) material: vec4f,
    @location(5) viewport: vec2f,
}
struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) bounds: vec4f,
    @location(1) @interpolate(flat) clip: vec4f,
    @location(2) @interpolate(flat) radii: vec4f,
    @location(3) @interpolate(flat) pointer_origin: vec4f,
    @location(4) @interpolate(flat) material: vec4f,
}
fn corner(i: u32) -> vec2f { return vec2f(f32(i & 1u), f32(i >> 1u)); }
fn project(uv: vec2f) -> vec4f { return vec4f(uv * vec2f(2, -2) + vec2f(-1, 1), 0, 1); }

@vertex fn vs_present(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return project(corner(i));
}
@fragment fn fs_present(@builtin(position) p: vec4f) -> @location(0) vec4f {
    return textureLoad(backdrop, vec2i(p.xy), 0);
}
@vertex fn vs_glass(@builtin(vertex_index) i: u32, pane: Pane) -> Vertex {
    let p = mix(floor(pane.clip.xy), ceil(pane.clip.zw), corner(i));
    return Vertex(project(p / pane.viewport), pane.bounds, pane.clip,
        pane.radii, pane.pointer_origin, pane.material);
}

// Screen's L4 roll, in logical pixels. Only the optical normal tilts;
// GPUI has already projected the footprint and the matching foreground.
fn rolled_normal(q: vec2f, local: vec2f, d: f32, edge: f32, tilt: vec2f) -> vec3f {
    let axis = select(vec2f(0, 1), vec2f(1, 0), q.x > q.y);
    let outward = max(q, vec2f(0));
    let gradient = sign(local) * select(axis, outward / max(length(outward), 0.0001), any(q > vec2f(0)));
    let x = saturate(1.0 + d / edge);
    let y = sqrt(sqrt((1.0 - x) * (1.0 + x) * (1.0 + x*x)));
    let n = vec3f(gradient * (x*x*x), y*y*y);
    let slope = 0.19 * tilt;
    return normalize(vec3f(n.xy + slope*n.z, max(0.0, n.z - dot(slope, n.xy))));
}

// A positive-weight sunflower disc. Shift the RGB kernel centroids in
// opposite directions along the refracted ray without tripling texture reads.
fn frost(uv: vec2f, unit: vec2f, normal: vec2f, strong: bool) -> vec4f {
    let radius = select(5.0, 21.0, strong);
    let count = select(12u, 56u, strong);
    var dir = vec2f(1, 0);
    var total = vec4f(0);
    var weights = vec4f(0);
    for (var i = 0u; i < count; i++) {
        let r2 = (f32(i) + 0.5) / f32(count);
        let delta = dir * sqrt(r2);
        let split = dot(normal, delta) * select(0.68, 0.16, strong);
        let w = (1.0 - 0.86*r2) * vec4f(1.0 + split, 1, 1.0 - split, 1);
        total += textureSampleLevel(backdrop, bilinear, uv + delta*radius*unit, 0.0) * w;
        weights += w;
        dir = mat2x2f(-0.737369, 0.675490, -0.675490, -0.737369) * dir;
    }
    let blurred = total / weights;
    return vec4f(min(blurred.rgb, vec3f(blurred.a)), blurred.a);
}

@fragment fn fs_glass(v: Vertex) -> @location(0) vec4f {
    let px = v.position.xy;
    let scale = v.material.x;
    let lift = saturate(v.material.y);
    let strong = v.material.z > 0.5;
    let half_size = (v.bounds.zw - v.bounds.xy) * (0.5 / scale);
    let center = (v.bounds.xy + v.bounds.zw) * (0.5 / scale);
    let point = px / scale;
    let local = point - center;
    let radii = select(v.radii.xy, v.radii.wz, local.y > 0.0);
    let radius = min(select(radii.x, radii.y, local.x > 0.0) / scale, min(half_size.x, half_size.y));
    let q = abs(local) - half_size + radius;
    let d = length(max(q, vec2f(0))) + min(max(q.x, q.y), 0.0) - radius;
    let clip_d = max(v.clip.xy - px, px - v.clip.zw);
    let coverage = saturate(0.5 - max(d*scale, max(clip_d.x, clip_d.y)));
    if (coverage == 0.0) { discard; }

    let pointer = v.pointer_origin.xy;
    let tilt = clamp((pointer - center) / half_size, vec2f(-1), vec2f(1)) * lift;
    let edge = min(3.8 + lift, 0.45 * min(half_size.x, half_size.y));
    let n = rolled_normal(q, local, d, edge, tilt);
    let unit = vec2f(scale) / vec2f(textureDimensions(backdrop));
    let uv = point * unit;
    let bend = (1.0 - 1.0 / 1.49) * min(18.0, 1.2 * min(half_size.x, half_size.y));
    let through = frost(uv - n.xy*bend*unit, unit, n.xy, strong);
    let mirror = reflect(vec3f(0, 0, -1), n);
    let bevel = 1.0 - n.z;
    let fresnel = 0.04 + 0.36 * bevel * bevel;
    let contour = 0.25 + 0.75 * smoothstep(0.0, 0.25, bevel);

    // A soft, world-anchored light field remains visible over a uniform
    // translucent window. The actual scene reflection stays local to the pane.
    let world = point + v.pointer_origin.zw + mirror.xy * 94.0;
    let phase = dot(world, vec2f(0.009, -0.005)) + dot(pointer, vec2f(0.001, 0.0006));
    let band = smoothstep(-0.6, 0.95, cos(phase + 0.55*sin(world.y * 0.012)));
    let facing = saturate(0.5 - dot(n.xy, vec2f(0.25, 0.43)));
    let cursor = point + mirror.xy * 45.0 - pointer;
    let glint = lift / (1.0 + dot(cursor, cursor) / 4900.0);
    let sky = mix(vec3f(0.65, 0.77, 0.92), vec3f(1.0, 0.94, 0.82), band);
    let tint = mix(vec3f(0.11, 0.12, 0.14), sky, 0.05 + 0.13*band + 0.14*glint);
    let coat = select(0.14 + 0.07*lift, 0.84, strong);
    var pane = through * (1.0 - coat) + vec4f(tint * coat, coat);
    var reflected = through.rgb;
    if (!strong) {
        reflected = textureSampleLevel(backdrop, bilinear, uv + mirror.xy * 12.0 * unit, 0.0).rgb;
    }
    let light = 0.07 + facing * (0.5 + 0.53*band) + 0.5*glint;
    let shine = saturate(fresnel*contour*light + 0.04*band + 0.065*glint);
    pane = mix(pane, vec4f(sky * 0.8 + reflected * 0.2, 1.0), shine);
    let original = textureLoad(backdrop, vec2i(px), 0);
    return mix(original, pane, coverage * saturate(v.material.w));
}
