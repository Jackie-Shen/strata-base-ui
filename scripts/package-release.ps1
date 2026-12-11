# 构建并打包 Windows x64 绿色版，默认把当前最新的 Strata Control 运行时一起放进去。
#
#   .\scripts\package-release.ps1
#   .\scripts\package-release.ps1 -Version 0.1.0 -SkipBuild
#   .\scripts\package-release.ps1 -RuntimeSource 'D:\path\to\components\control'
#
# 产物：release\Strata-Base-UI-<版本>-windows-x64-portable.zip
#
[CmdletBinding()]
param(
    [string]$Version,
    [string]$RuntimeSource,
    [string]$Root,
    [string]$OutputDir,
    [switch]$SkipBuild,
    [switch]$SkipRuntimeDownload,
    [switch]$KeepStaging
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $Root) {
    $Root = Join-Path $repoRoot 'cli'
}
if (-not $OutputDir) {
    $OutputDir = Join-Path $repoRoot 'release'
}
$appRoot = if ((Split-Path -Leaf $Root) -ieq 'cli') { Split-Path -Parent $Root } else { $Root }
$componentRoot = Join-Path $appRoot 'components'
# 兼容旧布局：运行时此前放在 cli\components；打包时仍然复制到新版 components\control。
if (-not (Test-Path (Join-Path $componentRoot 'control'))) {
    $legacyComponents = Join-Path $Root 'components'
    if (Test-Path (Join-Path $legacyComponents 'control')) {
        $componentRoot = $legacyComponents
    }
}
$controlDir = Join-Path $componentRoot 'control'

function Write-Step([string]$Text) {
    Write-Host "==> $Text" -ForegroundColor Cyan
}

function Get-ActiveRuntime([string]$ControlRoot) {
    $active = Join-Path $ControlRoot 'active.json'
    if (-not (Test-Path $active)) {
        return $null
    }
    try {
        $value = Get-Content -LiteralPath $active -Raw | ConvertFrom-Json
        if (-not ($value.PSObject.Properties.Name -contains 'folder') -or -not $value.folder) {
            return $null
        }
        $folder = [string]$value.folder
        if ($folder -match '[\\/]' -or $folder -eq '.' -or $folder -eq '..') {
            return $null
        }
        $path = Join-Path $ControlRoot $folder
        if ((Test-Path (Join-Path $path 'strata.py')) -and
            (Test-Path (Join-Path $path 'python\python.exe')) -and
            (Test-Path (Join-Path $path 'setup.py'))) {
            $version = $folder
            $bundle = Join-Path $path 'BUNDLE.json'
            if (Test-Path $bundle) {
                try {
                    $meta = Get-Content -LiteralPath $bundle -Raw | ConvertFrom-Json
                    if ($meta.PSObject.Properties.Name -contains 'version' -and $meta.version) {
                        $version = [string]$meta.version
                    }
                } catch {
                    # 目录名兜底。
                }
            }
            return [pscustomobject]@{
                Folder  = $folder
                Version = $version
                Path    = $path
            }
        }
    } catch {
        return $null
    }
    return $null
}

if (-not $Version) {
    $cargoToml = Get-Content -LiteralPath (Join-Path $repoRoot 'Cargo.toml') -Raw
    $match = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $match.Success) {
        throw '无法从 Cargo.toml 读取版本号，请用 -Version 指定。'
    }
    $Version = $match.Groups[1].Value
}

# 确保包内有可用的 Control 运行时。
$runtime = Get-ActiveRuntime $controlDir
if ($RuntimeSource) {
    Write-Step '从指定目录安装运行时'
    # 指定来源时统一装到程序根的 components，避免沿用旧 cli\components。
    $componentRoot = Join-Path $appRoot 'components'
    $controlDir = Join-Path $componentRoot 'control'
    & (Join-Path $PSScriptRoot 'fetch-runtime.ps1') -Source $RuntimeSource -Root $appRoot -Force
    $runtime = Get-ActiveRuntime $controlDir
} elseif (-not $runtime -and -not $SkipRuntimeDownload) {
    Write-Step '包内没有运行时，下载最新 Control'
    & (Join-Path $PSScriptRoot 'fetch-runtime.ps1') -Root $appRoot
    $runtime = Get-ActiveRuntime $controlDir
}
if (-not $runtime) {
    throw "缺少 Strata Control 运行时。请运行 scripts\fetch-runtime.ps1，或用 -SkipRuntimeDownload 打包纯 UI。"
}
Write-Step "使用 Control $($runtime.Version)（$($runtime.Path)）"

if (-not $SkipBuild) {
    Write-Step 'cargo build --release --locked'
    Push-Location $repoRoot
    try {
        & cargo build --release --locked
        if ($LASTEXITCODE -ne 0) {
            throw "release 构建失败（cargo 退出码 $LASTEXITCODE）"
        }
    } finally {
        Pop-Location
    }
}

$exe = Join-Path $repoRoot 'target\release\strata-base-ui.exe'
if (-not (Test-Path $exe)) {
    throw "找不到 $exe，请先执行 cargo build --release。"
}

$packageName = "Strata-Base-UI-$Version-windows-x64"
$stageRoot = Join-Path $repoRoot "target\package\$packageName"
$zipRoot = Join-Path $repoRoot 'target\package\zip-root'
$stage = Join-Path $zipRoot $packageName
$output = Join-Path $OutputDir "$packageName-portable.zip"

Write-Step "准备打包目录 $stage"
foreach ($dir in @($stage, $zipRoot)) {
    if (Test-Path $dir) {
        Remove-Item -LiteralPath $dir -Recurse -Force
    }
}
New-Item -ItemType Directory -Force -Path $stage | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $stage 'config') | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $stage 'cli\models') | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $stage 'components\control') | Out-Null

# 草稿层开关与来源：用户可直接编辑 config\drafters.json（应用首次启动也会生成同样的默认值）。
$draftersJson = @'
{
  "mtp": {
    "enabled": true,
    "source": "auto",
    "repo": "Qwen/Qwen4-35B-A3B",
    "revision": "e45bb9529f2e6c3f4c2c91926a3e1619f296d"
  },
  "dflash2": {
    "enabled": true,
    "source": "auto",
    "repo": "RadixArk/Qwen4-35B-A3B-Dflash2",
    "revision": "e2d573467f835d61d460885e34eb2b0fdd52f187"
  }
}
'@
$utf8 = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText(
    (Join-Path $stage 'config\drafters.json'),
    $draftersJson,
    $utf8
)
# 第三方模型清单：新增模型/量化只改 config\third_party.json（应用首次启动也会生成同样的默认值）。
Copy-Item -LiteralPath (Join-Path $repoRoot 'assets\third_party.default.json') `
    -Destination (Join-Path $stage 'config\third_party.json')

Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'strata-base-ui.exe')
Copy-Item -LiteralPath (Join-Path $repoRoot 'LICENSE') -Destination (Join-Path $stage 'LICENSE')

$destControl = Join-Path $stage 'components\control'
Copy-Item -LiteralPath (Join-Path $controlDir 'active.json') -Destination (Join-Path $destControl 'active.json')
$destRuntime = Join-Path $destControl $runtime.Folder
$robocopyArgs = @(
    $runtime.Path, $destRuntime,
    '/E', '/NFL', '/NDL', '/NJH', '/NJS',
    '/XD', '__pycache__', '.git',
    '/XF', '*.pyc'
)
& robocopy @robocopyArgs | Out-Null
if ($LASTEXITCODE -ge 8) {
    throw "复制运行时到打包目录失败（robocopy 退出码 $LASTEXITCODE）"
}

$startHere = @(
    'Strata Base UI - Windows x64 portable / Windows x64 绿色版',
    '',
    '1. 将整个 ZIP 解压到可写目录，双击 strata-base-ui.exe。',
    '2. 首次使用可双击 Prepare-Model.cmd，按提示准备适合本机的模型（需要联网和足够的磁盘空间）。准备完成后重启应用，在模型库选择已准备的模型，保存配置并启动服务。也可把已有的 Strata 运行配置复制到 cli/install，原模型文件需保持可访问。',
    '3. 已内置 Strata CLI 与 Python，模型和推理引擎按需下载。应用配置写入 config/，模型默认写入 cli/models/，运行时组件写入 components/，其余运行数据写入 cli/。',
    '',
    '1. Extract the entire ZIP to a writable directory and double-click strata-base-ui.exe.',
    '2. To prepare your first model, run Prepare-Model.cmd and follow its prompts. This requires internet access and sufficient free disk space. Restart the app, select the prepared model in the model library, save the profile, and start the service. You can also copy existing Strata run configurations to cli/install if their model files are still accessible.',
    '3. The CLI and Python are included. Models and inference engines are downloaded as needed. App settings live in config/; models default to cli/models/; runtime components in components/; other runtime data in cli/.',
    '',
    "Strata Control $($runtime.Version): https://github.com/Niko1221/Strata/releases",
    'License: see LICENSE and the third-party notices included with Control.'
)
$utf8Bom = New-Object System.Text.UTF8Encoding($true)
[System.IO.File]::WriteAllText(
    (Join-Path $stage 'START-HERE.txt'),
    ($startHere -join "`r`n"),
    $utf8Bom
)

$prepareModel = @(
    '@echo off',
    'setlocal',
    'set "ROOT=%~dp0cli"',
    'set "CONFIG=%~dp0config"',
    'set "MODELS=%~dp0cli\models"',
    'set "COMPONENTS=%~dp0components"',
    "set `"CONTROL=%COMPONENTS%\control\$($runtime.Folder)`"",
    'if not exist "%CONTROL%\python\python.exe" (',
    '  set "CONTROL="',
    '  for /d %%D in ("%COMPONENTS%\control\*") do if exist "%%~fD\python\python.exe" if exist "%%~fD\setup.py" set "CONTROL=%%~fD"',
    ')',
    'if not defined CONTROL (',
    '  echo Strata Control was not found. Extract the entire portable ZIP.',
    '  if "%~1"=="" pause',
    '  exit /b 1',
    ')',
    'set "PYTHONHOME="',
    'set "PYTHONPATH="',
    'set "PYTHONUTF8=1"',
    'set "PYTHONNOUSERSITE=1"',
    'set "STRATA_API_KEY="',
    'set "STRATA_CONTROL_INSTALL=1"',
    'set "STRATA_DATA_DIR=%ROOT%"',
    'set "STRATA_MODELS_DIR=%MODELS%"',
    'set "STRATA_INSTALL_DIR=%ROOT%\install"',
    'set "STRATA_COMPONENTS_DIR=%COMPONENTS%"',
    'set "STRATA_PROFILE_DIR=%ROOT%\profiles"',
    'set "STRATA_PRESET_DIR=%ROOT%\presets"',
    'set "STRATA_RUNTIME_DIR=%ROOT%\runtime"',
    'set "STRATA_SETTINGS_FILE=%CONFIG%\cli-settings.json"',
    'set "LOCALAPPDATA=%ROOT%\state"',
    'set "APPDATA=%ROOT%\roaming"',
    'if not exist "%CONFIG%" mkdir "%CONFIG%"',
    'if not exist "%MODELS%" mkdir "%MODELS%"',
    'if not exist "%COMPONENTS%" mkdir "%COMPONENTS%"',
    'for %%D in (install presets profiles runtime state roaming) do if not exist "%ROOT%\%%D" mkdir "%ROOT%\%%D"',
    'pushd "%CONTROL%" || exit /b 1',
    '"%CONTROL%\python\python.exe" "%CONTROL%\setup.py" --setup --no-start --data-dir "%ROOT%" --models-dir "%MODELS%" %*',
    'set "RESULT=%ERRORLEVEL%"',
    'popd',
    'if "%~1"=="" pause',
    'exit /b %RESULT%'
)
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText(
    (Join-Path $stage 'Prepare-Model.cmd'),
    ($prepareModel -join "`r`n"),
    $utf8NoBom
)

if (-not (Test-Path $OutputDir)) {
    New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
}
if (Test-Path $output) {
    Remove-Item -LiteralPath $output -Force
}

Write-Step "压缩 $output"
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory(
    $zipRoot,
    $output,
    [System.IO.Compression.CompressionLevel]::Optimal,
    $false
)

# 打包后检查关键文件，避免发布一个缺少运行时的包。
$required = @(
    "$packageName/strata-base-ui.exe",
    "$packageName/components/control/active.json",
    "$packageName/components/control/$($runtime.Folder)/strata.py",
    "$packageName/components/control/$($runtime.Folder)/setup.py",
    "$packageName/components/control/$($runtime.Folder)/python/python.exe"
)
$zip = [System.IO.Compression.ZipFile]::OpenRead($output)
try {
    $names = @($zip.Entries | ForEach-Object { $_.FullName.Replace('\', '/') })
    foreach ($item in $required) {
        if ($names -notcontains $item) {
            throw "打包结果缺少：$item"
        }
    }
} finally {
    $zip.Dispose()
}

if (-not $KeepStaging) {
    Remove-Item -LiteralPath $zipRoot -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $stageRoot -Recurse -Force -ErrorAction SilentlyContinue
}

$size = [math]::Round((Get-Item -LiteralPath $output).Length / 1MB, 1)
Write-Host "完成：$output（$size MB，Control $($runtime.Version)）" -ForegroundColor Green
