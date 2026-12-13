# Uninstall media-sorterr from Windows.
#
#   irm https://raw.githubusercontent.com/basraven/media-sorterr/main/uninstall.ps1 | iex
#
# Removes the executable and the user PATH entry added by install.ps1. Your config
# file and state directory are left untouched.
#
# Environment:
#   $env:MEDIA_SORTER_INSTALL_DIR = "..." # destination used during install
$ErrorActionPreference = 'Stop'

$Bin = 'media-sorterr'
$InstallDir = $env:MEDIA_SORTER_INSTALL_DIR
if (-not $InstallDir) {
  $LocalAppData = $env:LOCALAPPDATA
  if (-not $LocalAppData) { $LocalAppData = Join-Path $HOME 'AppData\Local' }
  $InstallDir = Join-Path $LocalAppData "Programs\$Bin"
}
$Exe = Join-Path $InstallDir "$Bin.exe"
$InstallDir = $InstallDir.TrimEnd('\')

# Stop a running instance first; Windows cannot delete a running executable.
Get-Process -Name $Bin -ErrorAction SilentlyContinue | ForEach-Object {
  Write-Host "Stopping $Bin (PID $($_.Id))..."
  Stop-Process -Id $_.Id -Force
}
Start-Sleep -Milliseconds 500

$Removed = $false
if (Test-Path -LiteralPath $Exe) {
  for ($Attempt = 0; $Attempt -lt 5; $Attempt++) {
    try {
      Remove-Item -LiteralPath $Exe -Force
      break
    } catch {
      if ($Attempt -eq 4) {
        throw "could not remove $Exe; close any running $Bin process and try again"
      }
      Start-Sleep -Milliseconds 500
    }
  }
  $Removed = $true
}

if (Test-Path -LiteralPath $InstallDir) {
  $Leftover = Get-ChildItem -LiteralPath $InstallDir -Force | Select-Object -First 1
  if (-not $Leftover) {
    Remove-Item -LiteralPath $InstallDir -Force
    Write-Host "Removed empty directory $InstallDir"
  }
}

$UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($UserPath) {
  $Entries = @($UserPath -split ';' | Where-Object { $_ })
  $Kept = @($Entries | Where-Object { $_.TrimEnd('\') -ine $InstallDir })
  if ($Kept.Count -ne $Entries.Count) {
    [Environment]::SetEnvironmentVariable('Path', ($Kept -join ';'), 'User')
    Write-Host "Removed $InstallDir from your user PATH."
  }
}
if ($env:Path) {
  $env:Path = @($env:Path -split ';' | Where-Object { $_ -and ($_.TrimEnd('\') -ine $InstallDir) }) -join ';'
}

if ($Removed) {
  Write-Host "`nUninstalled $Bin from $InstallDir"
} else {
  Write-Host "`n$Bin is not installed in $InstallDir"
}
Write-Host 'Your config file and state directory were left untouched.'
