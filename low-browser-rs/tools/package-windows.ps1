# Local release candidate only. Never publishes or modifies an existing profile.
$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot/.."
if(!$IsWindows -or [System.Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64'){throw 'Windows x64 and PowerShell 7 required.'}
$version=(cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json).packages[0].version
if(!$version -or !(Test-Path "../releases/v$version.md")){throw 'Missing release notes.'}
cargo build --release --locked
if($LASTEXITCODE){throw 'Build failed.'}
$dst="target/v$version"
$portable="$dst/portable"
New-Item -ItemType Directory -Force -Path $portable | Out-Null
if(Test-Path "$portable/data"){throw 'Keep test profiles separate. Use a clean staging directory.'}
Copy-Item -LiteralPath 'target/release/low-browser.exe' -Destination "$portable/low-browser.exe"
Copy-Item -LiteralPath 'assets/blocklist.txt' -Destination "$portable/README-blocklist.txt"
Set-Content -LiteralPath "$portable/portable.txt" -Value '1' -Encoding ascii
& "$PSScriptRoot/verify-windows-cli.ps1" -Binary "$portable/low-browser.exe" -Version $version
& "$PSScriptRoot/verify-windows-icon.ps1" -Binary "$portable/low-browser.exe" -ResourcesOnly
$name='low-browser-portable-windows-x86_64.zip'
Compress-Archive -LiteralPath "$portable/low-browser.exe","$portable/portable.txt","$portable/README-blocklist.txt" -DestinationPath "$dst/$name" -Force
$hash=(Get-FileHash -Algorithm SHA256 -LiteralPath "$dst/$name").Hash.ToLowerInvariant()
Set-Content -Encoding ascii -LiteralPath "$dst/SHA256SUMS.txt" -Value "$hash  $name"
cargo test --locked --workspace verify_local_release -- --ignored
if($LASTEXITCODE){throw 'Update compatibility check failed.'}
Get-Content "$dst/SHA256SUMS.txt"
