# 获取 Strata Control 运行时并放进便携目录 components\control。
#
# 默认从 GitHub Releases 下载最新的 Windows x86_64 Control 包；
# 也可以用 -Source 指定本地已安装的 Control 目录，避免重复下载。
#
#   .\scripts\fetch-runtime.ps1
#   .\scripts\fetch-runtime.ps1 -Source 'D:\path\to\components\control'
#   .\scripts\fetch-runtime.ps1 -Version v0.2.29
#
[CmdletBinding()]
param(
    [string]$Version = 'latest',
    [string]$Source,
    [string]$Repo = 'Niko1221/Strata',
    [string]$Root,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $Root) {
    $Root = $repoRoot
}
# 兼容传 cli 根目录：运行时统一放到程序根的 components 下。
if ((Split-Path -Leaf $Root) -ieq 'cli') {
    $Root = Split-Path -Parent $Root
}
$controlDir = Join-Path $Root 'components\control'

function Write-Step([string]$Text) {
    Write-Host "==> $Text" -ForegroundColor Cyan
}

function Get-ControlVersion([string]$Path) {
    $bundle = Join-Path $Path 'BUNDLE.json'
    if (Test-Path $bundle) {
        try {
            $value = Get-Content -LiteralPath $bundle -Raw | ConvertFrom-Json
            if ($value.PSObject.Properties.Name -contains 'version' -and $value.version) {
                return [string]$value.version
            }
        } catch {
            # 继续使用目录名兜底。
        }
    }
    $leaf = Split-Path -Leaf $Path
    if ($leaf -match '^\d+(?:\.\d+)+$') {
        return $leaf
    }
    return $null
}

function Test-ControlRoot([string]$Path) {
    return (Test-Path (Join-Path $Path 'strata.py')) -and
        (Test-Path (Join-Path $Path 'python\python.exe')) -and
        (Test-Path (Join-Path $Path 'setup.py'))
}

function Find-ControlRoot([string]$Path) {
    if (-not (Test-Path $Path)) {
        return $null
    }
    if (Test-ControlRoot $Path) {
        return (Resolve-Path -LiteralPath $Path).Path
    }

    # 传入的可能是 cli 根目录、components 目录或 control 目录。
    $hit = Get-ChildItem -LiteralPath $Path -Recurse -Depth 4 -Filter 'strata.py' -File -ErrorAction SilentlyContinue |
        Where-Object { Test-ControlRoot $_.DirectoryName } |
        Sort-Object { $_.FullName.Length } |
        Select-Object -First 1
    if ($hit) {
        return $hit.DirectoryName
    }
    return $null
}

function Get-ActiveFolder([string]$ControlRoot) {
    $active = Join-Path $ControlRoot 'active.json'
    if (-not (Test-Path $active)) {
        return $null
    }
    try {
        $value = Get-Content -LiteralPath $active -Raw | ConvertFrom-Json
        if ($value.PSObject.Properties.Name -contains 'folder' -and $value.folder) {
            return [string]$value.folder
        }
    } catch {
        return $null
    }
    return $null
}

function Set-ActiveVersion([string]$ControlRoot, [string]$Folder) {
    $version = Get-ControlVersion (Join-Path $ControlRoot $Folder)
    if (-not $version) {
        $version = $Folder
    }
    $json = [ordered]@{
        version = $version
        folder  = $Folder
    } | ConvertTo-Json -Compress
    $path = Join-Path $ControlRoot 'active.json'
    $utf8 = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($path, $json, $utf8)
    return $version
}

function Install-ControlTree([string]$SourceDir, [string]$ControlRoot, [switch]$Overwrite) {
    if (-not (Test-ControlRoot $SourceDir)) {
        throw "不是完整的 Control 运行时（缺少 strata.py / setup.py / python\python.exe）：$SourceDir"
    }
    $version = Get-ControlVersion $SourceDir
    if (-not $version) {
        throw "无法从 BUNDLE.json 或目录名读取 Control 版本：$SourceDir"
    }

    $dest = Join-Path $ControlRoot $version
    if ((Test-ControlRoot $dest) -and -not $Overwrite) {
        Write-Step "运行时已存在：$dest"
    } else {
        Write-Step "安装 Control $version -> $dest"
        if (Test-Path $dest) {
            Remove-Item -LiteralPath $dest -Recurse -Force
        }
        New-Item -ItemType Directory -Force -Path $dest | Out-Null
        $robocopyArgs = @(
            $SourceDir, $dest,
            '/E', '/NFL', '/NDL', '/NJH', '/NJS',
            '/XD', '__pycache__', '.git',
            '/XF', '*.pyc'
        )
        & robocopy @robocopyArgs | Out-Null
        if ($LASTEXITCODE -ge 8) {
            throw "复制运行时代码失败（robocopy 退出码 $LASTEXITCODE）"
        }
    }

    $activeVersion = Set-ActiveVersion $ControlRoot $version
    Write-Step "已激活 Control $activeVersion"
    return $activeVersion
}

New-Item -ItemType Directory -Force -Path $controlDir | Out-Null

if ($Source) {
    $sourceRoot = Find-ControlRoot $Source
    if (-not $sourceRoot) {
        throw "在 $Source 中找不到完整的 Control 运行时。"
    }
    # 显式指定某个版本目录时就用它；指定 control 根目录时优先 active.json。
    if (-not (Test-ControlRoot $Source)) {
        $sourceControl = Split-Path -Parent $sourceRoot
        $activeFolder = Get-ActiveFolder $sourceControl
        if ($activeFolder -and (Test-ControlRoot (Join-Path $sourceControl $activeFolder))) {
            $sourceRoot = Join-Path $sourceControl $activeFolder
        }
    }
    $installed = Install-ControlTree -SourceDir $sourceRoot -ControlRoot $controlDir -Overwrite:$Force
    Write-Host "完成：$(Join-Path $controlDir $installed)"
    exit 0
}

Write-Step "查询 GitHub 最新 Control 版本（$Repo）"
$headers = @{ 'User-Agent' = 'strata-base-ui-runtime-fetch' }
if ($Version -eq 'latest') {
    $api = "https://api.github.com/repos/$Repo/releases/latest"
} else {
    $api = "https://api.github.com/repos/$Repo/releases/tags/$Version"
}
try {
    $release = Invoke-RestMethod -Uri $api -Headers $headers
} catch {
    throw "读取 GitHub Release 失败：$($_.Exception.Message)。设置 HTTPS_PROXY 后重试，或用 -Source 指定本地 Control 目录。"
}

$assetPattern = 'strata-control-(\d+(?:\.\d+)+)-windows-x86_64\.zip$'
$asset = $release.assets |
    Where-Object { $_.name -match $assetPattern } |
    Sort-Object {
        $m = [regex]::Match($_.name, $assetPattern)
        [version]$m.Groups[1].Value
    } -Descending |
    Select-Object -First 1
if (-not $asset) {
    throw "Release $($release.tag_name) 中没有 Windows x86_64 Control 包。"
}

$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("strata-control-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $tempDir | Out-Null
$archive = Join-Path $tempDir $asset.name
$extractDir = Join-Path $tempDir 'extract'

try {
    Write-Step "下载 $($asset.name)（$([math]::Round($asset.size / 1MB, 1)) MB）"
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $archive -UseBasicParsing -Headers $headers

    # 如果 Release 提供 SHA256SUMS.txt，就校验一下再解压。
    $sumsAsset = $release.assets | Where-Object { $_.name -eq 'SHA256SUMS.txt' } | Select-Object -First 1
    if ($sumsAsset) {
        $sumsPath = Join-Path $tempDir 'SHA256SUMS.txt'
        try {
            Invoke-WebRequest -Uri $sumsAsset.browser_download_url -OutFile $sumsPath -UseBasicParsing -Headers $headers
            $line = Get-Content -LiteralPath $sumsPath | Where-Object { $_ -match [regex]::Escape($asset.name) -or $_ -match ('\*?' + [regex]::Escape($asset.name) + '$') } | Select-Object -First 1
            if ($line) {
                $expected = ($line -split '\s+')[0].ToLowerInvariant()
                $actual = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
                if ($expected -ne $actual) {
                    throw "SHA256 校验失败：期望 $expected，实际 $actual"
                }
                Write-Step 'SHA256 校验通过'
            }
        } catch {
            if ($_.Exception.Message -like 'SHA256 校验失败*') {
                throw
            }
            Write-Warning "跳过校验：$($_.Exception.Message)"
        }
    }

    Write-Step '解压运行时'
    Expand-Archive -LiteralPath $archive -DestinationPath $extractDir -Force
    $controlRoot = Find-ControlRoot $extractDir
    if (-not $controlRoot) {
        throw '下载的 Control 包中找不到 strata.py / python\python.exe。'
    }

    $installed = Install-ControlTree -SourceDir $controlRoot -ControlRoot $controlDir -Overwrite:$Force
    Write-Host "完成：$(Join-Path $controlDir $installed)"
} finally {
    if (Test-Path $tempDir) {
        Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
