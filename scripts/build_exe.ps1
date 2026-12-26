$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

Write-Host "[1/4] Building React + TypeScript frontend..." -ForegroundColor Cyan
npm.cmd run build
if ($LASTEXITCODE -ne 0) { throw "Frontend build failed" }

Write-Host "[2/4] Building Xwhisprzx.exe (Rust Tauri v2 release, x86_64-pc-windows-gnu)..." -ForegroundColor Cyan
cargo build --release --manifest-path "$Root\src-tauri\Cargo.toml"
if ($LASTEXITCODE -ne 0) { throw "Cargo release build failed" }

Write-Host "[3/4] Copying Xwhisprzx.exe..." -ForegroundColor Cyan
$BuiltExe = "$Root\src-tauri\target\release\xwhisprzx.exe"
if (-not (Test-Path $BuiltExe)) { throw "Built executable not found: $BuiltExe" }
Copy-Item -Path $BuiltExe -Destination "$Root\Xwhisprzx.exe" -Force

Write-Host "[4/4] Copying WebView2Loader.dll for x86_64-pc-windows-gnu..." -ForegroundColor Cyan
$DllCandidates = Get-ChildItem -Path "$Root\src-tauri\target\release" -Filter "WebView2Loader.dll" -Recurse -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match "x64" -or $_.FullName -notmatch "arm64|x86\\" } |
    Sort-Object LastWriteTime -Descending
if ($DllCandidates -and $DllCandidates.Count -gt 0) {
    Copy-Item -Path $DllCandidates[0].FullName -Destination "$Root\WebView2Loader.dll" -Force
    Write-Host "Copied $($DllCandidates[0].FullName) -> $Root\WebView2Loader.dll" -ForegroundColor Green
} else {
    Write-Warning "WebView2Loader.dll not found under target/release!"
}

# Force-refresh Windows Shell icon cache so Explorer drops any stale cached icon
try {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class ShellRefresh {
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    public static extern void SHChangeNotify(uint wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
"@ -ErrorAction Stop
    $exePtr = [System.Runtime.InteropServices.Marshal]::StringToHGlobalUni("$Root\Xwhisprzx.exe")
    try {
        [ShellRefresh]::SHChangeNotify(0x00002000, 0x0005, $exePtr, [IntPtr]::Zero) # SHCNE_UPDATEITEM | SHCNF_PATHW
        [ShellRefresh]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero) # SHCNE_ASSOCCHANGED
    } finally {
        [System.Runtime.InteropServices.Marshal]::FreeHGlobal($exePtr)
    }
} catch {
    # Ignore shell notify errors in headless environments
}
try {
    Start-Process -FilePath "ie4uinit.exe" -ArgumentList "-show" -WindowStyle Hidden -Wait -ErrorAction SilentlyContinue
} catch {
    # Ignore if ie4uinit is unavailable
}

$ExeSizeMb = [math]::Round((Get-Item "$Root\Xwhisprzx.exe").Length / 1MB, 2)
Write-Host "Done! Xwhisprzx.exe ($ExeSizeMb MB) is ready at $Root\Xwhisprzx.exe" -ForegroundColor Green
