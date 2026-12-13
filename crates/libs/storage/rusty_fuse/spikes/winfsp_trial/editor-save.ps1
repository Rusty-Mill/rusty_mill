<#
Write-path checks for a rusty_fuse WinFsp mount (Mill Board #1590, mount-port.md decisions 3 and 5).
DESTRUCTIVE: writes to -Doc and probes a write to -View. Use ONLY a disposable, synthetic store.
Fixture contract: -Doc is a writable document; -View is a read-only view that embeds -Doc's
text (so a token written to the doc must appear in the view after reopening).
No mount exists yet; this is for the first adapter PR.
Usage: .\editor-save.ps1 -Doc X:\fixture.md -View X:\views\fixture-view.md -ConfirmDisposable
Exit code = number of failed checks. Restores -Doc and -View bytes and removes its temp file only if this run created it.
#>
[CmdletBinding()] param(
    [Parameter(Mandatory)] [string]$Doc,
    [Parameter(Mandatory)] [string]$View,
    [Parameter(Mandatory)] [switch]$ConfirmDisposable,
    [string]$TempName = ('.editor-tmp-' + [guid]::NewGuid().ToString('N'))   # fixed only by selftest.ps1
)
$ErrorActionPreference = 'Stop'
if (-not $ConfirmDisposable) { throw 'Pass -ConfirmDisposable: this script writes to the mount.' }
$fail = 0
function Check([string]$Name, [scriptblock]$Test) {
    try   { if (& $Test) { Write-Host "PASS $Name" } else { Write-Host "FAIL $Name" -ForegroundColor Red; $script:fail++ } }
    catch { Write-Host "FAIL $Name : $($_.Exception.Message)" -ForegroundColor Red; $script:fail++ }
}
function Expect-Throw([scriptblock]$Act) { try { & $Act; $false } catch { $true } }

$origDoc  = [IO.File]::ReadAllBytes($Doc)
$origView = [IO.File]::ReadAllBytes($View)
$orig     = [Text.Encoding]::UTF8.GetString($origDoc)
$dir      = Split-Path -Parent $Doc
if ($TempName -ne (Split-Path -Leaf $TempName)) { throw '-TempName must be a file name, not a path.' }
$tmp      = Join-Path $dir $TempName
$tmpCreated = $false   # set only once THIS run created $tmp; cleanup never touches a file it did not create
$token    = 'tok-' + [guid]::NewGuid().ToString('N')

try {
    Check 'read returns document body' { $origDoc.Length -gt 0 }

    Check 'plain overwrite is one visible change' {
        [IO.File]::WriteAllText($Doc, "$orig`nplain edit")
        [IO.File]::ReadAllText($Doc).EndsWith('plain edit')
    }

    Check 'editor save: temp file + rename-over lands as the new body' {
        $fs = [IO.File]::Open($tmp, 'CreateNew', 'Write')   # throws if the name exists: never overwrites
        $script:tmpCreated = $true
        try { $b = [Text.Encoding]::UTF8.GetBytes("$orig`nrename edit"); $fs.Write($b, 0, $b.Length) }
        finally { $fs.Dispose() }
        Move-Item -LiteralPath $tmp -Destination $Doc -Force
        [IO.File]::ReadAllText($Doc).EndsWith('rename edit') -and -not (Test-Path -LiteralPath $tmp)
    }

    Check 'stale writer is refused, not last-writer-wins' {
        $a = [IO.File]::Open($Doc, 'Open', 'ReadWrite', 'ReadWrite')
        try {
            $null = $a.Length
            [IO.File]::WriteAllText($Doc, "$orig`nsecond writer")    # advances the etag under handle a
            $bytes = [Text.Encoding]::UTF8.GetBytes('stale')
            $refused = Expect-Throw { $a.Write($bytes, 0, $bytes.Length); $a.Flush() }
        }
        finally { try { $a.Dispose() } catch { $refused = $true } }   # a refused flush may surface on close
        $refused -and [IO.File]::ReadAllText($Doc).EndsWith('second writer')
    }

    Check 'view is read-only' { Expect-Throw { [IO.File]::WriteAllText($View, 'x') } }

    Check 'view reflects a document edit (fixture contract: view embeds doc text)' {
        [IO.File]::WriteAllText($Doc, "$orig`n$token")
        [IO.File]::ReadAllText($View).Contains($token)
    }
}
finally {
    # Every cleanup step runs; a failed one counts as a failed check so the run cannot look clean.
    try { if ($tmpCreated -and (Test-Path -LiteralPath $tmp)) { Remove-Item -LiteralPath $tmp -Force } }
    catch { Write-Host "FAIL cleanup: could not remove ${tmp}: $($_.Exception.Message)" -ForegroundColor Red; $fail++ }
    try { [IO.File]::WriteAllBytes($Doc, $origDoc) }
    catch { Write-Host "FAIL cleanup: could not restore ${Doc}: $($_.Exception.Message)" -ForegroundColor Red; $fail++ }
    try {
        $nowView = [IO.File]::ReadAllBytes($View)
        if (-not [Linq.Enumerable]::SequenceEqual([byte[]]$nowView, [byte[]]$origView)) {
            # The view changed (a read-only violation); try to put it back, and fail the run either way.
            Write-Host "FAIL view bytes changed during the run" -ForegroundColor Red; $fail++
            try { [IO.File]::WriteAllBytes($View, $origView) }
            catch { Write-Host "FAIL cleanup: could not restore ${View}: $($_.Exception.Message)" -ForegroundColor Red; $fail++ }
        }
    } catch { Write-Host "FAIL cleanup: could not read ${View}: $($_.Exception.Message)" -ForegroundColor Red; $fail++ }
}

Write-Host "$fail check(s) failed"
exit $fail
