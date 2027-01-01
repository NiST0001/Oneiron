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
    @location(5) viewport: vec4f,
    @location(6) optics: vec4f,
    @location(7) lights: vec4f,
    @location(8) accent: vec4f,
}
struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) bounds: vec4f,
    @location(1) @interpolate(flat) clip: vec4f,
    @location(2) @interpolate(flat) radii: vec4f,
    @location(3) @interpolate(flat) pointer_origin: vec4f,
    @location(4) @interpolate(flat) material: vec4f,
    @location(5) @interpolate(flat) selected: f32,
    @location(6) @interpolate(flat) optics: vec4f,
    @location(7) @interpolate(flat) lights: vec4f,
    @location(8) @interpolate(flat) accent: vec4f,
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
    return Vertex(project(p / pane.viewport.xy), pane.bounds, pane.clip,
        pane.radii, pane.pointer_origin, pane.material, pane.viewport.z, pane.optics, pane.lights, pane.accent);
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
fn frost(uv: vec2f, unit: vec2f, normal: vec2f, strong: bool, optics: vec4f) -> vec4f {
    let radius = select(5.0 * optics.x, 21.0, strong);
    if (radius == 0.0) { return textureSampleLevel(backdrop, bilinear, uv, 0.0); }
    let count = select(12u, 56u, strong);
    var dir = vec2f(1, 0);
    var total = vec4f(0);
    var weights = vec4f(0);
    for (var i = 0u; i < count; i++) {
        let r2 = (f32(i) + 0.5) / f32(count);
        let delta = dir * sqrt(r2);
        let split = dot(normal, delta) * min(0.98, select(0.68, 0.16, strong) * optics.w);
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
    let delta = abs(local) - half_size;
    var q = delta + radius;
    var d = length(max(q, vec2f(0))) + min(max(q.x, q.y), 0.0) - radius;
    if (v.material.z < 0.0) {
        // The diagonal and the four short corner lights share the same cut.
        let diagonal = (delta.x + delta.y - v.material.z) * 0.70710678;
        let side = max(delta.x, delta.y);
        d = max(side, diagonal);
        q = select(delta, vec2f(1.0), diagonal > side);
    }
    let clip_d = max(v.clip.xy - px, px - v.clip.zw);
    let coverage = saturate(0.5 - max(d*scale, max(clip_d.x, clip_d.y)));
    if (coverage == 0.0) { discard; }

    let pointer = v.pointer_origin.xy;
    let tilt = clamp((pointer - center) / half_size, vec2f(-1), vec2f(1)) * lift;
    let edge = min((3.8 + lift) * max(v.lights.x, 0.1), 0.45 * min(half_size.x, half_size.y));
    let n = rolled_normal(q, local, d, edge, tilt);
    let unit = vec2f(scale) / vec2f(textureDimensions(backdrop));
    let uv = point * unit;
    let bend = v.optics.z * (1.0 - 1.0 / 1.49) * min(18.0, 1.2 * min(half_size.x, half_size.y));
    let through = frost(uv - n.xy*bend*unit, unit, n.xy, strong, v.optics);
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
    let falloff = 1.0 + dot(cursor, cursor) / max(1.0, v.lights.w * v.lights.w);
    let glint = v.lights.y * (0.32 + 0.68 * lift) / (falloff * falloff);
    let sky = mix(vec3f(0.65, 0.77, 0.92), vec3f(1.0, 0.94, 0.82), band);
    let tint = mix(vec3f(0.11, 0.12, 0.14), sky, 0.05 + 0.13*band + 0.14*glint);
    let coat = select(0.14 + 0.07*lift, 0.84, strong);
    var pane = through * (1.0 - coat) + vec4f(tint * coat, coat);
    var reflected = through.rgb;
    if (!strong) {
        reflected = textureSampleLevel(backdrop, bilinear, uv + mirror.xy * 12.0 * unit, 0.0).rgb;
    }
    let light = 0.07 + facing * (0.5 + 0.53*band) + 0.5*glint;
    let shine = saturate(v.optics.y * (fresnel*contour*light + 0.04*band));
    pane = mix(pane, vec4f(sky * 0.8 + reflected * 0.2, 1.0), shine);
    // A pointer lamp on every receiving face and four finite diagonal emitters.
    // Fold into one quadrant and project onto the actual chamfer segment.
    var lamp = glint * (0.13 + 0.27 * bevel);
    if (v.material.z < 0.0) {
        let cut = -v.material.z;
        let u = clamp(0.5 * (delta.x - delta.y + cut), 0.0, cut);
        let to_edge = delta - vec2f(u - cut, -u);
        let distance = length(to_edge);
        let lobe = 1.0 + dot(to_edge, to_edge) / 68.0;
        let core = 1.0 - smoothstep(1.0, 1.0 + 1.0 / scale, distance);
        lamp += v.lights.z * (v.selected + (1.0 - v.selected) * lift * 0.09)
            * (0.52 / (lobe * lobe) + core);
    }
    pane = mix(pane, vec4f(v.accent.rgb, 1.0), saturate(lamp));
    let original = textureLoad(backdrop, vec2i(px), 0);
    return mix(original, pane, coverage * saturate(v.material.w));
}
