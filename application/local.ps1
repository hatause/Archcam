param([ValidateSet('server','desktop','admin','camera','bot','tools','status')][string]$Mode='admin')
$ErrorActionPreference='Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$localDir=Join-Path $PSScriptRoot '.local'
if(Test-Path "$localDir/cargo/bin/cargo.exe"){
  $env:CARGO_HOME="$localDir/cargo"
  $env:RUSTUP_HOME="$localDir/rust"
  $env:Path="$localDir/cargo/bin;$localDir/mingw64/bin;$localDir/pgsql/bin;$localDir;$env:Path"
}
if($Mode -eq 'tools'){return}
if($Mode -eq 'status'){Invoke-RestMethod 'http://127.0.0.1:8088/health'; return}
if($Mode -eq 'server' -and (Test-Path "$localDir/db/PG_VERSION")){
  pg_ctl -D "$localDir/db" status *> $null
  if($LASTEXITCODE -ne 0){
    pg_ctl -D "$localDir/db" -l "$localDir/db.log" -o "-p 55439 -h 127.0.0.1" start
    if($LASTEXITCODE -ne 0){throw 'PostgreSQL startup failed'}
  }
}
switch($Mode){
  'admin' {& ./target/debug/desktop.exe --admin}
  'desktop' {& ./target/debug/desktop.exe}
  'server' {& ./target/debug/server.exe}
  'camera' {& ./target/debug/camera.exe}
  'bot' {uv run --project bot python bot/main.py}
}
