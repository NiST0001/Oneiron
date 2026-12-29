use super::*;

// The form identifies the visible list. Continuations change only the request,
// so periodic status reads still refresh the newest entries.
impl BotPanel {
    fn feed(&self) -> Option<(&'static str, &'static str)> {
        match self.page {
            Page::Memories => Some(("", "items")),
            Page::Status if self.form["wakeOffset"].is_u64() => Some(("/wakeup/history", "items")),
            Page::Status if self.form["page"]["person"].is_string() => Some(("/directory", "events")),
            Page::Status if self.form["page"].is_object() => Some(("/personality", "history")),
            _ => None,
        }
    }

    pub(super) fn apply_feed(&mut self, mut data: Value) {
        if let Some((path, key)) = self.feed()
            && let Some(old) = self.facts.pointer_mut(path)
            && let Some(page) = data.pointer_mut(path) {
            merge(old, page, key);
        }
        self.facts = data;
    }

    fn next_offset(&self) -> Option<u64> {
        if !self.ready() || self.error.is_some() || !self.form["change"].is_null() { return None; }
        let (path, key) = self.feed()?;
        let page = self.facts.pointer(path)?;
        let count = rows(&page[key]).len() as u64;
        let next = page["nextOffset"].as_u64().unwrap_or(count);
        (count > 0 && (page["hasMore"] == true || page["total"].as_u64().is_some_and(|n| n > next))).then_some(next)
    }

    pub(super) fn feed_body(&self, body: Div, cx: &Context<Self>) -> Div {
        let body = style::scroll_body(px(0.), body);
        let Some(next) = self.next_offset() else { return body; };
        let owner = cx.weak_entity();
        let scroll = self.scroll.clone();
        body.on_children_prepainted(move |_, _, cx| {
            let height = scroll.bounds().size.height;
            if height <= px(0.) || scroll.max_offset().y + scroll.offset().y > height * 0.5 { return; }
            let owner = owner.clone();
            cx.defer(move |cx| {
                let _ = owner.update(cx, |panel, cx| {
                    if panel.next_offset() != Some(next) { return; }
                    if panel.page == Page::Memories { panel.read_page(next, cx); }
                    else { panel.status_slice(next, cx); }
                });
            });
        })
    }
}

fn merge(old: &mut Value, page: &mut Value, key: &str) {
    let offset = page["offset"].as_u64().unwrap_or_default();
    let Some(loaded) = old[key].as_array_mut() else { return; };
    let Some(incoming) = page[key].as_array_mut() else { return; };
    if offset == 0 {
        // Refresh the head without dropping the older pages already on screen.
        let Some(last) = incoming.last() else { return; };
        let Some(end) = loaded.iter().position(|item| item["id"] == last["id"]) else { return; };
        if end + 1 == loaded.len() { return; }
        loaded.splice(..=end, incoming.drain(..));
        std::mem::swap(loaded, incoming);
        page["hasMore"] = old["hasMore"].take();
    } else {
        // New records can shift the page boundary between requests. Advance by
        // the actual wire count even when some IDs were already displayed.
        let count = incoming.len();
        let ids: std::collections::HashSet<_> = loaded.iter().map(|item| &item["id"]).collect();
        incoming.retain(|item| !ids.contains(&item["id"]));
        loaded.append(incoming);
        std::mem::swap(loaded, incoming);
        page["nextOffset"] = json!(offset + count as u64);
        if count == 0 { page["hasMore"] = json!(false); page["total"] = json!(offset); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_feed_appends_once_and_keeps_history_on_status_refresh() {
        let mut panel = BotPanel::status_panel(Default::default());
        panel.wire.set_scope(BusinessScope { epoch: 1, selection: 1, target: None, active: true });
        panel.show(Page::Status, json!({"page":{"filter":"x"}}));
        let slice = |offset: u64, ids: &[u64]| json!({"personality":{"offset":offset,"total":5,
            "history":ids.iter().map(|id| json!({"id":id})).collect::<Vec<_>>()}});
        panel.apply_feed(slice(0, &[4,3]));
        assert_eq!(panel.next_offset(), Some(2));
        panel.apply_feed(slice(2, &[3,2]));
        assert_eq!(panel.next_offset(), Some(4));
        panel.apply_feed(slice(0, &[5,4]));
        assert_eq!(panel.next_offset(), Some(4));
        panel.apply_feed(slice(4, &[1]));
        assert_eq!(panel.facts["personality"]["history"], slice(0, &[5,4,3,2,1])["personality"]["history"]);
        assert_eq!(panel.next_offset(), None);
    }

    #[test]
    fn bot_feed_preserves_memory_position_and_stops_at_end() {
        let mut panel = BotPanel::new(Default::default(), true);
        panel.wire.set_scope(BusinessScope { epoch: 1, selection: 1, target: None, active: true });
        for history in [json!(false), json!(true), json!("wakeup")] {
            panel.show(Page::Memories, Value::Null);
            panel.facts = json!({"items":[{"id":"a"}],"history":history,"hasMore":true});
            assert_eq!(panel.next_offset(), Some(1));
            panel.scroll.set_offset(gpui::point(px(0.),px(-240.)));
            panel.apply_feed(json!({"items":[{"id":"b"}],"history":history,"offset":1,"hasMore":false}));
            assert_eq!(panel.memory_history(), history);
            if history != "wakeup" {
                panel.show(Page::Fact, panel.facts["items"][1].clone());
                panel.back_to_memories();
            }
            assert_eq!(panel.scroll.offset().y, px(-240.));
            assert_eq!(rows(&panel.facts["items"]).len(), 2);
            assert_eq!(panel.next_offset(), None);
        }
    }
}
