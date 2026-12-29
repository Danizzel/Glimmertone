<#
.SYNOPSIS
Dauertest: bedient Glimmertone im Zeitraffer und misst dabei Speicher, Handles, Threads, CPU und GPU.
.DESCRIPTION
Der eigene Testplayer spielt ein erzeugtes Stück auf dem virtuellen Kabel, zu hören ist nichts. Braucht vorher
"cargo build --release". Endet mit 1, wenn etwas dauerhaft wächst oder das Programm abstürzt.
#>
[CmdletBinding()]
param(
    # Kürzer pendelt sich der Speicher im ersten Drittel nicht ein, dann sagt der Vergleich nichts.
    [ValidateRange(10, 600)]
    [double]$Minuten = 10,
    [string]$Geraet = 'CABLE Input'
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$programs = Join-Path $PSScriptRoot 'target\release'
$log = New-TemporaryFile
$seconds = [int](60 * $Minuten)

$playerArguments = @('--geraet', "`"$Geraet`"", '--signal', 'elektronisch', '--pegel', '-20', '--sekunden', '30')
$playerArguments += @('--durchgaenge', [string][math]::Ceiling($seconds / 30 + 2))
$player = Start-Process "$programs\testplayer.exe" $playerArguments -PassThru -WindowStyle Hidden
$invariant = [cultureinfo]::InvariantCulture
$appArguments = @('--dauertest', $Minuten.ToString($invariant), '--geraet', "`"$Geraet`"")
$app = Start-Process "$programs\glimmertone.exe" $appArguments -PassThru -RedirectStandardOutput $log
$null = $app.Handle

$samples = [System.Collections.Generic.List[object]]::new()
$watch = [Diagnostics.Stopwatch]::StartNew()
$lastCpu = [timespan]::Zero
$lastTime = 0.0
try {
    while (-not $app.WaitForExit(2000)) {
        $app.Refresh()
        if ($app.HasExited) { break }
        $now = $watch.Elapsed.TotalSeconds
        $filter = "Name LIKE 'pid_$($app.Id)_%'"
        $memory = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Filter $filter
        $engines = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter $filter |
            Where-Object Name -Like '*engtype_3D'
        $cpu = $app.TotalProcessorTime
        $samples.Add([pscustomobject]@{
                Sekunde    = [int]$now
                SpeicherMB = [math]::Round($app.PrivateMemorySize64 / 1MB, 1)
                GrafikMB   = [math]::Round(($memory | Measure-Object LocalUsage -Sum).Sum / 1MB, 1)
                Handles    = $app.HandleCount
                Threads    = $app.Threads.Count
                CpuProzent = [math]::Round(100 * ($cpu - $lastCpu).TotalSeconds / ($now - $lastTime), 1)
                GpuProzent = ($engines | Measure-Object UtilizationPercentage -Sum).Sum
            })
        $lastCpu = $cpu
        $lastTime = $now
    }
}
finally {
    # Nur beenden, was dieses Skript gestartet hat.
    foreach ($process in $app, $player) {
        if (-not $process.HasExited) { $process.Kill() }
    }
}

# Bei der letzten Messung räumt das Programm schon auf, ihre kleinen Werte verdeckten jeden Anstieg.
$samples.RemoveAt($samples.Count - 1)
$every = [math]::Max(1, [int]($samples.Count / 15))
$samples | Where-Object { $samples.IndexOf($_) % $every -eq 0 } | Format-Table -AutoSize | Out-String | Write-Output
Get-Content $log -Encoding utf8
Remove-Item $log

# Die Grafikbibliothek holt Speicher in Blöcken. Ob gerade einer mehr da ist, hängt an Fenstergröße und Ansicht.
$block = 64

# Das erste Drittel ist Anlauf, nur dort wechselt die Szene auf den Desktop und zurück. Verglichen werden die kleinsten
# Werte des zweiten und dritten Drittels: Ein Leck hebt auch sie an, die wechselnde Fenstergröße dagegen nicht.
$third = [int][math]::Floor($samples.Count / 3)
$failed = $app.ExitCode -ne 0
Write-Output "Endcode $($app.ExitCode)"
foreach ($limit in @(@('SpeicherMB', 8), @('GrafikMB', 25), @('Handles', 15), @('Threads', 2))) {
    $name, $allowed = $limit
    $middle = ($samples[$third..(2 * $third - 1)].$name | Measure-Object -Minimum).Minimum
    $end = ($samples[(2 * $third)..($samples.Count - 1)].$name | Measure-Object -Minimum).Minimum
    $more = $end - $middle
    if ($name -like '*MB' -and $more -ge $block - $allowed) { $more = [math]::Max(0, $more - $block) }
    $grown = $more -gt $allowed
    $failed = $failed -or $grown
    $verdict = if ($grown) { 'WÄCHST' } else { 'ok' }
    Write-Output ('{0,-11} Mitte {1,8:n1}  Ende {2,8:n1}  {3}' -f $name, $middle, $end, $verdict)
}
exit [int]$failed
