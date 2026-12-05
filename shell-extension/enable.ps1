param(
    [Parameter(Mandatory=$true)][string]$AppDir,
    [Parameter(Mandatory=$true)][string]$SourceDir
)
$ErrorActionPreference = 'Stop'
$sourceExe = Join-Path $SourceDir 'finance-assistant.exe'
$folder = Join-Path $AppDir 'shell-extension'
$sourceFolder = Join-Path $SourceDir 'shell-extension'
foreach ($file in @(
    $sourceExe,
    (Join-Path $sourceFolder 'BatchPrintShell.msix'),
    (Join-Path $sourceFolder 'BatchPrintShell.cer'),
    (Join-Path $sourceFolder 'BatchPrintCommand.dll'),
    (Join-Path $SourceDir 'Assets\StoreLogo.png'),
    (Join-Path $SourceDir 'Assets\Square150x150Logo.png'),
    (Join-Path $SourceDir 'Assets\Square44x44Logo.png')
)) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing file: $file" }
}
$old = Get-AppxPackage -Name 'YunDan.CaiWuXiaoMiShu.BatchPrint'
if ($old) { $old | Remove-AppxPackage -ErrorAction Stop }
New-Item -ItemType Directory -Path $folder -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $AppDir 'Assets') -Force | Out-Null
Copy-Item -LiteralPath $sourceExe -Destination (Join-Path $AppDir 'finance-assistant.exe') -Force
foreach ($name in @('BatchPrintShell.msix','BatchPrintShell.cer','BatchPrintCommand.dll')) {
    Copy-Item -LiteralPath (Join-Path $sourceFolder $name) -Destination (Join-Path $folder $name) -Force
}
foreach ($name in @('StoreLogo.png','Square150x150Logo.png','Square44x44Logo.png')) {
    Copy-Item -LiteralPath (Join-Path $SourceDir "Assets\$name") -Destination (Join-Path $AppDir "Assets\$name") -Force
}
$package = Join-Path $folder 'BatchPrintShell.msix'
$certificate = Join-Path $folder 'BatchPrintShell.cer'
$extensionDll = Join-Path $folder 'BatchPrintCommand.dll'
$publicCert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($certificate)
$signed = Get-AuthenticodeSignature -LiteralPath $package
if (-not $signed.SignerCertificate -or $signed.SignerCertificate.Thumbprint -ne $publicCert.Thumbprint -or $publicCert.Subject -ne 'CN=CaiWuXiaoMiShu') {
    throw 'The package signature does not match the bundled certificate.'
}
if (-not (Get-ChildItem Cert:\LocalMachine\TrustedPeople | Where-Object Thumbprint -eq $publicCert.Thumbprint)) {
    Import-Certificate -FilePath $certificate -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
}
Add-AppxPackage -Path $package -ExternalLocation $AppDir -ErrorAction Stop
if (-not (Get-AppxPackage -Name 'YunDan.CaiWuXiaoMiShu.BatchPrint')) { throw 'The Explorer extension package was not installed.' }
