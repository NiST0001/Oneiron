# Oneiron · 第三方软件与服务声明

Oneiron 自有代码采用 [MIT + NO CLAUDE（MITNC-1.0）](Oneiron-LICENSE.txt)，Copyright (c) 2026 Oneiron contributors。此前按 MIT 发布的代码保留[原版权及许可声明](legacy-MIT.txt)。第三方组件保留原权利人、许可及适用的附加通知。以下清单覆盖源码输入和可选组件，具体安装内容随平台与功能选择而异。

## Pi、Node.js 与终端

- **Pi 1.12.0** — Copyright (c) 2026 Earendil Inc.，[MIT 原文](node/pi-1.12.0-LICENSE.txt)取自[上游 v1.12.0](https://github.com/earendil-works/pi/blob/v1.12.0/LICENSE)。Oneiron 修改了 SDK 的宿主接入、运行时与权限通信。Pi MCP 附 [Anthropic MCP SDK 通知](node/pi-mcp-modelcontextprotocol-notice.txt)，Pi Schema 附 TypeBox 通知（T11）。
- **Node.js** — 实际运行时自带的许可与嵌入组件通知见安装根的 `node/LICENSE`。当前 [npm 依赖清单](node-current.md)按锁定路径区分嵌套版本，T 编号对应[许可及通知正文](node-notices.txt)。同文合并，保留来源差异。三个 AWS 包对应上游 v3.1188.0 的根许可（T03）。`proxy-agent-negotiate` 1.1.0 的发布包和对应源码目录均未附独立版权行，T63 列出作者、源码及 MIT 标准条款。
- **终端** — [node-pty](node/node-pty-1.1.0-LICENSE.txt)、[winpty](node/winpty-LICENSE.txt) 与 [Microsoft Terminal](node/microsoft-terminal-v1.23.12811.0-LICENSE.txt) 分别保留通知。预编译组件按实际交付文件复核。

## 桌面、图形与字体

- [Rust 清单](rust-current.md)按 GPUI 锁文件覆盖所有目标、开发和构建依赖。许可和附加通知见 `rust/pkg/`，原[取证表](rust-selection.json)仅适用于名称、版本及 Cargo 校验值相符的条目。组合许可的 AND 条件同时适用。MPL 覆盖文件参见[源码与获取方式准备记录](SOURCE-OFFER.md)。
- **GPUI 0.3.0** — `gpui`、`gpui_platform`、`gpui_platform_{linux,windows,macos,apple}` 和 `gpui_renderer_wgpu` 来自 [Zed GPUI `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`](https://github.com/zed-industries/gpui/tree/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9)，采用 [Apache-2.0](rust/pkg/gpui-0.3.0/LICENSE-APACHE)。Oneiron 修改了核心的同步开窗与透明标记顺序，Win32 和 AppKit 接入共用 WGPU，Apple 保留调度、显示同步、钥匙串和进程信息服务，Wayland 适配键盘、异步剪贴板、文件拖放和指针交互，WGPU 加入同帧合成、文字投影和玻璃重放。
- **GPUI 补充通知** — 核心与 WGPU 的文字渲染改编自 [Microsoft Terminal](https://github.com/microsoft/terminal/tree/1283c0f5b99a2961673249fa77c6b986efb5086c/src/renderer/atlas)，见 [MIT 原文](assets/microsoft-terminal-MIT.txt)。WGPU 的曲线覆盖计算改编自 [SlugPixelShader.hlsl](https://github.com/EricLengyel/Slug/blob/be3c13eb7d63f9e8aa5c583e42d92c374cb91d98/SlugPixelShader.hlsl)，见 [Slug MIT 通知](assets/slug-MIT.txt)（版权行取自 `shaders.wgsl`，条款采用 [SPDX MIT 标准文本](rust/spdx-v3.26.0/MIT.txt)）。
- **gpui-base 1.2.0** — [Longbridge GPUI Kit](https://github.com/longbridge/gpui-kit/tree/418ca9386eed10fc33e1d2bf778fb987180366b5/crates/base)，采用 [Apache-2.0](rust/pkg/gpui-base-1.2.0/LICENSE-APACHE)。
- **历史版本** — 保留 [`gpui-pre` 0.3.16](https://github.com/zed-industries/zed/tree/344bcda06a42124147911e689684d48a8853ef6b) 的 [Apache-2.0](rust/pkg/gpui-pre-0.3.16/LICENSE-APACHE) 和 [gpui-base 0.13.0](https://github.com/longbridge/gpui-kit/tree/24bbe05a8345e463355792e6d070f2269aec2e7a) 的 [Apache-2.0](rust/pkg/gpui-base-0.13.0/LICENSE-APACHE) 原文。
- **wgpu 与 Naga 31.0.1** — 来自 [gfx-rs/wgpu](https://github.com/gfx-rs/wgpu/tree/c1581b33f57e9fa48a2fa9dcaa2f7d367abd4951)，许可任选 MIT 或 Apache-2.0。保留 wgpu 的 [MIT](rust/pkg/wgpu-31.0.1/LICENSE.MIT) 与 [Apache-2.0](rust/pkg/wgpu-31.0.1/LICENSE.APACHE) 及 Naga 的 [MIT](rust/pkg/naga-31.0.1/LICENSE.MIT) 与 [Apache-2.0](rust/pkg/naga-31.0.1/LICENSE.APACHE) 原文。Oneiron 修改了 Naga 的 Vulkan SPIR-V 布局处理。
- **历史版本** — `gpui-pre` 0.3.10（Zed `08cbb88a152c3751a43e853425a70e9f631a5918`）的 [Apache-2.0](rust/pkg/gpui-pre-linux-0.3.10/LICENSE-APACHE) 和 Naga 30.0.1／30.0.2 共用的 [MIT](rust/pkg/naga-30.0.1/LICENSE.MIT) 与 [Apache-2.0](rust/pkg/naga-30.0.1/LICENSE.APACHE) 原文继续保留。
- **Wayland** — [协议许可](assets/wayland-protocols-COPYING.txt)、[xdg-shell](assets/wayland-xdg-shell-copyright.txt)、[wlr-layer-shell](assets/wayland-wlr-layer-shell-copyright.txt)。窗口模糊使用 `ext-background-effect-v1`。
- **Noto Color Emoji** — Copyright 2013 Google LLC，[SIL Open Font License 1.1](../gpui/fonts/OFL.txt)。其余系统字体由用户环境提供。

## 可选智能体运行包

随附智能体的安装包在 `runtime-assets/stage2/postgres/licenses/` 提供 PostgreSQL 和 pgvector 许可。`hindsight-facts-v1-dev4/` 下的 `licenses/` 提供 Hindsight、Oneiron 许可和 `wheels.json` 安装记录。CPython 许可在 Windows 的 `python/LICENSE.txt`，macOS 和 Linux 的 `python/lib/python3.11/LICENSE.txt`。Python 包通知见 `python-packages/` 下各包的 `.dist-info`、[补充许可](memory-current.md)及 [MPL 源码下载](SOURCE-OFFER.md#python-packages)。

## 外部服务与用户素材

Oneiron 是独立项目。即梦、Codex、EvoLink 等名称仅用于说明兼容性，商标归各权利人所有，未宣称官方合作或背书。即梦适配通过用户单独安装并登录的 `jimeng-novel` 命令行工具工作，Oneiron 不附带该工具、账户或积分。服务的地区限制、授权、计费和输出用途以各方适用协议为准。用户应对上传的文件、肖像、声音和生成内容取得所需权利。系统 FFmpeg、编解码器及其他外部工具按实际取得的版本和许可使用。
