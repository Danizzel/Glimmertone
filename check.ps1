<#
.SYNOPSIS
Prüft das ganze Projekt: Formatierung, clippy, Tests und dieses Skript selbst.
.DESCRIPTION
Die Teile laufen gleichzeitig. clippy nutzt einen eigenen Zielordner, damit es die Tests nicht blockiert.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot

$steps = [ordered]@{
    'Formatierung' = { cargo fmt --all --check }
    'clippy'       = { cargo clippy --workspace --all-targets --quiet --target-dir target/clippy -- -D warnings }
    'Tests'        = {
        # Einmal bauen, dann alle Testprogramme nebeneinander statt nacheinander. Vier zugleich lassen genug Luft für
        # Tests, die Zeiten messen.
        $built = cargo test --workspace --no-run --quiet --message-format=json
        if ($LASTEXITCODE -ne 0) {
            $built | ForEach-Object { ($_ | ConvertFrom-Json).message.rendered }
            return
        }
        $programs = $built | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.executable -and $_.profile.test }
        $runs = $programs | ForEach-Object -ThrottleLimit 4 -Parallel {
            Set-Location -LiteralPath (Split-Path $_.manifest_path)
            $text = & $_.executable --quiet 2>&1 | Out-String
            [pscustomobject]@{ Name = $_.target.name; Code = $LASTEXITCODE; Text = $text }
        }
        $passed = ($runs.Text | Select-String -Pattern '(\d+) passed' -AllMatches).Matches |
            Measure-Object -Sum { [int]$_.Groups[1].Value }
        "$($passed.Sum) Tests in $(@($programs).Count) Programmen"
        $broken = @($runs | Where-Object Code -NE 0)
        $broken | ForEach-Object { "== $($_.Name)"; $_.Text }
        $global:LASTEXITCODE = [int]($broken.Count -gt 0 -or -not $programs)
    }
    'Skripte'      = {
        $found = Get-ChildItem -Path . -Filter *.ps1 | ForEach-Object { Invoke-ScriptAnalyzer -Path $_.FullName }
        $found | Format-Table -AutoSize | Out-String
        $global:LASTEXITCODE = [int]([bool]$found)
    }
}

$jobs = foreach ($name in $steps.Keys) {
    $body = $steps[$name].ToString()
    Start-Job -Name $name -ScriptBlock {
        Set-Location -LiteralPath $using:root
        $watch = [Diagnostics.Stopwatch]::StartNew()
        $text = & ([scriptblock]::Create($using:body)) 2>&1 | Out-String
        [pscustomobject]@{ Code = $LASTEXITCODE; Text = $text; Seconds = $watch.Elapsed.TotalSeconds }
    }
}

$failed = 0
foreach ($job in $jobs) {
    $result = $job | Wait-Job | Receive-Job -ErrorAction Continue
    $ok = $result -and $result.Code -eq 0
    if (-not $ok) { $failed++ }
    $state = if ($ok) { 'ok    ' } else { 'FEHLER' }
    Write-Output ('{0} {1} ({2:n1} s)' -f $state, $job.Name, $result.Seconds)
    if (-not $ok -or $job.Name -eq 'Tests') { Write-Output $result.Text.TrimEnd() }
}
$jobs | Remove-Job -Force
exit $failed
