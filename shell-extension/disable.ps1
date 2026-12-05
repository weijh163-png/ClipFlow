param(
    [Parameter(Mandatory=$true)][string]$AppDir,
    [Parameter(Mandatory=$false)][string]$SourceDir
)
$ErrorActionPreference = 'Stop'
$certificate = Join-Path $AppDir 'shell-extension\BatchPrintShell.cer'
if (Test-Path -LiteralPath $certificate) {
    $publicCert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($certificate)
    $storePath = "Cert:\LocalMachine\TrustedPeople\$($publicCert.Thumbprint)"
    if (Test-Path -LiteralPath $storePath) { Remove-Item -LiteralPath $storePath -Force }
}
$old = Get-AppxPackage -Name 'YunDan.CaiWuXiaoMiShu.BatchPrint'
if ($old) { $old | Remove-AppxPackage -ErrorAction Stop }
