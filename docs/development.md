# Oneiron 开发指南

桌面端使用 GPUI，业务由 Node sidecar 和 Pi SDK 承载。Linux Wayland 下用 `./dev.sh`、`npm run dev` 或 `npm start` 启动；`npm run build` 构建 GPUI release 和 Node 服务。诊断预览使用本地样本。

- 环境与构建：[环境要求](#环境要求与坑位说明) · [开发命令](#开发命令按操作分别准入) · [平台支持](#桌面平台支持矩阵) · [本机安装](#本机安装linux-wayland)
- 调试：[业务入口](#当前玻璃工作区显式业务入口) · [渲染性能](#渲染性能采样) · [源码目录](#当前目录入口)
- 行为与验证：[功能约束](feature-contracts.md) · [迁移与验收](native/README.md#迁移和验收) · [工作授权](../AGENTS.md#工作与授权)

## 光追开发窗口（Linux Wayland）

常规材质下，GPUI 默认使用[「黎明海面」](../native/raytrace/src/shaders/dawn_procedural.wgsl)。太阳辉光与雾带由着色器在像素格上直接生成，无额外 Bloom pass。种子缺省为 `619`，外观页省去种子编辑。旧曲线／粒子／体积雾场景、静态地平线、传统点阵、内置位图版与内置 SVG 版均已退役。Rust 启动读取旧背景偏好时将已知退役选项解释为程序化黎明，保留已保存的有效种子，启动时不写回文件。

在「设置 → 外观 → 背景」还可选择赛博废墟、工业核心、奥术环城与废墟圣环，点击预览卡片即切换并保存。金鱼与钟塔另提供[可编辑的程序化壁纸原稿](../native/raytrace/wallpapers/README.md)，可在同页导入自己的 `.oneiron-wallpaper` 文件。原四景使用 [Rust 像素绘制](../native/raytrace/src/landscape/) 和 [WGSL 动效](../native/raytrace/src/shaders/landscape.wgsl)，沿原背景时钟与玻璃合成，运行时无需原图或视频。

导入时在「设置 → 外观 → 背景」填写本机 SVG 文件的完整绝对路径，按回车或点击「SVG 背景」卡片切换，沿用 `svg` 偏好。颜色、透明度、图形大小和动效由 SVG 定义；完整画布居中等比适配窗口，无裁切、拉伸或自动像素化。现有背景附件与有限后壁供玻璃透射和倒角反射，彩色 SVG 无 HDR 亮部提升。

独立 SVG 沿 XML/usvg 读取及栅格能力处理。支持 SVG XML 的内联 SMIL 子集：`animate` 数值透明度和几何属性、`animateTransform` 平移／缩放／旋转，可用 `values`／`keyTimes` 或 `from`／`to`，支持线性／离散插值、时间偏移及有限／无限重复。无脚本、外部资源引用、复杂运动或 CSS 动画运行时；读入失败或遇到不支持的内容时在外观页明确报错。SVG 宿主时钟仅在明确暂停或减少动效时冻结，强制色彩使用黑底高对比路径。栅格化沿现有 GPUI 后台执行器，至多一个任务在途。

Oneiron 首页显示当前项目的近期会话，沿原会话入口打开；单排居中导航统一使用「对话」，状态栏、抽屉和输入行共用四角切边实测玻璃，输入行复用原编辑器。

GPUI 的 `--background-mode` 仅接受 `dots` 或 `media`，旧 `scene` 参数报错。默认 `dots` 使用外观设置中的内置程序背景或本机 SVG，跳过已配置的本地媒体及其 helper。非 probe 的 `media` 必须从 CLI 或 `native/gpui/dev-runtime.local.json` 显式取得一张图片或一个视频，缺源即报错。CLI 图片／视频自动选择 `media`，可覆盖另一种本地配置源；与显式 `dots` 同传报错。`--probe-only` 跳过壁纸、媒体、helper、字体与 renderer 初始化，不要求媒体源，仍拒绝同传 CLI 媒体路径或 helper。

临时图片示例：`node scripts/dev-native.mjs --background-image /absolute/path/to/image.png`，也可配置绝对路径 `backgroundImage` 后显式选择 `media`。图片按内容识别 PNG/JPEG、居中等比铺满，玻璃共读该图。视频示例：`node scripts/dev-native.mjs --background-video /absolute/path/clip.mp4 --ffmpeg /absolute/path/ffmpeg --ffprobe /absolute/path/ffprobe`，也可配置 `backgroundVideo`、`ffmpegPath`、`ffprobePath` 后显式选择 `media`。图片与视频互斥；视频限明确 SDR BT.709/sRGB、固定尺寸无旋转的本地 flat 容器，静音一次播放，EOF 保末帧；默认曝光 EV 0。媒体只作本机开发资源，无上传或捆绑。

GPUI 工作树的 `./dev.sh` 经 `scripts/dev-native.mjs` → `native/gpui` 的 `oneiron` 调用 `glass_window::run_with_preferences`。GPUI 管理窗口和现成输入组件，`native/raytrace` 仅提供渲染库；详见[输入框接线](native/gpui-glass-composer.md)及[光追说明](../native/raytrace/README.md)。

所有显卡默认使用常规材质。仅显式设置 `ONEIRON_NATIVE_FORCED_COLORS=1` 才启用黑底高对比：保留编辑器、IME 和 F12，跳过玻璃与光学背景。未设置或 `0` 都使用常规配色；其他值报错。此开关只作用于本次启动。RTX 5090 搭配 NVIDIA 620.73.04 在常规材质下曾触发 [Xid 109 驱动超时](native/history/gpui-dev-startup-cold-warm.md#后续rtx-5090-驱动超时与兼容启动)，原因仍待定位。

GPUI 与 probe 统一采用用户确认性能达标的 Screen 玻璃。`lens_screen` 共用原 shape／chat／source／mount，原 SDF／L4 法线乘有界虚拟厚度作单次屏幕 UV／RGB 偏移，沿原固定 4-tap 正权 mip 采样磨砂（零模糊走清晰采样）；反射沿背景屏幕近似与有限 UI 灯形状屏幕光瓣，保真实灯面 Z、接收朝向和 clip 距离。原 direct lamp、resolve、guide、Lower／Topbar 正文 replay、锐利前景、输入／IME、预算及 owner 保持。

`RenderOptions` 仅保 `render_scale`、`glass_reflections`、`ui_lights`。无 Screen flag、frost／quality 运行分叉或独立物理参考入口；旧 Full／Coarse、实体 exit／TIR、GGX／W 积分、Post／Kawase 和灯缓存退出。用户拒绝的 compactbell／单次镜面修整保持撤回。性能确认与既有 CPU／GPU／窗口收据分开，本轮清理的离线构建、定向回归和小尺寸 GPU 核验已完成；见[Screen 玻璃记录](native/history/gpui-screen-space-glass.md)。

`ONEIRON_NATIVE_UI_LIGHTS` 与 `ONEIRON_NATIVE_GLASS_REFLECTIONS` 各自严格接受 `0`／`1`，GPUI 缺省均为 `1`，且独立于强制色彩。前者关闭时跳过宿主灯表汇总与角灯生成、附件 HDR 十字及灯专属状态动效／帧请求，renderer 保空灯表；普通文字反馈、折展、回放、picker 与背景时钟保持。后者关闭时省去 Screen 的轻量灯反射与后壁屏幕近似。在 GPUI 工作树运行 `./dev.sh`，打开 F12 →「渲染」→「效果」，目标选「全局」，即可独立切换「动态灯光」和「玻璃反射」，沿原确认保存链恢复到下次启动。已保存的显式 `0`／`1` 优先，缺键时才取上述环境变量。全局 Defaults 清两项显式值并回到本次启动初值，局部 Defaults 保持全局开关。环境变量自身不写偏好或项目信任；真实窗口开关交互另行验收。反射切换沿唯一 Screen 配方。窗口、背景和磨砂透射保持。设备丢失时另列普通材质提交数及最近已观察到队列空闲的材质序号，详见[黑窗排查记录](native/history/gpui-dev-startup-cold-warm.md#0907-编译器修正后仍丢设备)。

Oneiron Composer 的四枚橙色切角灯仅调整 Z：取 3000 实际正面与原灯面的中点，距正面最多 120 logical px。端点 XY、宽度和功率保持原值；输入框自身正面、切边及外露的下层玻璃均受这组灯照明，直视时显示同一灯体。会话卡灯保持原样。

壁纸和媒体留在玻璃后方；图片／视频经 sRGB 解码并居中 cover。反射强度 0–4、默认 4，边宽 0.004–0.070、默认 0.004，独立板全厚 0.15；顶栏与侧栏接合按[渲染说明](../native/raytrace/README.md)处理相对深度及归属。玻璃 tint 在 tone、AA、锐化后混合并保护反射；直视灯在玻璃滤镜后按最终目标像素覆盖率合成，共用曝光与输出转换，再绘文字与 F12。锐化 0–10、默认 0，零值精确旁路。无全屏 Bloom 或跨帧玻璃历史。[接线记录](native/gpui-glass-composer.md)的验证仅覆盖所属快照。

内部命令 `node scripts/dev-native.mjs --diagnostics` 打开诊断预览，输入框仅本地编辑；原生业务入口见下文。Node 诊断与业务的独立关闭屏障保留；JPEG worker 前置分流，probe 无 GPU/字体初始化。预览交互、可访问性与动效见[功能约束](feature-contracts.md#界面与主题)。

脏帧按当前输入精确渲染并直接 resolve；光学命中跳过 dispatch，静态壁纸满足复制与预算门时可复用已接纳且未变输入的底图。`ONEIRON_FRAME_PROFILE=1` 为 Wayland GPUI 宿主的有界 CPU 采样，固定 1714×1382 物理尺寸，以首个匹配交帧返回作锚，计时止于 `present` 返回。显示延迟另需合成器反馈。

显式 `ONEIRON_FRAME_PROFILE=gpu` 在同一设备启用 GPU 分段诊断，默认关闭，并保留独立的 1714×1382 宿主 CPU 采样。仅在适配器支持时申请 `TIMESTAMP_QUERY`，按既有帧异步读取；强制色彩或功能不支持时注明无样本。日志 `[oneiron-raytrace] gpu pass_intervals_only` 按物理尺寸、背景运动标志和实际执行阶段分组，输出毫秒（ms）P50/P95、样本数与未执行项。正常约每 5 秒汇总，不额外绘制空闲帧。现行阶段：

- **背景**（`dot_background`）：全视口绘制内置程序背景或本机 SVG。图片／视频作为独立纹理采样，上传未单列 GPU 计时。旧曲线／粒子背景光栅、雾平流／合成／深度积分和点阵 Bloom 已退出。
- **壁纸磨砂**（`frost_pyramid`）：为当帧背景生成低通 mip 链，供玻璃磨砂透射及后壁倒影采样；各款内置背景共用。
- **正文磨砂**（`transcript_frost`）：悬浮 Composer 需要磨砂时另建一条链，把当帧重放正文和壁纸一同纳入过滤。
- **玻璃光学**（`lens_optics`）：唯一 Screen 配方执行固定屏幕采样核及轻量反射。
- **最终合成**（`resolve`）：将光学结果与显示 AA、锐化、涂层等处理写入当前目标。

所有入口的 F12 均退出旧「磨砂采样」控件。旧 `frost_sampling` JSON 原样兼容留存，无运行作用；显式 0、未知值、稀疏偏好及坏读保源保持。材质 RGB、不透明度、反射强度、粗糙度、模糊、色散及局部／全局继承保持。启动和 resize 沿原图形错误路径，零自动降尺度。

排查玻璃成本时分开看 `transcript_frost` 与 `lens_optics`；Screen 保原同源 Frost 层和正文重放准入。日志按原视口／动静／pass mask、`reflections` 和 `ui_lights` 分组，无 Screen／物理或 Frost 档位分组及 `post_frost` 阶段。旧实体与 Post 成本收据见[透射成本](native/history/gpui-glass-transmission-cost-cleanup.md)、[快速磨砂](native/history/gpui-fast-frost-sampling.md)及[后模糊](native/history/gpui-post-transmission-frost.md)，均限历史快照。

这些区间仅统计底板 GPU pass。CPU 布局与命令准备、正文重放／复制、GPUI 前景 GPU、队列等待、pass 间隙与合成器呈现需单独观察；CPU 等待与 GPU 工作可能重叠。分段耗时较短时，仍应核宿主交帧节拍和合成器反馈，判断低帧率落在哪一段。

在 GPUI 工作树根目录运行 `./dev.sh`。从项目主目录启动时，运行 `./dev.sh --branch feature/gpui-migration`。默认终端 FPS 监控已退出；终端保留启动、错误及显式性能探针的诊断。独立性能探针继续使用各自的计时，合成器实际显示帧率另测。本轮隔离启动及常规反射初始化的验证边界见[工作区记录](native/history/gpui-workspace-interaction-glass-polish.md)。

其他开发命令：

```bash
./dev.sh --branch                          # 选择分支/工作树并启动其中的当前源码
./dev.sh --probe-only                      # 验证真实 sidecar 握手及退出，无 GUI
./dev.sh --binary /绝对路径/oneiron # 复用已有 Rust 开发二进制
node scripts/dev-native.mjs --diagnostics   # 内部诊断预览，不加载业务
node --test tests/native/dev-sidecar.test.mjs
```

`--branch` 调用所选工作树的 `scripts/dev-native.mjs`；原生入口缺失、参数无效或启动失败会报错，无 Electron 或诊断预览回退。`--binary` 只复用指定的 Rust 开发构件，普通启动仍准备相配的 Node 后端。

默认交互开发启动（含 `--branch`）与安装版无参启动一样，开窗时就准备业务连接。启用开场时先显示百合，同一设备在后台准备材质。完整工作区首帧提交、`present` 返回且通过设备状态检查后，才处理业务回包和 SDK 选择。诊断、探针及显式隔离业务路径保留原启动流程。正常退出等待材质任务、GPU 和实际子进程收尾。

看终端阶段日志：`Cargo: ready` 和 `Node backend: ready` 表示构建产物已就绪（`cache hit` 表示复用）；`high-contrast GPUI frame submitted` 或 `shared glass/GPUI frame submitted` 分别标记高对比或常规材质首个完整帧的提交。`warning:` / `WARN` 是告警；若出现 `error:` / `ERROR`、`graphics stopped`、`startup failed` 或启动非零退出，保留首条具体错误及前后的阶段日志。隔离冷暖样本与关闭耗时见[启动收据](native/history/gpui-dev-startup-cold-warm.md)。

启动器会读取当前工作树 Git 忽略的 `native/gpui/dev-runtime.local.json`，Rust 缓存路径 `CARGO_HOME`、`RUSTUP_HOME`、`CARGO_TARGET_DIR` 须为绝对路径，显式环境变量优先。媒体与外观路径也须为绝对路径：本地 `backgroundVideo`、`ffmpegPath`、`ffprobePath` 分别对应 `--background-video`、`--ffmpeg`、`--ffprobe`，视频与图片互斥；`uiPreferences` 对应 `--ui-preferences`。默认交互开发启动（含 `--branch`）和安装版无参启动共用当前 profile 下的 `ui-preferences.local.json`。开发时 `--ui-preferences` 优先于 `uiPreferences`，两者都优先于默认路径。旧文件 `native/gpui/ui-preferences.local.json` 原地保留，跳过自动迁移；诊断预览和显式隔离业务路径仍默认使用该文件，探针跳过偏好。

按当前工作树的 `Cargo.lock` 准备缓存，复用已装 Rust 工具链。构建保持离线并关闭 rustup 自动安装；缓存缺失或配置损坏会报错，需单独准备依赖，不自动联网补装。缓存被清理后须另行获准恢复并更新本机配置。

GPUI 开发 profile 对应用、GPUI 核心、现成组件、前景编码、布局库及 WGPU API/core/HAL 定向使用 `opt-level=2`，覆盖逐帧命令校验、编码和提交；原 UI/光追优化保留，开发断言与溢出检查沿 dev 默认开启。依赖版本、shader、渲染尺度、采样和帧时钟保持；首次会重编译受影响构件，后续复用同一离线增量缓存。同源码实窗 CPU 对照及验证边界见[开发热路径记录](native/history/gpui-dev-profile-optimization.md)。

需要有效的 `WAYLAND_DISPLAY`，相对名称同时需要绝对 `XDG_RUNTIME_DIR`；连接失败直接报告，保持 Wayland-only。仅 `WAYLAND_SOCKET` 的 Linux 入口仍待接入。Win32 与 AppKit 跳过 Wayland 预检。关闭按钮或正常关闭窗口后，宿主要求 sidecar 的 stopped、stdout EOF、实际进程退出；未知时报告错误，诊断进程失败按其精确 child 终止并等待，失败不自动重启。该策略限于无业务副作用的诊断端点，不适用于未来 Agent/存储 writer。强制终止、合成器丢失及崩溃恢复尚未验收。

已有本机离线构建、真实管道探针和一次 Wayland 窗口验证：用户确认显示正常并点击关闭，日志观察到 sidecar 实际退出及 stdout 关闭。协议定向测试覆盖半包/粘包、错误版本、重复字段、非法 UTF-8/长度与截断 EOF。这些早期窗口证据覆盖诊断纵切；后续 P2/G2 本机定向交互、GPU 和像素证据见 P2 记录，其他平台继续保留。P1/G1 的纯 Node 业务验收见下节。

### 历史图形记录

旧曲线／粒子／体积雾、旧背景比较 fixture、反射回退、Ramp、锐化与辉光修正的离线构件、定向回归及截图见[背景重建记录](gpui-ui-background-reset.md)和[输入框接线记录](native/gpui-glass-composer.md)。v555 艺术反射已被用户拒绝。GPU 分段与整窗呈现的历史收据分别见[分段开销测量](native/history/gpui-frame-cost-profile.md)和 [Oneiron 120 FPS 记录](native/history/gpui-oneiron-120hz.md)，各自仅覆盖当时快照。

### 共享 UI 库与外观设置

`native/ui/` 提供纯 color/material/ValueRange/ScalarRamp/effects/Tidal/Bezier/Track/Arc，库无 IO、timer 或 GPU；旧 GPUI renderer、Slider 和 gizmo 已退出。[库说明](../native/ui/README.md)与[历史性能记录](gpui-ui-background-reset.md#背景性能优化)分账。

「设置 → 外观 → 启动动画」可开关首页开场。点击聚拢、驻留、消散中的一段，选择方向、拖动速度滑杆看单段循环；「组合预览」从头连播，也可暂停和继续。「保存开场」写入本次选用的偏好文件，下次启动采用。点击开场或按 Esc、空格、Enter 跳过。提前开场时，若完整工作区首帧尚未呈现，百合会延长驻留，待首帧确认后再消散。启动时三段各播一次，默认共 3.95 秒；会话列表并行加载。消散粒子按窗口或预览画布的实际宽高飞出边界。减少动效或强制色彩下直接进首页，设置内静态展示徽标；显式媒体和 `startup-once` 探针保持原流程。

F12 直达「设置 → 外观 → 画面参数」，再次按 F12 返回工作区。新安装无偏好时与「恢复全局默认」共用[内置画面参数](../native/raytrace/README.md)，已有偏好按字段优先。启动动画、背景、页面字体、输入框和画面参数可分别折叠，共用一个滚动区，默认展开背景。折叠保留编辑内容，F12 展开并定位到画面参数。侧栏保持原分类。「场景」「玻璃」「渲染」分别折叠，默认展开「渲染」。选择全局或具体对象后只显示适用参数，单项可恢复默认或继承。滑杆支持方向键、Home／End，拖动即时预览，松开确认；右键、Esc、窗口失焦、尺寸变化或离页回滚。Delete 清除局部覆盖或可重置的全局字段。确认值写入本次选用的偏好文件，显式 0、稀疏继承和未知字段保留。

`ONEIRON_NATIVE_REDUCED_MOTION` 显式设置时严格接受 `0`/`1`；启用后冻结动效。GPU 完成未知时保留原资源；剪贴板及系统输入各守独立授权。`cosmic-text` 0.19 只使用运行时系统字体，无字体捆绑、上传或联网；G7 发行许可/构件保门。

复现宽倒角问题时使用隔离 fixture：边宽 `.054`、反射粗糙度 `.05`、毛玻璃粗糙度 `.4`（R.05/T.4），详见[接线记录](native/gpui-glass-composer.md#状态前景与宽倒角源码及隔离收据)。这些值仅用于复现；保留真实偏好文件及用户此后的独立修改，勿用 fixture 覆写或回退。

### 当前玻璃工作区显式业务入口

玻璃会话的「提供商登录管理」默认只查看缓存。Linux 交互入口默认用系统 `xdg-open` 打开用户明确激活的外链与 OAuth 链接，无需额外开关；`ONEIRON_NATIVE_EXTERNAL_OPENER` 可显式覆盖为可信本机 URL 打开程序的绝对路径。目录准备、登录、打开链接及登出分别由用户点击，原 operation/owner 与实际 helper 收尾保持。

GPUI 工作树的 `./dev.sh` 从当前源码离线增量编译 Rust；可加 `--binary ABS_NATIVE_BIN` 显式复用已有 Rust 二进制。默认业务启动先只读核验工作树内锁定 Pi SDK 的两份 RPC 文件和 Oneiron 宿主补丁；发现原版、混合补丁或缺依赖时直接提示对应恢复方式。预检通过后并行准备 Rust 与 Node 后端。Rust 每次由 Cargo 检查当前 `oneiron` 目标，日志区分增量命中和重新构建，只采用本次 Cargo 报告的可执行文件。多个工作树并发开发时应分别配置 `CARGO_TARGET_DIR`，可共享依赖缓存和工具链。

Node 按工作树复用 `.oneiron-cache`，每次从独立的 `0700` 暂存目录运行。支持 Unix 权限的安全工作树优先使用 `out/`；在 NTFS/FUSE 等模拟权限的挂载上，启动器在用户缓存目录（`$XDG_CACHE_HOME`、`~/.cache`）下创建该工作树专用的私有目录，并打印 `using private staging`。显式指定的安全临时目录（如 `TMPDIR` 指向另一块盘）优先，系统 `/tmp` 最后尝试。若报 `EDQUOT`，请查看日志所列目录的用户配额；`df` 显示的是全盘余量。依赖仍从所选工作树解析。命中时校验缓存并还原到本次暂存区；未命中、缓存不可用或需绕过时由 Vite 现建。真实 SDK 补丁预检仍执行；输入变动或暂存产物校验失败仍会报错。Vite 只准备 `agent-sidecar`、`agent-runtime`、`policy-client` 与共享 ESM 块，无需预建 `out/main`，无 Web UI、设置域 sidecar 或依赖安装。

构建失败或收到 SIGINT/SIGTERM 时停止本次在途构建；暂存区仅在写入方退出且应用未启动或已正常退出时清理。退出未确认则保留暂存区，其他启动的暂存区不动。

展开「设置 → 通用 → 外部工具」可指定各创作 CLI、FFmpeg、FFprobe、FFplay、Git 和 Python。Linux 上创作命令优先查 PATH，随后查 `~/.local/bin`、npm 全局目录（含 `~/.npm-global/bin`）、pnpm、Bun、genmedia 和 NVM 各版本的 bin 目录。填写程序的绝对路径，包含空格时也省去引号。点击「检测版本」立即运行本行程序的版本命令；保存后重启生效，留空恢复自动查找。Windows 即梦可选原生 `.exe` 或 npm 生成的 `.cmd`，macOS 同时查找两种 Homebrew 默认目录。Python 设置导出 `PYTHON` 并将所在目录放到 `PATH` 首位，Hindsight 使用独立解释器。

Oneiron 普通启动优先使用 `ONEIRON_USER_DATA_DIR`，否则取绝对 `$XDG_CONFIG_HOME/oneiron`，缺省 `~/.config/oneiron`。在「设置 → 通用 → 迁移旧配置」确认后，完全退出所有实例，再启动一次。启动器复制同级 `pion` 全目录，当前 `oneiron` 留在同级 `oneiron.backup-*`，旧目录保留。请预留一份完整副本的磁盘空间。显式覆盖目录时跳过迁移。Pi 根由本工作树的 SDK 路径助手解析，支持 `PI_CODING_AGENT_DIR`，默认 `~/.pi/agent`。切换前端不搬迁或清理用户数据；正常运行沿原 owner 读取和保存。日常启动忽略旧 `.oneiron-profile-writer.lock`；同时用多个实例编辑同一份设置，较晚的保存可能覆盖较早的修改。显式离线导入是独立维护操作。

工作树只决定构建来源和应用进程的启动目录；普通启动不传 `--read-only-cwd`。初始项目由业务侧从该 profile 的项目登记选择最近可用目录，缺少可用登记时使用主目录。临时 HOME/XDG/Pi 及 fixture 可执行文件回归覆盖启动器参数；普通业务窗口与真实会话未纳入启动收据。

真实 Pi 会话从 GPUI 工作树运行 `./dev.sh` 打开，Oneiron 启动后显示首页，点击顶部「对话」或近期会话进入工作区，再通过侧栏「项目…」检查当前项目。`./dev.sh --probe-only`、内部 `node scripts/dev-native.mjs --diagnostics` 及完整显式业务路径覆盖均跳过默认 Node 构建和状态装配；诊断预览只显示本地样例。直接调用内部 Rust 目标仍须传显式 `--node` 与 `--sidecar`；省略业务路径只进入诊断。

手动覆盖开发路径时，直接用内部启动器 `node scripts/dev-native.mjs` 传齐四项绝对路径，默认只读，显式加 `--interactive` 才写入：

- `--read-only-entry ABS_BUSINESS_ENTRY`
- `--read-only-user-data ABS_ISOLATED_PROFILE`
- `--read-only-sdk-agent-dir ABS_ISOLATED_SDK`
- `--read-only-runtime-entry ABS_RUNTIME_ENTRY`

手动覆盖可另传 `--read-only-cwd ABS_CWD` 固定初始项目；省略时同样由业务侧发现。profile 与 SDK 根仍由调用者显式指定。所选渲染路径的首个完整帧通过上述准入门后单次启动业务 sidecar，失败或退休后无自动重启；`--probe-only` 拒绝业务配置。

**当前环境继承。** 普通交互入口向 GPUI 与业务 sidecar 继承完整宿主环境，随后覆盖所属 profile、SDK 根和内部运行路径；提供商 API key、云认证及 `models.json` 引用的变量沿此环境读取。Git、PTY、SDK 执行的外部命令也可见继承变量，启动前应审查环境。诊断入口继续使用最小白名单，显式只读入口保留原隔离边界。

四条路径启用只读工作区，附加 `--interactive` 开放文本发送、流式回复、停止及所属会话权限／提问。普通交互历史复用原 `AgentBridge.resolveListedSession` / `openCurrentSessionManager` 与 SDK `SessionManager.open`，旧格式迁移沿原 SDK；显式只读／诊断保留只读适配。普通列表与目录读取保持冷态；明确新建会话或打开会话模型选择器时沿原流程准备 runtime，已有会话点选即可续聊。发送保留原模式、项目信任和权限；`/model`、`/thinking` 接当前选择器，`/resume` 使用当前项目完整已保存会话集合。详细范围见[日常源码记录](native/history/gpui-daily-behavior-parity.md)与[迁移清单](native/migration/gpui-glass-feature-parity.md)。

当前日常行为对齐范围见[源码记录](native/history/gpui-daily-behavior-parity.md)：图片 helper 复用锁定 `image` codec，预览支持 PNG/JPEG/GIF/WebP/BMP/TIFF/ICO 七类栅格及本机 SVG；原文件附件保留格式，AVIF/HEIC 预览由独立图片 worker 按需加载系统 `libheif.so.1`，需对应 AV1／HEVC 解码器。缺少解码器时仍可发送原文件。Enter 复用原 Bridge 的发送／运行中 steer 与队列语义，队列单击操作；草稿保存与发送解耦，草稿、阅读位置、模型选择按所属会话隔离，普通文字引用与符号链接沿原读取路径。业务工作区一次关窗即退休 owner，无额外草稿读取、保存、清理、IME 门、回执等待或再次点击要求；已接纳的文件事务与 Node 子进程操作在正常窗口关闭后沿原 owner shutdown 收尾。picker 的 UI／App 继续持有实际 Future 收尾，关闭意图一次退休，沿原 GPU 收尾路径退出。这些业务交互沿用原验收范围；新增启动收据仅覆盖隔离场景，既有收据仍归各自快照。

API key 提交、登录与登出复用原 `ProviderAuthService`。交互工作区的[终端](feature-contracts.md#原生窗口与终端)按可见窗格自动打开，首次启动 Shell 时由 `TerminalService` 加载 `node-pty`。默认使用项目依赖，`ONEIRON_NATIVE_NODE_PTY_ROOT` 可指定已准备的私有模块，无自动安装。Linux 通知默认从 PATH 调用 `notify-send`，可选显式 helper；状态读取仅读本地状态，无系统探测。终端的本机隔离验证范围见上述契约。

### 历史验证范围

早期输入、只读探针和交互样本见[P3 验收记录](native/history/gpui-p3-g3-acceptance.md)。工作台验证见[P4 记录](native/history/gpui-p4-business-workbench.md)与[同步验证](native/history/gpui-main-sync-review.md#9-同步后集中验证与源码收敛)。这些记录仅覆盖当时的源码和构件。

P4 源码与当前非 GUI 集中验证已收敛，完整 coverage/三套 types/Rust/Node 构件收据见工作台；限定实际进程与 GUI 证据见 [工作台记录](native/history/gpui-p4-business-workbench.md#当前集中证据与失败历史)，G4 待逐域签收。新增 active backend plan/YOLO、owned task append/FD3 权威缓存、完整 session mutation/effects、commands Send 拦截、Git 写/原工作树生命周期、独立 Auth 与异步 OS helper、显式 binary JPEG worker 已中央接源码；optional Store guard 贯穿 precommit，真实未知 FS/child 保原调用/Bridge/策略槽。离线回归仅覆盖所属快照，完整业务/窗口矩阵保持待验。混合拖排 full-members CAS、私有草稿 blob/journal/分页与活窗口 flush、图片原子恢复/双击编号、受控远程资源、Markdown owned block/leaf 高亮/真实 paint 渐显均已接源码。JPEG 8-bit sequential/progressive/multi-scan 为严格有界子集，预算与兼容性限制见[固定矩阵](native/migration/gpui-p4-final-matrix.md)。prepareAuth/登录/登出、SDK/网络/收费及业务副作用仍独立许可。上轮基础接线有定向离线构建/tests/types 结果，各域真实 Store/source 与 unsupported、unavailable、disabled 边界及持久缓存日志见 [P4 记录](native/history/gpui-p4-business-workbench.md)。combined 首失败日志与修后 final 复验分别保留，旧子代理日志按各自源码快照记录；当前 canonical 完整回归与旧定向回归分层。

### 内部设置域 sidecar

`src/host/profile-sidecar.ts` 仅接显式 profile、私有管道和主题/提问设置协议，无 SDK/Agent；它独立于日常业务启动和诊断。仅构建时可生成 `out/main/profile-sidecar.mjs`；隔离设置域的既有证据见 [P1/G1](native/history/gpui-p1-profile-sidecar-evidence.md)。

### 内部 Agent 业务 sidecar（G1）

`src/host/agent-sidecar.ts` 构建为 `agent-sidecar.mjs`，仅接受私有管道及四个显式参数：`--user-data`、`--sdk-agent-dir`、`--node`、`--runtime-entry`。业务协议见 `src/shared/desktop-protocol/agent.ts`，复用 AgentBridge/Git/Verification 及原 Store。原生诊断模式不加载业务入口；业务入口由可信组合宿主装配，开发与验证使用独立 profile。

SDK 宿主补丁使用 `RpcClient.oneironHostVersion`。已有旧补丁的开发环境需从锁定的原版 SDK 重新应用补丁，再用 `node scripts/apply-sdk-patches.mjs --check` 核对。智能体运行包也要同步更新到 `oneiron-hindsight.py` 入口。

SDK host patch 通过 `scripts/apply-sdk-patches.mjs` 的版本/内容预检接入 postinstall；显式 Node 与第四条继承 pipe 为实际执行权限及提问提供同一 owner。开发使用受信本机 Node；运行时与 `policy-client.mjs` 及共享块须保持相对布局与动态导出。旧 Electron `resources/node` 与 asar 解包只属历史布局；候选 Node/SDK/ABI 和构件布局见 [P7](native/migration/gpui-p7-delivery.md)，仍阻断。

退役前的 G1 快照已验证本机无网 Node/SDK fixture 的启动、权限、实际工具、事件、落盘及关闭/重开，Workflow 角色工具上限和实际 Verification 命令均有进程证据。GUI、跨平台、真实 provider/计费与 PTY 深层边界沿各自后续门验收。

## 开发命令（按操作分别准入）

```bash
npm run dev        # 同 ./dev.sh，启动 GPUI 并准备 Node 业务端
npm start          # 同 ./dev.sh，无 Electron preview
npm run build      # 构建 GPUI release 和 Node 服务，不启动窗口
npm run typecheck  # Node 与测试侧 TypeScript
npm test           # 后端 Vitest + 原生入口 Node 回归
npm run test:coverage  # 后端 V8 覆盖率
```

默认构建含[创作工作台](native/creation.md)。基础版用 `npm run build -- --without-creation`，开发启动用 `ONEIRON_NATIVE_DEV_CREATION=0 ./dev.sh`。两版须配对 GPUI 与 Node，详见[选装与依赖](native/creation-build.md)。

`npm run build` 的 Node 输出位于 `out/main/`；日常启动使用工作树缓存和独立暂存区，无需该目录下的旧构件。旧 Electron 启动参数、npm `dist*`、Electron 安装、`test:e2e`、CDP 脚本和旧发行流程均退出当前入口。开发构建不生成安装程序或发行包。

> 注：pi RPC 子进程启动后会把进程标题改写为 `pi`（`process.title`），
> `ps`/`pgrep` 按 `cli.js --mode rpc` 检索会扑空，检查存活请用 `pgrep -x pi`。

平台升级的进程边界、安全规则与状态机见
[`docs/coding-agent-platform.md`](coding-agent-platform.md)。

Pi Durable 的渐进替换提案见 [迁移方案](pi-durable-migration.md)；仅为设计，当前后端尚未替换。

旧 [实施计划](native/migration/gpui-migration-plan.md) 保留 P0–P7 历史；当前入口和未签收范围见 [切换台账](native/gpui-transition-ledger.md)。Windows 与 macOS 接入开发源码，正式二进制与 X11/XWayland 支持另计。

### 桌面平台支持矩阵

| 层级 | Linux Wayland | macOS | Windows |
| --- | --- | --- | --- |
| 窗口 | Wayland | AppKit / NSView | Win32 / HWND |
| 同帧 GPUI 和玻璃 | Vulkan，保留 GL | 仅 Metal | Vulkan 优先，DX12 备选 |
| 默认配置 | XDG / oneiron | ~/Library/Application Support/oneiron | %APPDATA%\oneiron |
| 外链、通知、终端 | xdg-open、notify-send、Bash | open、osascript、zsh | rundll32、WinRT、ComSpec / ConPTY |
| 本机装配 | install:local / [AppImage](../scripts/desktop-package/README.md#linux-x64-appimage可选本机装配) | .app / DMG 脚本 | Inno Setup 脚本 |

使用 `npm run dev`，Windows 直接走 Node。先按目标准备 Node 依赖、Rust 工具链和 Cargo 缓存（在 `native/gpui` 执行 `cargo fetch --locked --target <目标三元组>`，与启动器共用 CARGO_HOME）。Windows 默认先试硬件 Vulkan，适配器、设备或窗口表面配置失败时继续尝试 DX12。排查时可在启动前设置 `ONEIRON_NATIVE_WINDOWS_BACKEND=dx12` 或 `vulkan` 单独指定，清除变量恢复自动选择。运行中的设备故障沿原退出流程处理。`npm run dev -- --probe-only` 只检查诊断管道，跳过窗口与 GPU。默认交互启动读取真实配置，可用 `ONEIRON_USER_DATA_DIR` 覆盖。平台接线见 [Win32](../native/gpui-windows/README.md)、[AppKit](../native/gpui-macos/README.md)。

[平台检查](../.github/workflows/desktop-platforms.yml)和[安装包构建](../.github/workflows/desktop-installers.yml)分别手动触发，覆盖 Windows x64、macOS ARM64／x64 和 Linux x64。产物为未签名 EXE、DMG 和 Wayland 应用压缩包，下载与可选智能体资源见[装配说明](../scripts/desktop-package/README.md)。历史跨目标 Cargo 检查仅覆盖当时的编译阶段。目标机链接、图形、输入、安装和签名仍需在各自系统核验。

Linux x64 另有[系统包发布流程](../scripts/desktop-package/linux/README.md)。复用四版压缩包，生成 DEB 和 RPM 安装包。手动预览与上传分开，默认关闭自动同步。

Windows 和 macOS 的 Git 目录快照与单文件写入使用主程序私有 `--git-fs-worker`，经原 Git 服务交接目录句柄和提交回执。显式只读历史、草稿、会话文件、附件支持目标系统的路径格式。智能体另需[预备运行资源](../scripts/desktop-runtime/README.md)。参见[本机装配](../scripts/desktop-package/README.md)和[可选签名、公证](../scripts/desktop-sign/README.md)。

### 安装版启动与诊断

安装版直接运行 Rust 主程序。普通无参启动由 Rust 读取随包 `scripts/desktop.json`，在本机解析配置目录、SDK 根、外部工具和业务参数。启动链只创建一个业务 Node 子进程，后续 SDK、终端和工具按各自需要启动。已确认的旧配置迁移、扩展启动参数仍使用一次性配置脚本。开发命令和私有工作进程保留各自入口。

同一配置目录再次无参启动时，第二个进程向原窗口发送激活请求后退出，保留原草稿与阅读位置。Windows 转交前台权限，系统拒绝时闪动任务栏；Wayland 转交启动令牌，聚焦由合成器决定。macOS Dock 或「窗口 → 显示 Oneiron」可恢复隐藏或最小化的窗口，⌘H 隐藏，⌘M 最小化，⌘Q 与关窗均等待原资源收尾。不同 `ONEIRON_USER_DATA_DIR` 和显式参数入口独立运行。

| 平台 | 应用入口 | 普通启动日志默认位置 |
| --- | --- | --- |
| Windows | 开始菜单 → Oneiron，或 `%LOCALAPPDATA%\Programs\oneiron\bin\oneiron.exe` | `%APPDATA%\oneiron\startup.log` |
| macOS | `Oneiron.app/Contents/MacOS/Oneiron`，Finder 双击应用 | `~/Library/Application Support/oneiron/startup.log` |
| Linux Wayland | 系统包 `/usr/bin/oneiron`、本机安装 `~/.local/bin/oneiron` 或解压目录的 `./oneiron` | `$XDG_CONFIG_HOME/oneiron/startup.log`，缺省 `~/.config/oneiron/startup.log` |

`ONEIRON_USER_DATA_DIR` 同时改变日志目录。普通启动从 `main` 入口计时，确定配置目录后重写本次日志。遇到无窗口时先看末行。启用开场时先显示百合，同一设备在后台准备材质。业务连接可与首帧准备并行；完整工作区提交后才处理回包和 SDK 选择。

- `configuration ready`：已解析配置。随后记录窗口、GPU 后端和设备类型。
- `opening present returned`：开场画布的呈现调用已返回。若材质编译较慢，百合停留至工作区就绪。
- `first frame present returned`：完整工作区的呈现调用已返回，屏幕实际可见时间需另测。
- `business sidecar ready`：工作区已收到连接就绪事件。连接早于完整帧时，日志记录工作区处理该事件的时间。
- 关窗时若业务子进程异常退出，`business sidecar:` 行记录退出状态、握手是否就绪（`ready`）、是否请求关停（`shutdown_requested`）、是否收到停止回执（`stopped`）。`stopped=true` 后仍需核对退出码。再次启动前保留这行日志。

返回的错误由 Windows／macOS 对话框或 Linux 终端／桌面通知报告。Windows 的 `oneiron.cmd` 保留为命令行别名；可选桌面快捷方式与开始菜单都直接调用 EXE。

`--version` 只读随包版本，`--probe-only` 只走诊断握手及关闭。两者均跳过窗口和启动日志。`--diagnostics` 打开本地预览。Linux 解压版可在放好目录后运行 `./Oneiron/oneiron --install-desktop` 登记应用菜单，移动目录后重新执行。

## 本机安装（Linux Wayland）

先退出正在运行的 Oneiron。使用与开发入口相同的 Node、已准备好的项目依赖（含 SDK 补丁）和 Rust 离线缓存。Cargo 路径沿用 `native/gpui/dev-runtime.local.json` 或本次环境变量。

```bash
npm run install:local                   # 默认含创作，等价于 bash scripts/install-local.sh
npm run install:local -- --without-creation  # 选装基础版，和上一行二选一
~/.local/bin/oneiron --version             # 查看安装版本
~/.local/bin/oneiron --probe-only          # 仅核对诊断管道，无窗口
```

安装按 `package.json` 当前版本构建 GPUI release 和本次的六个 Node 入口、共享块。已有同平台、支持原生安装入口的 GPUI 程序时可用 `bash scripts/install-local.sh --binary /绝对路径/oneiron` 省去 Rust 构建，Node 后端照常重建。脚本复用当前 Node 和锁文件列出的本机生产依赖，包含嵌套依赖。安装与启动都无需从源码目录加载旧构建结果。

[智能体运行包](bots.md#运行条件)按 `ONEIRON_BOT_RUNTIME_ROOT`、当前工作树、`.oneiron-worktrees/Oneiron-feature-bot` 的顺序定位。安装脚本将已准备的 PostgreSQL 和 Hindsight dev4 复制到程序的 `runtime-assets/stage2/`，两种版本共用。缺少运行包时会提示启动前指定资源根。

- 默认位置为 `~/.local/share/oneiron/versions/<版本>`。绝对 `XDG_DATA_HOME` 可替代 `~/.local/share`。安装完成后，`~/.local/bin/oneiron` 直接链接当前版本的 `bin/oneiron`，安装时移除旧版生成的 `~/.local/bin/pion`，同名的其他命令保留。旧安装目录保留。应用菜单显示 Oneiron，百合图标来自 `native/gpui/icons/lily.png`。Wayland 按 `dev.oneiron.native` 匹配窗口。
- 同版重装直接替换；升级后移除本安装根内原启动器指向的 GPUI 程序，无备份、无自动版本递增。构建失败保留现有入口。历史 Electron 目录、已有独立备份与其他程序目录保持原样。
- 安装只写程序和桌面入口。启动使用上述 Oneiron 配置目录和 Pi 根，外观偏好使用 profile 下的 `ui-preferences.local.json`。安装结束后自行启动。P7 候选维护、许可验收及正式发行仍独立。

## 优化与共享基础设施

`atomic-json-file.ts` 供应用、项目、主题、提问、子代理、能力、提供商显示及会话组织配置复用，调用 Store 成功后提交内存并在退出等待；`process-exit.ts` 为初始化失败、历史操作及退出统一核原进程和真实 stop/exit/stdio。UI 等待到期保原屏障，SDK 清空句柄后仍等原 child；换进程或已启动且缺捕获的 writer 保未知。确认关闭后等原权限通道与所属 RPC，统一释放该实例，迁移碰到同名文件或选择变化也沿此路径。工作区普通停止在真实收尾后允许再次显式启动；永久退出与关闭未知仍保留原状态；`shared/capability-item.ts` 统一纯条目解析。

`SessionDiscovery` 流式投影只读列表，元数据缓存用一次路径 stamp 命中；单文件故障保其已核身份旧值，健康文件继续更新，目录故障保旧列表。Token 直接取同次元数据扫描到 EOF 的结果，省去独立缓存和二次补读。普通 close 已收口拒绝仅本次读取失败，后续可显式重读；真实 pending 继续持读槽。侧栏省略与用量无关的显示元数据 schema，继续校验 entry 身份、已知类型和 usage，账本保完整来源校验。Markdown 按实例最新正文/管线缓存纯解析与高亮树，逐次克隆后执行渐显及安全转换；工具组按真实调用 ID 线性匹配原组身份。调用计数与实机耗时/帧率分别记录。

完成工具 ID 使用 `DatabaseSync('')` 的当前进程私有临时索引；批量提交后才回收对象，rollback/close 未知继续隔离。旧 completed.sqlite 保原样，详见[回执生命周期](native-tool-receipt-lifecycle.md)。普通 JSON/structured-clone DTO 复用字段 schema，来源/owner 在真实边界核验，省去 prototype/descriptor 防御及重复验证。计划只读工具名共用 `shared/capabilities.ts` 并核实际 builtin/SDK 提问来源，能力过滤与普通运行时共用单一 loadout owner/ceiling。

固定安装包的 Pi changelog 使用 readFile 后检查字节预算与 UTF-8。设置 HTML 导出和 `/export` 共用点击时捕获的真实 `SessionCommandTarget`、`exportSessionForCommand` 和 no-replace 发布链，旧 `exportSessionHtml` IPC 已移除，迟到显示回执按 API/选择/卸载退休。发布前仅核私有暂存 metadata、sync/close，无全文读取；非 Windows 保严格 no-follow/nonblock，Windows 用 `O_RDWR` 供 FlushFileBuffers、沿暂存目录继承访问控制，省去 Unix mode 强制检查/chmod，文件/目录身份与无覆盖链保持。Windows 实机导出尚未验证；参考图严格 flags 独立保持。HTML 已核验的明确 RPC 否定允许后续显式导出，丢 ACK/未知 writer 保私有恢复文件并隔离；详见[原生斜杠命令](feature-contracts.md#原生斜杠命令)。

## 渲染性能采样

长会话重点观察双向分页、锚点持位和长正文换行。记录窗口尺寸、缩放、字体与 GPU 路径，分别报告宿主帧耗时、GPU 耗时和实际呈现节拍。

GPUI 帧成本见上文 `ONEIRON_FRAME_PROFILE` 及 [原生帧成本记录](native/history/gpui-frame-cost-profile.md)；全进程与候选性能另沿 [P7](native/migration/gpui-p7-delivery.md)。[Electron 渲染采样](renderer-performance.md)仅留历史方法与证据，脚本已退出。

## 环境要求与坑位说明

- Node ≥ 22.19（内置 pi 的最低要求；本项目在 v24 上开发）
- pi agent 的模型凭证沿用 `~/.pi/agent/auth.json`（子进程自动读取用户级配置，
  默认 provider/model 即 `~/.pi/agent/settings.json` 中的配置）
- 开发使用已准备的 Node 依赖（含 Vite）与匹配的 Rust/离线 Cargo 缓存。依赖安装或补缓存需另行准入；启动器不代装。`postinstall` 仅接 Pi SDK 宿主补丁，不按 Electron ABI 重建。
- 内置终端需与实际运行 Node ABI 匹配的 `node-pty`，缺失或不匹配时显示不可用；不会为此自动联网、重建或回退。

## 会话与界面行为

会话组织、阅读定位和消息展示统一见[会话文件夹与归档](feature-contracts.md#会话文件夹与归档)、[布局、历史与阅读](feature-contracts.md#布局历史与阅读)和[会话统计与输入](feature-contracts.md#会话统计与输入)。下文涉及 React、DOM 或 preload 的描述仅供核对旧版兼容行为。

## 内置提问工具与会话运行时

内置工具按 `src/shared/capabilities.ts` 的 `ONEIRON_TOOLS` 注册，任务工具为 `oneiron_task`。插件或脚本调用请使用新名。旧会话、已保存的工具开关与 Pi `defaultTools` 继续读取。

`oneiron_ask_user` 直接作为 SDK `customTools` 编入 Oneiron，不使用插件商店、用户插件目录、第三方问答插件或运行时生成的提问扩展文件。它每次提出一个明确问题，可给出 2–8 个选项，始终支持自定义回答；无选项时直接输入回答。取消、现有交互通道超时或中止不会选择默认答案，也不代表权限授权。回答保存在会话并发送给模型，不应用来收集密码或密钥。

AI 提问等待设置独立保存到 `userData/oneiron-questions.json`，默认 10 分钟，可选正整数分钟（Node 计时器上限 35791）或关闭超时，下一题生效。同题选择与自定义输入共享原单调期限；回答去掉首尾空白后完整传递。受管运行时经私有管道读取设置，私有 widget 沿原后端、client 和工具回执关联本题。工具确认、扩展与认证沿各自明确期限，保留手动取消与中止。

本地队列按最新输入所属 `agent_settled` 正面凭证及全部 prompt/steer/abort 实际 RPC、检查点、完成监听器收口逐项 FIFO。正常回复、工具错误、权限/提问超时、模型失败或中止均可在真实收口后继续；旧持久 `queuePauses` 忽略，原生任务 pending 与计划完成度独立。单项发送后须等所属本轮实际结束才发下一项；idle、handled、逻辑 stop 和等待超时仅作状态信息，真实 pending 未知继续持槽。

回调核 backend/client/cwd/session/run/token/generation，deny 独立检查，问答取消/空答保原授权边界。已调用 RPC 的队列项保派发尝试，拒绝回包后继续拒绝排队重发；仅调用前本地准备失败保未发项并显示错误，可靠后续收口或手动新输入可重新准入，无忙循环。旧 queued 若有派发/启动/工具证据则隔离为 interrupted，保真实运行恢复、附件与同文不同 ID。异常助手尾部保原 final 分类，FIFO 仅依所属实际收口；SDK 回执与底层 provider 请求/收费状态分别记录。

会话提问与工具权限复用默认展开、可手动收起的卡片，只在所属exact cwd/会话路径显示；切换/隐藏保请求、草稿、展开状态及原期限，不自动回答或授权。面板按任务/队列浮层真实顶部向上避让并留14px，不把浮层高度加入聊天余量；短区域输入/任务浮层各自限高滚动。原生选择题的自定义回答在本地切换，可“返回选项”且保草稿，只有明确提交才发送typed答案。侧栏设置左侧请求快跳点击入口展开/收起缓存列表，悬浮不展开，点击会话复用普通选择，待处理蓝点到请求结束才清；全局认证仍居中且不混入快跳。

会话后端运行编译产物 `out/main/agent-runtime.mjs`：通过 SDK runtime factory 在启动、新会话、恢复、fork 时注册内置工具，再使用上游 `runRpcMode`，继续复用现有请求 ID、会话所属关系、交互队列和 React 对话框。协议虽然沿用上游的 `extension_ui_request/response` 名称，但工具本身是 SDK 工具而不是插件。计划模式仅额外放行 SDK 来源的 `oneiron_ask_user`；问答不创建写入检查点，也不替代后续写入的权限检查。

私有入口只接收 Oneiron 发送的 RPC、项目批准、扩展路径及会话路径参数，不作为完整 pi CLI 对外使用。跨项目替换必须由主进程重新核对目标项目信任并选择对应后端，不能把原项目批准直接带入另一目录。独立项目验证仍按原命令发现和派发机制执行。

当前 Vite 通过 Rolldown 构建 Node 服务和 SDK 子进程，保留 `.mjs` 入口及共享块的相对布局。创作工作台和工具的动态导入在调用处判断 `__ONEIRON_CREATION__`，让 Lite 构建直接移除相关分块。源码审计复用 Rolldown 的 TypeScript 解析器。旧 `out/main/**/*` 的 asar 解包属于切换前打包。运行时接线、RPC 与候选构件分别验收。

## 使用总览与账期筛选

「统计 → 全局统计」与「设置 → 使用总览」共用全局长期本地账本，不绑定当前项目或有限运行统计。面板打开/刷新完整采集固定SDK会话根，后台默认启动补扫一次，后续按会话通知合并采集，可在设置 → 使用总览关闭；采集无文件/行/记录数人为上限。账本仅元信息/哈希，按真实session/entry及已核验lineage去重，删除/迁移等待源 capture，迁移另等已发布目标的 capture，普通统计失败保原账本并提示，实际删除或迁移按文件事务回执报告；复制/分叉保源，SDK 创建成功后采集源与副本，统计失败仅 warning 并保成功路径与所属选择接管；关闭UI不解除真实FS pending。账本为 `oneiron-usage-ledger.sqlite`，首次采集导入同目录旧 JSON 并保留原文件，后续按会话及消息增量提交。`oneiron-usage-ledger.json.lock` 是可复用的空文件。切换前先退出共用此 profile 的旧版进程，保留该文件即可。新版通过 `node:sqlite` 持系统写锁，进程退出自动释放；遇到活跃写者时显示已保存的统计和采集时间，稍后点「采集并刷新」。非空或非普通锁文件、损坏账本均保留并报错。目录身份只核账本直接目录及固定 SDK 根/会话桶，省去文件系统根祖先巡检；JSON 必需字段/回执继续校验，未知字段与旧 checksum 原样保留，无 checksum 强校验或新写入；alias 恢复原身份及回执一致性后可清冲突标记。未变后台采集跳过正文，后台只读取变更会话的回执，显式总览沿全历史去重后投影。

年、账期月、日期筛选互斥。年/日用UTC自然年/日，月起始日1–31本地记住，短月截月末，区间为UTC半开边界；先全历史去重再筛，不从近30日倒推。费用/Token/项目/模型/每日明细同步，候选和coverage保全局，旧成功金额只配其返回period标签。详见[使用总览与长期本地账本](feature-contracts.md#使用总览与长期本地账本)，费用仅SDK估算，不是账单。

## 运行统计与排队消息

原生 `RunStore.onInvalidated` 将更新合并为每 160 ms 至多一次的唤醒。`agent-service.ts` 收到后按当前选择读取 `activeNativeMetrics()`，省去缓存整条运行记录。完整订阅和完成通知仍按所属运行取值。

统计条优先展示 `dispatching` / `running` / `ending` 的运行，没有执行中记录时展示最近实际派发的记录。统计查询使用 `metricsOnly`：主进程和 renderer 都在限制条数之前排除 `queued` 及未派发就丢弃的记录，避免队列占满窗口或把统计切成零；默认运行/恢复查询不变。记录按实际启动或派发时间排序，排队消息只有派发后才进入统计窗口。

当前累计取本会话保留的已派发运行，完整历史另见使用总览。恢复候选、显式续接和激活时的队列恢复使用同一条运行的派发、启动或工具记录。同文的不同消息按各自 runId 处理，恢复时无需匹配历史正文。

## 任务面板与历史分页

任务面板读取 `AgentState.tasks`，不再扫描当前可见时间线来决定显隐。`getEntriesPage` 在分页内容之外返回 `taskSnapshot`，由主进程沿所选叶节点的祖先链查找最新有效任务结果；任务记录不在当前页、经历压缩或位于另一分支时，不会误用窗口内容或废弃分支的任务。

原生任务工具的系统提示和工具提示统一使用跨消息计划策略：AI 根据当前目标与已有任务判断继续、调整或替换计划，不再要求每条用户消息先 clear。同一目标保留任务 ID、状态与依赖，可追加细化；简单问答保留计划但不自动启动无关任务。替换未完成计划前说明取舍，关键歧义先询问。任务数量与粒度按实际可执行、可验收的工作确定；未完成工作可以跨回复保留，不能仅为结束回复标记完成。不新增消息到达时或回复结束时的自动清空逻辑，也不保证每个模型必然采用相同拆分。至少有一项非 deleted 任务、且所有非 deleted 任务都完成时，面板与悬浮槽自动隐藏，完整完成快照仍保留并可通过 list/get 读取；待授权/部分完成不会隐藏。之后 create 自动开启新 planId、任务编号从 1 起，不累加旧已完成目标。同目标追加须先 update 重开旧任务，再 create，保留原身份与依赖；不要在已知后续工作尚未登记时完成最后任务。显式 clear 清空当前计划，但不删除历史档案；保留单一进行中、模式隐藏、权限与分支恢复边界。

原生任务的 clear/create/update/delete 在返回前同步追加 `oneiron-task-state` 分支完整快照，提交失败回滚内存和 nextId，list/get 不新增提交。原生恢复、分页快照及用户轮次归档同时识别自定义提交与旧工具结果，codemode 嵌套调用即使没有独立工具消息也能持久恢复。

实时自定义提交、`tool_execution_end`、任务结果的 `message_end` / `entry_appended` 可独立更新快照，不要求工具开始行仍在页面中。工具调用 ID 使用有界去重；恢复请求记录 revision，请求期间的新任务结果优先。错误/缺失数据与有效空列表分开处理：明确清空才清空已有任务，普通历史加载失败保留当前快照。时间线缓存另存任务状态，分页不覆盖它；真实会话切换、复制/分叉或删除活动会话重置任务作用域。任务历史由 `deriveSessionTaskRuns` 单独处理：新原生快照按 planId 跨用户消息聚合同一目标，锚点保留目标首次出现的用户消息；同目标重开更新原档案，新目标即使复用任务编号也独立归档。自定义提交与工具结果镜像不重复建档；旧无身份快照仍按原用户轮次规则投影，不补造身份或重写历史。

## 模型/API 错误提示

`agent/modelError.ts` 在 renderer 中保守分类常见模型/API 错误，生成短中文说明和操作建议，不改写提供商诊断。HTTP 413 默认提示请求内容过大，只有明确的 token/上下文证据才提示上下文超限。`ChatMessage` 默认折叠技术详情，原文保留且不做逐字符动画；实时错误使用 polite 播报，历史回放保持静默。

实时助手错误以最终 `message_end` 为准：临时错误可被成功或中止终态清除，显式错误没有诊断时仍显示失败提示，默认用户中止不显示红色错误。助手错误在历史回放中保留；压缩失败在实时会话中单独标注，不从 `agent_end` 重复追加。

较旧和较新历史页共用严格身份归并，在 reducer 当前状态上应用，避免跨页恢复、最终错误与分页返回竞态导致重复。已知持久化/私有 live 身份优先且不得冲突；未知终态仅以双方唯一的实际 SDK 消息时钟和完整终态内容桥接，未结束的助手仅允许无歧义的实际消息时钟匹配。真实 entry 已证明属于另一行时先排除它，不按循环中剩余候选猜测。同文甚至同毫秒的真实重复发送仍需保留。

缓存与 live 快照互并不等于已对齐磁盘：没有真实 entry ID 时不登记历史对齐，也兼容旧缓存的错误标记；否则后续分页会追加同一轮副本。当前快照先到、缓存后到时保留已知助手 entry ID，仅从完整缓存补齐快照明确标记截断的字段；Main 的 text/thinking 裁剪标记仅取同消息真实投影损失，继承旧 partial 标记还须核对应字段值相同；字段已变沿本次投影判定。实时 final 复用快照字段保护，真正空 final 仍权威。带身份的 start/delta/end 只认领唯一对应消息；用户新 start 不凭时钟/文字接管旧撤销 ID。完整 STATE 更新草稿后，按上述严格规则收敛已分裂的助手副本。归并保留消息和工具详情的 React key。完整 live 轮次可能长于最新历史页：先完成严格身份归并，再以顺序一致的唯一共同锚点安置未定位开场和早期工具，不将它们一律放在最新页尾部；中段 older 页仍保留完整 live 顺序。历史页先于 STATE 时使用完整 replay 顺序（不只新增行），后续 STATE 新增行不能重排既有显示；完成态也须验证最终回复仍完整存在，且在没有后继可显内容时保持显示末位，不能仅凭 DOM 中还能找到正文便忽略它被移到早期工具上方的错位；无可靠锚点或顺序冲突时保守回退，不解释私有 ID 序号、时钟或正文为顺序证据。冲突的已知身份不能当唯一锚点，也不因重复裸磁盘页再追加副本。older 的新增计数只计真正新增行，回填 entry/result-only 不冒充新行；仅迁移已有行仍按保留 DOM 行的实际布局位移补偿阅读位置，并保留请求期间的主动上滚，不恢复跟随或由补偿连锁请求分页。成功压缩按 SDK 摘要、保留边界和压缩前 token 数匹配；历史 wire 保留这些元数据，兼容 retain-none 的自指边界，不新增 IPC 频道或改变调用校验。

## pi SDK 兼容与缓存预热

Oneiron 当前将 pi 精确锁定为 1.4.0，依赖与解析以 `package.json` / `package-lock.json` 为准，Node 最低要求仍为 22.19。升级依赖不会更新正在运行的安装版。子代理从 `AgentSession.systemPrompt` 继承有效系统提示，不读取新版已移入 transcript 的旧 `agent.state.systemPrompt` 字段。消息撤销校验支持 SDK 的独立 `usage`、`context_edit` 与不保留旧消息的压缩边界；上下文编辑只影响模型输入，不改写原始聊天记录或撤销时恢复的原文。旧进程真实退出屏障仍须保留。

### 工具与能力开关

设置 → 工具与能力提供工具、MCP、Skill、子代理和扩展入口的独立开关。极简只开启 Pi 核心八工具，标准将全部 desired 开启，无 Skill 只关闭技能；它们只是一次性批量写入，之后单项修改不受模式约束。配置独立保存到 `userData/oneiron-capabilities.json`，不改写用户 Pi/MCP/认证文件；旧配置缺文件时 inherit 原行为，坏文件拒绝默认覆盖。

`capability-catalogue.ts` 通过只读 SettingsManager storage 和已安装包元数据枚举，跳过未安装/不匹配资源、禁止包管理器全局位置探测命令，不构造 ResourceLoader/ModelRuntime 或执行工厂。目录不启动会话、认证或 MCP；动态能力仅由已有可信运行时补充，unknown 不推测。资源使用来源绑定 ID，目录 revision 与 desired revision 分开；4096 项只约束显示，完整资源集合继续参与 SDK 加载/执行过滤，包 manifest 与 convention fallback 沿锁定 SDK 解析结果。

`runtime-host.ts` 在加载前过滤可选扩展入口，`agent/capability-policy.ts` 再过滤最终 Skill、工具声明/发现/嵌套和晚注册；模式从所选真实分支状态读取，`defaultTools` 正负规则及计划/权限/实验门共用单一执行 ceiling/loadout owner，计划只读集合统一引用 `shared/capabilities.ts` 并核真实工具来源；计划退出仅恢复进入前真实 active 集合及既有内置提问例外，再按当前 ceiling 删禁用项，保隐藏选择。prompt 文本仅作提示；pattern 共用锁定 SDK 的 matcher 语义（仅 `*` 特殊，其余字符字面匹配）。`agent/capability-mcp.ts` 对锁定 SDK 1.4.0 适配纯 `config.js` 读取器，在 native MCP 启动前覆盖真实 enabled，不执行配置命令/凭据解析；该读取器并非公开 root export，版本/布局不符时 fail closed。disabled 定义仍保留，不能让同名注册补位。旧插件自行管理的连接不受原生服务器开关接管，需关闭相应扩展入口。

原生思考设置沿 `capability-state.ts::setSdkThinkingLevel` 调 SDK setter；适配 SDK 忽略否定响应的实现时，只接管同步派发的这一次 `send`，发出后即恢复。回复沿原请求 ID、超时和 `getData`，其他 RPC 保原方法。

Bridge 显式保存后将全部 retained 后端标待应用，仅在所属轮次及实际调用/检查点/完成监听器收口后，优先于下一本地 FIFO 用公开同路径 `switchSession` 替换 runtime；未落盘空会话以 `newSession` 恢复精确模型、思考、名称和模式/子代理偏好并映射新路径。旧分支/队列与 Composer/草稿不重建，SDK cancelled 保旧来源；替换未知失败及 MCP 真实 close 失败隔离，不自动重启/重试连接。SDK 最终核验后的本地会话模型偏好保存错误单列，保已确认应用状态。`native-extensions.ts` 保留真实 close Promise；SDK replacement 与 RPC 外层可能重复 bind，同 factory 共享 start/close Promise，不重复启动。状态回执只读真正命名来源的 getCommands 描述，保持与 prompt 分离；应用 epoch 拒旧查询和中间默认模型，已确认替换后退休旧来源，无累计替换次数寿命门，真实 pending/未知 close 继续持槽。

SDK 1.4.0 RpcClient 会将业务负响应抹成普通 Error。`agent/capability-state.ts` 的窄版本适配仅观察所属实际 client 的原始 getData 解码结果，以 WeakMap 关联 `set_model`/`compact` 的有限明确无副作用否定及 `export_html` 的明确失败响应；后者确认 writer RPC 已结束，允许后续显式导出。未知 transport/timeout、丢 ACK 或同文普通 Error 继续守原隔离。升级 SDK 时应复核或替换该内部适配，不能仅靠错误字符串放宽隔离。

设置页保跨卸载实际保存槽、API/cwd/scope/generation 隔离与可见 pending 轮询，分开展示保存/应用状态及 desired/available；IPC 复查所属窗口/活主帧。完整协议见[功能约束](feature-contracts.md#工具与能力开关)。相关回归源码位于 `tests/unit/capability-{settings,catalogue,mcp,policy,bridge,ipc}.test.ts` 与 `tests/renderer/CapabilitySettingsPage.test.tsx`；本次仅静态检查，未执行测试、类型检查、构建、GUI、真实模型或 MCP。源码修改不更新正在运行的安装版，不能据此宣称已发布或远端资源已停止。

### SDK 与 CLI 能力边界

Oneiron 通过 `agent/native-extensions.ts` 向 SDK 显式注入 CLI 同源的 MCP、codemode 和 tool-search factories，`runtime-host.ts` 使用此注册入口；`capabilities.ts` 仅读取 catalogue 及所属既有 runtime 的已核验元数据，沿 desired/trust/来源身份过滤，扫描不构造 ResourceLoader 或执行 factory。三者沿用 `builtin` / `replaceable` 身份；未设置 Oneiron 能力偏好时不临时覆写 `defaultTools` 来开启 codemode/tool_search，两者遵循 Pi 原生默认 inactive；用户显式 `defaultTools`（如 `["+codemode", "+tool_search"]`）、MCP 的 codemode/deferred 曝光或 Oneiron 单项开关可请求激活，但能力开关不扩大显式 SDK 执行范围；旧 `pi-mcp-adapter` 注册的 `/mcp` 可以替换原生 builtin，不能双启或仅凭原生注册宣称原生 MCP 已活动。用户禁用扩展、`noExtensions` 和显式工具集合（包括空集）必须持续生效，不能只依赖启动时的 `defaultTools`。能力扫描仅读取已安装资源元数据，跳过缺失包，不执行 factory、不连接 MCP 服务器或读取认证凭据；动态未登记项保持未知。`ExtensionToolContext.executeTool` / `tools` 是执行上下文契约，不自动新增工具。

#### 原生 MCP 配置与启动边界

原生 MCP 使用用户 `~/.pi/agent/mcp.json` 与项目 `.pi/mcp.json`，配置采用 canonical `mcpServers` 结构。项目配置只在用户信任项目后生效，并受用户全局服务器配置基线约束；Oneiron 不自动迁移凭据、删除旧插件或改写用户配置。RPC 下 `/mcp` 提供文字状态及 login、logout、reconnect 操作，不承诺 CLI 自定义 TUI 在 GUI 中可用。尚未进行真实 MCP 服务器验证，卸载旧插件前应逐项复核配置兼容性及所用服务器，不能承诺所有插件均可移除。

启用的服务器会在会话启动阶段、工具调用之前后台连接：stdio 可启动子进程并继承完整环境，`!command` 可执行命令，HTTP 可触发 OAuth。工具调用权限闸门不覆盖这些启动副作用，也不是 OS 沙箱；仅隐藏/禁用工具曝光不停止既有连接，服务器配置 `enabled: false` 才停止连接。启用配置前应先审查服务器、命令及环境暴露风险。

#### MCP 只读状态列表

“技能与工具 → MCP”查看所选现有后端的状态、登记工具数和曝光方式。刷新只读主进程缓存，不创建后端或 manager，不发 prompt、调用模型、启动/重连服务器或认证；服务器原有的启动副作用仍按上一节处理。旧插件接管 `/mcp`、原生未启用、没有后端、等待/超时及格式不支持均单独显示，不从工具目录、注册或历史推断连接。工具数来自 `connection.tools.length`，不是当前模式可见或获准数量；`starting` / `disabled` 是原生格式的派生显示，不是额外的连接状态。

SDK 没有公开结构化状态 getter。`agent/mcp-status-observer.ts` 仅适配 `shared/mcp.ts` 中已核对的 SDK 版本：捕获真正 builtin 的空参数 handler，检查成功的原生启动和 `getCommands()` 的 builtin 来源，并使用所属 SDK `extensionRunner.createCommandContext()` 的真实 RPC 上下文。传入的固定窄上下文仅有 RPC mode 与一次 info notify，活 session/model/control 接口保持私有，不执行旧插件同名 handler。每 3 秒观察一次，前次读取未完成时仍可采样。关闭／替换退休旧观察的发布资格；原生连接和关闭仍由 SDK 持有。

`shared/mcp.ts` 按 SDK 文字格式作白名单投影，只保留名称、状态、曝光和 connected 的工具数。私有通知接收时规范化一次，缓存读取复制 typed 快照，页面省去重复 schema 投影。原始错误、配置尾部及其中的路径、URL、headers、命令参数不进入状态列表；未知格式整份转为未知。限制只覆盖 Oneiron 投影，不限制 SDK 构造原始状态字符串的开销。`__oneiron_mcp_status_v1` 是私有传输标记，不是插件身份或认证边界。

私有 widget 在 `AgentBridge` 的 live/正文/任务/计费及普通扩展 UI 之前消费。`mcp-status-bridge.ts` 绑定捕获的 client、后端池身份、cwd/path 和主窗口 owner；typed IPC 另校验主帧，读取不登记会话变更。Main 维护独立单调 revision、由该后端持有的退休 runtime ID 集合、私有单调收件时间和过期锁存，12 秒没有新观察就隐藏旧列表，墙上时钟回拨不能复活缓存。公开 `receivedAt` 只是收件时间，不是连接探测。

`McpStatusPage.tsx` 仅在页面打开且可见时订阅并每 3 秒读缓存，推送优先于旧读取；scope/后端及同步 selection generation 拒绝迟到结果。页面用局部在途状态防重复读主进程内存缓存；隐藏/卸载/换代退休回调，新页面可独立读取。页面单调 deadline 隐藏过期列表，相同 revision/receivedAt 的缓存不续期。关闭、隐藏、切 tab 清理计时器/订阅，服务器生命周期独立。模拟回归不证明真实服务器兼容或可卸载全部旧插件。

#### 原生脚本、费用与结果投影

codemode 明确启用 `models: true`，允许脚本调用模型（包括分类和图片生成），可能使用付费服务。外层 codemode 每次执行必须取得 `allowOnce`，确认声明费用风险，并同时检查 `read`、`write`、`shell`、`network`、`external` 五类权限；任一 deny 阻止执行。此授权不是逐模型调用审批，不应声称每个脚本内部模型调用均单独确认。

父级中止信号阻止新派发、屏蔽进度，宿主无额外调用次数和固定期限；宿主继续等待原 SDK execute，挂起继续占槽。取消结果只保一次 SDK 已返回 usage 并丢弃迟到正文；SDK sandbox 仍可能先于模型/认证 Promise 返回，未回报的用量及底层请求/收费停止状态保持未知。模型调用的原 SDK usage 只沿既有累计计费链路汇总，不充当父会话上下文占用，不额外重复上报。嵌套工具事件保留 `parentToolCallId` 供过滤，不另建独立的根 transcript 或重复统计。

codemode、MCP 工具及 MCP resource 的图片结果沿通用 PNG/JPEG 检查投影，格式未识别时给出提示。`structuredContent` 保留给 SDK 的程序化调用，renderer 在 `projectAgentDisplay` 白名单及节点/深度/字节预算内接收显示副本并省略该字段；预算耗尽时整项省略受影响的 `content` 项，保留其余结构。codemode 包装进度与 final，final 只投影一次；MCP 动态/resource 工具沿结果 hook。任意文字/base64、脚本/store/参数仍可能进入记录，识别/净化范围有限。SDK 可能把原图保存在 OS 临时目录而非项目中，metadata 未保证清除。

计划模式重新应用白名单，并在执行时阻止 codemode、tool search 与动态 MCP，不能借嵌套执行绕过；子代理继续限定为父级可见的 SDK 内置编码工具并使用 `noExtensions`，不扩大原生扩展或模型脚本范围。

RPC `prompt` / `steer` / `followUp` 的返回值表示输入接受、排队或被扩展消费，不表示模型运行完成。`handled` 不保证有 `agent_settled`：`AgentBridge` 按 backend、运行、派发 token 与事件 generation 只释放没有新事件的自身预留；扩展启动的新运行不能被迟到回复收尾。队列更新按本次派发的精确账本归属，不用相同文本清除其他消息。

renderer 以最终助手内容为准，真正空 final 会移除旧 streaming 草稿。验证按相关 cwd 检查实际在途，互不牵连的项目继续可用。

会话可从首条用户消息开始持久化，不应等待助手回复才承认会话文件。分支回退仍保留独立 `usage`、`context_edit`、retain-none 压缩边界、真实退出屏障与路径隔离；`process-exit.ts` 对私有 `RpcClient.process` 的适配须随锁定 SDK 复核，`stopWithProcessExit` 提供有界等待入口；写入许可仍取真实 stop/exit/stdio 屏障。

### 提供商升级注意事项

新增自定义提供商的密钥提交复用 Pi 公共 `ModelRuntime.login`，由 Pi 原生凭证存储锁内合并；Oneiron 不再整写 `auth.json` 或用旧快照回滚。临时 runtime 从仅目标提供商的私有最小配置初始化（不含用户密钥），禁初始刷新，不调用会触发全量后台刷新及无关 `!command` 凭据解析的 `registerProvider`；登录后只等待目标同步，finally 清理临时配置。空密钥仅在 `models.json` 写非敏感本地 fallback，不读写或迁移旧凭据；已有 OAuth 按 Pi 原生 handler 规则解析，无 handler 时不静默降级。凭据先于模型元数据提交，两者不是原子事务：同步/元数据保存失败会明确说明可能已保存或已保存，不自动重试、不回滚凭据；宿主认证目录在成功或失败后失效，失败不自动重载后端。

Pi 1.4.0 将 `kimi-coding` 改为 Chat Completions；自定义 `models.json` base URL 覆写需要包含 `/v1`。Oneiron 不自动改写用户端点或历史模型选择。任务、提问、子代理和计划模式在上游仍主要是扩展示例/基础 API，并非当前桌面契约的完整等价实现；保留必要的 Oneiron 领域与权限适配。

OpenAI 的 “Sign in with ChatGPT” 登录通过 SDK 请求稳定安装设备 UUID。`ProviderAuthService` 按需使用 SDK `SettingsManager` 的 global-only 设置，不混入项目设置，并等待 `flush()`、检查独立错误队列；保存失败不能宣称设备 ID 已稳定。此登录接入不读取或迁移用户凭据。

Azure 的提供商 ID 从 `azure-openai-responses` 改为 `azure`。使用 Azure 的用户需要检查 `auth.json`、`models.json`、全局/项目 `settings.json` 及 Oneiron 会话模型偏好中的提供商引用；Oneiron 不自动迁移这些配置或历史。提供商 ID 与 API 类型不同，API 类型 `azure-openai-responses` 仍有效，不能全局替换该字符串。

验证报告应分别列出静态检查、类型检查、相关模拟回归、全量测试、coverage、构建、安装、GUI 与真实 API 的实际执行范围；依赖锁定、源码适配或模拟测试不能替代其他范围的验证，真实认证/API 调用需要单独授权。

沿用 pi 的缓存预热设置；子代理内存设置继承父级的 `off` / `streaming` / `idle`，不写用户配置。预热可能额外调用模型并产生费用：主会话按 backend 实例、项目/会话、提供商与条目时间归入最近已派发运行（预热返回的模型别名不必等于配置 ID），子代理独立 usage 随结果累计。两者只更新累计用量，不覆盖真实上下文占用。子代理按本次子会话生命周期持有真实 usage ID 去重；主进程按会话路径与 entry ID 保留完整回执，随运行账本原子保存。旧版本曾经淘汰回执的时间下界保持原值，该范围仍可能漏记首次到达的旧事件。无匹配已派发运行的费用不虚构运行、不算给未来队列；完整记录保留在 SDK 会话文件，运行统计仍仅代表已加载运行，不是整个会话账单。

## 用户消息撤销

用户消息的“撤销”回到该消息之前，将文字和图片恢复到空输入框；所选消息及之后的条目仍在同一 JSONL 的旧分支中，不回滚项目文件。已有草稿（含纯空白）、附件或异步读取时不覆盖；确认后冻结输入直到恢复完成。撤销与现有 Git 检查点“撤销本轮修改”是不同操作。

typed IPC 校验主窗口、主帧、会话 ID/路径及预期叶节点。`AgentBridge` 从 IPC 进入时预留异步变更，空闲门控包含运行、压缩、队列、派发/收尾 Promise、检查点及完整运行账本。先停止对应空闲 SDK 子进程，通过共享 `process-exit.ts` 核真实 stop/exit/stdio；有界 UI 等待到期保原监听/屏障，所属 RPC/检查点也须实际收口后才授写入许可。等待中隔离路径；UI 超时后，迟到原屏障成功仅回收对应实例，等待期间的发送、排队等复用失败保原退出提示，只有 client/cwd/path/选择代际与原提示仍匹配时才恢复 ready 并清除此错误；恢复只更新状态，不重试撤销或自动启动后端。逻辑 stop/start、池清理或迁移保原隔离；已启动且缺捕获屏障的 null writer 继续拒绝。此私有进程适配须在 SDK 升级时复核。

`message-revert.ts` 只在旧写入者退出后重新校验完整文件、当前分支及内容，用 SDK `branch(parentId)` / `resetLeaf()` 和普通 custom 标记持久化新叶节点，不直接修剪 JSONL、不生成摘要或调用导航扩展。内置计划扩展关闭时不重复保存未变化状态，避免无意义地移动叶节点；真实的退出期间历史变化仍拒绝旧请求。随后只重新加载会话后端，不重建窗口或终端；子代理按既有后端重建规则恢复默认开启。

历史跳转条活动标记按参考点所在的用户轮次识别，不提前选中参考点之后的下一条；同长度历史替换、布局变化及索引迟到均合并到动画帧重算，重算本身不滚动、不恢复自动跟随或触发分页，明确点击目标仍优先至用户实际滚动。

消息分页、索引、模式及任务历史按所选分支祖先链读取；完整诊断条目/树仍保留旧分支。renderer 作废旧缓存及在途读取，显式 revision 释放旧阅读高度、手势和分页延续；普通缓存刷新仍保护手动阅读。实时会话首次持久化及元数据落盘都会更新叶节点，后端暂时无状态不等同于用户切换。撤销成功后即使后端重启或历史刷新失败仍保留草稿恢复结果；更换项目/会话后的迟到结果不注入新输入框。上下文占用标记待更新，历史计费用量不删除。

## 提供商模型显示

设置 → 模型与提供商提供“模型显示”开关，默认全部显示；关闭只过滤 Oneiron 提供的模型候选列表，提供商目录仍保留该项以便恢复。已有会话、SDK 注册/直接模型选择、子代理的认证路径不被禁用，不删除配置或凭据、不登出、不自动选择替代模型、不停止或重建后端，所以运行中也可以调整显示。

主进程通过所属主窗口/主帧校验的 typed IPC 保存到 userData 的独立 `oneiron-provider-visibility.json`，开关的持久化与过滤不改写 SDK models.json/auth.json；提供商目录仍沿既有流程读取 SDK 配置/认证元数据，不把隐藏当作停用或退出登录。缺失文件默认显示，坏格式、读取失败或超过 64 KiB 不覆盖；至多 256 个隐藏 ID，读写串行并复用 `atomic-json-file.ts`，提交成功后才更新内存；显式读取可重试已收口失败，坏源继续禁写，退出等待真实读写。每次显示切换只读取一次提供商 snapshot，保存后在同一快照投影 enabled，省去二次 catalogue/runtime 创建。只读提供商/可用模型刷新共享尚未完成的本地 runtime 初始化，仅失效已完成缓存；真实认证/配置 mutation 的强制失效独立保留。模型目录读取先等待既有 mutation 槽实际收口，再读取其最终 snapshot；应用最新偏好，显示设置失败直接报错；保存失败保持原状态。目录请求按 revision/owner 隔离，挂起操作真实收口后才释放交互门，显式新目录状态不被旧乐观缓存覆盖；与正常 SDK 模型可用性/认证状态分别展示。

## 内置子代理

输入框内的「子代理」开关控制 `oneiron_subagents` SDK 工具，默认关闭；构建模式下可随时开关，运行中关闭会中止当前子任务。开关属于对应的后端会话，切换项目不会操作另一个后端；重建后端或重启应用后恢复默认关闭，不自动恢复正在运行的并行任务。#86 退役独立 `/agents` 工作流，不改变此开关。

开启后，在工具可用且参数可读时，系统提示要求主 AI 先评估复杂任务的独立子任务，有安全拆分时主动调用 `oneiron_subagents`，不必等用户再次要求；简单任务、强依赖工作及冲突修改仍直接处理。当至少两个独立任务已就绪且上限允许时，应在一次调用的 `tasks` 数组中组成 2 至当前上限的有效任务批次，避免连续发起多个单任务调用；各主要阶段重新评估并行机会，依赖任务等前置完成再派发，不为填满上限虚构工作。上限为 1 或只有一个有效子任务时仍允许单任务。运行时 `executionMode: sequential` 串行化的是批次，批次内通过 `Promise.all` 并发执行，不能误改为允许重叠批次以绕过限制。开关本身不启动模型任务，实际委派以工具调用为准；提示策略不保证每次回复都会使用子代理，也不替代工具授权。若其他模式隐藏了工具或参数读取失败，提示不委派，不能为满足协作偏好重新激活受限工具。

`src/main/agent/subagents.ts` 使用 SDK customTools 和编译内联控制命令，不安装第三方插件。设置 → 会话提供全局默认参数：每批并发数、超时分钟、每个子代理的轮数和结果字符数均为正安全整数，默认分别为 3、10、24、16000；超时受 Node 计时器上限 35791 分钟约束。每批任务数量不能超过配置的并行上限，超出会明确拒绝。模型选择按逐任务 `model: { provider, id }` > 全局 `defaultModel` > 父模型生效；逐任务 `model: null` 明确继承父模型，省略则用批次默认。设置 → 会话的“默认子代理模型”通过独立 `getSubagentModels` typed IPC 沿所属 `ProviderAuthService` 读取 SDK 本地 `getAvailableSnapshot()`（现有 `allowModelNetwork:false` factory），不依赖主会话候选刷新或 Oneiron 提供商显示过滤，不发起登录或模型请求、不启动后端或切换主模型。目录至多 4096 项，页面等待期限 10 秒，保留 owner/generation 与主帧/窗口身份隔离；超时只停止页面等待，不宣称中止 SDK 初始化；bridge 将普通目录读取共享为单槽至 Promise 真正收口，重开页面或替换窗口沿用 pending；遇既有提供商 mutation 先等其真实收口，避免发布中间目录。提供商配置强失效退休外层旧槽，旧 Promise 继续观察，旧结果拒绝发布且仅清理所属槽。空目录或失败明确提示，保留原选择，不冒充只有继承候选。旧设置缺 `defaultModel` 规范化为 null，恢复默认值也回到继承。用户未指定子代理模型时主 AI 必须省略 `task.model`，使用设置默认，未设置才继承父模型；仅用户明确指定时才逐任务覆盖，不自主选择或使用 null 绕过默认，SDK 提供商 ID 与模型 ID 精确匹配，不按 API 类型或展示名猜测，未知/当前不可用只使对应子任务失败，不静默回退或自行登录/修改凭据。运行时只读所属已有 `ModelRuntime.getModel/getAvailableSnapshot`，提示候选至多 64 项/8 KiB UTF-8，扫描有界且标记部分目录；可用快照不保证远程请求成功，不同模型可能产生不同费用。子会话使用选定模型及经 SDK 按模型能力限制的思考等级（设置默认优先，null/旧缺字段继承父会话）、父级系统规则、最近用户约束和相同项目目录，独立内存上下文，并在父会话下显示一个只读临时子会话；最终摘要与模型回复用量仍随父级工具结果保存。结果正文按该批配置限制，超出另附明确截断标记。子模型回复用量计入累计计费统计，不改写父会话上下文占用。

主会话中的 `oneiron_subagents` 工具卡展示整批任务数，并直接列出每项名称/状态，有结果时点击整条名称/状态行独立展开或折叠摘要，左侧箭头指示；不再提供单独摘要按钮，无摘要行保持静态，原生整行按钮保Enter/Space与键盘焦点，不切换父工具展开；无底色任务行整项（名称、状态及整行入口）用普通行渐显的共享时钟，历史恢复等待 DOM 顺序扫描后按工具头→各任务从上往下显现，noReveal 不注册，状态/展开更新不重排延迟。透明度改为可感知的连续线性淡入：历史字符/行 220/280ms、实时字符/行 440/560ms；排队间隔仍为历史字符1.2ms（上限180ms）/行20ms、实时字符2.4ms（上限360ms）/行40ms，不继续延长串行等待来冒充渐变。快速 token 更新及正常流式收口不提前取消尚未完成的字符动画，保留原延迟和位置节点，只为新增内容启动；Markdown 采用 layout-committed 的有界活跃窗口（至多128批/4096活跃字符），单timer回收，超出直接显示，不延迟或丢弃正文；解析格式树变化仍可能重建节点，不宣称所有Markdown编辑保持同一DOM。思考、工具与子摘要共享字符时长，工具/审查文字分组回收等待该组末字符结束或对应更新后的安全期限，保留 reduced-motion 和静态旧行回退。这是同一真实批次内的显示行，不是额外 SDK 工具调用，也不证明请求数等于已启动模型数。进度与终态通过 `details.subagentBatch` v1 携带原输入索引，重名不作为身份；旧 `details.results` 只在完整有序 final 时兼容，旧完成顺序 partial 不猜各项状态。显示投影至多 100 项/名称 80 字符/摘要 2048 字符每项、整批摘要最多 16 KiB UTF-8，按剩余项公平分配并提示裁剪，不带临时正文、原始任务参数或用量。后台快照只保留名字及该白名单元数据，显式 `subagentBatch` 字段裁剪保护同身份已接纳摘要，真实新状态仍优先，未标裁剪的空/缺失终态不补旧值；保持原工具 ID、终态优先及不变引用，不重复计费。

父会话下的子列表可独立展开/收起，默认展开并显示子会话数量；原生 disclosure 在同一父行刷新/重排时保留收起状态，收起不停止子任务或关闭已选查看，最后一个子会话消失时移除空分组。临时子会话通过会话列表直接选择，复用普通 `ChatTimeline`、`ChatMessage`、`ToolCallItem`，而不是另做查看面板或“返回父会话”按钮；点击父行或其他普通会话行切回。显示投影依据 observer 真实 `message-N-text/thinking` 共同身份合并消息，数字 key 只作显示定位，原行顺序不按数字重排；明确 `running/completed` 行状态控制流式呈现，旧无状态包保守显示，不猜 SDK entry ID、任务提示词或错误。父时间线、输入框及草稿保持挂载与阅读位置，查看时父统计/历史导航/任务/队列/输入控制隐藏且 inert；子滚动使用独立普通导航，`viewportActive` 在实际条件挂载后绑定 wheel/touch/键盘/尺寸观察，关闭清理；主动阅读后增量不回底部，无磁盘分页。同一可信子身份的 revision 更新只触发新正文读取，等待期间保留旧有界正文、DOM、展开状态和正文原 revision；新终态摘要立即停止旧流式呈现，旧/迟到读取仍由 generation、binding、revision 与期限门拒绝。首次父路径补绑可保留数据，真正身份/已知路径变化或过期仍清空。只读消息保留普通 Markdown 格式、思考折叠与工具卡片，但不挂载 URL 图片/HTML/可导航链接或解码工具预览，不提供发送、分叉、撤销或项目回滚。选择当前父行只结束查看，不调用 SDK switch/start/reload；选择其他普通会话才沿原切换流程，不改变父权限、队列或计费。完成、失败或取消真正收口后保留 30 分钟，主进程及页面按单调时钟清理，重复读取/终态不续期；挂起的取消、逻辑 stop、未知退出不能冒充已结束。查看记录只存应用内存，退出 Oneiron 即清理，不生成或删除正常 SDK 会话文件；父级摘要和委派参数仍留在正常历史，不承诺所有子代理文字都从历史删除。

展示采用单独的宿主私有 RPC 通道，不将快照加入父工具 details/history。首个 starting widget 按真实 root source 最佳努力接纳，无预留配额/同步 ACK；来源失效或发布失败仅降级为普通批次摘要。显示通道独立于执行授权；每项模型派发继续核取消、可见工具/模式、权限、并发与预算，真实中止仍阻止新派发。创建同时核对捕获的 backend/client、nonce、运行中的 native SDK custom-tool root receipt；私有标题/key/nonce 不是恶意同进程插件或 OS 安全边界。backend/退休来源随真实父工具结束、已确认 runtime 退休与记录到期回收。批次/tombstone 与退休 runtime 无累计数量寿命阈值，旧包仍凭捕获 backend/client 及真实活父工具 receipt 拒绝复活。图片、任意结构内容、签名和 usage 不传入查看层；普通工具文字不解码 base64。高频快照合并，列表只推摘要，正文按需读取；隐藏窗口或关闭查看后停止采集，实际在途 IPC 收口前仍持单槽。撤销后隐藏所有旧父分支的已有后端 incarnation，新分支的子任务可正常显示。

子代理仅取得父会话当前启用的内置编码工具，不加载插件、提问或任务管理工具，不递归委派。每次调用转发父级实时 `beforeToolCall`/`afterToolCall`，保留计划模式门控、项目权限、YOLO 和首次写入检查点；委派工具本身不提前创建检查点。子工具 ID 带独立前缀，通过非序列化的 `oneiron.subagent.abort` Symbol 将取消信号传到内置权限交互；关闭、超时、父级中止均不代表批准，批次结束清理所属子工具的待确认请求。

兄弟子代理的写入和命令执行串行化，读取及模型推理可并行；仍需由主 AI 分配不重叠的文件范围并检查结果，这不是工作树隔离或冲突自动解决，也不是 OS 沙箱。输入框按钮使用会话 ID 校验的 typed IPC；切会话后的迟到动作不得修改新会话。关闭本功能不宣称能禁止任意 shell 子进程。

配置由主进程 `SubagentSettingsStore` 保存到 userData 下的 `oneiron-subagents.json`，所属主窗口通过 typed IPC 读取/保存，参数在 UI、主进程与运行时校验。默认模型与思考等级选择后自动保存，数值修改仍需保存按钮；自动保存沿用已确认数值并保留当前数值草稿。`defaultThinkingLevel` 接受锁定 SDK 的 `off/minimal/low/medium/high/xhigh/max`，null/旧缺字段继承父会话，实际等级由 SDK 按子模型支持处理。初读失败禁写并允许只读重试；回执须匹配提交配置，失败保留选择供显式重试。页面关闭保留实际保存单槽，重开等待收口再读取，owner/generation 拒迟到。主进程串行读写并复用 `atomic-json-file.ts`，仅 ENOENT 初始化，其他失读/坏配置保源并拒绝普通覆盖，退出关闭准入并等待真实读写；已有后端通过 `ONEIRON_SUBAGENT_SETTINGS_FILE` 在每批开始时读取并深拷贝/冻结含默认模型身份与思考等级的快照，逐任务模型及思考等级在首次等待前捕获；设置/UI/IPC 不共享可变嵌套模型对象，下一批使用新值，不中断当前批次，也不改变当前子代理开关；新建或重建后端默认开启子代理。未创建配置时采用默认值，配置损坏/不可读时明确报错，不绕过限制。按钮与相邻输入控件统一为胶囊形，关闭时悬浮使用中性底色，开启时为实心主题色并显示勾号和「已开启」，不只依赖颜色区分状态。

## 独立设置与插件目录

独立设置复用串行读写与 `atomic-json-file.ts`，保各自 schema/预算及 owner 发布门。已收口读取失败可显式重读，坏源拒普通覆盖；保存失败保草稿供显式重试，页面关闭/超时仅退休显示回调，真实操作继续在退出 drain 内。普通已收口保存或 FD close 失败仅本次失败，可显式重读/重试；进程等资源 owner 显式报告的 `closeUnknown` 仍保留隔离，实际 pending 继续等待。

shell 高风险关键词仅在详情提示，审批依 shell 策略及既有命令 network 识别；目录外/敏感路径等真实风险继续单次确认并由后端拒绝长期记住。权限局部修改/reset与批准的读源、继承合并、owner 定位及发布全程共用单一队列，原子发布成功才提交内存并通知。Store 的实际读取持槽至收口，失败后可显式重读修复源；校验成功才解除该故障，坏源继续 deny/禁覆盖。验证保坏读写隔离；启动恢复的普通已收口保存失败只 warn，保已读状态并继续打开工作台，后续显式保存可重试，实际 pending 继续等待且显式 closeUnknown 保留隔离；验证策略合并、快照计算与 runs 保存共队列，原子发布成功才提交策略，失败保原 autoRun/autoRepair；普通已收口保存错误保原错误，后续显式操作可重试，避免失败路径补写掩盖首次错误；实际 pending/显式 closeUnknown 继续保留。

官方插件目录共享同一实际 pending，待 fetch／正文／取消收口后释放，成功后开始缓存期限。保留字段、链接与安装源校验，错误保旧成功缓存。安装须显式用户操作；CLI 沿首次捕获的绝对 Node 路径直接执行，等待 callback 和实际 close。

## 主题与窗口材质

主题保存、字体和背景见[界面与主题](feature-contracts.md#界面与主题)。GPUI 在窗口内合成玻璃，F12 打开画面参数，采样和合成细节见[渲染说明](../native/raytrace/README.md)。

## 分支操作

新建 worktree 使用 `<主项目>/.oneiron-worktrees/<清洗分支名>/`（重名加后缀），即使从关联工作树创建也放到主项目内，但仍从请求工作树的 HEAD 开始。创建前保留原内容地追加 Git 本地 `info/exclude` 根锚定规则，并检查忽略确实生效，不改项目 `.gitignore`；特殊路径通过 NUL 登记解析。已有外部 worktree 不自动搬迁。分支菜单的项目内删除仅放行管理目录的真实直接子工作树，其余目录与生命周期安全门不放宽。

#86 退役仅移除功能源码。旧 `.pion-workflow-worktrees/` 等角色目录、登记、分支、`pion-workflows.json`、角色权限及历史原地保留，不迁移或自动清理。

普通分支权限继续继承主项目：新布局不误用同名子目录策略，旧 flat 路径沿标准 Git 管理文件与回指确认主根，而不拆分项目/分支名称猜测。非标准外置 Git 元数据不推断归属；不迁移权限配置。

### 提交图（GitCommitTree）

工作区工具栏的“提交图”可打开只读提交图：SVG 分支/合并连线、HEAD、本地/远程跟踪分支、提交型标签，以及选中提交的 Hash、父提交、标题、作者和日期。只显示本地仓库已有的可达历史，不 fetch、不启动 Agent。按拓扑顺序每次加载 200 条；固定 tips 通过 Git stdin 传递，引用/HEAD/浅克隆边界变化时拒绝旧分页并要求刷新。系统 Git 必须支持全局 `--no-lazy-fetch`，不支持时查询失败，不去掉限制重试。

面板首次打开才加载，之后隐藏/停靠保留 DOM、选中项和阅读位置；隐藏不轮询，重新打开保留旧视图并提示刷新。Git 快照通知只标记过期，避免打断阅读；跨项目/API/开关 generation 拒迟到，实际 IPC 直到收口才释放读取槽。回归源码覆盖数据、面板、布局与 IPC；模拟断言不替代真实 Git/Electron 验证。

### 工作树删除

分支操作菜单保留重命名及“删除分支与工作树”的路径确认，保留会话历史。删除前先切走当前工作树；主工作树保持。沿已登记路径与分支，目标后端等实际进程、stdio 及权限通道收尾。SDK 停止报错且确认退出时释放该实例并报告本次错误。明确操作执行非强制 `git worktree remove`，成功后沿原权限与占用检查执行 `git branch -d`，省去已移除目录的路径查询。

目标工作树的运行、排队、权限等待、压缩/收尾及相关终端与验证按实际占用处理；终端按初始绑定目录检查，不追踪 shell 后续 cd。退役的角色目录原地保留。旧 Agent/终端/命令退出尚未确认时保留所属 cwd 占用，迟到原真实收尾后回收；真正未知继续隔离，目录别名、映射未知同样拒绝。后端停止只为安全收口，不删除或迁移会话记录。

两步 Git 操作分别结算。移除后删分支失败会提示部分成功；刷新失败保已确认结果。命令报错时须核对磁盘，外部进程仍可并发修改。

P6 原生终端、系统端口与私有 Node ABI 准备见 [P6 历史记录](native/history/gpui-p6-terminal-system.md)。当前默认入口为交互工作区，F12 由外观设置占用。

## 模块化布局、终端与系统外链

- 项目、会话、审查、终端和 GitCommitTree 使用可嵌套横向/纵向分栏，浏览器面板已退出；标题拖排与菜单保持原行为。
- 当前 `oneiron:dock-layout-v3` 保存布局树及比例。严格读取旧 v1/无版本四槽与 v2，验证整树后剪除 browser、折叠单支并补合法缺失提交图；其它比例/顺序保持。读取不写回，显式修改才保存 v3，旧 key 和初始坏缓存保留。
- 切到「终端」后直接输入。可见分栏也会按当前项目或工作树打开或复用进程。原进程保留自己的目录。退出后保留末屏，可点「重新打开」或下次切入时重开。
- Linux 使用 `/bin/bash --noprofile --norc -i` 和 Oneiron 提示符，保留宿主 PATH 与工具链环境。Shell 启动文件、个人 Readline 配置和磁盘命令历史均跳过。终端共用「设置 → 外观 → 页面字体」的代码字体。
- GPUI 的 Alacritty 终端保留 3000 行回滚。隐藏面板保留 Shell；点击「结束终端」或关闭窗口后，等待真实 onExit 才释放目录占用。服务缓存最近 8 个退出快照，应用重启后无命令重放。
- Ctrl+C 中断命令，Ctrl+Shift+C 复制选区，Ctrl+Shift+V 粘贴纯文本。终端按当前系统用户权限运行，可访问项目外目录，独立于 Agent 工具确认。
- 浏览器入口和商店网页标签已删除。GPUI 工作台新增常驻插件页，目录、已安装和手工源使用原生组件；用户级安装/卸载需明确风险确认，项目级暂未接入。
- 普通 Markdown 与包详情链接经显式点击/中键/键盘激活调用 typed `openExternalLink`，限制有界、无凭据 HTTP(S)，真实主窗口/主帧与异步所属复核；失败可见提示，无网页 fallback。只读子会话无可导航链接；OAuth 保原专用端口。

P7 显式迁移、五叶 Dock/冻结分页收藏排序/显示偏好与阅读、候选/启动/Linux 并列安装维护/四层审查/性能/手动 CI 的源码与剩余门见 [P7 进度](native/migration/gpui-p7-delivery.md)。所有工具默认不运行目标程序；真实构建/候选检查/系统采样、安装和默认切换分别授权。旧 Electron 构建/quality/release 仅作历史对照；候选与正式发布仍阻断。

## 当前目录入口

- [GPUI 窗口与业务模块](../native/gpui/README.md#当前源码组织) · [渲染与平台适配](../native/README.md) · [帧采样](#渲染性能采样)
- [运行事件](../src/main/agent/agent-bridge/run-events.ts) 更新 `RunStore`，Bridge 保留队列、检查点与监听器。撤销前的真实退出屏障在 [process-exit.ts](../src/main/process-exit.ts)。
- [宿主适配](../src/host/README.md)：Node sidecar、runtime 和策略管道复用 `src/main/` 的领域服务与 `src/shared/` 协议。主题、模型显示、能力、提问和子代理设置各自持有 [JsonSettingsStore](../src/main/atomic-json-file.ts) 实例队列。
- `scripts/`：开发启动、构建与独立候选维护工具；[单元测试](../tests/unit/README.md)按领域归组，[创作用例](../tests/unit/creation/)与其他单元测试共用[递归发现](../tests/test-files.ts)；[原生入口测试](../tests/native/)使用 `node:test`。

根目录 `art/` 是 Git 忽略的本机原件和演示媒体。开场取 [Rust 百合](../native/gpui/src/opening/mark.rs)，像素城市取 [场景定义](../native/raytrace/src/landscape/scenes.rs)。界面优先使用已安装的 `Fusion Pixel 10px Mono zh-Hans`，缺失用系统字体；代码优先 Maple Mono，缺失用系统等宽字体。均可在「设置 → 外观」指定字体名或本机绝对路径。

[附件与文字引用](../src/main/agent/image-inputs.ts)共用文件读取逻辑。项目采用 [MIT 许可](../LICENSE)，依赖与素材另见[第三方声明](../native/licenses/THIRD_PARTY_NOTICES.md)。
