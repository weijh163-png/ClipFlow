# Kept as a compatibility entry point for older packaging instructions.
# The legacy switches are deliberately accepted so existing shortcuts do not
# break; every run now produces the complete package needed by the Explorer
# context-menu extension.
param(
    [switch]$SkipBuild,
    [switch]$Lite
)

& (Join-Path $PSScriptRoot 'build-portable.ps1')
