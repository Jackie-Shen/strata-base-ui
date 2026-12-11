# Strata Base UI

[English](README.en.md)

Strata Base UI 是一个使用 Rust 和 iced 编写的 Windows 桌面管理器，为 [Strata](https://github.com/Niko1221/Strata) 提供本地推理界面。它支持模型配置、服务启停、实时指标、引擎维护和系统托盘。CLI、推理引擎和模型由上游提供；源码仓库不提交运行时文件，官方绿色版会内置当前最新的 Strata Control 运行时，之后可在应用内更新。

## 构建与运行

需要 Windows、Rust 1.88 或更新版本（MSVC 工具链），以及带有 Windows SDK 的 Visual Studio Build Tools。

```powershell
cargo build --release --locked
```

将 `target\release\strata-base-ui.exe` 复制到有写入权限的目录再启动。直接在源码目录开发时，可运行 `cargo run --locked`；VS Code 安装 CodeLLDB 后也可按 F5 启动调试。

### 配置 Strata 运行时

从 [Strata 官方发布](https://github.com/Niko1221/Strata/releases) 获取 Windows 版 CLI。开发时可让脚本自动把最新的 Control 包放进 `components\control\`：

```powershell
.\scripts\fetch-runtime.ps1
```

也可以复用本机已安装的运行时，跳过下载：

```powershell
.\scripts\fetch-runtime.ps1 -Source 'D:\path\to\components\control'
```

运行时接入方式仍有两种：

- **使用包内运行时。** 将独立 `strata.exe` 放到 `cli\strata.exe`；如果使用带嵌入式 Python 的 Control 包，则将完整版本目录放到 `components\control\<版本>\`，保留其中的 `strata.py`、`python\python.exe` 和配套文件。`fetch-runtime.ps1` 会自动完成这一步并写入 `active.json`。
- **显式指定已安装的 CLI。** 在启动 UI 的同一个 PowerShell 窗口把 `STRATA_CLI` 设为可信 `strata.exe` 或 Control 包内 `bin\strata.cmd` 的绝对路径。`.cmd` 入口需要同一 Control 包中的 Python 和 `strata.py`。例如：

  ```powershell
  $env:STRATA_CLI = 'C:\path\to\strata.exe'
  .\strata-base-ui.exe
  ```

应用默认只在包内寻找运行时。要切回包内运行时，清除 `STRATA_CLI` 后重启。模型运行配置（`strata-*.json`）从 `cli\install` 发现；已有配置可复制到这里，配置引用的模型文件需保持可访问。

### 打包绿色版

`package-release.ps1` 会先确认 `components\control` 中有可用的运行时（没有就下载最新版），构建 release，再把可执行文件、许可证、`START-HERE.txt`、`Prepare-Model.cmd` 和当前 Control 运行时打进 `release\`：

```powershell
.\scripts\package-release.ps1
# 只重新打包，不重新构建：
.\scripts\package-release.ps1 -SkipBuild
# 使用指定的本地运行时：
.\scripts\package-release.ps1 -RuntimeSource 'D:\path\to\components\control'
```

打包只复制 Control 运行时本身，不会带上 `config\`、`models\`、`cli\models`、`components\`、`cli\install`、`cli\profiles`、日志或凭据。运行时之后仍可通过应用内的更新功能升级。

### 对外接口

配置里的端口是**对外端口**：桌面管理器在该端口上提供 HTTP/1.1 前置转发，流式响应会按 chunked 重新分帧（`text/event-stream` 边生成边到达）；Strata 自己跑在一个随机回环端口上。局域网访问时由前置转发监听网卡，需要在 Windows 防火墙里放行管理器的入站连接。

## 数据和配置

发布版使用可执行文件旁的 `config\`、`components\` 和 `cli\`，模型默认放在 `cli\models\`。使用标准 Cargo `target\debug` 目录开发时使用项目根目录下的同名目录。旧版本的 `cli\manager\` 会在首次启动时自动复制到 `config\`；旧的 `cli\components` 会合并到程序根目录，不覆盖已有文件。已有安装的模型如果仍在程序根 `models`，会作为显式目录继续使用，避免既有运行配置失效；新模型默认写入 `cli\models`。

| 目录 | 内容 |
| --- | --- |
| `config` | 应用设置、模型运行档案、CLI 设置和生成的运行配置 |
| `cli\models` | 新下载的模型（默认目录） |
| `components` | CLI 运行时和引擎组件 |
| `cli\install` | Strata 模型运行配置 |
| `cli\profiles`、`cli\presets` | CLI profiles 和预设 |
| `cli\runtime` | 运行实例的就绪文件 |
| `cli\state`、`cli\roaming` | CLI 的本地状态、日志和连接设置 |

模型和引擎可在界面中显式指定其他目录，切换目录不会移动已有文件。API Key 由应用保存在 Windows 凭据管理器中。可识别的外部 Strata 实例仅供查看。

`config\drafters.json` 是预测草稿的全局默认：`enabled` 决定界面是否提供 MTP / DFlash2，`source` 可选 `auto`、`huggingface` 或 `modelscope`；`repo` / `revision` 记录 CLI 实际使用的仓库与固定修订（草稿由 CLI 下载并按 SHA-256 校验，单改这两项不会切换下载地址）。`config\third_party.json` 是第三方 GGUF 模型清单：新增模型或量化时，在 `families` 里加一条 `builds`，填好仓库、修订、文件名、字节数和 SHA-256 即可；该家族的 `mtp` / `dflash2` 可单独覆盖 `enabled`、`source`、`repo`、`revision`，不写就沿用全局 `drafters.json`。同一架构的模型变体共用同一份草稿。

`config\` 和 `cli\` 可能包含凭据、代理配置、模型路径和本地日志。发布时不要把使用过的 `config\` 或 `cli\` 整体打包或提交；`scripts\package-release.ps1` 只复制干净的 Control 运行时代码，并排除已在源码仓库忽略的配置和模型数据。

## 设计和许可证

- [设计文档](docs/DESIGN.md) · [界面原型](docs/Strata-UI.html)
- 本项目与上游 Strata 使用相同的 [MIT 许可证](LICENSE)，保留上游版权声明。
