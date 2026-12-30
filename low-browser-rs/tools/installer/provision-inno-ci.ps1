# Only for ephemeral GitHub-hosted CI; never run on a developer/user machine.
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or !$env:RUNNER_TEMP) {
    throw 'This compiler provisioning step is limited to disposable GitHub-hosted Windows runners.'
}
$root = Join-Path $env:RUNNER_TEMP ('low-innosetup-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
$installer = Join-Path $root 'innosetup-6.7.4.exe'
$compilerFolder = Join-Path $root 'compiler'
# The immutable official release's API digest and vendor .issig file-hash agree.
$url = 'https://github.com/jrsoftware/issrc/releases/download/is-6_7_4/innosetup-6.7.4.exe'
$sha256 = 'a549929319f9120716677c685535ca4671e4b937b5fdc87e2585f32d8eb30e8c'
Invoke-WebRequest -Uri $url -OutFile $installer -TimeoutSec 120 -MaximumRedirection 5
if ((Get-Item -LiteralPath $installer).Length -ne 10604576 -or (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash -ine $sha256) {
    throw 'Pinned official compiler checksum or file size mismatch; not executing.'
}
$signature = Get-AuthenticodeSignature -LiteralPath $installer
if ($signature.Status -ne 'Valid') { throw 'Pinned compiler Authenticode validation failed; not executing.' }
$process = Start-Process -FilePath $installer -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/SP-','/CURRENTUSER',"/DIR=`"$compilerFolder`"",'/TASKS=""') -Wait -PassThru
if ($process.ExitCode) { throw "Compiler installation failed ($($process.ExitCode))." }
$compiler = Join-Path $compilerFolder 'ISCC.exe'
if (!(Test-Path -LiteralPath $compiler -PathType Leaf)) { throw 'Pinned ISCC missing after install.' }
$compilerHash = (Get-FileHash -LiteralPath $compiler -Algorithm SHA256).Hash
Add-Content -LiteralPath $env:GITHUB_ENV -Value @("LOW_ISCC=$compiler", "LOW_ISCC_SHA256=$compilerHash") -Encoding utf8
Write-Host 'Pinned official compiler validated and installed on ephemeral runner.'
