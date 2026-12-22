//! One display per workspace. Requests stay with their original ticket;
// background jobs follow the open project even while an entity form keeps an older revision.
use super::*;
use crate::controls::ember;
use gpui::{Role, relative};
use std::{cell::OnceCell, time::Instant};

mod dawn;

#[derive(Clone, Default)]
pub(crate) struct Shared(Rc<OnceCell<Entity<Activity>>>);

#[derive(Default)]
struct Activity {
    pending: BTreeMap<u64, Task>,
    project: String,
    revision: u64,
    notice: Option<(u64, String)>,
    jobs: Vec<(String, Task)>,
}

#[derive(PartialEq, Debug)]
enum Surface {
    Image,
    Node(String),
    Clip(String, String),
}

impl Surface {
    fn from_input(input: &Value, node: &Value) -> Option<Self> {
        if let Some(key) = node.as_str() { return Some(Self::Node(key.into())); }
        if let (Some(seq), Some(clip)) = (input["sequenceId"].as_str(), input["trackId"].as_str()) {
            return Some(Self::Clip(seq.into(), clip.into()));
        }
        (input["kind"] == "image" || input["image"].is_object()).then_some(Self::Image)
    }
}

struct Task {
    targets: Vec<Surface>,
    page: CreationPage,
    title: &'static str,
    detail: String,
    percent: Option<f64>,
    unit: &'static str,
}

pub(super) fn running(job: &Value) -> bool {
    job["status"] == "submitted" && job["error"].is_null() && job["remote"]["ready"] != "true"
        && providers::visual(label(&job["input"]["provider"])).is_some()
}

fn percent(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| label(value).parse().ok()).filter(|n| (0.0..=100.0).contains(n))
}

fn module(page: CreationPage) -> &'static str {
    match page {
        CreationPage::Images => crate::i18n::tr("图像"), CreationPage::Video => crate::i18n::tr("视频"), CreationPage::Nodes => crate::i18n::tr("节点"),
        CreationPage::Assets => crate::i18n::tr("素材库"), CreationPage::Entities => crate::i18n::tr("实体"),
        CreationPage::Text => crate::i18n::tr("文本"), _ => crate::i18n::tr("工程"),
    }
}

impl Task {
    fn request(page: CreationPage, op: &str, args: &Value, project: &Value) -> Option<Self> {
        let title = match op {
            "generate.confirm" => {
                let first = label(&args["ids"][0]);
                if !first.is_empty() && studio::find(&project["jobs"], first).is_some_and(|job| job["remote"]["ready"] == "true") {
                    crate::i18n::tr("取回中")
                } else { crate::i18n::tr("生成中") }
            }
            "generate.status" => crate::i18n::tr("核对中"),
            "generate.attach" => crate::i18n::tr("关联中"),
            "nodes.audio" => crate::i18n::tr("合成音频中"),
            "render" => crate::i18n::tr("导出中"), "playback" => crate::i18n::tr("预渲染中"), "preview" => crate::i18n::tr("生成预览中"),
            "proxies.clear" => crate::i18n::tr("清理代理中"), "proxies.build" => crate::i18n::tr("生成代理中"), "proxies.relink" | "assets.relink" => crate::i18n::tr("重新链接中"),
            "previews.rebuild" => crate::i18n::tr("生成预览中"),
            "frames.analyze" | "mix.analyze" => crate::i18n::tr("分析中"), "frames.capture" => crate::i18n::tr("截帧中"),
            "compare" => crate::i18n::tr("合成对比中"), "recording.take" => crate::i18n::tr("录音中"),
            "assets.import" | "import" | "exchange.import" | "captions.import" => crate::i18n::tr("导入中"),
            "assets.copy" | "copy" | "transfer" => crate::i18n::tr("复制中"),
            "exchange.export" | "captions.export" => crate::i18n::tr("导出中"),
            "pack" => crate::i18n::tr("打包中"), "unpack" => crate::i18n::tr("解包中"),
            _ => return None,
        };
        let unit = if matches!(op, "render" | "playback" | "frames.analyze") { crate::i18n::tr("帧") } else { crate::i18n::tr("项") };
        let mut targets = Vec::new();
        if matches!(op, "generate.confirm" | "nodes.audio") {
            targets.extend(Surface::from_input(args, &args["nodeId"]));
            for key in rows(&args["ids"]) {
                if let Some(job) = studio::find(&project["jobs"], label(key)) {
                    targets.extend(Surface::from_input(&job["input"], &job["nodeId"]));
                }
            }
        }
        Some(Self { page, targets, title, detail: module(page).into(), percent: None, unit })
    }

    fn job(job: &Value) -> Self {
        let page = images::job_page(job);
        let hint = label(&job["input"]["prompt"]).trim().chars().take(32).collect::<String>();
        let detail = format!("{} · {}", module(page), if hint.is_empty() { studio::id(job) } else { &hint });
        let targets = Surface::from_input(&job["input"], &job["nodeId"]).into_iter().collect();
        Self { page, targets, title: crate::i18n::tr("生成中"), detail, unit: "", percent: percent(&job["remote"]["progress"]) }
    }
}

impl Activity {
    fn sync(&mut self, project: &Value) {
        let revision = project["revision"].as_u64().unwrap_or_default();
        if self.project == studio::id(project) && revision < self.revision { return; }
        if self.project != studio::id(project) || self.notice.as_ref().is_some_and(|(at, _)| *at < revision) {
            self.notice = None;
        }
        self.project = studio::id(project).to_owned();
        self.revision = revision;
        self.jobs = rows(&project["jobs"]).iter().rev().filter(|j| running(j))
            .map(|j| (studio::id(j).to_owned(), Task::job(j))).collect();
    }

    fn update_job(&mut self, project: &str, revision: u64, job: &Value) -> bool {
        if self.project != project || revision <= self.revision { return false; }
        let Some(i) = self.jobs.iter().position(|(id, _)| id == studio::id(job)) else { return false };
        self.revision = revision;
        if job["running"] == true { self.jobs[i].1.percent = percent(&job["progress"]); }
        else { self.jobs.remove(i); }
        true
    }

    fn tasks(&self) -> impl Iterator<Item = &Task> + Clone {
        self.pending.values().rev().chain(self.jobs.iter().map(|(_, task)| task))
    }

    fn current(&self, page: CreationPage) -> Option<(&Task, usize)> {
        let mut tasks = self.tasks().filter(|task| task.targets.is_empty());
        let task = tasks.clone().find(|task| task.page == page).or_else(|| tasks.next())?;
        Some((task, self.tasks().filter(|t| t.targets.is_empty()).count()))
    }
}

impl Shared {
    #[cfg(test)]
    pub(super) fn reading(&self, page: CreationPage, cx: &App) -> Option<(&'static str, Option<f64>)> {
        self.0.get()?.read(cx).current(page).map(|(task, _)| (task.title, task.percent))
    }

    fn state(&self, cx: &mut App) -> &Entity<Activity> {
        self.0.get_or_init(|| cx.new(|_| Activity::default()))
    }

    pub(crate) fn measure(&self, value: &Value, cx: &mut App) {
        let (Some(ticket), Some(done), Some(total)) = (value["ticket"].as_u64(), value["frame"].as_u64(),
            value["total"].as_u64().filter(|n| *n > 0)) else { return };
        self.state(cx).update(cx, |state, cx| {
            let Some(task) = state.pending.get_mut(&ticket) else { return };
            task.detail = format!("{done} / {total} {}", task.unit);
            task.percent = Some((100. * done as f64 / total as f64).floor());
            cx.notify();
        });
    }

    // Same-revision notices update all panes without opening the project or resetting an editor.
    pub(crate) fn project_changed(&self, project: &str, revision: u64, change: &Value, cx: &mut App) -> bool {
        self.state(cx).update(cx, |state, cx| {
            let mut refresh = true;
            if let Some(notice) = change["notice"].as_str() {
                if state.project != project || revision < state.revision
                    || state.notice.as_ref().is_some_and(|(at, _)| *at > revision) { return false; }
                refresh = revision > state.revision;
                state.notice = (!notice.is_empty()).then(|| (revision, notice.to_owned()));
                cx.notify();
            }
            let job = &change["job"];
            if job.is_object() && state.update_job(project, revision, job) { cx.notify(); }
            refresh
        })
    }
}

impl CreationPanel {
    pub(super) fn sync_notice<'a>(&self, cx: &'a App) -> Option<&'a str> {
        let state = self.activity.0.get()?.read(cx);
        if state.project != studio::id(&self.data["project"]) { return None; }
        state.notice.as_ref().map(|(_, message)| message.as_str())
    }

    pub(super) fn start_activity(&self, request: &BusinessRequest, cx: &mut App) {
        let Some(task) = Task::request(self.page, label(&request.params["operation"]), &request.params["args"],
            &self.data["project"]) else { return };
        self.activity.state(cx).update(cx, |state, cx| {
            state.pending.insert(request.ticket, task);
            cx.notify();
        });
    }

    pub(super) fn finish_activity(&self, ticket: u64, cx: &mut App) {
        self.activity.state(cx).update(cx, |state, cx| {
            if state.pending.remove(&ticket).is_some() { cx.notify(); }
        });
    }

    pub(super) fn clear_activity(&self, cx: &mut App) {
        self.activity.state(cx).update(cx, |state, cx| {
            *state = Activity::default();
            cx.notify();
        });
    }

    pub(super) fn sync_jobs(&self, project: &Value, cx: &mut App) {
        self.activity.state(cx).update(cx, |state, cx| { state.sync(project); cx.notify(); });
    }

    fn generating(&self, matches: impl Fn(&Surface) -> bool, cx: &mut App) -> Option<Div> {
        let state = self.activity.state(cx).read(cx);
        if state.project != studio::id(&self.data["project"]) { return None; }
        let task = state.tasks().find(|task| task.targets.iter().any(&matches))?;
        Some(matrix(task.percent, self.palette, cx))
    }

    pub(super) fn image_generation(&self, cx: &mut App) -> Option<Div> {
        self.generating(|s| *s == Surface::Image, cx)
    }

    pub(super) fn node_generation(&self, key: &str, cx: &mut App) -> Option<Div> {
        self.generating(|s| matches!(s, Surface::Node(id) if id == key), cx)
    }

    pub(super) fn clip_generation(&self, sequence: &str, visible: impl Fn(&str) -> bool, cx: &mut App) -> Option<Div> {
        self.generating(|s| matches!(s, Surface::Clip(seq, key) if seq == sequence && visible(key)), cx)
    }

    pub(super) fn activity_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.activity.state(cx).read(cx);
        let (task, count) = state.current(self.page)?;
        let detail = task.detail.clone();
        let title = task.title;
        let value = task.percent;
        let p = self.palette;
        Some(div().w_full().px_4().h(px(32.)).flex_none().flex().gap_2().items_center().overflow_hidden()
            .child(meter("creation-activity".into(), title, value, p, window, cx).flex_1())
            .child(studio::caption(&detail, p).truncate().max_w(relative(0.4)))
            .when(count > 1, |d| d.child(studio::caption(&crate::tr_format!("另 {} 项", "{} more", count - 1), p).flex_none())))
    }
}

pub(super) struct Saved {
    start: Instant,
    title: String,
    _wake: gpui::Task<()>,
}

impl Saved {
    const HOLD_MS: u64 = 1900;

    pub(super) fn new(project: &Value, cx: &mut Context<CreationPanel>) -> Self {
        let name = label(&project["name"]);
        let revision = &project["revision"];
        let title = crate::tr_format!("已保存「{name}」 · 修订 {revision}", "Saved “{name}” · Revision {revision}");
        let start = cx.background_executor().now();
        // Sleep through the hold. A newer receipt drops this wake-up with the old bar.
        let delay = cx.background_executor().timer(std::time::Duration::from_millis(Self::HOLD_MS));
        let wake = cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |_, cx| cx.notify());
        });
        Self { start, title, _wake: wake }
    }
}

impl CreationPanel {
    pub(super) fn saved_bar(&mut self, window: &mut Window, cx: &App) -> Option<Div> {
        let saved = self.saved.as_ref()?;
        let ms = cx.background_executor().now().saturating_duration_since(saved.start).as_secs_f32() * 1000.;
        let forced = self.palette == NativePalette::Contrast;
        let animate = !forced && !cx.reduce_motion();
        let leaving = ms - Saved::HOLD_MS as f32;
        if leaving >= 220. || (leaving >= 0. && !animate) {
            self.saved = None;
            return None;
        }
        let t = if animate { (ms / 150.).min(1. - leaving / 220.).min(1.) } else { 1. };
        let gain = t * t * (3. - 2. * t);
        if gain < 1. || leaving >= 0. { window.request_animation_frame(); }
        let accent = rgb(if forced { 0xffffff } else { crate::theme::SIGNAL_ORANGE });
        let badge = div().size(px(24.)).flex_none().rounded_full().flex().items_center().justify_center()
            .bg(accent).text_color(rgb(0x151311)).text_size(type_px(15.)).font_weight(gpui::FontWeight::BOLD).child("✓");
        let bar = div().id("creation-save-status").role(Role::Status).aria_label(saved.title.clone())
            .flex().items_center().gap(px(10.)).max_w_full().min_w_0().h(px(44.)).pl(px(10.)).pr(px(18.)).rounded_full()
            .when(forced, |d| d.bg(rgb(0)).border_1().border_color(accent))
            .when(!forced, |d| d.bg(crate::controls::content_glass::coating(0x272422, 0., 0., true)).shadow_md())
            .child(badge).child(div().min_w_0().truncate().text_size(type_px(14.))
                .text_color(rgb(if forced { 0xffffff } else { 0xffede0 })).child(saved.title.clone()));
        // Paint above the scroller without occluding its pointer or wheel events.
        Some(div().absolute().top(px(10. + 8. * gain)).left_0().right_0().px_3().flex().justify_center().opacity(gain).child(bar))
    }
}

pub(super) fn job_status(job: &Value) -> String {
    generation_label(percent(&job["remote"]["progress"]))
}

fn generation_label(value: Option<f64>) -> String {
    value.map_or_else(|| crate::i18n::tr("生成中").into(), |n| crate::tr_format!("生成中 · {n}%", "Generating · {n}%"))
}

fn matrix(value: Option<f64>, palette: NativePalette, cx: &App) -> Div {
    use oneiron_ui::effects::motion::Cycle;
    const CYCLE: Cycle = Cycle { period: 4.8, phase: 0. };
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let forced = palette == NativePalette::Contrast;
    let motion = !forced && !cx.reduce_motion();
    let since = *START.get_or_init(|| cx.background_executor().now());
    let title = generation_label(value);
    let scene = gpui::canvas(|_, _, _| (), move |rect, _, window, cx| {
        if rect.intersect(&window.content_mask().bounds).is_empty() { return; }
        let phase = if motion && window.is_window_active() && window.is_visible() {
            window.request_animation_frame();
            CYCLE.angle(cx.background_executor().now().saturating_duration_since(since).as_secs_f64())
        } else { 0. };
        dawn::paint(rect, phase, forced, window);
    }).w(relative(0.9)).max_w(px(dawn::WIDTH)).aspect_ratio(dawn::WIDTH / dawn::HEIGHT).max_h(px(dawn::HEIGHT)).min_h_0();
    div().absolute().inset_0().size_full().overflow_hidden().when(forced, |d| d.bg(rgb(0)))
        .flex().flex_col().items_center().justify_center().gap(px(6.)).child(scene)
        .child(div().id("generation-wave-caption").role(Role::ProgressIndicator).aria_label(title.clone())
            .flex_none().w_full().text_center().text_size(type_px(15.)).line_height(px(22.))
            .text_color(rgb(if forced { 0xffffff } else { 0xffd49e })).child(title))
}

fn meter(id: String, title: &'static str, value: Option<f64>, p: NativePalette, window: &mut Window, cx: &mut App) -> Div {
    let row = div().min_w_0().flex().items_center().gap_2().text_size(type_px(16.)).line_height(px(20.));
    let Some(n) = value else {
        let busy = window.use_keyed_state(format!("{id}-{title}-{p:?}"), cx, |_, cx| Busy {
            since: cx.background_executor().now(), title, palette: p,
        });
        return row.child(busy);
    };
    let text = format!("{title} {n}%");
    row.child(div().flex_none().child(text.clone()))
        .child(style::slider_track(p, Some(n as f32 / 100.), rgb(p.slider_colors().fill))
            .id(id).flex_1().min_w_0().h(px(6.)).overflow_hidden().role(Role::ProgressIndicator)
            .aria_label(text).aria_min_numeric_value(0.).aria_max_numeric_value(100.).aria_numeric_value(n))
}

#[test]
fn jobs_follow_the_project_and_keep_zero_distinct_from_an_unreported_percentage() {
    use CreationPage::*;
    let mut state = Activity::default();
    let mut project = json!({"id":"a","revision":4,"jobs":[
        {"id":"image","input":{"provider":"evolink","kind":"image"},"status":"submitted","remote":{"progress":"0"}},
        {"id":"node","nodeId":"n","input":{"provider":"jimeng-novel","kind":"video"},"status":"submitted"},
        {"id":"old","input":{"provider":"evolink"},"status":"failed","remote":{"progress":"70"}},
        {"id":"error","input":{"provider":"evolink"},"status":"submitted","error":"查询失败"},
        {"id":"ready","input":{"provider":"jimeng-novel"},"status":"submitted","remote":{"ready":"true"}},
        {"id":"lost","input":{"provider":"evolink"},"status":"unknown"}
    ]});
    state.sync(&project);
    let reading = |state: &Activity, surface| state.tasks().find(|t| t.targets.contains(&surface)).map(|t| t.percent);
    let node = || Surface::Node("n".into());
    assert!(state.current(Images).is_none());
    assert_eq!(reading(&state, Surface::Image), Some(Some(0.)));
    assert_eq!(reading(&state, node()), Some(None));
    let update = json!({"id":"node","running":true,"progress":"43.5"});
    assert!(!state.update_job("other", 8, &update));
    assert!(state.update_job("a", 5, &update));
    state.sync(&project);
    assert_eq!(reading(&state, node()), Some(Some(43.5)));
    assert!(state.update_job("a", 6, &json!({"id":"node","running":true})));
    assert!(!state.update_job("a", 5, &update));
    assert_eq!(reading(&state, node()), Some(None));
    assert!(state.update_job("a", 7, &json!({"id":"node","running":false})));
    for page in [Home, Assets, Entities, Images, Video, Nodes, Permissions, Settings] {
        assert!(state.current(page).is_none());
    }
    assert_eq!(reading(&state, node()), None);
    project["id"] = json!("b");
    project["jobs"] = json!([]);
    state.sync(&project);
    assert_eq!(reading(&state, Surface::Image), None);
}

// Only the indeterminate indicator needs frames. Leave the studio and completed jobs at rest.
struct Busy { since: Instant, title: &'static str, palette: NativePalette }
impl Render for Busy {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let forced = self.palette == NativePalette::Contrast;
        let animate = !forced && !cx.reduce_motion() && window.is_visible() && window.is_window_active();
        let seconds = cx.background_executor().now().saturating_duration_since(self.since).as_secs_f64();
        let gain = if animate { ember::RUNNING_PULSE.sample(seconds) } else { 0.5 };
        let text = if animate { self.title.into() } else { format!("{}...", self.title).into() };
        let track = style::slider_track(self.palette, None, rgb(self.palette.slider_colors().fill))
            .flex_1().min_w_0().h(px(6.)).relative().overflow_hidden()
            .child(div().absolute().left(relative(0.76 * gain)).w(relative(0.24)).h_full().rounded_full()
                .bg(rgb(if forced { 0xffffff } else { ember::RUNNING_INK })));
        div().id("creation-busy").flex_1().min_w_0().flex().gap_2().items_center()
            .role(Role::ProgressIndicator).aria_label(self.title)
            .child(crate::composer_view::run_caption(text, 20., seconds, gain, !animate, forced).flex_none())
            .child(track.when(animate, |d| d.child(gpui::canvas(|bounds, window, _| {
                if !bounds.intersect(&window.content_mask().bounds).is_empty() { window.request_animation_frame(); }
            }, |_, _, _, _| {}).absolute().size_full())))
    }
}
