$ErrorActionPreference='Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
. ./application/local.ps1 tools
uv sync --project bot --frozen
if ($LASTEXITCODE -ne 0){throw "Python dependencies failed"}
cargo build --locked --features desktop --bin Aitutor
if ($LASTEXITCODE -ne 0){throw "Rust build failed"}
Copy-Item -LiteralPath target/debug/Aitutor.exe -Destination Aitutor.exe -Force
Write-Host "Built $PWD\Aitutor.exe"
