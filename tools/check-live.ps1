# Offline integration test of the resident VM protocol. Use trusted fixtures only.
param([string]$Exe = "$PSScriptRoot\..\Rustotube.exe")
$ErrorActionPreference = 'Stop'
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path $Exe).Path,'--script-worker')
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardInput = $true
$start.RedirectStandardOutput = $true
$start.StandardOutputEncoding = [Text.Encoding]::UTF8
$p = [Diagnostics.Process]::Start($start)
function Exchange([string]$line) {
    $p.StandardInput.WriteLine($line)
    $p.StandardInput.Flush()
    $reply = $p.StandardOutput.ReadLineAsync()
    if (!$reply.Wait(2000) -or !$reply.Result) { throw 'VM failed to respond' }
    $snapshot = $reply.Result | ConvertFrom-Json
    return ,$snapshot
}
try {
    $initial = Exchange @'
["<iframe></iframe><button>Test</button><p id=x>Unchanged</p>","https://parent.test/",["let n=0;const b=document.querySelector('button'); b.onclick=()=>{ document.title=++n; frames[0].postMessage(n,'https://child.test') };onmessage=e=>{if(e.source===frames[0])document.getElementById('x').textContent=e.origin+':'+e.data};setTimeout(()=>document.title='timer',120)"],{"frames":1}]
'@
    if ($null -eq $initial[3].wait) { throw 'Expected a scheduled timer' }
    Start-Sleep -Milliseconds 160
    $timer = Exchange '{"op":"timer"}'
    if ($timer[0] -ne 'timer' -or $null -ne $timer[3].wait) { throw 'Timer failed' }
    foreach ($number in 1..2) {
        $result = Exchange '0'
        $m = $result[3].messages[0]
        if ($result[0] -ne "$number" -or $m[0] -ne 0 -or $m[1] -ne 'https://child.test' -or $m[2] -ne $number) {
            throw 'State was lost or wrong frame destination'
        }
    }
    $msg = Exchange '{"op":"message","from":0,"origin":"https://child.test","events":["ok"]}'
    if ($msg[1] -notlike '*>https://child.test:ok</p>*') { throw 'Message event failed' }
    $p.StandardInput.Close()
    if (!$p.WaitForExit(2000) -or $p.ExitCode -ne 0) { throw 'Worker did not exit cleanly' }
    'PASS: real timer, retained closure, two clicks, frame proxy, message event, shutdown'
} finally {
    if (!$p.HasExited) { $p.Kill() }
    $p.Dispose()
}
