//! Debounce independently so writing in one column never delays the other.
use super::*;
use std::{collections::VecDeque, time::Duration};

#[derive(Default)]
pub(super) struct Autosave {
    pub(super) timers: BTreeMap<String, gpui::Task<()>>,
    due: VecDeque<String>,
}

impl Autosave {
    pub(super) fn cancel(&mut self, id: &str) {
        self.timers.remove(id);
        self.due.retain(|key| key != id);
    }
}

impl CreationPanel {
    pub(super) fn schedule_text_save(&mut self, id: String, cx: &mut Context<Self>) {
        self.text.autosave.cancel(&id);
        let saving = self.text.pending_save.as_ref().is_some_and(|(key, _)| key == &id);
        let dirty = if self.text.loaded == id { self.text.dirty } else { self.text.drafts.contains_key(&id) };
        if !dirty && !saving { return; }
        self.text.autosave.timers.insert(id.clone(), cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                this.text_save_due(id, cx);
            });
        }));
    }

    pub(super) fn text_save_due(&mut self, id: String, cx: &mut Context<Self>) {
        self.text.autosave.timers.remove(&id);
        self.text.autosave.due.push_back(id);
        self.flush_text_saves(cx);
    }

    pub(super) fn flush_text_saves(&mut self, cx: &mut Context<Self>) {
        while self.ready() && self.page == CreationPage::Text && self.text.pending_save.is_none() {
            let Some(id) = self.text.autosave.due.pop_front() else { break };
            let current = self.text.loaded == id;
            let editor = if current {
                self.active_rich_editor().map(|(_, e)| e).or(self.text.editor.as_ref())
            } else { self.text.side.as_ref().filter(|_| self.text.pinned == id) };
            if editor.is_some_and(|e| e.read(cx).is_composing()) {
                self.schedule_text_save(id, cx);
                continue;
            }
            if current { self.text_save(cx); }
            else if let Some(value) = self.text.drafts.get(&id).cloned() {
                self.save_document(id, value, cx);
            }
        }
    }
}
