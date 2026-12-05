$cargoPath = Join-Path $env:USERPROFILE ".cargo\bin"
$nodePath = "C:\Program Files\nodejs"
$env:PATH = "$cargoPath;$nodePath;$env:PATH"
Write-Output "PATH=$env:PATH"
Write-Output "USERPROFILE=$env:USERPROFILE"
Set-Location "e:\历史粘贴-tauri"
Write-Output "Current dir: $(Get-Location)"
cargo --version
node --version
& "C:\Program Files\nodejs\npm.cmd" run tauri dev
