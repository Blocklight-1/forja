# Compila forja con el Rust guardado en ..\_rust
$r = Join-Path (Split-Path $PSScriptRoot) '_rust'
$env:RUSTUP_HOME = "$r\rustup"; $env:CARGO_HOME = "$r\cargo"
$env:PATH = "$r\cargo\bin;$env:PATH"
Set-Location $PSScriptRoot
cargo test --workspace
if ($LASTEXITCODE) { exit 1 }
cargo build --release
if ($LASTEXITCODE) { exit 1 }
