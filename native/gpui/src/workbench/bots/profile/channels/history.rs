use super::*;
use oneiron_native_dev::conversation_time::absolute;

impl BotPanel {
    fn export_channel(&self, key: &str, row: &Value, window: &mut Window, cx: &mut Context<Self>) -> style::Projected<Button> {
        let args = self.channel_args(row);
        let enabled = self.ready() && cx.has_global::<WindowPicker>();
        style::action(format!("export-{key}"), tr("导出记录…"), enabled, self.wire.scope().epoch, self.palette, window, cx)
            .on_click(cx.listener(move |panel, event, window, cx| {
                if !panel.ready() || !crate::controls::primary_activation(event) { return; }
                let Some(Field::Line(name)) = panel.fields.get("/name") else { return };
                let owner = name.entity_id();
                let mut args = args.clone();
                file_picker::choose(Mode::Directory, window, cx, move |panel, _, outcome, _, cx| {
                    if !panel.ready() || !matches!(panel.fields.get("/name"), Some(Field::Line(name)) if name.entity_id() == owner) { return; }
                    match outcome {
                        PickerOutcome::Selected(paths) => match file_picker::chosen_path(&paths) {
                            Ok(path) => {
                                args["directory"] = json!(path);
                                panel.send("channel.export", args, cx);
                            }
                            Err(message) => panel.error = Some(message.into()),
                        },
                        PickerOutcome::Unknown(message) => panel.error = Some(message),
                        PickerOutcome::Cancelled => return,
                    }
                    cx.notify();
                });
            }))
    }

    pub(super) fn channel_history(&self, key: &str, row: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut panel = div().flex().flex_col().gap_2();
        let mut actions = style::actions().child(self.export_channel(key, row, window, cx));
        let id = key.to_owned();
        if self.channels.clear.as_deref() == Some(key) {
            let args = self.channel_args(row);
            panel = panel.child(tr("将清除该账号的历史、待恢复消息和用量记录，保留正在处理的消息。"));
            actions = actions.child(self.action(format!("confirm-{key}"), tr("确认清除"), window, cx,
                move |p,cx| p.send("channel.clear", args.clone(), cx)))
                .child(self.action(format!("cancel-{key}"), tr("取消"), window, cx, |p,_| p.channels.clear = None));
        } else {
            actions = actions.child(self.action(format!("clear-{key}"), tr("清除历史…"), window, cx,
                move |p,_| p.channels.clear = Some(id.clone())));
        }
        panel = panel.child(actions).child(tr("导出包含消息原文、回复和用量，请选择本机目录。"));
        for event in rows(&row["pending"]) {
            let time = absolute(event["time"].as_f64().unwrap_or_default());
            let sender = peer_label(row, "user", label(&event["sender"]));
            let mut args = self.channel_args(row);
            args["seq"] = event["seq"].clone();
            let mut line = style::actions().items_center().child(format!("{time} · {sender}"));
            if row["state"] == "online" {
                line = line.child(self.action(format!("{key}-retry-{}", event["seq"]), tr("重试未派发消息"), window, cx,
                    move |p,cx| p.send("channel.retry", args.clone(), cx)));
            } else { line = line.child(tr("请先连接机器人")); }
            panel = panel.child(line);
        }
        for event in rows(&row["activity"]) {
            let state = tr(match label(&event["state"]) {
                "queued" => "已排队", "busy" => "等待智能体空闲", "running" => "正在回复", "sending" => "正在发送",
                "observed" => "已记录", "merged" => "已合并",
                "outbound" => "主动发送", "notice" => "通知",
                "sent" | "ignored" | "more" | "blocked" | "expired" | "failed" => super::super::super::status::delivery_label(event),
                "cancelled" => "已取消", "interrupted" => "已中断", "pending" => continue, _ => "失败",
            });
            let time = absolute(event["time"].as_f64().unwrap_or_default());
            let sender = peer_label(row, "user", label(&event["sender"]));
            let room = if event["kind"] == "group" { peer_label(row, "group", label(&event["room"])) } else { tr("私聊").to_owned() };
            let detail = if event["state"] == "ignored" || event["detail"] == "agent" { "" } else { label(&event["detail"]) };
            let mut line = format!("{time} · {room} · {sender} · {state} {detail}");
            if let Some(tokens) = event["tokens"].as_u64() { line.push_str(&format!(" · {tokens} Token")); }
            if let Some(cost) = event["cost"].as_f64() {
                line.push_str(&format!(" · ${cost}"));
                if event["partial"] == 1 { line.push_str(tr("已知部分")); }
            }
            panel = panel.child(line);
        }
        panel
    }
}
