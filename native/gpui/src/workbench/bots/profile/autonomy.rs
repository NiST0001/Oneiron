//! Spontaneous thoughts, proactive speech and scheduled activity.
use super::*;

impl BotPanel {
    fn wake_edit(&mut self, edit: Value) {
        for path in ["/wakeup/edit/seconds", "/wakeup/edit/intent"] {
            self.fields.remove(path);
            self.edited_fields.remove(path);
        }
        if edit.is_null() {
            self.form["wakeup"].as_object_mut().unwrap().remove("edit");
        } else {
            self.form["wakeup"]["edit"] = edit;
        }
    }

    pub(super) fn wake_card(&mut self, cognitive: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use crate::i18n::tr;
        let enabled = self.form["wakeup"]["enabled"] == true;
        let mut card = style::settings_card(tr("自发思维"), "", self.palette, cx);
        let settings = &self.form["settings"];
        let memory = cognitive && settings["mind"]["memory"] == true;
        let reflect = memory && settings["reflection"].is_string();
        if memory {
            let proactive = settings["reflection"] == "proactive";
            let mut actions = style::actions().child(self.choice("thought-master", tr("启用自发思维"), reflect || enabled, window, cx, Self::toggle_thoughts));
            if reflect || enabled {
                actions = actions.child(self.choice("reflection", tr("随机回忆与联想"), reflect, window, cx, Self::toggle_reflection));
            }
            if reflect {
                actions = actions.child(self.choice("proactive", tr("允许主动发言"), proactive, window, cx, Self::toggle_proactive));
            }
            card = card.child(actions);
            if reflect {
                card = card.child(self.fold_button("thought-options", tr("自发思维设置"), window, cx));
                if self.showing("thought-options") {
                    let options = div().flex().flex_col().gap_2()
                        .child(pair(
                            self.field("/settings/thoughts/minMinutes", tr("随机思考最短间隔（分钟）"), false, window, cx),
                            self.field("/settings/thoughts/maxMinutes", tr("随机思考最长间隔（分钟）"), false, window, cx)))
                        .child(style::settings_hint(tr("两个间隔填相同的值，即可按固定间隔思考。"), self.palette))
                        .child(pair(
                            self.field("/settings/reflectionSeedCount", tr("每次抽取的起点记忆条数"), false, window, cx),
                            self.field("/settings/reflectionFanout", tr("联想广度"), false, window, cx)))
                        .child(pair(
                            self.field("/settings/thoughts/randomness", tr("随机程度（0–100）"), false, window, cx),
                            self.field("/settings/thoughts/depth", tr("联想深度"), false, window, cx)))
                        .child(style::settings_hint(tr("联想广度决定每个起点每层最多想起几条记忆，深度决定最多联想几层。任一项为 0 时只回忆起点。"), self.palette))
                        .child(pair(
                            self.field("/settings/thoughts/moodSwing", tr("情绪波动（0–100）"), false, window, cx),
                            self.field("/settings/thoughts/initiative", tr("主动性（0–100）"), false, window, cx)))
                        .child(style::settings_hint(tr("主动性影响发言和安排活动的机会。允许主动发言且已开启自主活动时，念头可转为唤醒计划。"), self.palette));
                    card = card.child(self.reveal("thought-options", options, window, cx));
                }
            }
        }
        if !memory || reflect || enabled {
            card = card.child(style::actions().child(self.choice("wake-enable", tr("允许自主活动"), enabled, window, cx,
                move |p| p.form["wakeup"]["enabled"] = json!(!enabled))))
                .child(style::settings_hint(tr("可自行唤醒、调用已授权工具、发送私聊和群消息，可能持续产生费用。开启时若无计划，约 1 分钟后唤醒一次，之后按计划执行。"), self.palette));
        }
        if enabled {
            if let Some(at) = self.form["wakeup"]["next"]["at"].as_f64() {
                card = card.child(style::settings_row(tr("下次唤醒"), &oneiron_native_dev::conversation_time::absolute(at), self.palette));
            }
            card = card.child(pair(
                self.field("/wakeup/quietStart", tr("免打扰开始（HH:MM，可留空）"), false, window, cx),
                self.field("/wakeup/quietEnd", tr("免打扰结束（HH:MM，可留空）"), false, window, cx)));
        }
        let edit = &self.form["wakeup"]["edit"];
        if edit.is_null() && enabled && self.form["botId"].is_string() {
            card = card.child(style::actions().child(self.action("wake-add", tr("添加唤醒计划"), window, cx,
                |p, _| p.wake_edit(json!({"operation":"schedule","seconds":"","intent":""})))));
        }
        for (i, plan) in rows(&self.form["wakeup"]["plans"]).iter().enumerate() {
            let at = oneiron_native_dev::conversation_time::absolute(plan["at"].as_f64().unwrap_or_default());
            let mut row = style::settings_row(&at, "", self.palette).child(div().w_full().min_w_0().child(label(&plan["intent"]).to_owned()));
            if let Some(progress) = plan["progress"].as_str() {
                row = row.child(style::settings_row(tr("进度"), progress, self.palette));
            }
            if plan["interrupted"] == true {
                row = row.child(tr("上次执行未确认完成，请核对结果后重新安排或取消。"));
            }
            if edit.is_null() {
                let update = json!({"operation":"update","id":plan["id"],"intent":plan["intent"],"seconds":"","resume":plan["interrupted"] == true});
                let cancel = json!({"operation":"cancel","id":plan["id"]});
                row = row.child(style::actions()
                    .child(self.action(("wake-update", i), tr("修改"), window, cx, move |p,_| p.wake_edit(update.clone())))
                    .child(self.action(("wake-cancel", i), tr("取消计划"), window, cx, move |p,_| p.wake_edit(cancel.clone()))));
            } else if edit["id"] == plan["id"] && edit["operation"] == "cancel" {
                row = row.child(tr("保存后取消此计划"));
            }
            card = card.child(row);
        }
        if edit.is_object() {
            if edit["operation"] != "cancel" {
                let title = if edit["operation"] == "update" && edit["resume"] != true { tr("延后秒数（从保存起算，留空保留原时间）") } else { tr("多少秒后唤醒") };
                card = card.child(self.field("/wakeup/edit/seconds", title, false, window, cx))
                    .child(self.field("/wakeup/edit/intent", tr("唤醒意图"), true, window, cx));
            }
            card = card.child(style::actions().child(self.action("wake-reset", tr("放弃计划修改"), window, cx,
                |p,_| p.wake_edit(Value::Null))));
        }
        card
    }

    fn toggle_thoughts(&mut self) {
        if self.form["wakeup"]["enabled"] == true || self.form["settings"]["reflection"].is_string() {
            self.form["wakeup"]["enabled"] = json!(false);
            if self.form["settings"]["reflection"].is_string() { self.toggle_reflection(); }
        } else {
            self.toggle_reflection();
        }
    }

    fn toggle_reflection(&mut self) {
        let settings = &mut self.form["settings"];
        if settings["reflection"].is_string() {
            settings.as_object_mut().unwrap().remove("reflection");
        } else { settings["reflection"] = json!("quiet"); }
    }

    fn toggle_proactive(&mut self) {
        let settings = &mut self.form["settings"];
        settings["reflection"] = json!(if settings["reflection"] == "proactive" { "quiet" } else { "proactive" });
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn spontaneous_thought_and_proactive_save_independently() {
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let panel = cx.new(|_| {
            let mut panel = BotPanel::new(Rc::new(Cell::new(0)), false);
            panel.wire.set_scope(BusinessScope { epoch: 1, target: None, selection: 1, active: true });
            panel.show(Page::Profile, json!({"botId":"bot", "settings":{"mode":"cognition", "mind":{"memory":true}, "reflection":"quiet",
                "reflectionSeedCount":1, "reflectionFanout":3,
                "thoughts":{"randomness":65,"depth":3,"moodSwing":25,"initiative":50}}}));
            for key in ["bot-wake", "thought-options"] {
                panel.agent_folds.insert(key.into(), oneiron_ui::animation::Disclosure::new(true));
            }
            panel
        });
        let window = cx.open_window_sync(Default::default(), |window, cx|
            cx.new(|cx| gpui_base::Root::new(panel.clone(), window, cx))).unwrap();
        gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            panel.update(cx, |p,cx| {
                let min = "/settings/thoughts/minMinutes";
                let max = "/settings/thoughts/maxMinutes";
                assert_eq!(p.fields[min].value(cx), "10");
                assert_eq!(p.fields[max].value(cx), "90");
                for (path, value) in [(min, "0"), (min, "1.5"), (min, "91"), (max, "35792")] {
                    let Field::Line(input) = &p.fields[path] else { unreachable!() };
                    input.update(cx, |input,cx| input.set_value(value, window, cx));
                    p.submit(cx);
                    assert!(p.error.take().is_some());
                }
                let Field::Line(input) = &p.fields[max] else { unreachable!() };
                input.update(cx, |input,cx| input.set_value("91", window, cx));
                let Field::Line(input) = &p.fields["/settings/thoughts/initiative"] else { unreachable!() };
                input.update(cx, |input,cx| input.set_value("0", window, cx));
                p.form["wakeup"]["enabled"] = json!(true);
                p.toggle_thoughts();
                assert_eq!(p.form["wakeup"]["enabled"], false);
            });
        }).unwrap();
        let sent = Rc::new(Cell::new(None));
        let sink = sent.clone();
        let sub = cx.subscribe(&panel, move |_, req: &BusinessRequest, _| sink.set(Some(req.clone())));
        cx.to_async().spawn(async move |cx| {
            let _sub = sub;
            for mode in [None, Some("quiet"), Some("proactive"), None] {
                cx.update(|cx| panel.update(cx, |p, cx| {
                    p.submit(cx);
                }));
                let req = sent.take().unwrap();
                assert_eq!(req.params["operation"], "save");
                let settings = &req.params["args"]["draft"]["settings"];
                assert_eq!(settings["mode"], "cognition");
                assert_eq!(settings.get("reflection").cloned(), mode.map(|name| json!(name)));
                assert_eq!(settings["thoughts"], json!({"minMinutes":91,"maxMinutes":91,"randomness":65,"depth":3,"moodSwing":25,"initiative":0}));
                cx.update(|cx| panel.update(cx, |p, _| {
                    p.wire.rejected(req.ticket);
                    if mode == Some("quiet") { p.toggle_proactive(); } else { p.toggle_thoughts(); }
                }));
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
