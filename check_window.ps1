Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public class WinCheck {
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);

    [DllImport("user32.dll", SetLastError=true)]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
}
'@

$proc = Get-Process -Name "财务小秘书" -ErrorAction SilentlyContinue
if (-not $proc) {
    Write-Host "ERROR: Process not found!"
    exit 1
}

$p = $proc[0]
Write-Host ("Process found: PID=" + $p.Id + " StartTime=" + $p.StartTime + " Memory=" + [math]::Round($p.WorkingSet64/1KB) + " KB")

$hWnd = $p.MainWindowHandle
if ($hWnd -eq [IntPtr]::Zero) {
    Write-Host "ERROR: No MainWindowHandle (window not created yet)"
    exit 1
}

$visible = [WinCheck]::IsWindowVisible($hWnd)
$sb = New-Object System.Text.StringBuilder 256
[WinCheck]::GetWindowText($hWnd, $sb, $sb.Capacity)
$title = $sb.ToString()

Write-Host ("Window handle: " + $hWnd)
Write-Host ("Window title length: " + $title.Length)
Write-Host ("Window visible: " + $visible)

if ($visible) {
    Write-Host ""
    Write-Host "SUCCESS: Window is visible and running!"
    exit 0
} else {
    Write-Host ""
    Write-Host "WARNING: Window handle exists but is not visible"
    exit 1
}
