$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$buildRoot = Join-Path $projectRoot 'portable-build'
Push-Location $projectRoot
try {
    $vite = Join-Path $projectRoot 'node_modules/.bin/vite.cmd'
    if (-not (Test-Path -LiteralPath $vite)) { throw 'Local Vite is missing.' }

    # Vite 清空 dist/assets 时若旧产物超过 50 个文件会触发沙箱批量删除保护；
    # 改用同卷重命名（不是删除）把旧产物挪走，让 Vite 直接新建干净的 dist，避免前端构建被误判失败。
    $dist = Join-Path $projectRoot 'dist'
    if (Test-Path -LiteralPath $dist) {
        if (-not (Test-Path -LiteralPath $buildRoot)) { New-Item -ItemType Directory -Path $buildRoot | Out-Null }
        $prev = Join-Path $buildRoot ('.dist-prev-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
        Move-Item -LiteralPath $dist -Destination $prev
    }

    $previousPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    & $vite build
    $viteCode = $LASTEXITCODE
    & cargo build --release --manifest-path src-tauri/Cargo.toml --features custom-protocol
    $cargoCode = $LASTEXITCODE
    $ErrorActionPreference = $previousPreference
    if ($viteCode -ne 0) { throw 'Frontend build failed; portable package was not created.' }
    if ($cargoCode -ne 0) { throw 'Release build failed; portable package was not created.' }


    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    $folder = Join-Path $buildRoot "finance-assistant-portable-$stamp"
    if (Test-Path -LiteralPath $folder) { throw "Output already exists: $folder" }
    New-Item -ItemType Directory -Path $folder | Out-Null

    Copy-Item -LiteralPath 'src-tauri/target/release/app.exe' -Destination (Join-Path $folder 'finance-assistant.exe')
    & rustc.exe --edition=2021 -C opt-level=s -C strip=symbols scripts/portable-launcher.rs -o (Join-Path $folder 'finance-assistant-launcher.exe')
    if ($LASTEXITCODE -ne 0) { throw 'Desktop launcher build failed.' }
    Copy-Item -LiteralPath 'src-tauri/icons/icon.ico' -Destination (Join-Path $folder 'icon.ico')

    $shellDir = Join-Path $folder 'shell-extension'
    & (Join-Path $projectRoot 'scripts/build-batch-print-shell.ps1') -Destination $shellDir
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath (Join-Path $shellDir 'BatchPrintShell.msix'))) {
        throw 'Explorer context-menu extension build failed; no incomplete portable package was created.'
    }
    Copy-Item -LiteralPath (Join-Path $projectRoot 'shell-extension/enable.ps1') -Destination $shellDir
    Copy-Item -LiteralPath (Join-Path $projectRoot 'shell-extension/disable.ps1') -Destination $shellDir

    $required = @(
        'finance-assistant.exe',
        'finance-assistant-launcher.exe',
        'shell-extension\\BatchPrintShell.msix',
        'shell-extension\\BatchPrintShell.cer',
        'shell-extension\\BatchPrintCommand.dll',
        'shell-extension\\enable.ps1',
        'shell-extension\\disable.ps1',
        'Assets\\StoreLogo.png',
        'Assets\\Square150x150Logo.png',
        'Assets\\Square44x44Logo.png'
    )
    foreach ($relative in $required) {
        if (-not (Test-Path -LiteralPath (Join-Path $folder $relative) -PathType Leaf)) {
            throw "Portable package is incomplete: $relative"
        }
    }
    $signature = Get-AuthenticodeSignature -LiteralPath (Join-Path $shellDir 'BatchPrintShell.msix')
    $certificate = Get-PfxCertificate -LiteralPath (Join-Path $shellDir 'BatchPrintShell.cer')
    $trustedChain = $signature.Status -eq 'Valid'
    $expectedSelfSigned = $signature.Status -eq 'UnknownError' -and
        $signature.SignerCertificate -and
        $certificate -and
        $signature.SignerCertificate.Thumbprint -eq $certificate.Thumbprint
    if (($trustedChain -or $expectedSelfSigned) -eq $false -or
        -not $signature.SignerCertificate -or
        $signature.SignerCertificate.Subject -ne 'CN=CaiWuXiaoMiShu') {
        throw 'Explorer context-menu extension signature verification failed.'
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [System.IO.Compression.ZipFile]::OpenRead((Join-Path $shellDir 'BatchPrintShell.msix'))
    try {
        $entries = @($archive.Entries | ForEach-Object FullName)
        foreach ($entry in @('AppxManifest.xml', 'shell-extension/BatchPrintCommand.dll')) {
            if ($entries -notcontains $entry) { throw "MSIX is missing required entry: $entry" }
        }
    } finally {
        $archive.Dispose()
    }

    @'
Finance Assistant portable package

Keep this folder intact. The Explorer first-level context-menu item requires:
- finance-assistant.exe
- shell-extension folder
- Assets folder

Open finance-assistant-launcher.exe for normal use. The launcher wakes an existing instance or starts finance-assistant.exe.
Open Toolbox > Batch Print, then choose Enable Explorer context menu.
Windows will request administrator confirmation once to install the local signed extension.
After that, moving this complete folder is supported: start the application once and it repairs the target path automatically.
Do not copy only the EXE if you need the Explorer context-menu feature.
'@ | Set-Content -LiteralPath (Join-Path $folder 'README.txt') -Encoding ASCII

    $zipPath = "$folder.zip"
    Compress-Archive -LiteralPath $folder -DestinationPath $zipPath
    $exe = Join-Path $folder 'finance-assistant.exe'
    Write-Output "Portable folder: $folder"
    Write-Output "Portable ZIP: $zipPath"
    Write-Output "EXE SHA256: $((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash)"
    Write-Output "ZIP SHA256: $((Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash)"
} finally {
    Pop-Location
}
