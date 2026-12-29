# Pure orchestration helpers: safe to dot-source in headless tests. No desktop APIs.
function New-RlOwnership { ,(New-Object 'System.Collections.Generic.List[object]') }
function Add-RlOwnedProcess($Owned, $Process) {
  # Pin the native handle now; cleanup must never resolve a possibly reused PID by name.
  $null = $Process.Handle
  $Owned.Add($Process)
  return $Process
}
function Stop-RlOwnedProcesses($Owned) {
  $errors = @()
  for ($i = $Owned.Count - 1; $i -ge 0; $i--) {
    try {
      if (-not $Owned[$i].HasExited) {
        $Owned[$i].Kill()
        if (-not $Owned[$i].WaitForExit(10000)) { throw 'owned process did not exit' }
      }
    }
    catch { $errors += 'could not stop an owned process' }
  }
  if ($errors.Count) { throw ($errors -join '; ') }
}
function Assert-RlPreflight([string]$Bin, [string]$GameDir) {
  foreach ($name in 'rb_rl_bridge', 'rb_chaser_bot', 'rb_rl_game_probe', 'rb_rl_demo_count') {
    if (-not (Test-Path (Join-Path $Bin "$name.exe"))) { throw "missing required binary: $name" }
  }
  if (-not (Test-Path (Join-Path $GameDir 'RocketLeague.exe'))) { throw 'missing RocketLeague.exe' }
  if (Get-Process -Name RocketLeague, rb_rl_bridge, rb_chaser_bot -ErrorAction SilentlyContinue) {
    throw 'matching processes already running; close them manually before starting a live test'
  }
}
function Remove-RlExeToken([string]$CommandLine) {
  # Launch.log logs the arguments; Win32_Process may prefix the (quoted) image. Drop one leading
  # *.exe token from both sides so only the arguments are compared, ordinally and exactly.
  ($CommandLine.Trim() -replace '^(?:"[^"]*\.exe"|\S*\.exe)\s*', '')
}
function Get-RlCommandLineShape([string]$Expected, [string]$Actual) {
  # Lengths and first differing index only: the command line holds the Epic login.
  $n = [Math]::Min($Expected.Length, $Actual.Length); $at = $n
  for ($i = 0; $i -lt $n; $i++) { if ($Expected[$i] -cne $Actual[$i]) { $at = $i; break } }
  "init length $($Expected.Length), process length $($Actual.Length), first difference at $at"
}
function Confirm-RlPid([int]$ProcId, [string]$Summary, [scriptblock]$Read) {
  # The operator must type the exact PID of the one candidate shown; anything else declines.
  "$ProcId" -ceq ("$(& $Read "Candidate bootstrap game: $Summary. Type its PID to stop it, anything else to refuse")".Trim())
}
function Get-RlParentState($Cim) {
  # 'epic' = live Epic launcher that predates the game; 'exited' = no such pid (Epic starts the
  # game through a short-lived helper); $null = a live non-Epic parent, never acceptable.
  $parent = @(Get-CimInstance Win32_Process -Filter "ProcessId=$($Cim.ParentProcessId)")
  if ($parent.Count -eq 0) { return 'exited' }
  if ($parent.Count -ne 1) { return $null }
  $p = $parent[0]
  if (($p.Name -ieq 'EpicGamesLauncher.exe') -and ("$($p.ExecutablePath)" -like '*\EpicGamesLauncher.exe') -and ($p.CreationDate -le $Cim.CreationDate)) { return 'epic' }
  return $null
}
function Initialize-RlProbe {
  if ('RlProbe' -as [type]) { return }
  Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class RlProbe {
  [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr OpenProcess(uint a, bool i, uint p);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern bool QueryFullProcessImageName(IntPtr h, uint f, StringBuilder s, ref uint n);
  public static int Err;
  public static string ImageOfHandle(IntPtr h) {
    Err = 0;
    var sb = new StringBuilder(1024); uint n = 1024;
    if (!QueryFullProcessImageName(h, 0, sb, ref n)) { Err = -Marshal.GetLastWin32Error(); return null; }
    return sb.ToString();
  }
  public static string Image(uint pid) {
    Err = 0;
    IntPtr h = OpenProcess(0x1000, false, pid);
    if (h == IntPtr.Zero) { Err = Marshal.GetLastWin32Error(); return null; }
    try {
      var sb = new StringBuilder(1024); uint n = 1024;
      if (!QueryFullProcessImageName(h, 0, sb, ref n)) { Err = -Marshal.GetLastWin32Error(); return null; }
      return sb.ToString();
    } finally { CloseHandle(h); }
  }
}
'@
}
function Get-RlNativeImage($Handle) {
  # Image path through QueryFullProcessImageName on the retained, pinned process handle (works
  # when CIM and Get-Process.Path are empty). Never a fresh PID lookup, so a reused PID cannot
  # vouch for the old process. Used only for comparison; never printed. $null when unreadable.
  try { Initialize-RlProbe; $image = [RlProbe]::ImageOfHandle([IntPtr]$Handle); if ([RlProbe]::Err -eq 0 -and $image) { $image } else { $null } } catch { $null }
}
function Get-RlNativeProbe([int]$ProcId, [string]$GamePath) {
  # OpenProcess / QueryFullProcessImageName outcomes for the diagnostic line: 'ok' / Win32 error
  # codes and whether the image equals $GamePath. Never the path itself. Never throws.
  try {
    Initialize-RlProbe
    $image = [RlProbe]::Image([uint32]$ProcId)
    $err = [RlProbe]::Err
    if ($err -gt 0) { return "open win32 error $err" }
    if ($err -lt 0) { return "open ok; query image win32 error $(-$err)" }
    if (-not $image) { return 'open ok; query image empty' }
    "open ok; query image $(if ($image -ieq $GamePath) { 'equal' } else { 'different' })"
  } catch { 'probe unavailable' }
}
function Get-RlCandidateDiag($Cim, [string]$GamePath) {
  # Non-secret facts about why a delegated candidate may be unreadable. Never the command line.
  $facts = @("pid $($Cim.ProcessId)", "cim path $(if ($Cim.ExecutablePath) { if ($Cim.ExecutablePath -eq $GamePath) { 'equal' } else { 'different' } } else { 'empty' })", "cim command line length $("$($Cim.CommandLine)".Length)")
  try { $p = Get-Process -Id $Cim.ProcessId -ErrorAction Stop; $facts += 'get-process listed' } catch { $p = $null; $facts += "get-process error $($_.Exception.GetType().Name)" }
  if ($p) {
    $facts += "get-process path $(try { if ($p.Path) { if ($p.Path -eq $GamePath) { 'equal' } else { 'different' } } else { 'empty' } } catch { 'error ' + $_.Exception.GetType().Name })"
    $facts += "has exited $(try { $p.HasExited } catch { 'error ' + $_.Exception.GetType().Name })"
  }
  $facts += "native $(Get-RlNativeProbe $Cim.ProcessId $GamePath)"
  $admin = try { ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) } catch { 'unknown' }
  $facts += "caller elevated $admin"
  'DIAG delegated candidate: ' + ($facts -join '; ')
}
function Get-RlOwnedBootstrap($Launcher, [string]$GamePath, [string]$InitLine, [datetime]$LaunchStart = [datetime]::MaxValue, [scriptblock]$Confirm = $null) {
  # A direct child of our retained, live launch process proves ownership. Epic delegates the
  # launch to its own process, so for a delegated game nothing proves it is ours: correlation
  # (exactly one game, created 0-180 s after our request, command line equal to the new Init
  # line, image equal when readable, parent exited or the Epic launcher) only picks a
  # candidate. A same-account independent launch passes it too, so the operator must confirm
  # that exact candidate ($Confirm gets its PID and a non-secret summary), and identity is
  # revalidated against the pinned handle afterwards. Without $Confirm: refuse, stop nothing.
  # Never include the command line in errors or the summary: it holds the Epic login.
  $refuse = 'Epic launch ownership unavailable; no game process will be stopped; close the bootstrap game manually before retrying'
  $command = ($InitLine -replace '^.*Init: Command line:\s*', '').Trim()
  $games = @(Get-CimInstance Win32_Process -Filter "Name='RocketLeague.exe'")
  if ($games.Count -ne 1) { throw "$refuse ($($games.Count) game processes)" }
  $cim = $games[0]
  $direct = (-not $Launcher.HasExited) -and $cim.ParentProcessId -eq $Launcher.Id
  $parentState = $null
  if ($direct) { $since = $Launcher.StartTime }
  else {
    Write-Host (Get-RlCandidateDiag $cim $GamePath)
    if (-not $Confirm) { throw "$refuse (delegated launch; no operator confirmation of the candidate)" }
    $parentState = Get-RlParentState $cim
    if (-not $parentState) { throw "$refuse (parent is neither exited nor the Epic launcher)" }
    if ($LaunchStart -eq [datetime]::MaxValue) { throw "$refuse (no launch start time)" }
    $since = $LaunchStart
    if ($cim.CreationDate -gt $since.AddSeconds(180)) { throw "$refuse (started long after this launch)" }
  }
  $pathKnown = [bool]$cim.ExecutablePath
  if ($direct -or $pathKnown) { if ($cim.ExecutablePath -ne $GamePath) { throw "$refuse (unexpected image path)" } }
  if ($cim.CreationDate -lt $since) { throw "$refuse (started before this launch)" }
  $expected = Remove-RlExeToken $command
  $actual = Remove-RlExeToken "$($cim.CommandLine)"
  if (-not $expected) { throw "$refuse (no command line in the new Init line)" }
  # Windows may hide a delegated game's command line (empty from CIM). Only then is the Init-line
  # match skipped; the operator-confirmed candidate still needs every other check. A readable
  # command line must match, and a direct child's must always be readable.
  $cmdUnreadable = (-not $direct) -and (-not "$($cim.CommandLine)".Trim())
  if (-not $cmdUnreadable -and $actual -cne $expected) { throw "$refuse (command line differs from the new Init line: $(Get-RlCommandLineShape $expected $actual))" }
  # Pin the native handle first, so the operator confirms the process we hold.
  $game = Get-Process -Id $cim.ProcessId -ErrorAction Stop
  $null = $game.Handle
  if (-not $direct) {
    $summary = "pid $($cim.ProcessId), started $($cim.CreationDate.ToString('o')), image $(if ($pathKnown) { 'matches' } else { 'unreadable by CIM' }), command line $(if ($cmdUnreadable) { 'unreadable' } else { 'matches' }), parent $parentState"
    if (-not (& $Confirm $cim.ProcessId $summary)) { throw "$refuse (operator declined the candidate)" }
  }
  # Revalidate after confirmation. CIM times carry microseconds and StartTime 100 ns ticks,
  # so equal means within a millisecond.
  # The pinned handle must prove the image itself, even when CIM could not read it.
  $pinnedPath = try { $game.Path } catch { $null }
  if (-not $pinnedPath) { $pinnedPath = Get-RlNativeImage $game.Handle }
  if ($game.HasExited -or ($direct -and $Launcher.HasExited) -or -not $pinnedPath -or $pinnedPath -ne $GamePath -or [Math]::Abs(($game.StartTime - $cim.CreationDate).TotalMilliseconds) -ge 1) {
    throw 'Epic launch identity changed; no game process will be stopped'
  }
  return $game
}
function Scrub([string]$s) {
  # Rust Debug strings use backslash escapes (including escaped quotes and Unicode).
  # Consume the entire quoted token before exact bot-name comparison; prefix collisions
  # and every other human name are anonymized. A terminal unpaired backslash is
  # consumed too: malformed/unterminated tokens must fail closed to end of input.
  [regex]::Replace($s, '(name |life \d+ )"((?:[^"\\]|\\(?:.|\z))*)(?:"|\z)', {
    param($match)
    $label = switch -CaseSensitive ($match.Groups[2].Value) {
      'rusty_bullet/chaser_bot' { 'bot_a' }
      'rusty_bullet/chaser_bot_b' { 'bot_b' }
      default { 'human' }
    }
    $match.Groups[1].Value + '"' + $label + '"'
  })
}
function Invoke-RlAnalyzer([string]$Exe, [string[]]$Arguments, [string]$Output) {
  try {
    # Explicitly test LASTEXITCODE even with native error preferences disabled/default.
    $PSNativeCommandUseErrorActionPreference = $false
    & $Exe @Arguments *> $Output
    $code = $LASTEXITCODE
    if ($code -ne 0) { return "FAILED (exit $code)" }
    return 'passed'
  } catch { return 'FAILED (could not execute analyzer)' }
}
function Invoke-RlAnalyses([string]$Bin, [string]$Dir, [string]$Stamp) {
  $status = [ordered]@{ analyze = 'skipped (missing or empty inbound recording)'; census = 'skipped (missing or empty recordings)'; demolitions = 'skipped (missing or empty inbound recording)' }
  $inFile = Join-Path $Dir "$Stamp-in.bin"
  $outFile = Join-Path $Dir "$Stamp-out.bin"
  $hasIn = (Test-Path $inFile) -and (Get-Item $inFile).Length -gt 0
  $hasOut = (Test-Path $outFile) -and (Get-Item $outFile).Length -gt 0
  if ($hasIn) {
    # Privacy belongs at the producer: newer probe output has no legacy name prefix.
    $status.analyze = Invoke-RlAnalyzer (Join-Path $Bin 'rb_rl_game_probe.exe') @('--analyze', $inFile, '--no-names') (Join-Path $Dir 'analyze.raw')
    $status.demolitions = Invoke-RlAnalyzer (Join-Path $Bin 'rb_rl_demo_count.exe') @($inFile) (Join-Path $Dir 'demolitions.raw')
    if ($hasOut) { $status.census = Invoke-RlAnalyzer (Join-Path $Bin 'rb_rl_game_probe.exe') @('--census-in', $inFile, '--census-out', $outFile) (Join-Path $Dir 'census.raw') }
  }
  return $status
}
function New-RlWatcherStartInfo([string]$ScriptPath, [string]$Dir) {
  $info = [Diagnostics.ProcessStartInfo]::new('pwsh')
  $info.UseShellExecute = $false
  $info.CreateNoWindow = $true
  foreach ($arg in @('-NoProfile', '-File', $ScriptPath, $Dir)) { $info.ArgumentList.Add($arg) }
  return $info
}
function Start-RlWatcherProcess($Info) { [Diagnostics.Process]::Start($Info) }
function Assert-RlWatcher($Process) {
  if ($null -eq $Process -or $Process.HasExited) { throw 'timestamp watcher exited; timeline is incomplete' }
}
function Start-RlWatcher([string]$Dir, $Owned) {
  $watchScript = Join-Path $Dir 'rl-watch.ps1'
  $ready = Join-Path $Dir 'watcher.ready'
  Remove-Item $ready -ErrorAction SilentlyContinue
  Set-Content $watchScript @'
param($d)
$ErrorActionPreference = 'Stop'
$seen = @(Get-Content "$d\bridge.out.log" -ErrorAction SilentlyContinue).Count
New-Item -ItemType File -Path "$d\timed.log" -Force | Out-Null
Set-Content "$d\watcher.ready" 'ready'
while ($true) {
  $l = @(Get-Content "$d\bridge.out.log" -ErrorAction SilentlyContinue)
  if ($l.Count -gt $seen) {
    $l[$seen..($l.Count - 1)] | ForEach-Object { '{0:HH:mm:ss.fff} {1}' -f (Get-Date), $_ } | Add-Content "$d\timed.log"
    $seen = $l.Count
  }
  Start-Sleep -Milliseconds 200
}
'@
  $process = Add-RlOwnedProcess $Owned (Start-RlWatcherProcess (New-RlWatcherStartInfo $watchScript $Dir))
  for ($i = 0; $i -lt 50; $i++) {
    Assert-RlWatcher $process
    if (Test-Path $ready) { return $process }
    Start-Sleep -Milliseconds 100
  }
  throw 'timestamp watcher did not signal readiness'
}

function Convert-RlFraction([double]$Fx, [string]$Anchor, [double]$Aspect) {
  # Menu fractions are calibrated at 16:9. A wider window keeps the 16:9 layout: Left anchors
  # to the left edge, Center to the middle. Narrower or equal windows are left unscaled.
  $scale = (16.0 / 9.0) / $Aspect
  if ($Aspect -le (16.0 / 9.0) + 0.001) { return $Fx }
  switch ($Anchor) {
    'Left' { return $Fx * $scale }
    'Center' { return 0.5 + ($Fx - 0.5) * $scale }
    default { throw "unknown anchor: $Anchor" }
  }
}
