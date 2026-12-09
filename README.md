# Strata Base UI

[English](README.en.md)

Strata Base UI 是一个使用 Rust 和 iced 编写的 Windows 桌面管理器，为 [Strata](https://github.com/Niko1221/Strata) 提供本地推理界面。它支持模型配置、服务启停、实时指标、引擎维护和系统托盘。CLI、推理引擎和模型由上游提供，源码包不附带这些文件。

## 构建与运行

需要 Windows、Rust 1.88 或更新版本（MSVC 工具链），以及带有 Windows SDK 的 Visual Studio Build Tools。

```powershell
cargo build --release --locked
```

将 `target\release\strata-base-ui.exe` 复制到有写入权限的目录再启动。直接在源码目录开发时，可运行 `cargo run --locked`；VS Code 安装 CodeLLDB 后也可按 F5 启动调试。

### 配置 Strata 运行时

首次启动前，从 [Strata 官方发布](https://github.com/Niko1221/Strata/releases) 获取或安装 Windows 版 CLI。可任选一种方式接入：

- **使用包内运行时。** 将独立 `strata.exe` 放到 `cli\strata.exe`；如果使用带嵌入式 Python 的 Control 包，则将完整版本目录放到 `cli\components\control\<版本>\`，保留其中的 `strata.py`、`python\python.exe` 和配套文件。
- **显式指定已安装的 CLI。** 在启动 UI 的同一个 PowerShell 窗口把 `STRATA_CLI` 设为可信 `strata.exe` 或 Control 包内 `bin\strata.cmd` 的绝对路径。`.cmd` 入口需要同一 Control 包中的 Python 和 `strata.py`。例如：

  ```powershell
  $env:STRATA_CLI = 'C:\path\to\strata.exe'
  .\strata-base-ui.exe
  ```

应用默认只在包内寻找运行时。要切回包内运行时，清除 `STRATA_CLI` 后重启。模型运行配置（`strata-*.json`）从 `cli\install` 发现；已有配置可复制到这里，配置引用的模型文件需保持可访问。

## 数据和配置

发布版使用可执行文件旁的 `cli\`。使用标准 Cargo `target\debug` 目录开发时，使用项目根目录的 `cli\`。

| 目录 | 内容 |
| --- | --- |
| `cli\manager` | 应用设置、配置草稿、CLI 设置和生成的运行配置 |
| `cli\install` | Strata 模型运行配置 |
| `cli\components` | CLI 运行时和引擎组件 |
| `cli\models` | 新下载的模型 |
| `cli\profiles`、`cli\presets` | CLI profiles 和预设 |
| `cli\runtime` | 运行实例的就绪文件 |
| `cli\state`、`cli\roaming` | CLI 的本地状态、日志和连接设置 |

模型和引擎可在界面中显式指定其他目录，切换目录不会移动已有文件。API Key 由应用保存在 Windows 凭据管理器中。可识别的外部 Strata 实例仅供查看。

`cli\` 可能包含凭据、代理配置、模型路径和本地日志。公开发布时只包含源码和文档，不提交或打包已使用的 `cli\`。

## 设计和许可证

- [设计文档](docs/DESIGN.md) · [界面原型](docs/Strata-UI.html)
- 本项目与上游 Strata 使用相同的 [MIT 许可证](LICENSE)，保留上游版权声明。
