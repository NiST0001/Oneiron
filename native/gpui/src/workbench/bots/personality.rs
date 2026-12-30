use super::*;
use gpui::{PathBuilder, canvas, point, relative, rgb};
use oneiron_native_dev::conversation_time::absolute;

const KINDS: [(&str, &str); 6] = [
    ("growth", "性格"), ("values", "价值观"), ("relationship", "关系"),
    ("awareness", "自我认知"), ("preference", "用户偏好"), ("strategy", "工作经验"),
];

fn radar(growth: &Value, palette: NativePalette) -> Div {
    let scores = KINDS.map(|(key, _)| growth[key].as_f64().unwrap_or_default() as f32);
    radar_chart(KINDS.map(|(_, name)| name), scores, palette)
}

pub(super) fn radar_chart<const N: usize>(names: [&str; N], scores: [f32; N], palette: NativePalette) -> Div {
    let axis = |i: usize| (i as f32 * std::f32::consts::TAU / N as f32).sin_cos();
    let chart = canvas(|_, _, _| (), move |bounds, _, window, _| {
        let at = |i: usize, r: f32| {
            let (sin, cos) = axis(i);
            point(bounds.center().x + bounds.size.width * (0.5 * r * sin),
                bounds.center().y - bounds.size.height * (0.5 * r * cos))
        };
        for layer in 0..3 {
            let mut line = PathBuilder::stroke(px(if layer == 2 { 2.5 } else { 1. }));
            let radius = |i| match layer { 0 => 0.5, 1 => 1., _ => scores[i] };
            line.move_to(at(0, radius(0)));
            for i in 1..=N { line.line_to(at(i, radius(i % N))); }
            if layer == 0 {
                for i in 0..N { line.move_to(at(i, 0.)); line.line_to(at(i, 1.)); }
            }
            let mut color = rgb(palette.selection_ink());
            if layer != 2 { color.a = 0.35; }
            if let Ok(path) = line.build() { window.paint_path(path, color); }
        }
    }).absolute().inset_0().size_full();
    let mut plot = div().relative().w(relative(0.56)).max_w(px(300.)).aspect_square().min_h(px(200.))
        .flex_none().child(chart);
    for (i, name) in names.into_iter().enumerate() {
        let (sin, cos) = axis(i);
        let (x, y) = (0.5 + sin * 0.5, 0.5 - cos * 0.5);
        let label = div().absolute().flex().flex_col().text_size(px(17.)).line_height(px(21.))
            .child(crate::i18n::tr(name).to_owned())
            .child(div().text_color(rgb(palette.selection_ink())).child(format!("{:.0}%", scores[i] * 100.)));
        // The two lowest spokes of the seven-axis chart share the bottom margin.
        let label = if cos.abs() > 0.88 {
            let width = if sin.abs() > 0.1 { sin.abs() } else { 0.9 };
            label.w(relative(width)).left(relative(x - width * 0.5)).text_center()
                .when(cos > 0., |d| d.bottom(relative(1. - y)).pb_2())
                .when(cos < 0., |d| d.top(relative(y)).pt_2())
        } else {
            label.w(relative(0.39)).top(relative(y)).mt(px(-42.)).h(px(84.)).justify_center()
                .when(sin > 0., |d| d.left(relative(x)).pl_2())
                .when(sin < 0., |d| d.right(relative(1. - x)).pr_2().text_right())
        };
        plot = plot.child(label);
    }
    div().w_full().flex().flex_col().items_center().py(px(54.)).child(plot)
}

impl BotPanel {
    pub(super) fn mind_page(&mut self, filter: &str, cx: &mut Context<Self>) {
        let since = self.form["page"]["since"].as_u64().unwrap_or(0);
        self.status_view(json!({"page":{"filter":filter,"since":since}}), cx);
    }

    fn begin_change(&mut self, edit: &str, item: &Value) {
        self.fields.clear();
        self.form["change"] = json!({"edit":edit, "id":item["id"], "name":item["name"], "summary":item["summary"],
            "value":item["value"], "revision":self.facts["personality"]["revision"]});
    }

    fn apply_change(&mut self, cx: &mut Context<Self>) {
        let mut change = self.form["change"].clone();
        if let Some(Field::Body(s)) = self.fields.get("/change/summary") {
            change["summary"] = json!(s.read(cx).value().to_string());
        }
        if let Some(Field::Line(s)) = self.fields.get("/change/value") {
            let Ok(value) = s.read(cx).value().trim().parse::<f64>() else { self.error = Some(crate::i18n::tr("请填写 -1 到 1 的数字").into()); return; };
            if !(-1.0..=1.0).contains(&value) { self.error = Some(crate::i18n::tr("倾向范围为 -1 到 1").into()); return; }
            change["value"] = json!(value);
        }
        self.send("mind.edit", json!({"botId":self.selected["botId"], "change":change,"page":self.form["page"]}), cx);
    }

    pub(super) fn personality_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
        let mut body = style::settings_page(palette).child(style::settings_header(label(&self.selected["name"]), crate::i18n::tr("人格与成长"), palette)
            .child(self.action("mind-back", crate::i18n::tr("返回状态"), window, cx, |p,cx| {
                p.status_view(Value::Null, cx);
            })));
        let edit = label(&self.form["change"]["edit"]);
        if !edit.is_empty() {
            let title = match edit { "clear" => crate::i18n::tr("重置全部学习成果"), "update" => crate::i18n::tr("修改特征"), "lock" => crate::i18n::tr("切换锁定"), _ => crate::i18n::tr("重置特征") };
            let mut card = style::settings_card(title, label(&self.form["change"]["name"]), palette, cx);
            if edit == "update" {
                card = card.child(self.field("/change/summary", crate::i18n::tr("描述"), true, window, cx))
                    .child(self.field("/change/value", crate::i18n::tr("倾向 · 左 -1 至右 1"), false, window, cx));
            } else if edit == "lock" {
                card = card.child(crate::i18n::tr("锁定后暂停自动变化，解锁后从当前值继续学习。"));
            } else {
                card = card.child(crate::i18n::tr("将移除所选学习结果。保留成长历史、初始设定、对话与记忆。后续反思可从已有记忆重新学习。"));
            }
            return body.child(card.child(style::actions()
                .child(self.action("mind-confirm", crate::i18n::tr("确认"), window, cx, Self::apply_change))
                .child(self.action("mind-cancel", crate::i18n::tr("取消"), window, cx, |p,_| { p.fields.clear(); p.form["change"] = Value::Null; }))));
        }
        let data = &self.facts["personality"];
        let items = rows(&data["traits"]);
        let mut summary = style::settings_card(crate::i18n::tr("心智概览"), crate::i18n::tr("特征来自反思推断或手动调整。"), palette, cx);
        if self.facts["reflecting"] != true { summary = summary.child(crate::i18n::tr("空闲学习已暂停")); }
        if let Some(persona) = self.facts["persona"].as_str().filter(|s| !s.is_empty()) {
            summary = summary.child(crate::tr_format!("初始人格：{persona}", "Initial personality: {persona}"));
        }
        if !items.is_empty() {
            summary = summary.child(radar(&data["growthScores"], palette)).child(style::actions().child(self.action("mind-clear", crate::i18n::tr("重置全部…"), window, cx,
                |p,_| p.begin_change("clear", &Value::Null))));
        } else { summary = summary.child(crate::i18n::tr("暂无学习记录")); }
        body = body.child(summary);
        let filter = label(&self.form["page"]["filter"]);
        for (i, t) in items.iter().enumerate() {
            if !filter.is_empty() && t["id"] != filter { continue; }
            let kind = label(&t["kind"]);
            let category = KINDS.iter().find(|x| x.0 == kind).map_or("", |x| crate::i18n::tr(x.1));
            let title = format!("{category} · {} {}{}", label(&t["name"]), label(&t["context"]),
                if self.facts["mind"][kind] == true { "" } else { crate::i18n::tr(" · 已暂停") });
            let number = |key: &str| t[key].as_f64().unwrap_or_default();
            let mut actions = style::actions();
            let lock = if t["locked"] == true { crate::i18n::tr("解锁") } else { crate::i18n::tr("锁定") };
            for (op, title) in [("update", crate::i18n::tr("编辑")), ("lock", lock), ("reset", crate::i18n::tr("重置…"))] {
                let item = t.clone();
                actions = actions.child(self.action((op, i), title, window, cx, move |p,_| {
                    p.begin_change(op, &item); p.scroll.set_offset(Default::default());
                }));
            }
            let id = label(&t["id"]).to_owned();
            body = body.child(style::settings_card(&title, "", palette, cx).child(label(&t["summary"]).to_owned())
                .child(crate::tr_format!("{}  {:+.2}  {} · 置信度 {:.0}% · 稳定性 {:.0}%", "{}  {:+.2}  {} · Confidence {:.0}% · Stability {:.0}%", label(&t["left"]), number("value"), label(&t["right"]),
                    number("confidence") * 100., number("stability") * 100.))
                .child(actions.child(self.action(("trace",i), crate::i18n::tr("查看依据"), window, cx, move |p,cx| p.mind_page(&id, cx)))));
        }
        let mut nav = style::actions();
        let recent = self.form["page"]["since"].as_u64().unwrap_or(0) > 0;
        let key = filter.to_owned();
        nav = nav.child(self.action("mind-period", if recent { crate::i18n::tr("全部时间") } else { crate::i18n::tr("最近 30 天") }, window, cx, move |p,cx| {
            let since = if recent { 0 } else { p.facts["now"].as_u64().unwrap_or(0).saturating_sub(30 * 86400000) };
            p.form["page"]["since"] = json!(since);
            p.mind_page(&key, cx);
        }));
        if !filter.is_empty() { nav = nav.child(self.action("mind-all", crate::i18n::tr("全部特征"), window, cx, |p,cx| p.mind_page("",cx))); }
        body = body.child(style::settings_card(crate::i18n::tr("成长时间线"), "", palette, cx).child(nav));
        for entry in rows(&data["history"]) {
            let before = &entry["before"];
            let after = &entry["after"];
            let item = if after.is_object() { after } else { before };
            let title = format!("{} · {}", absolute(entry["at"].as_f64().unwrap_or_default()), label(&item["name"]));
            let mut card = style::settings_card(&title, "", palette, cx).child(label(&entry["reason"]).to_owned());
            for (side, t) in [(crate::i18n::tr("前"), before), (crate::i18n::tr("后"), after)] {
                if let Some(v) = t["value"].as_f64() { card = card.child(format!("{side} {v:+.2} · {}", label(&t["summary"]))); }
            }
            for source in rows(&entry["sources"]) {
                card = card.child(style::settings_hint(&crate::tr_format!("记忆快照 {}@{} · {}", "Memory snapshot {}@{} · {}", label(&source["id"]), source["revision"], label(&source["content"])), palette));
            }
            body = body.child(card);
        }
        body
    }
}
