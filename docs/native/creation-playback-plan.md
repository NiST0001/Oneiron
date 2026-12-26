# 创作视频播放器：自研方案与实施交接

**进度**：P01–P09、P11、P12 已有离线记录，P10 已取消，P13 完成部分实窗核对。后续定位预热、共享像素和解码缓冲复用见[播放效率对照](creation-verification.md#共享帧与定位续播)。#20–#28 的音频定位、按帧调度、连续拖动、设备保留、探测与区间缓存、直接采样和自动选解码器见[最新离线记录](creation-verification.md#播放调度与复杂区间缓存)。下文保留最初的设计和验收目标，当前状态以 `oneiron_task` 和实测记录为准。

## 给接手模型

1. 读取 `oneiron_task list`，保留现有编号。每次只接一项前置已完成的任务，先读本节、对应 P 节和该项验收样例。在任务详情里写回改动路径、实测结果、未验项和下一步。只做规划时沿用这份文档。
2. 先看 `git status --short`，保留已有改动。规划时 `native/gpui/src/creation/panel.rs`、`AGENTS.md` 和创作文档已有未提交改动。遵守 [开发约定](../../AGENTS.md#工作与授权)，修改前读[创作契约](../feature-contracts.md#gpui-创作工作台)和[时间线与监看](creation.md#时间线与监看)。测试、构建、设备、GUI、新依赖和安装按用户授权分别执行；默认无窗口，素材用临时合成样例。
3. 先读[离线对照与实窗记录](creation-verification.md#播放器离线收口p12)，按未验项接续。普通时间线保持 `livePlan`。符合条件的长片 4K HEVC SDR 文件按平台尝试 CUDA、D3D11VA 或 VideoToolbox。当前设备收据限 Linux NVIDIA。Vulkan 多轨合成仅在主动开启后使用，详见[视频操作](creation.md#视频操作与-ai-协作)。
4. 本文中的类型、字段和新文件名是建议。已有同职责实现优先复用；别为后续阶段提前铺空接口。源码行为变化后同步对应契约与文档。阶段间通过小范围入口选择新旧路径，验证完成后清掉临时双跑和开关。

**接续顺序**：同一会话中，任务 #2–#14 依次对应 P01–P13。若换了会话，按下表恢复依赖。只需读对应任务、公共行为和相关样例，按入口查源码。

| 交付 | 前置与建议顺序 | 可停下交付的成果 |
|---|---|---|
| 播放基础 | P01 → P02 → P03 → P04 → P05 | 有可比基线，少等待、少做过期帧、重复寻帧可复用 |
| GPU 显示 | P02 后可做 P06；P05 与 P06 完成后做 P07 | RGBA 直传稳定纹理，多机位免整帧裁图 |
| YUV 传输 | P06 后可做 P08；P07 与 P08 完成后做 P09 | 支持的 SDR 文件按平面上传与转色 |
| 硬解 | P09 → P11 | 按目标设备单独出结论 |
| 验收 | P09 → P12 → P13；P11 缺设备时可先验其余路径 | 对照报告，区分离线、硬解和实窗证据 |

## 方案取舍

- **自研**：Rust 播放会话、帧时钟、寻帧与缓存、画面调度、GPUI 视频纹理、WGSL 色彩转换和常用剪辑预览。复用现有窗口、设备、队列、控件和 Node 时间线语义。
- **复用**：本机 FFmpeg 负责解封装、软件解码、调用硬件解码器和复杂滤镜，现有 FFplay 先负责出声。首版沿用外部程序和当前锁定依赖。暂缓引入 mpv、FilmCraft 代码、libav 链接、自写 H.264/HEVC 码流解码器及跨平台原生音频库。
- **边界**：只优化创作中的本机播放。保持工程格式、导入、素材代理、原件导出、取帧、精确预览、示波、跟踪、分镜预演、悬停缩略图、录音、生成与费用流程。视频壁纸和基础版继续走原入口。连续像素和 PCM 留在本机媒体进程、Rust 与 GPU 之间；业务通道只交付配方和元数据。
- **分别记账**：GPU 贴图、GPU 色彩转换、GPU 合成、硬件解码是四件事。FFmpeg 经 `hwdownload` 交付像素仍有显存回读，进程管道和 `queue.write_texture` 仍有拷贝。首版目标是少搬数据，零拷贝另立项目。

## 先看哪条链路

下文 `R` = [`native/gpui/src/`](../../native/gpui/src/)，`V` = [`R/creation/video/`](../../native/gpui/src/creation/video/)，`G` = [`native/gpui-wgpu/src/`](../../native/gpui-wgpu/src/)，`N` = [`src/main/creation/`](../../src/main/creation/)。按符号定位，以接手时源码为准。

| 场景 | 现有入口与成本 | 第一观察点 |
|---|---|---|
| 全屏原件、节点历史 | `R/creation/assets/viewer.rs`、`nodes/history.rs` → `ResultPlayer`（即 `V/playback.rs::Playback`）→ `Source::result`。带标签的文件通常走 `start_monitor`；缺色彩标签且尺寸已知时走 `start_composite`，可含 WebM Alpha。原件按实际尺寸解码 | 4K 数据量、CPU 转色、图片图集、第一帧等待 |
| 剪辑实时监看 | `V/monitor.rs::live_owner/live_reply` → `R/creation/hover.rs::request_live` → `N/workspace.ts::playback.live` → `N/render.ts::livePlan`。通常先按工程尺寸合成，末端才缩至长边约 960，竖屏同理。合成入口直接接收宽高和滤镜图，省去每次 ffprobe | 配方等待、整幅滤镜、后段起播、混音首报 |
| 代理与预渲染 | `N/proxies.ts::withProxies` 在编排前替换素材路径。手动「预渲染」经 `renderPlayback` 生成整片缓存，播放该文件才走 `Movie::Cached`；普通编辑不会主动重编码整片 | 分别测素材代理、整片缓存、原件；缓存命中与启动解码分开 |
| 多机位 | `livePlan` 按机位数缩小各视图，用 `vstack` 输出同 PTS 画面带；`render_frame` 先转 BGRA 再逐机位裁图。`V/compositions.rs` 的机位卡与节目同时使用图像 | 共用一张纹理和子区域，保所有可见机位同步 |
| 公共播放 | `R/background_video.rs::decode` 用 8 KiB 暂存块、非阻塞管道、`showinfo` 配对和单槽通道。`V/playback.rs::play_pass` 约每 5 ms 检查一次，`render_frame` → `MediaPreview::into_bgra` → 新 `RenderImage`。`G/wgpu_atlas.rs::swizzle_upload_data` 再复制，部分格式再换通道 | 生产、等待、丢弃、渲染分段量；UI 刷新次数与实际视频帧数分开 |
| 声音 | `V/playback/audio.rs::Transport`：文件走 FFplay；实时走独立 FFmpeg 混音 → WAV → FFplay。`Reports` 从 `M-A:` 锚定主时钟；静音时用单调时钟。`N/mix.ts` 的效果、延迟和总线可能依赖前文 | 首图、音频首报、首次前进分开；测长片后段静音与有声差异 |

**带宽量级**（只计一道紧密排列的有效载荷，十进制 MB/s，非跑分）：

| 宽高和帧率 | RGBA8，4 B/px | 8 位 4:2:0，1.5 B/px |
|---|---:|---:|
| 960×540 @ 30 | 62.2 | 23.3 |
| 1920×1080 @ 60 | 497.7 | 186.6 |
| 3840×2160 @ 30 | 995.3 | 373.2 |

同尺寸下 4:2:0 减少 62.5% 的**有效传输字节**。实际速度还取决于解码、合成、读写、排队及 GPU。尤其要避免把已合成的小画面再压成 4:2:0，或为小监视器搬运整幅 4K 原件。

## 统一数据流和行为

```text
播放 / 暂停 / 拖动 / 逐帧
    → Playback：所选源、最新目标、当前会话、已显示帧
    → 本地文件或 Node 交付的配方 → FFmpeg worker → 带 PTS 的共享帧
    → 按主时钟选帧 / 命中静帧缓存 → 同一份帧 + 视图区
    → gpui-wgpu 视频纹理 → GPUI 原有彩色图片批次 → 窗口
音频：文件 / 已保存混音 → FFmpeg PCM + 可用的系统 SDL2，或 FFplay → Transport → 选帧
```

- **身份分三层**：配方身份保持 `(projectId, revision, sequenceId, useProxies, compositionId, start)`；原件按当前打开的素材及实际文件区分。一次 `Visit` 负责一次播放意图和实际资源，旧请求只收尾。像素身份沿解码源 `source + sequence`；原地重播或倒寻时，按当前意图和帧身份决定是否更新纹理，序号只在所属解码源内比较。播放中收到无关任务的新修订，沿当前已接纳配方播完；新寻帧、重播按新修订读取。
- **时间**：时间线用整数帧与 `fps/fpsDen`；媒体保留 `pts × time_base`。时钟比较从同一原点换算，避免逐帧累加取整毫秒。`seek_seconds` 的半帧偏移只用于文件 CFR 定位。原件的变帧率、非零首 PTS 要与时间线分开；文件平均帧率仅作估计。`VideoClock` 的首 PTS 锚点和壁纸行为保持。
- **交互**：播放中时钟决定哪帧到期，`video.cursor` 随实际采用的节目帧前进；拖动时游标立即到请求位置。拖动中的旧画面仅作同源过渡，松手、键盘逐帧和首次起播要拿到目标帧。暂停保最后采用画面，继续从该帧起播；末端再播回片头。界面出点包含末帧，内部循环 `[in, out+1)`，单帧区间走静帧。切台记切用点击时的父帧，声音沿已保存的混音。全屏与节点历史保留各自的播放／停止语义。
- **生命周期**：复用 `Playback.active/target`、`Jobs`、`Retained`、`VideoSource::finish_blocking` 和 `R/glass_window/shutdown.rs`。UI 发停止意图，后台等实际进程、管道、worker 和 GPU 收尾。切视频、离页、关创作、关独立全屏窗、退出各按原作用域释放。保留真实未知资源的现有处理。禁止额外常驻播放器窗口、后台全局解码池和每帧业务 RPC。

## 实施任务

### P01 建立播放基线

**入口**：`R/background_video.rs`、`V/playback.rs`、`V/playback/audio.rs`、`V/monitor.rs`、`G/frame_profile.rs`。先用原通路取数，再优化。参考[既有验收](creation-verification.md#监视器与专项核对)；历史 96×64 的寻帧数据只适用于那个样例。

- 用测试夹具或显式诊断汇总，正常运行无逐帧日志。串起按键／拖动 → 配方返回 → probe/解码启动 → 首对完整像素和 PTS → 音频首报 → UI 采用 → 首次绘制提交。`present` 返回只代表主机交帧；无窗口只报实际到达的阶段。复用现有 `ONEIRON_FRAME_PROFILE` 时标清窗口尺寸和支持范围。
- 每段记总耗时、首帧、P50/P95、父进程及媒体子进程 CPU 时间、峰值 RSS、视频上传字节与次数、进程启动次数。分列解码输出、到期前淘汰、显示槽被覆盖、实际提交的唯一帧、重复绘制。区分管道空等和队列已满，FFmpeg 解码与滤镜用相同输入的独立对照估算。
- **交付**：在 `docs/native/creation-verification.md` 另开播放器对照小节，保存可重复的临时样例生成方法、命令、机器和结果表，指出最大耗时段。低分辨率正确性与目标分辨率性能分栏。实测缺项写明原因，后续沿用同一口径。

### P02 分离播放帧与 GPUI 图片

**入口**：`R/background_video.rs::VideoFrame/Stamps`、`V/playback.rs::Source/Movie/Output/render_frame`。先做等价改造。

- 播放内部使用一份共享帧和轻量视图：`帧 = 源序号 + PTS/时基 + 实际宽高 + 格式 + 平面布局 + 拥有的像素`，`视图 = Arc<帧> + 源像素矩形`。优先移动现有 `Vec` 到共享所有者，避免为了共享再复制像素。先支持 RGBA8，后续再加 I420/NV12。壁纸仍暴露原 `VideoFrame.rgba` 及原时钟，复用同一管道与时间戳解析。
- `Output` 存待显示帧。过渡时让旧适配器消费原 `Vec`，缓存其 `Arc<RenderImage>`；P07 切换后再改为缓存共享像素。一个目标只保留一种帧载荷。区分普通原件、预渲染文件、实时配方、纯音频，尤其注意 `Source::result` 也会构造 `Movie::Composite`。显示端暂保 `view(angle)`，避免一次改完所有调用方。
- **验收**：原有 RGBA 顺序、时间戳、暂停后保图、旧回执退出、三机位同帧和纯音频一致。基础版与创作版都可独立编译。统计证明共享过程没有新增长驻整帧副本。

### P03 降低解码管道开销

**入口**：`R/background_video.rs::CompositeInput::command/run_worker/decode_rgba/decode/wait_pipes`。每个改动分开对照，先拿出一项有实测收益的改进。

1. 创作画面试 `showinfo=checksum=0`，保 `n/pts/time_base/fmt/s`。把 stdout 直接读入可复用帧缓冲剩余区；stderr 独立小块解析。连续可读时先推进数据，同时排空诊断，减少每 8 KiB 一次的额外复制和系统调用。保短读、半帧、错位、背压、EOF 和停止处理。
2. 完整帧配对后立即尝试交付。当前 `pending`/满槽与 `wait_pipes` 的 20 ms 等待可能错过消费者释放，先量化再让消费和停止唤醒生产者。媒体数据未就绪时继续等管道。保 Unix 非阻塞与 Windows `PeekNamedPipe` 语义。
3. 分开测单文件解码线程、简单滤镜线程和多输入合成线程。对照现值、少量线程和自动值，按帧时与整机 CPU 选择；多路输入避免各自占满核心。`-threads:v 1` 在输出端控制 rawvideo，与输入解码分开处理。`CompositeInput::command` 还供混音使用，选项仅作用在对应视频路径。

**验收**：同样例画面、PTS 和顺序一致；慢消费者、暂停后退出、播放中切源均能收尾。报告读取次数、每帧 CPU、排队延迟与真实吞吐；保留有收益的调整。

### P04 按主时钟选帧

**入口**：`V/playback.rs::play_pass/receive_frame/launch`、`V/playback/audio.rs::Transport`、`R/video_clock.rs`。优先在创作端做选帧，保持壁纸逐帧行为。

- 复用 `VideoSource` 的下一帧槽。首帧确认后启动时钟；正常顺播取已到期的最新一帧，保留第一帧未来帧。被更近帧替代的旧帧在换通道、裁图、上传前淘汰。参考帧解码仍归 FFmpeg。暂停、静帧、起点和循环边界单独处理，时钟追赶时也要处理停止和末帧。
- 以帧到达、下一 PTS、音频报告和用户动作驱动唤醒，先处理实测导致迟到的固定轮询。后台与 UI 只保留最新待显示帧，UI 同步给当前屏幕帧安排一次更新；静止时停止视频专属续帧。创作其他动画保持原时钟。
- **验收**：以可控时钟喂入 0/33/67/100 ms 的帧，时钟在 80 ms 时应采用 67、保留 100；首帧与逐帧精确，VFR 无提前显示。模拟音频首报晚、静音、恢复、设备失败、UI 阻塞和 EOF；音频失败提示后继续静音播放。分开报告渲染落后与解码供给不足。

### P05 加速拖动和重复定位

**入口**：`R/creation/video.rs::VideoState::seek/stop_motion/switch`、`V/monitor/transport.rs::scrub_program`、`V/timeline/drag.rs::drag_input`、`V/monitor.rs::movie/live_owner`。现有 `seek` 先 `stop`，要把同源重定位与真正离开分开。

- 预览事件只更新最新意图，复用宿主帧合并鼠标移动；松手即提交最终精确目标，即使帧号和最后一次 Preview 相同。拖动期间只显示同源可用画面，错误、换源及实际停止沿原行为处理。保留 `hover.wire` 原请求票据，让旧读完成后直接接最新目标。
- 先缓存已解码的精确静帧和近期播放帧，沿同一播放器按实际字节回收最久未用帧。容量由 P01 尺寸、内存和命中率确定，单张超预算仍正常播放。文件按实际来源、媒体状态、格式和目标帧索引；实时还要匹配原配方身份及目标帧。切项目、改修订、换机位或代理、重建代理、重连与覆盖原件时沿原失效处回收。一次 `Visit` 的迟到结果禁止覆盖下一次意图。
- **CLI 限制**：当前 rawvideo stdout 只能往前读。先做缓存命中和同目标复用；相邻前进可在仍存活的同一文件解码会话内顺读，超出可复用范围再按原 `-ss` 启动。后退未命中和新起点的实时配方按原入口处理。缓存图像仅用作显示，播放仍需正确的解码位置和音频锚点。真正的任意 GOP 跳转留给可 seek 的解码后端。
- **验收**：`80→230→7` 最终只落 7；键盘前后逐帧正确；已缓存的同位置静帧零新进程。记录手势事件数、配方请求数、spawn 数、缓存峰值及松手到精确帧 P95。暂停保图，离页和关窗无遗留播放任务。

### P06 在现有 GPUI 后端打通视频纹理

**入口**：[本地后端说明](../../native/gpui-wgpu/README.md)、`G/gpui_wgpu.rs`、`G/wgpu_atlas.rs`、`G/wgpu_renderer.rs`、`G/shaders.wgsl`。先用两帧合成色块证明可行，再接业务。创作专有实现可由应用 `creation` 转发本地后端 feature，基础版无视频纹理分配。

- GPUI 锁定版本中 `Window::paint_surface` 限 Apple，当前 wgpu 的 `PrimitiveBatch::Surfaces` 为空。优先沿 `Window::paint_image` → `PlatformAtlas::get_or_insert_with(AtlasKey::Image)` → `PolychromeSprites`，保留绘制顺序、内容裁剪、透明度和玻璃重放。禁止在窗口最顶层另画一块覆盖菜单的视频。
- 建议在本地 `gpui-wgpu` 补丁封装窄 `paint_video` 调用：每个实际播放槽持有 GPUI 分配 ID 的稳定小 `RenderImage` 作为键，调用 `paint_image` 期间把该键和真实帧短暂关联。`WgpuAtlas` 在普通静态图片缓存命中前识别这个键，给出真实尺寸的独占彩色 tile，排入新帧引用；普通图片走原逻辑。尺寸与适配用真实视图，别按键图片布局。优先采用现有窗口作用域，避免跨窗全局「当前帧」或伪造 Atlas ID。若该桥接无法保持回放顺序，先报告具体障碍，保留旧显示。
- 纹理沿所属 atlas 的设备、队列及 generation 管理。初版 RGBA 字节直接写 `Rgba8Unorm`，纹理视图交给原彩色批次。相同尺寸复用，输出格式或设备改变时重建。普通图集的 `swizzle_upload_data` 和逐帧 `drop_image` 只留在旧图片路径。`before_frame` 在重放和主画面都可调用：同一帧先准备一次，重复采样。按原 `remove/clear/handle_device_lost` 回收；窗口销毁和槽替换时释放稳定键。
- **验收**：同尺寸红→蓝→重复蓝只更新两次，暂停重绘零上传，缩放窗体复用源纹理。检查半透明、遮挡、变尺寸、两播放器、关一窗、资源重建及普通图片。离屏可测像素，生产路径无读回。先证明本阶段可独立绘制，再迁移调用方。

### P07 统一各播放视图与多机位

**入口**：`V/playback.rs::view/result_frame/retain_image`、`V/monitor.rs`、`V/compare.rs::camera`、`V/compositions.rs`、`R/creation/assets/viewer.rs`、`R/creation/nodes/history.rs`。

- 同一视频绘制组件先接全屏，再接节点历史、节目和机位卡。用原有 GPUI `canvas` 的实测矩形做等比完整显示。纯音频、静态封面、变换拖控、生成中占位与图片预览保持。播放槽标识由窗口和播放器实例共同确定。
- `vstack` 整带只上传一次。第 i 机位取 `[0, i*viewHeight, width, viewHeight]`，用真实源矩形和 `paint_image` 的 `bounds/image_bounds` 映射子图；核对半像素、线性采样串色及极窄卡片。切台只改取样区；整带超设备尺寸时保留原分图方式。所有视图共享同一时刻的帧。
- **验收**：三路独立编码帧号的色块在节目和按钮上逐帧一致，暂停改切、实时记切和保存均正确。重复绘制、换机位无重复整幅上传；常规播放无逐帧新建 GPUI 图片、CPU 通道交换及 `crop_imm().to_image()`。复核独立全屏关窗、面板并排及壁纸并行。

### P08 完成 GPU 的 SDR 色彩转换

**入口**：`G` 下视频纹理模块及独立 WGSL，参考 `N/color.ts` 和旧 CPU 输出。此项先用合成平面，不改真实解码选择。

- 首个格式 I420：Y、U、V 三个 `R8Unorm` 平面；NV12 用 Y + `Rg8Unorm`，等硬件路径需要时再接。每个平面明确宽、高、stride、offset，按实际行距上传。用同一设备的小型渲染通道转入 P06 的显示纹理；在本帧首次采样之前完成，重放和主画面共用。先复用单张输出纹理，测到争用再讨论轮换。
- 首版限已确认的 8 位、无 Alpha、逐行、方向和色度位置明确的 SDR 4:2:0。按 `tv` / `pc` 分别展开量程，按 BT.709 矩阵得到 R′G′B′；BT.709 传递函数先还原线性再编码 sRGB，已是 sRGB 的沿原编码。目标是原 GPUI 图片期待的 sRGB 码值，保留 `blend_color/attachment_rgb` 的重放逻辑。已有 `shaders.wgsl` 的固定 `ycbcr_to_RGB` 常量缺这些语义。旧 FFmpeg 输出作为比较基准，发现偏色先对照实际滤镜协商结果。
- 以 8 位整数码值为例：限幅 `Y′=(Y−16)/219`，`Cb=(U−128)/224`，`Cr=(V−128)/224`；全幅亮度用 `Y/255`，色差分母用 255。BT.709 取 `R′=Y′+1.5748Cr`、`G′=Y′−0.187324Cb−0.468124Cr`、`B′=Y′+1.8556Cb`。`Unorm` 采样值已归一化，量程转换只做一次。以**管道实际输出**的量程为准，特别检查全幅源的像素格式协商。
- **验收**：黑白、灰阶、饱和色、肤色、细边、非紧密行距与色度相位。建议平坦色块逐通道绝对差 ≤ 2/255，边界单列误差图和 P99，排查偏移。单测矩阵和离屏最终像素分别核；缺硬件证据时保原路径为默认。

### P09 让原件和整片缓存传输 YUV

**入口**：`R/background_video.rs::probe_info/run_worker/Stamps/decode_rgba`、`V/playback.rs::Source::result/Movie::video`。只对经确认的文件走新格式。

- 利用原有 ffprobe 补齐实际像素格式、范围、矩阵、传递函数、原色、Alpha、场序、旋转和色度位置。工程 `asset.color` 仅是线索；代理可能已改尺寸或编码。只有 P08 已覆盖的文件请求 `yuv420p`，匹配 `showinfo` 与真实 plane 长度，原始 PTS、音频定位和 EOF 配对保持。保留旧 RGBA 路径接收未知标签、透明 WebM、特殊解码器、高位深、其他采样格式及复杂合成；原本未支持的 HDR 等沿现状。
- 不向已有 RGBA 合成结果追加有损 RGB→YUV→RGB，也别让普通图片或壁纸受创作选择影响。符合条件的 1080p 每帧有效字节由 8,294,400 降到 3,110,400，GPU 转换输出和视频输入纹理另算显存。
- **验收**：同输入同 PTS，对照原文件播放路径与 P08 色卡；非零起点、分数帧率、VFR、无标签和透明素材分别测。报告每秒管道和上传字节、转色耗时与 CPU 变化；现有缓存静帧和代理播放仍有效。

### P10 绕过简单时间线的全尺寸合成（已取消，仅留原案）

**入口**：`N/render.ts::localSequence/timeline/renderPlan/livePlan`、`N/retime.ts::videoRetime`、`N/color.ts`、`N/proxies.ts`、`V/playback.rs::Plan`。重点是减少全尺寸画布和叠层成本。

- 在 Node 同一次 `playback.live` 内按**整个剩余播放范围**判断：一条连续可见视频完整覆盖、正常速度、无变换与淡入淡出、无字幕/特效/过渡/透明/多机位、且适配尺寸与像素比例可等价。首版先做同画幅方形像素源，纯剪切、多段和空隙沿原图。保留原 `live.video`、混音及 owner，可选附带紧凑的 `direct` 配方；旧字段缺省可用。Rust 只按声明执行，跳过 FFmpeg 字符串逆向分析。
- 复用已有时钟重采样、seek 预卷、源偏移与绝对 `setpts`。先复用 RGBA 和原色彩转换，仅去掉黑底和空叠层；再对色彩与缩放验证通过的子集采用 P09。输出遵循 `monitorSize`，大源优先在进入管道前缩小。检查代理实际宽高、变帧率、音频早于视频及首尾 trim。复杂配方与 `filePlan`、导出、精确预览保持原样。
- **验收**：同一工程逐帧比对原 `livePlan`，纯裁切从中间起播对齐，音频配方一致；后半段新增字幕或图层时整段回原图。对照 `tests/unit/creation/timeline/live.test.ts`、`retime.test.ts`、`media/proxy-parity.test.ts`。若差异或带宽增加，缩窄适用范围。

### P11 验证本机硬件解码

**入口**：`V/playback.rs::helper/Movie::video`、`R/background_video.rs` 的创作视频命令。先做本机一个后端的一条真实文件路径，在 P09 软件 YUV 上对照。测试机器、媒体工具和驱动以实际获准环境为准。

| 目标 | FFmpeg 候选 | 先确认 |
|---|---|---|
| Linux | Intel/AMD VA-API 或 NVIDIA CUDA/NVDEC | 实际 render node 或 CUDA 设备、驱动与 FFmpeg 支持 |
| Windows | D3D11VA | 解码设备与当前 Vulkan 界面是独立路径 |
| macOS | VideoToolbox | 解码会话与当前 Metal 界面是独立路径 |

- 先 H.264 8 位 SDR，再按素材需求测 HEVC。输入选项放到对应 `-i` 之前。显式选硬件帧的后端按实际可用格式做一次 `hwdownload`，常见 NV12 直送 P08；已输出系统内存的后端跳过下载。分别记录 FFmpeg 实际选用的解码器、硬件帧格式、回读与输出格式。仅凭 `-hwaccels`、命令成功或 GPU 总占用无法证明硬解生效。
- 先以显式实验选择启动；编译支持、驱动可用、该媒体实际命中、性能改善分四项记录。缺支持时沿软件通路；硬件初始化失败与普通媒体错误分开，保原错误和实际收尾，避免循环重启。保原 helper 路径、环境与特殊 codec 选择。无跨平台证据时，仅在实测覆盖范围内建议启用。
- **验收**：同素材、同窗口、同输出分辨率比较首图、稳态 CPU、上传、解码引擎、丢帧和色彩。只有明确减少 CPU 或丢帧且画面和同步达标才建议默认启用。无可用设备时写明缺口，继续独立的软件/GPU 验收。

### P12 收口离线性能与兼容性

按下方矩阵重跑本轮涉及的最小集合，原路与新路同机对照。汇总 CPU、内存、GPU、进程数和像素结果，区分已实现、实测、未覆盖和保留原路的场景。核对 `creation` 开关与基础版、后台收尾、选装体积和开发说明。更新 [创作说明](creation.md)、[验收记录](creation-verification.md)、[后端说明](../../native/gpui-wgpu/README.md)与相关契约，旧记录留原范围。P11 硬件结果单列。

### P13 核对实窗与实体音频

另获用户授权后，用临时工程验证全屏、节点、剪辑台、并排、菜单遮挡、连续拖动、循环、切台、关窗和切换模块。实际显示延迟和扬声器同步用同一时刻的闪光/提示音验证，`M-A:` 与 `present` 返回仅作定位辅助。若只验证一个平台，逐一列清其他平台未验范围。禁止为本任务自动打开业务资料或调用生成服务。

## 验收样例和决策规则

**少做重复测试。** 每项优先沿原有测试补一条针对性回归，性能样例集中在 P01/P12。下列是建议目标，先在 P01 固定机器、驱动、构建配置、FFmpeg 版本、窗口尺寸、刷新率、视频规格及预热方式，记录原始值，再决定是否调整。

| 样例 | 操作与判据 |
|---|---|
| S1 时序 | 复用 `V/playback.rs` 中 96 帧、30000/1001、GOP 30 的夹具。按 `0,87,1,29,30,31,60,95,47,8` 定位，重复拖动并松手；新旧路径目标帧号、PTS、首尾和循环完全一致。缓存命中静帧零启动，建议命中到 UI 采用 P95 ≤ 两个显示周期 |
| S2 吞吐 | 临时生成带明确 BT.709 标签的 1080p60 H.264 与 4K30 H.264/HEVC，分别测全屏、节点、整片缓存，静音和有声分开。固定相同机器和输入分别取至少三段稳态样本，报告中位数和尾延迟。目标：足够刷新率下 1080p60 稳态按期提交 ≥99%；4K30 单列，含硬解命中证据 |
| S3 时间线 | 单轨 1080p/4K 源→长边 960，含从后段起播；再测字幕、变速与倒放、透明图、三机位、离线代理。以 `live.test.ts`、`long-edit.test.ts` 和 `V/compositions/record.rs` 为参考。原件导出和精确预览语义保持，双路混音与机位对齐 |
| S4 同步与收尾 | `V/playback/audio.rs` 现有 120.12 秒虚拟输出样例，补慢消费者、静音来回、停止途中换源。正常供给下末帧偏差目标 ≤ 一帧且无累积漂移；多轮开关后进程、队列和纹理回到对应存活量，报告稳定峰值及异常退出 |
| S5 像素与带宽 | 原 RGBA 直传保持通道和 Alpha；YUV 走 P08 色卡要求，另比 `delivery/color-delivery.test.ts`、`media/webm.test.ts`。同一可见视频帧每平面最多上传一次，播放图与重放共用，暂停零重复上传 |

**指标定义**：连续播放按期率 = 目标显示时段内首次提交对应画面的唯一帧数 / 当期应显示的帧数。只统计前台可见的连续播放，剔除主动 seek、暂停和预热；起播、卡顿、跳过和尾帧另列。原件用实际 PTS，时间线用帧网格。低刷新率先报告刷新上限。无窗口取帧只报供给率。CPU 用父子进程累计 CPU-ms / 播放秒，按唯一帧另列。固定画质下建议以热点 CPU 或交互 P95 下降 ≥20% 为值得保留的收益线；已近满帧看 CPU，画面错误或同步回退优先修复。禁止通过减分辨率、关声音、隐藏机位或少报丢帧达标。

**获准后可用的定向入口**（仓库根目录，按改动选用；`#[ignore]` 夹具和 GPU 用例另按源码准备，跳过项单列）：

```sh
cargo test --offline --locked --manifest-path native/gpui/Cargo.toml --bin oneiron creation::video::playback
cargo test --offline --locked --manifest-path native/gpui/Cargo.toml --bin oneiron creation::video::monitor
cargo test --offline --locked --manifest-path native/gpui/Cargo.toml -p gpui-pre-wgpu --lib
cargo check --offline --locked --manifest-path native/gpui/Cargo.toml --no-default-features --bin oneiron
./node_modules/.bin/vitest run tests/unit/creation/timeline/live.test.ts tests/unit/creation/timeline/retime.test.ts
```

`ONEIRON_CREATION_SEEK_FIXTURE`、`ONEIRON_CREATION_CLOCK_FIXTURE`、`ONEIRON_CREATION_TAKE_FIXTURE` 分别对应 Rust 测试中的寻帧、虚拟音频和无标签原件。先看各测试的 `#[ignore]` 注释；离屏 wgpu 夹具沿后端 README 的 `test-support` 约定。未获相应许可时仅做静态核对和记录待验项。

## 后续分支：有证据再排期

| 触发条件 | 下一步最小试验 | 暂停条件 |
|---|---|---|
| 频繁跨 GOP 冷寻帧仍受进程启动限制 | 评估可随机访问的进程内解码或自有常驻 helper，按最近同步样本前向解码并按字节缓存；先用 96 帧样例比对 | 需要新链接、分发组件或许可决策时先征求用户意见 |
| 复杂图层合成主导 | Node 沿现有 `timeline/trackClips/animated/compositeFilter` 输出时间区间与层描述；先做单视频加静态透明图，在 P06 纹理上按现有黑底、位置、直 Alpha 和顺序合成。字幕、调色、倒放等未覆盖组合整段走旧图 | 与旧图的采样、透明边缘、切点不一致，或多路解码带宽抵消收益 |
| 长片有声明显慢于静音 | 先分离 `mixAudio` 从头处理与设备启动。简单音轨按实际样本定位，依赖历史的降噪、变速、归一保原混音。若 FFplay 时钟仍是瓶颈，再评估 PCM + 系统输出，按已播放样本扣除设备队列延迟 | 新音频依赖、系统设备访问与发行许可需另确认 |
| 硬解回读和重新上传占主导 | 单平台验证导入原生表面：Linux DMA-BUF/Vulkan、Windows D3D11 与 Vulkan 互操作、macOS CVPixelBuffer/Metal；核对同物理设备、格式、同步与资源归还 | 当前 FFmpeg stdout 只交付字节；跨进程句柄和原生解码接口需另做设计 |
