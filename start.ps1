param([ValidateSet('all','bot','server','lint','test','e2e','seed','import-sample')][string]$Mode='all')
$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
$task=$Mode
. ./application/local.ps1 tools
$Mode=$task
$env:PYTHONUTF8='1'
$env:CARGO_BUILD_JOBS='6'
if ($Mode -eq 'bot'){uv run --project bot python bot/main.py;exit $LASTEXITCODE}
if ($Mode -eq 'server'){cargo run --locked;exit $LASTEXITCODE}
if ($Mode -eq 'all'){$Mode='dev-local'}
if(Get-Command make -ErrorAction SilentlyContinue){make $Mode}
elseif(Get-Command mingw32-make -ErrorAction SilentlyContinue){mingw32-make $Mode}
else{throw 'Install GNU Make'}
exit $LASTEXITCODE
