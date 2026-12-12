# Use the workspace toolchain if available, otherwise use system Cargo.
if (Test-Path "$PSScriptRoot\.build\cargo\bin\cargo.exe") {
    $env:RUSTUP_HOME = "$PSScriptRoot\.build\rustup"
    $env:CARGO_HOME = "$PSScriptRoot\.build\cargo"
    $env:Path = "$env:CARGO_HOME\bin;$env:Path"
}
$env:CARGO_BUILD_JOBS = '6'
$env:CARGO_PROFILE_DEV_DEBUG = '0'
