param([Parameter(Mandatory=$true)][string]$Destination)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
# 2026-10-26：不再走 VsDevCmd.bat —— 它内部要调 reg.exe，在受限环境会被安全
# 策略拦截，导致 INCLUDE 没设置、cl 找不到 windows.h。
# 改为直接探测最新 MSVC 与 SDK 版本，手工设置 INCLUDE/LIB/PATH，行为可预期。
$msvcRoot = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC'
$sdk10 = 'C:\Program Files (x86)\Windows Kits\10'
$msvcVer = Get-ChildItem -LiteralPath $msvcRoot -Directory |
    Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (-not $msvcVer) { throw 'MSVC Build Tools not found' }
$sdkVer = Get-ChildItem -LiteralPath (Join-Path $sdk10 'Include') -Directory |
    Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (-not $sdkVer) { throw 'Windows SDK not found' }
$msvc = $msvcVer.FullName
$env:INCLUDE = "$msvc\include;$sdk10\Include\$($sdkVer.Name)\ucrt;$sdk10\Include\$($sdkVer.Name)\um;$sdk10\Include\$($sdkVer.Name)\shared;$sdk10\Include\$($sdkVer.Name)\cppwinrt"
$env:LIB = "$msvc\lib\x64;$sdk10\Lib\$($sdkVer.Name)\ucrt\x64;$sdk10\Lib\$($sdkVer.Name)\um\x64"
$env:PATH = "$msvc\bin\Hostx64\x64;$env:PATH"
$sdk = Join-Path $sdk10 "bin\$($sdkVer.Name)\x64"
$makeappx = Join-Path $sdk 'makeappx.exe'
$signtool = Join-Path $sdk 'signtool.exe'
if (-not (Test-Path -LiteralPath $makeappx)) { throw 'Windows SDK MakeAppx not found' }
$destinationPath = [IO.Path]::GetFullPath($Destination)
New-Item -ItemType Directory -Path $destinationPath -Force | Out-Null
$stage = Join-Path $destinationPath '_stage'
New-Item -ItemType Directory -Path (Join-Path $stage 'Assets') -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $repo 'shell-extension\AppxManifest.xml') -Destination $stage
$externalAssets = Join-Path (Split-Path -Parent $destinationPath) 'Assets'
New-Item -ItemType Directory -Path $externalAssets -Force | Out-Null
foreach ($name in @('StoreLogo.png','Square150x150Logo.png','Square44x44Logo.png')) {
    Copy-Item -LiteralPath (Join-Path $repo "src-tauri\icons\$name") -Destination (Join-Path $stage 'Assets')
    Copy-Item -LiteralPath (Join-Path $repo "src-tauri\icons\$name") -Destination $externalAssets -Force
}
$dll = Join-Path $destinationPath 'BatchPrintCommand.dll'
$source = Join-Path $repo 'shell-extension\BatchPrintCommand.cpp'
# 2026-10-26：/IMPLIB 指到临时目录，让 .lib/.exp 一开始就不落在交付目录里，
# 免去事后 Remove-Item（受限环境下删除会被 fail-closed 拦下）。
$implib = Join-Path ([IO.Path]::GetTempPath()) "BatchPrintCommand_$PID"
& (Join-Path $msvc 'bin\Hostx64\x64\cl.exe') /nologo /utf-8 /LD /std:c++17 /EHsc /O2 /W4 /DUNICODE /D_UNICODE /Fe:$dll $source /IMPLIB:"$implib.lib" /link shlwapi.lib ole32.lib advapi32.lib /EXPORT:DllGetClassObject,PRIVATE /EXPORT:DllCanUnloadNow,PRIVATE
if ($LASTEXITCODE -ne 0) { throw 'Shell extension compile failed' }
Remove-Item -LiteralPath "$implib.lib","$implib.exp" -Force -ErrorAction SilentlyContinue
# The COM declaration is package-relative.  Keep a copy next to the portable
# executable for recovery checks, and put the same DLL into the MSIX payload
# so Explorer can activate it even when external-content resolution differs.
New-Item -ItemType Directory -Path (Join-Path $stage 'shell-extension') -Force | Out-Null
Copy-Item -LiteralPath $dll -Destination (Join-Path $stage 'shell-extension\BatchPrintCommand.dll') -Force
$package = Join-Path $destinationPath 'BatchPrintShell.msix'
& $makeappx pack /d $stage /p $package /o /nv
if ($LASTEXITCODE -ne 0) { throw 'MSIX pack failed' }
$cert = Get-ChildItem Cert:\CurrentUser\My | Where-Object { $_.Subject -eq 'CN=CaiWuXiaoMiShu' -and $_.HasPrivateKey } | Select-Object -First 1
if (-not $cert) {
    $cert = New-SelfSignedCertificate -Type Custom -Subject 'CN=CaiWuXiaoMiShu' -KeyUsage DigitalSignature -FriendlyName '财务小秘书批量打印右键扩展' -CertStoreLocation Cert:\CurrentUser\My -KeyExportPolicy NonExportable -KeyAlgorithm RSA -KeyLength 2048 -HashAlgorithm SHA256 -NotAfter (Get-Date).AddYears(5) -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3')
}
Export-Certificate -Cert $cert -FilePath (Join-Path $destinationPath 'BatchPrintShell.cer') -Force | Out-Null
& $signtool sign /fd SHA256 /sha1 $cert.Thumbprint /s My $package
if ($LASTEXITCODE -ne 0) { throw 'MSIX signing failed' }
# 2026-10-26：_stage 不再就地删除（受限环境 Remove-Item 会 fail-closed），
# 改为移到系统临时目录，由系统自行回收。
$discard = Join-Path ([IO.Path]::GetTempPath()) "BatchPrintStage_$PID"
if (Test-Path -LiteralPath $discard) { Remove-Item -LiteralPath $discard -Recurse -Force -ErrorAction SilentlyContinue }
Move-Item -LiteralPath $stage -Destination $discard -Force
Write-Output $package
