# Measure visible presentation while a focused terminal receives repeated input.
# Run in Developer PowerShell with a disposable shell focused and the window
# unobstructed. The script types only the letter a. Clear the line afterward.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [int] $AppProcessId,
    [ValidateRange(2, 30)] [int] $Seconds = 5,
    [ValidateRange(1, 20)] [int] $MinVisualUpdates = 5,
    [switch] $EraseTestInput
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class AngelosFrameProbe {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
}
"@

$window = (Get-Process -Id $AppProcessId).MainWindowHandle
if ($window -eq [IntPtr]::Zero) { throw 'The process has no visible window.' }
Write-Host 'Focus the disposable terminal now. Starting in 4 seconds.'
Start-Sleep -Seconds 4
if ([AngelosFrameProbe]::GetForegroundWindow() -ne $window) { throw 'The selected Angelos window must be in the foreground.' }
$rect = [AngelosFrameProbe+Rect]::new()
if (![AngelosFrameProbe]::GetWindowRect($window, [ref]$rect)) { throw 'Could not read the window bounds.' }
$width = $rect.Right - $rect.Left
$height = $rect.Bottom - $rect.Top
$bitmap = [Drawing.Bitmap]::new($width, $height)
$graphics = [Drawing.Graphics]::FromImage($bitmap)
$stream = [IO.MemoryStream]::new()
$hash = [Security.Cryptography.SHA256]::Create()
function Get-AngelosScreenHash {
    $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
    $stream.SetLength(0)
    $bitmap.Save($stream, [Drawing.Imaging.ImageFormat]::Bmp)
    [Convert]::ToBase64String($hash.ComputeHash($stream.GetBuffer(), 0, [int]$stream.Length))
}

try {
    $previous = Get-AngelosScreenHash
    $updates = 0
    $samples = 0
    $sent = 0
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $nextSample = 150
    $nextInput = 0
    while ($clock.ElapsedMilliseconds -lt ($Seconds * 1000)) {
        if ($clock.ElapsedMilliseconds -ge $nextInput) {
            # Use the native text path while approximating keyboard repeat.
            if (![AngelosFrameProbe]::PostMessageW($window, 0x0102, [IntPtr]97, [IntPtr]1)) {
                throw 'Could not post a text event.'
            }
            $sent++
            $nextInput = $clock.ElapsedMilliseconds + 24
        }
        if ($clock.ElapsedMilliseconds -ge $nextSample) {
            $current = Get-AngelosScreenHash
            $samples++
            if ($current -ne $previous) { $updates++ }
            $previous = $current
            $nextSample = $clock.ElapsedMilliseconds + 150
        }
        Start-Sleep -Milliseconds 4
    }
    [pscustomobject]@{ TextEvents = $sent; Samples = $samples; VisualUpdates = $updates }
    if ($EraseTestInput) {
        # Clear only the characters sent by the probe. Wait for the last
        # queued text events to reach the CLI before issuing Backspace.
        Start-Sleep -Milliseconds 500
        for ($index = 0; $index -lt $sent; $index++) {
            if (![AngelosFrameProbe]::PostMessageW($window, 0x0100, [IntPtr]8, [IntPtr]1)) {
                throw 'Could not post Backspace.'
            }
            Start-Sleep -Milliseconds 16
        }
        [AngelosFrameProbe]::PostMessageW($window, 0x0101, [IntPtr]8, [IntPtr](-1073741823)) | Out-Null
    }
    if ($updates -lt $MinVisualUpdates) { throw 'The window did not repaint often enough during typing.' }
} finally {
    $hash.Dispose()
    $stream.Dispose()
    $graphics.Dispose()
    $bitmap.Dispose()
}
