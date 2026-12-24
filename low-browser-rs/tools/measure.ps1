# Run in a separate PowerShell 7 process on Windows x64.
param(
    [ValidateRange(1,5)][int]$Repeats=5,
    [ValidateRange(3,120)][int]$Seconds=60,
    [string]$Output='target/energy-results.csv',
    [ValidateSet('hidden','visible','minimized')][string]$Display='hidden',
    [ValidateSet('stress','default','cpu','active')][string]$ProfileName='stress',
    [ValidateSet('normal','adaptive','potato')][string[]]$Modes=@('normal','adaptive','potato'),
    [ValidateSet(1,5,20)][int[]]$Counts=@(1,5,20),
    [ValidateSet('secondary','primary')][string]$Monitor='secondary',
    [switch]$StartupProbe,
    [switch]$RestoreCycles,
    [string]$Executable
)
$ErrorActionPreference='Stop'
$previousCulture=[System.Threading.Thread]::CurrentThread.CurrentCulture
$names='LOW_MONITOR','LOW_RESTORE','LOW_AUTO','LOW_SECONDS','LOW_DISPLAY','LOW_PROFILE','LOW_STARTUP','LOW_COUNT','LOW_MODE'
$previous=@{}
foreach($name in $names){$previous[$name]=[Environment]::GetEnvironmentVariable($name)}
# Serial runs keep WebView2 renderer ownership and resource usage comparable.
$lockPath=Join-Path $PSScriptRoot '../target/measure.lock'
[void][IO.Directory]::CreateDirectory((Split-Path $lockPath))
try {
    $guard=[IO.File]::Open($lockPath,'OpenOrCreate','ReadWrite','None')
} catch [IO.IOException] {
    throw "Cannot acquire $lockPath. Run one benchmark at a time."
}
Push-Location "$PSScriptRoot/.."
try {
    [System.Threading.Thread]::CurrentThread.CurrentCulture=[Globalization.CultureInfo]::InvariantCulture
    if(Test-Path $Output){throw 'Use a fresh output file.'}
    if(!$Executable){
        $build=cargo test --release --locked --no-run --message-format=json
        if ($LASTEXITCODE){throw 'Release harness build failed.'}
        $Executable=($build | ConvertFrom-Json | Where-Object { $_.profile.test -and $_.target.name -eq 'low-browser' -and $_.executable }).executable
    }
    if(!$Executable){throw 'Missing test executable.'}
    $hash=(Get-FileHash $Executable).Hash
    if($RestoreCycles -and ($Modes.Count -ne 1 -or $Modes[0] -ne 'normal' -or $Counts -contains 1 -or $StartupProbe)){
        throw 'RestoreCycles requires -Modes normal and 5 or 20 tabs'
    }
    $env:LOW_RESTORE=if($RestoreCycles){'1'}else{'0'}
    $env:LOW_AUTO=if($ProfileName -eq 'default'){'0'}else{'1'}
    $env:LOW_SECONDS="$Seconds"
    $env:LOW_DISPLAY=$Display
    $env:LOW_MONITOR=$Monitor
    $env:LOW_PROFILE=$ProfileName

    # Observe Normal from outside the browser without activating its policy timer.
    function Measure-LowTree([int]$Root) {
        $tree=[Collections.Generic.HashSet[int]]::new()
        [void]$tree.Add($Root)
        $children=Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId
        do {
            $size=$tree.Count
            foreach($child in $children){
                if($tree.Contains($child.ParentProcessId)){[void]$tree.Add($child.ProcessId)}
            }
        } while($tree.Count -gt $size)
        $watch=[Diagnostics.Stopwatch]::StartNew()
        $start=@{}
        foreach($proc in Get-Process -Id ([int[]]$tree) -ErrorAction SilentlyContinue){$start[$proc.Id]=$proc.CPU}
        $gpu=Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -match '^pid_(\d+)_.*engtype_3D$' -and $tree.Contains([int]$Matches[1]) } |
            Measure-Object -Property UtilizationPercentage -Sum
        Start-Sleep -Milliseconds 1000
        $end=Get-Process -Id ([int[]]$tree) -ErrorAction SilentlyContinue
        if($end.Count -ne $tree.Count -or $start.Count -ne $tree.Count){throw 'Unstable process tree'}
        $delta=0
        foreach($proc in $end){$delta+=$proc.CPU-$start[$proc.Id]}
        [pscustomobject]@{
            cpu=100*$delta/$watch.Elapsed.TotalSeconds/[Environment]::ProcessorCount
            mib=($end | Measure-Object PrivateMemorySize64 -Sum).Sum/1MB
            processes=$end.Count
            gpu=if($gpu.Count){$gpu.Sum}
            runtime=($end | Where-Object ProcessName -eq 'msedgewebview2' | Select-Object -First 1).FileVersion
        }
    }
    if($StartupProbe){
        foreach($repeat in 1..$Repeats){
            foreach($offset in 0..1){
                $env:LOW_STARTUP=@('deferred','eager')[($repeat+$offset)%2]
                $line=& $Executable --ignored --nocapture measure_energy
                if($LASTEXITCODE){throw "Startup probe failed: $line"}
                $data=($line | Where-Object { $_.StartsWith('RESULT ') }).Substring(7) | ConvertFrom-Json
                $data | Add-Member -NotePropertyMembers @{repeat=$repeat;build=$hash}
                $data | Export-Csv $Output -NoTypeInformation -Append
            }
        }
        $env:LOW_STARTUP=$null
        return
    }
    $env:LOW_STARTUP=$null
    foreach($repeat in 1..$Repeats){
      foreach($n in $Counts){
        $env:LOW_COUNT="$n"
        foreach($offset in 0..($Modes.Count-1)){
          $env:LOW_MODE=$Modes[($offset+$repeat-1)%$Modes.Count]
          $external=$null
          $line=& $Executable --ignored --nocapture measure_energy | ForEach-Object {
              if($_ -match '^ROOT (\d+)$'){$external=Measure-LowTree ([int]$Matches[1])}
              else {$_}
          }
          if($LASTEXITCODE){throw "Trial failed: $line"}
          $data=($line | Where-Object { $_.StartsWith('RESULT ') }).Substring(7) | ConvertFrom-Json
          if($env:LOW_MODE -eq 'normal' -and $ProfileName -eq 'default' -and !$external){
              throw 'Missing external process sample'
          }
          if($external){
              $data.cpu=$external.cpu
              $data.mib=$external.mib
              $data.processes=$external.processes
          }
          $data | Add-Member -NotePropertyMembers ([ordered]@{repeat=$repeat;build=$hash;gpu3d=$external.gpu;webview=$external.runtime})
          $data | Export-Csv $Output -NoTypeInformation -Append
          Write-Output "$repeat / $n / $($data.mode) / $($data.mib) MiB / $($data.discarded) discarded"
        }
      }
    }
} finally {
    $guard.Dispose()
    Pop-Location
    [System.Threading.Thread]::CurrentThread.CurrentCulture=$previousCulture
    foreach($name in $names){[Environment]::SetEnvironmentVariable($name,$previous[$name])}
}
