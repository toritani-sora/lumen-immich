[CmdletBinding()]
param([switch]$Test)
$ErrorActionPreference = "Stop"
Push-Location -LiteralPath $PSScriptRoot
try {
    . .\build-env.ps1
    rustc --edition=2024 --crate-type=cdylib -O -C strip=symbols --target wasm32-unknown-unknown .\rust\meters\lib.rs -o .\static\meters.wasm
    if ($LASTEXITCODE -ne 0) { throw 'WebAssembly build failed. Install wasm32-unknown-unknown with rustup.' }
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Lumen build failed.' }
    Copy-Item -LiteralPath .\target\release\Lumen.exe -Destination .\Lumen.exe -Force
    if ($Test) {
        rustc --test --edition=2024 .\rust\meters\lib.rs -o .\target\meters-test.exe
        if ($LASTEXITCODE -ne 0) { throw 'Could not build meter tests.' }
        & .\target\meters-test.exe
        if ($LASTEXITCODE -ne 0) { throw 'Meter tests failed.' }
        cargo test --release --locked
        if ($LASTEXITCODE -ne 0) { throw 'Application tests failed.' }
        foreach ($name in 'immich','engine','ai') {
            cargo test --release --locked --manifest-path ".\rust\$name\Cargo.toml"
            if ($LASTEXITCODE -ne 0) { throw "$name tests failed." }
        }
        $previousHome = $env:LUMEN_HOME
        try {
            $env:LUMEN_HOME = Join-Path $PSScriptRoot 'target\smoke-test'
            & .\Lumen.exe --check | Out-Default
            if ($LASTEXITCODE -ne 0) { throw 'Lumen smoke test failed.' }
        } finally { $env:LUMEN_HOME = $previousHome }
    }
} finally { Pop-Location }
