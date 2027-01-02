# Use xtask for the native installer and portable archive, including smoke tests.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Push-Location (Join-Path $PSScriptRoot '../../..')
try {
    cargo build --release --locked --no-default-features -p flowie-app --target x86_64-pc-windows-msvc
    cargo xtask package --platform windows-x64 --smoke-test target/x86_64-pc-windows-msvc/release/flowie.exe dist
} finally {
    Pop-Location
}
