# Install media-sorterr from GitHub releases on Windows.
#
#   irm https://raw.githubusercontent.com/basraven/media-sorterr/main/install.ps1 | iex
#
# Environment:
#   $env:MEDIA_SORTER_VERSION = "0.1.3"   # optional pin
#   $env:MEDIA_SORTER_INSTALL_DIR = "..." # optional destination
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repo = 'basraven/media-sorterr'
$Bin = 'media-sorterr'
$Version = $env:MEDIA_SORTER_VERSION
$InstallDir = $env:MEDIA_SORTER_INSTALL_DIR
if (-not $InstallDir) { $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\$Bin" }

if (-not $Version) {
  $Latest = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ 'User-Agent' = 'media-sorterr-installer' }
  $Version = $Latest.tag_name
}
$Version = $Version.TrimStart('v')
$Asset = "$Bin-$Version-x86_64-pc-windows-msvc.zip"
$Base = "https://github.com/$Repo/releases/download/v$Version"
$Temp = Join-Path $env:TEMP ("media-sorterr-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $Temp | Out-Null

try {
  Write-Host "Downloading $Bin $Version..."
  $Zip = Join-Path $Temp $Asset
  Invoke-WebRequest -UseBasicParsing -Uri "$Base/$Asset" -OutFile $Zip
  $Sums = Join-Path $Temp 'SHA256SUMS'
  Invoke-WebRequest -UseBasicParsing -Uri "$Base/SHA256SUMS" -OutFile $Sums

  $Line = Get-Content $Sums | Where-Object { $_ -match [regex]::Escape($Asset) } | Select-Object -First 1
  if (-not $Line) { throw "checksum for $Asset not found" }
  $Expected = ($Line -split '\s+')[0].ToUpperInvariant()
  $Actual = (Get-FileHash -Algorithm SHA256 -Path $Zip).Hash.ToUpperInvariant()
  if ($Expected -ne $Actual) { throw "checksum mismatch for $Asset" }

  $Extract = Join-Path $Temp 'extract'
  Expand-Archive -Path $Zip -DestinationPath $Extract -Force
  $Exe = Get-ChildItem -Path $Extract -Recurse -Filter "$Bin.exe" | Select-Object -First 1
  if (-not $Exe) { throw "binary not found in $Asset" }

  New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
  Copy-Item $Exe.FullName (Join-Path $InstallDir "$Bin.exe") -Force

  Unblock-File -Path (Join-Path $InstallDir "$Bin.exe") -ErrorAction SilentlyContinue

  $UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
  $Entries = @()
  if ($UserPath) { $Entries = $UserPath -split ';' | Where-Object { $_ } }
  if (-not ($Entries | Where-Object { $_ -ieq $InstallDir })) {
    $NewPath = if ($UserPath) { "$UserPath;$InstallDir" } else { $InstallDir }
    [Environment]::SetEnvironmentVariable('Path', $NewPath, 'User')
    Write-Host "Added $InstallDir to your user PATH. Open a new terminal to use it."
  }
  if (-not (($env:Path -split ';') | Where-Object { $_ -ieq $InstallDir })) {
    $env:Path = "$env:Path;$InstallDir"
  }

  Write-Host "`nInstalled $Bin $Version to $InstallDir\$Bin.exe"
  Write-Host "To uninstall: irm https://raw.githubusercontent.com/basraven/media-sorterr/main/uninstall.ps1 | iex"
  & (Join-Path $InstallDir "$Bin.exe") --version
} finally {
  Remove-Item -Recurse -Force $Temp -ErrorAction SilentlyContinue
}
