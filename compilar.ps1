# Pasa los tests y compila Forja en release. Usa el cargo del PATH o, si existe, un Rust guardado junto al
# proyecto en ..\_rust (sin instalarlo en el sistema).
$r = Join-Path (Split-Path $PSScriptRoot) '_rust'
if (Test-Path "$r\cargo\bin\cargo.exe") {
    $env:RUSTUP_HOME = "$r\rustup"; $env:CARGO_HOME = "$r\cargo"
    $env:PATH = "$r\cargo\bin;$env:PATH"
}
Set-Location $PSScriptRoot
cargo test --workspace
if ($LASTEXITCODE) { exit 1 }
cargo build --release
if ($LASTEXITCODE) { exit 1 }
