# Strata · 本地推理控制台

Windows 原生桌面管理器（Rust + iced），用于管理本机受信的 Strata CLI、模型配置与推理实例。界面基线见 [`docs/DESIGN.md`](docs/DESIGN.md) 和 [`docs/Strata-UI.html`](docs/Strata-UI.html)。

当前版本已完成从界面骨架到真实 CLI 的贯通：

- 私有 CLI 探测（`%LOCALAPPDATA%\Strata\components\control\active.json` / `STRATA_CLI`）
- 真实模型列表、引擎列表、配置保存与 CLI profile 同步
- 受管实例启动 / 暂停 / 重启（`--die-with-pid`，按 profile 隔离）
- `/metrics` 遥测（吞吐、RAM/VRAM、PCIe、请求与 Token 统计）
- Windows 单实例、系统托盘、关闭到托盘、登录自启、目录选择
- 设置与配置 JSON 持久化；API Key 存 Windows Credential Manager
- 本地 GGUF 只读预检与“已登记、尚未绑定”登记（不启动、不改写原文件）
- 更新检查/安装、引擎校验/切换/回滚/删除、Releases 页面跳转

## 运行

前置：Rust stable（MSVC 工具链）+ Windows SDK + 已安装的 Strata（CLI 由官方安装包提供）。

最直接的方式：在 VS Code 中按 **F5**，会自动构建并启动「Strata · 启动 (Debug)」。

F5 依赖 CodeLLDB（`vadimcn.vscode-lldb`，已安装）。如果首次按 F5 提示找不到调试器，执行一次 `Developer: Reload Window`。构建任务定义在 `.vscode/tasks.json`。

需要软件渲染（远程桌面 / 无 GPU）时，运行任务 `cargo: run (tiny-skia)`。

也可以直接用终端：

```powershell
cargo run
```

发布构建：

```powershell
cargo build --release
# target\release\strata-base-ui.exe
```

### 开发辅助（仅 debug 构建）

```powershell
$env:STRATA_PAGE = "models"    # overview | models | engines | settings | logs | setup
$env:STRATA_LANG = "en"
$env:STRATA_DIALOG = "connect"
cargo run
```

## 数据与安全

| 内容 | 位置 |
|---|---|
| 设置 | `%LOCALAPPDATA%\StrataBaseUI\settings.json` |
| 配置草稿 | `%LOCALAPPDATA%\StrataBaseUI\profiles.json` |
| 生成的运行配置 | `%LOCALAPPDATA%\StrataBaseUI\run-configs\` |
| CLI profiles | `%APPDATA%\Strata\profiles\baseui-*.json` |
| API Key | Windows Credential Manager（service `StrataBaseUI`） |

- 所有 CLI 调用使用绝对入口 + 参数数组，不拼接 shell 字符串。
- 只管理本应用拥有的 profile（`baseui-*`）；外部实例只读，不接管、不强杀。
- 运行配置副本只改表单管理的字段；额外参数不能覆盖监听、鉴权、归属、生命周期和模型路径参数。
- 退出前对自有实例执行有界停止；托盘/关闭行为按设置执行。

## 代码结构

```
src/
  main.rs          单实例、窗口与启动
  app.rs           状态机、消息、订阅、真实服务生命周期
  cli.rs           CLI 发现、异步命令、JSON 解析
  service.rs       模型/引擎映射、运行配置生成、profile 同步
  telemetry.rs     /metrics 采集与 /v1/unload
  storage.rs       设置/配置持久化、Credential Manager
  platform.rs      单实例、窗口唤起、自启、目录选择
  tray.rs          托盘图标与菜单线程
  model.rs         领域数据
  theme.rs         语义色板与控件样式
  fonts.rs         系统字体
  i18n.rs          zh-CN / en
  icons.rs         内联 SVG
  ui/              页面、弹窗、图表与复用控件
```

## 已知边界

- 自动更新在服务未运行时通过 CLI 安装引擎/CLI 更新；应用自身（本管理器）只跳转 Releases，不静默替换正在运行的可执行文件。
- `自动删除旧版本` 已持久化为偏好；实际旧版本清理遵循 CLI 的“保留当前与上一可回滚版本”策略。
- 本地 GGUF 只做预检与 App 侧登记，路径可重新定位；在上游提供可验证的绑定接口前不会静默启动。
- 外部 Strata 实例只读识别：占用端口时显示“外部实例”，不会接管、停止或卸载。
- 上游能力缺失或版本不支持时，按钮禁用并给出原因，不伪造成功。

> 上游 `Strata-main/` 仅作只读参考，不参与构建。
