param([string]$Exe = "apps/desktop-native/target/release/tetherlab-desktop-native.exe")
$ErrorActionPreference = "Stop"
$exePath = (Resolve-Path $Exe).Path
$item = Get-Item $exePath
$hash = (Get-FileHash $exePath -Algorithm SHA256).Hash.ToLowerInvariant()
$bytes = [IO.File]::ReadAllBytes($exePath)
$text = [Text.Encoding]::ASCII.GetString($bytes)
$patterns = @("WebView2Loader","msedgewebview2","webkit","wry","tauri","electron","cef")
$counts = [ordered]@{}
foreach ($pattern in $patterns) {
    $counts[$pattern] = ([regex]::Matches($text, [regex]::Escape($pattern), "IgnoreCase")).Count
}
$dumpbin = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
$imports = @()
if ($dumpbin) {
    $imports = @(& $dumpbin.Source /dependents $exePath |
        Select-String "^\s+[A-Za-z0-9_.-]+\.dll\s*$" |
        ForEach-Object { $_.Line.Trim() })
}
Push-Location apps/desktop-native
try {
    $tree = cargo tree --target x86_64-pc-windows-msvc 2>&1
    if ($LASTEXITCODE -ne 0) { throw "cargo tree failed" }
    $browserCrates = @($tree | Select-String "webview|wry|tauri|electron|cef|webkit|chromium")
    $sbomStatus = "BLOCKED - cargo-cyclonedx not installed; no download performed"
    if (Get-Command cargo-cyclonedx -ErrorAction SilentlyContinue) {
        cargo cyclonedx --format json --target x86_64-pc-windows-msvc
        if ($LASTEXITCODE -eq 0) { $sbomStatus = "PASS - CycloneDX generated in workspace" }
    }
} finally { Pop-Location }
[ordered]@{
    status = "PASS - static audit only; not WebView2-absent launch proof"
    size_bytes = $item.Length
    sha256 = $hash
    string_counts = $counts
    pe_imports = $imports
    dumpbin_available = [bool]$dumpbin
    browser_crate_count = $browserCrates.Count
    sbom = $sbomStatus
} | ConvertTo-Json -Depth 5
if ($counts["WebView2Loader"] -gt 0 -or $counts["msedgewebview2"] -gt 0 -or $browserCrates.Count -gt 0) {
    throw "browser-engine dependency detected"
}
