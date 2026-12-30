# Lint every supported combination of features, and check what the recommended one depends on.
$PSNativeCommandUseErrorActionPreference = $false
Set-Location (Join-Path $PSScriptRoot '..')
# One list for both shells.
$script = Get-Content (Join-Path $PSScriptRoot 'test-features.sh') -Raw
$list = [regex]::Match($script, '(?s)for features in \\(.*?)\r?\ndo').Groups[1].Value -split '[\s\\]+' | Where-Object { $_ }
foreach ($features in $list) {
    "--- $features"
    cargo clippy -q -p rustorm --no-default-features --features $features --all-targets --locked -- -D warnings
    if ($LASTEXITCODE -ne 0) { exit 1 }
}
$tree = cargo tree -p rustorm --no-default-features --features async,time,tls-rustls,tracing,json,decimal -e normal --target all --locked --prefix none
if ($LASTEXITCODE -ne 0) { exit 1 }
if ($tree -match '^(chrono|postgres) v') { Write-Error 'unexpected dependency of the async + time configuration'; exit 1 }
cargo check -q -p rustorm --no-default-features --locked 2>$null
if ($LASTEXITCODE -eq 0) { Write-Error 'a build without a provider must be refused'; exit 1 }
'all feature combinations passed'
exit 0
