use super::*;
use gpui::{AnyWindowHandle, WindowOptions};
use oneiron_native_dev::agent_wire::AgentMethod;

#[test]
fn group_editor_chat_and_mode_share_the_room_but_not_the_private_draft() {
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let glass = |_, _| div().absolute().inset_0().into_any_element();
        cx.set_global(style::PanelGlass {
            regular: glass, selection: glass, picker: |_, _, _| None, menu: |_, _, _| None, menu_item: |_, _| unreachable!(),
        });
        let tickets = Rc::new(Cell::new(0));
        let panel = cx.new(|_| BotPanel::new(tickets.clone(), false));
        let window = cx.open_window(WindowOptions::default(), |window,cx|
            cx.new(|cx| gpui_base::Root::new(panel.clone(),window,cx))).unwrap();
        let window = AnyWindowHandle::from(window);
        let respond = |payload: Value, cx: &mut gpui::App| panel.update(cx, |p,cx| {
            let ticket = tickets.get();
            p.receive(&Response { connection_epoch:1, ticket, id:ticket, method:AgentMethod::BusinessRequest,
                result: Ok(json!({"payload":payload})) },cx);
        });
        let draw = |cx: &mut gpui::App| window.update(cx, |_,window,cx| {
            window.refresh(); window.draw(cx).clear(cx);
        }).unwrap();
        let members = json!([{"botId":"a","name":"甲","status":"active","duty":"主持"},
            {"botId":"b","name":"乙","status":"active","duty":"审核"}]);
        let mut group = json!({"members":members,"id":"room","mode":"free","host":"a","name":"编辑部","announcement":"第一章"});
        panel.update(cx, |p,cx| p.set_scope(BusinessScope { epoch:1, selection:1, target:None, active:true },cx));
        respond(json!({"items":members,"groups":[group],"draft":{}}),cx);
        panel.update(cx, |p,cx| p.edit_group(group.clone(),cx));
        draw(cx);
        panel.update(cx, |p,cx| {
            assert_eq!(p.rooms.duties["b"].read(cx).value().as_ref(),"审核");
            p.remove_member("a");
            assert_eq!(p.form["host"], "b");
            p.remove_member("b");
            assert_eq!(p.form["host"], "");
            assert_eq!(p.form["members"], json!([]));
            p.send("group.read",json!({"groupId":"room"}),cx);
        });
        let empty = json!({"members":[],"id":"room","mode":"host","host":"","name":"编辑部","announcement":""});
        respond(json!({"group":empty,"messages":[{"seq":1,"text":"初稿"}]}),cx);
        draw(cx);
        panel.update(cx, |p,cx| p.send("group.save",json!({"group":group}),cx));
        respond(json!({"group":group,"messages":[{"seq":1,"text":"初稿"}]}),cx);
        draw(cx);
        window.update(cx, |_,window,cx| panel.update(cx, |p,cx| {
            let draft = &p.rooms.drafts["room"];
            input::insert_mention(draft,"乙",window,cx);
            p.send_group_text(window,cx);
            assert_eq!(p.wire.pending_args("group.send").unwrap()["text"],"@乙 ");
        })).unwrap();
        respond(json!({"group":group,"after":1,"messages":[{"seq":2,"text":"@乙"}],"speaker":"b","runningMode":"free"}),cx);
        draw(cx);
        panel.update(cx, |p,cx| {
            assert!(p.rooms.drafts["room"].read(cx).value().is_empty());
            let mut args = p.group_args();
            args["mode"] = json!("host");
            p.send("group.mode",args,cx);
        });
        group["mode"] = json!("host");
        respond(json!({"group":group,"after":2,"messages":[],"speaker":"b","runningMode":"free"}),cx);
        draw(cx);
        let p = panel.read(cx);
        assert_eq!(p.rooms.messages.len(),2);
        assert_eq!(p.rooms.current["mode"],"host");
        assert_eq!(p.rooms.running_mode,"free");
        assert!(p.chat_name("a").is_none());
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}
