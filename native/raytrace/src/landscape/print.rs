//! Oneiron Wallpaper v1. An edition bundled in the binary and a copy opened
//! by the user go through the same brushes, atlas and instance stream.
use super::*;
use std::str::SplitWhitespace;

pub const PRINTS: [(&str, &str); 2] = [
    ("rose-aquarium", include_str!("../../wallpapers/rose-aquarium.oneiron-wallpaper")),
    ("rose-clocktower", include_str!("../../wallpapers/rose-clocktower.oneiron-wallpaper")),
];

pub struct Print {
    pub(crate) pixels: Vec<[u8; 4]>,
    pub(crate) layers: Vec<Layer>,
}

// Pack cut-outs side by side on the existing 256-byte upload grid.
const TILE: usize = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize / 4;
type Skyline = [i32; STRIDE as usize / TILE];

/// Per-instance attributes for print.wgsl, in stage coordinates.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Layer {
    bounds: [f32; 4],    // left, top, right, bottom
    placement: [f32; 4], // translation, rotation centre
    motion: [f32; 4],    // drift amplitude xy, cycles, turns
    wave: [f32; 4],      // root, tip, excursion, cycles
    surface: [f32; 4],   // atlas y offset, opacity, scattering, vertical laps
    silver: [f32; 4],    // silver RGB, atlas x offset
    light: [f32; 4],     // light RGB, grain strength
}

impl Layer {
    fn new(silver: [f32; 4], light: [f32; 4]) -> Self {
        Self {
            bounds: [0.; 4],
            placement: [0.; 4],
            motion: [0.; 4],
            wave: [0.; 4],
            surface: [0., 1., 0., 0.],
            silver,
            light,
        }
    }
}

impl Print {
    pub fn title(source: &str) -> Result<&str, String> {
        source
            .trim_start_matches('\u{feff}')
            .lines()
            .next()
            .and_then(|s| s.strip_prefix("oneiron-wallpaper 1 "))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "1: expected oneiron-wallpaper 1 <title>".into())
    }

    pub fn parse(source: &str) -> Result<Self, String> {
        Self::title(source)?;
        let mut print = Self { pixels: Vec::new(), layers: Vec::new() };
        let mut skyline = Skyline::default();
        let mut canvas = Canvas::new(619, DECK);
        let mut layer = Layer::new([1., 0.985, 1.02, 0.], [1., 0.375, 0.072, 1.]);
        for (line, s) in source.lines().enumerate().skip(1) {
            let mut args = s.split_whitespace();
            let Some(op) = args.next() else { continue };
            if op.starts_with('#') {
                continue;
            }
            if op == "layer" {
                print.append(&mut canvas, &mut skyline, layer);
                layer = Layer::new(layer.silver, layer.light);
                canvas.layer = DECK;
                continue;
            }
            let mut args = Args(args);
            paint(&mut canvas, &mut layer, op, &mut args)
                .and_then(|()| if args.0.next().is_some() { Err("extra argument") } else { Ok(()) })
                .map_err(|why| format!("{}: {op}: {why}", line + 1))?;
        }
        print.append(&mut canvas, &mut skyline, layer);
        if print.layers.is_empty() {
            return Err("empty wallpaper".into());
        }
        Ok(print)
    }

    pub(crate) fn height(&self) -> u32 {
        (self.pixels.len() / STRIDE as usize) as u32
    }

    fn append(&mut self, c: &mut Canvas, skyline: &mut Skyline, mut layer: Layer) {
        if layer.surface[2] > 0. {
            c.scatter();
        }
        let (mut left, mut top, mut right, mut bottom) = (W, H, 0, 0);
        for y in 0..H {
            let row = &c.pixels[idx(0, y)..idx(W, y)];
            let visible = |p: &[u8; 4]| p[3] != 0 || p[2] != 0;
            if let Some(x) = row.iter().position(visible) {
                left = left.min(x as i32);
                right = right.max(row.iter().rposition(visible).unwrap() as i32 + 1);
                top = top.min(y);
                bottom = y + 1;
            }
        }
        if top < bottom {
            let tiles = ((right - left) as usize).div_ceil(TILE);
            let (column, y) = skyline
                .windows(tiles)
                .map(|cols| *cols.iter().max().unwrap())
                .enumerate()
                .min_by_key(|&(_, y)| y)
                .unwrap();
            let x = (column * TILE) as i32;
            let end = y + bottom - top;
            skyline[column..column + tiles].fill(end);
            self.pixels.resize(self.pixels.len().max(idx(0, end)), [0; 4]);
            for v in top..bottom {
                let row = idx(x, y + v - top);
                self.pixels[row..row + (right - left) as usize].copy_from_slice(&c.pixels[idx(left, v)..idx(right, v)]);
            }
            layer.bounds = [left as f32, top as f32, right as f32, bottom as f32];
            layer.silver[3] = (x - left) as f32;
            layer.surface[0] = (y - top) as f32;
            self.layers.push(layer);
        }
        c.pixels.fill([0; 4]);
    }
}

type Arg<T> = Result<T, &'static str>;
struct Args<'a>(SplitWhitespace<'a>);
impl<'a> Args<'a> {
    fn word(&mut self) -> Arg<&'a str> {
        self.0.next().ok_or("missing argument")
    }
    fn int(&mut self) -> Arg<i32> {
        self.word()?.parse::<i16>().map(i32::from).map_err(|_| "expected integer")
    }
    fn byte(&mut self) -> Arg<i32> {
        self.word()?.parse::<u8>().map(i32::from).map_err(|_| "expected 0..255")
    }
    fn size(&mut self) -> Arg<i32> {
        self.word()?.parse::<std::num::NonZeroU16>().map(|n| i32::from(n.get())).map_err(|_| "expected positive size")
    }
    fn num(&mut self) -> Arg<f32> {
        Ok(self.int()? as f32)
    }
    fn point(&mut self) -> Arg<Point> {
        Ok((self.int()?, self.int()?))
    }
    fn ink(&mut self) -> Arg<Ink> {
        Ok(lit(self.byte()?, self.byte()?))
    }
    fn rgb(&mut self) -> Arg<[f32; 3]> {
        let word = self.word()?;
        let n = u32::from_str_radix(word, 16).ok().filter(|_| word.len() == 6).ok_or("expected RRGGBB")?;
        Ok([16, 8, 0].map(|s| ((n >> s) & 255) as f32 / 255.))
    }
    fn points(&mut self, n: usize) -> Arg<Vec<Point>> {
        let mut points = Vec::new();
        while self.0.clone().next().is_some() {
            points.push(self.point()?);
        }
        if points.len() < n {
            return Err("too few points");
        }
        Ok(points)
    }
    fn cubic(&mut self) -> Arg<[Point; 4]> {
        Ok([self.point()?, self.point()?, self.point()?, self.point()?])
    }
}

fn paint(c: &mut Canvas, l: &mut Layer, op: &str, a: &mut Args) -> Arg<()> {
    match op {
        "seed" => c.seed = a.word()?.parse().map_err(|_| "expected u32")?,
        "palette" => {
            l.silver[..3].copy_from_slice(&a.rgb()?);
            l.light[..3].copy_from_slice(&a.rgb()?);
        }
        "grain" => l.light[3] = a.byte()? as f32 / 255.,
        "move" => l.placement[..2].copy_from_slice(&[a.num()?, a.num()?]),
        "spin" => {
            l.placement[2..].copy_from_slice(&[a.num()?, a.num()?]);
            l.motion[3] = a.num()?;
        }
        "float" => l.motion[..3].copy_from_slice(&[a.num()?, a.num()?, a.num()?]),
        "wave" => l.wave = [a.num()?, a.num()?, a.num()?, a.num()?],
        "opacity" => l.surface[1] = a.byte()? as f32 / 255.,
        "scatter" => l.surface[2] = a.byte()? as f32 / 100.,
        "rise" => l.surface[3] = a.num()?,
        "material" => {
            c.layer = match a.word()? {
                "still" => DECK,
                "mist" => CLOUD,
                "pulse" => LAMP,
                "glint" => RING,
                "water" => WATER,
                _ => return Err("unknown material"),
            }
        }
        "sky" => c.sky(a.byte()?, a.size()?, a.byte()?),
        "pixelate" => c.pixelate(a.size()?, a.size()?),
        "pool" => {
            let s = a.int()?;
            let f = a.int()?;
            c.pool(a.point()?, a.size()?, a.size()?, s, f);
        }
        "rect" => {
            let k = a.ink()?;
            c.rect(a.int()?, a.int()?, a.size()?, a.size()?, k);
        }
        "poly" => {
            let k = a.ink()?;
            c.poly(&a.points(3)?, k);
        }
        "line" => {
            let k = a.ink()?;
            let w = a.size()?;
            c.path(&a.points(2)?, w, k);
        }
        "curve" => {
            let k = a.ink()?;
            let w = a.size()?;
            c.curve(a.cubic()?, w, k);
        }
        "oval" => {
            let k = a.ink()?;
            let w = a.byte()?;
            c.oval(a.point()?, a.size()?, a.size()?, w, k);
        }
        "clouds" => {
            let h = a.size()?;
            let tone = a.byte()?;
            c.clouds_with_grain(&a.points(2)?, h, tone, l.light[3]);
        }
        "skyline" => {
            let base = a.int()?;
            let tone = a.byte()?;
            let scale = a.byte()?;
            if scale < 2 {
                return Err("skyline scale starts at 2");
            }
            c.skyline(&a.points(2)?, base, tone, scale);
        }
        "bridge" => c.bridge(a.point()?, a.point()?, a.int()?, a.size()?, a.byte()?, a.byte()?),
        "rail" => c.rail(a.point()?, a.point()?, a.size()?, a.size()?, a.byte()?),
        "girder" => c.girder(a.point()?, a.point()?, a.size()?, a.byte()?),
        "truss" => c.truss(a.int()?, a.int()?, a.size()?, a.size()?, a.byte()?),
        "cable" => c.cable(a.point()?, a.point()?, a.int()?, a.size()?),
        "beam" => {
            let k = a.ink()?;
            c.beam(a.point()?, a.point()?, a.size()?, a.size()?, k, l.light[3]);
        }
        "bubbles" => c.bubbles(a.point()?, a.size()?, a.size()?, a.size()?, a.size()?),
        "gleam" => c.gleam(a.point()?, a.size()?, a.size()?, a.byte()?),
        "gear" => c.gear(a.point()?, a.size()?, a.size()?, a.byte()?),
        "chain" => c.chain(a.point()?, a.int()?, a.size()?),
        "lantern" => c.lantern(a.point()?, a.size()?),
        "pipe" => {
            let w = a.size()?;
            c.pipe(&a.points(2)?, w);
        }
        "veil" => {
            let k = a.ink()?;
            c.veil(a.cubic()?, a.cubic()?, k);
        }
        "koi" => c.koi(a.point()?, l.light[3]),
        _ => return Err("unknown brush"),
    }
    Ok(())
}

#[test]
fn pixelate_keeps_the_lit_material_and_allows_fine_overpainting() {
    let print = Print::parse(
        "oneiron-wallpaper 1 Tiles\nrect 10 0 0 0 4 2\nmaterial pulse\nrect 42 40 1 0 1 1\n\
         pixelate 2 8\nmaterial still\nrect 11 5 1 1 1 1",
    )
    .unwrap();
    for (x, y) in [(0, 0), (1, 0), (0, 1)] {
        assert_eq!(print.pixels[idx(x, y)], [32, 24, 0, LAMP]);
    }
    assert_eq!(print.pixels[idx(1, 1)], [11, 5, 0, DECK]);
    assert_eq!(print.pixels[idx(2, 1)], [8, 0, 0, DECK]);
}

#[test]
fn grain_survives_palette_and_layer_changes() {
    let print = Print::parse(
        "oneiron-wallpaper 1 Silk\ngrain 0\nsky 24 310 63\n\
         layer Water\npalette 405aca 63ffeb\nbeam 35 16 400 0 400 270 50 50\n\
         layer Fish\ngrain 51\nkoi 461 349",
    )
    .unwrap();
    assert_eq!(print.layers.iter().map(|l| l.light[3]).collect::<Vec<_>>(), [0., 0., 0.2]);
}

#[test]
fn cloud_grain_changes_shading_without_moving_the_silhouette() {
    let clouds = |setting| {
        Print::parse(&format!("oneiron-wallpaper 1 Mist\n{setting}\nclouds 80 72 40 92 244 132"))
            .unwrap()
            .pixels
    };
    let original = clouds("");
    let clean = clouds("grain 0");
    assert!(original == clouds("grain 255"));
    assert!(original != clean);
    assert!(original.iter().map(|p| p[3]).eq(clean.iter().map(|p| p[3])));
}

#[test]
fn editable_example_uses_the_same_print_format() {
    let source = include_str!("../../wallpapers/moonrise.oneiron-wallpaper");
    let print = Print::parse(source).unwrap();
    assert_eq!(Print::title(source).unwrap(), "月台");
    assert_eq!(print.layers.len(), 3);
    assert_eq!(print.layers[1].surface[3], 3.);
    assert!(print.layers.iter().all(|layer| layer.light[3] == 1.));
    assert_eq!(print.pixels, Print::parse(source).unwrap().pixels);
    for bad in [
        "oneiron-wallpaper 9 Future",
        "oneiron-wallpaper 1 Blank",
        "oneiron-wallpaper 1 Test\npoly 15 20 1 2",
        "oneiron-wallpaper 1 Test\ngrain 256\nsky 30 300 60",
        "oneiron-wallpaper 1 Test\nrail 0 0 1100 300 4 0 40",
    ] {
        assert!(Print::parse(bad).is_err());
    }
}
