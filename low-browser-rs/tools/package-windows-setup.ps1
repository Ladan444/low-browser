# Local candidate only; the verified compiler must already be present.
param(
    [Parameter(Mandatory)][string]$Compiler,
    [string]$Binary = "$PSScriptRoot/../target/release/low-browser.exe",
    [string]$Icon,
    [string]$OutputDirectory = "$PSScriptRoot/../target/setup-candidate"
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') {
    throw 'Windows x64 and PowerShell 7 required.'
}
$compilerPath = (Resolve-Path -LiteralPath $Compiler).Path
if ([IO.Path]::GetFileName($compilerPath) -ine 'ISCC.exe') { throw 'Expected an existing Inno Setup ISCC.exe.' }
$compilerVersion = (Get-Item -LiteralPath $compilerPath).VersionInfo.ProductVersion
if ($compilerVersion -notmatch '^6\.7\.4(?:\.0)?$') { throw "Expected pinned Inno Setup 6.7.4, observed $compilerVersion." }
$binaryPath = (Resolve-Path -LiteralPath $Binary).Path
Push-Location "$PSScriptRoot/.."
try {
    $metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cargo metadata failed.' }
    $version = $metadata.packages[0].version
    if ($version -notmatch '^\d{1,5}\.\d{1,5}\.\d{1,5}$' -or ($version.Split('.') | Where-Object { [int]$_ -gt 65535 })) { throw 'Expected stable numeric Cargo version fitting PE fields.' }
} finally { Pop-Location }
& "$PSScriptRoot/verify-windows-cli.ps1" -Binary $binaryPath -Version $version
$bytes = [IO.File]::ReadAllBytes($binaryPath)
$pe = [BitConverter]::ToInt32($bytes, 0x3c)
if ([BitConverter]::ToUInt16($bytes, $pe + 4) -ne 0x8664) { throw 'Expected Windows x86_64 payload.' }
$destination = [IO.Path]::GetFullPath($OutputDirectory)
if (Test-Path -LiteralPath $destination) { throw 'Choose a new candidate output directory; no existing artifacts are overwritten.' }
New-Item -ItemType Directory -Path $destination | Out-Null
$payloadHash = (Get-FileHash -LiteralPath $binaryPath -Algorithm SHA256).Hash.ToLowerInvariant()
$arguments = @("/DAppVersion=$version", "/DAppBinary=$binaryPath", "/DAppSHA256=$payloadHash", "/O$destination")
if ($Icon) {
    $iconPath = (Resolve-Path -LiteralPath $Icon).Path
    if ([IO.Path]::GetExtension($iconPath) -ine '.ico') { throw 'Expected an approved ICO file.' }
    $arguments += "/DAppIcon=$iconPath"
}
& $compilerPath @arguments "$PSScriptRoot/installer/low-browser.iss"
if ($LASTEXITCODE) { throw "ISCC failed ($LASTEXITCODE)." }
$setup = Join-Path $destination 'low-browser-setup-windows-x86_64.exe'
if (!(Test-Path -LiteralPath $setup -PathType Leaf)) { throw 'Setup artifact missing.' }
$hash = (Get-FileHash -LiteralPath $setup -Algorithm SHA256).Hash.ToLowerInvariant()
Set-Content -LiteralPath (Join-Path $destination 'SHA256SUMS.txt') -Value "$hash  low-browser-setup-windows-x86_64.exe" -Encoding ascii
Write-Host "Setup candidate verified compiler and payload version: $version; $setup"
