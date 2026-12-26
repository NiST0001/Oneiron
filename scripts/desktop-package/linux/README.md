# Linux 系统包与 AUR 发布交接

[Linux packages and AUR](../../../.github/workflows/linux-packages.yml) 复用 [Desktop installers](../../../.github/workflows/desktop-installers.yml) 的四份 Linux x64 原件。默认关闭自动发布。保留原始 tar.gz；新增四个 DEB、四个 RPM 和一份独立校验清单。AUR 收录配方，从同一 GitHub Release 下载原件。这里未托管 APT／DNF 软件源。

## 发布会话操作顺序

1. 将 `.github/workflows/linux-packages.yml`、`scripts/desktop-package/linux/`、共用的 `scripts/linux-desktop.mjs` 和回归 `tests/native/desktop-linux.test.mjs` 随源码合入默认分支。按原流程构建，核对许可和版本。在公开的正式版 `vX.Y.Z` 下附上四份 `Oneiron-X.Y.Z-<edition>-linux-x64.tar.gz`。从 Actions 下载时先解开 Artifact 外层 ZIP，压缩包内应为 `Oneiron/`，包含 `bin/oneiron`、`lily.png` 和 `LICENSE`。核对原件的 SHA-256 和公开下载地址。
2. 在 **Actions → Linux packages and AUR → Run workflow** 选择包含本流程的分支，`tag` 填实际 Release 标签，`mode` 先用 `preview`，`revision` 默认 `1`。预览仅读取 Release，结果留在本次 Actions Artifacts，不需要 AUR 凭据。预览与发布各自从原件装配，以发布那次的校验值为准。
3. 核对下表和两个 Artifact。仅发安装包选 `packages`；首次同步 AUR 前完成下方配置，再选 `aur`。两边都就绪后可选 `all`。两项各自提交，部分完成时只补发缺少的一侧。
4. 核对 Release 的八个附件，下载后用 `sha256sum -c Oneiron-linux-packages.sha256` 复核。逐个检查 AUR 包页的维护者、版本、来源和校验值。仅将已公开可用的入口写进发布说明。

| `edition` | DEB／RPM 包名 | AUR 仓库名 |
| --- | --- | --- |
| `lite` | `oneiron` | `oneiron-bin` |
| `creation` | `oneiron-creation` | `oneiron-creation-bin` |
| `agent` | `oneiron-agent` | `oneiron-agent-bin` |
| `full` | `oneiron-full` | `oneiron-full-bin` |

- `linux-packages`：`Oneiron-X.Y.Z-<edition>-linux-amd64.deb`、`Oneiron-X.Y.Z-<edition>-linux-x86_64.rpm`、`Oneiron-linux-packages.sha256`。仅附件上传任务使用 `contents: write`。补发会替换同名派生附件与这份清单，原件和原发布清单保持。若启用了不可变 Release，先在本地装配，随原件一起上传到草稿，发布后只同步 AUR。
- `aur-recipes`：每个仓库一份 `PKGBUILD`、`.SRCINFO` 和 `dev.oneiron.native.desktop`。`makepkg --printsrcinfo` 在 Arch 容器中以普通用户运行。`publish-aur.sh` 依次更新四个仓库的 `master`，跳过内容相同的仓库。重跑同一发布沿用原修订，修订配方时递增 `revision`（对应 `pkgrel`、DEB 修订和 RPM Release），下一版本从 1 开始。补发 AUR 时选择当前正式版，避免把公开配方退回旧版本。

## 一次性配置

只发 DEB／RPM 时使用 GitHub Actions 自带的 `GITHUB_TOKEN`，仓库需允许附件上传。AUR 另需注册 [AUR 账号](https://aur.archlinux.org/)，核对四个包名、投稿条款及维护权限。为 Actions 单独准备可非交互使用的 SSH 密钥，公钥添加到 AUR 账户。私钥仅存入 GitHub Actions Secret。

在 GitHub **Settings → Secrets and variables → Actions** 设置：

| 类型 | 名称 | 值 |
| --- | --- | --- |
| Secret | `AUR_SSH_PRIVATE_KEY` | 专用私钥全文，保留换行，仅 AUR 推送步骤读取 |
| Variable | `AUR_USERNAME` | 公开维护者名称，省略时使用 GitHub 仓库所有者 |
| Variable | `AUR_EMAIL` | 公开维护邮箱，写入提交、PKGBUILD 和 DEB 维护者栏 |
| Variable | `AUR_KNOWN_HOSTS` | 对照 [AUR 公布的指纹](https://aur.archlinux.org/) 核对后的 `aur.archlinux.org ssh-ed25519 …` 完整 known_hosts 行 |
| Variable | `LINUX_PACKAGES_AUTO` | 可选。留空仅手动；`packages` 只上传附件，`aur` 只推送配方，`all` 同步两边 |

自动模式监听正式版 `release.published`，只适用于已包含工作流和四份原件的版本。仅推标签、发布预发布版、事后补传原件均不会触发本流程。由其他 Actions 用默认 `GITHUB_TOKEN` 创建发布时，改用手动触发。自动开关留空也可显式选择手动发布模式。

## 本地装配与核对

在仓库根目录使用 Node 24、GNU tar、`dpkg-deb` 和 `rpmbuild`。`--archives` 指向四份原件，`--output` 指向新目录。`GITHUB_REPOSITORY` 填实际 `所有者/仓库`，决定 AUR 的公开下载地址。以下命令只写本地产物：

```bash
export GITHUB_REPOSITORY=NiST0001/Pion
node scripts/desktop-package/linux/packages.mjs --tag vX.Y.Z --archives ./archives --output ./linux-dist
# 在有 makepkg 的 Arch 环境下，以普通用户生成 .SRCINFO
bash scripts/desktop-package/linux/srcinfo.sh ./linux-dist/aur
```

仅准备 AUR 加 `--aur-only`，无需 DEB／RPM 工具。源码回归入口：`node --test tests/native/desktop-linux.test.mjs`。正式发布核对包内路径、版本、架构、互斥关系、许可证、原生入口及可选运行包。可用 `dpkg-deb -c`、`rpm -qpl` 查看文件，Arch 在各目录执行 `makepkg --verifysource` 核对公开原件。

三种格式均安装到 `/opt/oneiron`，`/usr/bin/oneiron` 直链 `bin/oneiron`。菜单和图标分别放在 `/usr/share/applications/dev.oneiron.native.desktop`、`/usr/share/pixmaps/dev.oneiron.native.png`。四版互斥，共用原有用户配置。升级和卸载只管理包内路径。已有本机安装时，`~/.local/bin/oneiron` 和用户菜单可能优先于系统入口，可用 `/usr/bin/oneiron --version` 核对。

目标为 x86_64 Wayland，沿用 Ubuntu 24.04 构建的原件，需兼容的系统库和图形驱动。DEB 面向 Debian／Ubuntu，RPM 面向 Fedora；最低发行版、实际依赖和运行兼容性按发布验证结果记录。系统包未签名，AUR SSH 密钥仅用于 Git 推送。
