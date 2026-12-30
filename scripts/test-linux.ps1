# Run the test suite on Linux against disposable PostgreSQL servers. Needs Docker with Compose.
#
#   scripts/test-linux.ps1                    all steps
#   scripts/test-linux.ps1 integration tls    some of: lint package features msrv dependencies integration tls soak
#
# $env:PG_MAJOR (default 16) and $env:RUST_VERSION choose versions; $env:RUSTORM_SOAK=short|extended|long.
# $env:KEEP_CACHE=1 keeps the build cache for the next run. Everything else is always removed.
$compose = Join-Path $PSScriptRoot '../docker/testing/compose.yml'
$code = 1
try {
    docker compose -f $compose build certificates
    if ($LASTEXITCODE -eq 0) {
        docker compose -f $compose run --rm tests @args
        $code = $LASTEXITCODE
    }
} finally {
    docker compose -f $compose down --remove-orphans --timeout 5
    docker volume rm -f rustorm-testing_certificates | Out-Null
    if (-not $env:KEEP_CACHE) { docker volume rm -f rustorm-testing_cache | Out-Null }
}
exit $code
