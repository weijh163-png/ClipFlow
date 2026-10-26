param([Parameter(Mandatory=$true)][string]$Destination)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$vs = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat'
if (-not (Test-Path -LiteralPath $vs)) { throw 'MSVC Build Tools not found' }
$sdk = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64'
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
cmd /c "`"$vs`" -arch=x64 -host_arch=x64 >nul && cl /nologo /utf-8 /LD /std:c++17 /EHsc /O2 /W4 /DUNICODE /D_UNICODE /Fe:`"$dll`" `"$source`" /link shlwapi.lib ole32.lib advapi32.lib /EXPORT:DllGetClassObject,PRIVATE /EXPORT:DllCanUnloadNow,PRIVATE"
if ($LASTEXITCODE -ne 0) { throw 'Shell extension compile failed' }
foreach ($artifact in @('BatchPrintCommand.lib','BatchPrintCommand.exp')) {
    $path = Join-Path $destinationPath $artifact
    if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
}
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
Remove-Item -LiteralPath $stage -Recurse -Force
Write-Output $package
