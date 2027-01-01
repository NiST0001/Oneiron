//! Search the local settings catalogue without opening pages or starting reads.
use super::{section_title, settings_navigation};
use oneiron_raytrace_lab::{appearance::visible_targets, panel, panel_layout::{CATEGORIES, sections}};

const ITEMS: [&str; 16] = [
    "个人资料|界面语言|统计显示|显示用时|显示估算费用|新会话位置 · 自动排列到最上面或最下面 置顶 置底|会话预览程度|历史导航条间距|历史导航最大条数|多模态输入|语音服务 · 语音识别 语音合成 音色 字幕 配音 STT ASR TTS Whisper FunASR Piper OpenAI|外部工具 · 即梦 CLI jimeng-novel 可灵 CLI kling Vidu CLI vidu-cli mmx bl pixverse genmedia replicate evolink comfy elevenlabs FFmpeg FFprobe FFplay Git Python 路径 检测版本|迁移旧配置 配置迁移 oneiron oneiron",
    "启动动画 · 百合 聚拢 驻留 消散 方向 速度 持续时间 预览|背景 · 黎明海面 预览|像素动态背景|SVG 背景路径|页面字体 · 界面字体 · Maple Mono NF CN 字体名称或文件路径|代码字体 · Maple Mono NF CN 字体名称或文件路径|Emoji 字体 · Noto Color Emoji 表情 字体名称或文件路径|输入框 · 自动增高 最大可见行数|输入框 · 状态栏运行提示 动态文字 像素动画|画面参数 F12",
    "编译包信息|项目许可证|OFL-1.1 字体许可|版本与本机路径|Oneiron 配置目录|Pi Agent 根目录|检查更新|GitHub Releases|更新日志",
    "主会话模型|模型目录|显示模型|隐藏模型|推理支持",
    "预设 · 极简 标准 关闭技能|内置工具|扩展|技能 Skill|MCP 服务与工具|read 读取文件|bash 执行命令|PowerShell|edit 编辑文件|write 写入文件|grep 搜索文件|find 查找文件|ls 列出目录|codemode|tool_search|oneiron_task 任务|oneiron_ask_user 提问|oneiron_subagents 子代理",
    "获取官方目录|已安装|扩展|技能|主题|提示词|包|手工来源 · npm Git 本地包|安装与移除",
    "后台自动采集|采集并刷新|全局本地账本 · 费用|UTC 年份 日期 月账期|月起始日|项目分布|模型分布|每日明细",
    "显示与隐藏提供商|全开|全关|仅显示已配置模型|登录与登出 · OAuth|API Key 密钥|自定义提供商 ID|Base URL|API 类型 · OpenAI Anthropic Google|模型 ID|上下文窗口|最大输出",
    "会话名称|自动压缩|自动重试|转向消息模式|追加消息模式|立即压缩|导出 HTML",
    "默认模型|思考等级|继承父级|并发|超时（分钟）|轮次|结果字符数",
    "项目信任 · 信任或拒绝项目资源|权限规则 · 读取文件 写入文件 执行命令 网络访问 外部工具|重置本项目规则",
    "提问设置 · 等待时间（分钟）|不自动超时",
    "系统通知 · 会话完成通知|权限提醒",
    "会话快照|会话 ID|会话文件|消息数量|当前模型|诊断摘要",
    "安装与启用创作模块 · 实体 图像 视频|最近项目与作品数量",
    "键盘绑定 · 录入组合键 · 恢复默认",
];

pub(super) type Hit = (usize, Option<&'static str>, &'static str);

// Keep aliases in the index; navigation uses the actual untranslated control key.
pub(super) fn target(page: usize, label: &'static str) -> &'static str {
    let key = label.split(" · ").next().unwrap();
    match (page, key) {
        (0, "历史导航条间距") => "历史导航条间距（px）",
        (0, "迁移旧配置 配置迁移 oneiron oneiron") => "配置迁移",
        (1, "输入框") if label == key => "调整对象 · 输入框",
        (1, "输入框") if label.contains("运行提示") => "状态栏运行提示",
        (1, "输入框") => "最大可见行数",
        (1, "SVG 背景路径") => "本机 SVG 路径",
        (1, "像素动态背景") => "背景",
        (1, "画面参数 F12") => "画面参数",
        (1, "强调色") if label.contains("选区") => "界面配色",
        (1, "页面字体") => "界面字体",
        (2, "OFL-1.1 字体许可" | "项目许可证") => "第三方声明与字体许可",
        (2, "编译包信息") => "版本与本机路径",
        (2, "GitHub Releases") => "检查更新",
        (3, _) => "模型目录",
        (4, "内置工具") => "编码工具",
        (4, "技能 Skill") => "技能",
        (4, "MCP 服务与工具") => key,
        (4, "PowerShell") => "powershell",
        (4, _) => key.split_whitespace().next().unwrap(),
        (5, "手工来源" | "安装与移除") => "手工来源",
        (5, "已安装") => "已安装",
        (5, _) => "获取官方目录",
        (7, "自定义提供商 ID") => "提供商 ID",
        (7, "API 类型") => "接口类型",
        (7, "模型 ID") => "模型 ID（逗号或换行分隔）",
        (7, "API Key 密钥" | "登录与登出") => "登录与登出",
        (9, "继承父级") => "思考等级",
        (10, "项目信任") => "项目资源信任",
        (10, _) => "项目权限",
        (11, _) => "等待时间（分钟）",
        (12, "系统通知") => "会话完成通知",
        (12, _) => "系统投递",
        (14, "最近项目与作品数量") => "最近工程数量",
        (14, _) => "创作工作台",
        (15, "键盘绑定") => "快捷键",
        (15, _) => label,
        _ if page == 1 && !ITEMS[1].split('|').any(|item| item == label) => label,
        _ => key,
    }
}

pub(super) fn results(business: bool, query: &str) -> Vec<Hit> {
    let query = query.to_lowercase();
    let mut hits = Vec::new();
    for &(index, group) in settings_navigation(business) {
        let title = section_title(index);
        if query.is_empty() {
            hits.push((index, group, title));
            continue;
        }
        if index == 0 {
            for (section, label) in oneiron_native_dev::p4_preferences::general_fields() {
                let key = format!("{title} {section} {label} {} {} {}", crate::i18n::tr(title),
                    crate::i18n::tr(section), crate::i18n::tr(label)).to_lowercase();
                if query.split_whitespace().all(|word| key.contains(word)) {
                    hits.push((index, None, label));
                }
            }
        }
        let mut add = |label: &'static str| {
            let aliases = match label {
                "个人资料" => "昵称 头像 profile avatar nickname",
                "界面语言" => "English language 中文",
                "多模态输入" => "优先原生输入 自动转换 视觉理解模型 提供商 图片 视频抽帧数 音频 语音服务 PDF 最大页数 FFmpeg pdftotext native auto convert vision model provider images video frames audio pages",
                "界面配色" => "主题 颜色 色盘 色相 饱和度 明度 HSV 灯光 强调色 选中文字 图标 HEX theme colors accent lighting icons",
                _ => "",
            };
            let key = format!("{title} {label} {} {} {aliases}", crate::i18n::tr(title), crate::i18n::tr(label)).to_lowercase();
            if query.split_whitespace().all(|word| key.contains(word)) {
                hits.push((index, None, label));
            }
        };
        ITEMS[index].split('|').for_each(&mut add);
        if index == 15 {
            drop(add);
            let (bindings, _) = oneiron_native_dev::shortcuts::snapshot();
            let terms = query.replace('+', "-");
            for &(group, rows) in oneiron_native_dev::shortcuts::GROUPS {
                for &(id, label) in rows {
                    let current = bindings.get(id).map_or(id, String::as_str);
                    let key = format!("{title} {group} {label} {id} {current} {} {} {}", crate::i18n::tr(title), crate::i18n::tr(group), crate::i18n::tr(label)).to_lowercase();
                    if terms.split_whitespace().all(|word| key.contains(word)) {
                        hits.push((index, None, label));
                    }
                }
            }
        } else if index == 1 {
            for label in ["背景模糊", "导入程序化壁纸", "移除当前壁纸", "界面配色", "强调色 · 选区 · 灯光", "文字与图标", "控件与状态灯", "消息与附件灯"] { add(label); }
            for role in crate::theme::Role::ALL { add(role.title()); }
            crate::dot_background::ui::landscape_names().for_each(&mut add);
            for category in CATEGORIES {
                add(category.label());
                for section in sections(category) {
                    add(section.label);
                    for &control in section.controls { add(panel::label(control)); }
                }
            }
            for (_, _, name) in visible_targets() { add(name); }
        }
    }
    hits
}

#[test]
fn settings_search_respects_navigation_and_indexes_renderer_fields() {
    for index in 0..ITEMS.len() {
        assert!(results(true, section_title(index)).iter().any(|hit| hit.0 == index));
    }
    for (query, expected) in [
        ("背景模糊", "背景模糊"), ("反光曝光", "反光曝光(EV)"), ("Maple Mono NF CN", "界面字体"), ("代码字体 Maple", "代码字体"),
        ("最大可见行数", "最大可见行数"), ("状态栏 像素动画", "状态栏运行提示"),
        ("历史导航条间距", "历史导航条间距（px）"), ("新会话 最下", "新会话位置"),
    ] {
        let (page, _, label) = results(true, query)[0];
        assert_eq!(target(page, label), expected);
    }
    assert_eq!(target(1, "输入框"), "调整对象 · 输入框");
    assert_eq!(target(4, "MCP 服务与工具"), "MCP 服务与工具");
    assert_eq!(results(true, "English language")[0].0, 0);
    assert_eq!(results(true, "多模态 抽帧")[0].2, "视频抽帧数（1–32）");
    assert_eq!(results(true, "外部工具 FFmpeg")[0].2, "FFmpeg");
    assert!(results(false, "自动压缩").is_empty());
    assert!(results(false, "创作").is_empty());
    assert_eq!(super::section_destination(results(true, "创作 视频")[0].0), Some(super::Destination::Creation));
    assert_eq!(results(true, "快捷键 Ctrl+Shift+F9")[0].0, 15);
    assert_eq!(results(true, "新会话 最下")[0].0, 0);
    assert_eq!(results(true, "子代理 并发")[0].0, 9);
    assert_eq!(results(true, "base url")[0].0, 7);
    for term in ["守望者", "金鱼", "钟塔", "导入程序化壁纸"] {
        assert_eq!(results(true, term)[0].0, 1);
    }
    assert_eq!(results(true, "状态栏 像素动画")[0].0, 1);
    assert_eq!(results(false, "字体")[0].0, 1);
    assert_eq!(results(true, "强调图标")[0].0, 1);
    assert_eq!(results(false, "色盘")[0].0, 1);
    assert_eq!(results(false, "发送 灯光")[0].0, 1);
    assert_eq!(results(false, "Maple Mono")[0].0, 1);
    assert_eq!(results(false, "Noto Color Emoji")[0].0, 1);
    assert_eq!(results(true, "背景模糊").len(), 1);
    assert!(results(true, "反光曝光").iter().any(|hit| hit.0 == 1));
}
