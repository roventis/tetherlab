param([string]$Exe = "apps/desktop-native/target/release/tetherlab-desktop-native.exe")
$ErrorActionPreference = "Stop"
try {
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
} catch {
    Write-Output "BLOCKED - Windows UI Automation assemblies unavailable"
    exit 2
}
$process = Start-Process (Resolve-Path $Exe).Path -PassThru
try {
    $deadline = (Get-Date).AddSeconds(30)
    do {
        Start-Sleep -Milliseconds 250
        $process.Refresh()
        if ($process.HasExited) { throw "application exited during UIA startup" }
    } while ($process.MainWindowHandle -eq 0 -and (Get-Date) -lt $deadline)
    if ($process.MainWindowHandle -eq 0) {
        Write-Output "BLOCKED - no interactive native window for UI Automation"
        exit 2
    }
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
    $all = $root.FindAll(
        [System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition
    )
    $named = @()
    foreach ($element in $all) {
        if ($element.Current.Name) {
            $named += [ordered]@{
                name = $element.Current.Name
                control_type = $element.Current.ControlType.ProgrammaticName
                automation_id = $element.Current.AutomationId
            }
        }
    }
    [ordered]@{
        status = "PASS - UIA tree inspected; Narrator/NVDA not claimed"
        window_name = $root.Current.Name
        descendant_count = $all.Count
        named_control_count = $named.Count
        named_controls_sample = @($named | Select-Object -First 40)
    } | ConvertTo-Json -Depth 5
} finally {
    if (-not $process.HasExited) {
        [void]$process.CloseMainWindow()
        if (-not $process.WaitForExit(10000)) { Stop-Process -Id $process.Id -Force }
    }
}
