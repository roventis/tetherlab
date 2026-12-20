# Windows CI verification scripts

Prepared locally for Phase 5D. Do not run against production data or a
personal Windows profile.

- `inspect-environment.ps1` — sanitized OS/hardware summary and multi-check
  WebView2 detection. `-RequireWebView2Absent` exits 2 if present.
- `build-and-test.ps1` — native Windows fmt/clippy/tests/Credential Manager
  test/release build/dependency tree.
- `api-integration.ps1` — fresh isolated API store on `127.0.0.1:8799`,
  integration suite and native API contract; cleans up process/data.
- `launch-lifecycle.ps1` — starts one renderer, verifies native window,
  child processes, loaded browser modules and listening sockets, closes app.
- `ui-automation.ps1` — built-in Windows UI Automation tree inspection.
  This is not a Narrator/NVDA pass.
- `browser-engine-audit.ps1` — hash/size/string/import/dependency audit.
  Static evidence only; not WebView2-absent launch proof.
- `manual-checklists.ps1` — explicit NOT TESTED/NOT MEASURED statuses.

No script uploads artifacts, prints secret values, uninstalls WebView2, or
opens external URLs.
