<#
Read-only WinFsp evidence collector for rusty_fuse (Mill Board #1590, ADR-0014).
Changes nothing. Run in PowerShell 5.1+ (admin not required, but ProjFS state needs it).
Writes winfsp-preflight-<host>.json next to this script and prints a summary.
#>
[CmdletBinding()] param([string]$Out = (Join-Path $PSScriptRoot "winfsp-preflight-$env:COMPUTERNAME.json"))
$ErrorActionPreference = 'Continue'   # probes below tolerate absence; the report write is fatal

function Get-FileEvidence([string]$Path) {
    if (-not $Path -or -not (Test-Path -LiteralPath $Path)) { return $null }
    $sig = Get-AuthenticodeSignature -LiteralPath $Path
    [ordered]@{
        path      = $Path
        sha256    = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
        version   = (Get-Item -LiteralPath $Path).VersionInfo.FileVersion
        signature = "$($sig.Status)"
        signer    = $sig.SignerCertificate.Subject
        thumb     = $sig.SignerCertificate.Thumbprint
    }
}

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
           ).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$os = Get-CimInstance Win32_OperatingSystem

$reg = Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\WinFsp' -ErrorAction SilentlyContinue
if (-not $reg) { $reg = Get-ItemProperty 'HKLM:\SOFTWARE\WinFsp' -ErrorAction SilentlyContinue }
$dir  = $reg.InstallDir
$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'a64' } else { 'x64' }

$svc = foreach ($n in 'WinFsp', 'WinFsp.Launcher') {
    $s = Get-Service -Name $n -ErrorAction SilentlyContinue
    if ($s) { [ordered]@{ name = $n; status = "$($s.Status)"; start = "$($s.StartType)" } }
}

$projfs = $null
try { $projfs = "$((Get-WindowsOptionalFeature -Online -FeatureName Client-ProjFS -ErrorAction Stop).State)" }
catch { $projfs = "unknown (needs admin): $($_.Exception.Message)" }

$report = [ordered]@{
    collected_utc = (Get-Date).ToUniversalTime().ToString('o')
    host          = $env:COMPUTERNAME
    os            = "$($os.Caption) build $($os.BuildNumber)"
    is_admin      = $isAdmin
    winfsp_installed = [bool]$dir
    winfsp_install_dir = $dir
    services      = @($svc)
    dll           = if ($dir) { Get-FileEvidence (Join-Path $dir "bin\winfsp-$arch.dll") }
    driver_sys    = if ($dir) { Get-FileEvidence (Join-Path $dir "bin\winfsp-$arch.sys") }
    projfs_feature = $projfs
}
try { $report | ConvertTo-Json -Depth 5 | Set-Content -Encoding UTF8 -LiteralPath $Out -ErrorAction Stop }
catch { Write-Error "Cannot write report to ${Out}: $($_.Exception.Message). Pass -Out <writable path>."; exit 1 }

Write-Host "WinFsp installed : $($report.winfsp_installed) ($dir)"
Write-Host "Driver signature : $($report.driver_sys.signature) / $($report.driver_sys.signer)"
Write-Host "ProjFS feature   : $projfs"
Write-Host "Report           : $Out"
if (-not $dir) { Write-Host "WinFsp is not installed. See README.md step 2." -ForegroundColor Yellow }
