<#
.SYNOPSIS
Baut die Programmdatei zum Weitergeben und daraus den Installer. Mit -Veroeffentlichen entsteht daraus ein Release auf GitHub.
.DESCRIPTION
Die Version steht in Cargo.toml. Braucht Inno Setup 6 (winget install JRSoftware.InnoSetup --scope user). Das Ergebnis liegt in out\release.
.EXAMPLE
.\release.ps1 -Veroeffentlichen -Neues out\neues.md
#>
[CmdletBinding()]
param(
    [switch]$Veroeffentlichen,
    # Markdown-Datei mit dem Text zum Release.
    [string]$Neues
)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$target = Join-Path $root 'target\verteilt'
$output = Join-Path $root 'out\release'
$program = Join-Path $target 'release\glimmertone.exe'
$setup = Join-Path $output 'Glimmertone-Setup.exe'

function Assert-Success([string]$Step) {
    if ($LASTEXITCODE -ne 0) { throw "$Step ist fehlgeschlagen." }
}

$version = [regex]::Match((Get-Content -LiteralPath "$root\Cargo.toml" -Raw), '(?m)^version = "(.+)"').Groups[1].Value
$compiler = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $compiler) { throw 'Inno Setup 6 fehlt: winget install JRSoftware.InnoSetup --scope user' }
if ($Veroeffentlichen) {
    if (-not $Neues) { throw 'Es fehlt -Neues mit dem Text zum Release.' }
    if (git -C $root status --porcelain) { throw 'Es gibt Änderungen, die noch nicht committet sind.' }
    git -C $root fetch --quiet origin main
    if ((git -C $root rev-parse HEAD) -ne (git -C $root rev-parse origin/main)) { throw 'main ist noch nicht hochgeladen.' }
}

New-Item -ItemType Directory -Force $output | Out-Null
# Ordner dieses PCs gehören nicht in die Programmdatei.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$flags = "'--remap-path-prefix=$cargo=cargo', '--remap-path-prefix=$root=glimmertone'"
cargo build --release --locked --manifest-path "$root\Cargo.toml" -p gt-app --target-dir $target `
    --config "target.x86_64-pc-windows-msvc.rustflags=[$flags]"
Assert-Success 'Der Bau'
$content = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($program))
foreach ($unwanted in $env:USERPROFILE, $root, 'VCRUNTIME140') {
    if ($content.Contains($unwanted, [StringComparison]::OrdinalIgnoreCase)) { throw "In der Programmdatei steht $unwanted." }
}

& "$root\lizenzen.ps1" -Ziel "$output\Lizenzen.txt"
Copy-Item -LiteralPath "$(rustc --print sysroot)\share\doc\rust\COPYRIGHT-library.html" "$output\Lizenzen-Rust.html" -Force
& $compiler /Qp "/DVersion=$version" "/DProgramm=$program" "/DBeilagen=$output" "/O$output" "$root\installer\glimmertone.iss"
Assert-Success 'Der Installer'
$size = (Get-Item -LiteralPath $setup).Length / 1MB
Write-Output ('Glimmertone {0}: {1} ({2:n1} MB)' -f $version, $setup, $size)

if ($Veroeffentlichen) {
    gh release create "v$version" $setup --repo Danizzel/Glimmertone --title "Glimmertone $version" --notes-file $Neues
    Assert-Success 'Das Release'
}
