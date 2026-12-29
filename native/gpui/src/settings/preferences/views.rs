use super::*;
use gpui::{AnyElement, Div, ElementId, Render};
use gpui_base::Button;
use panel_style::{
    PickerChoice, PickerView, settings_card as card, settings_header as header,
    settings_hint as hint, settings_row as row,
};

impl PreferencesPanel {
    pub(super) fn action(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<gpui::SharedString>,
        enabled: bool,
        selected: bool,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> panel_style::Projected<Button> {
        let id = id.into();
        let stamp = self.stamp.clone();
        let button = controls::button(id.clone(), label, self.palette).disabled(!enabled)
            .h(px(38.)).text_size(px(17.)).font_weight(gpui::FontWeight::MEDIUM)
            .text_color(panel_style::selection_text(id.clone(), selected, self.palette, window, cx))
            .when(selected, |b| b.styles(|s| s.disabled(|d| d.opacity(1.))))
            .on_click(cx.listener(move |panel, _, window, cx| {
                if enabled && panel.scope.active && Rc::ptr_eq(&stamp, &panel.stamp) {
                    action(panel, window, cx);
                }
            }));
        panel_style::panel_feedback(button, id, Rc::as_ptr(&self.stamp) as usize as u64,
            enabled, selected, self.palette, window, cx)
    }
    fn choice(
        &self,
        kind: Picker,
        title: String,
        values: &[(&str, &str)],
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (index, id, key) = match kind {
            Picker::Density => (0, "preferences-density", "sessionPreviewDensity"),
            Picker::NewSessionPosition => (3, "preferences-new-session-position", "newSessionPosition"),
            Picker::Steering => (1, "preferences-steering", "steeringMode"),
            Picker::FollowUp => (2, "preferences-followup", "followUpMode"),
        };
        let stamp = self.stamp.clone();
        self.picker.render(
            PickerView {
                kind,
                id,
                title,
                choices: values
                    .iter()
                    .map(|(value, label)| PickerChoice {
                        label: label.to_string(),
                        value: value.to_string(),
                    })
                    .collect(),
                enabled,
                focus: &self.focus[index],
                palette: self.palette,
                group: |_| None,
            },
            move |panel: &mut Self| {
                (Rc::ptr_eq(&stamp, &panel.stamp) && panel.enabled()).then_some(&mut panel.picker)
            },
            |_| {},
            move |panel, value, cx| {
                if matches!(kind, Picker::Density | Picker::NewSessionPosition) {
                    panel.submit("display.set", json!({"patch":{key:value}}), cx);
                } else {
                    panel.session_patch(key, json!(value), cx);
                }
            },
            window,
            cx,
        )
    }
    fn shortcuts_view(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        panel_style::notifications::sync("shortcut-error", self.shortcut_error.as_ref().map(|(_, e)| e.as_str()), window, cx);
        use crate::shortcuts::{self, GROUPS};
        let p = self.palette;
        let (bindings, recording) = shortcuts::snapshot();
        let mut body = div().track_focus(&self.shortcut_focus).flex().flex_col().gap_3()
            .child(hint(crate::i18n::tr("点击按键后按下新组合，Esc 取消。相同按键的用途一起更改。"), p));
        let mut index = 0usize;
        for &(group, rows) in GROUPS {
            let mut section = card(crate::i18n::tr(group), "", p, cx);
            for &(key, label) in rows {
                let active = recording == Some(key);
                let custom = bindings.get(key);
                let title = if active { crate::i18n::tr("请按键…").to_owned() } else {
                    custom.map_or(key, String::as_str).to_uppercase()
                };
                let mut line = row(crate::i18n::tr(label), "", p).child(self.action(("key-record", index), title,
                    true, active || custom.is_some(), move |panel, window, cx| {
                        panel.shortcut_error = None;
                        window.focus(&panel.shortcut_focus, cx);
                        if active { shortcuts::cancel(cx.weak_entity()); }
                        else { shortcuts::record(cx.weak_entity(), key); }
                        cx.notify();
                    }, window, cx));
                if custom.is_some() {
                    line = line.child(self.action(("key-reset", index), crate::tr_format!("恢复 {}", "Reset {}", key.to_uppercase()),
                        true, false, move |panel, _, cx| {
                            shortcuts::cancel(cx.weak_entity());
                            panel.shortcut_error = shortcuts::change(Some(key), None).err().map(|e| (key, e));
                            cx.notify();
                        }, window, cx));
                }
                section = section.child(line);
                index += 1;
            }
            body = body.child(section);
        }
        body
    }

    fn general_view(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let enabled = self.enabled() && self.display.is_some();
        use crate::i18n::{self, Language};
        let mut languages = panel_style::actions();
        for (id, name, language) in [
            ("language-zh", "简体中文", Language::Chinese),
            ("language-en", "English", Language::English),
        ] {
            languages = languages.child(self.action(id, name, self.scope.active && i18n::installed(cx),
                language == i18n::current(), move |panel, window, cx| {
                    panel.language_error = i18n::select(cx, language).err();
                    cx.notify();
                    window.refresh();
                }, window, cx));
        }
        let language_card = card(i18n::tr("界面语言"), "", p, cx).child(languages);
        panel_style::notifications::sync("language-error", self.language_error.as_deref(), window, cx);
        let mut metrics = card(crate::i18n::tr("统计显示"), "", p, cx);
        for (index, key, label, value) in [
            (
                0,
                "showDuration",
                crate::i18n::tr("显示用时"),
                self.display
                    .as_ref()
                    .and_then(|d| d.preferences.show_duration)
                    .unwrap_or(true),
            ),
            (
                1,
                "showCost",
                crate::i18n::tr("显示估算费用"),
                self.display
                    .as_ref()
                    .and_then(|d| d.preferences.show_cost)
                    .unwrap_or(true),
            ),
        ] {
            let shown = self.state.pending_args("display.set").and_then(|a| a["patch"][key].as_bool()).unwrap_or(value);
            metrics = metrics.child(row(label, "", p).child(self.action(
                ("preferences-metric", index as usize),
                if self.preview_about.is_some() { crate::i18n::tr("仅供预览") } else if shown { crate::i18n::tr("开启") } else { crate::i18n::tr("关闭") },
                enabled,
                self.display.is_some() && shown,
                move |panel, _, cx| panel.submit("display.set", json!({"patch":{key:!value}}), cx),
                window,
                cx,
            )));
        }
        let density = self
            .display
            .as_ref()
            .and_then(|d| d.preferences.session_preview_density.as_deref())
            .unwrap_or("detailed");
        let density_label = if self.preview_about.is_some() {
            crate::i18n::tr("仅供预览")
        } else {
            match density {
                "compact" => crate::i18n::tr("紧凑"),
                "comfortable" => crate::i18n::tr("舒适"),
                _ => crate::i18n::tr("详细"),
            }
        };
        let position = self.display.as_ref().map(|d| d.preferences.new_session_position).unwrap_or_default();
        let position_label = if self.preview_about.is_some() {
            crate::i18n::tr("仅供预览")
        } else {
            match position {
                crate::p7_display::NewSessionPosition::Top => crate::i18n::tr("最上面"),
                crate::p7_display::NewSessionPosition::Bottom => crate::i18n::tr("最下面"),
            }
        };
        let mut history = card(crate::i18n::tr("会话列表与历史"), "", p, cx).child(
            row(crate::i18n::tr("新会话位置"), "", p).child(self.choice(
                Picker::NewSessionPosition,
                position_label.into(),
                &[("top", crate::i18n::tr("最上面")), ("bottom", crate::i18n::tr("最下面"))],
                enabled,
                window,
                cx,
            )),
        ).child(
            row(crate::i18n::tr("会话预览程度"), "", p).child(self.choice(
                Picker::Density,
                density_label.into(),
                &[
                    ("compact", crate::i18n::tr("紧凑")),
                    ("comfortable", crate::i18n::tr("舒适")),
                    ("detailed", crate::i18n::tr("详细")),
                ],
                enabled,
                window,
                cx,
            )),
        );
        for (index, _, title, min, max) in NAVIGATION {
            let editor = &self.editors[index];
            let invalid = editor.dirty && data::number(editor.input.read(cx).value().as_ref(), min, max).is_none();
            let range = if invalid { if crate::i18n::current() == crate::i18n::Language::English { format!("Enter an integer from {min} to {max}") } else { format!("请输入 {min} 至 {max} 的整数") } } else { String::new() };
            history = history.child(row(crate::i18n::tr(title), &range, p).child(
                div().w(px(112.)).max_w_full().min_w_0().child(panel_style::input(&editor.input, p, cx)),
            ));
        }
        let mut links = card(crate::i18n::tr("更多偏好"), "", p, cx);
        for (index, page, label) in [
            (0, "notifications", crate::i18n::tr("系统通知")),
            (1, "usage", crate::i18n::tr("使用总览")),
            (2, "questions", crate::i18n::tr("提问设置")),
            (3, "subagents", crate::i18n::tr("子代理")),
        ] {
            links = links.child(row(label, "", p).child(self.action(
                ("preferences-link", index as usize),
                crate::i18n::tr("打开"),
                self.scope.active,
                false,
                move |_, _, cx| cx.emit(PreferencesEvent::Navigate { page }),
                window,
                cx,
            )));
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .when_some(cx.try_global::<PersonalCard>(), |view, card| view.child(card.0.clone()))
            .child(language_card)
            .child(metrics)
            .child(history)
            .when(!self.multimodal.config.is_null(), |view| view.child(self.multimodal_settings(window, cx).child(panel_style::locate::marker(crate::i18n::tr("多模态输入"), p))))
            .when(!self.speech.is_null(), |view| view.child(self.speech_settings(window, cx).child(panel_style::locate::marker(crate::i18n::tr("语音服务"), p))))
            .when(!self.tools.is_null(), |view| view.child(self.external_tools(window, cx).child(panel_style::locate::marker(crate::i18n::tr("外部工具"), p))))
            .child(links)
            .when_some(self.migration.as_deref(), |view, status| {
                let mut section = card(crate::i18n::tr("配置迁移"), "", p, cx);
                if self.migration_confirmation {
                    section = section
                        .child(hint(crate::i18n::tr("请先关闭其他 Oneiron 窗口。下次启动时将完整复制 pion，包括设置、项目登记、草稿、用量和智能体资料。当前 oneiron 目录会先备份，再整体替换。旧目录保留。"), p))
                        .child(div().flex().flex_wrap().gap_2()
                            .child(self.action("migration-confirm", crate::i18n::tr("确认备份并替换"), enabled, false,
                                |panel, _, cx| {
                                    panel.migration_confirmation = false;
                                    panel.submit("migration.set", json!({"confirmed":true}), cx);
                                }, window, cx))
                            .child(self.action("migration-cancel", crate::i18n::tr("取消"), enabled, false,
                                |panel, _, cx| { panel.migration_confirmation = false; cx.notify(); }, window, cx)));
                } else {
                    if let Some(path) = status.strip_prefix("done:") {
                        let message = match crate::i18n::current() {
                            crate::i18n::Language::English => format!("Migration complete. Previous profile backup: {path}"),
                            crate::i18n::Language::Chinese => format!("迁移完成。原配置备份：{path}"),
                        };
                        section = section.child(hint(&message, p));
                    } else if status == "pending" {
                        section = section.child(hint(crate::i18n::tr("已安排迁移。请完全退出 Oneiron 后重新启动。"), p));
                    } else {
                        if status == "missing" {
                            section = section.child(hint(crate::i18n::tr("未找到旧配置目录 pion。"), p));
                        } else if status == "failed" {
                            section = section.child(hint(crate::i18n::tr("迁移失败，请检查目录权限和磁盘空间后重试。"), p));
                        }
                        section = section.child(self.action("migration-start", crate::i18n::tr("迁移旧配置"),
                            enabled && status != "missing", false,
                            |panel, _, cx| { panel.migration_confirmation = true; cx.notify(); }, window, cx));
                    }
                }
                view.child(section)
            })
    }
    fn speech_settings(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use crate::i18n::tr;
        let p = self.palette;
        let title = format!("{}  {}", if self.speech_open { "▾" } else { "▸" }, tr("语音服务"));
        let mut section = panel_style::settings_surface(p, cx).child(self.action(
            "speech-toggle", title, true, self.speech_open, |panel, window, cx| {
                if !panel.settings_composing(window, cx) { panel.speech_open = !panel.speech_open; cx.notify(); }
            }, window, cx));
        if !self.speech_open { return section; }
        if self.speech["error"] == true { return section.child(hint(tr("请修复 oneiron-speech.json 后重试"), p)); }
        let fields = &self.editors[SPEECH_START..multimodal::START];
        let stt = fields[0].input.read(cx).value().to_string();
        let tts = fields[7].input.read(cx).value().to_string();
        for (i, &(key, title)) in SPEECH.iter().enumerate() {
            let input = &fields[i].input;
            let choices: &[&str] = match key {
                "recognition" => &["ffmpeg", "whisper.cpp", "faster-whisper", "funasr", "openai"],
                "synthesis" => &["piper", "openai"],
                "whisperCli" if stt != "whisper.cpp" => continue,
                "device" if !matches!(stt.as_str(), "whisper.cpp" | "faster-whisper" | "funasr") => continue,
                "precision" if stt != "faster-whisper" => continue,
                "recognitionUrl" if stt != "openai" => continue,
                "synthesisUrl" if tts != "openai" => continue,
                "piper" if tts != "piper" => continue,
                _ => &[],
            };
            let detail = match key {
                "recognitionUrl" => "https://…/v1 · ONEIRON_STT_API_KEY",
                "synthesisUrl" => "https://…/v1 · ONEIRON_TTS_API_KEY",
                "language" => "auto / zh / en", "precision" => "default / int8 / float16",
                "device" => "cpu / cuda", _ => "",
            };
            let line = row(tr(title), detail, p);
            if choices.is_empty() {
                section = section.child(line).child(panel_style::input(input, p, cx));
            } else {
                let mut buttons = panel_style::actions();
                for &name in choices {
                    buttons = buttons.child(self.action(format!("speech-{key}-{name}"), name, self.enabled(),
                        input.read(cx).value().as_ref() == name, move |panel, window, cx| {
                            if panel.settings_composing(window, cx) { return; }
                            panel.editors[SPEECH_START + i].input.update(cx, |state, cx| state.set_value(name, window, cx));
                        }, window, cx));
                }
                section = section.child(line.child(buttons));
            }
        }
        if stt == "openai" || tts == "openai" {
            section = section.child(hint(tr("使用兼容接口会发送音频或文字，可能产生费用。密钥通过环境变量提供。"), p));
        }
        let dirty = fields.iter().any(|e| e.dirty);
        panel_style::notifications::sync("speech-saved", (self.speech_saved && !dirty).then_some(tr("语音设置已保存")), window, cx);
        section.child(self.action("save-speech", tr("保存语音设置"), self.enabled() && dirty, false, |panel, window, cx| {
            if panel.settings_composing(window, cx) { return; }
            let mut args = json!({});
            for ((key, _), editor) in SPEECH.iter().zip(&panel.editors[SPEECH_START..]) {
                args[*key] = json!(editor.input.read(cx).value().trim());
            }
            panel.submit("speech.set", args, cx);
        }, window, cx))
    }

    fn external_tools(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let arrow = if self.tools_open { "▾" } else { "▸" };
        let title = format!("{arrow}  {}  ·  {}", crate::i18n::tr("外部工具"), TOOLS.len());
        let mut section = panel_style::settings_surface(p, cx).child(self.action(
            "external-tools-toggle", title, true, self.tools_open, |panel, window, cx| {
                if panel.settings_composing(window, cx) { return; }
                panel.tools_open = !panel.tools_open;
                cx.notify();
            }, window, cx,
        ));
        if !self.tools_open { return section; }
        if let Some(error) = self.tools["error"].as_str() { return section.child(hint(error, p)); }
        let enabled = self.enabled();
        let mut valid = true;
        for (i, (key, label)) in TOOLS.into_iter().enumerate() {
            let label = crate::i18n::tr(label);
            let input = &self.editors[TOOL_START + i].input;
            let value = input.read(cx).value();
            let invalid = !value.trim().is_empty() && !std::path::Path::new(value.trim()).is_absolute();
            valid &= !invalid;
            let detail = if invalid { crate::i18n::tr("请填写程序的绝对路径") }
                else if !self.tool_results[i].is_empty() { &self.tool_results[i] }
                else if value.trim().is_empty() { self.tools["automatic"][key].as_str().unwrap_or(crate::i18n::tr("未找到程序")) }
                else { "" };
            section = section.child(row(label, detail, p).child(self.action(
                ("external-tool-check", i), crate::i18n::tr("检测版本"), enabled && !invalid, false,
                move |panel, window, cx| {
                    if panel.settings_composing(window, cx) { return; }
                    let path = panel.editors[TOOL_START + i].input.read(cx).value();
                    panel.submit("tools.check", json!({"tool":key,"path":path.trim()}), cx);
                }, window, cx,
            ))).child(panel_style::input(input, p, cx));
        }
        let dirty = self.editors[TOOL_START..SPEECH_START].iter().any(|e| e.dirty);
        panel_style::notifications::sync("tools-saved", (self.tools_saved && !dirty).then_some(crate::i18n::tr("路径已保存，重启 Oneiron 后生效")), window, cx);
        let status = crate::i18n::tr("留空自动查找。Python 仅用于通用命令，智能体记忆沿用专用解释器。");
        section.child(row(crate::i18n::tr("工具路径"), status, p).child(self.action(
            "external-tool-save", crate::i18n::tr("保存路径"), enabled && dirty && valid, false,
            |panel, window, cx| {
                if panel.settings_composing(window, cx) { return; }
                let mut paths = json!({});
                for ((key, _), editor) in TOOLS.iter().zip(&panel.editors[TOOL_START..]) {
                    paths[*key] = json!(editor.input.read(cx).value().trim());
                }
                panel.submit("tools.set", json!({"paths":paths}), cx);
            }, window, cx,
        )))
    }
    fn session_view(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let enabled = self.session_enabled();
        let mut current = card(
            crate::i18n::tr("当前会话"),
            "",
            p,
            cx,
        );
        if let Some(session) = &self.session {
            if !session.writable() {
                current = current.child(hint(
                    crate::i18n::tr("启动会话后可调整消息与生命周期设置。"),
                    p,
                ));
            }
            current = current.child(session_info(session, p));
        }
        let input = &self.editors[0].input;
        let name = input.read(cx).value().trim().to_string();
        let composing = input.update(cx, |input, cx| {
            input.marked_text_range(window, cx).is_some()
        });
        let save = self.action(
            "preferences-name-save",
            crate::i18n::tr("保存名称"),
            self.rename_enabled() && !composing && !name.is_empty() && self.editors[0].dirty,
            false,
            |panel, window, cx| {
                if panel.editors[0].input.update(cx, |input, cx| {
                    input.marked_text_range(window, cx).is_some()
                }) {
                    return;
                }
                let name = panel.editors[0].input.read(cx).value().trim().to_string();
                if !name.is_empty() {
                    panel.command(format!("/name {name}"), cx);
                }
            },
            window,
            cx,
        );
        current = current.child(
            row(crate::i18n::tr("会话名称"), "", p).child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .child(panel_style::input(input, p, cx))
                    .child(save),
            ),
        );
        let mut behavior = card(
            crate::i18n::tr("消息与生命周期"),
            "",
            p,
            cx,
        );
        for (index, key, label, value) in [
            (
                0,
                "autoCompaction",
                crate::i18n::tr("自动压缩"),
                self.session.as_ref().and_then(|s| s.auto_compaction),
            ),
            (
                1,
                "autoRetry",
                crate::i18n::tr("自动重试"),
                self.session.as_ref().and_then(|s| s.auto_retry),
            ),
        ] {
            let shown = self.state.pending_args("session.set").and_then(|a| a["patch"][key].as_bool()).or(value);
            behavior = behavior.child(row(label, "", p).child(self.action(
                ("preferences-session-bool", index as usize),
                match shown {
                    Some(true) => crate::i18n::tr("开启"),
                    Some(false) => crate::i18n::tr("关闭"),
                    None => crate::i18n::tr("未提供"),
                },
                enabled && value.is_some(),
                shown == Some(true),
                move |panel, _, cx| {
                    if let Some(value) = value {
                        panel.session_patch(key, json!(!value), cx);
                    }
                },
                window,
                cx,
            )));
        }
        for (kind, label, value) in [
            (
                Picker::Steering,
                crate::i18n::tr("转向消息模式"),
                self.session
                    .as_ref()
                    .and_then(|s| s.steering_mode.as_deref()),
            ),
            (
                Picker::FollowUp,
                crate::i18n::tr("追加消息模式"),
                self.session
                    .as_ref()
                    .and_then(|s| s.follow_up_mode.as_deref()),
            ),
        ] {
            let title = match value {
                Some("all") => crate::i18n::tr("全部"),
                Some("one-at-a-time") => crate::i18n::tr("逐条"),
                _ => crate::i18n::tr("未提供"),
            };
            behavior = behavior.child(row(label, "", p).child(self.choice(
                kind,
                title.into(),
                &[("all", crate::i18n::tr("全部")), ("one-at-a-time", crate::i18n::tr("逐条"))],
                enabled && value.is_some(),
                window,
                cx,
            )));
        }
        let compact = self.action(
            "preferences-compact",
            crate::i18n::tr("立即压缩…"),
            enabled,
            false,
            |panel, _, cx| {
                if panel.session_enabled() {
                    panel.compact_confirmation = true;
                    cx.notify();
                }
            },
            window,
            cx,
        );
        let export = self.action(
            "preferences-export",
            crate::i18n::tr("导出 HTML"),
            enabled,
            false,
            |panel, _, cx| panel.command("/export".into(), cx),
            window,
            cx,
        );
        let mut tools = card(
            crate::i18n::tr("会话工具"),
            crate::i18n::tr("手动压缩可能请求模型并产生费用。"),
            p,
            cx,
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(div().child(panel_style::locate::marker(crate::i18n::tr("立即压缩"), p)).child(compact))
                .child(div().child(panel_style::locate::marker(crate::i18n::tr("导出 HTML"), p)).child(export)),
        );
        if self.compact_confirmation {
            tools = tools
                .child(hint(
                    crate::i18n::tr("将总结当前上下文，可能产生模型费用。"),
                    p,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(self.action(
                            "preferences-compact-confirm",
                            crate::i18n::tr("确认压缩"),
                            enabled,
                            false,
                            |panel, _, cx| {
                                panel.compact_confirmation = false;
                                panel.command("/compact".into(), cx);
                                cx.notify();
                            },
                            window,
                            cx,
                        ))
                        .child(self.action(
                            "preferences-compact-cancel",
                            crate::i18n::tr("取消"),
                            self.scope.active,
                            false,
                            |panel, _, cx| {
                                panel.compact_confirmation = false;
                                cx.notify();
                            },
                            window,
                            cx,
                        )),
                );
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(current)
            .child(behavior)
            .child(tools)
    }
    fn appearance_view(&self) -> Div {
        div().w_full().min_w_0().flex().flex_col().gap_4()
            .when_some(self.appearance_extra.as_ref(), |body, editors|
                body.children(editors.opening.clone())
                    .child(editors.wallpaper.clone())
                    .children(editors.graphics.clone()))
    }
    fn about_view(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut body = div().flex().flex_col().gap_4().child(
            card(
                "Oneiron",
                "",
                p,
                cx,
            )
            .child(hint(crate::i18n::tr("GPUI 原生工作台 · Node 业务服务 · Pi SDK"), p))
            .child(panel_style::locate::marker(crate::i18n::tr("第三方声明与字体许可"), p))
            .child(self.action("emoji-license", crate::i18n::tr("第三方声明与字体许可"), self.scope.active,
                self.emoji_license_open, |panel, _, cx| {
                    panel.emoji_license_open = !panel.emoji_license_open;
                    cx.notify();
                }, window, cx))
            .when(self.emoji_license_open, |card| card
                .child(hint(crate::i18n::tr("Oneiron · MITNC-1.0。Pi SDK、GPUI、Naga 及其他依赖分别保留原许可。完整清单见安装目录或源码中的 native/licenses/THIRD_PARTY_NOTICES.md。"), p))
                .child(hint(crate::i18n::tr("第三方服务由各提供商独立运营。即梦 CLI 由用户另行安装和登录，服务及商标归原权利人。"), p))
                .child(hint("Noto Color Emoji · OFL-1.1", p))
                .child(hint(crate::emoji::LICENSE, p))),
        );
        if let Some((version, license)) = &self.preview_about {
            return body.child(card(crate::i18n::tr("编译包信息"), crate::i18n::tr("本地诊断预览 · 静态构建元数据"), p, cx)
                .child(row("Oneiron", version, p))
                .child(row(crate::i18n::tr("项目许可证"), license, p))
                .child(hint(crate::i18n::tr("桌面前端：GPUI；业务架构：Node 服务与 Pi SDK。当前预览未连接业务服务。"), p)));
        }
        let Some(about) = &self.about else {
            return body;
        };
        let mut runtime = card(crate::i18n::tr("版本与本机路径"), "", p, cx);
        runtime = runtime.child(row("Oneiron", &about.version, p).child(panel_style::locate::marker(crate::i18n::tr("检查更新"), p))
            .child(self.action("check-update", crate::i18n::tr("检查更新"), self.enabled() && !self.startup_check,
                false, |panel, _, cx| panel.submit("update.check", json!({}), cx), window, cx)));
        if let Some(Update { latest, available }) = &self.update {
            if *available {
                runtime = runtime.child(row(&crate::tr_format!("发现新版本 {latest}", "Version {latest} is available"), "", p)
                    .child(self.action("open-release", crate::i18n::tr("查看 GitHub 发布页"), self.enabled(),
                        false, |panel, _, cx| panel.submit("update.open", json!({}), cx), window, cx)));
            } else {
                runtime = runtime.child(hint(&crate::tr_format!("暂无更新 · GitHub 最新正式版 {latest}",
                    "No updates available · Latest stable release: {latest}"), p));
            }
        }
        for (label, value) in [
            ("Pi SDK", &about.sdk_version),
            ("Node.js", &about.node_version),
            (crate::i18n::tr("Oneiron 配置目录"), &about.profile_dir),
            (crate::i18n::tr("Pi Agent 根目录"), &about.agent_dir),
        ] {
            if let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
                runtime = runtime.child(row(label, "", p).child(div().min_w_0().child(value.clone())));
            }
        }
        body = body.child(runtime);
        let mut releases = card(crate::i18n::tr("更新日志"), "", p, cx);
        for (index, release) in about.release_notes.iter().enumerate() {
            let key = format!("{}:{}", release.version, release.date);
            let expanded = self.expanded_releases.contains(&key);
            let mut entry = div().flex().flex_col().gap_2().child(self.action(
                ("preferences-release", index),
                format!(
                    "{}  {} · {}",
                    if expanded { "▾" } else { "▸" },
                    release.version,
                    release.date
                ),
                self.scope.active,
                expanded,
                move |panel, _, cx| {
                    if panel.expanded_releases.contains(&key) {
                        panel.expanded_releases.retain(|k| k != &key);
                    } else {
                        panel.expanded_releases.push(key.clone());
                    }
                    cx.notify();
                },
                window,
                cx,
            ));
            if expanded {
                for change in &release.changes {
                    entry = entry.child(hint(&format!("· {change}"), p));
                }
            }
            releases = releases.child(entry);
        }
        body.child(releases)
    }
    fn diagnostics_view(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut body = div().flex().flex_col().gap_4();
        let Some(diagnostics) = &self.diagnostics else {
            return body;
        };
        if let Some(session) = &diagnostics.session {
            body = body.child(
                card(crate::i18n::tr("会话快照"), "", p, cx).child(session_info(session, p)),
            );
        }
        let mut categories = card(
            crate::i18n::tr("诊断摘要"),
            crate::i18n::tr("仅显示宿主提供的白名单分类；原始 stderr 留在宿主。"),
            p,
            cx,
        );
        for category in &diagnostics.categories {
            categories = categories.child(row(&category.title, &category.detail, p));
        }
        if diagnostics.categories.is_empty() {
            categories = categories.child(hint(crate::i18n::tr("当前快照没有诊断分类。"), p));
        }
        body.child(categories)
    }
}
fn session_info(session: &Session, palette: NativePalette) -> Div {
    let mut body = div().flex().flex_col().gap_2();
    for (label, value) in [
        (crate::i18n::tr("会话 ID"), session.session_id.clone()),
        (crate::i18n::tr("会话文件"), session.session_file.clone()),
        (crate::i18n::tr("消息数量"), session.message_count.map(|n| n.to_string())),
        (
            crate::i18n::tr("当前模型"),
            session
                .model
                .as_ref()
                .map(|model| format!("{} / {}", model.provider, model.id)),
        ),
    ] {
        if let Some(value) = value {
            body = body.child(row(label, "", palette).child(div().min_w_0().child(value)));
        }
    }
    body
}
impl Render for PreferencesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_editors(window, cx);
        let group = |key: &str| general_fields().find(|&(_, label)| label == key).map(|(group, _)| group);
        if matches!(self.page, PreferencesPage::General | PreferencesPage::About)
            && let Some(key) = panel_style::locate::expand(window, cx, |_| true) {
            match group(key).unwrap_or(key) {
                "多模态输入" => self.multimodal.open = true,
                "语音服务" => self.speech_open = true,
                "外部工具" => self.tools_open = true,
                "第三方声明与字体许可" => self.emoji_license_open = true,
                _ => {}
            }
        }
        let (title, detail) = match self.page {
            PreferencesPage::Shortcuts => (crate::i18n::tr("快捷键"), ""),
            PreferencesPage::General => (crate::i18n::tr("通用"), crate::i18n::tr("调整显示、列表与日常工作偏好。")),
            PreferencesPage::Session => (crate::i18n::tr("会话"), crate::i18n::tr("当前会话的信息、消息行为与工具。")),
            PreferencesPage::Appearance => (crate::i18n::tr("外观"), crate::i18n::tr("主题、背景与画面效果。按 F12 快速定位画面参数。")),
            PreferencesPage::About => (crate::i18n::tr("关于 Oneiron"), crate::i18n::tr("本地优先的 Pi coding agent 工作台。")),
            PreferencesPage::Diagnostics => (crate::i18n::tr("诊断"), crate::i18n::tr("按需查看当前连接与会话的安全摘要。")),
        };
        let refresh = self.action(
            "preferences-refresh",
            if self.page == PreferencesPage::Shortcuts { crate::i18n::tr("全部恢复默认") } else { crate::i18n::tr("刷新") },
            self.scope.active,
            false,
            |panel, _, cx| {
                if panel.page == PreferencesPage::Shortcuts {
                    crate::shortcuts::cancel(cx.weak_entity());
                    panel.shortcut_error = crate::shortcuts::change(None, None).err().map(|e| ("f12", e));
                    cx.notify();
                } else { panel.refresh(cx); }
            },
            window,
            cx,
        );
        let content = match self.page {
            PreferencesPage::Shortcuts => self.shortcuts_view(window, cx),
            PreferencesPage::General => self.general_view(window, cx),
            PreferencesPage::Session => self.session_view(window, cx),
            PreferencesPage::Appearance => self.appearance_view(),
            PreferencesPage::About => self.about_view(window, cx),
            PreferencesPage::Diagnostics => self.diagnostics_view(cx),
        };
        let mut body = panel_style::settings_page(self.palette)
            .child(header(title, detail, self.palette).child(panel_style::locate::marker(title, self.palette)).child(refresh));
        if self.preview_about.is_some() {
            body = body.child(hint(crate::i18n::tr("本地诊断预览；主题与业务偏好仅供查看，点击背景预览即可切换。"), self.palette));
        }
        panel_style::notifications::sync("preferences-error", self.error.map(crate::i18n::tr), window, cx);
        body = body.child(content);
        div()
            .id(("preferences-scroll", self.page as usize))
            .size_full()
            .map(|view| panel_style::locate::viewport(view, self.appearance_extra.as_ref().filter(|_| self.page == PreferencesPage::Appearance)
                .map(|editors| &editors.scroll), self.topbar_inset, window, cx))
            .child(panel_style::scroll_body(self.topbar_inset, body))
    }
}
