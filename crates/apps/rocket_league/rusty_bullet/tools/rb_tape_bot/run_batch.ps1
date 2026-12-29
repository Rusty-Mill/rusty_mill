<#
.SYNOPSIS
  One command: capture every tape scenario unattended, then score them.

.DESCRIPTION
  Run from the repository root:
      pwsh -NoProfile -File tools\rb_tape_bot\run_batch.ps1 [-Repeat 2] [-Scenarios a,b]
  Needs BakkesMod with the capture plugin (1.4+) set to load at game start;
  BakkesMod.exe is started if it is not already running (-BakkesMod gives its
  path, -NoBakkesMod skips that), then runs preflight.ps1, which rebuilds the
  plugin when BakkesMod or its SDK changed (-NoPreflight skips that). Writes replays\batch_<timestamp>\ with the
  captures and results.md.
  -NoPlugin runs without BakkesMod at all: it neither starts BakkesMod nor runs preflight,
  and rb_run_tapes builds each capture from the game packets RLBot core sends (--no-bakkesmod).
  Use -ScoreOnly <dir> to re-score an existing batch directory.
#>
param(
    [int]$Repeat = 2,
    [string[]]$Scenarios = @(),
    [string]$ScoreOnly = "",
    [string]$BakkesMod = "C:\Program Files\BakkesMod\BakkesMod.exe",
    [switch]$NoBakkesMod,
    [switch]$NoPreflight,
    [switch]$NoPlugin
)

$ErrorActionPreference = "Stop"
# `pwsh -File ... -Scenarios a,b` delivers "a,b" as one string.
$Scenarios = @($Scenarios | ForEach-Object { $_ -split "," } | Where-Object { $_ })
$root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$bot = Join-Path $root "tools\rb_tape_bot"
$verify = Join-Path $root "target\release\rb-verify.exe"

# The capture plugin only loads into a game that BakkesMod injects, so BakkesMod
# must be up before core launches Rocket League. Start it only if it is not
# already running.
function Start-BakkesModIfNeeded([string]$exe) {
    if (Get-Process -Name "BakkesMod" -ErrorAction SilentlyContinue) { return }
    if (-not (Test-Path $exe)) {
        throw "BakkesMod is not running and '$exe' does not exist; start it yourself or pass -BakkesMod <path> (or -NoBakkesMod)"
    }
    Write-Host "starting BakkesMod: $exe"
    Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe)
    for ($i = 0; $i -lt 20; $i++) {
        Start-Sleep -Seconds 1
        if (Get-Process -Name "BakkesMod" -ErrorAction SilentlyContinue) { Start-Sleep -Seconds 3; return }
    }
    throw "BakkesMod did not start within 20 s ($exe)"
}

# Runs rb_run_tapes and returns its exit code as soon as that one process exits. rb_run_tapes may
# start RLBot core, which starts the game; both can inherit rb_run_tapes' output handle, and a plain
# `& exe` reads that pipe until every holder has closed it. That is the suspected cause of the
# 2026-10-25 hang (returned only once the game was closed by hand). Its output goes to a file, echoed while it runs,
# so no pipe outlives the process. The game is not stopped here: core owns it.
function Invoke-TapeRun([string]$exe, [string[]]$arguments, [string]$log) {
    $quoted = $arguments | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }
    $p = Start-Process -FilePath $exe -ArgumentList $quoted -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $null = $p.Handle   # keeps ExitCode readable after exit
    $seen = 0
    do {
        $done = $p.WaitForExit(500)
        $lines = @(Get-Content -LiteralPath $log -ErrorAction SilentlyContinue)
        if ($lines.Count -gt $seen) { $lines[$seen..($lines.Count - 1)] | Write-Host; $seen = $lines.Count }
    } until ($done)
    Get-Content -LiteralPath "$log.err" -ErrorAction SilentlyContinue | Write-Host
    return $p.ExitCode
}

if ($ScoreOnly) {
    $out = (Resolve-Path $ScoreOnly).Path
} else {
    if (-not $NoBakkesMod -and -not $NoPlugin) { Start-BakkesModIfNeeded $BakkesMod }
    # After BakkesMod is up (it updates itself on start) and before the game launches:
    # a plugin DLL built for an older BakkesMod can crash the game.
    # -CloseGame: core kills and relaunches the game for the batch anyway.
    if (-not $NoPreflight -and -not $NoPlugin) { & (Join-Path $bot "preflight.ps1") -CloseGame }
    Push-Location $bot
    try {
        cargo build --release --color never
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
        $stamp = Get-Date -Format "yyyyMMdd-HHmmss"
        $out = Join-Path $root "replays\batch_$stamp"
        $exit = Invoke-TapeRun (Join-Path $bot "target\release\rb_run_tapes.exe") (@("--out", $out, "--repeat", $Repeat) + $(if ($NoPlugin) { @("--no-bakkesmod") } else { @() }) + $Scenarios) (Join-Path ([IO.Path]::GetTempPath()) "rb_run_tapes_$stamp.log")
        if ($exit -ne 0) { throw "rb_run_tapes failed (exit $exit); captures so far are in $out" }
    } finally {
        Pop-Location
    }
}

if (-not (Test-Path -LiteralPath $verify -PathType Leaf)) {
    Push-Location $root
    try {
        cargo build --release -p rb_verify_cli --color never
        if ($LASTEXITCODE -ne 0) { throw "cargo build rb_verify_cli failed (exit $LASTEXITCODE)" }
        # In the monorepo the binary is in the workspace's target directory, not next to these tools.
        $metadataJson = cargo metadata --format-version 1 --no-deps
        if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed (exit $LASTEXITCODE)" }
        $targetDir = ($metadataJson -join "`n" | ConvertFrom-Json -ErrorAction Stop).target_directory
        if ($targetDir -isnot [string] -or [string]::IsNullOrWhiteSpace($targetDir)) {
            throw "cargo metadata did not return a valid target_directory"
        }
    } finally {
        Pop-Location
    }
    $verify = Join-Path (Join-Path $targetDir "release") "rb-verify.exe"
    if (-not (Test-Path -LiteralPath $verify -PathType Leaf)) {
        throw "cargo build succeeded but rb-verify executable is missing: $verify"
    }
}
# Available to Python tools invoked later in this PowerShell process (not a parent of -File).
$env:RB_VERIFY = $verify

# Frame count and largest gap between consecutive timestamps of a capture.
function Get-CaptureStats([string]$path) {
    $count = 0; $last = $null; $gap = 0.0
    foreach ($line in [System.IO.File]::ReadLines($path)) {
        $m = [regex]::Match($line, '"timestamp_secs":\s*(-?[0-9.eE+-]+)')
        if (-not $m.Success) { continue }
        $t = [double]::Parse($m.Groups[1].Value, [Globalization.CultureInfo]::InvariantCulture)
        if ($null -ne $last -and ($t - $last) -gt $gap) { $gap = $t - $last }
        $last = $t; $count++
    }
    [pscustomobject]@{ Frames = $count; Gap = $gap }
}

function Get-RunScore([string]$scenario, [string]$capture) {
    $text = (& $verify --scenario $scenario --against $capture 2>&1) -join "`n"
    $lag = [regex]::Match($text, 'lag (\d+) ticks').Groups[1].Value
    $err = [regex]::Match($text, 'position error: mean ([0-9.]+) uu, max ([0-9.]+) uu; first over 10 uu: (never|tick \d+); first over 100 uu: (never|tick \d+)')
    # Distance of the capture frame rb-verify aligned as the start from the
    # scenario's start location (acceptance: under 5 uu).
    $tick0 = "n/a"
    $startRow = [regex]::Match($text, 'capture frame (\d+)')
    if ($startRow.Success) {
        $loc = (Get-Content $scenario -Raw | ConvertFrom-Json).car.location
        $row = [System.IO.File]::ReadLines($capture) | Select-Object -Skip ([int]$startRow.Groups[1].Value) -First 1 | ConvertFrom-Json
        $p = $row.cars[0].position
        $tick0 = "{0:N1}" -f [math]::Sqrt([math]::Pow($p.x - $loc[0], 2) + [math]::Pow($p.y - $loc[1], 2) + [math]::Pow($p.z - $loc[2], 2))
    }
    $ball = [regex]::Match($text, 'ball error: mean ([0-9.]+) uu, max ([0-9.]+) uu')
    $stats = Get-CaptureStats $capture
    $gapped = [regex]::Match($text, 'coverage: INCOMPLETE, (\d+) ticks missing')
    $coverage = if ($gapped.Success) { "INCOMPLETE ($($gapped.Groups[1].Value) missing)" }
        elseif ($text -match 'coverage: complete') { "complete" } else { "unknown" }
    if (-not $err.Success) {
        return [pscustomobject]@{ Ok = $false; Note = ($text -split "`n" | Select-Object -First 3) -join " | " }
    }
    [pscustomobject]@{
        Ok = $true; Lag = $lag; Mean = [double]$err.Groups[1].Value; Max = [double]$err.Groups[2].Value
        Over10 = $err.Groups[3].Value -replace '^tick ', ''; Over100 = $err.Groups[4].Value -replace '^tick ', ''
        BallMean = if ($ball.Success) { [double]$ball.Groups[1].Value } else { 0.0 }
        BallMax = if ($ball.Success) { [double]$ball.Groups[2].Value } else { 0.0 }
        Start = $tick0; Frames = $stats.Frames; Gap = $stats.Gap; Coverage = $coverage
    }
}

$scenarioDir = Join-Path $bot "scenarios"
$experimentDir = Join-Path $bot "experiments"
$names = Get-ChildItem $out -Filter "*_run1.jsonl" | ForEach-Object { $_.Name -replace '_run1\.jsonl$', '' } | Sort-Object

$rows = @()
foreach ($name in $names) {
    $runs = @()
    # Exactly `<name>_run<k>.jsonl`: rb_run_tapes also writes `<name>_run<k>.pads.jsonl` beside each
    # capture (ADR-0071), which a bare `_run*.jsonl` wildcard would hand to rb-verify as a capture.
    foreach ($capture in (Get-ChildItem $out -Filter "${name}_run*.jsonl" | Where-Object { $_.Name -match "^$([regex]::Escape($name))_run\d+\.jsonl$" } | Sort-Object Name)) {
        $runs += Get-RunScore $(if (Test-Path (Join-Path $scenarioDir "$name.json")) { Join-Path $scenarioDir "$name.json" } else { Join-Path $experimentDir "$name.json" }) $capture.FullName
    }
    $good = @($runs | Where-Object { $_.Ok })
    if ($good.Count -eq 0) { $rows += "| $name | scoring failed: $($runs[0].Note) |||||||||"; continue }
    $join = { param($f) ($good | ForEach-Object { $_.$f }) -join "; " }
    $repeatable = "n/a (1 run)"
    if ($good.Count -ge 2) {
        # Spread over all runs, not just the first two.
        $means = $good | ForEach-Object { $_.Mean }
        $maxes = $good | ForEach-Object { $_.Max }
        $dMean = ($means | Measure-Object -Maximum).Maximum - ($means | Measure-Object -Minimum).Minimum
        $dMax = ($maxes | Measure-Object -Maximum).Maximum - ($maxes | Measure-Object -Minimum).Minimum
        # Session 1's floor was 2.8 uu mean / 13.8 uu max; allow a little over it.
        $verdict = if ($dMean -le 5 -and $dMax -le 20) { "yes" } else { "NO" }
        $repeatable = "{0} (spread of {1} runs: mean {2:N1}, max {3:N1})" -f $verdict, $good.Count, $dMean, $dMax
    }
    # A verdict over runs that lack ticks (or don't say) is labelled, never a plain pass.
    if (@($good | Where-Object { $_.Coverage -ne "complete" }).Count) { $repeatable += " [incomplete capture]" }
    $gap = "{0:N3}" -f (($good | Measure-Object Gap -Maximum).Maximum)
    $rows += "| $name | $(& $join 'Lag') | $(($good | ForEach-Object { '{0:N1} / {1:N1}' -f $_.Mean, $_.Max }) -join '; ') | $(($good | ForEach-Object { '{0:N1} / {1:N1}' -f $_.BallMean, $_.BallMax }) -join '; ') | $(($good | ForEach-Object { '{0} / {1}' -f $_.Over10, $_.Over100 }) -join '; ') | $(& $join 'Frames') | $gap | $(& $join 'Start') | $repeatable | $(& $join 'Coverage') |"
}

$md = @(
    "# Tape batch $(Split-Path $out -Leaf)",
    "",
    "Port (``rb-verify --scenario ... --against``) against each capture. Per-run values are separated by `;`, run 1 first; mean / max pairs use `/`.",
    "",
    "| Scenario | Lag (ticks) | Car error mean / max (uu) per run | Ball error mean / max (uu) | First tick over 10 / 100 uu | Frames | Largest gap (s) | Start-frame error (uu) | Repeatable | Coverage |",
    "|---|---|---|---|---|---|---|---|---|---|"
) + $rows + @(
    "",
    "Start-frame error is the distance of the capture's first aligned frame from the scenario's start location (acceptance: under 5 uu). ``Repeatable`` compares the two runs' error against the port, a proxy for run-to-run noise (session 1 floor: 2.8 uu mean, 13.8 uu max). Every capture is known to have one 5-tick hole (about 0.042 s, RB-RESEARCH-O009); it shows in the largest gap, it is not hidden. ``INCOMPLETE`` under Coverage means scenario ticks are missing from the capture, so its errors and verdict (marked ``[incomplete capture]``) cover only the recorded ticks."
)
$md | Set-Content -Encoding utf8 (Join-Path $out "results.md")
Write-Host "wrote $(Join-Path $out 'results.md')"
