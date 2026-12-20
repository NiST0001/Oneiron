# 在 Oneiron 里使用本机 ComfyUI

Oneiron 管提示词、参考图、任务和素材库。ComfyUI 在另一个进程里加载模型，按你画好的节点图运行。浏览器里的 ComfyUI 页面和 Oneiron 都能向同一个服务排队。`127.0.0.1` 指当前电脑，`8188` 是常用端口。用纯本地模型和节点时，计算在本机完成；云模型节点或联网插件仍可能外发数据和收费。

## 第一次试用

1. 单独启动 ComfyUI。打开它显示的地址，在浏览器里先生成一张图片，确认模型、节点、显存都可用。保持服务运行，浏览器页面可以关掉。
2. 复制这份工作流，在正向提示词框填 `{{prompt}}`，也可以写成 `水彩插画，{{prompt}}`。负向提示词、模型、尺寸保留原值，种子和采样参数默认沿用工作流。末尾使用「保存图像」节点。
3. 在 ComfyUI 中选择 **导出 API 格式**（Export API / Save API Format；旧版在设置中启用开发者选项）。将文件放入独立文件夹，例如 `~/OneironWorkflows/水彩.json`。普通画布 JSON 只适合继续编辑。已有 SD 1.5 模型也可以直接复制[示例](examples/comfyui-sd15.json)，把 `ckpt_name` 换成自己在加载器里看到的确切名称。示例只含节点，模型需自备。
4. 给启动 Oneiron 的进程设置工作流目录。Linux 终端示例（使用包含本次改动的创作版）：

   ```sh
   export ONEIRON_COMFYUI_DIR="$HOME/OneironWorkflows"
   # 如果 ComfyUI 实际显示其他端口，例如 8000，再设置下面这一行：
   # export ONEIRON_COMFYUI_URL=http://127.0.0.1:8000
   oneiron
   ```

   已打开的 Oneiron 需退出后从同一终端启动。`ONEIRON_COMFYUI_URL` 默认 `http://127.0.0.1:8188`，填写服务根地址。用其他机器的地址时，提示词和参考图会发往该机器。终端里的 `export` 只影响本次终端及它启动的程序。
5. 打开工程 → 创作 → 图像 → 平台选 **ComfyUI** → 选「水彩」→ 输入描述 → 生成。完成后在图像画廊看结果。切换平台重读目录；视频和节点也可点刷新。再次生成会重新读取对应文件，改动文件会影响下次提交。已提交任务按原编号查询。

## 其他工作流

- **提示词**：替换节点 `inputs.text` 里的 `{{prompt}}`。也可以把一个文字节点标题改成 `Oneiron Prompt`，此时整个 `text` 使用 Oneiron 输入。保留固定种子时，相同提示词可能复用 ComfyUI 缓存。
- **参考图**：将一个 `LoadImage` 节点改名为 `Oneiron Image`，在 Oneiron 选一张参考图。命名指节点标题，API JSON 里对应 `_meta.title`。其他固定输入仍由 ComfyUI 提供。
- **输出**：单个 `SaveImage`、`SaveVideo` 或 `VHS_VideoCombine` 自动识别。多个保存节点时将目标节点改名为 `Oneiron Output`。图片工作流出现在图像页，视频工作流出现在视频页。视频建议输出 MP4。分辨率、帧率和帧数沿用工作流；想传入片段秒数时，在 API JSON 的数字输入 `seconds` 或 `value` 处填字符串 `"{{seconds}}"`，由工作流换算帧数，缺省为 5 秒。
- **排查**：目录只显示能解析的当前类型工作流。若列表为空，核对 API 格式、提示词占位和保存节点。模型或插件缺失请看 ComfyUI 控制台。服务重启或清空历史后，先检查 ComfyUI 输出目录，必要时在 Oneiron 手动关联已生成的文件。

## 采样参数

工作流只有一个 `KSampler` 时自动使用它。多采样器工作流可将目标节点改名为 `Oneiron Sampler`。API 和 CLI 均可设置种子、步数、引导强度、降噪强度、采样器和调度器。仅显示节点直接填写的字段，连接上游的字段沿用连线。留空沿用原值，生成只改当次请求。

## 使用 comfy 命令提交

安装支持 `comfy --json --where local run` 的[官方 CLI](https://docs.comfy.org/comfy-cli/reference)，在「设置 → 通用 → 外部工具」核对 comfy 路径。照上文设置工作流目录，启动本地服务，地址用 `http://主机:端口`。在创作页选择「ComfyUI CLI」。Oneiron 将替换好输入的临时工作流交给命令，固定使用 local，取得 prompt_id 后与 API 入口共用查询与取回。

## 调用过程

Oneiron 读取本机文件 → 有参考图时 `POST /upload/image` → 替换输入并 `POST /prompt` → 保存 `prompt_id` → 用 `/history/{prompt_id}` 和 `/queue` 查进度 → 取指定节点的文件名 → `/view` 下载并导入工程。操作由 Oneiron 自动完成，无需手写 HTTP 请求。详见 [ComfyUI 服务接口](https://docs.comfy.org/development/comfyui-server/comms_routes)。
