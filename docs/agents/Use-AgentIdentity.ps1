<#
.SYNOPSIS
  Act as one agent's GitHub App in this shell: mint a 1-hour installation token.
.DESCRIPTION
  Dot-source, then call:   . .\Use-AgentIdentity.ps1; Use-AgentIdentity nano-claude-code
  Needs PowerShell 7+. Sets GH_TOKEN and the git author/committer for this shell only.
  Inputs (never in the repo), in $HOME\.agent-ids\ :
    apps.json     {"<slug>": "<Client ID>", ...}
    <slug>.pem    that App's private key
  After the first use run `gh auth setup-git` once so `git push` uses GH_TOKEN.
#>
#requires -Version 7
Set-StrictMode -Version Latest

function ConvertTo-B64Url([byte[]]$Bytes) {
    [Convert]::ToBase64String($Bytes).TrimEnd('=').Replace('+', '-').Replace('/', '_')
}

function New-AppJwt([string]$ClientId, [string]$PemPath) {
    $rsa = [Security.Cryptography.RSA]::Create()
    $rsa.ImportFromPem((Get-Content -Raw -LiteralPath $PemPath))
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    $enc = { param($o) ConvertTo-B64Url ([Text.Encoding]::UTF8.GetBytes(($o | ConvertTo-Json -Compress))) }
    $head = & $enc @{ alg = 'RS256'; typ = 'JWT' }
    $body = & $enc @{ iat = $now - 60; exp = $now + 540; iss = $ClientId }
    $sig = $rsa.SignData([Text.Encoding]::UTF8.GetBytes("$head.$body"),
        [Security.Cryptography.HashAlgorithmName]::SHA256,
        [Security.Cryptography.RSASignaturePadding]::Pkcs1)
    "$head.$body.$(ConvertTo-B64Url $sig)"
}

function Use-AgentIdentity {
    param(
        [Parameter(Mandatory)][string]$Slug,
        [string]$Owner = 'Rusty-Mill',
        [string]$Repo = 'rusty_mill'
    )
    $dir = Join-Path $HOME '.agent-ids'
    $pem = Join-Path $dir "$Slug.pem"
    $ids = Get-Content -Raw (Join-Path $dir 'apps.json') | ConvertFrom-Json -AsHashtable
    if (-not $ids.ContainsKey($Slug)) { throw "No Client ID for '$Slug' in apps.json" }
    if (-not (Test-Path $pem)) { throw "Missing key $pem" }

    $api = 'https://api.github.com'
    $jwt = @{ Authorization = "Bearer $(New-AppJwt $ids[$Slug] $pem)"; Accept = 'application/vnd.github+json' }
    $inst = Invoke-RestMethod "$api/repos/$Owner/$Repo/installation" -Headers $jwt
    $tok = Invoke-RestMethod "$api/app/installations/$($inst.id)/access_tokens" -Method Post -Headers $jwt `
        -Body (@{ repositories = @($Repo) } | ConvertTo-Json) -ContentType 'application/json'
    $bot = "$($inst.app_slug)[bot]"
    $botId = (Invoke-RestMethod "$api/users/$([uri]::EscapeDataString($bot))").id

    $env:GH_TOKEN = $tok.token
    $env:GIT_AUTHOR_NAME = $env:GIT_COMMITTER_NAME = $bot
    $env:GIT_AUTHOR_EMAIL = $env:GIT_COMMITTER_EMAIL = "$botId+$bot@users.noreply.github.com"
    Write-Host "Acting as $bot; token expires $($tok.expires_at) (scoped to $Owner/$Repo)."
}
