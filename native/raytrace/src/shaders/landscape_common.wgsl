// Projection, square pixels and palette conversion shared by all landscape prints.
struct Params {
    size: vec2u,
    seconds: f32,
    scene: u32,
}
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var plate: texture_2d<f32>;
const TAU = 6.28318530718;
const STAGE = vec2f(1100.0, 620.0);

fn sample_plate(xy: vec2f) -> vec4f {
    return round(textureLoad(plate, vec2i(xy), 0) * 255.0);
}

fn hash(cell: vec2f) -> f32 {
    var h = fract(cell.xyx * vec3f(0.1031, 0.1030, 0.0973));
    h += dot(h, h.yzx + 33.33);
    return fract((h.x + h.y) * h.z);
}

// Tile horizontally: a complete transit within the host's 256-second cycle.
fn fog(q: vec2f) -> f32 {
    let cell = floor(q);
    let a = fract(q);
    let w = a*a*(3.0-2.0*a);
    let x = fract(cell.x / 32.0) * 32.0;
    let nx = fract((cell.x+1.0) / 32.0) * 32.0;
    return mix(mix(hash(vec2f(x,cell.y)), hash(vec2f(nx,cell.y)), w.x),
               mix(hash(vec2f(x,cell.y+1.0)), hash(vec2f(nx,cell.y+1.0)), w.x), w.y);
}

// The same two/four/eight-pixel squares carry rock grain and moving light.
// Split some parent cells and keep their neighbours intact; no grid overlay.
fn mosaic(grid: vec2f) -> vec2f {
    let parent = floor(grid / 8.0);
    var pitch = 8.0;
    if hash(parent) < 0.76 {
        pitch = select(4.0, 2.0, hash(floor(grid / 4.0) + 13.0) < 0.34);
    }
    return (floor(grid / pitch) + 0.5) * pitch;
}

fn stage_view(size: vec2f) -> vec4f {
    let scale = min(max(size.x / STAGE.x, size.y / STAGE.y), min(size.x / 752.0, size.y / 518.0));
    let unit = exp2(floor(log2(max(1.0, scale))));
    return vec4f(round(size * 0.5), scale, unit);
}

fn stage_fade(size: vec2f, scale: f32, pixel: vec2f) -> f32 {
    // Measure the silhouette in device pixels, independently of the art grid.
    // Widen the feather inward as margins open; even the first exposed pixel
    // is pure graphite. Half a pixel leaves a flush edge fully visible.
    let margin = (size - STAGE * scale) * 0.5;
    let inside = min(pixel, size - pixel) - margin;
    let feather = max(vec2f(0.5), min(2.0 * margin, vec2f(105.0 * scale)));
    let fade = smoothstep(vec2f(0.0), feather, inside);
    return min(fade.x, fade.y);
}

fn stage_linear(color: vec3f, opacity: f32) -> vec3f {
    let graphite = vec3f(12.0);
    let code = mix(graphite, clamp(color, vec3f(0.0), vec3f(255.0)), opacity) / 255.0;
    return select(pow((code + 0.055) / 1.055, vec3f(2.4)), code / 12.92, code <= vec3f(0.04045));
}
