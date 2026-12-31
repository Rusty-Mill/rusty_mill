# Speaks a text file with the voices built into Windows (no key, no network).
# whisper-talk-llama calls it as: speak.ps1 <voice-id> <file>
#   --speak "powershell -NoProfile -ExecutionPolicy Bypass -File speak.ps1"
# <voice-id> is an index into the installed voices; out of range keeps the default.
param(
    [string]$VoiceId = "",
    [Parameter(Mandatory = $true)][string]$Path
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Speech
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
try {
    $voices = @($synth.GetInstalledVoices() | Where-Object { $_.Enabled })
    $index = 0
    if ([int]::TryParse($VoiceId, [ref]$index) -and $index -ge 0 -and $index -lt $voices.Count) {
        $synth.SelectVoice($voices[$index].VoiceInfo.Name)
    }
    $synth.Speak((Get-Content -Raw -LiteralPath $Path))
}
finally {
    $synth.Dispose()
}
