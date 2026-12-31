//! The dock panes share controls and the host's business transport. Bot
//! conversation selection goes back to Root, never to a second chat client.
use oneiron_native_dev::scroll::SmoothViewport;
use std::{cell::Cell, collections::BTreeMap, rc::Rc};
use gpui::{ClickEvent, Context, Div, ElementId, Entity, EventEmitter, FocusHandle, ScrollHandle, Window, div, prelude::*, px};
use gpui_base::{Button, input::{InputEvent, InputState, Textarea, TextareaState}};
use oneiron_native_dev::{agent_wire::Response, business_wire::{BusinessPanelState, BusinessReply, BusinessRequest, BusinessScope},
    conversation_state::ConversationTarget, p4_models::panel_style::{self as style, PanelPicker, PickerChoice, PickerView}, theme::NativePalette};
use serde_json::{Value, json};

#[derive(Clone)]
pub(crate) struct BotOpen { pub id: String, pub target: ConversationTarget, pub name: String }
pub(crate) struct BotDeleted { pub id: String }
pub(crate) struct ShowBotPage;
pub(crate) struct GroupFiles { pub room: String }
impl EventEmitter<GroupFiles> for BotPanel {}
#[derive(Clone, Copy, PartialEq)]
enum Page { List, Profile, Memories, Status, Fact, Group, GroupEdit }
enum Field { Line(Entity<InputState>), Body(Entity<TextareaState>) }

pub(crate) struct BotPanel {
    wire: BusinessPanelState,
    group_background: BusinessPanelState,
    follow_page: Option<Page>,
    enabled: bool,
    palette: NativePalette,
    scroll: ScrollHandle,
    page: Page,
    bots: Rc<[Value]>,
    rooms: groups::Rooms,
    avatars: BTreeMap<String, avatar::Picture>,
    network: people::Network,
    bot_paths: BTreeMap<String, String>,
    pulse_origin: std::time::Instant,
    avatar: avatar::Editor,
    models: models::ModelDirectory,
    channels: profile::channels::ChannelUi,
    plugins: Vec<Value>,
    capabilities: Vec<Value>,
    projects: Vec<Value>,
    saved_profile: Value,
    edited_fields: std::collections::BTreeSet<&'static str>,
    template: Value,
    default_directory: String,
    create_directory: Option<String>,
    selected: Value,
    form: Value,
    facts: Value,
    memory_return: gpui::Pixels,
    memory_cards: Rc<Vec<memories::Preview>>,
    memory_zoom: crate::controls::grid_zoom::Zoom,
    fields: BTreeMap<&'static str, Field>,
    picker: PanelPicker<&'static str>,
    focus: BTreeMap<&'static str, FocusHandle>,
    error: Option<String>,
    delete_confirm: Option<String>,
    status_read: Option<std::time::Instant>,
    agent_folds: BTreeMap<String, oneiron_ui::animation::Disclosure>,
    fold_frame: Option<std::time::Instant>,
    refresh: bool,
}
impl EventEmitter<BusinessRequest> for BotPanel {}
impl EventEmitter<BotOpen> for BotPanel {}
impl EventEmitter<BotDeleted> for BotPanel {}
impl EventEmitter<ShowBotPage> for BotPanel {}

fn label(v: &Value) -> &str { v.as_str().unwrap_or_default() }
fn rows(v: &Value) -> &[Value] { v.as_array().map(Vec::as_slice).unwrap_or_default() }

fn field_text(form: &Value, path: &str) -> String {
    let v = form.pointer(path).unwrap_or(&Value::Null);
    if v.is_number() { v.to_string() } else { label(v).to_owned() }
}

impl Field {
    fn value(&self, cx: &gpui::App) -> String {
        match self { Self::Line(s) => s.read(cx).value().to_string(), Self::Body(s) => s.read(cx).value().to_string() }
    }
}

impl BotPanel {
    fn profile_changed(&self) -> bool {
        self.avatar.changed() || self.create_directory.is_some() || !self.edited_fields.is_empty() || self.form != self.saved_profile
    }

    pub fn new(tickets: Rc<Cell<u64>>, memory: bool) -> Self {
        Self { wire: BusinessPanelState::new("bots", tickets.clone()), group_background: BusinessPanelState::new("bots", tickets.clone()),
            follow_page: memory.then_some(Page::Memories), enabled: true, palette: NativePalette::default(),
            scroll: ScrollHandle::new(), page: Page::List, bots: Rc::from([]), rooms: Default::default(), network: Default::default(), avatars: Default::default(), bot_paths: Default::default(), pulse_origin: std::time::Instant::now(), avatar: Default::default(), models: models::ModelDirectory::new(tickets), channels: Default::default(), plugins: vec![], capabilities: vec![], projects: vec![],
            saved_profile: Value::Null, edited_fields: Default::default(), template: Value::Null, default_directory: String::new(), create_directory: None,
            selected: Value::Null, form: Value::Null, facts: Value::Null, memory_return: px(0.), memory_cards: Default::default(), memory_zoom: Default::default(), fields: Default::default(),
            picker: Default::default(), focus: Default::default(), error: None, delete_confirm: None, status_read: None, agent_folds: BTreeMap::new(), fold_frame: None, refresh: false }
    }
    pub fn set_palette(&mut self, palette: NativePalette, cx: &mut Context<Self>) { self.palette = palette; cx.notify(); }
    pub fn set_input_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        if !enabled { self.picker.retire(); self.network.cancel(); }
        cx.notify();
    }
    pub(crate) fn follow_bot(&mut self, bot: Option<&BotOpen>, cx: &mut Context<Self>) {
        if self.selected["botId"].as_str() == bot.map(|b| b.id.as_str()) { return; }
        let scope = self.wire.scope().clone();
        self.wire.set_scope(BusinessScope { active: false, ..scope.clone() });
        self.selected = bot.map_or(Value::Null, |b| json!({"botId":b.id,"name":b.name}));
        self.facts = Value::Null;
        self.status_read = None;
        self.agent_folds.clear();
        self.fold_frame = None;
        self.show(bot.and(self.follow_page).unwrap_or(Page::List), Value::Null);
        self.set_scope(scope, cx);
        cx.notify();
    }
    pub fn set_scope(&mut self, scope: BusinessScope, cx: &mut Context<Self>) {
        if self.wire.scope() == &scope { return; }
        if self.wire.scope().epoch != scope.epoch { self.rooms.reset_streams(); self.bot_paths.clear(); }
        self.network.cancel();
        self.refresh = scope.active && self.page != Page::Fact;
        if scope.active && self.page == Page::Profile { self.channels.dirty = true; }
        self.picker.retire();
        self.group_background.set_scope(BusinessScope { active: scope.active && matches!(self.page, Page::Group | Page::Profile), ..scope.clone() });
        self.wire.set_scope(scope);
        self.refresh_pending(cx);
        self.sync_local_models(cx);
        cx.notify();
    }
    pub(crate) fn provider_visibility_changed(&mut self, cx: &mut Context<Self>) {
        if !self.wire.scope().active { return; }
        self.refresh = true;
        self.refresh_pending(cx);
        self.sync_local_models(cx);
    }
    fn refresh_pending(&mut self, cx: &mut Context<Self>) {
        if self.refresh && !self.wire.busy() {
            self.refresh = false;
            if self.page == Page::Memories { self.read_page(0, cx); }
            else if self.page == Page::Status { self.read_status(cx); }
            else if self.follow_page.is_none() { self.send("list", json!({}), cx); }
        }
    }
    fn send(&mut self, op: &str, args: Value, cx: &mut Context<Self>) {
        if let Some(request) = self.wire.request(op, args) { self.error = None; cx.emit(request); cx.notify(); }
    }
    fn send_group_background(&mut self, op: &str, mut args: Value, cx: &mut Context<Self>) {
        args["background"] = Value::Bool(true);
        if let Some(request) = self.group_background.request(op, args) { cx.emit(request); }
    }
    fn finish_group_background(&mut self, reply: BusinessReply, params: Value, cx: &mut Context<Self>) {
        if reply.current {
            let success = !reply.error && !reply.payload["error"].is_string();
            if reply.operation == "channel.list" {
                if success && self.page == Page::Profile && self.form["botId"] == params["args"]["botId"] {
                    if self.wire.busy() { self.channels.dirty = true; }
                    else if !self.channels.superseded { self.channels.apply_snapshot(&reply.payload); }
                }
            } else {
                self.receive_group_background(&reply.operation, &params["args"], reply.payload, success, cx);
            }
        }
        cx.notify();
    }
    fn read_page(&mut self, offset: u64, cx: &mut Context<Self>) {
        self.send("memory", json!({"botId":self.selected["botId"], "offset":offset, "query":self.facts["query"], "history":self.memory_history()}), cx);
    }
    fn show(&mut self, page: Page, form: Value) {
        // A direct room switch also retires the previous visit, retaining its wire slot.
        if matches!(self.page, Page::Group | Page::Profile) {
            self.group_background.set_scope(BusinessScope { active: false, ..self.wire.scope().clone() });
        }
        if matches!(page, Page::Group | Page::Profile) { self.group_background.set_scope(self.wire.scope().clone()); }
        self.picker.retire();
        self.delete_confirm = None;
        self.fields.clear();
        self.network.reset();
        self.create_directory = None;
        let picture = if page == Page::GroupEdit { self.rooms.avatars.get(label(&form["id"])) }
            else { self.avatars.get(label(&form["botId"])) };
        self.avatar = avatar::Editor::new(picture.cloned());
        self.channels = Default::default();
        self.plugins.clear();
        self.capabilities.clear();
        if self.page == Page::Profile {
            self.agent_folds.clear();
            self.fold_frame = None;
        }
        self.projects.clear();
        self.saved_profile = Value::Null;
        self.edited_fields.clear();
        self.models.close_profile();
        self.form = if page == Page::Memories { json!({"query": self.facts["query"]}) } else { form };
        if page == Page::Profile {
            self.init_embedding();
            let thoughts = &mut self.form["settings"]["thoughts"];
            for (key, minutes) in [("minMinutes", 10), ("maxMinutes", 90)] {
                if thoughts[key].is_null() { thoughts[key] = json!(minutes); }
            }
            self.saved_profile = self.form.clone();
        }
        if page == Page::Fact { self.memory_return = self.scroll.offset().y; }
        self.memory_zoom.anchor.set(None);
        self.memory_zoom.measured = None;
        self.memory_zoom.waterfall = None;
        self.memory_cards = Default::default();
        self.page = page;
        self.error = None;
        self.scroll.set_offset(Default::default());
    }
    pub(crate) fn chat_name(&self, id: &str) -> Option<&str> {
        if self.page != Page::List { return None; }
        self.bots.iter().find(|bot| bot["botId"] == id && bot["status"] == "active").map(|bot| label(&bot["name"]))
    }
    pub(crate) fn configure(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ready() { self.send("read", json!({"botId":id}), cx); }
    }
    pub(crate) fn open_failed(&mut self, message: &str, cx: &mut Context<Self>) {
        self.error = Some(message.into());
        cx.notify();
    }
    fn edit_profile(&mut self, mut form: Value, cx: &mut Context<Self>) {
        if !form["settings"]["channelOwners"].is_string() { form["settings"]["channelOwners"] = json!(""); }
        if form["settings"]["mode"] == "cognition" { Self::init_mind(&mut form["settings"]); }
        self.show(Page::Profile, form);
        self.sync_local_models(cx);
        cx.emit(ShowBotPage);
    }
    pub fn can_dispatch(&self, request: &BusinessRequest) -> bool {
        self.wire.can_dispatch(request) || self.group_background.can_dispatch(request) || self.models.wire.can_dispatch(request)
    }
    pub fn owner_closed(&mut self, epoch: u64, cx: &mut Context<Self>) {
        self.wire.owner_closed(epoch);
        self.group_background.owner_closed(epoch);
        self.models.owner_closed(epoch);
        cx.notify();
    }
    pub fn rejected(&mut self, ticket: u64, cx: &mut Context<Self>) {
        if self.models.rejected(ticket, cx) { return; }
        if let Some((reply, params)) = self.group_background.rejected_with_params(ticket) {
            return self.finish_group_background(reply, params, cx);
        }
        self.wire.rejected(ticket);
        self.error = Some(crate::i18n::tr("操作未提交，请重试。").into());
        self.refresh_pending(cx);
        cx.notify();
    }
    pub fn receive(&mut self, response: &Response, cx: &mut Context<Self>) {
        if self.receive_local(response, cx) { return; }
        if let Some((reply, params)) = self.group_background.receive_with_params(response) {
            return self.finish_group_background(reply, params, cx);
        }
        let Some((reply, params)) = self.wire.receive_with_params(response) else { return; };
        let mut data = reply.payload;
        if reply.operation == "group.send" {
            self.finish_group_send(!reply.error && !data["error"].is_string(), cx);
        }
        if !reply.current { self.refresh_pending(cx); cx.notify(); return; }
        if reply.error || data["error"].is_string() {
            self.error = Some(crate::i18n::message(data["error"].as_str().unwrap_or("智能体操作失败")));
        } else {
            if matches!(reply.operation.as_str(), "list" | "create" | "save" | "archive" | "copy" | "delete") {
                self.set_directory(data["items"].take());
            }
            match reply.operation.as_str() {
                op if op.starts_with("group.") => self.receive_group(op, data, cx),
                "open" => {
                    if let Some(path) = data["sessionPath"].as_str() {
                        self.bot_paths.insert(label(&self.selected["botId"]).to_owned(), path.to_owned());
                    }
                    self.show(Page::List, Value::Null);
                    cx.emit(BotOpen { id: label(&self.selected["botId"]).into(), name: label(&data["name"]).into(),
                        target: ConversationTarget { cwd: label(&data["cwd"]).into(),
                            session_id: data["sessionId"].as_str().map(str::to_owned),
                            session_path: data["sessionPath"].as_str().map(str::to_owned) } });
                }
                "projects" => {
                    self.projects = rows(&data["items"]).to_vec();
                    if self.projects.is_empty() { self.error = Some(crate::i18n::tr("暂无已登记项目。").into()); }
                }
                "plugins" => {
                    self.plugins = rows(&data["items"]).to_vec();
                    self.capabilities = rows(&data["capabilities"]).to_vec();
                    self.form["pluginIds"] = data["pluginIds"].take();
                    self.saved_profile["pluginIds"] = self.form["pluginIds"].clone();
                }
                "read" => {
                    self.edit_profile(data["bot"].take(), cx);
                    self.channels.apply_snapshot(&data);
                }
                op if op.starts_with("channel.") => {
                    if self.page == Page::Profile && self.form["botId"] == params["args"]["botId"] {
                        self.channels.apply_snapshot(&data);
                        if op == "channel.export" {
                            self.channels.export = data["file"].as_str().map(str::to_owned);
                        }
                        if op == "channel.clear" { self.channels.clear = None; }
                        if self.group_background.busy() {
                            self.channels.superseded = true;
                            self.channels.dirty = true;
                        }
                        if reply.operation == "channel.bind" { self.reset_binding(); }
                        if matches!(op, "channel.settings" | "channel.bind" | "channel.unbind") {
                            self.refresh_channel_settings(&params["args"], cx);
                        }
                    }
                }
                "status" => self.apply_feed(data),
                "mind.edit" => {
                    self.facts = data;
                    self.fields.clear();
                    self.form["change"] = Value::Null;
                }
                "memory" if data["offset"].as_u64().unwrap_or(0) > 0 => self.apply_feed(data),
                "memory" | "update" | "remember" | "forget" => {
                    self.facts = data;
                    self.show(Page::Memories, Value::Null);
                }
                "detail" => self.show(Page::Fact, data["item"].take()),
                "delete" => {
                    let id = label(&params["args"]["botId"]).to_owned();
                    if self.selected["botId"] == id { self.selected = Value::Null; }
                    if self.page == Page::Profile && self.form["botId"] == id { self.show(Page::List, Value::Null); }
                    self.bot_paths.remove(&id);
                    self.error = data["warning"].as_str().map(crate::i18n::message);
                    cx.emit(BotDeleted { id });
                }
                _ => {
                    if reply.operation == "list" {
                        self.rooms.set_list(data["groups"].take());
                        self.group_activity(&data["activity"]);
                        self.template = data["draft"].take();
                        self.default_directory = label(&data["defaultDirectory"]).to_owned();
                        self.models.catalog_error = data["modelError"].as_str().map(str::to_owned);
                        self.models.sdk = rows(&data["models"]).to_vec();
                        self.rebuild_choices();
                    }
                    if reply.operation == "list" && self.page == Page::Group {
                        self.group_request("group.read", cx);
                    } else if reply.operation != "list" || !matches!(self.page, Page::Profile | Page::GroupEdit) {
                        self.show(Page::List, Value::Null);
                    }
                }
            }
        }
        self.refresh_pending(cx);
        cx.notify();
    }
    fn ready(&self) -> bool { self.enabled && self.wire.scope().active && !self.wire.busy() }
    // Polling a displayed status snapshot leaves local controls interactive.
    // Writes and subsequent reads still require the original free wire slot.
    fn action_ready(&self) -> bool {
        self.ready() || (self.page == Page::Status && self.enabled && self.form["change"].is_null()
            && self.wire.pending_args("status").is_some())
    }

    fn fold_arrow(&self, key: &str) -> Div {
        Self::chevron(self.agent_folds.get(key).map_or(0., |f| f.amount))
    }

    fn chevron(amount: f32) -> Div {
        let angle = (amount - 1.) * std::f32::consts::FRAC_PI_2;
        div().size(px(18.)).flex_none().child(gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
            crate::controls::paint_icon(crate::controls::ControlIcon::ChevronDown, bounds, angle, [0.85; 2], window);
        }).size_full())
    }

    fn reveal(&self, key: &str, content: Div, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let amount = self.agent_folds[key].amount;
        let height = window.use_keyed_state((ElementId::from(key.to_owned()), "fold-height"), cx,
            |_, _| Rc::new(Cell::new(px(0.))));
        crate::controls::appearance::reveal(height.read(cx).clone(), amount, Some(content)).flex_none()
    }

    fn action(&self, id: impl Into<ElementId>, title: impl Into<gpui::SharedString>, window: &mut Window, cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> style::Projected<Button> {
        style::action(id, title, self.action_ready(), self.wire.scope().epoch, self.palette, window, cx)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if this.action_ready() { this.picker.retire(); f(this, cx); cx.stop_propagation(); cx.notify(); }
            }))
    }
    fn field(&mut self, path: &'static str, title: &str, body: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let profile = self.page == Page::Profile;
        let field = self.fields.entry(path).or_insert_with(|| {
            let initial = match path {
                "/channelEndpoint" => "ws://127.0.0.1:3001".to_owned(),
                "/channelAppId" | "/channelSecret" => String::new(),
                _ if path.starts_with("/channelPeer") => field_text(&self.channels.draft, path),
                _ if path.starts_with("/channelGroup") => field_text(&self.channels.settings, &path["/channelGroup".len()..]),
                _ => field_text(&self.form, path),
            };
            let field = if body {
                let rows = if matches!(path, "/instructions" | "/rule" | "/soul") { (5, 16) } else { (2, 8) };
                Field::Body(cx.new(|cx| oneiron_native_dev::scroll::textarea(window, cx)
                    .auto_grow(rows.0, rows.1).submit_on_enter(false).default_value(initial)))
            } else { Field::Line(cx.new(|cx| InputState::new(window, cx).masked(path == "/channelSecret").default_value(initial))) };
            if matches!(path, "/channelAppId" | "/channelEndpoint") && let Field::Line(state) = &field {
                cx.subscribe_in(state, window, |p, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) && let Some(Field::Line(secret)) = p.fields.get("/channelSecret")
                        && !secret.read(cx).value().is_empty() {
                        secret.update(cx, |input,cx| input.set_value("", window, cx));
                    }
                }).detach();
            }
            if profile && path != "/port" && !path.starts_with("/channel") {
                let changed = move |p: &mut Self, event: &InputEvent, cx: &mut Context<Self>| {
                    if !matches!(event, InputEvent::Change) { return; }
                    let dirty = p.fields.get(path).is_some_and(|f| f.value(cx) != field_text(&p.saved_profile, path));
                    let changed = if dirty { p.edited_fields.insert(path) } else { p.edited_fields.remove(path) };
                    if changed { cx.notify(); }
                };
                match &field {
                    Field::Line(state) => cx.subscribe(state, move |p, _, event, cx| changed(p, event, cx)),
                    Field::Body(state) => cx.subscribe(state, move |p, _, event, cx| changed(p, event, cx)),
                }.detach();
            }
            field
        });
        if profile {
            let saving = if path.starts_with("/channelGroup/") {
                self.wire.pending_args("channel.settings").is_some()
            } else if matches!(path, "/channelAppId" | "/channelSecret" | "/channelEndpoint") {
                self.wire.pending_args("channel.bind").is_some()
            } else { false };
            let readonly = saving || self.wire.pending_args("save").is_some() || self.wire.pending_args("create").is_some();
            match field {
                Field::Line(state) => state.update(cx, |s, cx| s.set_readonly(readonly, cx)),
                Field::Body(state) => state.update(cx, |s, cx| s.set_readonly(readonly, cx)),
            }
        }
        let input = match field {
            Field::Line(state) => style::input(state, self.palette, cx),
            Field::Body(state) => style::raised(div().w_full().px_2().py_1().flex_none(), self.palette,
                self.palette.colors().surface, 8., cx).child(Textarea::new(state)),
        };
        div().flex().flex_col().gap_1().child(title.to_owned()).child(input)
    }
    fn submit(&mut self, cx: &mut Context<Self>) {
        let mut data = self.form.clone();
        for (path, field) in &self.fields {
            if path.starts_with("/channel") { continue; }
            let Some(dest) = data.pointer_mut(path) else { continue; };
            let value = field.value(cx);
            *dest = match *path {
                "/port" => continue,
                "/settings/contextTurns" | "/settings/contextTokens" | "/settings/reflectionSeedCount" => match value.trim().parse::<u32>() {
                    Ok(n) if n > 0 => json!(n),
                    _ if *path == "/settings/reflectionSeedCount" => {
                        self.error = Some(crate::i18n::tr("起点记忆条数请填写正整数。").into()); return;
                    }
                    _ => { self.error = Some(crate::i18n::tr("近期对话轮数和 Token 预算请填写正整数。").into()); return; }
                },
                "/settings/stageMaxTurns" | "/settings/workerMaxTurns" | "/settings/reflectionFanout" => match value.trim().parse::<u32>() {
                    Ok(n) => json!(n),
                    Err(_) if *path == "/settings/reflectionFanout" => {
                        self.error = Some(crate::i18n::tr("联想广度请填写非负整数。").into()); return;
                    }
                    Err(_) => { self.error = Some(crate::i18n::tr("轮次上限请填写非负整数。").into()); return; }
                },
                "/settings/thoughts/minMinutes" | "/settings/thoughts/maxMinutes" => match value.trim().parse::<u32>() {
                    Ok(n @ 1..=35_791) => json!(n),
                    _ => { self.error = Some(crate::i18n::tr("随机思考间隔请填写 1–35791 的整数（分钟）。").into()); return; }
                },
                "/settings/thoughts/depth" => match value.trim().parse::<u32>() {
                    Ok(n) => json!(n),
                    Err(_) => { self.error = Some(crate::i18n::tr("联想深度请填写非负整数。").into()); return; }
                },
                "/settings/thoughts/randomness" | "/settings/thoughts/moodSwing" | "/settings/thoughts/initiative" => match value.trim().parse::<u32>() {
                    Ok(n) if n <= 100 => json!(n),
                    _ => { self.error = Some(crate::i18n::tr("随机程度、情绪波动和主动性请填写 0–100 的整数。").into()); return; }
                },
                "/weight" | "/confidence" => match value.trim().parse::<u32>() {
                    Ok(n) => json!(n), Err(_) => { self.error = Some(crate::i18n::tr("权重和置信度请填写整数。").into()); return; }
                },
                _ => Value::String(value),
            };
        }
        if self.page == Page::Fact {
            data["botId"] = self.selected["botId"].clone();
            data["offset"] = json!(0);
            data["query"] = self.facts["query"].clone();
            self.send(if data["id"].is_string() { "update" } else { "remember" }, data, cx);
        } else {
            let thoughts = &data["settings"]["thoughts"];
            if thoughts["minMinutes"].as_u64() > thoughts["maxMinutes"].as_u64() {
                self.error = Some(crate::i18n::tr("随机思考的最短间隔应小于或等于最长间隔。").into()); return;
            }
            if let Some(wake) = data["wakeup"].as_object_mut() {
                wake.remove("plans");
                wake.remove("next");
                if let Some(edit) = wake.get_mut("edit").filter(|e| e["operation"] != "cancel") {
                    let resume = edit.as_object_mut().unwrap().remove("resume") == Some(Value::Bool(true));
                    let seconds = label(&edit["seconds"]).trim();
                    if label(&edit["intent"]).trim().is_empty() {
                        self.error = Some(crate::i18n::tr("请填写唤醒意图。").into()); return;
                    }
                    if seconds.is_empty() && edit["operation"] == "update" && !resume {
                        edit.as_object_mut().unwrap().remove("seconds");
                    } else if let Some(n) = seconds.parse::<u32>().ok().filter(|n| *n > 0) {
                        edit["seconds"] = json!(n);
                    } else {
                        self.error = Some(crate::i18n::tr("唤醒秒数请填写正整数。").into()); return;
                    }
                }
            }
            if let Err(message) = embeddings::submit(&mut data) { self.error = Some(message.into()); return; }
            let op = if data["botId"].is_string() { "save" } else { "create" };
            if op == "save" {
                if data["soul"] == self.form["soul"] { data.as_object_mut().unwrap().remove("soul"); }
                if data["projects"] == self.saved_profile["projects"] { data.as_object_mut().unwrap().remove("projects"); }
            }
            let reset = data.as_object_mut().unwrap().remove("conversationModel") == Some(Value::Null);
            let mut args = json!({"botId":data["botId"], "draft":data});
            if reset && self.saved_profile["conversationModel"].is_object() {
                args["resetConversationModel"] = self.saved_profile["conversationModel"].clone();
            }
            if op == "create" && let Some(directory) = &self.create_directory {
                args["directory"] = json!(directory);
            }
            self.avatar.apply(&mut args);
            self.send(op, args, cx);
        }
    }
    fn list(&self) -> Div {
        let body = div().size_full().flex().items_center().justify_center();
        let hint = if self.follow_page.is_some() { crate::i18n::tr("请先在「智能体」中选择一个智能体") }
            else if !self.template.is_object() { return body; }
            else if self.bots.iter().any(|b| b["status"] == "active") { crate::i18n::tr("从左侧选择智能体，继续对话") }
            else { crate::i18n::tr("新建智能体，开始第一段对话") };
        body.child(style::settings_hint(hint, self.palette))
    }
    fn fact_form(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.facts["history"] == true { return self.extraction_detail(window, cx); }
        let mut card = style::settings_card(crate::i18n::tr("记忆"), "", self.palette, cx);
        if let Some(kind) = self.form["factType"].as_str() {
            let scope = &self.form["applicability"];
            let range = if scope["kind"] == "general" { crate::i18n::tr("通用").to_owned() }
                else { crate::tr_format!("工作区 {}", "Workspace {}", label(&scope["workspaceBindingId"])) };
            card = card.child(style::settings_row(kind, &range, self.palette));
            let tags = rows(&self.form["tags"]).iter().map(label).collect::<Vec<_>>().join(" · ");
            if !tags.is_empty() { card = card.child(style::settings_row(crate::i18n::tr("标签"), &tags, self.palette)); }
            if let Some(context) = self.form["context"].as_str().filter(|v| !v.is_empty()) {
                card = card.child(context.to_owned());
            }
            for source in rows(&self.form["sources"]) {
                card = card.child(style::settings_row(crate::i18n::tr("来源文档"), label(&source["documentId"]), self.palette));
            }
        }
        card = if self.form["factType"] == "observation" { card.child(label(&self.form["content"]).to_owned()) }
            else { card.child(self.field("/content", crate::i18n::tr("内容"), true, window, cx)) };
        if self.facts["cognitive"] == true {
            card = card.child(self.field("/weight", crate::i18n::tr("权重（0–100）"), false, window, cx))
                .child(self.field("/confidence", crate::i18n::tr("置信度（0–100）"), false, window, cx));
        }
        let mut actions = style::actions().child(self.action("back", crate::i18n::tr("返回"), window, cx, |p,_| p.back_to_memories()))
            .when(self.form["factType"] != "observation", |a| a.child(self.action("save-fact", crate::i18n::tr("保存"), window, cx, Self::submit)));
        if self.form["id"].is_string() {
            actions = actions.child(self.action("forget", crate::i18n::tr("遗忘"), window, cx, |p,cx| p.send("forget",
                json!({"botId":p.selected["botId"],"id":p.form["id"],"etag":p.form["etag"],"offset":0,"query":p.facts["query"]}),cx)));
        }
        style::settings_page(self.palette).child(card.child(actions))
    }
}

#[path = "bots/avatar.rs"]
mod avatar;
use avatar::{AvatarHost, CropPage};
pub(crate) use avatar::personal::{PersonalProfile, install_profile};
#[path = "bots/groups.rs"]
mod groups;
#[path = "bots/embeddings.rs"]
mod embeddings;
#[path = "bots/feed.rs"]
mod feed;
#[path = "bots/memories.rs"]
mod memories;
#[path = "bots/models.rs"]
mod models;
#[path = "bots/profile.rs"]
mod profile;
#[path = "bots/people.rs"]
mod people;
#[path = "bots/personality.rs"]
mod personality;
#[path = "bots/status.rs"]
mod status;
#[path = "bots/sidebar.rs"]
mod sidebar;
pub(crate) use sidebar::bot_card;
impl Render for BotPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(crop) = self.crop_page(window, cx) { return crop; }
        let body = match self.page {
            Page::List => self.list(), Page::Profile => self.profile(window,cx),
            Page::Group => return self.group_chat(window, cx).into_any_element(),
            Page::GroupEdit => self.group_editor(window, cx),
            Page::Status => self.status(window, cx),
            Page::Memories => self.memories(window,cx), Page::Fact => self.fact_form(window,cx),
        };
        if self.page == Page::List { return body.into_any_element(); }
        style::notifications::sync("bot-notice", self.error.as_deref(), window, cx);
        let scroll = div().id(match self.page { Page::Status => "bot-status-scroll", Page::Memories | Page::Fact => "bot-memory-scroll", _ => "bot-profiles-scroll" }).size_full().flex().flex_col()
            .smooth_y(window, cx, Some(&self.scroll)).child(self.feed_body(body, cx));
        if self.page != Page::Profile { return scroll.into_any_element(); }
        use crate::controls::content_glass::{SurfaceLevel, scroll_marker};
        let level = SurfaceLevel::SidebarOverlay;
        let layer: style::ButtonLayer = Rc::new(move |_, lift| level.button(profile::ACTION_HEIGHT / 2., lift).into_any_element());
        let contrast = self.palette == NativePalette::Contrast;
        let mut action = |id: &'static str, title: &'static str, save: bool| {
            let enabled = self.ready() && !(save && self.avatar.loading);
            style::action_on(Some(&layer), id, crate::i18n::tr(title), enabled, self.wire.scope().epoch, self.palette, window, cx)
                .w(px(144.)).min_w_0().h(px(profile::ACTION_HEIGHT)).text_size(px(21.))
                .block_mouse_except_scroll().when(contrast, |b| b.bg(gpui::rgb(self.palette.colors().raised)))
                .on_click(cx.listener(move |panel, _, _, cx| {
                    if !panel.ready() || save && panel.avatar.loading { return; }
                    panel.picker.retire();
                    if save { panel.submit(cx); } else { panel.show(Page::List, Value::Null); }
                    cx.stop_propagation();
                    cx.notify();
                }))
        };
        let back = action("cancel-bot", "返回", false);
        let label = if self.form["botId"].is_null() { "创建" } else { "保存" };
        let dirty = self.profile_changed();
        let save = action("save-bot", label, true)
            .relative().child(crate::controls::selection_corners_on("save-bot".into(), dirty, self.palette, level))
            .when(dirty, |b| b.aria_description(crate::i18n::tr("有未保存的更改")))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(gpui::rgb(self.palette.selection_ink()));
        let cover = Rc::new(Cell::new(None));
        let measured = cover.clone();
        let actions = style::settings_page(self.palette).flex_row().justify_center().py_0().gap(px(16.))
            .on_children_prepainted(move |children, _, _| {
                measured.set(children.iter().copied().reduce(|a, b| a.union(&b)));
            })
            .child(back).child(save);
        let marker = |end| {
            let cover = cover.clone();
            scroll_marker(end, move || cover.get())
        };
        div().relative().size_full().overflow_hidden()
            .children((!contrast).then(|| marker(false)))
            .child(scroll)
            .children((!contrast).then(|| marker(true)))
            .child(div().absolute().left_0().right_0().bottom(px(profile::ACTION_INSET))
                .flex().justify_center().child(actions))
            .into_any_element()
    }
}
