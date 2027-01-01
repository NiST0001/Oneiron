//! Folder shortcuts are keyed by the original path. Labels never participate in navigation.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Display { Icons, #[default] Both, Text }

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Favorite {
    pub path: PathBuf,
    pub name: String,
    pub color: u32,
    pub icon: String,
    pub show_path: bool,
    #[serde(default)]
    pub group: String,
}

impl Favorite {
    pub fn label(&self) -> String {
        if self.show_path { self.path.to_string_lossy().replace(char::is_control, " ") }
        else { self.name.clone() }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum View { #[default] List, Grid, Columns, Details }

/// File-window preferences. Optical strengths use percentages, widths use logical pixels.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Appearance {
    pub opacity: u16,
    pub frost: u16,
    pub reflection: u16,
    pub refraction: u16,
    pub dispersion: u16,
    pub bevel: u16,
    pub pointer_light: u16,
    pub corner_light: u16,
    pub light_radius: u16,
    pub sidebar: u16,
    pub column: u16,
    pub preview: u16,
    pub grid: u16,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { opacity: 72, frost: 100, reflection: 100, refraction: 100, dispersion: 100, bevel: 100,
            pointer_light: 100, corner_light: 100, light_radius: 120,
            sidebar: 176, column: 224, preview: 250, grid: 136 }
    }
}

#[derive(Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Places {
    pub appearance: Appearance,
    pub view: View,
    pub scale: i8,
    pub display: Display,
    pub folders: Vec<Favorite>,
}

pub enum PlaceEdit {
    Appearance(Appearance),
    View(View, i8),
    Display(Display),
    Save(Favorite),
    Remove(PathBuf),
    Reorder { path: PathBuf, target: PathBuf },
}

impl Places {
    pub fn find(&self, path: &Path) -> Option<&Favorite> {
        self.folders.iter().find(|f| f.path == path)
    }

    pub fn apply(&mut self, edit: PlaceEdit) {
        match edit {
            PlaceEdit::View(view, scale) => { self.view = view; self.scale = scale; }
            PlaceEdit::Appearance(value) => self.appearance = value,
            PlaceEdit::Display(display) => self.display = display,
            PlaceEdit::Save(folder) => match self.folders.iter_mut().find(|f| f.path == folder.path) {
                Some(old) => *old = folder,
                None => self.folders.push(folder),
            },
            PlaceEdit::Remove(path) => self.folders.retain(|f| f.path != path),
            PlaceEdit::Reorder { path, target } => {
                if let (Some(from), Some(to)) = (self.folders.iter().position(|f| f.path == path),
                    self.folders.iter().position(|f| f.path == target)) {
                    let mut moved = self.folders.remove(from);
                    if let Some(next) = self.find(&target) { moved.group = next.group.clone(); }
                    self.folders.insert(to, moved);
                }
            }
        }
    }

    /// Preserve first occurrence order of groups, and manual order within each group.
    pub fn grouped(&self) -> Vec<(&str, Vec<usize>)> {
        let mut indexes = std::collections::HashMap::new();
        let mut groups: Vec<(&str, Vec<usize>)> = vec![];
        for (i, f) in self.folders.iter().enumerate() {
            let slot = indexes.entry(f.group.as_str()).or_insert_with(|| {
                groups.push((&f.group, vec![]));
                groups.len() - 1
            });
            groups[*slot].1.push(i);
        }
        groups
    }
}
