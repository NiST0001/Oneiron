# Linux 系统包发布交接

[Linux 系统包工作流](../../../.github/workflows/linux-packages.yml) 复用 [Desktop installers](../../../.github/workflows/desktop-installers.yml) 的四份 Linux x64 原件。默认关闭自动发布。保留原始 tar.gz；新增四个 DEB、四个 RPM 和一份独立校验清单。这里未托管 APT／DNF 软件源。

## 发布会话操作顺序

1. 将 `.github/workflows/linux-packages.yml`、`scripts/desktop-package/linux/`、共用的 `scripts/linux-desktop.mjs` 和回归 `tests/native/desktop-linux.test.mjs` 随源码合入默认分支。按原流程构建，核对许可和版本。在公开的正式版 `vX.Y.Z` 下附上四份 `Oneiron-X.Y.Z-<edition>-linux-x64.tar.gz`。从 Actions 下载时先解开 Artifact 外层 ZIP，压缩包内应为 `Oneiron/`，包含 `bin/oneiron`、`lily.png` 和 `LICENSE`。核对原件的 SHA-256 和公开下载地址。
2. 在 **Actions → Linux packages → Run workflow** 选择包含本流程的分支，`tag` 填实际 Release 标签，`mode` 先用 `preview`，`revision` 默认 `1`。预览仅读取 Release，结果留在本次 Actions Artifacts。预览与发布各自从原件装配，以发布那次的校验值为准。
3. 核对 `linux-packages` 中的八个安装包和校验清单，再选 `packages` 上传。
4. 核对 Release 的八个安装包和校验清单，下载后用 `sha256sum -c Oneiron-linux-packages.sha256` 复核。

| `edition` | DEB／RPM 包名 |
| --- | --- |
| `lite` | `oneiron` |
| `creation` | `oneiron-creation` |
| `agent` | `oneiron-agent` |
| `full` | `oneiron-full` |

- `linux-packages`：`Oneiron-X.Y.Z-<edition>-linux-amd64.deb`、`Oneiron-X.Y.Z-<edition>-linux-x86_64.rpm`、`Oneiron-linux-packages.sha256`。仅附件上传任务使用 `contents: write`。补发会替换同名派生附件与这份清单，原件和原发布清单保持。若启用了不可变 Release，先在本地装配，随原件一起上传到草稿。

## 一次性配置

只发 DEB／RPM 时使用 GitHub Actions 自带的 `GITHUB_TOKEN`，仓库需允许附件上传。

如需自动上传，在 GitHub Actions 仓库变量中将 `LINUX_PACKAGES_AUTO` 设为 `packages`。留空时仅手动发布。

自动模式监听正式版 `release.published`，只适用于已包含工作流和四份原件的版本。仅推标签、发布预发布版、事后补传原件均不会触发本流程。由其他 Actions 用默认 `GITHUB_TOKEN` 创建发布时，改用手动触发。自动开关留空也可显式选择手动发布模式。

## 本地装配与核对

在仓库根目录使用 Node 24、GNU tar、`dpkg-deb` 和 `rpmbuild`。`--archives` 指向四份原件，`--output` 指向新目录。`GITHUB_REPOSITORY` 填实际 `所有者/仓库`。以下命令只写本地产物：

```bash
export GITHUB_REPOSITORY=NiST0001/Oneiron
node scripts/desktop-package/linux/packages.mjs --tag vX.Y.Z --archives ./archives --output ./linux-dist
```

源码回归入口：`node --test tests/native/desktop-linux.test.mjs`。正式发布核对包内路径、版本、架构、互斥关系、许可证、原生入口及可选运行包。可用 `dpkg-deb -c`、`rpm -qpl` 查看文件。

两种格式均安装到 `/opt/oneiron`，`/usr/bin/oneiron` 直链 `bin/oneiron`。菜单和图标分别放在 `/usr/share/applications/dev.oneiron.native.desktop`、`/usr/share/pixmaps/dev.oneiron.native.png`。四版互斥，共用原有用户配置。升级和卸载只管理包内路径。已有本机安装时，`~/.local/bin/oneiron` 和用户菜单可能优先于系统入口，可用 `/usr/bin/oneiron --version` 核对。

目标为 x86_64 Wayland，沿用 Ubuntu 24.04 构建的原件，需兼容的系统库和图形驱动。DEB 面向 Debian／Ubuntu，RPM 面向 Fedora；最低发行版、实际依赖和运行兼容性按发布验证结果记录。系统包未签名。
