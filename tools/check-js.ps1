# Smoke-test the actual GUI executable and its Windows worker restrictions.
# Only trusted, fixed test input here: the normal browser also applies a job.
param([string]$Exe = "$PSScriptRoot\..\Rustotube.exe")
$ErrorActionPreference = 'Stop'
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path $Exe).Path, '--script-worker')
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardInput = $true
$start.RedirectStandardOutput = $true
$p = [Diagnostics.Process]::Start($start)
try {
    $p.StandardInput.WriteLine('["<p id=x>old</p>","https://example.test/",["document.title=1+2;document.querySelector(''#x'').textContent=42;new Audio(''/test.mp3'')"],[]]')
    $p.StandardInput.Close()
    if (!$p.WaitForExit(2500)) { throw 'Worker timeout' }
    $result = $p.StandardOutput.ReadToEnd() | ConvertFrom-Json
    if ($p.ExitCode -ne 0 -or $result[0] -ne '3' -or $result[1] -notlike '*>42</p>*' -or $result[2][0][1] -ne '/test.mp3') {
        throw 'Worker returned an unexpected DOM snapshot'
    }
    'PASS: isolated JS worker, DOM and media capture'
} finally {
    if (!$p.HasExited) { $p.Kill() }
    $p.Dispose()
}
