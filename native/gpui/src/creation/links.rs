use super::*;
use crate::controls::reference_link::{Link, overlay_shared};
use gpui_base::input::{InputBaseState, InputModeKind, Rope};
use studio::id;
use std::ops::Range;

fn unique<'a>(items: &'a Value, key: &str) -> Option<&'a Value> {
    if key.is_empty() { return None; }
    let mut found = rows(items).iter().filter(|a| id(a).starts_with(key));
    let item = found.next()?;
    found.next().is_none().then_some(item)
}

pub(super) fn asset_link(a: &Value) -> Link {
    let path = label(&a["thumbnail"]);
    Link { id: id(a).into(), title: assets::file_name(a).into(),
        image: (!path.is_empty()).then(|| std::path::PathBuf::from(path).into()) }
}

pub(super) fn look_link(project: &Value, entity: &Value, variant: Option<&Value>) -> Link {
    let variant = variant.or_else(|| (entity["variantMode"] == "only").then(|| entities::display_look(entity))
        .filter(|look| !std::ptr::eq(*look, entity)));
    let look = variant.unwrap_or(entity);
    let assets = &project["assets"];
    let title = entities::look_title(entity, look);
    let media = entities::featured_image(assets, entity, look).or_else(|| {
        let entity = if entity["variantMode"].is_string() { look } else { entity };
        rows(look.get("assetIds").unwrap_or(&entity["assetIds"])).iter()
            .chain([look, entity].into_iter().filter_map(|v| v["values"].as_object()).flat_map(|v| v.values()))
            .find_map(|key| studio::find(assets, key.as_str()?))
    });
    if let Some(a) = media { Link { title, ..asset_link(a) } } else {
        Link { title, id: format!("@{}/{}", id(entity), variant.map(id).unwrap_or_default()), image: None }
    }
}

fn marker(tail: &str, open: char, close: char) -> Option<(usize, &str)> {
    let (token, _) = tail.split_once(close)?;
    let (_, key) = token.rsplit_once('#')?;
    if token[open.len_utf8()..].contains([open, '\n']) || key.is_empty() || key.contains(char::is_whitespace) { return None; }
    Some((token.len() + close.len_utf8(), key))
}

fn asset_keys(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices("@【").filter_map(|(i, _)| {
        let tail = &text[i+1..];
        let (len, key) = marker(tail, '【', '】')?;
        mention_boundary(text[..i].chars().next_back(), &tail[..len]).then_some(key)
    })
}

pub(super) fn referenced(project: &Value, text: &str, asset_id: &Value) -> bool {
    asset_keys(text).any(|key| label(asset_id).starts_with(key) && unique(&project["assets"], key).is_some())
}

pub(super) fn referenced_images(project: &Value, text: &str) -> std::collections::BTreeSet<String> {
    asset_keys(text).filter_map(|key| unique(&project["assets"], key))
        .filter(|asset| asset["kind"] == "image").map(|asset| id(asset).to_owned()).collect()
}

fn resolve(project: &Value, tail: &str) -> Option<(usize, Link)> {
    let entities = &project["entities"];
    if let Some(open @ ('【' | '〔')) = tail.chars().next() {
        let close = if open == '【' { '】' } else { '〕' };
        let (len, key) = marker(tail, open, close)?;
        let link = if open == '【' { asset_link(unique(&project["assets"], key)?) } else {
            let (key, variant) = key.split_once('/').map_or((key, None), |(k, v)| (k, Some(v)));
            let entity = unique(entities, key)?;
            let variant = match variant { Some(k) => Some(unique(&entity["variants"], k)?), None => None };
            look_link(project, entity, variant)
        };
        return Some((len, link));
    }
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut best = 0;
    let mut found = None;
    for e in rows(entities) {
        let name = label(&e["name"]);
        if !tail.starts_with(name) { continue; }
        let mut unnamed = entities::looks(e).filter(|v| entities::look_name(e, v).is_empty());
        let bare = unnamed.next();
        let named = entities::looks(e).filter(|v| !entities::look_name(e, v).is_empty());
        for look in std::iter::once(bare).chain(named.map(Some)) {
            let n = look.map_or_else(|| name.to_owned(), |v| entities::look_title(e, v));
            if n == name && unnamed.next().is_some() { continue; }
            let v = look.filter(|v| !std::ptr::eq(*v,e));
            let Some(rest) = tail.strip_prefix(&n) else { continue };
            if n.is_empty() || n.len() < best || rest.starts_with('·') || (n.ends_with(word) && rest.starts_with(word)) { continue; }
            found = (n.len() > best).then_some((e, v));
            best = n.len();
        }
    }
    found.map(|(e, v)| (best, look_link(project, e, v)))
}

pub(super) fn mention_boundary(previous: Option<char>, token: &str) -> bool {
    match previous {
        Some('@') => false,
        Some(c) if c.is_ascii_alphabetic() || c == '_' => token.is_empty() || !token.is_ascii(),
        _ => true,
    }
}

pub(super) fn links(project: &Value, text: &str) -> Vec<(Range<usize>, Link)> {
    let mut end = 0;
    let mut result = Vec::new();
    for (i, _) in text.match_indices('@') {
        if i < end { continue; }
        let tail = &text[i+1..];
        if let Some((len, link)) = resolve(project, tail) {
            if !mention_boundary(text[..i].chars().next_back(), &tail[..len]) { continue; }
            end = i + 1 + len;
            result.push((i..end, link));
        }
    }
    result
}

pub(super) fn marker_title(name: &str) -> String {
    name.replace(['【','】','\n','\r'], " ")
}

fn renamed_titles(text: &str, hits: &[(Range<usize>, Link)]) -> Vec<(Range<usize>, String)> {
    hits.iter().filter_map(|(range, link)| {
        let (old, _) = text[range.clone()].strip_prefix("@【")?.rsplit_once('#')?;
        let title = marker_title(&link.title);
        let start = range.start + "@【".len();
        (old != title).then(|| (start..start + old.len(), title))
    }).collect()
}

// Apply only the labels, from right to left so the original byte offsets stay valid.
pub(super) fn refresh_titles<E: EntityInputHandler + 'static>(input: &Entity<E>, text: &str,
    hits: &[(Range<usize>, Link)], mut selection: Range<usize>, window: &mut Window, cx: &mut App,
    restore: impl FnOnce(&mut E, Range<usize>, &mut Context<E>)) -> bool {
    let edits = renamed_titles(text, hits);
    if edits.is_empty() { return false; }
    input.update(cx, |state, cx| {
        if state.marked_text_range(window, cx).is_some() { return false; }
        for (range, title) in edits.into_iter().rev() {
            for pos in [&mut selection.start, &mut selection.end] {
                if *pos >= range.end { *pos = *pos - range.len() + title.len(); }
                else if *pos > range.start { *pos = range.start + title.len(); }
            }
            let start = text[..range.start].encode_utf16().count();
            let end = start + text[range].encode_utf16().count();
            state.replace_text_in_range(Some(start..end), &title, window, cx);
        }
        restore(state, selection, cx);
        true
    })
}

#[test]
fn rename_only_changes_resolved_file_labels() {
    let project = json!({"assets":[{"id":"abc1","path":"/新#名.png"},{"id":"abc2","path":"/旧.png"}]});
    let text = "🌊@【旧.png#abc1】 @【旧.png#abc2】 @【旧.png#abc】 @【旧.png#lost】";
    let mut result = text.to_owned();
    for (range, title) in renamed_titles(text, &links(&project, text)).into_iter().rev() {
        result.replace_range(range, &title);
    }
    assert_eq!(result, text.replacen("旧.png", "新#名.png", 1));
}

// One slot per mounted input. DisplayMap advances on every edit (including IME)
// and also on reflow; only compare rope contents when that version changes.
struct Parsed {
    project: Value,
    revision: Value,
    version: usize,
    text: Rope,
    hits: Rc<[(Range<usize>, Link)]>,
    pending_titles: Option<String>,
}

impl Parsed {
    fn read(slot: &mut Option<Self>, project: &Value, version: usize, text: &Rope) -> Rc<[(Range<usize>, Link)]> {
        if let Some(old) = slot && old.project == project["id"] && old.revision == project["revision"]
            && (old.version == version || old.text == *text) {
            old.version = version;
            return old.hits.clone();
        }
        let mut pending_titles = None;
        let hits = if text.chunks().any(|chunk| chunk.contains('@')) {
            let value = text.to_string();
            let hits = links(project, &value);
            if !renamed_titles(&value, &hits).is_empty() { pending_titles = Some(value); }
            hits
        } else { Vec::new() };
        let hits: Rc<[_]> = hits.into();
        *slot = Some(Self { project: project["id"].clone(), revision: project["revision"].clone(),
            version, text: text.clone(), hits: hits.clone(), pending_titles });
        hits
    }
}

impl CreationPanel {
    pub(super) fn mention_links<M: InputModeKind>(&self, input: &Entity<InputBaseState<M>>, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        Self::editor_links(&self.data["project"], input, window, cx)
    }

    pub(super) fn editor_links<M: InputModeKind>(project: &Value, input: &Entity<InputBaseState<M>>,
        window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let owner = cx.weak_entity();
        let cache = window.use_keyed_state(("creation-links", input.entity_id()), cx, |_, _| None::<Parsed>);
        let hits = cache.update(cx, |slot, cx| {
            let parse = |slot: &mut Option<Parsed>, cx: &App| {
                let editor = input.read(cx);
                Parsed::read(slot, project, editor.display_map().version(), editor.text())
            };
            let hits = parse(slot, cx);
            // A marked range delays a rename. Retry even when only IME state changed.
            if let Some(text) = slot.as_ref().and_then(|p| p.pending_titles.as_deref())
                && refresh_titles(input, text, &hits, input.read(cx).selected_range(), window, cx,
                    |state, range, cx| state.set_selected_range(range, cx)) {
                return parse(slot, cx);
            }
            hits
        });
        overlay_shared(input, hits, move |id, window, cx| {
            let _ = owner.update(cx, |this, cx| this.view_original(id, window, cx));
        })
    }

    pub(super) fn reference_text(&self, key: String, text: &str, cx: &Context<Self>) -> gpui::AnyElement {
        let hits = links(&self.data["project"], text);
        if hits.is_empty() { return text.to_owned().into_any_element(); }
        let owner = cx.weak_entity();
        let styled = gpui::StyledText::new(text.to_owned()).with_highlights(hits.iter().map(|(r, _)|
            (r.clone(), gpui::HighlightStyle { underline: Some(gpui::UnderlineStyle {
                thickness: px(1.), color: Some(rgb(crate::theme::Role::Text.rgb()).into()), wavy: false }), ..Default::default() })));
        let ids: Vec<_> = hits.iter().map(|(_, l)| l.id.clone()).collect();
        gpui::InteractiveText::new(key, styled)
            .on_click(hits.iter().map(|(r, _)| r.clone()).collect(), move |i, window, cx| {
                let _ = owner.update(cx, |this, cx| this.view_original(&ids[i], window, cx));
            }).tooltip(move |i, _, cx| {
                let (_, link) = hits.iter().find(|(r, _)| r.contains(&i))?;
                Some(cx.new(|_| link.clone()).into())
            }).into_any_element()
    }

    pub(super) fn linked<E: StatefulInteractiveElement + Styled>(&self, element: E, link: Link, cx: &Context<Self>) -> E {
        link.decorate(element).on_click(cx.listener(move |this, event, window, cx| {
            if crate::controls::primary_activation(event) {
                cx.stop_propagation();
                this.view_original(&link.id, window, cx);
            }
        }))
    }
}

#[test]
fn parsed_links_follow_equal_length_edits_reflow_and_project_renames() {
    let mut project = json!({"id":"p","revision":1,"assets":[{"id":"a","path":"/A"},{"id":"b","path":"/B"}]});
    let mut slot = None;
    let a = Rope::from("@【A#a】");
    let b = Rope::from("@【B#b】");
    let first = Parsed::read(&mut slot, &project, 1, &a);
    assert!(Rc::ptr_eq(&first, &Parsed::read(&mut slot, &project, 2, &a)));
    assert_eq!(Parsed::read(&mut slot, &project, 3, &b)[0].1.id, "b");
    project["revision"] = json!(2);
    project["assets"][1]["path"] = json!("/新");
    assert_eq!(Parsed::read(&mut slot, &project, 3, &b)[0].1.title, "新");
    assert!(slot.as_ref().unwrap().pending_titles.is_some());
    project["id"] = json!("other");
    project["assets"] = json!([]);
    assert!(Parsed::read(&mut slot, &project, 3, &b).is_empty());
}

#[test]
fn inline_references_keep_byte_ranges_after_scene_numbers_and_prose() {
    let project = json!({"assets":[{"id":"pic","kind":"image","thumbnail":"photo.png"}],
        "entities":[{"id":"e","name":"程","variants":[{"id":"a","name":"常服","coverId":"pic"}]}]});
    let text = "场景01@程·常服 走进@【街景#pic】。\n台词：@程·常服";
    let hits = links(&project, text);
    assert_eq!(hits.iter().map(|(r, _)| &text[r.clone()]).collect::<Vec<_>>(),
        ["@程·常服", "@【街景#pic】", "@程·常服"]);
    assert!(hits.iter().all(|(_, link)| link.image.is_some()));
    let project = json!({"entities":[{"id":"a","name":"Alex"},{"id":"b","name":"程"}]});
    let text = "01@Alex @@程 x@Alex.com";
    assert_eq!(links(&project, text).into_iter().map(|(r, _)| &text[r]).collect::<Vec<_>>(), ["@Alex"]);
}

#[test]
fn markers_follow_ids_and_only_unambiguous_names() {
    let project = json!({"assets":[{"id":"abcdef1","kind":"image"},{"id":"abcdef2","kind":"image"}],
        "entities":[{"id":"cast","name":"月","coverId":"abcdef1","variants":[{"id":"blue","name":"蓝","coverId":"abcdef2"}]}]});
    let text = "😀 @【原名#abcdef1】 @〔旧名#cast/bl〕 @月·蓝 @月 @【歧义#abc】 @月·缺失";
    let hits = links(&project, text);
    assert_eq!(hits.iter().map(|(r,l)| (&text[r.clone()],l.id.as_str())).collect::<Vec<_>>(),
        [("@【原名#abcdef1】","abcdef1"),("@〔旧名#cast/bl〕","abcdef2"),("@月·蓝","abcdef2"),("@月","abcdef1")]);
}
