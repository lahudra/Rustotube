param(
    [string]$Exe = "$PSScriptRoot\..\Rustotube.exe",
    [string]$Url = 'rustotube:home',
    [int]$DelayMs = 3000,
    [switch]$ManualChecks
)
$ErrorActionPreference = 'Stop'
if (-not ('WorkingSetLimits' -as [type])) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WorkingSetLimits {
    [DllImport("kernel32.dll", SetLastError=true)]
    private static extern bool GetProcessWorkingSetSizeEx(IntPtr h, out UIntPtr low, out UIntPtr high, out uint flags);
    public static ulong Limit(IntPtr h) {
        UIntPtr low, high; uint flags;
        return GetProcessWorkingSetSizeEx(h, out low, out high, out flags) && (flags & 4)!=0 ? high.ToUInt64() : 0;
    }
}
'@
}
if ($Url.Contains('"')) { throw 'Use a single path or URL' }
$commandLine = '"' + $Url + '"'
if ($ManualChecks) { $commandLine += ' --manual-checks' }
$p = Start-Process -FilePath $Exe -ArgumentList $commandLine -PassThru
try {
    Start-Sleep -Milliseconds $DelayMs
    # One census, including nested renderer/GPU/utility processes, never
    # unrelated WebView2 sessions running elsewhere on the machine.
    $tree = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' or Name='$($p.Name).exe'")
    $ids = @($p.Id)
    do {
        $more = @($tree | Where-Object { $ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId } | ForEach-Object { $_.ProcessId })
        $ids += $more
    } while ($more.Count)
    $procs = @(Get-Process -Id $ids -ErrorAction SilentlyContinue)
    $p.Refresh()
    if ($p.HasExited) { throw 'Rustotube stopped before the sample' }
    $sum = $peak = $commit = 0
    $limits = foreach ($proc in $procs) {
        $proc.Refresh()
        if ($proc.HasExited) { throw 'Process exited early' }
        $sum += $proc.WorkingSet64
        $peak += $proc.PeakWorkingSet64
        $commit += $proc.PrivateMemorySize64
        try { [WorkingSetLimits]::Limit($proc.Handle) / 1MB } catch { "?" }
    }
    [pscustomobject]@{
        Title = $p.MainWindowTitle
        Processes = $procs.Count
        WebView2Processes = @($procs | Where-Object { $_.Name -eq "msedgewebview2" }).Count
        WorkingSetMiB = [math]::Round($sum / 1MB, 2)
        PrivateCommitMiB = [math]::Round($commit / 1MB, 2)
        SumOfProcessPeaksMiB = [math]::Round($peak / 1MB, 2)
        HardLimitsMiB = $limits -join ' + '
        ExeKiB = (Get-Item $Exe).Length / 1KB
    }
} finally {
    if (!$p.HasExited) {
        $null = $p.CloseMainWindow()
        if (!$p.WaitForExit(5500)) { $p.Kill() }
    }
}
