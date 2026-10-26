param([Parameter(Mandatory=$true)][string]$AppDir)
$ErrorActionPreference = 'Stop'
$folder = Join-Path $AppDir 'shell-extension'
$package = Join-Path $folder 'BatchPrintShell.msix'
$certificate = Join-Path $folder 'BatchPrintShell.cer'
$executables = @(Get-ChildItem -LiteralPath $AppDir -Filter '*.exe' -File)
if ($executables.Count -ne 1) { throw 'Expected exactly one application EXE in the portable root.' }
$executable = $executables[0].FullName
$extensionDll = Join-Path $folder 'BatchPrintCommand.dll'
foreach ($file in @($package,$certificate,$executable,$extensionDll)) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing file: $file" }
}
$publicCert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($certificate)
$signed = Get-AuthenticodeSignature -LiteralPath $package
if (-not $signed.SignerCertificate -or $signed.SignerCertificate.Thumbprint -ne $publicCert.Thumbprint -or $publicCert.Subject -ne 'CN=CaiWuXiaoMiShu') {
    throw 'The package signature does not match the bundled certificate.'
}
if (-not (Get-ChildItem Cert:\LocalMachine\TrustedPeople | Where-Object Thumbprint -eq $publicCert.Thumbprint)) {
    Import-Certificate -FilePath $certificate -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
}
