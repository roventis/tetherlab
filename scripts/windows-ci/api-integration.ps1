$ErrorActionPreference = "Stop"
$port = 8799
$dataDir = Join-Path $env:RUNNER_TEMP ("tetherlab-api-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $dataDir | Out-Null
# Integration exercises dev-only surfaces, so it uses an explicit dev-tools
# build. The plain release build (production) has them compiled out.
Push-Location services/api
try { cargo build --release --features dev-tools; if ($LASTEXITCODE -ne 0) { throw "dev-tools api build failed" } } finally { Pop-Location }
$apiExe = Resolve-Path "services/api/target/release/tetherlab-api.exe"
$old = @{}
foreach ($name in @("PORT","TETHERLAB_DATA_DIR","AUTH_MODE","PAYMENT_PROVIDER","ALLOW_TEST_PAYMENTS","TETHERLAB_ENV","PAYMENT_WEBHOOK_SECRET","TETHERLAB_BOOTSTRAP_ADMIN_EMAIL","TETHERLAB_BOOTSTRAP_ADMIN_PASSWORD_FILE","TEST_ADMIN_EMAIL","TEST_ADMIN_PASSWORD")) {
    $old[$name] = [Environment]::GetEnvironmentVariable($name)
}
$env:PORT = [string]$port
$env:TETHERLAB_DATA_DIR = $dataDir
$env:AUTH_MODE = "local"
$env:PAYMENT_PROVIDER = "local_test_double"
$env:ALLOW_TEST_PAYMENTS = "1"
$env:TETHERLAB_ENV = "test"
$env:PAYMENT_WEBHOOK_SECRET = [guid]::NewGuid().ToString("N") + [guid]::NewGuid().ToString("N")
$env:TEST_ADMIN_EMAIL = "ci-admin@example.com"
$env:TEST_ADMIN_PASSWORD = "Ci-Bootstrap-Admin-1"
$env:TETHERLAB_BOOTSTRAP_ADMIN_EMAIL = $env:TEST_ADMIN_EMAIL
$bootstrapPwFile = Join-Path $dataDir "bootstrap-admin-password.txt"
Set-Content -Path $bootstrapPwFile -Value $env:TEST_ADMIN_PASSWORD -NoNewline
$env:TETHERLAB_BOOTSTRAP_ADMIN_PASSWORD_FILE = $bootstrapPwFile
$process = $null
try {
    $process = Start-Process $apiExe -PassThru -WindowStyle Hidden
    $ready = $false
    foreach ($attempt in 1..60) {
        try {
            $health = Invoke-RestMethod "http://127.0.0.1:$port/health" -TimeoutSec 2
            if ($health.status -eq "ok") { $ready = $true; break }
        } catch { Start-Sleep -Milliseconds 500 }
    }
    if (-not $ready) { throw "isolated API did not become healthy on loopback" }
    $env:API_BASE = "http://127.0.0.1:$port"
    python scripts/integration_test.py
    if ($LASTEXITCODE -ne 0) { throw "integration suite failed" }
    $env:TETHERLAB_TEST_API = "http://127.0.0.1:$port"
    Push-Location apps/desktop-native
    try {
        cargo test --test api_contract -- --ignored --nocapture
        if ($LASTEXITCODE -ne 0) { throw "native API contract failed" }
    } finally { Pop-Location }
    Write-Output "PASS - isolated loopback API, integration, idempotency"
} finally {
    if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id -Force }
    foreach ($name in $old.Keys) { [Environment]::SetEnvironmentVariable($name, $old[$name]) }
    Remove-Item $dataDir -Recurse -Force -ErrorAction SilentlyContinue
}
