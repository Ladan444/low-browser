# Run in a separate PowerShell 7 process on Windows x64.
param([ValidateRange(1,5)][int]$Repeats=5,[ValidateRange(10,120)][int]$Seconds=60,
      [string]$Output='target/energy-results.csv')
$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot/.."
if(Test-Path $Output){throw 'Use a fresh output file.'}
$build=cargo test --release --locked --no-run --message-format=json
if ($LASTEXITCODE){throw 'Release harness build failed.'}
$exe=($build | ConvertFrom-Json | Where-Object { $_.profile.test -and $_.target.name -eq 'low-browser' -and $_.executable }).executable
if (!$exe){throw 'Missing test executable.'}
$modes='normal','adaptive','potato'
$env:LOW_AUTO='1'
$env:LOW_SECONDS="$Seconds"
foreach($repeat in 1..$Repeats){
  foreach($n in 1,5,20){
    $env:LOW_COUNT="$n"
    foreach($offset in 0,1,2){
      $env:LOW_MODE=$modes[($offset+$repeat-1)%3]
      $line=& $exe --ignored --nocapture measure_energy
      if($LASTEXITCODE){throw "Trial failed: $line"}
      $data=($line | Where-Object { $_.StartsWith('RESULT ') }).Substring(7) | ConvertFrom-Json
      $data | Add-Member -NotePropertyName repeat -NotePropertyValue $repeat
      $data | Export-Csv $Output -NoTypeInformation -Append
      Write-Output "$repeat / $n / $($data.mode) / $($data.mib) MiB / $($data.discarded) discarded"
    }
  }
}
