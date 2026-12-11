<#
.SYNOPSIS
  Measures the running napwallpaper process: CPU, private working set and GPU Video Decode use.
.DESCRIPTION
  Needs exactly one napwallpaper process. Over -Seconds seconds it measures:
  - cpu_pct_total: process CPU time / (wall time x logical processors) x 100, over the whole window.
  - private_ws_mb_avg/max: WorkingSetPrivate from Win32_PerfFormattedData_PerfProc_Process, sampled every second.
  - video_decode_pct_avg/max, video_processing_pct_avg/max: sum of UtilizationPercentage over this
    process's VideoDecode / VideoProcessing GPU engine instances
    (Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine), sampled every second.
  Uses WMI class names and process times, not perf-counter paths, so it works on non-English Windows.
  Prints one summary line and writes target/measure/<Label>.json.
  Exit codes: 0 measured, 1 not exactly one napwallpaper process (or it exited during the run).
#>
param(
    [int]$Seconds = 60,
    [Parameter(Mandatory = $true)]
    [string]$Label
)

$ErrorActionPreference = 'Stop'

$procs = @(Get-Process -Name napwallpaper -ErrorAction SilentlyContinue)
if ($procs.Count -ne 1) {
    Write-Host "measure: expected exactly one napwallpaper process, found $($procs.Count)"
    exit 1
}
$proc = $procs[0]
$procId = $proc.Id
$logical = (Get-CimInstance Win32_ComputerSystem).NumberOfLogicalProcessors

# One session for every query, so the formatted (cooked) GPU counters have a previous sample to diff against.
$session = New-CimSession

function Get-EngineSum([string]$engtype) {
    $pattern = "^pid_$($procId)_.*engtype_$engtype$"
    $engines = Get-CimInstance -CimSession $session -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine `
        -Filter "Name LIKE 'pid[_]$($procId)[_]%engtype[_]$engtype'" -Property Name, UtilizationPercentage
    $sum = 0.0
    foreach ($e in @($engines)) {
        if ($e.Name -match $pattern) { $sum += [double]$e.UtilizationPercentage }
    }
    $sum
}

function Get-PrivateMb {
    $p = Get-CimInstance -CimSession $session -ClassName Win32_PerfFormattedData_PerfProc_Process `
        -Filter "IDProcess = $procId" -Property IDProcess, WorkingSetPrivate
    if ($null -eq $p) { return $null }
    [double](@($p)[0].WorkingSetPrivate) / 1MB
}

# Warm-up query: the first formatted GPU sample in a session reads 0.
[void](Get-EngineSum VideoDecode)
[void](Get-EngineSum VideoProcessing)

$proc.Refresh()
$cpuStart = $proc.TotalProcessorTime
$wall = [Diagnostics.Stopwatch]::StartNew()

$ram = New-Object System.Collections.Generic.List[double]
$decode = New-Object System.Collections.Generic.List[double]
$vproc = New-Object System.Collections.Generic.List[double]

for ($i = 1; $i -le $Seconds; $i++) {
    $next = [TimeSpan]::FromSeconds($i)
    $sleep = $next - $wall.Elapsed
    if ($sleep -gt [TimeSpan]::Zero) { Start-Sleep -Milliseconds ([int]$sleep.TotalMilliseconds) }
    $proc.Refresh()
    if ($proc.HasExited) {
        Write-Host "measure: napwallpaper exited during the run"
        exit 1
    }
    $mb = Get-PrivateMb
    if ($null -ne $mb) { $ram.Add($mb) }
    $decode.Add((Get-EngineSum VideoDecode))
    $vproc.Add((Get-EngineSum VideoProcessing))
}

$proc.Refresh()
$cpuEnd = $proc.TotalProcessorTime
$wallSeconds = $wall.Elapsed.TotalSeconds
Remove-CimSession $session

if ($ram.Count -eq 0) {
    Write-Host "measure: no WorkingSetPrivate samples for pid $procId"
    exit 1
}

$cpuPct = ($cpuEnd - $cpuStart).TotalSeconds / ($wallSeconds * $logical) * 100
$ramStats = $ram | Measure-Object -Average -Maximum
$decStats = $decode | Measure-Object -Average -Maximum
$vpStats = $vproc | Measure-Object -Average -Maximum

$result = [ordered]@{
    label                = $Label
    seconds              = $Seconds
    cpu_pct_total        = [math]::Round($cpuPct, 3)
    private_ws_mb_avg    = [math]::Round($ramStats.Average, 1)
    private_ws_mb_max    = [math]::Round($ramStats.Maximum, 1)
    video_decode_pct_avg = [math]::Round($decStats.Average, 2)
    video_decode_pct_max = [math]::Round($decStats.Maximum, 2)
    video_processing_pct_avg = [math]::Round($vpStats.Average, 2)
    video_processing_pct_max = [math]::Round($vpStats.Maximum, 2)
}

$outDir = Join-Path $PSScriptRoot '..\target\measure'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$outFile = Join-Path $outDir "$Label.json"
$result | ConvertTo-Json | Set-Content -Encoding UTF8 -Path $outFile

Write-Host ("{0}: cpu {1}% of total ({2} logical), private ws avg {3} MB max {4} MB, video decode avg {5}% max {6}%, video processing avg {9}% max {10}% over {7} s -> {8}" -f `
    $Label, $result.cpu_pct_total, $logical, $result.private_ws_mb_avg, $result.private_ws_mb_max, `
    $result.video_decode_pct_avg, $result.video_decode_pct_max, $Seconds, (Resolve-Path $outFile), `
    $result.video_processing_pct_avg, $result.video_processing_pct_max)
exit 0
