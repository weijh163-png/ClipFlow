param(
    [switch]$SkipBuild,
    [string]$FlameshotArchive = ""
)

$ErrorActionPreference = "Stop"
$repository = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$version = "14.0.0"
$assetName = "flameshot-$version-win64.zip"
$expectedHash = "4dca8914d79e759902cc7d2621b6554636c62748d1ae7f554f15d9ddd3bb4632"
$downloadUrl = "https://github.com/flameshot-org/flameshot/releases/download/v$version/$assetName"
$buildRoot = Join-Path $repository "portable-build"
New-Item -ItemType Directory -Path $buildRoot -Force | Out-Null

if (-not $SkipBuild) {
    Push-Location $repository
    try {
        & npx tauri build --no-bundle
        if ($LASTEXITCODE -ne 0) { throw "Tauri build failed" }
    } finally { Pop-Location }
}

$appExe = Join-Path $repository "src-tauri\target\release\app.exe"
if (-not (Test-Path -LiteralPath $appExe)) { throw "Release EXE not found: $appExe" }

if (-not $FlameshotArchive) {
    $FlameshotArchive = Join-Path $buildRoot $assetName
    if (-not (Test-Path -LiteralPath $FlameshotArchive)) {
        Invoke-WebRequest -Uri $downloadUrl -OutFile $FlameshotArchive
    }
}
$archivePath = (Resolve-Path -LiteralPath $FlameshotArchive).Path
$actualHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $archivePath).Hash.ToLowerInvariant()
if ($actualHash -ne $expectedHash) { throw "Flameshot checksum mismatch: $actualHash" }

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$output = Join-Path $buildRoot "财务小秘书-flameshot-$stamp"
if (Test-Path -LiteralPath $output) { throw "Output already exists: $output" }
$unpack = Join-Path $buildRoot "flameshot-unpack-$stamp"
New-Item -ItemType Directory -Path $output,$unpack -Force | Out-Null
Copy-Item -LiteralPath $appExe -Destination (Join-Path $output "财务小秘书.exe")
Copy-Item -LiteralPath (Join-Path $repository "src-tauri\icons\icon.ico") -Destination (Join-Path $output "icon.ico")

Expand-Archive -LiteralPath $archivePath -DestinationPath $unpack
$flameshotExe = Get-ChildItem -LiteralPath $unpack -Filter "flameshot.exe" -File -Recurse | Select-Object -First 1
if (-not $flameshotExe) { throw "Flameshot executable not found in official archive" }
$companion = Join-Path $output "flameshot"
New-Item -ItemType Directory -Path $companion | Out-Null
Get-ChildItem -LiteralPath $flameshotExe.DirectoryName -Force | ForEach-Object {
    Copy-Item -LiteralPath $_.FullName -Destination $companion -Recurse
}
if (-not (Test-Path -LiteralPath (Join-Path $companion "flameshot.exe"))) { throw "Flameshot was not packaged" }
Copy-Item -LiteralPath (Join-Path $repository "third_party\flameshot\LICENSE") -Destination (Join-Path $companion "LICENSE") -Force
Copy-Item -LiteralPath (Join-Path $repository "third_party\flameshot\NOTICE.md") -Destination (Join-Path $companion "NOTICE.md") -Force

$readme = @'
财务小秘书便携版（集成 Flameshot 截图）

先退出系统托盘中的旧版，再运行“财务小秘书.exe”。
设置 → 百宝箱 → 截图与标注，或在任意程序中按住 Ctrl+Alt 后单击鼠标左键截图。
单击截图时不会触发下层程序的点击。键盘备用键默认 Ctrl+Shift+F11；如被占用，软件会选择其他组合，并在设置 → 窗口设置中显示。
截图编辑和复制由随包附带的 Flameshot 提供；复制的图片会进入财务小秘书剪贴板历史。
设置 → AI 效率工具可按需开启“AI 魔术剪贴板”“AI 填表助手”与剪切板 AI 按钮；三项默认关闭。
在剪切板里选择一条文本，点 AI 菜单后手动处理。结果可编辑和复制，不会自动创建待办或填写表单。
不要单独移动财务小秘书.exe，需保留旁边的 flameshot 文件夹。
Flameshot 是独立 GPL 开源软件；许可证和源代码地址见 flameshot 文件夹。
'@
$readme | Set-Content -LiteralPath (Join-Path $output "使用说明.txt") -Encoding UTF8

$zipPath = "$output.zip"
Compress-Archive -LiteralPath $output -DestinationPath $zipPath
Write-Output $zipPath
