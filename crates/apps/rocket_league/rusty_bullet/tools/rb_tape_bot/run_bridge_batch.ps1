<#
.SYNOPSIS
  Capture tape scenarios with no BakkesMod and no RLBot core: rb_rl_bridge sits between the
  game and the tape bot, loads the Freeplay match itself, and writes every physics tick.

.DESCRIPTION
  Run from the rusty_bullet directory (the one that holds tools\):
      pwsh -NoProfile -File tools\rb_tape_bot\run_bridge_batch.ps1 [-Repeat 1] [-Scenarios pogo,half_flip]
  For each scenario and repeat it: starts rb_rl_bridge (it listens for the game and the bot, sends
  core's Freeplay `Open ...` console command once the game talks, and writes the capture with the
  bot's own inputs), launches Rocket League the way RLBot's Epic launcher does, starts the tape
  bot, waits for the capture window to end, then stops only what it started. A fresh game is
  launched for each run, because the game dials the bridge once, at launch. Scoring is
  `run_batch.ps1 -ScoreOnly <dir>`, which this script calls at the end.
  Offline Epic install on Windows only. The game must not be running when it starts. The Epic
  launcher is asked to start the game once to get its login arguments, which are never logged.
#>
param(
    [int]$Repeat = 1,
    [string[]]$Scenarios = @(),
    [int]$Seconds = 40
)

$ErrorActionPreference = "Stop"
$Scenarios = @($Scenarios | ForEach-Object { $_ -split "," } | Where-Object { $_ })
$root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$bot = Join-Path $root "tools\rb_tape_bot"

function Get-ScenarioPath([string]$name) {
    foreach ($folder in "scenarios", "experiments") {
        $path = Join-Path $bot "$folder\$name.json"
        if (Test-Path $path) { return $path }
    }
    throw "no scenario named $name"
}
$names = if ($Scenarios.Count) { $Scenarios } else {
    Get-ChildItem (Join-Path $bot "scenarios") -Filter *.json | ForEach-Object { $_.BaseName } | Sort-Object
}
# This route hosts one bot, for car 0. Refuse multi-car tapes before building or launching.
foreach ($name in $names) {
    if ((Get-Content (Get-ScenarioPath $name) -Raw | ConvertFrom-Json).others) {
        throw "$name has more than one car; run_bridge_batch.ps1 drives only car 0 (use run_batch.ps1)"
    }
}
$repo = (Resolve-Path (Join-Path $root "..\..\..\..")).Path
. (Join-Path $root "tools\rl_live_test\rl-lib.ps1")   # Get-InitLine, $script:EpicUrl, $script:GameDir

# What RLBot core sends for a Freeplay match (BOT-RUN-SHEET.md, PlayerSpawner.SpawnMap).
$openCommand = 'Open Stadium_P?game=TAGame.GameInfo_Soccar_TA?Playtest?GameTags=PlayerCount8,Freeplay,UnlimitedTime'
$agentId = "rusty_bullet/tape_bot_0"

Push-Location $repo
try {
    cargo build --release -p rb_rl_game_bridge --bin rb_rl_bridge --color never
    if ($LASTEXITCODE -ne 0) { throw "cargo build rb_rl_bridge failed" }
    $targetDir = ((cargo metadata --format-version 1 --no-deps) -join "`n" | ConvertFrom-Json).target_directory
} finally { Pop-Location }
Push-Location $bot
try {
    cargo build --release --color never
    if ($LASTEXITCODE -ne 0) { throw "cargo build rb_tape_bot failed" }
} finally { Pop-Location }
$bridgeExe = Join-Path $targetDir "release\rb_rl_bridge.exe"
$botExe = Join-Path $bot "target\release\rb_tape_bot.exe"

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$out = Join-Path $root "replays\batch_bridge_$stamp"
New-Item -ItemType Directory -Force $out | Out-Null

function Wait-ForText([string]$path, [string]$text, [int]$seconds) {
    $end = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $end) {
        if ((Get-Content $path -ErrorAction SilentlyContinue) -match [regex]::Escape($text)) { return $true }
        Start-Sleep -Milliseconds 500
    }
    return $false
}

# Launches the game as RLBot does: the Epic URL once to get its login arguments, kill that
# bootstrap game, relaunch with -rlbot and the login. Nothing else may be running, so the one
# new game process is ours (Epic delegates the launch, so a parent check cannot show it).
function Start-BridgedGame {
    # A game from the previous run may still be shutting down; wait for it, never kill one we did not start.
    for ($i = 0; $i -lt 60 -and (Get-Process RocketLeague -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 500 }
    if (Get-Process RocketLeague -ErrorAction SilentlyContinue) { throw "Rocket League is already running; close it first" }
    $before = Get-InitLine
    Start-Process cmd.exe -WindowStyle Hidden -ArgumentList "/c start `"`" `"$script:EpicUrl`"" | Out-Null
    $line = $null
    for ($i = 0; $i -lt 240; $i++) {
        $cur = Get-InitLine
        if ($cur -and $cur -ne $before) { $line = $cur; break }
        Start-Sleep -Milliseconds 500
    }
    if (-not $line) { throw "no new Init line from the Epic launch" }
    $games = @(Get-Process RocketLeague -ErrorAction SilentlyContinue)
    if ($games.Count -ne 1) { throw "expected one bootstrap game, saw $($games.Count)" }
    $games[0].Kill()
    if (-not $games[0].WaitForExit(10000)) { throw "bootstrap game did not exit" }
    $raw = $line -replace '^.*Init: Command line:\s*', ''
    $tokens = [regex]::Matches($raw, '(?:"[^"]*"|\S)+') | ForEach-Object Value
    $login = ($tokens | Where-Object { $_ -notmatch '^"?[A-Za-z]:\\' -and $_ -notmatch '^-rlbot$|^RLBot_|^-nomovie$' }) -join ' '
    $game = Start-Process "$script:GameDir\RocketLeague.exe" -PassThru -WorkingDirectory $script:GameDir `
        -ArgumentList "-rlbot RLBot_ControllerURL=127.0.0.1:23233 RLBot_PacketSendRate=240 -nomovie $login"
    $login = $null; $raw = $null; $tokens = $null; $line = $null
    return $game
}

foreach ($rep in 1..$Repeat) {
    foreach ($name in $names) {
        $scenario = Get-ScenarioPath $name
        $capture = Join-Path $out "${name}_run$rep.jsonl"
        $log = Join-Path $out "${name}_run$rep.bridge.log"
        Write-Host "$name (run $rep)"
        $bridge = $null; $game = $null; $tape = $null
        try {
            $bridge = Start-Process $bridgeExe -PassThru -WindowStyle Hidden `
                -ArgumentList @("--capture", $capture, "--stop-after", $Seconds, "--open", "`"$openCommand`"", "--match-length", "unlimited", "${agentId}:0") `
                -RedirectStandardOutput $log -RedirectStandardError "$log.err"
            $null = $bridge.Handle   # keeps ExitCode readable after exit
            if (-not (Wait-ForText $log "serving bots" 30)) { throw "bridge did not start" }
            $game = Start-BridgedGame
            $env:RLBOT_SERVER_PORT = "23234"; $env:RLBOT_AGENT_ID = $agentId
            $env:RB_TAPE = ($scenario -replace '\\', '/')
            $tape = Start-Process $botExe -PassThru -WindowStyle Hidden -WorkingDirectory $bot `
                -RedirectStandardOutput "$log.bot" -RedirectStandardError "$log.bot.err"
            if (-not $bridge.WaitForExit(($Seconds + 420) * 1000)) { throw "bridge did not finish in time" }
            if ($bridge.ExitCode -ne 0) { throw "bridge failed (exit $($bridge.ExitCode)); see $log.err" }
            if (-not (Test-Path $capture) -or (Get-Item $capture).Length -eq 0) { throw "no capture was written; see $log" }
            Write-Host "  $((Get-Content $capture | Measure-Object -Line).Lines) frames"
        } finally {
            foreach ($p in $tape, $game, $bridge) { if ($p -and -not $p.HasExited) { $p.Kill(); [void]$p.WaitForExit(15000) } }
            Remove-Item Env:RB_TAPE -ErrorAction SilentlyContinue
        }
    }
}
Write-Host "captures: $out"
& (Join-Path $bot "run_batch.ps1") -ScoreOnly $out
