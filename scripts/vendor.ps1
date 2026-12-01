$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
cargo vendor --locked vendor-crates | Out-Null
Write-Output "Vendored into vendor-crates/. Build offline with: cargo --config .cargo/offline.toml build --release"
