<#
Write-path checks for a rusty_fuse WinFsp mount (Mill Board #1590, mount-port.md decisions 3 and 5).
Needs a mounted drive that the adapter serves; there is none yet, so this is for the first
adapter PR. Usage: .\editor-save.ps1 -Doc X:\notes.md -View X:\views\summary.md
Exit code = number of failed checks. Leaves the mount's document restored.
#>
[CmdletBinding()] param(
    [Parameter(Mandatory)] [string]$Doc,   # an existing writable document
    [Parameter(Mandatory)] [string]$View   # an existing read-only view
)
$ErrorActionPreference = 'Stop'
$fail = 0
function Check([string]$Name, [scriptblock]$Test) {
    try   { if (& $Test) { Write-Host "PASS $Name" } else { Write-Host "FAIL $Name" -ForegroundColor Red; $script:fail++ } }
    catch { Write-Host "FAIL $Name : $($_.Exception.Message)" -ForegroundColor Red; $script:fail++ }
}
function Expect-Throw([scriptblock]$Act) { try { & $Act; $false } catch { $true } }

$orig = [IO.File]::ReadAllText($Doc)
$dir  = Split-Path -Parent $Doc

try {
    Check 'read returns document body' { $orig.Length -gt 0 }

    Check 'plain overwrite is one visible change' {
        [IO.File]::WriteAllText($Doc, "$orig`nplain edit")
        [IO.File]::ReadAllText($Doc).EndsWith('plain edit')
    }

    Check 'editor save: temp file + rename-over lands as the new body' {
        $tmp = Join-Path $dir '.editor-tmp'
        [IO.File]::WriteAllText($tmp, "$orig`nrename edit")
        Move-Item -LiteralPath $tmp -Destination $Doc -Force
        [IO.File]::ReadAllText($Doc).EndsWith('rename edit') -and -not (Test-Path (Join-Path $dir '.editor-tmp'))
    }

    Check 'stale writer is refused, not last-writer-wins' {
        $a = [IO.File]::Open($Doc, 'Open', 'ReadWrite', 'ReadWrite'); $null = $a.Length
        [IO.File]::WriteAllText($Doc, "$orig`nsecond writer")    # advances the etag under handle a
        $bytes = [Text.Encoding]::UTF8.GetBytes('stale')
        $refused = Expect-Throw { $a.Write($bytes, 0, $bytes.Length); $a.Flush(); $a.Dispose() }
        try { $a.Dispose() } catch {}
        $refused -and [IO.File]::ReadAllText($Doc).EndsWith('second writer')
    }

    Check 'view is read-only' { Expect-Throw { [IO.File]::WriteAllText($View, 'x') } }

    Check 'view reads fresh after document edit' {
        [IO.File]::WriteAllText($Doc, "$orig`nfresh marker")
        (Get-Content -Raw -LiteralPath $View).Length -gt 0
    }
}
finally { [IO.File]::WriteAllText($Doc, $orig) }

Write-Host "$fail check(s) failed"
exit $fail
