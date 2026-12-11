# 把 OpenUncensored 的 Qwen4-35B-A3B-Uncensored GGUF 登记成 Strata 的「自有构建」。
#
# 用的是上游自带的 --gguf-dir/--custom-label 通道，不修改官方目录、不修改 setup.py：
# 安装器会在 cli\install 写一个 strata-qwen4-35b-a3b-custom-*.json，
# 应用重启后它就和官方模型一起出现在模型下拉里，并带「自有」标记。
#
# 先自行下载这两个文件到 -ModelDir（或从 hf-mirror.com 下载后放进去）：
#   Qwen4-35B-A3B-Uncensored-Q4_K_M.gguf                 36,007,915,296 字节
#   mmproj-Qwen4-35B-A3B-Uncensored-BF16.gguf              902,822,528 字节
#
# 例：
#   .\scripts\add-qwen4-uncensored.ps1
#   .\scripts\add-qwen4-uncensored.ps1 -ModelDir 'E:\models\qwen4-uncensored' -VerifySha
#
# 说明：这一份是单文件 GGUF，PLE n-gram 表在同一个文件里，所以 shard1 与 shard2
# 都指向它；tokenizer 会优先用本机已有的官方 Qwen4 tokenizer，没有就由安装器
# 从官方源按固定大小/SHA-256 下载（仓库本身不带 tokenizer 文件）。
# MTP 固定关闭：主文件不含 blk.40，也没有为这份微调生成可用的 MTP 层；
# 预测草稿只支持 DFlash2。
#
[CmdletBinding()]
param(
    [string]$Root,
    [string]$ModelDir = 'D:\MyProgram\Strata\Models\models\qwen4-uncensored',
    [string]$ModelsDir,
    [string]$DataDir,
    [string]$TokenizerSource,
    [string]$CustomLabel = 'Qwen4-Uncensored-Q4_K_M',
    [string]$BaseFamily = 'qwen4-35b-a3b',
    [string]$BaseModel = 'UD-Q4_K_XL',
    [switch]$VerifySha
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$ProgressPreference = 'SilentlyContinue'

$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $Root) {
    $Root = $repoRoot
}
$portable = Join-Path $Root 'cli'

function Write-Step([string]$Text) {
    Write-Host "==> $Text" -ForegroundColor Cyan
}

function Fail([string]$Message, [string]$Hint) {
    Write-Host "ERROR: $Message" -ForegroundColor Red
    if ($Hint) {
        Write-Host "  $Hint" -ForegroundColor Yellow
    }
    exit 1
}

function Test-GgufMagic([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    try {
        $buffer = New-Object byte[] 4
        $read = $stream.Read($buffer, 0, 4)
        return $read -eq 4 -and $buffer[0] -eq 0x47 -and $buffer[1] -eq 0x47 -and $buffer[2] -eq 0x55 -and $buffer[3] -eq 0x46
    } finally {
        $stream.Dispose()
    }
}

# ---------------------------------------------------------------- 运行时
$controlRoot = Join-Path $Root 'components\control'
$active = Join-Path $controlRoot 'active.json'
$control = $null
if (Test-Path -LiteralPath $active) {
    try {
        $value = Get-Content -LiteralPath $active -Raw | ConvertFrom-Json
        if ($value.PSObject.Properties.Name -contains 'folder' -and $value.folder) {
            $control = Join-Path $controlRoot ([string]$value.folder)
        }
    } catch {
        # 继续按目录兜底。
    }
}
if (-not $control -or -not (Test-Path (Join-Path $control 'setup.py'))) {
    $candidate = Get-ChildItem -LiteralPath $controlRoot -Directory -ErrorAction SilentlyContinue |
        Where-Object { Test-Path (Join-Path $_.FullName 'setup.py') } |
        Sort-Object Name -Descending |
        Select-Object -First 1
    if ($candidate) {
        $control = $candidate.FullName
    }
}
if (-not $control) {
    Fail "找不到 Strata Control 运行时（components\control\*\setup.py）" "先运行 .\scripts\fetch-runtime.ps1，或在应用里下载运行时。"
}
$python = Join-Path $control 'python\python.exe'
if (-not (Test-Path -LiteralPath $python)) {
    Fail "运行时缺少 python：$python"
}
Write-Step "运行时：$control"

# ---------------------------------------------------------------- 文件检查
$mainName = 'Qwen4-35B-A3B-Uncensored-Q4_K_M.gguf'
$mmprojName = 'mmproj-Qwen4-35B-A3B-Uncensored-BF16.gguf'

$main = Join-Path $ModelDir $mainName
$mmproj = Join-Path $ModelDir $mmprojName

$required = @(
    @{ Path = $main; Size = [int64]36007915296; Sha = '15de1f950864ffa55ab2dcfe1da06addb69cff87e83538afed2165024d329e05' },
    @{ Path = $mmproj; Size = [int64]902822528; Sha = 'b655d0bee61dd8c7832840d775fc184bf264d606412f1bf19967b5fd2416fead' }
)

foreach ($item in $required) {
    if (-not (Test-Path -LiteralPath $item.Path)) {
        Fail "缺少文件：$($item.Path)" "从 https://hf-mirror.com/OpenUncensored/Qwen4-35B-A3B-Uncensored-GGUF 下载后放到 $ModelDir。"
    }
    $length = (Get-Item -LiteralPath $item.Path).Length
    if ($length -ne $item.Size) {
        Fail "文件大小不对：$($item.Path) 是 $length 字节，应为 $($item.Size) 字节" "下载可能中断；重新下载完整文件。"
    }
    if (-not (Test-GgufMagic $item.Path)) {
        Fail "不是 GGUF 文件：$($item.Path)"
    }
    if ($VerifySha) {
        Write-Step "校验 SHA-256：$([IO.Path]::GetFileName($item.Path))（大文件需要几分钟）"
        $hash = (Get-FileHash -LiteralPath $item.Path -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($hash -ne $item.Sha) {
            Fail "SHA-256 不匹配：$($item.Path)" "文件的 SHA-256 是 $hash，期望 $($item.Sha)。"
        }
    }
    Write-Host ("    文件就绪：{0} ({1:N1} GB)" -f (Split-Path -Leaf $item.Path), ($item.Size / 1GB)) -ForegroundColor DarkGray
}

# ---------------------------------------------------------------- tokenizer
$tokenizerDir = Join-Path $ModelDir 'tokenizer'
$tokenizerFiles = @('tokenizer.json', 'tokenizer_config.json', 'chat_template.jinja', 'generation_config.json')
# 只复制「HF 格式」的 tokenizer（同时有 tokenizer.json 与 tokenizer_config.json）；
# pack 布局里的 tokenizer.json 只是 536 字节的配置，复制过去会让安装器解析失败。
$haveTokenizer = (Test-Path -LiteralPath (Join-Path $tokenizerDir 'tokenizer.json')) -and
    (Test-Path -LiteralPath (Join-Path $tokenizerDir 'tokenizer_config.json'))
if (-not $haveTokenizer) {
    $sources = @()
    if ($TokenizerSource) {
        $sources += $TokenizerSource
    }
    $sources += (Join-Path (Split-Path -Parent $ModelDir) 'qwen4-35b-a3b\tokenizer')
    foreach ($source in $sources) {
        if (-not (Test-Path -LiteralPath (Join-Path $source 'tokenizer.json')) -or
            -not (Test-Path -LiteralPath (Join-Path $source 'tokenizer_config.json'))) {
            continue
        }
        New-Item -ItemType Directory -Force -Path $tokenizerDir | Out-Null
        foreach ($name in $tokenizerFiles) {
            $from = Join-Path $source $name
            if (Test-Path -LiteralPath $from) {
                Copy-Item -LiteralPath $from -Destination (Join-Path $tokenizerDir $name) -Force
            }
        }
        $haveTokenizer = (Test-Path -LiteralPath (Join-Path $tokenizerDir 'tokenizer.json')) -and
            (Test-Path -LiteralPath (Join-Path $tokenizerDir 'tokenizer_config.json'))
        if ($haveTokenizer) {
            Write-Step "tokenizer 已复制：$source -> $tokenizerDir"
            break
        }
    }
}
if (-not $haveTokenizer) {
    Write-Step "本机没有可复制的 Qwen4 tokenizer：安装器会从官方源下载（约 13 MB，按 SHA-256 校验）"
}

# ---------------------------------------------------------------- 磁盘与目录
if (-not $ModelsDir) {
    $ModelsDir = Split-Path -Parent $ModelDir
}
if (-not $DataDir) {
    $settingsFile = Join-Path $portable 'settings.json'
    if (Test-Path -LiteralPath $settingsFile) {
        try {
            $settings = Get-Content -LiteralPath $settingsFile -Raw | ConvertFrom-Json
            if ($settings.PSObject.Properties.Name -contains 'data_dir' -and $settings.data_dir) {
                $DataDir = [string]$settings.data_dir
            }
        } catch {
            # 设置读不出来就交给运行时的默认目录。
        }
    }
}
$installDir = Join-Path $portable 'install'
New-Item -ItemType Directory -Force -Path $installDir | Out-Null

try {
    $driveName = (Get-Item -LiteralPath $ModelDir).PSDrive.Name
    $freeGb = (Get-PSDrive -Name $driveName).Free / 1GB
} catch {
    $freeGb = $null
}
if ($null -ne $freeGb -and $freeGb -lt 70) {
    Write-Warning ("{0} 盘剩余 {1:N1} GB；trunk view + pack + 运行文件约需 25 GB，建议先腾出空间。" -f $driveName, $freeGb)
}

# ---------------------------------------------------------------- 环境（与应用调 CLI 时一致）
$env:PYTHONUTF8 = '1'
$env:PYTHONNOUSERSITE = '1'
$env:PYTHONPATH = $control
Remove-Item Env:PYTHONHOME -ErrorAction SilentlyContinue
$env:STRATA_DATA_DIR = $portable
$env:STRATA_COMPONENTS_DIR = Join-Path $Root 'components'
$env:STRATA_MODELS_DIR = $ModelsDir
$env:STRATA_INSTALL_DIR = $installDir
$env:STRATA_PROFILE_DIR = Join-Path $portable 'profiles'
$env:STRATA_RUNTIME_DIR = Join-Path $portable 'runtime'
$env:STRATA_PRESET_DIR = Join-Path $portable 'presets'
$env:STRATA_SETTINGS_FILE = Join-Path $portable 'settings.json'
$env:LOCALAPPDATA = Join-Path $portable 'state'
$env:APPDATA = Join-Path $portable 'roaming'
$env:STRATA_CONTROL_INSTALL = '1'
$env:STRATA_ALLOW_NO_ENGINE = '1'
Remove-Item Env:STRATA_NEED_ENGINE -ErrorAction SilentlyContinue

# ---------------------------------------------------------------- 安装
$setup = Join-Path $control 'setup.py'
$arguments = @(
    $setup, '--setup',
    '--family', $BaseFamily,
    '--model', $BaseModel,
    '--vision', 'yes',
    '--gguf-dir', $ModelDir,
    '--gguf-file', "shard1=$main",
    '--gguf-file', "shard2=$main",
    '--gguf-file', "mmproj=$mmproj",
    '--custom-label', $CustomLabel,
    '--mtp', 'off',
    '--no-start',
    '--yes',
    '--output', 'jsonl',
    '--models-dir', $ModelsDir
)
if ($DataDir) {
    $arguments += @('--data-dir', $DataDir)
}

Write-Step "登记自有构建：$CustomLabel（按 $BaseFamily / $BaseModel 运行）"
Write-Host ("    {0} {1}" -f $python, ($arguments -join ' ')) -ForegroundColor DarkGray
Push-Location -LiteralPath $control
try {
    & $python @arguments
    $exit = $LASTEXITCODE
} finally {
    Pop-Location
}
if ($exit -ne 0) {
    Fail "安装器退出码 $exit" "上面的 jsonl 输出里有失败原因；修正后可以重新运行本脚本。"
}

# ---------------------------------------------------------------- 结果
$config = Get-ChildItem -LiteralPath $installDir -Filter ("strata-{0}-custom-*.json" -f $BaseFamily) -File -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1
if (-not $config) {
    Fail "没有找到生成的运行配置（$installDir\strata-$BaseFamily-custom-*.json）"
}
$configJson = Get-Content -LiteralPath $config.FullName -Raw | ConvertFrom-Json
Write-Step "运行配置：$($config.FullName)"
Write-Host ("    model_name : {0}" -f $configJson.model_name) -ForegroundColor DarkGray

Write-Host ''
Write-Host "完成。重启 Strata Base UI 后，模型下拉里会出现「$CustomLabel」（带「自有」标记）。" -ForegroundColor Green
Write-Host "如果应用已经打开：关闭后重新打开，或在模型库页先切到别的模型再切回来刷新。" -ForegroundColor DarkGray
