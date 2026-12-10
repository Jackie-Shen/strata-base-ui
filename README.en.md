# Strata Base UI

[简体中文](README.md)

Strata Base UI is a Windows desktop manager for local inference with [Strata](https://github.com/Niko1221/Strata), built with Rust and iced. It provides model profiles, service controls, live metrics, engine maintenance, and a system tray. The CLI, inference engine, and models come from upstream; the source repository does not commit runtime files, while official portable builds bundle the latest Strata Control runtime, which can be updated later from the app.

## Build and run

You need Windows, Rust 1.88 or later with the MSVC toolchain, and Visual Studio Build Tools with the Windows SDK.

```powershell
cargo build --release --locked
```

Copy `target\release\strata-base-ui.exe` to a writable directory before launching it. For development, run `cargo run --locked` from the checkout. In VS Code, you can also install CodeLLDB and press F5 to debug.

### Set up the Strata runtime

Get the Windows CLI from the [official Strata releases](https://github.com/Niko1221/Strata/releases). For development, the script can drop the latest Control package into `components\control\`:

```powershell
.\scripts\fetch-runtime.ps1
```

You can also reuse an installed runtime and skip the download:

```powershell
.\scripts\fetch-runtime.ps1 -Source 'D:\path\to\components\control'
```

Either way, you can connect the runtime as follows:

- **Use a runtime inside the package.** Place a standalone `strata.exe` at `cli\strata.exe`. For a Control package with embedded Python, put the complete version directory under `components\control\<version>\`, keeping `strata.py`, `python\python.exe`, and the accompanying files together. `fetch-runtime.ps1` does this automatically and writes `active.json`.
- **Point to an installed CLI.** In the same PowerShell session that launches the UI, set `STRATA_CLI` to an absolute path to a trusted `strata.exe` or the Control package's `bin\strata.cmd`. The `.cmd` entry requires Python and `strata.py` from the same Control package. For example:

  ```powershell
  $env:STRATA_CLI = 'C:\path\to\strata.exe'
  .\strata-base-ui.exe
  ```

Runtime discovery defaults to the package. Clear `STRATA_CLI` and restart to switch back to the bundled location. Strata model run configurations (`strata-*.json`) are discovered in `cli\install`. You can copy existing configuration files there as long as the model files they reference remain accessible.

### Package a portable release

`package-release.ps1` ensures a usable runtime exists under `components\control` (downloading the latest one if needed), builds the release, and packages the executable, license, `START-HERE.txt`, `Prepare-Model.cmd`, and the active Control runtime into `release\`:

```powershell
.\scripts\package-release.ps1
# Repackage without rebuilding:
.\scripts\package-release.ps1 -SkipBuild
# Use a specific local runtime:
.\scripts\package-release.ps1 -RuntimeSource 'D:\path\to\components\control'
```

Packaging copies only the Control runtime itself and never `config\`, `models\`, `cli\models`, `components\`, `cli\install`, `cli\profiles`, logs, or credentials. The runtime can still be upgraded later through the in-app updater.

### The API endpoint

The port in a profile is the **external** port. The desktop manager serves it with an HTTP/1.1 forwarding front (streaming responses are re-framed as chunked, so `text/event-stream` arrives as it is generated); Strata itself runs on a random loopback port. For LAN access the front listens on the network adapter, so Windows Firewall must allow the manager's inbound connection.

## Data and configuration

Release builds use `config\`, `components\`, and `cli\` alongside the executable; models default to `cli\models\`. Standard Cargo development builds in `target\debug` use the same directories at the project root. The legacy `cli\manager\` directory is copied into `config\` on first launch; legacy `cli\components` is merged into the program root without overwriting existing files. If an existing install still keeps models in the program-root `models`, that directory stays in use as an explicit setting so saved run configurations keep working; new downloads default to `cli\models`.

| Directory | Contents |
| --- | --- |
| `config` | App settings, model profiles, CLI settings, and generated run configurations |
| `cli\models` | Newly downloaded models (default directory) |
| `components` | CLI runtime and engine components |
| `cli\install` | Strata model run configurations |
| `cli\profiles`, `cli\presets` | CLI profiles and presets |
| `cli\runtime` | Service readiness files |
| `cli\state`, `cli\roaming` | Local CLI state, logs, and connection settings |

You can explicitly choose other model and engine directories in Settings. Changing a directory does not move existing files. The app stores API keys in Windows Credential Manager. Recognized external Strata instances are shown as read-only.

`config\` and `cli\` may contain credentials, proxy settings, model paths, and local logs. Do not commit or package used `config\` or `cli\` directories; `scripts\package-release.ps1` copies only the pristine Control runtime and excludes the ignored configuration and model data.

## Design and license

- [Design notes](docs/DESIGN.md) · [UI prototype](docs/Strata-UI.html)
- This project uses the same [MIT license](LICENSE) as upstream Strata and retains the upstream copyright notice.
