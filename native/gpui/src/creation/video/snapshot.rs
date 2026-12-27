//! One immutable sequence for the desk and both deferred lane builders.
use super::*;

pub(super) struct Snapshot {
    project: String,
    revision: Value,
    pub(super) sequence: Rc<Value>,
}

impl CreationPanel {
    fn pending_projection(&self) -> Option<(&Rc<Value>, &Value)> {
        let seq = self.video.pending_drop.as_ref()?;
        let args = self.wire.pending_args("timeline.edit")?;
        let project = &self.data["project"];
        (args["projectId"] == project["id"] && args["revision"] == project["revision"]
            && args["sequenceId"] == self.video.sequence && seq["id"] == args["sequenceId"]).then_some((seq, args))
    }

    pub(super) fn pending_drop(&self) -> Option<&Rc<Value>> {
        self.pending_projection().map(|(seq, _)| seq)
    }

    pub(super) fn pending_trim_head(&self) -> Option<bool> {
        let (_, args) = self.pending_projection()?;
        let edits = rows(&args["edits"]);
        if edits.iter().any(|e| e["op"] == "clip.ripple") { return Some(false); }
        let trim = &edits.iter().find(|e| e["op"] == "clip.trim")?["args"];
        // Ripple heads pair trim with a move in either order, keeping the displayed start fixed.
        if edits.iter().any(|e| e["op"] == "clips.move") { return Some(true); }
        let lane = find(&self.sequence()?["tracks"], trim["trackId"].as_str()?)?;
        Some(start(trim) != start(find(&lane["clips"], id(trim))?))
    }

    pub(super) fn video_snapshot(&mut self) -> Option<Rc<Value>> {
        let project = &self.data["project"];
        if self.video.drag.as_ref().is_some_and(|drag| drag.revision != project["revision"]) {
            self.video.drag = None;
        }
        if let Some(seq) = self.pending_drop() { return Some(seq.clone()); }
        if let Some(snapshot) = &self.video.snapshot && snapshot.project == id(project)
            && snapshot.revision == project["revision"] && id(&snapshot.sequence) == self.video.sequence {
            return Some(snapshot.sequence.clone());
        }
        let sequence = Rc::new(self.sequence()?.clone());
        self.video.geometry.take();
        self.video.snapshot = Some(Snapshot {
            project: id(project).to_owned(), revision: project["revision"].clone(), sequence: sequence.clone(),
        });
        Some(sequence)
    }
}

#[test]
fn shared_sequence_follows_revision_video_and_project() {
    let mut panel = CreationPanel::new(Default::default());
    panel.data["project"] = json!({"id":"p","revision":1,"sequences":[{"id":"a"},{"id":"b"}]});
    panel.sync_video_position();
    let first = panel.video_snapshot().unwrap();
    panel.video.cursor = 8;
    assert!(Rc::ptr_eq(&first, &panel.video_snapshot().unwrap()));
    panel.data["project"]["revision"] = json!(2);
    let next = panel.video_snapshot().unwrap();
    assert!(!Rc::ptr_eq(&first, &next));
    panel.selected = "b".into();
    panel.sync_video_position();
    let other = panel.video_snapshot().unwrap();
    assert_eq!(id(&other), "b");
    panel.data["project"]["id"] = json!("other");
    panel.selected = "b".into();
    panel.sync_video_position();
    assert!(!Rc::ptr_eq(&other, &panel.video_snapshot().unwrap()));
}
