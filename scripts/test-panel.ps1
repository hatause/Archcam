$ErrorActionPreference='Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
. ./application/local.ps1 tools
$env:CAMPUS_DB="sqlite://target/panel-test-$([guid]::NewGuid()).db?mode=rwc"
$env:SCENARIOS="$PWD/config/sim_scenarios.yaml"
New-Item -ItemType Directory -Force server/target|Out-Null
$env:CAMPUS_BIND="127.0.0.1:0"
$env:SUPERUSER_ID="42"
$env:INTERNAL_API_TOKEN=[guid]::NewGuid().ToString()
$env:CAM_A_101='simulator'
$env:OCCUPIED_SEC='2'
cargo test --features desktop --lib gui::service::test::panel -- --ignored
exit $LASTEXITCODE
