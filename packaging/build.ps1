$ErrorActionPreference='Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
. ./application/local.ps1 tools
$stage="$PWD/target/installer"
$py="$stage/python"
New-Item -ItemType Directory -Force $stage|Out-Null
uv run --project bot --frozen python packaging/runtime.py $py
if($LASTEXITCODE){throw "runtime"}
uv export --project bot --no-dev --frozen --no-emit-project --output-file "$stage/requirements.txt" *> $null
if($LASTEXITCODE){throw "export"}
uv pip install --target "$py/packages" --python-version 3.13 --require-hashes -r "$stage/requirements.txt"
if($LASTEXITCODE){throw "packages"}
cargo build --locked --features desktop --bin archCam
if($LASTEXITCODE){throw "build"}
foreach($dll in 'msvcp140.dll','msvcp140_1.dll'){Copy-Item -LiteralPath "$env:WINDIR/System32/$dll" -Destination $stage}
& "$PWD/application/.local/nsis-3.11/makensis.exe" -V2 -INPUTCHARSET UTF8 packaging/archCam.nsi
if($LASTEXITCODE){throw "nsis"}
