# Installs the Windows app for this user, checks what a person and Windows would see,
# and removes it (ADR-0057). Run in CI on a throwaway machine, never on your own.
param([Parameter(Mandatory)][string]$Program)
$ErrorActionPreference = 'Stop'

function Check($ok, $what) {
  if (-not $ok) { throw "windows-install-test: $what" }
  Write-Host "ok: $what"
}

# Not `Start-Process -Wait`: that also waits for what the program starts, and installing
# starts the app, which stays running (G-662).
function Invoke-Setup($path, $argument) {
  $p = Start-Process -FilePath $path -ArgumentList $argument -PassThru
  $null = $p.Handle # without this the exit code is not kept
  if (-not $p.WaitForExit(120000)) { throw "windows-install-test: $argument did not end in two minutes" }
  $p.ExitCode
}

$build = $env:KIBIINA_BUILD_NUMBER
$work = Join-Path ([IO.Path]::GetTempPath()) "kibiina-install-test"
New-Item -ItemType Directory -Force -Path $work | Out-Null
# Records go to a folder of the test, to see that removing the app leaves them.
$env:KIBIINA_APP_DIR = Join-Path $work "records"
$setup = Join-Path $work "Kibiina-setup.exe"
Copy-Item $Program $setup

$said = & $setup --self-check | Out-String
Check ($said.Trim() -eq "kibiina-app self-check ok build=$build") "the build checks itself"

$folder = Join-Path $env:LOCALAPPDATA "Programs\Kibiina"
$installed = Join-Path $folder "kibiina-app.exe"
Check ((Invoke-Setup $setup "--install") -eq 0) "install ends well"
Check (Test-Path $installed) "the program is in place"

$lnk = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Kibiina.lnk"
Check (Test-Path $lnk) "there is a Start Menu entry"
$target = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk).TargetPath
Check ($target -eq $installed) "Windows reads the shortcut as the program ($target)"

$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\org.kibiina.app"
$listed = Get-ItemProperty $key
Check ($listed.DisplayVersion -eq $build) "Windows lists it with its build"

Start-Sleep -Seconds 3
Check ([bool](Get-Process -Name kibiina-app -ErrorAction SilentlyContinue)) "the installed app runs"

Check ((Invoke-Setup $installed "--uninstall") -eq 0) "uninstall ends well"
for ($i = 0; $i -lt 30 -and (Test-Path $folder); $i++) { Start-Sleep -Seconds 1 }
Check (-not (Test-Path $folder)) "the program is gone"
Check (-not (Test-Path $lnk)) "the Start Menu entry is gone"
Check (-not (Test-Path $key)) "Windows no longer lists it"
Check (Test-Path $env:KIBIINA_APP_DIR) "the records stay"
Write-Host "windows-install-test: passed"
