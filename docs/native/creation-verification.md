# 创作工作台：离线验收记录

[工作台使用说明](creation.md) · [选装与依赖](creation-build.md) · [生成服务范围](creation-providers.md) · [工程交换](creation-exchange.md)

本轮使用 Linux x86-64、Node 26.15.0、本机 FFmpeg / ffprobe n9.1、现有 Rust 离线缓存和临时工程。媒体来自程序生成的色块、测试图、正弦波和静音。生成服务用模拟传输或既有回执样例。常规回归使用无界面测试，ffplay 仅使用 SDL dummy，录音仅注入 `lavfi`。两版另做了[隔离实窗验收](#两版隔离实窗)。

## 同一个工程交接后能否继续剪辑？

[三机位母版](../../tests/unit/creation/delivery/finishing.test.ts)以 96×64、10 fps、48 kHz 做逐帧及逐样本对照。A、B、C 合成三机位短片，再嵌入母版。A 在父级保存后改为两倍速；B 有蒙版、调色和溶解；C 有字幕、两版合成视频及模拟完成记录。B 的原件同时是 C 第一版的参考，第一版又是第二版的参考。

1. A 改速后，母版第 6 帧从红变黄。移走 B 原件后通过代理预览，重连后核对第 12 帧亮度和历史引用路径。入场中途切入与原时间线同帧一致。
2. 以原件导出母版，核对 30 帧画面、字幕出现和消失、原声静音位置及 440 / 660 / 880 Hz 三段声音。另存 OTIO，报告 AI 展平，文件省去旧版本和模拟提交资料。
3. 只向另一个工程发送母版，再打包。删除两份临时工程目录后换用空配置解包。五条序列、两个版本、当前选片和引用链恢复；旧提交身份和报价已剔除。第 24 帧可对照旧版青色与当前蓝色。
4. 在恢复工程中按素材名重连 OTIO，作为新短片保存、重开。**恢复的嵌套母版、导回的展平短片分别导出后，解码 RGB 和双声道 PCM 均与原母版逐字节一致。** 范围限本机编码和 Oneiron 自身导回；第三方软件读取扩展的效果待验。

[三方接力](../../tests/unit/creation/collaboration/finishing-handoff.test.ts)走真实本地业务域及两条内存权限管道。会话导入、逐帧精剪，智能体建代理、重连、做变速动画和混音，人工从窗口业务入口读回。示波与响度报告和窗口一致；OTIO 导入可整步撤销、跨端重做。另一组核对批量动画、切台、字幕导出、撤权及迟到版本。工程栏里的编辑来源只属于当前工程。

## 三分钟四轨样例

[长片测试](../../tests/unit/creation/timeline/long-edit.test.ts)使用 **160×96、12 fps、2,160 帧、48 kHz**。调换前两分钟，叠加带透明度动画的图片和独立提示音。原件、移走原件后的代理分别验证直接合成与预渲染；原件离线时导出失败，重连后用原件导出并回读。每帧取 8×6 RGB 网格，左右声道各取 200 个样本，检查色标、叠图、切点、单帧闪白和静音位置。

| 本机单次测量 | 原件 | 离线代理 |
| --- | ---: | ---: |
| 精确预览，按下列七帧顺序（ms） | 73 / 51 / 33 / 47 / 48 / 52 / 66 | 59 / 46 / 33 / 40 / 50 / 59 / 63 |
| 直接合成全片画面 / 混音（ms） | 124 / 143 | 114 / 165 |
| 直接合成只取末帧（ms） | 105 | 108 |
| 画面 / 混音 FFmpeg 进程峰值 RSS（KiB） | 178,852 / 112,820 | 180,804 / 118,140 |
| 只取末帧 FFmpeg 峰值 RSS（KiB） | 181,464 | 182,244 |
| 生成整片预渲染文件（ms） | 1,580 | 1,601 |

- 定位顺序：`2159, 719, 720, 1434, 1440, 2100, 2101`。精确预览计到 PNG 可用。直接合成按 `playback.live` 的两个图并发执行，合成后缩小取样，按原帧时间戳输出，单取末帧与顺序输出末帧相同。计时包含进程启停，不含界面呈现和音频设备等待。
- 重连后导出 H.264/AAC 用时 **896 ms**，文件 2,447,435 字节。代理 2,477,145 字节，`Cache/` 共 7,463,893 字节，已含代理。Vitest 进程峰值 RSS 117,325,824 字节。FFmpeg 峰值取各进程的 `-benchmark` 输出，和测试进程分列，峰值发生时刻各异。
- 这些数据仅描述此低分辨率样例。视频直接合成在合成后按帧裁切，靠后定位仍会处理前文。反复跳转可用预渲染。**显存未测**：本次运行无 GPUI 画面上传或窗口呈现，CPU 缓冲大小无法代表整窗显存占用。

## 监视器与专项核对

- [Rust 播放器](../../native/gpui/src/creation/video/playback.rs)：96×64、30000/1001、GOP 30 的 96 帧 H.264/AAC，按 `0, 87, 1, 29, 30, 31, 60, 95, 47, 8` 寻帧，从请求到 RGBA 用时 66–74 ms，像素和绝对 PTS 与顺序解码一致。另测循环、暂停、静音续播以及三路同一 PTS 切台，暂停后可在原帧改切。
- [音频时钟](../../native/gpui/src/creation/video/playback/audio.rs)：120.12 秒、3,600 帧的独立样例，首帧单独就绪后连续收到余下 3,599 帧。取帧时虚拟音频主时钟减画面 PTS：中位 1.54 ms、P99 6.07 ms、最大 15.23 ms、末帧 0.98 ms。实际扬声器、显示器和两者间的延迟另测。
- [色卡](../../tests/unit/creation/delivery/color-delivery.test.ts)、[多声流与透明代理](../../tests/unit/creation/media/proxy-parity.test.ts)、[WebM Alpha](../../tests/unit/creation/media/webm.test.ts)、[字幕](../../tests/unit/creation/post/captions.test.ts)、[示波](../../tests/unit/creation/post/analysis.test.ts)、[跟踪与动画](../../tests/unit/creation/collaboration/post-handoff.test.ts)、[合成输入录音](../../tests/unit/creation/post/recording.test.ts)覆盖对应的本地处理。MPEG-TS 单独取流、波形及变速沿[同一容器时钟](../../tests/unit/creation/timeline/retime.test.ts)。
- [三镜六帧](../../tests/unit/creation/delivery/delivery.test.ts)、[预演附加原件](../../tests/unit/creation/generation/animatic-sync.test.ts)、[三类音轨](../../tests/unit/creation/delivery/audio-delivery.test.ts)和[双工程协作](../../tests/unit/creation/collaboration/collaboration.test.ts)核对请求、回执归属和本地合成。未向服务商发送请求。

## 播放器基线（2026-12-22）

[播放器方案](creation-playback-plan.md) P01 的无界面基线。Linux x86-64、AMD Ryzen 9 9950X3D（32 线程）、93 GiB 内存；Node 26.15.0、FFmpeg / ffprobe n9.1；Cargo 离线 debug 测试构建（`oneiron` opt-level 2）。所有素材为 `testsrc2` / `testsrc` 加正弦波，保存在临时目录，不写入工程资料。用 [基线脚本](../../scripts/creation-playback-baseline.mjs) 生成 4 秒 1080p60 H.264/AAC（240 帧）、3 秒 4K30 H.264 与 HEVC（各 90 帧）、96 帧 96×64 30000/1001 寻帧夹具；脚本内用 `livePlan` 生成直接合成、单机位 960×540、三机位 554×936（三视图各 554×312）的播放配方。

复现命令：`node scripts/creation-playback-baseline.mjs --dir /tmp/oneiron-playback-baseline --run`，或 `ONEIRON_PLAYBACK_BASELINE_DIR=/tmp/oneiron-playback-baseline cargo test --offline --locked --manifest-path native/gpui/Cargo.toml --bin oneiron creation::video::playback::baseline::creation_playback_baseline -- --ignored --exact --nocapture`。寻帧正确性沿原夹具：`ONEIRON_CREATION_SEEK_FIXTURE=/tmp/oneiron-playback-baseline/seek-96.mp4 cargo test --offline --locked --manifest-path native/gpui/Cargo.toml --bin oneiron creation::video::playback::tests::creation_monitor_local_seek_matches_linear_decode_and_leaves_background_live -- --ignored --exact --nocapture`，本次 75–83 ms。

**原件与整片缓存文件（当前 RGBA 管道）**

| 样例 | 链路 | 有效/供给帧率 | 首帧 ms | 迟到均值/最大 ms | 子进程 CPU ms | 本进程 CPU ms | 子/本峰值 RSS KiB | 上传候选 MB/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1080p60 H.264 | 顺序解码+render_frame | 73.5 fps | 124 | — | 4,503（3.40 s） | 727 | 127,468 / 121,476 | 586 |
| 1080p60 H.264 | 原件/静音实播 | 59.94 fps | 128 | 2.0 / 13.9 | 4,390（4.13 s） | 688 | 168,268 / 121,476 | 482 |
| 4K30 H.264 | 顺序解码+render_frame | 18.7 fps | 190 | — | 6,411（4.96 s） | 993 | 291,476 / 121,476 | 602 |
| 4K30 H.264 | 原件/静音实播 | 18.66 fps | 192 | 920 / 1,806 | 6,430（4.98 s） | 997 | 291,476 / 121,476 | 599 |
| 4K30 HEVC | 顺序解码+render_frame | 18.3 fps | 198 | — | 6,866（5.09 s） | 1,036 | 358,976 / 121,476 | 587 |
| 4K30 HEVC | 原件/静音实播 | 18.52 fps | 208 | 934 / 1,841 | 6,844（5.03 s） | 1,026 | 358,976 / 121,476 | 593 |

**直接合成（`livePlan`，当前 FFmpeg 滤镜图，全部静音实播）**

| 样例 | 合成尺寸 | 有效帧率 | 首帧 ms | 迟到均值/最大 ms | 总时长/媒体跨度 | 子进程 CPU ms | 上传候选 MB/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1080p60 单机位 | 960×540 | 46.48 fps | 91 | 589 / 1,170 | 5.25 / 3.98 s | 5,826 | 94.7 |
| 4K30 H.264 单机位 | 960×540 | 12.91 fps | 157 | 1,966 / 3,926 | 7.08 / 2.97 s | 7,619 | 26.4 |
| 4K30 HEVC 单机位 | 960×540 | 12.88 fps | 187 | 1,988 / 3,945 | 7.12 / 2.97 s | 8,006 | 26.2 |
| 1080p30 三机位 | 554×936 | 20.99 fps | 184 | 891 / 1,753 | 5.87 / 3.97 s | 6,378 | 42.4 |

**定位与声音**

| 样例 | 定位到 RGBA 首帧 ms（3 次） | 首声音 ms | 1.30 s 时音频位置 ms | 备注 |
| --- | ---: | ---: | ---: | --- |
| 1080p60 H.264 | 147 / 215 / 201 | 96.3 | 1,245 | 每次定位 2 个 helper 启动；文件同次运行后 240 帧唯一到达、无 PTS 缺口 |
| 4K30 H.264 | 226 / 249 / 274 | — | — | 每次定位 2 个 helper；静音实播 90 帧唯一到达但落后约 0.9 s |
| 4K30 HEVC | 277 / 318 / 354 | — | — | 每次定位 2 个 helper；静音实播 90 帧唯一到达但落后约 0.9 s |
| 1080p60 直接合成 | 未测（实时配方每次由 Node 重新交付） | 101.4 | 1,220 | 三机位首声音 96.3 ms、位置 1,225 ms |
| Node 配方 | — | — | — | 四个 `livePlan` 同进程合计 1.95 ms（0.49 ms/个），不计业务 IPC |

- 读数口径：供给帧率是同一 Rust 循环以加速时钟顺序收到完整 RGBA 再执行 `render_frame` 的供给能力，含 `into_bgra` 与 `RenderImage` 分配；实播由同一 `play` 循环约每 5 ms 观察一帧，迟到以首帧实际到达为时间原点、按 PTS 计算。上传候选按唯一到达帧 × 实际 RGBA 字节（1080p 8,294,400 B、4K 33,177,600 B、960×540 2,073,600 B、三机位 554×936 2,074,176 B）估得，**本次未进入 GPUI 窗口、图集上传、首次绘制提交或显存分配**，真实 GPU 上传/显存与实体音频留待 P13 和非 dummy 音频。当前播放循环只在首帧、到期和停止时才继续，5 ms 唤醒/轮询与测试自身 `render_frame` 会计入本进程 CPU；子进程 CPU 为 FFmpeg/ffprobe 的 `getrusage(RUSAGE_CHILDREN)` 差值，峰值 RSS 取各进程最大常驻而非并发合计，子进程峰值跨样例只增不减。
- 瓶颈排序（在本次机器与 debug 构建下）：1080p60 原件刚好满足 60 fps（迟到 p95 约 21 ms），4K30 原件只有约 18.5 fps，首帧 190–208 ms；直接合成在 960×540 就低于实时（1080p60 46 fps、4K30 13 fps），三机位 30 fps 目标仅 21 fps，FFmpeg 单线程滤镜与末端 `format=rgba` 是主要耗时；拖动每次重启 ffprobe+ffmpeg 后首帧 147–354 ms。1080p60 原件顺序路径的 `render_frame` 约 1.49 ms/帧、4K 约 5.0–5.2 ms/帧，RGBA 上传候选 0.48–0.60 GB/s；声音首报约 0.10 s，短窗内推进比约 1.25/1.30，尚非首要瓶颈。以上仅固定合成样例的本机快照，不代表全部编码/素材、实际窗口或发行包表现。

## 播放器管道优化（P03）

在 P01 同一夹具、构建和机器上，只对创作播放相关的 FFmpeg 调用做三项调整：`showinfo=checksum=0`；滤镜线程 `-filter_threads 4` / 视频配方 `-filter_complex_threads 4`（音频混音仍为 1，输入解码仍 `-threads 1`）；解码和探测的管道暂存块 8 KiB → 64 KiB，复用槽满时等待 20 ms → 2 ms。没有改解码输出像素格式、缓冲顺序或时间戳解析；直接读入帧缓冲和取消拷贝留待后续。

| 样例 | 指标 | P01 基线 | P03 后 |
| --- | --- | ---: | ---: |
| 1080p60 H.264 原件 | 顺序供给帧率 | 73.5 fps | 282.0 fps |
| 1080p60 H.264 原件 | 静音实播有效帧率 / 最大迟到 | 59.94 fps / 13.9 ms | 59.95 fps / 4.8 ms |
| 4K30 H.264 原件 | 顺序供给帧率 | 18.7 fps | 53.6 fps |
| 4K30 H.264 原件 | 静音实播有效帧率 / 最大迟到 | 18.66 fps / 1,806 ms | 29.98 fps / 3.7 ms |
| 4K30 HEVC 原件 | 顺序供给帧率 | 18.3 fps | 54.0 fps |
| 4K30 HEVC 原件 | 静音实播有效帧率 / 最大迟到 | 18.52 fps / 1,841 ms | 29.98 fps / 5.9 ms |
| 1080p60 直接合成 | 有效帧率 / 最大迟到 | 46.48 fps / 1,170 ms | 59.97 fps / 5.1 ms |
| 4K30 H.264 直接合成 | 有效帧率 / 最大迟到 | 12.91 fps / 3,926 ms | 29.99 fps / 5.2 ms |
| 4K30 HEVC 直接合成 | 有效帧率 / 最大迟到 | 12.88 fps / 3,945 ms | 29.98 fps / 5.3 ms |
| 1080p30 三机位直接合成 | 有效帧率 / 最大迟到 | 20.99 fps / 1,753 ms | 29.98 fps / 4.6 ms |
| 1080p60 / 4K30 H.264 / HEVC 定位 | 3 次定位中位数 | 201 / 249 / 318 ms | 178 / 205 / 264 ms |
| 1080p60 原件 / 直接合成声音 | 首声音 | 96 / 101 ms | 96 / 152 ms |
| 4K30 H.264 原件静音实播 | 子进程 CPU / 子进程峰值 RSS | 6,430 ms / 291,476 KiB | 7,327 ms / 488,296 KiB |
| 1080p60 直接合成 | 子进程 CPU | 5,826 ms | 6,262 ms |

- 全部实播样例无 PTS 缺失，首帧从 1080p 的 166 ms/4K 的 140–151 ms（顺序脚本含构建或调度波动，实播首帧 118–159 ms）进入；4K 原件与全部直接合成从未跟上目标转为达到 30/60 fps 目标。CPU 和内存有代价：4 滤镜线程在 4K 上每帧占用与子进程峰值 RSS 上升（4K 原件峰值约增加 0.2–0.3 GB），1080p 声音首报在直接合成样例有波动；本机为 32 线程，其他核心数环境需沿同一夹具复测。原夹具的 6 项单测通过，额外运行 5 项既有 FFmpeg 忽略用例（96 帧寻帧、直接层循环暂停/续播、三机位切台、无标签原件音画、背景层合成）也通过；`local_ffmpeg_pts_and_close_receipt` 需要 32×16 专用夹具，本次未提供未执行。

### 播放追帧（P04）

`VideoSource::poll_latest_due` 只在创作者的 `Target::Play` 使用，壁纸继续逐帧 `poll_frame`，静帧走单帧 `poll_frame`。可控时钟单测首次以 0 ms 建立时钟原点，在 80 ms 时取 0.067 s 帧、留下 0.100 s 帧，随后分别在 80 ms 和 100 ms 验证保留与到期；VFR 序列 0/40/125 ms 在 80 ms 取 40 ms，125 ms 在 110 ms 仍未到期、130 ms 才显示；逐帧 0/33/67 ms 不被跳过。声音报告未到时保持位置，300 ms 锚定后按报告到达时间推进；启动失败返回错误后静音时钟从上一位置继续，下一次有声边沿重新尝试启动（单测 `audio_start_failure_mutes_and_restarts_on_the_next_audible_edge`）。重跑 P03 基线：全部实播目标 59.95/29.96/29.96/29.97/29.98/29.99 fps，无缺少 PTS，最大迟到 3.5–7.0 ms，首帧与 P03 同量级；固定 5 ms 轮询与 UI 绘制仍留待后续唤醒/GPU 阶段处理。

### 拖动与静帧缓存（P05）

`VideoState::seek` 保留当前已显示画面和静帧缓存，另用 `Playback::seek_still` 退休进行中的 visit；同一目标的进行中请求不重复重启；`Playback::receive_frame` 对完成的静帧按源 JSON 哈希和帧号写入 64 MiB LRU 缓存（保留共享 `FrameViews`，源变化清空，超大单帧不缓存，`Playback::stop` 清空）。单测覆盖同目标保留、缓存命中/字节预算与源键隔离；`rapid_scrubs_keep_only_the_latest_target...` 与 monitor 5 项单测通过（P04 基线之外）。顺序播放的帧也按源键与 `round(pts × fps)` 写入同一缓存，单测验证播放帧可由同一键取回。同源前向解码会话复用与真实窗口拖动 P95 尚未实现/测量，留待后续。

### GPUI 视频纹理（P06）

`native/gpui-wgpu/src/video.rs` 新增 `VideoTexture`：以稳定占位 `RenderImage` 的 `ImageId` 注册专用 `Rgba8Unorm` 纹理，`update_rgba` 递增版本，图集只在被绘制时发现版本变化才 `queue.write_texture`。`WgpuAtlas::get_or_insert_with` 对该图片键直接返回专用纹理 tile，绕过普通图集分配与通道交换，`get_texture_info` 供原彩色图片批次绑定，移除/尺寸变化/清空时释放或重建；`WgpuAtlas::clear` 与设备丢失清空映射。新增 `wgpu_atlas::tests::video_texture_uploads_only_changed_versions_and_reuses_tile` 通过（本机 Vulkan 适配器）：红→重复绘制只上传 1 次，蓝帧上传到 2 次，尺寸变化重建新纹理与 generation，移除后查询为空。完整场景裁剪、玻璃重放、多窗口释放和实际呈现仍需 P07/P13 核对。

### 统一视频绘制（P07）

`Playback` 新增 `VideoSurface`/`VideoPicture`：一帧共享视图只调用一次 `VideoTexture.update_rgba`，`VideoPicture::element()` 用 GPUI `canvas` 的实测矩形做等比完整显示，再把源矩形映射为 `paint_image` 的 `image_bounds`；多机位整带只上传一次，各机位通过 `angle` 选源区（`[0, i·viewHeight, width, viewHeight]`）。节目监视器、机位卡、全屏原件和节点历史已改用该组件，生产路径不再逐帧构造旧 `RenderImage`、CPU 通道交换或 `crop_imm().to_image()`；旧 `view/render_frame` 适配保留在测试与离线基线。验证：playback 10 项、已跑 video 7 项、viewer 1 项单测通过，默认与基础版编译检查通过。完整窗口中的实际采样/裁剪、线性采样边界、玻璃重放与多窗口释放仍需 P13 实窗核对。

### GPU SDR 色彩转换（P08）

`gpui_wgpu::video` 增加 8 位、无 Alpha、逐行 SDR I420 入口 `update_i420(width,height,y,y_stride,u,u_stride,v,v_stride,Yuv420Info)`，支持受限/全幅量程、BT.709/sRGB 传递与中心/左上色度定位；行距可大于可见宽度。`video_convert.rs` 在 GPUI 同一设备与队列上用全屏三角形 WGSL 完成 BT.709 矩阵、量程展开、BT.709→线性→sRGB 编码，写入专用 `Rgba8Unorm` 视频纹理后再由原彩色批次采样；管线、平面纹理、uniform/bind group 随图集清理与设备丢失重建。CPU 参考与离屏最终像素测试 `i420_limited_and_full_colors_match_the_sdr_reference` 覆盖黑白、灰阶、红/蓝/肤色和受限/全幅，逐通道 ≤2/255；`video_texture_accepts_i420_with_row_padding_and_reuses_the_upload` 覆盖非紧密行距、重复绘制不重传、非法尺寸拒绝与退出清理。尚未接入真实 FFmpeg 解码选择，留待 P09。

### YUV 原件与缓存传输（P09）

`background_video.rs` 新增 `start_monitor_yuv`：仅对 ffprobe 证实为 8 位、无 Alpha、偶数尺寸、逐行、`yuv420p`、BT.709 原色/矩阵、`tv`/`pc` 量程、`bt709`/`iec61966-2-1` 传递、色度位置明确（`left`/中心）且无旋转的 SDR 文件，让 FFmpeg 解码直接输出 `yuv420p` rawvideo（`showinfo=checksum=0`），不经过 `format=rgba` 或 swscale；帧载荷用单块共享数据的平面偏移、行距和色度元数据表示，进入 P08 GPU 转换。其余文件、未知标签、透明 WebM、其他采样格式、奇数尺寸、场序不明及直接合成复杂配方继续走原 RGBA/FFmpeg 滤镜路径。`VideoFrame` 保留 RGBA 壁纸接口，测试夹具 `start_monitor` 继续走旧路径。验证：`yuv_probe_accepts_only_declared_even_sdr_i420_files` 通过；新增 ignored 用例 `creation_monitor_yuv_original_preserves_planes_and_pts` 用 96 帧 30000/1001 夹具验证 96×64 平面长度、Y/U/V 偏移与行距、受限 BT.709 色度元数据及全部 96 帧序号，通过。1080p 每帧有效管道/上传载荷由 8,294,400 B 降至 3,110,400 B，4K 由 33,177,600 B 降至 12,441,600 B（仍含应用侧 `VideoTexture` 复制）；真实窗口观感与完整色彩矩阵待 P13。

### 本机硬件解码实验（P11）

本机 Linux x86-64、NVIDIA GeForce RTX 5090（驱动 620.85，FFmpeg n9.1，CUDA/NVDEC 可用；VA-API 设备 `/dev/dri/renderD128` 存在但该组合下 VA-API 输出在编码器前失败）。仅在显式实验入口 `VideoSource::start_inner(..., allow_yuv=true, Some("cuda"))` 调用，生产默认 `start_monitor_yuv` 仍传 `None` 走软件解码。硬件解码帧先经 `format=yuv420p` 归一化后进入与 P09 相同的 I420 路径；三种样例输出与软件逐字节比较 **0 differing bytes**，PTS/帧序号全部一致。

| 样例 | 软件首帧 / 总耗时 / 子进程 CPU | CUDA 首帧 / 总耗时 / 子进程 CPU |
| --- | --- | --- |
| 1080p60 H.264 240 帧 | 98.8 / 514.3 / 601.4 ms | 219.6 / 661.2 / 658.7 ms |
| 4K30 H.264 90 帧 | 119.9 / 619.6 / 853.1 ms | 211.2 / 595.7 / 1166.6 ms |
| 4K30 HEVC 90 帧 | 128.2 / 946.5 / 1220.2 ms | 194.8 / 588.7 / 1236.1 ms |

- 结论：CUDA 首次解码有约 70–120 ms 上下文/下载开销，首帧变慢；1080p 短片总耗时更差；4K30 HEVC 稳态解码明显更快（总耗时 −38%），4K H.264 略快，子进程 CPU 没有同步下降（NV12→I420 归一化与 CUDA 开销抵消）。未测实际窗口呈现、音频设备与跨平台驱动；结论只覆盖本机 CUDA/NVDEC，**不建议默认启用**，若未来加 opt-in 选项也仅建议长片/4K HEVC 且需保留首次初始化回退与软件路径。生产默认仍走 P09 软件 YUV。

### 播放器离线收口（P12）

- 已交付范围：P01 基线、P02 共享解码帧、P03 管道与滤镜线程优化、P04 主时钟追帧、P05 静帧/播放帧 LRU 缓存与过渡保图、P06 专用 GPUI 视频纹理、P07 统一播放视图与多机位子区、P08 GPU I420→sRGB 转换、P09 原件/预渲染 YUV 传输、P11 本机 CUDA 硬解实验。P10 已由用户从任务面板删除，单视频时间线继续使用现有 `livePlan` 直接合成路径。
- 本轮最终定向复核（默认构建、Linux x86-64、离线锁定依赖）：`creation::video::playback::tests` 10 通过 / 5 ignored；`background_video::tests` 6 通过 / 3 ignored；`gpui-pre-wgpu` 视频纹理与转换 3 通过；`cargo check --no-default-features --bin oneiron` 通过。此前各阶段已分别运行 5 项既有 FFmpeg 忽略用例（96 帧寻帧、直接层循环/暂停、三机位切台、无标签原件音画、背景合成）与 96 帧 YUV 原件用例，均通过；新增 `hardware_yuv_decode_matches_software_on_local_cuda` 的 3 个样例已在本机跑过。`local_ffmpeg_pts_and_close_receipt` 仍缺 32×16 专用夹具未执行。
- 仍未验收：真实 GPUI 窗口中的纹理呈现、裁剪/线性采样边界、玻璃重放、多窗口释放、实体音频与长时音画同步；跨平台 CUDA/VAAPI/Metal/D3D11 硬解；实际创作资料与收费流程。需要用户另行授权窗口/音频设备后由 #14 核对。P01/P03 的旧 RGBA 基线含旧测试适配器成本，P09 后生产原件走 YUV 且 GPU 上传未在无窗口测试中计费；后续若改基线应统一按 GPU/窗口口径重测。

### 实窗与实体音频核对（P13，部分完成）

授权后使用隔离临时 profile/Pi 根与 640×360、30 fps、3 s 的合成 H.264/AAC 工程（白闪与 660 Hz 提示音在源时间 1.0 s 重合），通过开发启动器打开真实 GPUI 窗口，未写入用户配置或真实资料。已观察：
- 创作首页 -> 临时工程 -> 视频页：节目监视器实际显示彩条/测试图；点击播放后启动 `ffmpeg` 直接合成与 `ffplay` 音频进程，播放头推进至片尾；默认构建实际走了 P07 视频纹理绘制，无旧逐帧 `RenderImage` 路径报错。
- 实体音频输出：从 PipeWire 输出监视源 `parec --device=63` 录到唯一 0.20 s 提示音 burst，音频峰值 RMS 约 2062；同时以 `grim -g` 约 25 ms 间隔采集监视器区域，检测到唯一白色闪帧。以同一记录时钟计，音频 onset 2.490 s、画面白闪 onset 2.658 s，**输出端音频约领先画面 168 ms**（含约 25 ms 截图粒度与监视录音 10–20 ms 缓冲；未达到逐帧精确延迟测量）。
- 素材库选中临时视频按 F11 打开独立全屏原件窗口「test.mp4 — Oneiron」（3440×1440），画面经 P09 YUV 原件路径正确显示彩条；Esc 关闭全屏窗口返回主窗口；再以窗口关闭关闭主窗，日志观察到 `sidecar stopped; process exit and stdout close observed`，无测试进程残留。
- 未核项：节点历史播放器、并排窗格、菜单遮挡、连续拖动逐帧/P95、循环、多机位实时切台与保存、跨模块切换的实际窗口核对；平台仅 Linux Wayland / NVIDIA + PipeWire，Windows/macOS 与其他合成器/设备未测。P10 已删除，单视频直接合成优化不在此范围。

### 时间线缩略图与起播预热

`clip.thumbnails` 以独立只读队列（不阻塞 `playback.live` 与编辑写入）为可见视频片段生成缓存的胶片条 PNG，按片段变速/裁边后的源帧采样并支持任意排序映射；时间线为视频片段居中绘制去饱和胶片条，图片片段使用已有缩略图。新增 Vitest `渲染时间线视频片段缩略图条并复用缓存` 通过。播放会话在静帧/暂停位置预热门控解码进程，`Playback::pause` 保留 visit，`toggle_monitor` 按循环区间匹配直接恢复同一会话；`play_pass` 使用暂停时冻结的单调时钟，恢复时从当前帧继续音频与视频。playback 10 项、video UI 7 项、Node 缩略图 1 项与既有 FFmpeg 忽略用例已复核，真实窗口临时工程确认时间线片段显示胶片缩略图、在帧 39 暂停位置预热后空格播放推进至片尾并启动实体音频进程。

## 回归与构建

- 创作 Vitest 加能力刷新、新稿工具切换：49 个文件、268 项通过；默认跳过的长片另用 `PION_CREATION_LONG_EDIT=1` 执行通过。另选工作代理与能力相关 4 项、[选装隔离样例](../../tests/native/creation-install.test.mjs) 3 项通过；不同集合有重合。
- GPUI `pion-native-dev` 的 `creation` 常规回归 83 项通过，7 项显式媒体测试分别执行通过（6 项本地监视器、1 项两分钟虚拟音频）。设置页无窗口挂载测试通过。
- 两版均通过 Cargo `check`、开发配置及 release 构建（`--offline --locked`，基础版加 `--no-default-features`）。本机隔离安装范围见下节；正式发行另验。
- 临时副本补齐依赖后，导出 [EditInfo 和 VideoPosition](../../src/main/creation/projects.ts) 修复 `CreationWorkspace.run` 的 TS4053。Node 类型检查通过；测试配置仅余 `tests/unit/host/core/host-agent-service.test.ts:94` 的会话统计样例缺少 `runningSince`、`totalRunningSince`、`timedCount` 和 `finishedDurationMs`。工程、工作区、生命周期、协作和剪辑位置定向回归 16 项及选装样例 3 项复核通过。

整理后，[创作测试](../../tests/unit/creation/)按七个领域递归发现。会话统计样例已补齐，隔离副本的 Node 和测试类型检查均通过。48 个创作文件的 255 项用例通过，含显式启用的三分钟四轨剪辑。构建、安装和窗口记录对应整理前版本。

## 两版隔离安装与开关

Linux x86-64 临时源码副本，独立 HOME、XDG、Pi 根、Cargo 缓存与构建目录。按锁文件校验本机 npm 缓存，在副本补齐 15 个包（含 `pg`、`@types/pg` 和可选的 `pg-cloudflare`），核对 SDK 补丁。原工作树依赖、个人配置和已有安装保持原样。

用[本机安装脚本](../../scripts/install-local.mjs)依次执行以下五步。前两步只在临时副本使用版本标记 `0.2.0-rc.0`，第三步恢复原 `0.2.0`。两个版本使用同一份源码，验证升级时的目录替换和资料保留；历史版本的数据迁移另验。

| 步骤 | 已装程序与业务进程的结果 |
| --- | --- |
| 基础版 | 构件保留安装说明，设置接口返回未安装、未开启；开启和工程请求提示安装。读取预置的普通工作区并保存本地未发草稿。 |
| 同版加装创作 | 首次默认开启，最近工程上限 8。建立独立工程，导入合成 PNG 后移走外部源图，保存角色、短片、两项本地授权及一份未提交的生图草案。上限改为 3 并关闭，当前进程及重启后均拒绝工程操作。 |
| 默认参数升级 | 只留新版本，仍为关闭、上限 3。重新开启后读回原件、角色、短片、三类最近卡片、授权和草案。 |
| 同版切回基础版 | 设置接口返回未安装。即使留有开启偏好，工程、预览与修改仍提示安装，原设置文件保持原值。 |
| 同版装回创作 | 沿用开启偏好和上限 3，原工程可再次打开，媒体引用逐项匹配。 |

- 前三步由安装脚本执行 Cargo release；后两步用 `--binary` 指定分别离线构建的同版 release 程序。每次核对安装二进制、六个 Node 入口、137 个已复制的生产包及版本、桌面项、图标和启动器绑定。含共享块的 Node 文件共 14 / 35 个（基础版 / 含创作版）。基础版省去工程、媒体、渲染及工具工厂实现，保留工具标识。
- 每步运行已装 `pion --version` 和 `pion --probe-only`，诊断进程均正常退出。另用已装 Node 与 `agent-sidecar.mjs` 经私有管道操作实际设置和工程服务，核对普通工作区与未发草稿，收到 `stopped` 并等进程退出。升级、移除、装回后，首次重新打开工程前对照最近一次操作后的快照，工程和创作配置共 10 个文件的 SHA-256 全部一致。
- 单独记录加载的模块：启动并读取设置时，工程、媒体探测、渲染和工具工厂均未加载。关闭后重启再尝试访问工程，仍未加载。开启后访问首页加载工程，导入 PNG 再加载媒体探测。未启动模型会话，未提交生成。

**后端启动采样（毫秒）**：每种状态预热后各取 9 个独立进程，创作开关交替采样，计时期间关闭模块记录。启动耗时从创建进程前算到私有管道收到 `ready`，含握手；读设置耗时取随后第一次读取创作设置的往返。均取中位数。

| 状态 | 到 ready | 读设置 |
| --- | ---: | ---: |
| 基础版 | 257.13 | 1.22 |
| 创作已开启 | 270.12 | 1.40 |
| 创作已关闭 | 268.57 | 1.31 |

开启和关闭的样本范围重叠，单轮差值不足以判断开关对启动速度的影响。以上计时仅覆盖后端。

## 两版隔离实窗

使用上述临时安装的 `pion` 启动实际 GPUI 业务窗口。Linux Wayland / niri，常规玻璃、Vulkan 独显，首帧 1714×1382。测试窗口使用独立网络命名空间、临时配置和 Pi 根，未接入实体音频设备。按测试进程与窗口 ID 定位，依据目标窗口画面操作。四次均正常关窗，诊断进程退出、管道关闭，启动进程返回 0。

| 启动顺序 | 到首帧提交日志 | 实窗核对 |
| --- | ---: | --- |
| 含创作，首次使用新图形缓存目录 | 14,501.62 ms | 顶栏初始仅一个「创作」入口。首页列出短片、图片、实体。点短片后展开实体、图像和视频，进入剪辑台。播放中转设置，关闭后顶栏入口消失。 |
| 含创作，已关闭 | 274.76 ms | 重启后保持关闭，设置保留上限 3。点「开启创作」后入口恢复，可从最近短片回到原工程。静音循环期间关窗成功。 |
| 含创作，重新开启 | 264.95 ms | 重启后顶栏入口和三类最近卡片均可用。 |
| 换装基础版 | 278.51 ms | 顶栏无创作，设置显示「创作 · 未安装」及安装命令，原开启偏好保持。换装前后复核工程与创作配置 10 个文件，哈希一致。 |

- 启动从派生隔离进程前计到收到 `shared glass/GPUI frame submitted`，含隔离和启动器开销。首次启动在约 14.4 秒时才收到 Vulkan 渲染器日志。后续沿用缓存，每种状态仅一例，未隔离编译、驱动及其他初始化成本。首帧之后还有开场和业务加载；首次可交互时间、合成器上屏时刻另测。
- 短片为 64×32、10 fps、10 帧的合成色块，走直接合成。静音循环时看到播放头从第 0 帧推进到第 8 帧，采样到 FFmpeg 子进程；另一次切入设置及关闭创作后，采样只见 GPUI 和 Node。无声轨，未验证实体音频输出。

## 播放头中途起播实窗复核

另用当前源码离线构建含创作的开发窗口，沿 Linux Wayland / niri、独立网络命名空间、临时配置和 Pi 根运行。测试片为 50 秒、1920×1080、24 fps 的 H.264/AAC，画面内印有源帧号。以下均为直接合成，音频输出使用 SDL dummy。

- 拖动时间线标尺后按空格播放，再按空格暂停在第 486 帧。点击播放按钮续播，再点暂停在第 524 帧。
- 拖动节目滑杆到第 902 帧后立即点击播放，按空格暂停在第 1075 帧。静音时从第 454 帧按空格起播，点击暂停在第 486 帧。
- 设循环区间 552–624 帧，从第 600 帧起播，越过出点后暂停在第 560 帧。续播时窗口采样依次显示 555、577、600、620、562 帧，同一画面的节目时码均与源帧号相符。
- 正常关窗后诊断进程退出、管道关闭，启动器返回 0。实体音频输出和长时同步另验。

## 仍需单独验收

1. 目标分辨率下多机位播放首帧、拖动、丢帧、显存和整机内存；用实体播放设备及麦克风核对录音、输出与长时音画同步。
2. [直出服务](creation-providers.md#本地样例与验证边界)用模拟 CLI 与 HTTP 回执核对参数、原编号查询和结果入库。真实账号、素材外发和消费另行授权，再核对 即梦与 EvoLink 的目录、交付、扣费、切镜偏差及同步音频。
3. 外部剪辑软件互通、平台构件、编解码器与素材许可、发行审查独立进行。
