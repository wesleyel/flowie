# Run only on a clean Windows CI runner; no package submission or publication.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (!$env:RUNNER_TEMP -or !$env:VERSION -or !$env:CHANNEL) { throw 'RUNNER_TEMP, VERSION and CHANNEL are required' }
$distribution = Join-Path $PSScriptRoot 'distribution.py'
$report = Join-Path $env:RUNNER_TEMP 'distribution/report.json'
python -B $distribution context $report --version $env:VERSION --channel $env:CHANNEL
$downloads = Join-Path $env:RUNNER_TEMP 'downloads'
New-Item -ItemType Directory $downloads | Out-Null
$setupName = "Flowie-$env:VERSION-windows-x64-setup.exe"
$zipName = "Flowie-$env:VERSION-windows-x64.zip"
gh release download "v$env:VERSION" --repo wesleyel/flowie --dir $downloads --pattern $setupName --pattern $zipName
foreach ($name in @($setupName, $zipName)) {
  python -B $distribution verify-file $report (Join-Path $downloads $name)
}
$setup = Join-Path $downloads $setupName
$installed = Join-Path $env:RUNNER_TEMP 'flowie-installed'
$registry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{69D14BEE-EAFF-4FE4-B125-071922C2D90F}_is1'
if (Test-Path $registry) { throw 'Flowie was unexpectedly preinstalled on the clean runner' }
if ($env:CHANNEL -eq 'stable') {
  $manifest = Join-Path $env:RUNNER_TEMP "distribution/winget/manifests/f/Flowie/Flowie/$env:VERSION"
  winget validate --manifest $manifest
  # Exercise the true local-manifest path, not a submission to Microsoft's repository.
  winget settings --enable LocalManifestFiles
  winget install --manifest $manifest --silent --disable-interactivity --location $installed --accept-source-agreements
} else {
  $dirArg = '/DIR="' + $installed + '"'
  $proc = Start-Process -FilePath $setup -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART',$dirArg) -Wait -PassThru
  if ($proc.ExitCode -ne 0) { throw "RC installer returned $($proc.ExitCode)" }
}
$exe = Join-Path $installed 'Flowie.exe'
$uninstall = Join-Path $installed 'unins000.exe'
try {
  if (!(Test-Path $exe) -or !(Test-Path $uninstall)) { throw 'Missing installed Flowie or uninstaller' }
  if ((Get-ItemProperty $registry).DisplayVersion -ne $env:VERSION) { throw 'Incorrect Add/Remove Programs version' }
  python -B $distribution smoke $exe
  if ($env:CHANNEL -eq 'stable') {
    winget uninstall --manifest $manifest --silent --disable-interactivity --accept-source-agreements
    $deadline = (Get-Date).AddSeconds(30)
    while ((Test-Path $exe) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
    if ((Test-Path $exe) -or (Test-Path $registry)) { throw 'WinGet did not uninstall the installed package' }
  }
} finally {
  if ((Test-Path $exe) -and (Test-Path $uninstall)) {
    $proc = Start-Process -FilePath $uninstall -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART') -Wait -PassThru
    if ($proc.ExitCode -ne 0) { throw "Uninstaller returned $($proc.ExitCode)" }
  }
}
$deadline = (Get-Date).AddSeconds(30)
while ((Test-Path $exe) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
if ((Test-Path $exe) -or (Test-Path $registry)) { throw 'Flowie was not fully uninstalled' }

# The portable archive is also the staged Scoop payload. It is not suitable
# for submission until a version supporting the marker ships and passes Scoop itself.
$portable = Join-Path $env:RUNNER_TEMP 'flowie-portable'
Expand-Archive -Path (Join-Path $downloads $zipName) -DestinationPath $portable
$exe = Join-Path $portable 'Flowie/Flowie.exe'
if ($env:CHANNEL -eq 'stable') {
  $scoop = Get-Content (Join-Path $env:RUNNER_TEMP 'distribution/staged/scoop/flowie.json') -Raw | ConvertFrom-Json
  if ($scoop.extract_dir -ne 'Flowie' -or $scoop.architecture.'64bit'.hash -ne (Get-FileHash (Join-Path $downloads $zipName)).Hash.ToLowerInvariant()) {
    throw 'Staged Scoop manifest does not describe the real ZIP'
  }
  New-Item -ItemType File -Path (Join-Path $portable 'Flowie/flowie.package-managed') | Out-Null
}
python -B $distribution smoke $exe
Remove-Item -LiteralPath $portable -Recurse -Force
