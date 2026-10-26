param(
    [switch]$SkipBuild,
    [switch]$Lite
)

$ErrorActionPreference = "Stop"
$repository = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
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

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$packageName = "财务小秘书-轻量便携-$stamp"
$output = Join-Path $buildRoot $packageName
if (Test-Path -LiteralPath $output) { throw "Output already exists: $output" }
New-Item -ItemType Directory -Path $output -Force | Out-Null
Copy-Item -LiteralPath $appExe -Destination (Join-Path $output "财务小秘书.exe")
Copy-Item -LiteralPath (Join-Path $repository "src-tauri\icons\icon.ico") -Destination (Join-Path $output "icon.ico")
$imageLicenses = Join-Path $output "image-processing-licenses"
New-Item -ItemType Directory -Path $imageLicenses | Out-Null
Copy-Item -LiteralPath (Join-Path $repository "public\opencv\LICENSE") -Destination (Join-Path $imageLicenses "OpenCV-LICENSE")
Copy-Item -LiteralPath (Join-Path $repository "public\opencv\SCANNER-LICENSE") -Destination (Join-Path $imageLicenses "opencv-document-scanner-LICENSE")

$sumatraDir = Join-Path $output "sumatra"
New-Item -ItemType Directory -Path $sumatraDir | Out-Null
Copy-Item -LiteralPath (Join-Path $repository "third_party\sumatra\COPYING") -Destination (Join-Path $sumatraDir "COPYING")
Copy-Item -LiteralPath (Join-Path $repository "third_party\sumatra\NOTICE.md") -Destination (Join-Path $sumatraDir "NOTICE.md")

$stickyLicenseDir = Join-Path $output "sticky-note-license"
New-Item -ItemType Directory -Path $stickyLicenseDir | Out-Null
Copy-Item -LiteralPath (Join-Path $repository "third_party\sticky-note\LICENSE") -Destination (Join-Path $stickyLicenseDir "LICENSE")
Copy-Item -LiteralPath (Join-Path $repository "third_party\sticky-note\NOTICE.md") -Destination (Join-Path $stickyLicenseDir "NOTICE.md")
Copy-Item -LiteralPath (Join-Path $repository "third_party\liquidnotes\LICENSE") -Destination (Join-Path $stickyLicenseDir "LiquidNotes-LICENSE")
Copy-Item -LiteralPath (Join-Path $repository "third_party\liquidnotes\NOTICE.md") -Destination (Join-Path $stickyLicenseDir "LiquidNotes-NOTICE.md")

$shellDir = Join-Path $output 'shell-extension'
& (Join-Path $repository 'scripts\build-batch-print-shell.ps1') -Destination $shellDir
if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath (Join-Path $shellDir 'BatchPrintShell.msix'))) { throw 'Windows 11 shell extension build failed' }
Copy-Item -LiteralPath (Join-Path $repository 'shell-extension\enable.ps1') -Destination $shellDir
Copy-Item -LiteralPath (Join-Path $repository 'shell-extension\disable.ps1') -Destination $shellDir

$readme = @'
财务小秘书轻量便携版（内置轻量截图、SumatraPDF 批量打印和本地图像增强）

先退出系统托盘中的旧版，再运行“财务小秘书.exe”。
截图快捷键仍由财务小秘书监听：默认 Ctrl+Shift+X，或按住 Ctrl+Alt 单击鼠标左键。
此版本不附带 Flameshot。框选后可用画笔、矩形、箭头或文字标注，点击“✓”将截图复制到剪贴板，可在其他软件按 Ctrl+V 粘贴。
剪贴板历史使用唯一“AI 处理”入口：回复功能一次给出自然、高情商和专业三版，每条可独立复制；默认快捷键 Alt+Z，可在设置中修改。“AI 魔术剪贴板”和“AI 填表助手”可按需开启，默认关闭。
主界面“便签”取代原“短语”：旧短语首次启动复制成便签，原数据表保留；空白标题从正文自动提取，可手动修改。新建空白便签在写入内容前不进入列表，离开空白草稿会丢弃。贴到桌面的便签是独立小窗，以正文为主；鼠标移到顶部可切换五种柔和纸色、新建、置顶或收起，齿轮中可调透明度（40%–100%）与“鼠标移开收起”。左上拖动、右下缩放，位置、颜色和透明度会保存。开启“鼠标移开收起”后，鼠标离开便签，它会收成留在原位置的小边签；移回边签便会展开。此设置可与置顶同时使用。便签 AI 仅在手动点击后处理当前便签或选中内容，先预览再应用。悬浮窗实现参考 Sticky-Note，边签交互参考 LiquidNotes；许可证及来源见 sticky-note-license 文件夹。
百宝箱 → 批量打印可加入 PDF、图片和 Office 文档。PDF/图片首次打印时自动从主程序提取 SumatraPDF 到用户本地缓存；Office 文档使用本机 WPS/Office 和 Windows 默认打印机。
文件打印支持逐项指定 PDF 页码和份数。多图打印支持本地智能裁边、手工修正和清晰化；原文件不会被修改。
图像处理使用离线开源 OpenCV.js 和 opencv-document-scanner。许可证见 image-processing-licenses 文件夹。
SumatraPDF 的许可证和源代码地址见 sumatra 文件夹；只复制主程序到其他文件夹时，打印功能仍可使用。
如需资源管理器第一层“批量打印”，请在完整便携包内的批量打印窗口点击“启用第一层右键菜单”，并接受 Windows 管理员确认。扩展会安装到固定的 ProgramData 目录；之后移动主程序，启动一次即可更新右键目标。
'@
$readme | Set-Content -LiteralPath (Join-Path $output "使用说明.txt") -Encoding UTF8

$zipPath = "$output.zip"
Compress-Archive -LiteralPath $output -DestinationPath $zipPath
Write-Output $zipPath
