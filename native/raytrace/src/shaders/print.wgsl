// Editable prints: animate the crop of each layer on the same pixel lattice.
struct Layer {
    @location(0) bounds: vec4f,
    @location(1) placement: vec4f,
    @location(2) motion: vec4f,
    @location(3) wave: vec4f,
    @location(4) surface: vec4f,
    @location(5) silver: vec4f,
    @location(6) light: vec4f,
}
struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) view: vec4f,
    @location(1) @interpolate(flat) bounds: vec4f,
    @location(2) @interpolate(flat) rotation: vec4f,
    @location(3) @interpolate(flat) offset: vec3f,
    @location(4) @interpolate(flat) wave: vec4f,
    @location(5) @interpolate(flat) surface: vec4f,
    @location(6) @interpolate(flat) silver: vec4f,
    @location(7) @interpolate(flat) light: vec4f,
    @location(8) @interpolate(flat) base: u32,
    @location(9) @interpolate(flat) moving: u32,
}

// Reduce whole turns before taking sin/cos so repeats have identical poses.
fn phase(cycles: f32) -> f32 {
    return TAU * fract((p.seconds / 256.0) * cycles);
}

@vertex fn vs(layer: Layer, @builtin(vertex_index) i: u32, @builtin(instance_index) index: u32) -> Vertex {
    let size = vec2f(p.size);
    let angle = phase(layer.motion.w);
    let rot = vec2f(cos(angle), sin(angle));
    let drift = phase(layer.motion.z);
    let shift = layer.placement.xy + layer.motion.xy * vec2f(sin(drift), sin(drift * 2.0) * 0.35 + sin(drift) * 0.65);
    var out: Vertex;
    out.view = stage_view(size);
    out.bounds = layer.bounds;
    out.rotation = vec4f(rot, layer.placement.zw);
    out.moving = u32(any(layer.motion != vec4f(0.0)) || layer.wave.z != 0.0 || layer.surface.w != 0.0);
    out.offset = vec3f(shift, STAGE.y * fract(layer.surface.w * (p.seconds / 256.0)));
    out.wave = vec4f(layer.wave.xyz, phase(layer.wave.w));
    out.surface = layer.surface;
    out.silver = layer.silver;
    out.light = layer.light;
    out.base = index;
    let corners = array<vec2f, 6>(vec2f(0,0), vec2f(1,0), vec2f(1,1), vec2f(1,1), vec2f(0,1), vec2f(0,0));
    let corner = corners[i];
    if index == 0u {
        out.position = vec4f(corner * 2.0 - 1.0, 0.0, 1.0);
    } else {
        var local = mix(layer.bounds.xy, layer.bounds.zw, corner);
        if layer.surface.w != 0.0 { local.y = corner.y * STAGE.y; }
        let pad = vec2f(2.0 + out.view.w / out.view.z) + vec2f(0.0, abs(layer.wave.z));
        let d = local + pad * (2.0 * corner - 1.0) - layer.placement.zw;
        let pt = shift + layer.placement.zw + vec2f(dot(d, vec2f(rot.x,-rot.y)), dot(d, rot.yx));
        let pixel = out.view.xy + (pt - 0.5 * STAGE) * out.view.z;
        out.position = vec4f(pixel / size * vec2f(2.0,-2.0) + vec2f(-1.0,1.0), 0.0, 1.0);
    }
    return out;
}

// Evaluate each texel before interpolation: a material ID is discrete and
// light beyond a silhouette has its own premultiplied coverage.
fn shade(layer: Vertex, point: vec2f, tile: vec2f, grain: f32, t: f32, vignette: f32, fade: f32) -> vec4f {
    var xy = point;
    if layer.surface.w != 0.0 { xy.y -= STAGE.y * floor(xy.y / STAGE.y); }
    if any(xy < layer.bounds.xy) || any(xy >= layer.bounds.zw) {
        if layer.base == 0u { return vec4f(stage_linear(vec3f(12.0), 0.0), 1.0); }
        return vec4f(0.0);
    }
    let ink = sample_plate(xy + vec2f(layer.silver.w, layer.surface.x));
    let mat = u32(ink.a);
    if mat == 0u && ink.z == 0.0 && layer.base != 0u { return vec4f(0.0); }
    var stone = ink.x * mix(1.0, 0.932 + 0.136 * grain, layer.light.w);
    var fire = ink.y;
    var glow = ink.z * select(1.0, layer.surface.z, layer.surface.z > 0.0);
    if mat == 1u { // Two eddies instead of a horizontal pan through the whole sky.
        let bank = fog(tile / vec2f(118.0,58.0) + vec2f(0.83*sin(t), 0.39*cos(t)));
        let haze = fog(tile / vec2f(42.0,17.0) + vec2f(0.94*sin(3.0*t), 0.35*cos(3.0*t)+0.21*sin(5.0*t+tile.x*0.024)));
        stone += (bank - 0.5) * 21.0 + (haze - 0.5) * 13.0;
        glow *= 0.7 + bank * 0.6;
    } else if mat == 11u { // breathing lantern
        let power = 1.0 + 0.135*sin(t*13.0 + xy.x*0.02) + 0.055*sin(t*26.0);
        fire *= power;
        glow *= power;
    } else if mat == 7u { // Small crossing ripples catch individual folds and scales.
        let a = sin(dot(xy, vec2f(0.033, 0.046)) - 5.0*t + sin(0.045*xy.y + 3.0*t));
        let b = sin(dot(xy, vec2f(-0.026, 0.055)) + 6.0*t + sin(0.037*xy.x - 2.0*t));
        let gleam = max(0.0, 0.5*(a+b));
        fire *= 0.965 + 0.21*gleam*gleam + 0.045*layer.light.w*sin(7.0*grain + t*12.0);
    } else if mat == 6u { // wet tiles
        let crest = sin(t*10.0 + xy.y*0.84 + sin(xy.x*0.067-t*5.0));
        fire *= 0.72 + 0.54*crest;
        glow *= 0.84 + 0.24*crest;
    }
    let dye = layer.silver.rgb * stone + layer.light.rgb * (1.22 * fire + 0.72 * glow) + vec3f(0.53 * max(0.0, fire - 109.0));
    let color = stage_linear(dye * vignette, fade);
    if layer.base == 0u { return vec4f(color,1.0); }
    if mat == 0u {
        let coverage = max(color.r, max(color.g, color.b));
        return vec4f(color, coverage) * (layer.surface.y * fade);
    }
    return vec4f(color, 1.0) * layer.surface.y;
}

@fragment fn fs(in: Vertex) -> @location(0) vec4f {
    let fade = stage_fade(vec2f(p.size), in.view.z, in.position.xy);
    if fade == 0.0 {
        if in.base == 0u { return vec4f(stage_linear(vec3f(12.0), 0.0), 1.0); }
        discard;
    }
    let pixel = in.position.xy - in.view.xy;
    let grid = floor(pixel / in.view.w);
    let pitch = in.view.w / in.view.z;
    let center = (grid + 0.5) * pitch + STAGE * 0.5;
    // Static ink and grain stay on the mosaic. Resolve moving edges per output pixel.
    let q = select(floor(center), pixel / in.view.z + STAGE * 0.5 - 0.5, in.moving != 0u);
    let t = phase(4.0);
    let d = q - in.offset.xy - in.rotation.zw;
    let rot = in.rotation.xy;
    var xy = in.rotation.zw + vec2f(dot(d,rot),dot(d,vec2f(-rot.y,rot.x)));
    if in.wave.z != 0.0 && in.wave.y != in.wave.x {
        let u = (xy.x - in.wave.x) / (in.wave.y - in.wave.x);
        let bend = smoothstep(0.0, 1.0, u);
        // Folds at different heights trail the same anchored spine by different amounts.
        let swing = in.wave.w - u * 4.8 + 0.42 * bend * sin(0.014*xy.y + t*3.0);
        xy.y -= in.wave.z * bend * (0.83 * sin(swing) + 0.17 * sin(swing*2.0 + t*3.0));
    }
    xy.y += in.offset.z;
    let tile = mosaic(grid) * pitch + STAGE * 0.5;
    let grain = hash(tile);
    let lens = (q - STAGE * 0.5) / STAGE;
    let vignette = 1.0 - 0.45 * dot(lens, lens);
    let origin = floor(xy);
    var color = shade(in, origin, tile, grain, t, vignette, fade);
    if in.moving != 0u {
        // Magnification widens the texel interior, not its one-pixel coverage ramp.
        let f = saturate((fract(xy) - 0.5) * max(in.view.z, 1.0) + 0.5);
        let right = shade(in, origin + vec2f(1,0), tile, grain, t, vignette, fade);
        let bottom = shade(in, origin + vec2f(0,1), tile, grain, t, vignette, fade);
        let corner = shade(in, origin + vec2f(1,1), tile, grain, t, vignette, fade);
        color = mix(mix(color, right, f.x), mix(bottom, corner, f.x), f.y);
    }
    if color.a == 0.0 { discard; }
    return color;
}
