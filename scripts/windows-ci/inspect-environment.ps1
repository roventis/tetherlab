param(
    [switch]$RequireWebView2Absent,
    [string]$SummaryPath = ""
)
$ErrorActionPreference = "Stop"

function Get-WebView2Registration {
    $guid = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
    $keys = @(
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$guid",
        "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$guid",
        "HKCU:\Software\Microsoft\EdgeUpdate\Clients\$guid"
    )
    $found = @()
    foreach ($key in $keys) {
        if (Test-Path $key) {
            $pv = (Get-ItemProperty -Path $key -Name pv -ErrorAction SilentlyContinue).pv
            if ($pv -and $pv -ne "0.0.0.0") {
                $found += [ordered]@{ scope = ($key -split ":")[0]; version = [string]$pv }
            }
        }
    }
    return $found
}

$os = Get-CimInstance Win32_OperatingSystem
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$gpu = Get-CimInstance Win32_VideoController | Select-Object -First 1
$registrations = @(Get-WebView2Registration)
$runtimeFiles = @()
foreach ($root in @(
    "$env:ProgramFiles(x86)\Microsoft\EdgeWebView\Application",
    "$env:ProgramFiles\Microsoft\EdgeWebView\Application",
    "$env:LOCALAPPDATA\Microsoft\EdgeWebView\Application"
)) {
    if ($root -and (Test-Path $root)) {
        $runtimeFiles += Get-ChildItem $root -Recurse -Filter msedgewebview2.exe -ErrorAction SilentlyContinue |
            ForEach-Object { $_.FullName }
    }
}
$installed = @()
foreach ($key in @(
    "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*",
    "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*",
    "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*"
)) {
    $installed += Get-ItemProperty $key -ErrorAction SilentlyContinue |
        Where-Object { $_.DisplayName -eq "Microsoft Edge WebView2 Runtime" } |
        ForEach-Object { [string]$_.DisplayVersion }
}
$processes = @(Get-Process msedgewebview2 -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
$present = ($registrations.Count -gt 0 -or $runtimeFiles.Count -gt 0 -or $installed.Count -gt 0)
$status = if ($present) { "BLOCKED - WEBVIEW2 PRESENT" } else { "PASS - WEBVIEW2 ABSENT (registry/files/inventory)" }

$result = [ordered]@{
    status = $status
    webview2_present = $present
    registrations = $registrations
    installed_versions = $installed
    runtime_executable_count = $runtimeFiles.Count
    running_webview2_process_count = $processes.Count
    os_caption = $os.Caption
    os_version = $os.Version
    os_build = $os.BuildNumber
    architecture = $os.OSArchitecture
    cpu = $cpu.Name
    gpu = $gpu.Name
    gpu_driver = $gpu.DriverVersion
    memory_gb = [math]::Round($os.TotalVisibleMemorySize / 1MB, 2)
    runner_os = $env:RUNNER_OS
    runner_arch = $env:RUNNER_ARCH
    image_os = $env:ImageOS
    image_version = $env:ImageVersion
}
$json = $result | ConvertTo-Json -Depth 5
Write-Output $json
if ($SummaryPath) { $json | Set-Content -Encoding utf8 $SummaryPath }
if ($RequireWebView2Absent -and $present) { exit 2 }
