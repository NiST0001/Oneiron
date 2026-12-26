//! Room state, incremental history and shared mode controls for the bot panel.
use super::*;
use crate::i18n::tr;
use gpui::rgb;
use std::time::{Duration, Instant};

#[path = "groups/chat.rs"]
mod chat;
#[path = "groups/editor.rs"]
mod editor;
#[path = "groups/input.rs"]
mod input;
#[cfg(all(test, target_os = "linux"))]
#[path = "groups/tests.rs"]
mod tests;

#[derive(Default)]
pub(super) struct Rooms {
    pub list: Vec<Value>,
    current: Value,
    messages: Vec<Value>,
    earlier: bool,
    speaker: Option<String>,
    running_mode: String,
    read: Option<Instant>,
    duties: BTreeMap<String, Entity<InputState>>,
    drafts: BTreeMap<String, Entity<TextareaState>>,
    sent: Option<String>,
    accepted: Option<(String, String)>,
}

fn mode(key: &str) -> &'static str {
    match key { "host" => tr("主持人"), "mention" => tr("点名"), _ => tr("自由讨论") }
}

impl BotPanel {
    fn modes(&self, edit: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let group = if edit { &self.form } else { &self.rooms.current };
        let mut bar = style::actions();
        for key in ["free", "host", "mention"] {
            let selected = group["mode"] == key;
            bar = bar.child(self.action(format!("group-mode-{key}"), mode(key), window, cx, move |p,cx| {
                if edit { p.form["mode"] = json!(key); }
                else if !selected {
                    let mut args = p.group_args();
                    args["mode"] = json!(key);
                    p.send("group.mode", args, cx);
                }
            }).selected(selected).when(selected, |b| b.text_color(rgb(self.palette.selection_ink()))));
        }
        bar
    }

    fn group_args(&self) -> Value {
        json!({"groupId":self.rooms.current["id"], "after":self.rooms.messages.last().and_then(|m| m["seq"].as_u64()).unwrap_or(0)})
    }
    pub(super) fn group_request(&mut self, op: &str, cx: &mut Context<Self>) {
        self.send(op, self.group_args(), cx);
    }
    pub(crate) fn refresh_group(&mut self, now: Instant, cx: &mut Context<Self>) {
        if self.page == Page::Group && self.rooms.speaker.is_some() && self.ready() && self.error.is_none()
            && self.rooms.read.is_some_and(|last| now.saturating_duration_since(last) >= Duration::from_millis(700)) {
            self.group_request("group.read", cx);
        }
    }

    pub(super) fn receive_group(&mut self, op: &str, mut data: Value, cx: &mut Context<Self>) {
        if data["groups"].is_array() { self.rooms.list = rows(&data["groups"]).to_vec(); }
        if op == "group.delete" {
            self.rooms.drafts.remove(label(&self.form["id"]));
            self.rooms.current = Value::Null;
            self.rooms.messages.clear();
            self.show(Page::List, Value::Null);
            return;
        }
        let open = self.page != Page::Group || self.rooms.current["id"] != data["group"]["id"];
        let append = data["after"].is_number();
        let prepend = data["before"].is_number();
        let at_end = self.scroll.max_offset().y + self.scroll.offset().y <= px(2.);
        if open { self.show(Page::Group, Value::Null); cx.emit(ShowBotPage); }
        self.rooms.current = data["group"].take();
        if let Some(row) = self.rooms.list.iter_mut().find(|g| g["id"] == self.rooms.current["id"]) {
            *row = self.rooms.current.clone();
        }
        self.rooms.read = Some(Instant::now());
        self.rooms.speaker = data["speaker"].as_str().map(str::to_owned);
        self.rooms.running_mode = label(&data["runningMode"]).to_owned();
        self.error = data["problem"].as_str().map(crate::i18n::message);
        let Value::Array(mut incoming) = data["messages"].take() else { return; };
        if op == "group.send" {
            self.rooms.accepted = self.rooms.sent.take().map(|text| (label(&self.rooms.current["id"]).to_owned(),text));
        }
        if !append || data["earlier"] == true { self.rooms.earlier = data["earlier"] == true; }
        if prepend {
            incoming.append(&mut self.rooms.messages);
            self.rooms.messages = incoming;
        } else if append && data["earlier"] != true {
            if !incoming.is_empty() && (at_end || op == "group.send") { self.scroll.scroll_to_bottom(); }
            self.rooms.messages.extend(incoming);
        } else {
            self.rooms.messages = incoming;
            self.scroll.scroll_to_bottom();
        }
    }
}
