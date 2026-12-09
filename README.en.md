# Strata Base UI

[简体中文](README.md)

Strata Base UI is a Windows desktop manager for local inference with [Strata](https://github.com/Niko1221/Strata), built with Rust and iced. It provides model profiles, service controls, live metrics, engine maintenance, and a system tray. The CLI, inference engine, and models come from upstream and are not bundled with this source package.

## Build and run

You need Windows, Rust 1.88 or later with the MSVC toolchain, and Visual Studio Build Tools with the Windows SDK.

```powershell
cargo build --release --locked
```

Copy `target\release\strata-base-ui.exe` to a writable directory before launching it. For development, run `cargo run --locked` from the checkout. In VS Code, you can also install CodeLLDB and press F5 to debug.

### Set up the Strata runtime

Get or install the Windows CLI from the [official Strata releases](https://github.com/Niko1221/Strata/releases). You can use either of these options:

- **Use a runtime inside the package.** Place a standalone `strata.exe` at `cli\strata.exe`. For a Control package with embedded Python, put the complete version directory under `cli\components\control\<version>\`, keeping `strata.py`, `python\python.exe`, and the accompanying files together.
- **Point to an installed CLI.** In the same PowerShell session that launches the UI, set `STRATA_CLI` to an absolute path to a trusted `strata.exe` or the Control package's `bin\strata.cmd`. The `.cmd` entry requires Python and `strata.py` from the same Control package. For example:

  ```powershell
  $env:STRATA_CLI = 'C:\path\to\strata.exe'
  .\strata-base-ui.exe
  ```

Runtime discovery defaults to the package. Clear `STRATA_CLI` and restart to switch back to the bundled location. Strata model run configurations (`strata-*.json`) are discovered in `cli\install`. You can copy existing configuration files there as long as the model files they reference remain accessible.

## Data and configuration

Release builds use `cli\` alongside the executable. Standard Cargo development builds in `target\debug` use `cli\` at the project root.

| Directory | Contents |
| --- | --- |
| `cli\manager` | App settings, profile drafts, CLI settings, and generated run configurations |
| `cli\install` | Strata model run configurations |
| `cli\components` | CLI runtime and engine components |
| `cli\models` | Newly downloaded models |
| `cli\profiles`, `cli\presets` | CLI profiles and presets |
| `cli\runtime` | Service readiness files |
| `cli\state`, `cli\roaming` | Local CLI state, logs, and connection settings |

You can explicitly choose other model and engine directories in Settings. Changing a directory does not move existing files. The app stores API keys in Windows Credential Manager. Recognized external Strata instances are shown as read-only.

`cli\` may contain credentials, proxy settings, model paths, and local logs. Include only source and documentation in a public source release; do not commit or package a `cli\` directory that has been used.

## Design and license

- [Design notes](docs/DESIGN.md) · [UI prototype](docs/Strata-UI.html)
- This project uses the same [MIT license](LICENSE) as upstream Strata and retains the upstream copyright notice.
