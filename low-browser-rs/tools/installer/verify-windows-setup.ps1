# Install/uninstall only on a fresh GitHub-hosted Windows runner with synthetic data.
param(
    [Parameter(Mandatory)][string]$Setup,
    [Parameter(Mandatory)][string]$Binary,
    [Parameter(Mandatory)][string]$Version
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$env:RUNNER_TEMP) {
    throw 'Native installer acceptance is restricted to disposable GitHub-hosted Windows runners.'
}
$setup = (Resolve-Path -LiteralPath $Setup).Path
$binary = (Resolve-Path -LiteralPath $Binary).Path
$hash = (Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash
$registry = 'HKCU:\Software\LOW Browser\Setup'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\LOW-Browser-x64-per-user_is1'
$profile = Join-Path $env:APPDATA 'low-browser'
$desktop = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'LOW Browser.lnk'
$start = Join-Path ([Environment]::GetFolderPath('Programs')) 'LOW Browser\LOW Browser.lnk'
foreach ($path in @($registry,$uninstallKey,$profile,$desktop,$start)) {
    if (Test-Path -LiteralPath $path) { throw 'Runner has existing LOW files/registration; refusing to touch them.' }
}
$root = Join-Path $env:RUNNER_TEMP ('low-setup-verify-' + [Guid]::NewGuid().ToString('N'))
$destination = Join-Path $root 'Installed LOW'
$portable = Join-Path $root 'Portable LOW'
$unowned = Join-Path $root 'Nonempty foreign folder'
New-Item -ItemType Directory -Path $root,$profile,$portable,$unowned | Out-Null
$profileSentinel = Join-Path $profile 'synthetic-profile.txt'
$portableSentinel = Join-Path $portable 'synthetic-portable.txt'
$foreignSentinel = Join-Path $unowned 'keep.txt'
Set-Content -LiteralPath $profileSentinel -Value 'synthetic local profile' -Encoding ascii
Set-Content -LiteralPath $portableSentinel -Value 'synthetic portable profile' -Encoding ascii
Set-Content -LiteralPath $foreignSentinel -Value 'unowned folder' -Encoding ascii
Set-Content -LiteralPath (Join-Path $portable 'portable.txt') -Value '1' -Encoding ascii
Copy-Item -LiteralPath $binary -Destination (Join-Path $portable 'low-browser.exe')
# Representative, valid 0.0.6 state schema v1; synthetic URL and ASCII only.
$portableData = Join-Path $portable 'data'
New-Item -ItemType Directory -Path $portableData | Out-Null
$profileState = Join-Path $profile 'state.json'
$portableState = Join-Path $portableData 'state.json'
$oldState = @'
{"version":1,"settings":{"search":"duckduckgo","homepage":"low://home","block_ads":true,"theme":"dark","ascii_art":{"rows":[" .,:;irsXA25hM#@","@#Mh52AXsri;:,. "]}},"bookmarks":[{"title":"Synthetic profile bookmark","url":"https://fixture.invalid/bookmark"}]}
'@
[IO.File]::WriteAllText($profileState, $oldState, [Text.UTF8Encoding]::new($false))
# Distinct bytes and bookmark ensure a mistaken default/portable copy cannot pass.
[IO.File]::WriteAllText($portableState, $oldState.Replace('"theme":"dark"','"theme":"light"').Replace('Synthetic profile bookmark','Synthetic portable bookmark'), [Text.UTF8Encoding]::new($false))
$sentinels = @($profileSentinel,$portableSentinel,$foreignSentinel,$profileState,$portableState)
$sentinelHashes = @{}
foreach ($path in $sentinels) { $sentinelHashes[$path] = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash }
function Assert-Data {
    foreach ($path in $sentinels) {
        if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $sentinelHashes[$path]) { throw 'Synthetic profile/portable/foreign data changed.' }
    }
    if ((Get-FileHash -LiteralPath (Join-Path $portable 'low-browser.exe') -Algorithm SHA256).Hash -ne $hash) { throw 'Portable executable changed.' }
}
function Start-Setup([string]$Target, [string]$Tasks, [bool]$ExpectSuccess) {
    $args = @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/SP-','/NOCLOSEAPPLICATIONS',"/DIR=`"$Target`"", "/TASKS=`"$Tasks`"")
    $process = Start-Process -FilePath $setup -ArgumentList $args -Wait -PassThru
    if (($process.ExitCode -eq 0) -ne $ExpectSuccess) { throw "Unexpected setup exit code $($process.ExitCode)." }
}
function Assert-Installed([bool]$ShortcutsExpected) {
    $installed = Join-Path $destination 'low-browser.exe'
    if ((Get-FileHash -LiteralPath $installed -Algorithm SHA256).Hash -ne $hash) { throw 'Installed binary differs from staged release binary.' }
    if (Test-Path -LiteralPath (Join-Path $destination 'portable.txt')) { throw 'Installer unexpectedly enabled portable mode.' }
    if ((Get-ItemProperty -LiteralPath $registry).InstallPath -ine $destination) { throw 'Incorrect installation registry location.' }
    if (!(Test-Path -LiteralPath $uninstallKey)) { throw 'Per-user uninstall entry missing.' }
    foreach ($lnk in @($desktop,$start)) {
        if ((Test-Path -LiteralPath $lnk) -ne $ShortcutsExpected) { throw 'Unexpected optional shortcut state.' }
        if ($ShortcutsExpected) {
            $wsh = New-Object -ComObject WScript.Shell
            $shortcut = $wsh.CreateShortcut($lnk)
            if ($shortcut.TargetPath -ine $installed -or $shortcut.WorkingDirectory -ine $destination) { throw 'Incorrect shortcut target.' }
        }
    }
    & "$PSScriptRoot/../verify-windows-cli.ps1" -Binary $installed -Version $Version
    Assert-Data
}
function Remove-TestInstall {
    $uninstaller = Join-Path $destination 'unins000.exe'
    if (!(Test-Path -LiteralPath $uninstaller -PathType Leaf)) { throw 'Uninstaller missing.' }
    $process = Start-Process -FilePath $uninstaller -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART') -Wait -PassThru
    if ($process.ExitCode) { throw "Uninstall failed ($($process.ExitCode))." }
    if (Test-Path -LiteralPath (Join-Path $destination 'low-browser.exe')) { throw 'Installed binary remains.' }
    foreach ($path in @($registry,$uninstallKey,$desktop,$start)) {
        if (Test-Path -LiteralPath $path) { throw 'Installer-owned metadata or shortcut remains.' }
    }
    Assert-Data
}
# Existing portable and unrelated data are forbidden destinations, including subdirectories.
Start-Setup $portable '' $false
Start-Setup (Join-Path $portable 'new subfolder') '' $false
Start-Setup $unowned '' $false
Start-Setup (Join-Path $profile 'new subfolder') '' $false
Assert-Data
Start-Setup $destination '' $true
Assert-Installed $false
# Same-version reinstall proves current path/registry reuse and profile preservation.
Start-Setup $destination 'startmenu,desktopicon' $true
Assert-Installed $true
Start-Setup (Join-Path $root 'Other installed folder') '' $false
Assert-Installed $true
# Browser updater can replace just the binary. An older setup must not clobber it.
$installedBinary = Join-Path $destination 'low-browser.exe'
[IO.File]::AppendAllText($installedBinary, 'synthetic changed executable')
$changedHash = (Get-FileHash -LiteralPath $installedBinary -Algorithm SHA256).Hash
Start-Setup $destination '' $false
if ((Get-FileHash -LiteralPath $installedBinary -Algorithm SHA256).Hash -ne $changedHash) { throw 'Setup overwrote a changed executable.' }
Copy-Item -LiteralPath $binary -Destination $installedBinary -Force
Assert-Installed $true
# An unrelated file in the application folder must survive uninstall.
$appSentinel = Join-Path $destination 'keep-user-file.txt'
Set-Content -LiteralPath $appSentinel -Value 'not installer-owned' -Encoding ascii
Remove-TestInstall
if ((Get-Content -LiteralPath $appSentinel -Raw).Trim() -ne 'not installer-owned') { throw 'Uninstall removed or modified a user-owned file.' }
Write-Host 'PASS: fresh install, optional shortcuts, reinstall, protected path rejection, CLI and per-user uninstall; synthetic 0.0.6 v1 profile/portable state.json and other data preserved byte-for-byte.'
# No recursive deletion of any path, including the test profile; runner is disposable.
