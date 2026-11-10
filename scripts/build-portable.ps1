$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
Push-Location $projectRoot
try {
    $vite = Join-Path $projectRoot 'node_modules/.bin/vite.cmd'
    if (-not (Test-Path -LiteralPath $vite)) { throw '缺少本地 Vite，请先安装项目依赖。' }
    & $vite build
    if ($LASTEXITCODE -ne 0) { throw '前端构建失败，未生成便携版。' }

    & cargo build --release --manifest-path src-tauri/Cargo.toml --features custom-protocol
    if ($LASTEXITCODE -ne 0) { throw '发布构建失败，未生成便携版。' }

    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    $folder = Join-Path $projectRoot "portable-build/财务小秘书-便携版-$stamp"
    New-Item -ItemType Directory -Path $folder | Out-Null
    $exe = Join-Path $folder '财务小秘书.exe'
    Copy-Item -LiteralPath 'src-tauri/target/release/app.exe' -Destination $exe
    Write-Output "便携版：$exe"
    Write-Output "SHA256：$((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash)"
} finally {
    Pop-Location
}
