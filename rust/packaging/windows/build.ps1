# Baut den Windows-Installer der Rust-Fassung und latest.yml (wie electron-builder), damit
# electron-updater (Electron-Fassung) und der Updater der Rust-Fassung ihn finden.
#
# Aufruf aus rust\:  pwsh packaging\windows\build.ps1 [-OutDir target\dist]
# Benötigt: cargo, makensis (NSIS 3, auf den GitHub-Windows-Runnern vorinstalliert).
param([string]$OutDir = "target\dist", [switch]$SkipBuild)
$ErrorActionPreference = 'Stop'

$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$rust = Resolve-Path (Join-Path $here '..\..')
$version = (Select-String -Path (Join-Path $rust 'Cargo.toml') -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
New-Item -ItemType Directory -Force -Path (Join-Path $rust $OutDir) | Out-Null
$out = Resolve-Path (Join-Path $rust $OutDir)

if (-not $SkipBuild) {
  Push-Location $rust
  cargo build --release --locked -p project-notes
  if ($LASTEXITCODE -ne 0) { throw 'cargo build fehlgeschlagen' }
  Pop-Location
}
$bin = Join-Path $rust 'target\release\project-notes.exe'

$makensis = (Get-Command makensis -ErrorAction SilentlyContinue).Source
if (-not $makensis) { $makensis = "${env:ProgramFiles(x86)}\NSIS\makensis.exe" }
Push-Location $here
& $makensis -V2 "-DVERSION=$version" "-DBIN=$bin" "-DOUTDIR=$out" "-DLICENSE_FILE=$(Resolve-Path (Join-Path $rust '..\LICENSE'))" installer.nsi
if ($LASTEXITCODE -ne 0) { throw 'makensis fehlgeschlagen' }
Pop-Location

$setupName = "Project-Notes-Setup-$version.exe"
$setup = Join-Path $out $setupName
$bytes = [IO.File]::ReadAllBytes($setup)
$sha = [Convert]::ToBase64String([Security.Cryptography.SHA512]::Create().ComputeHash($bytes))
$date = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ss.fffZ")
@"
version: $version
files:
  - url: $setupName
    sha512: $sha
    size: $($bytes.Length)
path: $setupName
sha512: $sha
releaseDate: '$date'
"@ | Set-Content -Encoding utf8NoBOM (Join-Path $out 'latest.yml')
Copy-Item $setup (Join-Path $out 'Project-Notes-Setup.exe')
Write-Host "Installer: $setup"
