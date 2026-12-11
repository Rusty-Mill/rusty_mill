<#
Self-test for editor-save.ps1 on plain files in a fresh temp folder: no mount, no driver, no host changes
beyond that folder. Proves a pre-existing file at the temp name survives a failed create.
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
    & $shell -NoProfile -File (Join-Path $PSScriptRoot 'editor-save.ps1') -Doc $doc -View $view -ConfirmDisposable -TempName '.sentinel' *> $null

    $ok = $true
    if (-not (Test-Path -LiteralPath $sentinel) -or [IO.File]::ReadAllText($sentinel) -ne 'do not delete me') { Write-Host 'FAIL sentinel was removed or changed'; $ok = $false }
    if ([IO.File]::ReadAllText($doc) -ne 'doc body') { Write-Host 'FAIL doc not restored'; $ok = $false }
    if ([IO.File]::ReadAllText($view) -ne 'view body') { Write-Host 'FAIL view not restored'; $ok = $false }
    if ($LASTEXITCODE -eq 0) { Write-Host 'FAIL editor-save reported success on a fixture that must fail'; $ok = $false }
    if ($ok) { Write-Host 'PASS selftest' }
    exit ([int](-not $ok))
}
finally { Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue }
