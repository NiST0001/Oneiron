//! Room state, incremental history and shared mode controls for the bot panel.
use super::*;
use crate::i18n::tr;
use gpui::rgb;
use crate::sidebar::pending_navigation::{PendingGroup, PendingScope};
use std::time::Instant;

#[path = "groups/message.rs"]
mod message;
#[path = "groups/state.rs"]
mod state;
use message::Message;

#[path = "groups/chat.rs"]
mod chat;
#[path = "groups/editor.rs"]
mod editor;
#[path = "groups/input.rs"]
mod input;
#[path = "groups/insights.rs"]
mod insights;
#[cfg(all(test, target_os = "linux"))]
#[path = "groups/tests.rs"]
mod tests;

#[derive(Default)]
pub(super) struct Rooms {
    pub list: Vec<Value>,
    pub avatars: BTreeMap<String, avatar::Picture>,
    current: Value,
    yolo: bool,
    messages: Vec<Message>,
    earlier: bool,
    pending: Vec<(String, PendingGroup)>,
    running_mode: String,
    queued: Option<(u64, String)>,
    sync: state::RoomSync,
    duties: BTreeMap<String, Entity<InputState>>,
    drafts: BTreeMap<String, input::GroupDraft>,
    sent: Option<input::GroupSend>,
    activity: BTreeMap<String, state::Activity>,
    speakers: Vec<Message>,
    extras: input::InputExtras,
    reader: chat::Reader,
    usage: Value,
    relations: Value,
    insights: insights::Insights,
}

impl Rooms {
    pub(super) fn set_list(&mut self, groups: Value) {
        let Value::Array(mut rows) = groups else { return; };
        self.avatars = avatar::pictures(&mut rows, "id");
        self.list = rows;
    }
}

fn mode(key: &str) -> &'static str {
    match key { "host" => tr("主持人"), "mention" => tr("点名"), _ => tr("自主讨论") }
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
        let mut args = json!({"groupId":self.rooms.current["id"], "after":self.rooms.last()});
        if let Some(page) = self.rooms.insights.usage_page(self) { args["usagePage"] = page; }
        args
    }
    pub(super) fn group_request(&mut self, op: &str, cx: &mut Context<Self>) {
        if op == "group.read" {
            self.rooms.sync.failed_seen = None;
            self.rooms.sync.dirty = true;
            cx.notify();
            return;
        }
        self.send(op, self.group_args(), cx);
    }
    fn group_actors(&self) -> impl Iterator<Item = (&str, PendingScope)> {
        // The member runtime reports its first stage only after accepting this turn.
        self.rooms.speakers.iter().filter_map(|m| {
            if m.stage.is_empty() || m.session_path.is_empty() { return None; }
            Some((m.bot_id.as_deref()?, PendingScope { cwd: m.cwd.clone(), path: m.session_path.clone() }))
        })
    }

    pub(crate) fn group_sessions(&self) -> Vec<PendingScope> {
        if self.page != Page::Group { return Vec::new(); }
        self.group_actors().map(|(_, scope)| scope).collect()
    }

    pub(crate) fn group_files(&mut self, room: &str, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        if !self.rooms.list.iter().any(|group| group["id"] == room) { return; }
        self.rooms.drafts.entry(room.into()).or_default()
            .add_paths(paths.into_iter().filter_map(|p| p.into_os_string().into_string().ok()));
        cx.notify();
    }

    pub(crate) fn sync_group_requests(&mut self, panel: &Entity<crate::backend_interactions::InteractionPanel>, cx: &mut Context<Self>) {
        let nav = panel.read(cx).pending_navigation();
        let next: Vec<_> = self.group_actors().filter_map(|(id, scope)| {
            nav.groups().find(|group| group.scope == scope).map(|group| (id.to_owned(), group.clone()))
        }).collect();
        if self.rooms.pending != next {
            self.rooms.pending = next;
            cx.notify();
        }
    }

    pub(super) fn receive_group(&mut self, op: &str, mut data: Value, cx: &mut Context<Self>) {
        if op == "group.relations" { self.rooms.relations = data["relations"].take(); return; }
        self.rooms.set_list(data["groups"].take());
        if op == "group.delete" {
            let id = label(&self.form["id"]);
            self.rooms.drafts.remove(id);
            self.rooms.activity.remove(id);
            self.rooms.current = Value::Null;
            self.rooms.messages.clear();
            self.show(Page::List, Value::Null);
            self.error = data["warning"].as_str().map(crate::i18n::message);
            return;
        }
        let open = self.page != Page::Group || self.rooms.current["id"] != data["group"]["id"];
        if open {
            self.rooms.insights = Default::default();
            self.rooms.relations = Value::Null;
            self.rooms.messages.clear();
            self.rooms.sync = Default::default();
            self.rooms.sync.dirty = self.rooms.activity.get(label(&data["group"]["id"]))
                .is_some_and(|a| a.revision > data["revision"].as_u64().unwrap_or_default());
            self.show(Page::Group, Value::Null);
            cx.emit(ShowBotPage);
        }
        self.rooms.yolo = data["yolo"] == true;
        self.rooms.current = data["group"].take();
        if let Some(row) = self.rooms.list.iter_mut().find(|g| g["id"] == self.rooms.current["id"]) {
            *row = self.rooms.current.clone();
        }
        self.adopt_group_page(&mut data, open);
    }
}
