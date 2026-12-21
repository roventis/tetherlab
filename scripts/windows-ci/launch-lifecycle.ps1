param(
    [string]$Exe = "apps/desktop-native/target/release/tetherlab-desktop-native.exe",
    [ValidateSet("winit-femtovg","winit-software")]
    [string]$Backend = "winit-software"
)
$ErrorActionPreference = "Stop"
$exePath = (Resolve-Path $Exe).Path
$oldBackend = $env:SLINT_BACKEND
$env:SLINT_BACKEND = $Backend
$process = $null
try {
    $started = Get-Date
    $process = Start-Process $exePath -PassThru
    $deadline = (Get-Date).AddSeconds(30)
    do {
        Start-Sleep -Milliseconds 250
        $process.Refresh()
        if ($process.HasExited) { throw "application exited during startup: $($process.ExitCode)" }
    } while ($process.MainWindowHandle -eq 0 -and (Get-Date) -lt $deadline)
    if ($process.MainWindowHandle -eq 0) { throw "BLOCKED - no native main window handle (interactive desktop may be unavailable)" }
    $startupMs = [int]((Get-Date) - $started).TotalMilliseconds
    Start-Sleep -Seconds 2
    $process.Refresh()
    $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($process.Id)")
    $browserChildren = @($children | Where-Object { $_.Name -match "msedgewebview2|chrome|chromium|electron|cef" })
    $modules = @($process.Modules | ForEach-Object { $_.ModuleName })
    $browserModules = @($modules | Where-Object { $_ -match "WebView2|msedge|webkit|cef|chrome|electron" })
    $listeners = @(Get-NetTCPConnection -OwningProcess $process.Id -State Listen -ErrorAction SilentlyContinue)
    [ordered]@{
        status = "PASS"
        backend = $Backend
        startup_ms_to_window = $startupMs
        window_title = $process.MainWindowTitle
        window_handle_present = $true
        working_set_mb = [math]::Round($process.WorkingSet64 / 1MB, 2)
        child_process_names = @($children | ForEach-Object { $_.Name })
        browser_child_count = $browserChildren.Count
        browser_module_count = $browserModules.Count
        listening_socket_count = $listeners.Count
    } | ConvertTo-Json -Depth 4
    if ($browserChildren.Count -gt 0 -or $browserModules.Count -gt 0 -or $listeners.Count -gt 0) {
        throw "browser process/module or local UI server detected"
    }
    if (-not $process.CloseMainWindow()) { throw "CloseMainWindow returned false" }
    if (-not $process.WaitForExit(15000)) { throw "application did not close normally" }
    Write-Output "PASS - launch/window/lifecycle $Backend"
} finally {
    if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id -Force }
    $env:SLINT_BACKEND = $oldBackend
}
