# Check GUI subsystem and CLI behavior without opening a browser window.
param(
    [Parameter(Mandatory)][string]$Binary,
    [Parameter(Mandatory)][string]$Version
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Windows and PowerShell 7 required.' }
$binaryPath = (Resolve-Path -LiteralPath $Binary).Path
$bytes = [IO.File]::ReadAllBytes($binaryPath)
if ($bytes.Length -lt 256 -or [BitConverter]::ToUInt16($bytes, 0) -ne 0x5a4d) {
    throw 'Invalid DOS header.'
}
$pe = [BitConverter]::ToInt32($bytes, 0x3c)
if ($pe -lt 0 -or $pe -gt ($bytes.Length - 94) -or [BitConverter]::ToUInt32($bytes, $pe) -ne 0x00004550) {
    throw 'Invalid PE header.'
}
$optional = $pe + 24
$magic = [BitConverter]::ToUInt16($bytes, $optional)
if ($magic -notin @(0x10b, 0x20b) -or [BitConverter]::ToUInt16($bytes, $optional + 68) -ne 2) {
    throw 'Expected IMAGE_SUBSYSTEM_WINDOWS_GUI (2).'
}

# GUI executables are launched asynchronously by PowerShell when called
# without a pipeline. Use an explicit pipeline to wait and capture output.
$versionText = (& $binaryPath --version | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or $versionText -ne "low-browser $Version") {
    throw "Pipeline version/exit-code check failed: $versionText."
}

# Check redirected stdout/stderr independently and wait for the real exit code.
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("low-cli-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    function Test-Cli([string]$Argument, [int]$ExitCode, [string]$ExpectedOut, [string]$ExpectedErr) {
        $stdout = Join-Path $tmp 'stdout.txt'
        $stderr = Join-Path $tmp 'stderr.txt'
        $process = Start-Process -FilePath $binaryPath -ArgumentList $Argument -NoNewWindow -Wait -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
        $output = [IO.File]::ReadAllText($stdout)
        $errors = [IO.File]::ReadAllText($stderr)
        if ($process.ExitCode -ne $ExitCode) { throw "Unexpected exit code for $Argument." }
        if ($ExpectedOut) {
            if (!$output.Contains($ExpectedOut)) { throw "Missing stdout for $Argument." }
        } elseif ($output.Trim()) { throw "Unexpected stdout for $Argument." }
        if ($ExpectedErr) {
            if (!$errors.Contains($ExpectedErr)) { throw "Missing stderr for $Argument." }
        } elseif ($errors.Trim()) { throw "Unexpected stderr for $Argument." }
    }
    Test-Cli '--version' 0 "low-browser $Version" ''
    Test-Cli '--help' 0 '--print-energy-preview' ''
    Test-Cli '--print-energy-preview' 0 'LOW Adaptive Energy Power' ''
    Test-Cli '--low-invalid-test' 2 '' '--low-invalid-test'
} finally {
    # The unique temporary directory contains only our two test streams.
    Remove-Item -LiteralPath (Join-Path $tmp 'stdout.txt') -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath (Join-Path $tmp 'stderr.txt') -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $tmp -ErrorAction SilentlyContinue
}
Write-Output 'Windows GUI subsystem and CLI streams/exit codes verified.'
