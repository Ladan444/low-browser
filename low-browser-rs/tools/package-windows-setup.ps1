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
# ISCC's PE product version may be 0.0.0.0. Verify provenance first, then
# query the engine with a no-output compile; /? in 6.7.4 only shows major v6.
$hash = (Get-FileHash -LiteralPath $compilerPath -Algorithm SHA256).Hash
$ciProvisioned = $env:GITHUB_ACTIONS -eq 'true' -and $env:RUNNER_ENVIRONMENT -eq 'github-hosted' -and
    $env:LOW_ISCC -and $compilerPath -ieq $env:LOW_ISCC -and
    $env:LOW_ISCC_SHA256 -match '^[A-Fa-f0-9]{64}$' -and $hash -ieq $env:LOW_ISCC_SHA256
if (!$ciProvisioned) {
    $signature = Get-AuthenticodeSignature -LiteralPath $compilerPath
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(?i)(?:^|,\s*)CN=Pyrsys B\.V\.(?:,|$)') {
        throw 'Compiler provenance is not the pinned CI installation or a valid official Pyrsys B.V. signed ISCC.'
    }
}
$probeDir = [IO.Path]::GetFullPath((Join-Path ([IO.Path]::GetTempPath()) ('low-iscc-probe-' + [Guid]::NewGuid().ToString('N'))))
New-Item -ItemType Directory -Path $probeDir | Out-Null
$probe = Join-Path $probeDir 'version.iss'
try {
    @'
[Setup]
AppName=LOW Compiler Version Probe
AppVersion=1.0
DefaultDirName={localappdata}\LOW Compiler Version Probe
PrivilegesRequired=lowest
Output=no
OutputDir=.
OutputBaseFilename=low-compiler-version-probe-unused
Uninstallable=no
'@ | Set-Content -LiteralPath $probe -Encoding ascii
    $probeOutput = @(& $compilerPath '/O-' $probe 2>&1 | ForEach-Object { $_.ToString() })
    $probeExit = $LASTEXITCODE
    # Tagged ISCC.dpr emits "Compiler engine version: " + Ver.Title + Ver.Version.
    # Require exactly one version line, an exact pinned numeric version, and success.
    $versionLines = @($probeOutput | Where-Object { $_ -match '^Compiler engine version:' })
    if ($probeExit -ne 0 -or $versionLines.Count -ne 1 -or $versionLines[0] -notmatch '^Compiler engine version: Inno Setup(?: 6)? 6\.7\.4(?:\.0)?\s*$') {
        throw 'Expected exact Inno Setup engine 6.7.4 from successful no-output probe.'
    }
    # Inno 6.7.4 initializes OutputDir even with Output=no (tagged source:
    # Compiler.SetupCompiler.pas, default OutputDir='Output', MkDirs at 8381).
    # OutputDir=. resolves to this already-created unique probe directory.
    # Keep /O- and require exactly our input; do not allow generated artifacts.
    $entries = @([IO.Directory]::EnumerateFileSystemEntries($probeDir))
    if ($entries.Count -ne 1 -or $entries[0] -ine $probe -or ![IO.File]::Exists($probe)) {
        # Only sanitized basenames of this synthetic probe directory, not arbitrary paths.
        $entryNames = @($entries | ForEach-Object { [IO.Path]::GetFileName($_) -replace '[^A-Za-z0-9._-]', '?' })
        throw "Unexpected output from no-output compiler probe: $($entryNames -join ', ')."
    }
    Write-Host 'Pinned Inno Setup compiler engine 6.7.4 verified.'
} finally {
    # PowerShell provider Remove-Item can throw in a noninteractive hosted runner.
    # Delete only the one known input and then the unique *empty* probe directory.
    # Do not recurse, follow junctions, erase unknown compiler outputs, or mask
    # the original compiler-verification failure with a cleanup exception.
    try {
        if ([IO.Directory]::Exists($probeDir)) {
            $reparse = [IO.FileAttributes]::ReparsePoint
            $dirAttributes = [IO.File]::GetAttributes($probeDir)
            if (($dirAttributes -band $reparse) -eq 0) {
                if ([IO.File]::Exists($probe) -and ([IO.File]::GetAttributes($probe) -band $reparse) -eq 0) {
                    [IO.File]::Delete($probe)
                }
                if (@([IO.Directory]::EnumerateFileSystemEntries($probeDir)).Count -eq 0) {
                    [IO.Directory]::Delete($probeDir, $false)
                } else { Write-Warning 'Probe directory not empty; retained for inspection.' }
            } else { Write-Warning 'Probe directory is a reparse point; retained for inspection.' }
        }
    } catch { Write-Warning 'Could not clean the unique compiler probe directory; retained for inspection.' }
}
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
