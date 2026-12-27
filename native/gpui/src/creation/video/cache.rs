//! Derived rows are shared by the visible cells, never copied into the project.
use super::*;
use std::cell::RefCell;

pub(super) struct Library {
    owner: (String, u64, String, String),
    pub items: Vec<usize>,
    pub folders: Vec<usize>,
    pub counts: assets::FolderCounts,
    pub children: BTreeMap<String, usize>,
}

impl CreationPanel {
    pub(super) fn library_rows(&self, current: &str) -> Rc<Library> {
        let project = &self.data["project"];
        let owner = (id(project).to_owned(), project["revision"].as_u64().unwrap_or_default(),
            current.to_owned(), label(&self.form["browserFolder"]).to_owned());
        let mut saved = self.video.library.borrow_mut();
        if let Some(entry) = &*saved && entry.owner == owner { return entry.clone(); }
        let mut children = BTreeMap::new();
        let mut folders = vec![];
        for (i,f) in rows(&self.data["assetTree"]).iter().enumerate() {
            *children.entry(label(&f["parent"]).to_owned()).or_default() += 1;
            if f["parent"] == current { folders.push(i); }
        }
        let result = Rc::new(Library { owner, items:self.page_assets().map(|(i,_)| i).collect(),
            counts:assets::folder_counts(rows(&project["assets"]).iter()), folders, children });
        *saved = Some(result.clone());
        result
    }
}

pub(super) type LibraryCache = RefCell<Option<Rc<Library>>>;

mod thumbnails;
pub(super) use thumbnails::Thumbnails;
