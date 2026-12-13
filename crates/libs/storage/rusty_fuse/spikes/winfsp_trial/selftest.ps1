<#
Self-test for editor-save.ps1 on plain files in a fresh temp folder: no mount, no driver, no host changes
beyond that folder. Proves a pre-existing file at the temp name survives a failed create, and that the run reached its
end-of-run marker (collision refused, cleanup done), not merely that it exited nonzero.
Usage: .\selftest.ps1        Exit code 0 = pass.
#>
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ('winfsp-trial-selftest-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
try {
    $doc = Join-Path $root 'doc.md'; $view = Join-Path $root 'view.md'; $sentinel = Join-Path $root '.sentinel'
    [IO.File]::WriteAllText($doc, 'doc body'); [IO.File]::WriteAllText($view, 'view body')
    [IO.File]::WriteAllText($sentinel, 'do not delete me')

    # editor-save fails here on plain files (the view is writable and never reflects the doc); only the
    # sentinel and the restored fixtures matter. Run in a child so its exit code and errors stay contained.
    $shell = if (Get-Command pwsh -ErrorAction SilentlyContinue) { 'pwsh' } else { 'powershell' }
    $out = (& $shell -NoProfile -File (Join-Path $PSScriptRoot 'editor-save.ps1') -Doc $doc -View $view -ConfirmDisposable -TempName '.sentinel' *>&1 | Out-String)
    $code = $LASTEXITCODE

    $ok = $true
    # Direct signals that the script really ran both paths, not that a child that never started left files intact:
    # 1. the create-collision check ran and failed (CreateNew refused the existing name);
    if ($out -notmatch 'FAIL editor save: temp file \+ rename-over lands as the new body') { Write-Host 'FAIL no create-collision result in editor-save output'; $ok = $false }
    # 2. the end-of-run marker printed after the cleanup block, with a nonzero count.
    if ($out -notmatch '(?m)^([1-9]\d*) check\(s\) failed\s*$') { Write-Host 'FAIL no end-of-run marker (cleanup path did not complete)'; $ok = $false }
    # 3. cleanup raised no error of its own, so the fixture files were restored by the script, not left untouched by accident.
    if ($out -match 'FAIL cleanup:') { Write-Host 'FAIL cleanup reported an error'; $ok = $false }
    if (-not (Test-Path -LiteralPath $sentinel) -or [IO.File]::ReadAllText($sentinel) -ne 'do not delete me') { Write-Host 'FAIL sentinel was removed or changed'; $ok = $false }
    if ([IO.File]::ReadAllText($doc) -ne 'doc body') { Write-Host 'FAIL doc not restored'; $ok = $false }
    if ([IO.File]::ReadAllText($view) -ne 'view body') { Write-Host 'FAIL view not restored'; $ok = $false }
    if ($code -eq 0) { Write-Host 'FAIL editor-save reported success on a fixture that must fail'; $ok = $false }
    if (-not $ok) { Write-Host $out }
    if ($ok) { Write-Host 'PASS selftest' }
    exit ([int](-not $ok))
}
finally { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue }
