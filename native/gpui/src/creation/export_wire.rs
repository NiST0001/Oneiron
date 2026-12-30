//! Export snapshots may outlive the edit that produced them. Only their status is displayed.
use super::*;
use oneiron_native_dev::business_wire::BusinessReply;

impl CreationPanel {
    pub(super) fn send_export(&mut self, operation: &str, args: Value, cx: &mut Context<Self>) {
        if self.export_wire.busy() || self.activity.exporting(cx) {
            self.notice = Some(crate::tr_format!("导出或代理生成正在运行，请稍后再试。", "An export or proxy build is running. Try again later."));
            cx.notify();
            return;
        }
        // Split panes inherit the main wire's scope at creation.
        self.export_wire.set_scope(self.wire.scope().clone());
        if let Some(request) = self.export_wire.request(operation, args) {
            self.start_activity(&request, cx);
            cx.emit(request);
            cx.notify();
        }
    }

    pub(super) fn finish_export(&mut self, ticket: u64, reply: BusinessReply, params: Value, cx: &mut Context<Self>) {
        let message = if !reply.current || params["args"]["projectId"] != self.data["project"]["id"] {
            None
        } else if reply.error {
            Some(crate::i18n::tr("创作操作失败，请刷新后再试").to_owned())
        } else if reply.operation == "proxies.build" && reply.payload["proxies"].is_object() {
            let proxies = &reply.payload["proxies"];
            if proxies["revision"] == self.data["project"]["revision"] {
                self.data["proxies"] = proxies.clone();
            }
            self.data["playback"] = Value::Null;
            Some(crate::tr_format!("代理生成完成", "Proxy build complete"))
        } else {
            reply.payload["error"].as_str().or_else(|| reply.payload["notice"].as_str()).map(str::to_owned)
        };
        self.activity.finish_export(ticket, message, cx);
        cx.notify();
    }
}

#[cfg(test)]
#[test]
fn export_settles_without_replacing_edits_or_following_a_reopened_project() {
    use std::cell::RefCell;
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let panel = cx.new(|_| CreationPanel::new(Default::default()));
        let requests = Rc::new(RefCell::new(Vec::new()));
        let sink = requests.clone();
        let _sub = cx.subscribe(&panel, move |_, request: &BusinessRequest, _| sink.borrow_mut().push(request.clone()));
        let response = |request: &BusinessRequest| Response {
            connection_epoch: 1, ticket: request.ticket, id: request.ticket, method: request.method,
            result: Ok(json!({"payload":{"project":{"id":"a","revision":1},"notice":"done"}})),
        };
        panel.update(cx, |p, cx| {
            p.bind(BusinessScope { target: None, epoch: 1, selection: 1, active: true }, cx);
            p.enabled = true;
            p.data = json!({"project":{"id":"a","revision":1}});
            p.sync_jobs(&p.data["project"], cx);
            p.send("render", json!({}), cx);
            assert!(p.ready());
            p.send("render.batch", json!({}), cx);
            assert!(p.notice.is_some());
            p.send("timeline.edit", json!({}), cx);
        });
        let issued = requests.take();
        assert_eq!(issued.len(), 2);
        panel.update(cx, |p, cx| {
            assert!(p.can_dispatch(&issued[0]));
            p.data["project"]["revision"] = json!(2);
            p.sync_jobs(&p.data["project"], cx);
            p.error = Some("edit error".into());
            assert!(!p.receive(&response(&issued[0]), cx));
            assert!(p.can_dispatch(&issued[1]));
            assert_eq!(p.error.as_deref(), Some("edit error"));
            assert_eq!(p.data["project"]["revision"], 2);
            assert_eq!(p.activity.take_export_notice(cx).as_deref(), Some("done"));
            p.rejected(issued[1].ticket, cx);
            p.send("render.batch", json!({}), cx);
        });
        let batch = requests.take().pop().unwrap();
        panel.update(cx, |p, cx| {
            p.sync_jobs(&json!({"id":"b","revision":1}), cx);
            p.sync_jobs(&p.data["project"], cx);
            assert!(p.activity.exporting(cx));
            assert!(!p.receive(&response(&batch), cx));
            assert!(!p.activity.exporting(cx));
            assert!(p.activity.take_export_notice(cx).is_none());
        });
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}
