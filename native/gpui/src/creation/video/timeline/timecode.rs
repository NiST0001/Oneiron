//! Milliseconds follow elapsed time. Colon-separated frames use non-drop numbering.
use super::*;
use gpui_base::input::InputEvent;

const SEARCH: &str = "video-clip-search";
const FIELD: &str = "video-time";
const FORMAT: &str = "请输入帧号、HH:MM:SS.mmm 或非丢帧时间码 HH:MM:SS:FF";

pub(in crate::creation::video) struct Clock { num: i128, den: i128 }

impl Clock {
    pub(in crate::creation::video) fn new(seq: &Value) -> Self {
        Self { num: frame(&seq["fps"]) as i128, den: frame(&seq["fpsDen"]).max(1) as i128 }
    }

    fn nominal(&self) -> i128 { ((self.num + self.den / 2) / self.den).max(1) }

    fn hms(s: i128) -> String { format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }

    pub(in crate::creation::video) fn non_drop(&self, at: i64) -> String {
        let nominal = self.nominal();
        let at = at as i128;
        let digits = if nominal > 100 { 3 } else { 2 };
        format!("{}:{:0digits$}", Self::hms(at / nominal), at % nominal)
    }

    fn display(&self, at: i64) -> (String, String) {
        let ms = (at as i128 * self.den * 1000 + self.num / 2) / self.num;
        (format!("{}.{:03}", Self::hms(ms / 1000), ms % 1000), self.non_drop(at))
    }

    fn parse(&self, raw: &str) -> Option<i64> {
        let raw = raw.trim();
        if !raw.contains(':') { return raw.parse().ok(); }
        let digits = |s: &str| {
            if !s.bytes().all(|b| b.is_ascii_digit()) { return None; }
            s.parse::<u64>().ok().map(i128::from)
        };
        let (h, rest) = raw.split_once(':')?;
        let (m, rest) = rest.split_once(':')?;
        let (s, sub) = rest.split_once(['.', ':'])?;
        if h.len() < 2 || m.len() != 2 || s.len() != 2 { return None; }
        let (minutes, seconds) = (digits(m)?, digits(s)?);
        if minutes >= 60 || seconds >= 60 { return None; }
        let total = (digits(h)? * 60 + minutes) * 60 + seconds;
        let part = digits(sub)?;
        let at = if rest.contains('.') {
            if sub.len() != 3 { return None; }
            let ticks = (total * 1000 + part).checked_mul(self.num)?;
            (ticks + self.den * 500) / (self.den * 1000)
        } else {
            if sub.len() < 2 || part >= self.nominal() { return None; }
            total.checked_mul(self.nominal())? + part
        };
        i64::try_from(at).ok()
    }
}

impl CreationPanel {
    fn seek_input(&mut self, cx: &mut Context<Self>) {
        let Some(seq) = self.sequence() else { return };
        match Clock::new(seq).parse(&self.value(FIELD, cx)) {
            Some(at) => {
                if self.error.as_deref() == Some(FORMAT) { self.error = None; }
                self.timeline_seek(at);
            }
            None => self.error = Some(FORMAT.into()),
        }
    }

    fn seek_clip(&mut self, cx: &mut Context<Self>) {
        let query = self.value(SEARCH, cx).trim().to_lowercase();
        if query.is_empty() { return; }
        let Some(seq) = self.sequence() else { return };
        let assets: BTreeMap<_, _> = rows(&self.data["project"]["assets"]).iter().map(|a| (id(a), a)).collect();
        let mut matches = Vec::new();
        for lane in rows(&seq["tracks"]) {
            for block in blocks(lane) {
                let asset = assets.get(label(&block["assetId"])).copied();
                if clip_name(block, asset, lane).to_lowercase().contains(&query) {
                    matches.push((start(block), id(if ai(block) { block } else { lane }), id(block)));
                }
            }
        }
        matches.sort_by_key(|m| m.0);
        if matches.is_empty() {
            self.notice = Some(crate::i18n::tr("当前时间线没有匹配的片段").into());
            return;
        }
        let picked = rows(&self.form[CLIPS]["ids"]).first().and_then(Value::as_str);
        let next = matches.iter().position(|&(at, track, key)| at == self.video.cursor && track == self.video.track && Some(key) == picked)
            .map_or_else(|| matches.partition_point(|m| m.0 < self.video.cursor), |i| i + 1);
        let (at, track, key) = matches[next % matches.len()];
        let (track, key) = (track.to_owned(), key.to_owned());
        self.video.track = track;
        self.video.desk.active_row = None;
        self.form[CLIPS]["ids"] = json!([key]);
        self.notice = None;
        self.timeline_seek(at);
    }

    fn seek_field(&mut self, key: &'static str, title: &str, initial: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let new = !self.fields.contains_key(key);
        let field = self.field(key, title, initial, window, cx).w(px(168.));
        if new {
            cx.subscribe_in(&self.fields[key], window, move |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { shift: false, secondary: false })
                    && this.ready() && !this.settings_composing(window, cx) {
                    if key == SEARCH { this.seek_clip(cx); } else { this.seek_input(cx); }
                    cx.notify();
                }
            }).detach();
        }
        field
    }

    pub(super) fn timecode_controls(&mut self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let at = self.video.cursor;
        let (elapsed, ndf) = Clock::new(seq).display(at);
        let field = self.seek_field(FIELD, crate::i18n::tr("帧号或时间码"), "0", window, cx);
        let search = self.seek_field(SEARCH, crate::i18n::tr("片段名称"), "", window, cx);
        style::actions().min_w_0().max_w_full()
            .child(search).child(self.action("video-find-clip", crate::i18n::tr("查找下一个"), window, cx, Self::seek_clip))
            .child(div().flex().flex_col().text_size(type_px(15.)).line_height(px(21.))
                .child(crate::tr_format!("{elapsed} · 第 {at} 帧", "{elapsed} · Frame {at}"))
                .child(div().text_color(rgb(self.palette.colors().muted)).child(crate::tr_format!("非丢帧 {ndf}", "Non-drop {ndf}"))))
            .child(field).child(self.action("video-seek", crate::i18n::tr("定位"), window, cx, Self::seek_input).px_2())
    }
}

const MARKER: &str = "timeline-marker";

fn marker_key(seq: &Value, marker: &Value, field: &str) -> String {
    format!("marker:{}/{field}", json!([id(seq), id(marker)]))
}

impl CreationPanel {
    pub(super) fn goto_marker(&mut self, key: &str) {
        let Some(marker) = self.sequence().and_then(|s| find(&s["markers"], key)) else { return };
        self.timeline_seek(frame(&marker["at"]));
        self.form[MARKER] = json!(key);
        self.video.desk.timeline = Some(Controls::Markers);
    }

    pub(super) fn add_timeline_marker(&mut self, cx: &mut Context<Self>) {
        let Some(mut seq) = self.sequence().cloned() else { return };
        let at = self.video.cursor;
        let markers = list(&mut seq, "markers");
        if let Some(existing) = markers.iter().find(|m| frame(&m["at"]) == at) {
            self.goto_marker(id(existing));
            return;
        }
        let key = uid();
        let name = crate::tr_format!("标记 {at}", "Marker {at}");
        let color = format!("#{:06X}", self.palette.colors().accent);
        markers.push(json!({"id":key,"name":name,"at":at,"color":color}));
        markers.sort_by_key(|m| frame(&m["at"]));
        self.video.desk.timeline = Some(Controls::Markers);
        self.form[MARKER] = json!(key);
        self.video_save(seq, cx);
    }

    fn change_marker(&mut self, key: &str, delete: bool, cx: &mut Context<Self>) {
        let Some(mut seq) = self.sequence().cloned() else { return };
        let Some(index) = rows(&seq["markers"]).iter().position(|m| id(m) == key) else { return };
        let marker = &seq["markers"][index];
        if delete {
            list(&mut seq, "markers").remove(index);
        } else {
            let read = |field| self.value(&marker_key(&seq, marker, field), cx);
            let Some(at) = Clock::new(&seq).parse(&read("at")).filter(|at| *at >= 0) else {
                self.error = Some(crate::i18n::tr(FORMAT).into());
                return;
            };
            let Some(color) = crate::theme::label_rgb(&read("color")) else {
                self.error = Some(crate::i18n::tr("请输入六位色值，例如 #7DB8FF").into());
                return;
            };
            let name = read("name");
            if name.trim().is_empty() {
                self.error = Some(crate::i18n::tr("请输入标记名称").into());
                return;
            }
            let note = read("note");
            let markers = list(&mut seq, "markers");
            let marker = &mut markers[index];
            marker["name"] = json!(name.trim());
            marker["at"] = json!(at);
            marker["color"] = json!(format!("#{color:06X}"));
            if note.is_empty() { marker.as_object_mut().unwrap().remove("note"); }
            else { marker["note"] = json!(note); }
            markers.sort_by_key(|m| frame(&m["at"]));
            self.timeline_seek(at);
            self.form[MARKER] = json!(key);
        }
        self.video_save(seq, cx);
    }

    pub(super) fn marker_controls(&mut self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut markers: Vec<_> = rows(&seq["markers"]).iter().collect();
        markers.sort_by_key(|m| frame(&m["at"]));
        let at = self.video.cursor;
        let index = markers.partition_point(|m| frame(&m["at"]) < at);
        let current = markers.iter().position(|m| frame(&m["at"]) == at && id(m) == label(&self.form[MARKER]))
            .or_else(|| markers.get(index).filter(|m| frame(&m["at"]) == at).map(|_| index));
        let mut row = style::actions().gap_1();
        if !markers.is_empty() {
            let count = markers.len();
            for (title, i) in [("上一标记", current.unwrap_or(index) + count - 1), ("下一标记", current.map_or(index, |i| i + 1))] {
                let key = id(markers[i % count]).to_owned();
                row = row.child(self.action(title, crate::i18n::tr(title), window, cx, move |this, _| this.goto_marker(&key)));
            }
        }
        let Some(i) = current else {
            return row.child(self.action("marker-add", crate::i18n::tr("添加标记 · M"), window, cx, Self::add_timeline_marker));
        };
        let marker = markers[i];
        let color = marker["color"].as_str().map(str::to_owned).unwrap_or_else(|| format!("#{:06X}", self.palette.colors().accent));
        let timecode = Clock::new(seq).non_drop(at);
        for (field, title, initial, width) in [
            ("name", "标记名称", label(&marker["name"]), 144.), ("note", "备注", label(&marker["note"]), 168.),
            ("at", "帧号或时间码", timecode.as_str(), 148.), ("color", "HEX", color.as_str(), 112.),
        ] {
            let key = marker_key(seq, marker, field);
            if self.video.originals.get(&key).map(String::as_str) != Some(initial) {
                self.fields.remove(&key);
                self.video.originals.insert(key.clone(), initial.to_owned());
            }
            row = row.child(self.live_field(&key, crate::i18n::tr(title), initial, window, cx).w(px(width)));
        }
        if let Some(color) = crate::theme::label_rgb(&self.value(&marker_key(seq, marker, "color"), cx)) {
            row = row.child(div().size(px(14.)).rounded_full().bg(rgb(color)));
        }
        for (title, delete) in [("保存标记", false), ("删除标记", true)] {
            let key = id(marker).to_owned();
            row = row.child(self.action(title, crate::i18n::tr(title), window, cx, move |this, cx| this.change_marker(&key, delete, cx)));
        }
        row
    }
}

#[test]
fn marker_jump_uses_the_id_even_when_two_share_the_same_frame() {
    let mut panel = CreationPanel::new(Default::default());
    panel.video.sequence = "seq".into();
    panel.data = json!({"project":{"sequences":[{"id":"seq","fps":30,"markers":[
        {"id":"first","at":13,"name":"Start"}, {"id":"second","at":13,"name":"Voice"}
    ]}]}});
    panel.goto_marker("second");
    assert_eq!(panel.video.cursor, 13);
    assert_eq!(panel.form[MARKER], "second");
    assert!(panel.video.desk.timeline == Some(Controls::Markers));
}

#[cfg(test)]
#[test]
fn elapsed_time_and_non_drop_labels_round_trip_fractional_rates() {
    let clock = Clock::new(&json!({"fps":30000,"fpsDen":1001}));
    assert_eq!(clock.parse("01:00:00.000"), Some(107892));
    assert_eq!(clock.parse("01:00:00:00"), Some(108000));
    assert_eq!(clock.display(108000), ("01:00:03.600".to_owned(), "01:00:00:00".to_owned()));
    assert_eq!(clock.parse(" 108000 "), Some(108000));
    for bad in ["00:00:00:30", "01:60:00.000", "00:00:60:00", "00:00:00.01"] {
        assert_eq!(clock.parse(bad), None);
    }
    for fps in [24000, 30000, 60000, 120000] {
        let clock = Clock::new(&json!({"fps":fps,"fpsDen":1001}));
        for at in [0, 1, 119, 1800, 107892, 99999999] {
            let (ms, ndf) = clock.display(at);
            assert_eq!(clock.parse(&ms), Some(at));
            assert_eq!(clock.parse(&ndf), Some(at));
        }
    }
}
