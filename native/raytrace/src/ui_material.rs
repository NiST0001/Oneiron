//! Layout-owned UI material inputs, in logical coordinates.
use crate::glass_surface::GlassSurface;

/// Authored linear source colors shared by the native layout-owned lamps.
pub const UI_BLUE: [f32; 3] = [0.30, 0.80, 1.0];
pub const UI_GOLD: [f32; 3] = [1.0, 0.34, 0.052];
/// Rounded sRGB encodings for GPUI foreground ink, not optical inputs.
pub const UI_BLUE_SRGB: u32 = 0x95e7ff;
pub const UI_ORANGE_SRGB: u32 = 0xff681f;
pub const UI_GOLD_SRGB: u32 = 0xff9e40;

const UI_LIGHT_GPU_LIMIT: f32 = 1.0e20;
const UI_EMITTER_PLANE_Z: f32 = 0.495;
// Shared with lens_mount.wgsl for corner brackets and the Oneiron topbar underline.
const UI_LIGHT_MAX_STANDOFF_PX: f32 = 120.0;

/// Shared finite-source bracket plane, halfway toward the UI plane with a logical-pixel rise cap.
pub fn corner_light_plane(front: f32, viewport_height: f32) -> f32 {
    let rise = (UI_LIGHT_MAX_STANDOFF_PX / viewport_height)
        .min(0.5 * (UI_EMITTER_PLANE_Z - front).max(0.));
    UI_EMITTER_PLANE_Z.min(front + rise)
}

/// A layout-owned coloured emitter, in logical pixels and linear RGB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiLightShape {
    Disc { radius: f32 },
    /// Topbar source: emit only toward world +Y, bounded by the source's bottom edge.
    UpwardSegment { end: [f32; 2], stroke: f32, end_ratio: f32, clip: Option<[f32; 4]> },
    UpwardRoundedTrapezoid { top_width: f32, bottom_width: f32, height: f32, radius: f32 },
    Ring { radius: f32, stroke: f32 },
    Segment { end: [f32; 2], stroke: f32 },
    /// Uniform capsule on an explicit positive world-Z emitting plane.
    MountedSegment { end: [f32; 2], stroke: f32, plane_z: f32, clip: Option<[f32; 4]> },
    /// Uniform capsule on a bracket above the 3000 chamfer. Clip only its emitting area.
    ComposerCorner { end: [f32; 2], stroke: f32, clip: Option<[f32; 4]> },
    /// Same capsule geometry, with radiance fading to zero at the end cap.
    FadedSegment { end: [f32; 2], stroke: f32 },
    /// Capsule oriented from peak power to `end_ratio * power`.
    GradedSegment { end: [f32; 2], stroke: f32, end_ratio: f32 },
    /// Horizontal, centered on `UiLight::center`; top is at smaller logical Y.
    /// Widths and height are full extents, with `0 < top_width < bottom_width`.
    Trapezoid { top_width: f32, bottom_width: f32, height: f32 },
    /// Same supporting edges as `Trapezoid`, with tangent circular fillets.
    /// The requested logical radius is limited to fit the supporting edges.
    RoundedTrapezoid { top_width: f32, bottom_width: f32, height: f32, radius: f32 },
    /// Rail sources intersected with the logical scroller mask [left, top, right, bottom].
    ClippedDisc { radius: f32, clip: [f32; 4] },
    ClippedRing { radius: f32, stroke: f32, clip: [f32; 4] },
    ClippedSegment { end: [f32; 2], stroke: f32, faded: bool, clip: [f32; 4] },
    ClippedGradedSegment { end: [f32; 2], stroke: f32, end_ratio: f32, clip: [f32; 4] },
    /// One X-monotone face; sides are logical [x, top_y, bottom_y].
    FilmBand { left: [f32; 3], right: [f32; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiLight {
    pub id: u64,
    pub center: [f32; 2],
    pub viewport: [f32; 2],
    pub color: [f32; 3],
    pub power: f32,
    pub shape: UiLightShape,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuUiLight {
    /// World XY of the center/start, then end XY. Film stores its two
    /// bottom vertices here and the top Ys in shape.yz. For trapezoids the last
    /// two lanes are bottom half-width and either stand-off (sharp) or fillet
    /// radius (rounded; positive for the topbar mount, negative otherwise).
    position: [f32; 4],
    /// Integer kind plus 0.25 upward emission or 0.5 explicit segment-plane tag;
    /// radius/segment profile/trapezoid top half-width, stroke/trapezoid half-height,
    /// and reciprocal logical viewport height. Negative capsule profile is uniform:
    /// Kind 2 caps composer stand-off; 2.5 and 2.75 store the negated actual world Z.
    shape: [f32; 4],
    /// Linear RGB and power.
    color: [f32; 4],
    /// World XY minimum and maximum of the visible source, used for culling and clipping.
    params: [f32; 4],
}

/// Append sixteen attenuation scalars per 64-byte block after the real lights.
pub(crate) fn light_storage_blocks(count: usize) -> Option<usize> {
    count.checked_add(count / 16 + usize::from(count % 16 != 0))
}

pub(crate) fn append_light_attenuations(lights: &mut Vec<GpuUiLight>, attenuations: &[f32]) {
    for chunk in attenuations.chunks(16) {
        let mut lanes = [0.0; 16];
        lanes[..chunk.len()].copy_from_slice(chunk);
        lights.push(GpuUiLight {
            position: lanes[0..4].try_into().unwrap(),
            shape: lanes[4..8].try_into().unwrap(),
            color: lanes[8..12].try_into().unwrap(),
            params: lanes[12..16].try_into().unwrap(),
        });
    }
}

/// Shared direct/flat-reflection bounds of the effective GPU light table.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct UiLightSpans {
    pub(crate) width: u32,
    pub(crate) max_pixel: f32,
    pub(crate) bounds: [[f32; 4]; 4],
}

impl UiLightSpans {
    // An inverted box denotes an empty span, even for very large apertures.
    const EMPTY: [f32; 4] = [f32::MAX, f32::MAX, -f32::MAX, -f32::MAX];

    pub(crate) fn from_gpu(lights: &[GpuUiLight]) -> Self {
        if lights.len() <= 8 {
            // Resolve scans small tables directly.
            return Self::default();
        }
        if u32::try_from(lights.len()).is_err() {
            return Self::default();
        }
        let mut max_pixel = 0.0_f32;
        let mut bounds = [Self::EMPTY; 4];
        let width = lights.len().div_ceil(bounds.len());
        for (span, lights) in bounds.iter_mut().zip(lights.chunks(width)) {
            for light in lights {
                let [r, g, b, power] = light.color;
                // Match lens_light_enabled. Disabled slots still occupy their original indices.
                if !(power > 0.0 && (r > 0.0 || g > 0.0 || b > 0.0)) { continue; }
                max_pixel = max_pixel.max(light.shape[3]);
                let [lx, ly, hx, hy] = light.params;
                if !light.params.into_iter().all(|v| v.abs() < UI_LIGHT_GPU_LIMIT) || lx > hx || ly > hy {
                    return Self::default();
                }
                *span = [span[0].min(lx), span[1].min(ly), span[2].max(hx), span[3].max(hy)];
            }
        }
        Self { width: width as u32, max_pixel, bounds }
    }


}

impl UiLight {
    const TOPBAR_TAB_ID: u64 = 9000;
    const TOPBAR_TAB_HEIGHT: f32 = 5.5;
    const TOPBAR_TAB_CORNER_RADIUS: f32 = 0.8;
    // Nominal bracket reach on the flat face. The optical mount site limits
    // the height at the lower roll to keep the mirror and source overlapping.
    const TOPBAR_TAB_STANDOFF: f32 = 64.0;

    /// ID 9000 in logical pixels. `y_bounds` are the visible top and measured
    /// bottom of the bar, intersected with the slot and viewport by the caller.
    /// `available_width` is the symmetric full width around `x`.
    pub fn topbar_tab(x: f32, y_bounds: [f32; 2], viewport: [f32; 2], available_width: f32) -> Option<Self> {
        let [top, lower] = y_bounds;
        let available_height = lower - top;
        if !(x.is_finite() && available_width.is_finite() && available_width > 0.0 &&
            available_height.is_finite() && available_height > 0.0) { return None; }
        let bottom_width = available_width.min(80.0);
        let height = available_height.min(Self::TOPBAR_TAB_HEIGHT).min(bottom_width * 0.25);
        if !(height > 0.0 && lower - height < lower) { return None; }
        Some(Self {
            id: Self::TOPBAR_TAB_ID, center: [x, lower - height * 0.5], viewport, color: UI_BLUE, power: 7.48,
            shape: UiLightShape::RoundedTrapezoid { top_width: 0.60 * bottom_width, bottom_width, height,
                radius: Self::TOPBAR_TAB_CORNER_RADIUS },
        })
    }

    /// Mount on the full bubble before applying its scroll and overlay clips.
    pub fn message_strip(face: GlassSurface, slot: usize, user: bool) -> Self {
        use crate::appearance::{ASSISTANT_STRIP, USER_STRIP, message_strip_id};
        let inset = 9_f32.min(face.width * 0.25);
        let (role, x) = if user { (USER_STRIP, face.x + face.width - inset) }
            else { (ASSISTANT_STRIP, face.x + inset) };
        let pad = face.corner_radius.min(face.height / 3.);
        Self {
            id: message_strip_id(role, slot),
            center: [x, face.y + pad], viewport: [face.viewport_width, face.viewport_height],
            color: [1.; 3], power: 0.4, // Full RGB comes from the role preset and its edits.
            shape: UiLightShape::MountedSegment {
                end: [x, face.y + face.height - pad], stroke: 2.5_f32.min(inset).min(pad), clip: None,
                plane_z: corner_light_plane(crate::scene::GLASS_FRONT_Z, face.viewport_height),
            },
        }
    }

    /// Explicit topbar emission tag, independent of light IDs and preferences.
    pub fn upward(mut self) -> Self {
        self.shape = match self.shape {
            UiLightShape::Segment { end, stroke } => UiLightShape::UpwardSegment { end, stroke, end_ratio: 1.0, clip: None },
            UiLightShape::GradedSegment { end, stroke, end_ratio } => UiLightShape::UpwardSegment { end, stroke, end_ratio, clip: None },
            UiLightShape::ClippedSegment { end, stroke, faded: false, clip } => UiLightShape::UpwardSegment { end, stroke, end_ratio: 1.0, clip: Some(clip) },
            UiLightShape::ClippedGradedSegment { end, stroke, end_ratio, clip } => UiLightShape::UpwardSegment { end, stroke, end_ratio, clip: Some(clip) },
            UiLightShape::RoundedTrapezoid { top_width, bottom_width, height, radius } => UiLightShape::UpwardRoundedTrapezoid { top_width, bottom_width, height, radius },
            shape => shape,
        };
        self
    }

    fn unrestricted_upward(self) -> Option<Self> {
        let shape = match self.shape {
            UiLightShape::UpwardSegment { end, stroke, end_ratio, clip } => match (end_ratio == 1.0, clip) {
                (true, None) => UiLightShape::Segment { end, stroke },
                (true, Some(clip)) => UiLightShape::ClippedSegment { end, stroke, faded: false, clip },
                (false, None) => UiLightShape::GradedSegment { end, stroke, end_ratio },
                (false, Some(clip)) => UiLightShape::ClippedGradedSegment { end, stroke, end_ratio, clip },
            },
            UiLightShape::UpwardRoundedTrapezoid { top_width, bottom_width, height, radius } => UiLightShape::RoundedTrapezoid { top_width, bottom_width, height, radius },
            _ => return None,
        };
        Some(Self { shape, ..self })
    }

    /// Actual tangent fillet radius in logical pixels; zero for other shapes.
    pub fn trapezoid_corner_radius(self) -> f32 {
        if let Some(light) = self.unrestricted_upward() { return light.trapezoid_corner_radius(); }
        let UiLightShape::RoundedTrapezoid { top_width, bottom_width, height, radius } = self.shape else { return 0.0; };
        if ![top_width, bottom_width, height, radius].into_iter().all(f32::is_finite)
            || !(top_width > 0.0 && bottom_width > top_width && height > 0.0 && radius > 0.0) { return 0.0; }
        // Erode the supporting trapezoid inward by r. The right-side arc
        // centers move left by r*k at the bottom and r/k at the top. Leave
        // at least half of either base between the opposite centers.
        let rise = f64::from(height);
        let run = 0.5 * (f64::from(bottom_width) - f64::from(top_width));
        let k = (rise.hypot(run) + run) / rise;
        radius.min(0.18 * height).min((0.25 * f64::from(bottom_width) / k) as f32)
            .min((0.25 * f64::from(top_width) * k) as f32)
    }

    /// Supporting sharp vertices in logical coordinates, from top-left clockwise.
    pub fn trapezoid_corners(self) -> Option<[[f32; 2]; 4]> {
        if let Some(light) = self.unrestricted_upward() { return light.trapezoid_corners(); }
        let (top_width, bottom_width, height) = match self.shape {
            UiLightShape::Trapezoid { top_width, bottom_width, height } |
            UiLightShape::RoundedTrapezoid { top_width, bottom_width, height, .. } => (top_width, bottom_width, height),
            _ => return None,
        };
        let [x, y] = self.center;
        let (t, b, h) = (0.5 * top_width, 0.5 * bottom_width, 0.5 * height);
        Some([[x-t,y-h], [x+t,y-h], [x+b,y+h], [x-b,y+h]])
    }

    /// A finite capsule with independently authored powers at its centerline
    /// endpoints. Radiance interpolates smoothly and stays constant on each
    /// cap. Equal powers use the ordinary segment; two zero powers omit it.
    pub fn graded_segment(id: u64, start: [f32; 2], end: [f32; 2], viewport: [f32; 2],
                          color: [f32; 3], stroke: f32, powers: [f32; 2]) -> Option<Self> {
        if powers.into_iter().any(|p| !p.is_finite() || p < 0.0) { return None; }
        let (center, end, power, low) = if powers[1] > powers[0] {
            (end, start, powers[1], powers[0])
        } else { (start, end, powers[0], powers[1]) };
        if power == 0.0 { return None; }
        let shape = if power == low { UiLightShape::Segment { end, stroke } }
            else { UiLightShape::GradedSegment { end, stroke, end_ratio: low / power } };
        let light = Self { id, center, viewport, color, power, shape };
        let gpu = light.gpu().ok()?;
        (gpu.position[..2] != gpu.position[2..]).then_some(light)
    }

    /// A finite emissive face between two vertical sections. Supply the
    /// already visible polygon: clip/split at the content mask before packing.
    /// Either side can close to a tip, provided the face has positive area.
    pub fn film_band(id: u64, left: [f32; 3], right: [f32; 3], viewport: [f32; 2],
                     color: [f32; 3], power: f32) -> Option<Self> {
        if power <= 0.0 { return None; }
        let center = [left[0].midpoint(right[0]), left[1].midpoint(right[1]).midpoint(left[2].midpoint(right[2]))];
        let light = Self { id, center, viewport, color, power, shape: UiLightShape::FilmBand { left, right } };
        light.gpu().ok().map(|_| light)
    }

    /// Keep source geometry and its fade origin intact, while hiding sources with
    /// no visible area. The renderer only receives actual viewport candidates.
    pub fn clipped_to(mut self, clip: [f32; 4]) -> Option<Self> {
        if let Some(light) = self.unrestricted_upward() { return light.clipped_to(clip).map(Self::upward); }
        let [left, top, right, bottom] = clip;
        if !clip.into_iter().all(f32::is_finite) || left >= right || top >= bottom { return None; }
        let [x, y] = self.center;
        self.shape = match self.shape {
            UiLightShape::Disc { radius } | UiLightShape::Ring { radius, .. } => {
                let (inner, outer) = match self.shape {
                    UiLightShape::Ring { stroke, .. } => (radius - stroke * 0.5, radius + stroke * 0.5),
                    _ => (0.0, radius),
                };
                if x + outer <= left || x - outer >= right || y + outer <= top || y - outer >= bottom { return None; }
                if x - outer >= left && x + outer <= right && y - outer >= top && y + outer <= bottom {
                    return self.gpu().ok().map(|_| self);
                }
                let min_dist = (x - x.clamp(left, right)).hypot(y - y.clamp(top, bottom));
                let max_dist = (x - left).abs().max((x - right).abs())
                    .hypot((y - top).abs().max((y - bottom).abs()));
                if min_dist >= outer || max_dist <= inner { return None; }
                if let UiLightShape::Ring { stroke, .. } = self.shape {
                    UiLightShape::ClippedRing { radius, stroke, clip }
                } else { UiLightShape::ClippedDisc { radius, clip } }
            }
            UiLightShape::Segment { end, stroke } | UiLightShape::FadedSegment { end, stroke }
            | UiLightShape::GradedSegment { end, stroke, .. }
            | UiLightShape::ComposerCorner { end, stroke, clip: None }
            | UiLightShape::MountedSegment { end, stroke, clip: None, .. } => {
                let r = stroke * 0.5;
                let [ex, ey] = end;
                let [l, t, h, b] = [x.min(ex) - r, y.min(ey) - r, x.max(ex) + r, y.max(ey) + r];
                if h <= left || l >= right || b <= top || t >= bottom { return None; }
                if l >= left && h <= right && t >= top && b <= bottom { return self.gpu().ok().map(|_| self); }
                if !Self::capsule_intersects_clip(self.center, end, r, clip) { return None; }
                if let UiLightShape::MountedSegment { plane_z, .. } = self.shape {
                    UiLightShape::MountedSegment { end, stroke, plane_z, clip: Some(clip) }
                } else if matches!(self.shape, UiLightShape::ComposerCorner { .. }) {
                    UiLightShape::ComposerCorner { end, stroke, clip: Some(clip) }
                } else if let UiLightShape::GradedSegment { end_ratio, .. } = self.shape {
                    UiLightShape::ClippedGradedSegment { end, stroke, end_ratio, clip }
                } else {
                    UiLightShape::ClippedSegment { end, stroke, faded: matches!(self.shape, UiLightShape::FadedSegment { .. }), clip }
                }
            }
            UiLightShape::FilmBand { left: a, right: b } => {
                // A horizontal crop can introduce extra vertices. Only the
                // producer has the whole strip and can split those intervals.
                if a[0] < left || b[0] > right || a[1].min(b[1]) < top || a[2].max(b[2]) > bottom {
                    return None;
                }
                self.shape
            }
            _ => return None,
        };
        self.gpu().ok().map(|_| self)
    }

    fn capsule_intersects_clip(start: [f32; 2], end: [f32; 2], r: f32, clip: [f32; 4]) -> bool {
        let edge = [end[0] - start[0], end[1] - start[1]];
        let span2 = edge[0] * edge[0] + edge[1] * edge[1];
        if !(span2 > 0.0 && r > 0.0) { return false; }
        let mut enter = 0.0_f32;
        let mut leave = 1.0_f32;
        for i in 0..2 {
            if edge[i] == 0.0 {
                if start[i] < clip[i] || start[i] > clip[i+2] { enter = f32::INFINITY; }
            } else {
                let a = (clip[i] - start[i]) / edge[i];
                let b = (clip[i+2] - start[i]) / edge[i];
                enter = enter.max(a.min(b));
                leave = leave.min(a.max(b));
            }
        }
        if enter <= leave { return true; }
        // For disjoint convex polygons the nearest pair is an endpoint and
        // an edge (one of the polygons here is just the segment).
        [start, end].into_iter().any(|[x,y]| {
            (x-x.clamp(clip[0],clip[2])).hypot(y-y.clamp(clip[1],clip[3])) < r
        }) || [[clip[0],clip[1]], [clip[0],clip[3]], [clip[2],clip[1]], [clip[2],clip[3]]]
            .into_iter().any(|[x,y]| {
                let d = [x-start[0], y-start[1]];
                let t = ((d[0]*edge[0]+d[1]*edge[1])/span2).clamp(0.0,1.0);
                (d[0]-edge[0]*t).hypot(d[1]-edge[1]*t) < r
            })
    }

    fn unclipped_shape(self) -> (UiLightShape, Option<[f32; 4]>) {
        use UiLightShape::*;
        match self.shape {
            ComposerCorner { end, stroke, clip } => (Segment { end, stroke }, clip),
            ClippedDisc { radius, clip } => (Disc { radius }, Some(clip)),
            ClippedRing { radius, stroke, clip } => (Ring { radius, stroke }, Some(clip)),
            ClippedSegment { end, stroke, faded, clip } => (
                if faded { FadedSegment { end, stroke } } else { Segment { end, stroke } }, Some(clip)),
            ClippedGradedSegment { end, stroke, end_ratio, clip } => (
                GradedSegment { end, stroke, end_ratio }, Some(clip)),
            shape => (shape, None),
        }
    }

    pub(crate) fn gpu(self) -> Result<GpuUiLight, String> {
        if let UiLightShape::MountedSegment { end, stroke, plane_z, clip } = self.shape {
            if !plane_z.is_finite() || plane_z <= 0.0 { return Err("invalid UI light plane".into()); }
            let shape = match clip {
                Some(clip) => UiLightShape::ClippedSegment { end, stroke, faded: false, clip },
                None => UiLightShape::Segment { end, stroke },
            };
            let mut gpu = Self { shape, ..self }.gpu()?;
            gpu.shape[0] = if crate::appearance::message_strip_target(self.id).is_some() { 2.75 } else { 2.5 };
            gpu.shape[1] = -plane_z;
            return Ok(gpu);
        }
        if let Some(light) = self.unrestricted_upward() {
            let mut gpu = light.gpu()?;
            // Fractional kind bit preserves the 64-byte ABI and every geometric lane.
            gpu.shape[0] += 0.25;
            return Ok(gpu);
        }
        let finite = self.center.into_iter().chain(self.viewport).chain(self.color).chain([self.power]).all(f32::is_finite);
        if !finite || self.viewport.into_iter().any(|v| v <= 0.0) || self.color.into_iter().any(|v| v < 0.0) || self.power < 0.0 {
            return Err("invalid UI light".into());
        }
        let h = self.viewport[1];
        let world = |p: [f32; 2]| [0.8 + (p[0] - self.viewport[0]) / h, 0.5 - p[1] / h];
        let in_range = |gpu: &GpuUiLight| bytemuck::cast_slice::<GpuUiLight, f32>(std::slice::from_ref(gpu))
            .iter().all(|v| v.abs() < UI_LIGHT_GPU_LIMIT);
        if let UiLightShape::FilmBand { left: a, right: b } = self.shape {
            if !(a.into_iter().chain(b).all(f32::is_finite) && a[0] < b[0]
                && a[1] <= a[2] && b[1] <= b[2] && (a[1] < a[2] || b[1] < b[2])) {
                return Err("invalid UI film band".into());
            }
            let [lx, lb] = world([a[0], a[2]]);
            let [rx, rb] = world([b[0], b[2]]);
            let lt = world([a[0], a[1]])[1];
            let rt = world([b[0], b[1]])[1];
            let lo = lb.min(rb);
            let hi = lt.max(rt);
            let area = (rx-lx)*(0.5*(lt-lb)+0.5*(rt-rb));
            let gpu = GpuUiLight { position: [lx, lb, rx, rb], shape: [5.0, lt, rt, h.recip()],
                color: [self.color[0], self.color[1], self.color[2], self.power], params: [lx, lo, rx, hi] };
            if !in_range(&gpu) || !(rx > lx && area > 0.0 && area.is_finite())
                || !(rx-lx).hypot(hi-lo).powi(2).is_finite() {
                return Err("UI film band exceeds GPU range".into());
            }
            return Ok(gpu);
        }
        let center = world(self.center);
        let (shape, clip) = self.unclipped_shape();
        let (kind, end, radius_or_fade, stroke) = match shape {
            UiLightShape::Disc { radius } if radius.is_finite() && radius > 0.0 => (0.0, center, radius / h, 0.0),
            UiLightShape::Ring { radius, stroke } if radius.is_finite() && stroke.is_finite() && radius > 0.0 && stroke > 0.0 && stroke < radius * 2.0 => (1.0, center, radius / h, stroke / h),
            UiLightShape::Segment { end, stroke } | UiLightShape::FadedSegment { end, stroke }
                if end.into_iter().all(f32::is_finite) && stroke.is_finite() && stroke > 0.0 && end != self.center => {
                    let profile = if matches!(self.shape, UiLightShape::ComposerCorner { .. }) {
                        -UI_LIGHT_MAX_STANDOFF_PX / h
                    } else if matches!(shape, UiLightShape::FadedSegment { .. }) { 1.0 } else { 0.0 };
                    (2.0, world(end), profile, stroke / h)
                }
            UiLightShape::GradedSegment { end, stroke, end_ratio }
                if end.into_iter().all(f32::is_finite) && stroke.is_finite() && stroke > 0.0
                    && (0.0..1.0).contains(&end_ratio) && world(end) != center => {
                    // 0 = uniform, 1 = legacy ID250 fade, 2 = graded to zero.
                    let profile = if end_ratio == 0.0 { 2.0 } else { end_ratio };
                    (2.0, world(end), profile, stroke / h)
                }
            UiLightShape::Trapezoid { top_width, bottom_width, height } |
            UiLightShape::RoundedTrapezoid { top_width, bottom_width, height, .. }
                if [top_width, bottom_width, height].into_iter().all(f32::is_finite)
                    && top_width > 0.0 && bottom_width > top_width && height > 0.0 => {
                    let mounted = self.id == Self::TOPBAR_TAB_ID;
                    let (kind, extra) = if matches!(shape, UiLightShape::RoundedTrapezoid { .. }) {
                        let radius = self.trapezoid_corner_radius() / h;
                        if radius <= 0.0 { return Err("invalid UI light fillet".into()); }
                        (4.0, if mounted { radius } else { -radius })
                    } else {
                        (3.0, if mounted { Self::TOPBAR_TAB_STANDOFF / h } else { 0.0 })
                    };
                    (kind, [0.5 * (bottom_width / h), extra], 0.5 * (top_width / h), 0.5 * (height / h))
                }
            _ => return Err("invalid UI light shape".into()),
        };
        let trapezoid = kind >= 3.0;
        let mut bounds = if trapezoid {
            [center[0]-end[0], center[1]-stroke, center[0]+end[0], center[1]+stroke]
        } else {
            let margin = if kind == 2.0 { stroke*0.5 } else { radius_or_fade+stroke*0.5 };
            [center[0].min(end[0])-margin,center[1].min(end[1])-margin,center[0].max(end[0])+margin,center[1].max(end[1])+margin]
        };
        if let Some([l, t, r, b]) = clip {
            if ![l,t,r,b].into_iter().all(f32::is_finite) || l >= r || t >= b {
                return Err("invalid UI light clip".into());
            }
            let lo = world([l,b]);
            let hi = world([r,t]);
            bounds = [bounds[0].max(lo[0]),bounds[1].max(lo[1]),bounds[2].min(hi[0]),bounds[3].min(hi[1])];
            if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
                return Err("UI light outside clip".into());
            }
        }
        let gpu = GpuUiLight { position: [center[0], center[1], end[0], end[1]], shape: [kind, radius_or_fade, stroke, h.recip()], color: [self.color[0], self.color[1], self.color[2], self.power], params: bounds };
        if !in_range(&gpu) || (kind != 2.0 && radius_or_fade <= 0.0) || (kind != 0.0 && stroke <= 0.0) || (trapezoid && end[0] <= radius_or_fade) {
            return Err("UI light exceeds GPU range".into());
        }
        Ok(gpu)
    }
}

/// A local emissive cross.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiEmission {
    pub center: [f32; 2],
    pub viewport: [f32; 2],
    pub rotation: f32,
    /// XY scale applied after rotation around center, in logical coordinates.
    pub scale: [f32; 2],
    pub size: f32,
    pub power: f32,
}

impl UiEmission {
    pub(crate) fn validate(self) -> Result<(), String> {
        if !self.center.into_iter().chain(self.viewport).chain(self.scale).chain([self.rotation, self.size, self.power]).all(f32::is_finite)
            || self.viewport.into_iter().any(|v| v <= 0.0)
            || self.scale.into_iter().any(|v| v <= 0.0)
            || self.size <= 0.0 || self.power < 0.0 {
            return Err("invalid UI emission layout or intensity".into());
        }
        Ok(())
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuUiMaterial {
    /// Cross center (world XY), emitter plane Z, and long half-extent.
    pub position: [f32; 4],
    /// World-space rotation cosine/sine, short half-extent, and power.
    pub shape: [f32; 4],
    /// Attachment primitive index (u32::MAX if absent), XY scale as f32 bits, coloured light count.
    pub indices: [u32; 4],
}

impl GpuUiMaterial {
    pub(crate) fn from_snapshot(snapshot: UiMaterialSnapshot, button_index: u32) -> Self {
        let mut gpu = Self { position: [0.0, 0.0, UI_EMITTER_PLANE_Z, 0.0], shape: [0.0; 4], indices: [button_index, 1.0f32.to_bits(), 1.0f32.to_bits(), 0] };
        if let Some(e) = snapshot.emission {
            gpu.indices[1] = e.scale[0].to_bits();
            gpu.indices[2] = e.scale[1].to_bits();
            let h = e.viewport[1];
            let (sin, cos) = e.rotation.sin_cos();
            gpu.position = [0.8 + (e.center[0] - e.viewport[0]) / h, 0.5 - e.center[1] / h, UI_EMITTER_PLANE_Z, e.size * 0.30 / h];
            // Logical Y points down; the optical plane's Y points up.
            gpu.shape = [cos, -sin, (e.size * 0.06).max(1.0) * 0.5 / h, e.power.min(1.0e4)];
        }
        gpu
    }
}

/// One additional layout-bound glass surface and optional local emitter.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UiMaterialSnapshot {
    pub glass: Option<GlassSurface>,
    pub emission: Option<UiEmission>,
}

impl UiMaterialSnapshot {
    pub(crate) fn validate(self) -> Result<(), String> {
        if let Some(glass) = self.glass { glass.world_geometry().map_err(str::to_owned)?; }
        if let Some(emission) = self.emission { emission.validate()?; }
        Ok(())
    }
}

#[cfg(test)]
#[path = "composer_lamp_mount_tests.rs"]
mod composer_lamp_mount_tests;

#[cfg(test)]
mod tests;
