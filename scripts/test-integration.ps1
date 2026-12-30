# Every test, doctest and example, against the disposable servers in RUSTORM_TEST_SERVER and
# RUSTORM_TEST_PG_BIN (see docs/testing/README.md). Fails if a test was skipped.
$PSNativeCommandUseErrorActionPreference = $false
Set-Location (Join-Path $PSScriptRoot '..')
foreach ($name in 'RUSTORM_TEST_SERVER', 'RUSTORM_TEST_PG_BIN') {
    if (-not [Environment]::GetEnvironmentVariable($name)) { Write-Error "$name is not set: tests would be skipped"; exit 1 }
}
$log = cargo test --workspace --all-features --locked --no-fail-fast --lib --bins --tests -- --include-ignored 2>&1 | ForEach-Object { "$_" }
if ($LASTEXITCODE -ne 0) { $log; exit 1 }
$log | Where-Object { $_ -match '^test |Running' }
$passed = 0; $skipped = 0
foreach ($line in $log) {
    if ($line -match '^test result:.* (\d+) passed; \d+ failed; (\d+) ignored') { $passed += [int]$Matches[1]; $skipped += [int]$Matches[2] }
}
"passed $passed, skipped $skipped"
if ($passed -eq 0 -or $skipped -ne 0) { Write-Error 'PostgreSQL tests were skipped'; exit 1 }
cargo test -p rustorm --all-features --locked --doc
if ($LASTEXITCODE -ne 0) { exit 1 }
if ($env:RUSTORM_EXAMPLE_DB) {
    foreach ($file in Get-ChildItem rustorm/examples/*.rs) {
        "--- example $($file.BaseName)"
        cargo run -q -p rustorm --all-features --locked --example $file.BaseName
        if ($LASTEXITCODE -ne 0) { exit 1 }
    }
}
