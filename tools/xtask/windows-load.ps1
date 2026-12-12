# Runs xtask's tests on a machine that is busy, as CI's Windows runner is while the whole
# workspace's tests go on in parallel, so that a case that fails only when the machine is slow
# fails here. It is for the Windows runner's own tests (`windows::script`), which start
# PowerShell, ping and cmd by the dozen:
#
#   cargo xtask windows --machine zeewin2 -- powershell -NoProfile -ExecutionPolicy Bypass `
#     -File tools\xtask\windows-load.ps1 -Runs 20 -Filter windows::script
#
# The load is a fixed number of processes, every one of them ended by its own clock: `-Burners`
# PowerShells that loop for `-MaxMinutes` and no longer (the processor, nothing more), and
# `-Churners` PowerShells that start a cmd and wait for it, one after the other, for as long
# (process ids given out and taken back, one process at a time each). So at most
# `-Burners + -Churners` processes are the load's, whatever happens to this script: if it is
# killed they end by themselves, and a run of `cargo xtask windows` has them in the run's job
# as well, which the system ends with the run. Then `cargo test` of the filter, `-Runs` times,
# one after the other; each run's own summary line is said, a failed run's failures are said
# whole, and the script ends 1 if any run failed or the time ran out. `-TestArgs` are the test
# program's own words (`--nocapture`, `--test-threads=1`).
param(
  [int]$Runs = 20,
  [int]$Burners = 4,
  [int]$Churners = 2,
  [int]$MaxMinutes = 240,
  [string]$Package = 'xtask',
  [string]$Filter = 'windows::script',
  [string]$TestArgs = ''
)
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
if ($Burners -gt 12 -or $Churners -gt 12) { Write-Output "== at most 12 of each, so that the load stays a load"; exit 2 }
$env:Path = "C:\Program Files\nodejs;$env:USERPROFILE\.cargo\bin;" + $env:Path
$powershell = (Get-Command powershell.exe).Source
$ends = (Get-Date).AddMinutes($MaxMinutes)
$burn = '$w = [Diagnostics.Stopwatch]::StartNew(); while ($w.Elapsed.TotalMinutes -lt ' + $MaxMinutes + ') { }'
$churn = '$w = [Diagnostics.Stopwatch]::StartNew(); while ($w.Elapsed.TotalMinutes -lt ' + $MaxMinutes + ') { cmd /c exit 0 }'
$started = [Collections.Generic.List[Diagnostics.Process]]::new()
$failed = 0
$ran = 0
try {
  for ($i = 0; $i -lt $Burners; $i++) { $started.Add((Start-Process -FilePath $powershell -ArgumentList @('-NoProfile', '-NonInteractive', '-Command', $burn) -WindowStyle Hidden -PassThru)) }
  for ($i = 0; $i -lt $Churners; $i++) { $started.Add((Start-Process -FilePath $powershell -ArgumentList @('-NoProfile', '-NonInteractive', '-Command', $churn) -WindowStyle Hidden -PassThru)) }
  Write-Output "== load: $Burners burners, $Churners churners, for $MaxMinutes minutes at the most; $Runs runs of cargo test -p $Package $Filter"
  for ($run = 1; $run -le $Runs; $run++) {
    if ((Get-Date) -gt $ends) { Write-Output "== the $MaxMinutes minutes ran out before run $run"; $failed++; break }
    $watch = [Diagnostics.Stopwatch]::StartNew()
    # A bounded in-memory log needs no filename and cannot remove somebody
    # else's file when a process id or a temporary directory is reused.
    $writer = [IO.StringWriter]::new()
    try {
      $limit = 1048576
      $used = 0
      $truncated = $false
      $rounds = [Collections.Generic.List[string]]::new()
      $moreRounds = $false
      $result = $null
      cmd /c "cargo test --offline --locked -p $Package --lib $Filter -- $TestArgs 2>&1" | ForEach-Object {
        $line = [string]$_
        if ($line.StartsWith('test result: ')) { $result = $line }
        if ($line.StartsWith('round ')) {
          if ($rounds.Count -lt 1000) { $rounds.Add($line.Substring(0, [Math]::Min(4096, $line.Length))) } else { $moreRounds = $true }
        }
        $remaining = $limit - $used
        if ($remaining -gt 0) {
          $part = $line + "`n"
          if ($part.Length -gt $remaining) { $part = $part.Substring(0, $remaining); $truncated = $true }
          $writer.Write($part)
          $used += $part.Length
        } else { $truncated = $true }
      }
      $code = $LASTEXITCODE
      $writer.Flush()
      $said = $writer.ToString()
    } finally {
      $writer.Dispose()
    }
    $ran++
    Write-Output "== run ${run}: exit $code in $([int]$watch.Elapsed.TotalSeconds) s: $result"
    # What the cases say of themselves with `--nocapture` (their lines begin with `round `).
    $rounds | ForEach-Object { Write-Output "   $_" }
    if ($moreRounds) { Write-Output '   additional round lines omitted' }
    if ($code -ne 0) {
      $failed++
      $from = $said.IndexOf('failures:')
      Write-Output $(if ($from -ge 0) { $said.Substring($from) } else { $said })
      if ($truncated) { Write-Output '== diagnostic truncated after 1048576 characters' }
    }
  }
} finally {
  foreach ($process in $started) { try { $process.Kill() } catch {} }
}
Write-Output "== $failed of $ran runs failed"
if ($failed) { exit 1 }
