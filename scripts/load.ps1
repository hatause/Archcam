$ErrorActionPreference="Stop"
$folder=Join-Path $PWD "target"
Copy-Item "$folder/debug/campus.exe" "$folder/load.exe"
$env:CAMPUS_DB="sqlite://target/load.db?mode=rwc"
$env:CAMPUS_BIND="127.0.0.1:18092"
$env:RUST_LOG="info"
$p=Start-Process "$folder/load.exe" -WindowStyle Hidden -PassThru -RedirectStandardOutput "$folder/load.log"
try {
Start-Sleep 5
$start=$p.TotalProcessorTime.TotalSeconds
$timer=[Diagnostics.Stopwatch]::StartNew()
$samples=while($timer.Elapsed.TotalSeconds -lt 600){
 $p.Refresh()
 if($p.HasExited){throw "server exited"}
 [math]::Round($p.WorkingSet64/1MB,2)
 Start-Sleep 10
}
$p.Refresh()
$cpu=100*($p.TotalProcessorTime.TotalSeconds-$start)/$timer.Elapsed.TotalSeconds
"15 simulator, 2 fps, seconds $([int]$timer.Elapsed.TotalSeconds), CPU (one core) $([math]::Round($cpu,2))%, CPU (machine) $([math]::Round($cpu/[Environment]::ProcessorCount,3))%, RSS MiB every 10s: $samples" | Set-Content docs/load.txt
}finally{if(!$p.HasExited){Stop-Process -Id $p.Id}}
