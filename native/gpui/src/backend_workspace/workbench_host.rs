//! The resident workbench borrows the existing workspace connection. Display
//! retirement never releases an admitted wire ticket.
use gpui::{App, Entity, Window};
use serde_json::{Value, json};
use oneiron_native_dev::{agent_wire::{CREATION_PROJECT_CHANGED, CREATION_RENDER_PROGRESS}, business_wire::{BusinessRequest, BusinessScope}, p4_capabilities::ModeChanged};

use super::{AgentMode, Incoming, MainView, Method, OwnerEvent, OwnerState, Workspace};
use crate::{backend_chat::Selection, business_workbench::{BusinessWorkbench, Destination, global_request}};
use oneiron_native_dev::conversation_state::ConversationTarget;

#[path = "rewind_recovery.rs"]
mod rewind_recovery;

#[derive(Default)]
pub(super) struct WorkbenchHost {
    view: Option<Entity<BusinessWorkbench>>,
    destination: Option<Destination>,
    dock_usage: bool,
    dock_bots: [bool; 3],
    pub(super) bots: super::catalog_navigation::BotSessions,
    task_backend: Option<String>,
    presented: bool,
    flights: std::collections::BTreeSet<u64>,
    startup_check: Option<u64>,
    auth_provider_hint: Option<String>,
    recovery: rewind_recovery::Recovery,
}

impl WorkbenchHost {
    // The branch snapshot can land before Resume installs the live backend.
    // Notice that transition once; ordinary State revisions are not new sources.
    fn task_backend_ready(&mut self, backend: Option<&str>) -> bool {
        if self.task_backend.as_deref() == backend { return false; }
        self.task_backend = backend.map(str::to_owned);
        backend.is_some()
    }
}

pub(super) fn session_payload<'a>(request: &BusinessRequest, response: &'a oneiron_native_dev::agent_wire::Response) -> Option<&'a Value> {
    let value = response.result.as_ref().ok()?;
    let envelope = value.as_object().filter(|v| v.len() == 5)?;
    let payload = envelope.get("payload")?.as_object()?;
    (value["domain"] == request.params["domain"] && value["operation"] == request.params["operation"]
        && value["target"] == request.params["target"] && value["intentRevision"] == request.params["intentRevision"]
        && !payload.is_empty()).then(|| &value["payload"])
}

// Keep both halves of the display identity on the accepted source while chat
// has reserved the next wire revision. Request admission is checked separately.
pub(super) fn display_scope(selected: Option<&Selection>, epoch: u64, revision: u64, active: bool)
    -> (Option<&ConversationTarget>, u64, u64, bool)
{
    (selected.map(|s| &s.target), epoch, selected.map_or(revision, |s| s.revision), active)
}

fn creation_ui_reply(ticket: u64, request: &Value, result: Result<Value, String>) -> Value {
    let mut args = json!({"requestId":request["requestId"], "projectId":request["projectId"], "revision":request["revision"]});
    match result {
        Ok(report) => args["report"] = report,
        Err(error) => args["error"] = Value::String(error),
    }
    json!({"domain":"creation", "operation":"ui.reply", "target":null, "intentRevision":ticket, "args":args})
}

fn request_target_current(scope: &BusinessScope, request: &BusinessRequest) -> bool {
    if global_request(request) { return request.params.get("target") == Some(&Value::Null); }
    match request.params["domain"].as_str() {
        Some("models" | "capabilities" | "tasks" | "git" | "workflows" | "sessions" | "preferences") =>
            scope.target.as_ref().is_some_and(|target| request.params["target"] == target.wire(scope.selection)),
        // Terminal has an independent dock owner and dispatch path.
        _ => false,
    }
}

#[cfg(test)]
mod settings_host_tests {
    use super::*;
    use oneiron_native_dev::business_wire::BusinessPanelState;
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn creation_ui_reply_only_returns_the_request_identity_and_result() {
        let request = json!({"requestId":"r", "projectId":"p", "revision":7, "op":"ui.selection"});
        let reply = creation_ui_reply(42, &request, Ok(json!({"panes":[]})));
        assert_eq!(reply, json!({"domain":"creation", "operation":"ui.reply", "target":null, "intentRevision":42,
            "args":{"requestId":"r", "projectId":"p", "revision":7, "report":{"panes":[]}}}));
        let failed = creation_ui_reply(43, &request, Err("hidden".into()));
        assert_eq!(failed["args"], json!({"requestId":"r", "projectId":"p", "revision":7, "error":"hidden"}));
    }

    #[test]
    fn task_refresh_tracks_runtime_start_and_replacement_without_polling() {
        let mut host = WorkbenchHost::default();
        assert!(!host.task_backend_ready(None));
        assert!(host.task_backend_ready(Some("resumed")));
        assert!(!host.task_backend_ready(Some("resumed")));
        assert!(host.task_backend_ready(Some("replacement")));
        assert!(!host.task_backend_ready(None));
        assert!(host.task_backend_ready(Some("resumed")));
    }

    #[test]
    fn model_page_targets_current_selection_and_provider_page_is_global() {
        let scope = BusinessScope { target: Some(ConversationTarget::new_session("/fixture".into())),
            epoch: 7, selection: 1, active: true };
        let mut state = BusinessPanelState::new("models", Rc::new(Cell::new(0)));
        state.set_scope(scope.clone());
        let request = state.request("snapshot", json!({})).unwrap();
        assert!(request_target_current(&scope, &request));
        assert!(!request_target_current(&BusinessScope { selection: 2, ..scope.clone() }, &request));
        assert!(!request_target_current(&BusinessScope { target: Some(ConversationTarget::new_session("/other".into())), ..scope.clone() }, &request));
        state.rejected(request.ticket);
        state.set_scope(BusinessScope { target: None, ..scope.clone() });
        let global = state.request("snapshot", json!({})).unwrap();
        assert!(request_target_current(&scope, &global));
    }

    #[test]
    fn settings_host_activation_and_poll_keep_presentation_independent_of_focus() {
        let source = include_str!("../glass_window.rs");
        let activation = source.split("cx.observe_window_activation(window,").nth(1).unwrap()
            .split("cx.observe_window_bounds(window,").next().unwrap();
        assert!(activation.contains("set_workbench_input_enabled(false"));
        assert!(!activation.contains("sync_workbench(false"));
        let pump = include_str!("../glass_window/owner_pump.rs");
        assert!(!source.contains("sync_workbench(workbench_visible") && !pump.contains("sync_workbench(workbench_visible"));
        assert!(pump.contains("backend.sync_workbench(workbench_presented, cx)"));
    }
}

impl Workspace {
    pub(crate) fn workbench(&self) -> Option<&Entity<BusinessWorkbench>> { self.workbench.view.as_ref() }

    pub(crate) fn mount_workbench(&mut self, window: &mut Window, cx: &mut App) {
        use gpui::AppContext as _;
        if self.chat.interactive() && self.workbench.view.is_none() {
            let tickets = self.chat.tickets();
            let auth = self.auth_panel.clone();
            self.workbench.view = Some(cx.new(|cx| BusinessWorkbench::new(tickets, auth, window, cx)));
        }
    }

    pub(super) fn admits_verification_slash(&self, route: &str, draft: &super::DraftReceipt, content: &Entity<MainView>,
        window: &mut Window, cx: &mut App,
    ) -> bool {
        let scope = self.workbench_scope(true);
        scope.active && self.workbench().is_some() && self.media_context(content, window, cx).is_some_and(|source| {
            source.selection.route == route && &source.draft == draft
                && scope.selection == source.selection.revision && scope.target.as_ref() == Some(&source.selection.target)
        })
    }


    pub(crate) fn sidebar_task_history(&self, cwd: &str, route: &str) -> Option<(Entity<BusinessWorkbench>, ConversationTarget, String)> {
        if self.rewind_pending() || self.workbench_destination_pending() { return None; }
        let (target, title) = self.chat.row_history_source(cwd, route)?;
        Some((self.workbench()?.clone(), target.clone(), title.to_owned()))
    }

    pub(super) fn workbench_scope_parts(&self, presented: bool) -> (Option<&ConversationTarget>, u64, u64, bool) {
        let owner = self.owner.borrow();
        let epoch = self.chat.epoch();
        // Global Settings can remain available from Bot or a non-Chat dock tab.
        // Selection-bound operations still require the exact admitted Chat target.
        let global_settings = self.workbench.dock_bots.contains(&true) || self.workbench.dock_usage || matches!(self.workbench.destination, Some(Destination::Models | Destination::Providers | Destination::Subagents
            | Destination::General | Destination::Session | Destination::Appearance | Destination::Shortcuts | Destination::About | Destination::Diagnostics
            | Destination::Capabilities | Destination::Security | Destination::Questions | Destination::Notifications | Destination::Plugins | Destination::Usage | Destination::Creation));
        let active = presented && (self.active || global_settings) && owner.state() == OwnerState::Ready
            && owner.mode() == AgentMode::Interactive && owner.connection_epoch() == epoch;
        display_scope(self.chat.workbench_display_selection(), epoch, self.chat.selection_revision(), active)
    }

    pub(crate) fn workbench_scope_matches(&self, scope: Option<&BusinessScope>, presented: bool) -> bool {
        scope.is_some_and(|scope| (scope.target.as_ref(), scope.epoch, scope.selection, scope.active)
            == self.workbench_scope_parts(presented))
    }

    pub(crate) fn workbench_scope(&self, presented: bool) -> BusinessScope {
        let (target, epoch, selection, active) = self.workbench_scope_parts(presented);
        BusinessScope { target: target.cloned(), epoch, selection, active }
    }

    fn creation_scope(&self) -> BusinessScope {
        BusinessScope { target: None, epoch: self.chat.epoch(), selection: 1, active: self.auth_ready() }
    }

    pub(crate) fn set_workbench_destination(&mut self, destination: Option<Destination>, cx: &mut App) {
        let Some(view) = self.workbench().cloned() else { return; };
        // Real category changes retire the old lease. Same-category explicit clicks
        // use refresh_workbench; render synchronization stays read-free.
        if self.workbench.destination != destination {
            self.sync_workbench(false, cx);
            self.workbench.destination = destination;
        }
        view.update(cx, |view, cx| view.set_destination(destination, cx));
    }

    pub(crate) fn sync_workbench_dock(&mut self, git: Option<(bool, bool)>, tasks: bool, usage: bool, bots: [bool; 3], cx: &mut App) {
        self.workbench.dock_usage = usage;
        self.workbench.dock_bots = bots;
        if let Some(view) = self.workbench() {
            view.update(cx, |view, cx| {
                view.set_bot_panes(bots, cx);
                view.set_dock(git, tasks, usage, cx);
            });
        }
    }

    pub(crate) fn refresh_workbench(&mut self, cx: &mut App) {
        if let Some(view) = self.workbench().cloned() {
            view.update(cx, |view, cx| view.refresh_current(cx));
        }
    }

    pub(crate) fn set_workbench_input_enabled(&mut self, enabled: bool, cx: &mut App) {
        if let Some(view) = self.workbench().cloned() {
            view.update(cx, |view, cx| view.set_input_enabled(enabled, cx));
        }
    }

    pub(crate) fn sync_workbench(&mut self, presented: bool, cx: &mut App) {
        if !presented && self.workbench.presented {
            self.retire_workbench_navigation();
            self.retire_recovery_display(cx);
        }
        self.workbench.presented = presented;
        let live = self.chat.slash_mode_backend().filter(|_| self.chat.saved_runtime_active()).map(|(id, _)| id);
        let started = self.workbench.task_backend_ready(live);
        let Some(view) = self.workbench() else { return; };
        for pane in [view.read(cx).memory.clone(), view.read(cx).bot_status.clone()] {
            pane.update(cx, |pane, cx| pane.follow_bot(self.active_bot(), cx));
        }
        let creation = self.creation_scope();
        if view.read(cx).creation_scope() != &creation {
            view.update(cx, |workbench, cx| workbench.set_creation_scope(creation, cx));
        }
        if !self.workbench_scope_matches(Some(view.read(cx).scope()), presented) {
            let scope = self.workbench_scope(presented);
            view.update(cx, |workbench, cx| workbench.set_scope(scope, cx));
        } else if started && presented {
            view.read(cx).tasks().update(cx, |pane, cx| pane.refresh_dock(cx));
        }
        let sessions = self.group_sessions(cx);
        if !sessions.is_empty() {
            view.read(cx).bots.clone().update(cx, |p, cx| p.sync_group_requests(&self.panel, cx));
        }
        self.panel.update(cx, |panel, cx| panel.set_group_sessions(sessions, self.chat.epoch(), cx));
        if view.read(cx).row_history_target(cx).is_some_and(|target| !self.chat.row_history_current(target)) {
            view.update(cx, |workbench, cx| workbench.retire_row_history(cx));
        }
    }

    pub(super) fn group_sessions(&self, cx: &App) -> Vec<crate::sidebar::pending_navigation::PendingScope> {
        if !self.workbench.presented || !self.workbench.dock_bots[0] { return Vec::new(); }
        let Some(view) = self.workbench().map(|view| view.read(cx)) else { return Vec::new(); };
        if !view.scope().active || view.scope().epoch != self.chat.epoch() { return Vec::new(); }
        view.bots.read(cx).group_sessions()
    }

    // Durable recovery remains available for previously staged or unknown drafts.
    pub(super) fn rewind_pending(&self) -> bool { self.workbench.recovery.busy() }


    pub(super) fn preserve_rewind_draft_selection(&self) -> bool { self.workbench.recovery.preserves_draft() }

    pub(super) fn session_request(&self, source: &Selection, operation: &'static str, args: Value) -> Option<BusinessRequest> {
        let ticket = self.workbench_ticket()?;
        Some(BusinessRequest { ticket, method: Method::BusinessRequest, params: json!({
            "domain":"sessions", "operation":operation, "args":args, "intentRevision":ticket,
            "target":source.target.wire(source.revision),
        }) })
    }

    pub(crate) fn workbench_request(&mut self, request: &BusinessRequest, allowed: bool, cx: &mut App) -> bool {
        let Some(view) = self.workbench().cloned() else { return false; };
        let creation = request.params["domain"] == "creation";
        let scope = if creation { self.creation_scope() } else { self.workbench_scope(self.workbench.presented) };
        let pane = view.read(cx);
        let same_scope = (if creation { pane.creation_scope() } else { pane.scope() }) == &scope;
        let target_ok = request_target_current(&scope, request);
        let row_history_ok = request.params["domain"] != "tasks" || request.params["operation"] != "history.read"
            || view.read(cx).row_history_target(cx).is_some_and(|target| self.chat.row_history_current(target)
                && request.params["args"]["historyTarget"] == target.wire(scope.selection));
        if self.workbench.flights.contains(&request.ticket) { return false; }
        // Durable rewind recovery uses its dedicated owner lane.
        let rewind = request.params["domain"] == "sessions" && request.params["operation"].as_str()
            .is_some_and(|op| op == "revert" || op.starts_with("revert."));
        if allowed && !rewind && scope.active && same_scope && target_ok && row_history_ok && request.method == Method::BusinessRequest
            && (creation || !self.rewind_pending() && !self.workbench_destination_pending())
            && pane.accepts(request, cx)
            && self.owner.borrow_mut().request(request.method, request.params.clone(), request.ticket).is_ok()
        {
            self.workbench.flights.insert(request.ticket);
            self.dirty |= self.chat.workbench_request_admitted(request);
            true
        } else {
            view.update(cx, |workbench, cx| workbench.rejected(request.ticket, cx));
            false
        }
    }

    fn workbench_navigation_context(&self, view: &Entity<BusinessWorkbench>, cx: &App) -> (u64, bool) {
        let view = view.read(cx);
        (view.navigation_revision(), self.workbench.presented && view.scope().active && !view.child_surface_open(cx))
    }

    pub(super) fn workbench_navigation_tick(&mut self, content: &Entity<MainView>, window: &mut Window, cx: &mut App) {
        if let Some(view) = self.workbench() {
            let (generation, exposed) = self.workbench_navigation_context(view, cx);
            self.recheck_workbench_navigation(generation, exposed, content, window, cx);
            self.recovery_tick(exposed, window, cx);
        }
    }

    pub(super) fn workbench_owner_event(&mut self, event: &OwnerEvent, content: &Entity<MainView>, window: &mut Window, cx: &mut App) {
        self.sync_workbench(self.workbench.presented, cx);
        if let OwnerEvent::Domain(Incoming::Event { connection_epoch, channel, value, .. }) = event
            && channel == CREATION_PROJECT_CHANGED && let Some(request) = value.get("ui") {
            if *connection_epoch != self.chat.epoch() || !self.auth_ready() { return; }
            // Reply on the connection, independent of editor requests and project refreshes.
            let Some(ticket) = self.workbench_ticket() else { return; };
            let result = match self.workbench() {
                #[cfg(feature = "creation")]
                Some(view) if window.is_visible() => view.update(cx, |view, cx| view.creation_ui(request, window, cx)),
                _ => Err("当前没有可见的创作窗口".into()),
            };
            let _ = self.owner.borrow_mut().request(Method::BusinessRequest, creation_ui_reply(ticket, request, result), ticket);
            return;
        }
        let Some(view) = self.workbench().cloned() else { return; };
        // Startup is independent of the visible settings page and its read queue.
        match event {
            OwnerEvent::Ready { epoch } if *epoch == self.chat.epoch() => {
                if let Some(ticket) = self.workbench_ticket() {
                    let params = json!({"domain":"preferences", "operation":"update.check",
                        "target":null, "args":{}, "intentRevision":ticket});
                    if self.owner.borrow_mut().request(Method::BusinessRequest, params, ticket).is_ok() {
                        self.workbench.startup_check = Some(ticket);
                        view.read(cx).preferences.clone().update(cx, |panel, cx| panel.begin_startup_check(cx));
                    }
                }
            }
            OwnerEvent::Response(response) if response.connection_epoch == self.chat.epoch()
                && self.workbench.startup_check == Some(response.ticket) => {
                self.workbench.startup_check = None;
                let payload = response.result.as_ref().ok().and_then(|v| v.get("payload"));
                self.update_notice = view.read(cx).preferences.clone().update(cx, |panel, cx|
                    panel.finish_startup_check(payload, cx));
                return;
            }
            OwnerEvent::Rejected { ticket } if self.workbench.startup_check == Some(*ticket) => {
                self.workbench.startup_check = None;
                view.read(cx).preferences.clone().update(cx, |panel, cx| panel.finish_startup_check(None, cx));
                return;
            }
            _ => {}
        }
        let (generation, exposed) = self.workbench_navigation_context(&view, cx);
        if let Some(event) = self.workbench_navigation_event(event, generation, exposed, content, window, cx) {
            view.update(cx, |view, cx| view.open_not_admitted(&event, cx));
        }
        self.recovery_owner_event(event, exposed, content, window, cx);
        match event {
            OwnerEvent::Domain(Incoming::Event { connection_epoch, channel, value, .. })
                if *connection_epoch == self.chat.epoch() && channel == "oneiron:bot-channels" =>
            {
                view.read(cx).bots.clone().update(cx, |panel,cx| panel.channel_event(value,cx));
            }
            OwnerEvent::Domain(Incoming::Event { connection_epoch, channel, value, .. })
                if *connection_epoch == self.chat.epoch() && channel == "oneiron:bot-avatar" =>
            {
                view.read(cx).bots.clone().update(cx, |panel, cx| {
                    panel.avatar_event(value);
                    cx.notify();
                });
            }
            OwnerEvent::Domain(Incoming::Event { connection_epoch, channel, value, .. })
                if *connection_epoch == self.chat.epoch() && channel == "oneiron:bot-group" =>
            {
                view.read(cx).bots.clone().update(cx, |panel,cx| panel.group_event(value,cx));
            }
            OwnerEvent::Domain(Incoming::Event { connection_epoch, channel, value, .. })
                if *connection_epoch == self.chat.epoch() && channel == "oneiron:agent-event"
                    && (value["type"] == "agent_settled" || (value["type"] == "tool_execution_end"
                        && matches!(value["toolName"].as_str(), Some("oneiron_task" | "codemode"))))
                    && view.read(cx).scope().target.as_ref().is_some_and(|target|
                        value["_oneironLive"]["cwd"] == target.cwd
                            && value["_oneironLive"]["sessionPath"].as_str() == target.session_path.as_deref()) =>
            {
                view.read(cx).tasks().update(cx, |pane, cx| pane.refresh_dock(cx));
            }
            OwnerEvent::Domain(Incoming::Event { connection_epoch, channel, value, .. })
                if matches!(channel.as_str(), CREATION_PROJECT_CHANGED | CREATION_RENDER_PROGRESS)
                    && *connection_epoch == self.chat.epoch() && view.read(cx).creation_scope().active =>
            {
                if channel == CREATION_RENDER_PROGRESS {
                    view.update(cx, |view, cx| view.creation_progress(value, cx));
                } else if let (Some(id), Some(revision)) = (value["projectId"].as_str(), value["revision"].as_u64()) {
                    view.update(cx, |view, cx| {
                        #[cfg(feature = "creation")]
                        if let Some(canvas) = value["canvasId"].as_str() {
                            view.creation_canvas(id, revision, canvas, cx);
                            return;
                        }
                        view.creation_changed(id, revision, value, cx);
                    });
                }
            }
            OwnerEvent::Domain(Incoming::Event { connection_epoch, channel, value, .. })
                if *connection_epoch == self.chat.epoch() && channel == "oneiron:git-snapshot"
                    && value["snapshot"]["root"].as_str() == view.read(cx).scope().target.as_ref().map(|t| t.cwd.as_str()) =>
            {
                view.read(cx).git().update(cx, |pane, _| pane.display_invalidated(*connection_epoch));
            }
            OwnerEvent::Domain(Incoming::Event { connection_epoch, channel, value, .. })
                if *connection_epoch == self.chat.epoch() && channel == "oneiron:verification-runs" =>
            {
                view.update(cx, |workbench, cx| workbench.verification_runs(*connection_epoch, value, cx));
            }
            OwnerEvent::Response(response) if response.connection_epoch == self.chat.epoch()
                && response.method == Method::BusinessRequest && self.workbench.flights.remove(&response.ticket) =>
            {
                if response.result.as_ref().is_ok_and(|reply| reply["operation"] == "setProviderVisible") {
                    self.models.provider_visibility_changed();
                    view.read(cx).bots.clone().update(cx, |pane, cx| pane.provider_visibility_changed(cx));
                }
                if let Some(notice) = view.read(cx).sessions().read(cx).delete_notice(response.ticket, Some(response)) {
                    self.workbench_notice(notice);
                }
                if let Ok(reply) = &response.result && reply["domain"] == "sessions"
                    && matches!(reply["operation"].as_str(), Some("rename" | "copy" | "fork" | "delete"))
                    && reply["payload"]["phase"] == "accepted" {
                    let deleted = reply["operation"] == "delete";
                    if deleted {
                        let target = &reply["target"];
                        self.chat.retire_deleted_row(target);
                        if let (Some(cwd), Some(path)) = (target["cwd"].as_str(), target["sessionPath"].as_str()) {
                            self.favorites.set(&mut self.owner.borrow_mut(), &self.chat.tickets(), cwd, path, false);
                        }
                        self.dirty = true;
                    }
                    if let Some(cwd) = reply["target"]["cwd"].as_str()
                        && (!deleted || !self.take_after_delete(reply, content, window, cx)) {
                        self.chat.refresh_session_files(cwd);
                    }
                }
                view.update(cx, |workbench, cx| workbench.receive(response, cx));
            }
            OwnerEvent::Rejected { ticket } if self.workbench.flights.remove(ticket) => {
                if let Some(notice) = view.read(cx).sessions().read(cx).delete_notice(*ticket, None) {
                    self.workbench_notice(notice);
                }
                view.update(cx, |workbench, cx| workbench.rejected(*ticket, cx));
            }
            OwnerEvent::Closed { epoch } if *epoch == self.chat.epoch() => {
                self.workbench.startup_check = None;
                self.workbench.flights.clear();
                view.update(cx, |workbench, cx| workbench.owner_closed(*epoch, cx));
            }
            _ => {}
        }
    }


    pub(crate) fn workbench_mode_changed(&mut self, _: &ModeChanged, _: bool, _: &mut App) {
        // Display-only event. BackendChat handles settlement from the owner stream,
        // including when Capabilities has retired this receipt's display scope.
    }

    pub(crate) fn open_slash_trust(&mut self) {
        if !self.active || !self.auth_ready() { return; }
        // Use the existing chat controls; the slash route never approves trust.
        self.notice = Some(match self.chat.trust_status() {
            super::TrustStatus::Trusted => crate::i18n::tr("当前目录已获得信任。"),
            super::TrustStatus::Untrusted => crate::i18n::tr("当前目录尚未获得信任；请在对话操作区核对目录后确认。"),
            _ => crate::i18n::tr("当前目录信任状态待核验；可在对话操作区显式重读。"),
        });
        self.dirty = true;
    }

    pub(super) fn auth_provider_hint(&self) -> Option<&str> { self.workbench.auth_provider_hint.as_deref() }
    pub(super) fn clear_auth_provider_hint(&mut self) { self.workbench.auth_provider_hint = None; }

    pub(crate) fn open_slash_auth(&mut self, provider: Option<&str>, cx: &mut App) {
        if !self.auth_surface || !self.auth_ready() { return; }
        self.retire_auth_display(cx);
        self.auth_notice = if !self.auth.visible() && self.auth.open().is_err() {
            Some(crate::i18n::tr("暂时无法打开提供商登录管理。"))
        } else { None };
        // A provider argument is advisory; this route never calls login.
        self.workbench.auth_provider_hint = provider.map(str::to_owned);
        self.dirty = true;
    }
}
