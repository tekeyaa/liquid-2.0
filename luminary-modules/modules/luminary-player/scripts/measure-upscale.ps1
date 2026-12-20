param(
    [Parameter(Mandatory=$true)][int]$PlayerPid,
    [ValidateSet('off','eco','4k','rtx')][string]$Mode = 'off',
    [ValidateRange(5,300)][int]$Seconds = 30,
    [string]$Output = "upscale-$Mode.csv"
)
$ErrorActionPreference = 'Stop'
# Begin after warming up the same clip, playback resolution and AI mode.
# Private bytes and summed working sets are distinct; GPU counters are optional.
$rows = @()
for ($i = 0; $i -lt $Seconds; $i++) {
    $procs = @(Get-CimInstance Win32_Process)
    $ids = [System.Collections.Generic.HashSet[int]]::new()
    [void]$ids.Add($PlayerPid)
    do {
        $added = $false
        foreach ($p in $procs) {
            if ($ids.Contains([int]$p.ParentProcessId) -and $ids.Add([int]$p.ProcessId)) { $added = $true }
        }
    } while ($added)
    $live = @(Get-Process -Id @($ids) -ErrorAction SilentlyContinue)
    if (-not ($live.Id -contains $PlayerPid)) { throw "Player process exited" }
    $private = ($live | Measure-Object PrivateMemorySize64 -Sum).Sum
    $working = ($live | Measure-Object WorkingSet64 -Sum).Sum
    $dedicated = $null; $shared = $null
    try {
        $gpu = @(Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory |
            Where-Object { $_.Name -match '^pid_(\d+)_' -and $ids.Contains([int]$Matches[1]) })
        if ($gpu.Count -gt 0) {
            $dedicated = ($gpu | Measure-Object DedicatedUsage -Sum).Sum
            $shared = ($gpu | Measure-Object SharedUsage -Sum).Sum
        }
    } catch { Write-Warning 'GPU process-memory counters unavailable; fields remain empty.' }
    $rows += [pscustomobject]@{
        Timestamp = (Get-Date -Format o)
        Mode = $Mode
        RootPid = $PlayerPid
        Processes = $live.Count
        PrivateBytes = $private
        SummedWorkingSetBytes = $working
        DedicatedGpuBytes = $dedicated
        SharedGpuBytes = $shared
    }
    Start-Sleep -Seconds 1
}
$rows | Export-Csv -NoTypeInformation -Encoding UTF8 $Output
Write-Host "Saved $Output. Compare medians and peaks from identical runs; empty GPU values mean unavailable."
