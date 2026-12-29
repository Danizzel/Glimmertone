<#
.SYNOPSIS
Sammelt die Lizenztexte aller Bibliotheken, die in der Programmdatei stecken.
.DESCRIPTION
Der Installer legt sie neben das Programm. Gleiche Texte stehen nur einmal da. Bringt eine Bibliothek keinen Text mit, muss sie auch unter
Apache-2.0 stehen, dann gilt dieser Text. Sonst bricht das Skript ab.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string]$Ziel
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Push-Location -LiteralPath $PSScriptRoot
try { $metadata = cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-msvc --locked | ConvertFrom-Json }
finally { Pop-Location }
if (-not $metadata) { throw 'cargo metadata ist fehlgeschlagen.' }

$packages = @{}
$metadata.packages | ForEach-Object { $packages[$_.id] = $_ }
$nodes = @{}
$metadata.resolve.nodes | ForEach-Object { $nodes[$_.id] = $_ }

# Nur was wirklich eingebaut wird, also nichts für Tests oder den Bau.
$used = [Collections.Generic.HashSet[string]]::new()
$open = [Collections.Generic.Queue[string]]::new()
$open.Enqueue(($metadata.packages | Where-Object name -EQ 'gt-app').id)
while ($open.Count) {
    $id = $open.Dequeue()
    if (-not $used.Add($id)) { continue }
    $nodes[$id].deps | Where-Object { $_.dep_kinds.kind -contains $null } | ForEach-Object { $open.Enqueue($_.pkg) }
}

$apache = 'Apache-2.0 (Text wie bei den anderen Bibliotheken)'
$texts = [ordered]@{}
$libraries = $used | ForEach-Object { $packages[$_] } | Where-Object source | Sort-Object name, version
foreach ($library in $libraries) {
    $folder = Split-Path $library.manifest_path
    $files = Get-ChildItem -LiteralPath $folder -Recurse -File |
        Where-Object Name -Match '^(licen[cs]e|copying|copyright|notice|unlicense|ofl|ufl)'
    $found = @($files | ForEach-Object { (Get-Content -LiteralPath $_.FullName -Raw) -replace "`r`n", "`n" } |
            ForEach-Object Trim | Where-Object { $_ })
    if (-not $found) {
        if ($library.license -notmatch 'Apache-2\.0') { throw "$($library.name) bringt keinen Lizenztext mit." }
        $found = @($apache)
    }
    foreach ($text in $found) {
        if (-not $texts.Contains($text)) { $texts[$text] = [Collections.Generic.List[string]]::new() }
        $texts[$text].Add("$($library.name) $($library.version) ($($library.license)), $($library.repository)")
    }
}
$full = $texts.Keys | Where-Object { $_ -match 'Apache License' -and $_ -match 'APPENDIX|END OF TERMS' } | Select-Object -First 1
if (-not $full) { throw 'Der Text von Apache-2.0 fehlt.' }
if ($texts.Contains($apache)) {
    $texts[$full].AddRange($texts[$apache])
    $texts.Remove($apache)
}

$line = '=' * 100
$parts = @("Glimmertone nutzt diese Bibliotheken. Danke an alle, die daran arbeiten.`n")
$parts += foreach ($text in $texts.Keys) {
    "$line`n$(($texts[$text] | Sort-Object -Unique) -join "`n")`n$line`n`n$text`n"
}
$all = ($parts -join "`n") -replace "`n", "`r`n"
[IO.File]::WriteAllText($Ziel, $all, [Text.UTF8Encoding]::new($true))
Write-Output "$(@($libraries).Count) Bibliotheken, $($texts.Count) Texte: $Ziel"
