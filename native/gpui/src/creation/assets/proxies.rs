use super::*;

impl CreationPanel {
    pub(in crate::creation) fn proxy_controls(&mut self, ids: &[String], window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let project = &self.data["project"];
        let status = &self.data["proxies"];
        let current = status["projectId"] == project["id"] && status["revision"] == project["revision"];
        let using = self.form["useProxies"] == true;
        let selected: BTreeSet<_> = ids.iter().map(String::as_str).collect();
        let videos: Vec<_> = rows(&project["assets"]).iter().filter(|a| a["kind"] == "video")
            .map(|a| label(&a["id"])).filter(|&id| selected.is_empty() || selected.contains(id)).map(str::to_owned).collect();
        let mut actions = style::actions()
            .child(self.action("proxies-list", crate::i18n::tr("检查离线与代理"), window, cx, |this, cx| this.send("proxies.list", json!({}), cx)))
            .child(self.action("use-proxies", if using { crate::i18n::tr("代理播放 · 开") } else { crate::i18n::tr("代理播放 · 关") }, window, cx,
                move |this, _| this.form["useProxies"] = json!(!using))
                .selected(using).when(using, |b| b.underline().text_color(rgb(p.selection_ink())))
                .tooltip(move |_, cx| cx.new(|_| StatusHint(crate::i18n::tr("播放时优先用代理，导出始终使用原片。").into(), p == NativePalette::Contrast)).into()));
        let scope = if ids.is_empty() { crate::i18n::tr("全部") } else { crate::i18n::tr("所选") };
        let count = videos.len();
        if count > 0 {
            let title = crate::tr_format!("生成{scope}视频代理 · {count}", "Generate {scope} video proxies · {count}");
            actions = actions.child(self.action("proxies-build", &title, window, cx, move |this, cx| {
                this.send("proxies.build", json!({"ids":videos}), cx);
            }));
        }
        let panel = style::settings_surface(p, cx);
        if !current { return panel.child(actions); }
        let items = rows(&status["items"]);
        let ready = items.iter().filter(|item| item["ready"] == true
            && (selected.is_empty() || selected.contains(label(&item["id"])))).count();
        let missing: BTreeSet<_> = items.iter().filter(|item| item["offline"] == true).map(|item| label(&item["id"])).collect();
        let bytes = status["bytes"].as_u64().unwrap_or_default();
        let size = if bytes < 1024 { format!("{bytes} B") } else if bytes < 1 << 20 { format!("{:.1} KiB", bytes as f64 / 1024.) }
            else { format!("{:.1} MiB", bytes as f64 / 1048576.) };
        let summary = crate::tr_format!("{scope}代理 {ready}/{count} · 本机共 {size} · 原件离线 {}", "{scope} proxies {ready}/{count} · Local {size} · {} offline originals", missing.len());
        actions = actions.child(creation_hint(&summary, p));
        if bytes > 0 && (ids.is_empty() || count > 0) {
            let args = if ids.is_empty() { json!({}) } else { json!({"ids":ids}) };
            let title = if ids.is_empty() { crate::i18n::tr("清空代理") } else { crate::i18n::tr("清除所选代理") };
            actions = actions.child(self.action("proxies-clear", title, window, cx, move |this, cx| {
                this.send("proxies.clear", args.clone(), cx);
            }));
        }
        let cached = items.iter().filter(|entry| entry["ready"] == true && (selected.is_empty() || selected.contains(label(&entry["id"]))));
        if let Some(largest) = cached.max_by_key(|entry| entry["bytes"].as_u64()) {
            let key = label(&largest["id"]);
            let name = studio::find(&project["assets"],key).map(file_name).unwrap_or(key);
            let mib = largest["bytes"].as_u64().unwrap_or_default() as f64 / 1048576.;
            actions = actions.child(studio::caption(&crate::tr_format!("最大代理 · {name} · {mib:.1} MiB", "Largest proxy · {name} · {mib:.1} MiB"),p));
        }
        if missing.is_empty() { return panel.child(actions); }
        let expanded = self.form["proxyLinks"] == true;
        actions = actions.child(self.action("proxy-links", crate::i18n::tr("重连离线素材"), window, cx,
            move |this, _| this.form["proxyLinks"] = json!(!expanded)).selected(expanded));
        let mut panel = panel.child(actions);
        if !expanded { return panel; }
        let offline: Vec<_> = rows(&project["assets"]).iter().filter(|a| missing.contains(label(&a["id"])))
            .map(|a| (label(&a["id"]).to_owned(), format!("{} · {}", label(&a["name"]), label(&a["path"]))))
            .collect();
        panel = panel.child(creation_hint(crate::i18n::tr("逐项拖入文件或填写完整路径，留空跳过。"), p));
        let mut fields = Vec::new();
        for (id, title) in offline {
            let key = format!("proxy-link-{id}");
            fields.push((id, key.clone()));
            panel = panel.child(self.field(&key, &title, "", window, cx)
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                    if !this.ready() { return; }
                    let paths: &[PathBuf] = paths.paths();
                    if let [path] = paths && let Some(path) = path.to_str() {
                        this.fields[&key].update(cx, |input, cx| input.set_value(path.to_owned(), window, cx));
                    } else { this.error = Some(crate::i18n::tr("请为这一项拖入一个本机文件").into()); }
                    cx.notify();
                })));
        }
        panel.child(style::actions().child(self.action("proxies-relink", crate::i18n::tr("重连已填写项"), window, cx, move |this, cx| {
            let links: Vec<_> = fields.iter().filter_map(|(id, key)| {
                let path = this.value(key, cx);
                (!path.trim().is_empty()).then(|| json!({"id":id,"path":path}))
            }).collect();
            if links.is_empty() { this.error = Some(crate::i18n::tr("请先填写重连文件的路径").into()); }
            else { this.send("proxies.relink", json!({"links":links}), cx); }
        })))
    }
}
