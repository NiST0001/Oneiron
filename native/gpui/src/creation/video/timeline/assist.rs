//! Frame browsing never commits a cursor. Pan through the same captured drag.
use super::*;
use std::time::Duration;

#[derive(Default)]
pub(in crate::creation::video) struct Assist {
    pub skim: bool,
    pub follow: bool,
    pub preview: Option<i64>,
    candidate: Option<(i64,Instant)>,
    last: Option<Instant>,
}

impl VideoState {
    pub(in crate::creation::video) fn finish_skim(&mut self, data: &Value) {
        self.assist.candidate = None;
        if self.assist.preview.take().is_none() || self.playback.playing() || self.shuttle.is_some() { return; }
        if self.preview_file(data).is_some() {
            self.playback.stop();
        } else {
            self.playback.seek_still(self.cursor);
        }
    }
}

impl CreationPanel {
    pub(in crate::creation::video) fn assist_timeline(&mut self, seq:&Rc<Value>, window:&mut Window,cx:&mut Context<Self>) {
        let point = window.mouse_position();
        let bounds = self.video.timeline.bounds().intersect(&self.video.desk.tracks.bounds());
        let now = Instant::now();
        let dt = now.duration_since(self.video.assist.last.replace(now).unwrap_or(now)).as_secs_f32().min(0.04);
        if let Some(d) = &self.video.drag && matches!(d.target, Target::Block{..}|Target::Asset(_)|Target::Marquee{..})
            && bounds.contains(&point) {
            let speed = ((point.x-bounds.left()).as_f32()-36.).min(0.) + (36.-(bounds.right()-point.x).as_f32()).max(0.);
            if speed != 0. {
                let old = self.video.timeline.offset().x;
                self.video.pan(old.as_f32()-speed*dt*22.);
                if old != self.video.timeline.offset().x {
                    self.drag_input(crate::controls::slider::SliderInput::Preview(point.x),point,cx);
                    window.request_animation_frame();
                }
            }
        }
        let enabled = self.video.assist.skim && self.transport_ready() && self.video.drag.is_none()
            && self.video.scrub.is_none() && self.video.shuttle.is_none() && self.video.playing.is_none()
            && !self.video.playback.playing() && self.video.menu.is_none() && bounds.contains(&point);
        let at = self.video.time_at(point.x, fps(seq));
        if enabled && (0..self.geometry(seq).length).contains(&at) {
            let state = &mut self.video.assist;
            if !state.candidate.is_some_and(|(n,_)|n==at) { state.candidate=Some((at,now)); }
            if state.preview!=Some(at) {
                if state.candidate.unwrap().1.elapsed()>=Duration::from_millis(100) {
                    state.preview=Some(at);
                    self.video.playback.seek_still(at);
                } else { window.request_animation_frame(); }
            }
        } else {
            self.video.finish_skim(&self.data);
        }
    }
}

impl Drag {
    pub(in crate::creation::video) fn trimming(&self) -> Option<(&str, bool)> {
        match &self.target {
            Target::Block { clip: Some(key), edge: edge @ (Edge::Head | Edge::Tail) } => Some((key, *edge == Edge::Head)),
            _ => None,
        }
    }

    pub(super) fn guide(&self, scale:f64, color:u32, left:Pixels) -> Option<Div> {
        let delta = self.projected_delta()?;
        let snapped = self.edges.iter().map(|e| e + delta).find(|e| self.points.binary_search(e).is_ok());
        let origin = if matches!(self.target, Target::Block { edge: Edge::Body, .. }) { self.anchor } else { self.edges[0] };
        let at = snapped.unwrap_or(origin + delta);
        let mut line=div().absolute().left(px(x_at(at,scale))).top_0().bottom_0();
        if snapped.is_some(){line=line.border_l_2().border_color(rgb(color));}
        Some(line.child(div().absolute().left((left-px(x_at(at,scale))).max(px(4.))).top_0().whitespace_nowrap()
            .text_color(rgb(color)).text_size(type_px(16.)).child(crate::tr_format!("{at} 帧 · {delta:+} 帧","Frame {at} · {delta:+} frames"))))
    }
}
