#Requires -Version 5.1
<#
  把固定版本的 Windows libmpv 开发包（shinchiro/mpv-winbuild-cmake 的 mpv-dev-x86_64-*.7z）
  下载、校验、解压到 third_party/mpv-win64/（该目录 .gitignore，不入库）。

  产物（脚本保证）：
    third_party/mpv-win64/mpv-2.dll        <- ffi.rs candidates() 与打包资源里用的固定名
    third_party/mpv-win64/*.dll / include/ / libmpv.dll.a（包内原有内容）

  为什么钉死 URL + SHA256：
    * mpv-dev 包每天滚动，不钉版本 = 今天构建和昨天不是一个东西；
    * 校验不过必须失败（fail-closed），与 updater.rs 的 .sha256 校验同一原则；
    * dll 名按包内实际来（mpv-2.dll 或 libmpv-2.dll 历史上都出现过），统一归一成 mpv-2.dll。

  用法：
    powershell -ExecutionPolicy Bypass -File scripts/setup-mpv-win.ps1
    powershell -ExecutionPolicy Bypass -File scripts/setup-mpv-win.ps1 -Force   # 强制重下

  可用环境变量覆盖（离线缓存/内网镜像）：
    MPV_DEV_FILE   已有 .7z 路径（跳过下载，仍校验 sha256）
    MPV_DEV_URL    覆盖下载地址
    MPV_DEV_SHA256 覆盖校验值（默认与 URL 配套，改了 URL 必须一起改）
#>
param(
  [switch]$Force
)

$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

# ---- 钉死的版本（2026-12-10 发布；来自 GitHub API asset digest）----
$MpvTag    = '20261210'
$MpvAsset  = 'mpv-dev-x86_64-20261210-git-afd386480c.7z'   # x86_64 通用（非 v3：不要求 AVX2）
$MpvUrl    = "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/$MpvTag/$MpvAsset"
$MpvSha256 = '9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5'
$MpvSize   = 32156873

if ($env:MPV_DEV_URL)    { $MpvUrl    = $env:MPV_DEV_URL }
if ($env:MPV_DEV_SHA256) { $MpvSha256 = $env:MPV_DEV_SHA256 }

$Root     = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Dest     = Join-Path $Root 'third_party\mpv-win64'
$CacheDir = Join-Path $Root '.backups\mpv-cache'
$Archive  = Join-Path $CacheDir $MpvAsset

function Get-Sha256([string]$Path) {
  return (Get-FileHash -Path $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

# 快速路径：已经装配完成（mpv-2.dll 在）且没要求重来
if (-not $Force) {
  $existing = Join-Path $Dest 'mpv-2.dll'
  $existingAlt = Join-Path $Dest 'libmpv-2.dll'
  if ((Test-Path $existing) -and ((Get-Item $existing).Length -gt 1MB)) {
    Write-Host "[mpv] already present: $existing ($((Get-Item $existing).Length) bytes)"
    exit 0
  }
  if ((Test-Path $existingAlt) -and ((Get-Item $existingAlt).Length -gt 1MB)) {
    Write-Host "[mpv] normalizing $existingAlt -> mpv-2.dll"
    Copy-Item -Force $existingAlt $existing
    exit 0
  }
}

# ---- 1. 取得压缩包（优先 MPV_DEV_FILE，其次本地缓存，最后下载）----
New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null
if ($env:MPV_DEV_FILE) {
  $Archive = $env:MPV_DEV_FILE
} elseif ((Test-Path $Archive) -and ((Get-Sha256 $Archive) -eq $MpvSha256)) {
  Write-Host "[mpv] cache hit: $Archive"
} else {
  Write-Host "[mpv] downloading $MpvUrl"
  $tmp = "$Archive.part"
  if (Test-Path $tmp) { Remove-Item -Force $tmp }
  try {
    # Invoke-WebRequest 跟随重定向；进度条在 CI 上刷屏，关掉
    $old = $ProgressPreference; $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -Uri $MpvUrl -OutFile $tmp -UseBasicParsing -TimeoutSec 600
    $ProgressPreference = $old
  } catch {
    $ProgressPreference = 'SilentlyContinue'
    Write-Error "[mpv] download failed: $($_.Exception.Message)"
  }
  Move-Item -Force $tmp $Archive
}

# ---- 2. 校验（fail-closed）----
$have = Get-Sha256 $Archive
if ($have -ne $MpvSha256) {
  Write-Error "[mpv] sha256 mismatch: got $have, want $MpvSha256 (file: $Archive)"
}
Write-Host "[mpv] sha256 ok: $have"

# ---- 3. 解压：Windows 自带 tar（bsdtar 支持 7z）优先，其次 7z.exe ----
$stage = Join-Path $CacheDir 'extract'
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

$extracted = $false
$tarExe = Join-Path $env:SystemRoot 'System32\tar.exe'
if (Test-Path $tarExe) {
  try {
    & $tarExe -xf $Archive -C $stage 2>$null
    if ($LASTEXITCODE -eq 0) { $extracted = $true }
  } catch { }
}
if (-not $extracted) {
  $sevenZip = Get-Command 7z.exe -ErrorAction SilentlyContinue
  if (-not $sevenZip) {
    $p = 'C:\Program Files\7-Zip\7z.exe'
    if (Test-Path $p) { $sevenZip = @{ Source = $p } }
  }
  if ($sevenZip) {
    & $sevenZip.Source x -y "-o$stage" $Archive | Out-Null
    if ($LASTEXITCODE -eq 0) { $extracted = $true }
  }
}
if (-not $extracted) {
  Write-Error "[mpv] cannot extract $Archive (need Windows tar.exe or 7z.exe)"
}

# ---- 4. 归一落位：整个包内容拷到 third_party/mpv-win64/ ----
New-Item -ItemType Directory -Force -Path $Dest | Out-Null
Get-ChildItem -Path $stage -Force | ForEach-Object {
  Copy-Item -Recurse -Force $_.FullName (Join-Path $Dest $_.Name)
}

$dll = Get-ChildItem -Path $Dest -Recurse -Include 'mpv-2.dll','libmpv-2.dll' | Select-Object -First 1
if (-not $dll) {
  Write-Error "[mpv] neither mpv-2.dll nor libmpv-2.dll found under $Dest"
}
$target = Join-Path $Dest 'mpv-2.dll'
if ($dll.FullName -ne $target) {
  Copy-Item -Force $dll.FullName $target
}
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue

if (-not (Test-Path (Join-Path $Dest 'LICENSE-GPL-2.0.txt'))) {
  Copy-Item -Force (Join-Path $Root 'licenses\GPL-2.0.txt') (Join-Path $Dest 'LICENSE-GPL-2.0.txt')
}

$info = Get-Item $target
Write-Host "[mpv] ready: $($info.FullName) ($($info.Length) bytes) sha256=$(Get-Sha256 $target)"
