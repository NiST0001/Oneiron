//! Room-local revision, incremental speaker updates and overlapping page receipts.
use super::*;
use serde::Deserialize;

#[derive(Default)]
pub(super) struct RoomSync {
    pub(super) dirty: bool,
    pub(super) failed_seen: Option<u64>,
    pub(super) seen: u64,
    pub(super) updated: Option<Instant>,
    revision: u64,
    usage_revision: u64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Activity {
    id: String,
    pub(super) revision: u64,
    pub(super) last: u64,
    pub(super) unread: u64,
    pub(super) running: bool,
    speaking: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Patch {
    bot_id: String,
    text: Option<String>,
    thinking: Option<String>,
    stage: Option<String>,
    tool: Option<String>,
}

impl Rooms {
    pub(in crate::bots) fn reset_streams(&mut self) {
        self.activity.clear();
        self.yolo = false;
        self.sync = RoomSync::default();
        self.speakers.clear();
        self.running_mode.clear();
        self.queued = None;
        self.pending.clear();
    }

    pub(in crate::bots) fn speaking(&self, id: &str) -> bool {
        self.activity.values().any(|room| room.running && room.speaking.iter().any(|bot| bot == id))
    }

    pub(super) fn last(&self) -> u64 { self.messages.last().and_then(|m| m.seq).unwrap_or(0) }

    pub(super) fn speaker(&self) -> Option<&str> {
        self.speakers.iter().find(|m| m.stage != "done").and_then(|m| m.bot_id.as_deref())
    }

    pub(super) fn activity_update(&mut self, data: &Value) -> bool {
        let Ok(next) = Activity::deserialize(data) else { return false; };
        let old = self.activity.get(&next.id);
        // Saving a read cursor or appending to a silent room need not advance the live stream.
        if old.is_some_and(|old| old.revision > next.revision || old.last > next.last
            || (old.last == next.last && old.unread < next.unread)) { return false; }
        let changed = old.is_none_or(|old| old.running != next.running || old.unread != next.unread || old.speaking != next.speaking);
        self.activity.insert(next.id.clone(), next);
        changed
    }

    fn patch(&mut self, base: u64, data: &Value) -> bool {
        if base != self.sync.revision { return false; }
        let Ok(deltas) = Vec::<Patch>::deserialize(data) else { return false; };
        // Resolve the whole batch before touching any text: either all deltas advance or none do.
        let Some(indices) = deltas.iter().map(|d|
            self.speakers.iter().position(|row| row.bot_id.as_ref() == Some(&d.bot_id))
        ).collect::<Option<Vec<_>>>() else { return false; };
        for (index, delta) in indices.into_iter().zip(deltas) {
            let row = &mut self.speakers[index];
            if let Some(text) = delta.text { row.text.push_str(&text); }
            if let Some(summary) = delta.thinking { row.thinking.push_str(&summary); }
            if let Some(stage) = delta.stage { row.stage = stage; }
            if let Some(tool) = delta.tool { row.tool = tool; }
        }
        true
    }

    pub(super) fn replace_live(&mut self, data: &Value) {
        self.speakers = Vec::deserialize(&data["speakers"]).unwrap_or_default();
        self.running_mode = label(&data["runningMode"]).to_owned();
        self.queued = data["queued"]["count"].as_u64().map(|count|
            (count, label(&data["queued"]["next"]).to_owned()));
        self.sync.revision = data["revision"].as_u64().unwrap_or_default();
        self.sync.updated = Some(Instant::now());
        self.pending.retain(|(id, group)| self.speakers.iter().any(|m|
            m.bot_id.as_ref() == Some(id) && m.cwd == group.scope.cwd && m.session_path == group.scope.path));
    }

    pub(super) fn merge_page(&mut self, data: &mut Value) {
        let Ok(mut rows) = serde_json::from_value::<Vec<Message>>(data["messages"].take()) else { return; };
        let last = self.last();
        if let Some(before) = data["before"].as_u64() {
            if self.messages.first().and_then(|m| m.seq) != Some(before) { return; }
            self.earlier = data["earlier"] == true;
            rows.append(&mut self.messages);
            self.messages = rows;
        } else if self.messages.is_empty() {
            self.earlier = data["earlier"] == true;
            self.messages = rows;
        } else if data["after"].as_u64().is_none() && data["earlier"] == true
            && rows.first().and_then(|m| m.seq).is_some_and(|seq| seq > last) {
            // A detached tail page needs the intervening messages first.
            self.sync.dirty = true;
        } else {
            // Same-room snapshots and concurrent reads can only extend the loaded suffix.
            self.messages.extend(rows.into_iter().filter(|row| row.seq.is_some_and(|seq| seq > last)));
        }
        self.sync.dirty |= data["more"] == true;
    }
}

impl BotPanel {
    pub(in crate::bots) fn group_activity(&mut self, activity: &Value) {
        for entry in rows(activity) { self.rooms.activity_update(entry); }
    }

    pub(crate) fn group_event(&mut self, data: &Value, cx: &mut Context<Self>) {
        let rooms = &mut self.rooms;
        let current = self.page == Page::Group && rooms.current["id"] == data["id"];
        let revision = data["revision"].as_u64().unwrap_or_default();
        if current && revision <= rooms.sync.revision { return; }
        let changed = rooms.activity_update(&data["activity"]);
        if current {
            if let Some(base) = data["base"].as_u64() {
                if rooms.patch(base, &data["deltas"]) {
                    rooms.sync.revision = revision;
                    rooms.sync.updated = Some(Instant::now());
                } else { rooms.sync.dirty = true; }
            } else {
                rooms.replace_live(data);
                rooms.sync.dirty |= rooms.running_mode.is_empty() || data["activity"]["last"].as_u64().unwrap_or(0) > rooms.last();
            }
        }
        if current || changed { cx.notify(); }
    }

    pub(crate) fn refresh_group(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Group || !self.enabled || !self.group_background.scope().active || self.group_background.busy() { return; }
        let id = label(&self.rooms.current["id"]);
        let last = self.rooms.last();
        if self.rooms.sync.dirty {
            self.rooms.sync.dirty = false;
            self.send_group_background("group.read", self.group_args(), cx);
        } else if self.rooms.sync.seen < last && self.rooms.sync.failed_seen != Some(last)
            && self.rooms.activity.get(id).is_some_and(|a| a.unread > 0)
            && self.rooms.reader.at_tail(id) {
            self.send_group_background("group.seen", self.group_args(), cx);
        }
    }

    pub(in crate::bots) fn receive_group_background(&mut self, op: &str, args: &Value, mut data: Value,
        success: bool, _: &mut Context<Self>) {
        if self.page != Page::Group || self.rooms.current["id"] != args["groupId"] { return; }
        if op == "group.seen" {
            let through = args["after"].as_u64().unwrap_or_default();
            if !success { self.rooms.sync.failed_seen = Some(through); return; }
            self.rooms.sync.seen = self.rooms.sync.seen.max(through);
            self.rooms.sync.failed_seen = None;
            self.rooms.activity_update(&data["activity"]);
        } else if success {
            self.adopt_group_page(&mut data, false);
        } else if let Some(error) = data["error"].as_str() {
            self.error = Some(crate::i18n::message(error));
        }
    }

    pub(super) fn adopt_group_page(&mut self, data: &mut Value, open: bool) {
        let revision = data["revision"].as_u64().unwrap_or_default();
        let current = data["activity"]["last"].as_u64().is_none_or(|seq| seq >= self.rooms.last());
        if open || (current && revision >= self.rooms.sync.revision) {
            self.rooms.replace_live(data);
            self.rooms.activity_update(&data["activity"]);
            if let Some(error) = data["problem"].as_str() { self.error = Some(crate::i18n::message(error)); }
        }
        if current && revision >= self.rooms.sync.usage_revision && data["usage"].is_object() {
            let usage = &mut data["usage"];
            let matches = self.rooms.insights.usage_page(self).is_none_or(|wanted|
                wanted["view"] == usage["view"] && wanted["page"] == usage["page"]);
            if matches {
                self.rooms.sync.usage_revision = revision;
                self.rooms.usage = usage.take();
            } else if data["before"].is_null() {
                self.rooms.sync.dirty = true;
            }
        }
        self.rooms.merge_page(data);
    }
}
