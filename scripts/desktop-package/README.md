# Oneiron 桌面装配

## 通过工作流构建 Windows、macOS 和 Linux

在 GitHub Actions 手动运行 [Desktop installers](../../.github/workflows/desktop-installers.yml)，勾选 `authorize_ci_dependencies`。选择已包含本次源码的分支。每个目标分别构建、装配并通过 `--probe-only` 检查诊断管道，产物从该次运行的 Artifacts 下载：

| 目标 | Artifact | 内容 |
| --- | --- | --- |
| Windows x64 | `Oneiron-unsigned-x86_64-pc-windows-msvc` | Inno Setup EXE，首次安装默认基础版，勾选「创作工作台」装创作版 |
| macOS Apple Silicon | `Oneiron-<edition>-aarch64-apple-darwin` | 未签名 DMG |
| macOS Intel | `Oneiron-<edition>-x86_64-apple-darwin` | 未签名 DMG |
| Linux x64 | `Oneiron-<edition>-x86_64-unknown-linux-gnu` | Wayland 应用 tar.gz，解压后执行 `./Oneiron/oneiron` |

`edition` 为 `lite`（基础）、`creation`（创作）、`agent`（智能体）或 `full`（创作和智能体）。macOS 和 Linux 每种架构并行编译 Lite 和 Creation，再分别加入智能体运行环境得到 Agent 和 Full。Windows 同一任务依次编译两次并组装统一安装器。GitHub Actions 按目标、配置和工具链缓存 Rust 依赖，首次运行建立缓存。macOS 装配命令分别追加 `--edition lite --installer` 或 `--edition creation --installer`，每次使用独立输出目录，保留现有单版本装配入口。

Windows 本地制作双版本安装包时，先用 `npm run build -- --without-creation` 构建，运行 `node scripts/desktop-package/package.mjs --runtime out/desktop-runtime --output out/lite --edition lite` 暂存基础版，再用 `npm run build -- --with-creation` 构建创作版，运行 `node scripts/desktop-package/package.mjs --runtime out/desktop-runtime --output out/desktop --lite out/lite/oneiron --installer`。两次使用同一源码与目标架构。省略 `--lite` 时只装配当前构建。

Linux 在 Ubuntu 24.04 上编译 node-pty，复用临时用户目录内的本机安装，再从解压目录核对启动和 PTY 加载。压缩包内的 `oneiron` 直接链接 `bin/oneiron`。用户可在最终目录执行 `./oneiron --install-desktop` 添加应用菜单和图标。macOS 使用 GitHub 托管的 Mac 构建，无需提供 Apple 账号。Developer ID 签名与公证另见[签名说明](../desktop-sign/README.md)。

默认先调用 [Desktop agent dependencies](../../.github/workflows/desktop-runtime.yml)，在四个原生环境编译 PostgreSQL、pgvector 并准备 Python 和 Hindsight。每个目标移动目录后用临时数据库检查扩展，导入记忆模块并核对迁移树。已有同仓库、同配方的完整成功运行时，可填写 `runtime_run_id` 复用四份 `oneiron-runtime-<平台>-<架构>` 构建输入。下载桌面应用只需上表所列产物。

Windows 首次安装默认关闭创作、智能体和桌面快捷方式。开始菜单始终指向同一原生 EXE。完整工作流要求四个目标都提供数据库和记忆服务。运行依赖缺失时修复后重跑，避免漏掉 Agent 和 Full。工作流仅构建未签名介质，诊断探针跳过 GPU 与业务。

## 本机装配

在目标系统的仓库根目录操作。先备好 Node ≥ 22.19、锁文件对应的项目依赖（含开发依赖、已打补丁的 Pi SDK、目标架构的 `node-pty` 预编译文件）及 Rust 离线缓存。`npm run build` 生成同一版 GPUI release 和 `out/main/` 六个 Node 入口；基础版改用 `npm run build -- --without-creation`。

另建 `runtime/metadata/`，在 `runtime/node/` 放目标架构的 Node 原件和 `LICENSE`。用同架构宿主生成元数据（此步会执行指定 Node，只读取版本、平台、架构、ABI 和文件摘要）：

```powershell
# Windows PowerShell，ARM64 时将 x64 换为 arm64
node scripts/native-node-pty-cli.mjs --probe --platform win32 --arch x64 --node (Resolve-Path runtime/node/node.exe).Path | Out-File runtime/metadata/node-probe.json -Encoding utf8
```

```sh
# macOS，Intel 时将 arm64 换为 x64；使用单架构 Mach-O
node scripts/native-node-pty-cli.mjs --probe --platform darwin --arch arm64 --node "$PWD/runtime/node/bin/node" > runtime/metadata/node-probe.json
```

默认从 `lily.png` 生成多尺寸图标，可用 `runtime/Oneiron.ico` 或 `runtime/Oneiron.icns` 覆盖；[智能体运行包](../desktop-runtime/README.md)放在 `runtime/runtime-assets/stage2/` 下的 `postgres/` 和 `hindsight-facts-v1-dev4/`，使用对应平台和架构。

```sh
node scripts/desktop-package/package.mjs --runtime runtime --output oneiron-stage
```

输出目录须为新路径。默认读取 `native/gpui/target/release/oneiron[.exe]`，沿用环境或 `native/gpui/dev-runtime.local.json` 的 `CARGO_TARGET_DIR` 和环境变量 `CARGO_BUILD_TARGET`；自定义布局按构建日志传 `--binary`，`--main` 和 `--modules` 可分别指定 `out/main` 和 `node_modules`。装配只复制已备文件，保留本次入口引用的共享块，跳过旧块。

- Windows / Vulkan、DX12：生成 `Oneiron.iss`，开始菜单直接打开 `bin/oneiron.exe`。主程序使用 GUI 子系统，构建时由 `native/gpui/build.rs` 嵌入百合图标和版本信息。`oneiron.cmd` 兼容终端调用。同一命令追加 `--installer` 调用 PATH 中的 Inno Setup 6.3+ `ISCC.exe`，生成当前用户安装包，默认安装到 `%LOCALAPPDATA%\Programs\oneiron`。
- macOS / Metal：生成 `image/Oneiron.app`，Finder 直接启动 `Contents/MacOS/Oneiron`。追加 `--installer` 使用系统 `hdiutil` 生成带 `/Applications` 链接的 DMG。

两种命令均只作本地装配。正式版和预发布保留自动化启动、PTY、许可及附件核对，人工实机验证改为可选。

## Linux x64 AppImage（可选本机装配）

从已解压的任一版 `Oneiron/` 开始。先准备本机 `appimagetool`、匹配的 x86-64 Type 2 运行头及其许可原文。脚本复用已装配的程序和服务，显式指定本地运行头。只需检查 AppDir 时省去第二行的三个参数，每次使用新的 AppDir 目录。

```bash
node scripts/desktop-package/appimage.mjs --source Oneiron --appdir Oneiron.AppDir \
  --runtime /path/to/runtime-x86_64 --runtime-license /path/to/LICENSE --output Oneiron.AppImage
./Oneiron.AppDir/AppRun --probe-only
./Oneiron.AppImage --appimage-extract-and-run --probe-only
```

`AppRun` 直接链接到 `usr/bin/oneiron`。运行环境仍需 Wayland、兼容的系统库和图形驱动。放好 AppImage 后可执行 `./Oneiron.AppImage --install-desktop`，菜单指向镜像文件，图标复制到用户数据目录。移动后重新登记。发布前另核运行头许可、启动和实际挂载。当前 CI 继续交付 tar.gz。

## Linux 系统包与 AUR

正式版四份 tar.gz 上传后，在 [Linux packages and AUR](../../.github/workflows/linux-packages.yml) 填写标签，先选 `preview`。安装包和 AUR 可分别发布。四版映射、八个附件、凭据、校验与补发步骤见[发布交接](linux/README.md)。

## 发布前交接

装配返回目标平台、版本、路径及安装器配置。发布状态以 GitHub Release 为准。[签名和公证脚本](../desktop-sign/README.md)默认只输出计划。签名版先生成目录，省去 `--installer`，按目标架构核对 Node、PTY、GPUI、智能体运行包和依赖许可。`native/licenses/` 内含目标平台 GPUI 的 NOTICE 和 Apache 原文、实际装入的 Node 包声明 `target-node.json`。安装工作流另按目标记录 Cargo 普通依赖的许可声明 `target-rust.txt`。按实际装配清单补齐第三方声明，再分别授权签名、公证与发布。

- Windows：在签名机核对已有第三方签名，对自有 EXE、DLL 使用 Authenticode 和可信时间戳，先验内层再由 `ISCC.exe Oneiron.iss` 构建安装包。给安装包签名后用 `signtool verify /pa /all /v` 核验，并在干净用户下检查安装、升级和卸载。
- macOS：核对主程序、Node JIT、原生模块和内嵌工具的 Hardened Runtime 权限。用 Developer ID Application 按从内到外的顺序签名，核验应用包后生成并签名 DMG。在获准上传后使用 `xcrun notarytool submit` 和钥匙串配置文件提交，接受后用 `xcrun stapler staple`、`validate` 验证票据。离线检查 Gatekeeper 和首次启动。

证书、钥匙串和公证凭据留在签名机；手动 CI 仅运行无窗口检查。
