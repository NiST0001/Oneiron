//! One deferred read per thumbnail wire. Promote its result against the next displayed revision.
use super::*;
use gpui::{Entity, RetainAllImageCache};

const BUDGET: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 512;
const WIDTH: usize = 128;
const HEIGHT: usize = 72;

pub(in crate::creation::video) struct Sheet {
    pub file: String,
    pub order: Vec<usize>,
    pub count: usize,
}

struct Entry {
    sheet: Option<Rc<Sheet>>,
    revision: u64,
    index_bytes: usize,
    pixel_bytes: usize,
    used: u64,
}

#[derive(Default)]
struct Picture {
    pixels: Option<Entity<RetainAllImageCache>>,
    sheets: usize,
    pixel_bytes: usize,
    visible: bool,
    used: u64,
}

struct Miss {
    file: Option<String>,
    index_bytes: usize,
    pixel_bytes: usize,
    seen: bool,
}

#[derive(Default)]
pub(in crate::creation::video) struct Thumbnails {
    pending: Option<Rc<Value>>,
    received: Option<(Rc<Value>, Entry)>,
    entries: BTreeMap<String, Entry>,
    bytes: usize,
    clock: u64,
    frame_start: u64,
    visible_bytes: usize,
    visible_count: usize,
    pictures: RefCell<BTreeMap<String, Picture>>,
    // Keep measured costs only while those misses remain on screen.
    blocked: BTreeMap<String, Miss>,
    candidates: Vec<Value>,
}

fn thumb_key(asset: &Value, clip: &Value, rate: f64, count: usize) -> String {
    format!("{:?}:{}:{}:{}:{}:{}:{}:{}", id(asset), asset["updatedAt"], clip["offset"],
        duration(clip), clip["speed"], clip["speedKeys"], rate, count)
}

fn current(owner: &Value, project: &Value) -> bool {
    owner["projectId"] == project["id"] && owner["revision"] == project["revision"]
}

impl Entry {
    fn from_reply(owner: &Value, result: &Value) -> Self {
        let revision = owner["revision"].as_u64().unwrap_or_default();
        let mut index_bytes = label(&owner["key"]).len() + size_of::<Entry>();
        let mut pixel_bytes = 0;
        let sheet = result["file"].as_str().and_then(|path| {
            let count = result["count"].as_u64()? as usize;
            let order: Vec<_> = rows(&result["order"]).iter().filter_map(Value::as_u64).map(|i| i as usize).collect();
            if count == 0 || order.is_empty() { return None; }
            // GPUI decodes the unique tiles as RGBA; repeated samples only cost an order index.
            let width = result["width"].as_u64().map_or(WIDTH, |n| n as usize);
            let height = result["height"].as_u64().map_or(HEIGHT, |n| n as usize);
            pixel_bytes = width * height * count * 4;
            index_bytes += path.len() + order.capacity() * size_of::<usize>() + size_of::<Sheet>();
            Some(Rc::new(Sheet { file: path.to_owned(), order, count }))
        });
        Self { sheet, revision, index_bytes, pixel_bytes, used: 0 }
    }
}

impl Thumbnails {
    fn take(&mut self, owner: &Value) -> Option<Rc<Value>> {
        self.pending.take_if(|pending| pending.as_ref() == owner)
    }

    pub(in crate::creation::video) fn begin_frame(&mut self, project: &Value, busy: bool) {
        // The wire also retires requests on connection close, without a panel reply.
        if !busy { self.pending = None; }
        self.advance(project, BUDGET, MAX_ENTRIES);
    }

    pub(in crate::creation::video) fn picture(&self, file: &str, cx: &mut Context<CreationPanel>) -> Entity<RetainAllImageCache> {
        let mut pictures = self.pictures.borrow_mut();
        let picture = match pictures.get_mut(file) {
            Some(found) => found,
            None => pictures.entry(file.to_owned()).or_default(),
        };
        picture.visible = true;
        picture.pixels.get_or_insert_with(|| RetainAllImageCache::new(cx)).clone()
    }

    fn consider(&mut self, key: &str, owner: impl FnOnce() -> Value) {
        // The first unmeasured miss may share an existing PNG and only need an index.
        if let Some(last) = self.candidates.last() {
            let prev = label(&last["key"]);
            if prev == key || !self.blocked.contains_key(prev) { return; }
        }
        self.candidates.push(owner());
    }

    fn extra_pixels(&self, file: Option<&String>, bytes: usize) -> usize {
        if file.is_some_and(|file| self.pictures.borrow().get(file).is_some_and(|p| p.used > self.frame_start)) {
            0
        } else { bytes }
    }

    fn next_request(&mut self, budget: usize, limit: usize) -> Option<Rc<Value>> {
        let remaining = budget - self.visible_bytes;
        if self.visible_count >= limit { return None; }
        let index = self.candidates.iter().position(|owner| {
            let Some(miss) = self.blocked.get(label(&owner["key"])) else {
                return size_of::<Entry>() <= remaining;
            };
            miss.index_bytes + self.extra_pixels(miss.file.as_ref(), miss.pixel_bytes) <= remaining
        })?;
        let owner = Rc::new(self.candidates.swap_remove(index));
        self.candidates.clear();
        self.pending = Some(owner.clone());
        Some(owner)
    }

    fn advance(&mut self, project: &Value, budget: usize, limit: usize) {
        self.candidates.clear();
        self.blocked.retain(|_, miss| std::mem::take(&mut miss.seen));
        self.pictures.get_mut().retain(|_, picture| {
            let visible = std::mem::take(&mut picture.visible);
            visible || picture.sheets > 0
        });
        if let Some((owner, entry)) = self.received.take() && current(&owner, project) {
            self.admit(&owner, entry, budget, limit);
        }
        self.frame_start = self.clock;
        self.visible_count = 0;
        self.visible_bytes = 0;
    }

    fn admit(&mut self, owner: &Value, mut entry: Entry, budget: usize, limit: usize) {
        let key = label(&owner["key"]).to_owned();
        // Last frame's hits are the newest LRU suffix. Evict only from the older prefix.
        let file = entry.sheet.as_ref().map(|sheet| &sheet.file);
        let cost = entry.index_bytes + self.extra_pixels(file, entry.pixel_bytes);
        if self.visible_count >= limit || self.visible_bytes + cost > budget {
            self.blocked.insert(key, Miss { file: file.cloned(), index_bytes: entry.index_bytes,
                pixel_bytes: entry.pixel_bytes, seen: false });
            return;
        }
        self.blocked.remove(&key);
        if let Some(sheet) = &entry.sheet {
            let picture = self.pictures.get_mut().entry(sheet.file.clone()).or_default();
            if picture.sheets == 0 {
                picture.pixel_bytes = entry.pixel_bytes;
                self.bytes += picture.pixel_bytes;
            }
            picture.sheets += 1;
        }
        self.clock += 1;
        entry.used = self.clock;
        self.bytes += entry.index_bytes;
        if let Some(old) = self.entries.insert(key, entry) { self.retire(old); }
        while self.bytes > budget || self.entries.len() > limit {
            let oldest = self.entries.iter().min_by_key(|(_, entry)| entry.used).unwrap().0.clone();
            let old = self.entries.remove(&oldest).unwrap();
            self.retire(old);
        }
    }

    fn retire(&mut self, entry: Entry) {
        self.bytes -= entry.index_bytes;
        if let Some(sheet) = entry.sheet {
            let pictures = self.pictures.get_mut();
            let picture = pictures.get_mut(&sheet.file).unwrap();
            picture.sheets -= 1;
            // Releasing the final local cache entity also drops GPUI's atlas image.
            if picture.sheets == 0 {
                self.bytes -= picture.pixel_bytes;
                if !picture.visible { pictures.remove(&sheet.file); }
            }
        }
    }

    fn lookup(&mut self, key: &str, revision: u64) -> Option<Option<Rc<Sheet>>> {
        if let Some(miss) = self.blocked.get_mut(key) { miss.seen = true; }
        let entry = self.entries.get_mut(key)?;
        // A failed read is only conclusive for that saved revision.
        if entry.sheet.is_none() && entry.revision != revision { return None; }
        if entry.used <= self.frame_start {
            self.visible_count += 1;
            self.visible_bytes += entry.index_bytes;
            if let Some(sheet) = &entry.sheet {
                let picture = self.pictures.get_mut().get_mut(&sheet.file).unwrap();
                if picture.used <= self.frame_start { self.visible_bytes += picture.pixel_bytes; }
                picture.used = self.clock + 1;
            }
        }
        self.clock += 1;
        entry.used = self.clock;
        Some(entry.sheet.clone())
    }
}

impl VideoState {
    pub(in crate::creation) fn thumb_cancel(&mut self, owner: &Value) {
        self.thumbs.take(owner);
    }

    pub(in crate::creation) fn thumb_reply(&mut self, owner: &Value, payload: &Value) {
        let Some(owner) = self.thumbs.take(owner) else { return };
        let result = &payload["thumbs"];
        if result.is_object() && ["projectId", "revision", "sequenceId", "trackId", "clipId"]
            .iter().any(|&field| result[field] != owner[field]) { return; }
        let entry = Entry::from_reply(&owner, result);
        self.thumbs.received = Some((owner, entry));
    }
}

impl CreationPanel {
    pub(in crate::creation::video) fn clip_thumb(&mut self, track: &Value, clip: &Value, index: usize, count: usize,
        rate: f64) -> Option<Rc<Sheet>> {
        let project = &self.data["project"];
        let asset = &project["assets"][index];
        match kind(asset) {
            "image" => {
                let file = asset["thumbnail"].as_str().filter(|path| !path.is_empty())?;
                return Some(Rc::new(Sheet { file: file.to_owned(), order: vec![0], count: 1 }));
            }
            "video" => (),
            _ => return None,
        }
        let revision = project["revision"].as_u64()?;
        let key = thumb_key(asset, clip, rate, count);
        if let Some(hit) = self.video.thumbs.lookup(&key, revision) { return hit; }
        // The service samples the saved revision. Never label it with an unsaved trim.
        if !self.ready() || self.video.drag.is_some() || self.hover.thumbs.busy() || self.video.thumbs.pending.is_some()
            || project["id"] != self.video.project { return None; }
        self.video.thumbs.consider(&key, || json!({"projectId":project["id"], "revision":revision,
            "sequenceId":self.video.sequence, "trackId":id(track), "clipId":id(clip),
            "count":count, "width":WIDTH, "height":HEIGHT, "key":key}));
        None
    }

    pub(in crate::creation::video) fn request_visible_thumb(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // All visible hits, including those after the first miss, have now been counted.
        let Some(owner) = self.video.thumbs.next_request(BUDGET, MAX_ENTRIES) else { return };
        cx.defer_in(window, move |this, _, cx| {
            if !this.video.thumbs.pending.as_ref().is_some_and(|read| Rc::ptr_eq(read, &owner)) { return; }
            if !this.ready() || !current(&owner, &this.data["project"])
                || !this.request_thumbnail((*owner).clone(), cx) {
                this.video.thumb_cancel(&owner);
            }
        });
    }
}

#[cfg(test)]
mod tests;
