$ErrorActionPreference = "Stop"
$env:CARGO_BUILD_JOBS = "2"
function Invoke-Checked([string]$Name, [scriptblock]$Command) {
    Write-Output "=== $Name ==="
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "$Name failed with exit code $LASTEXITCODE" }
}
rustc --version
cargo --version
Push-Location apps/desktop-native
try {
    Invoke-Checked "cargo fmt" { cargo fmt --check }
    Invoke-Checked "cargo clippy" { cargo clippy --all-targets -- -D warnings }
    Invoke-Checked "native tests" { cargo test }
    Invoke-Checked "credential manager test" {
        cargo test --test windows_credential_manager -- --ignored --nocapture
    }
    Invoke-Checked "release build" { cargo build --release }
    Invoke-Checked "dependency tree" { cargo tree --target x86_64-pc-windows-msvc }
} finally { Pop-Location }
Push-Location services/api
try {
    Invoke-Checked "api fmt" { cargo fmt --check }
    Invoke-Checked "api tests" { cargo test }
    Invoke-Checked "api release build" { cargo build --release }
} finally { Pop-Location }
Write-Output "PASS - Windows native build and tests"
