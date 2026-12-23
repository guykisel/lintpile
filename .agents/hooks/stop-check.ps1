$ErrorActionPreference = 'Stop'

function Allow-Stop {
    Write-Output '{"decision":"allow"}'
    exit 0
}

try {
    $raw = [Console]::In.ReadToEnd()
    if ([string]::IsNullOrWhiteSpace($raw)) {
        Allow-Stop
    }

    $payload = $raw | ConvertFrom-Json

    # Only gate normal idle turn completions, and never loop after a prior continuation.
    if ($payload.terminationReason -ne 'NO_TOOL_CALL' -or $payload.continuationActive -eq $true -or $payload.fullyIdle -eq $false) {
        Allow-Stop
    }

    $repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
    $gitStatus = @(git -C $repoRoot status --porcelain 2>$null)
    if ($LASTEXITCODE -ne 0 -or $gitStatus.Count -eq 0) {
        Allow-Stop
    }

    $changedPaths = @()
    foreach ($line in $gitStatus) {
        if ($line.Length -lt 4) { continue }
        $relPath = $line.Substring(3).Trim().Trim('"')
        if ($relPath -match ' -> ') {
            $relPath = ($relPath -split ' -> ')[-1].Trim('"')
        }
        if (-not [string]::IsNullOrWhiteSpace($relPath)) {
            $changedPaths += $relPath
        }
    }

    if ($changedPaths.Count -eq 0) {
        Allow-Stop
    }

    $failures = [System.Collections.Generic.List[string]]::new()

    $hasRustChanges = $changedPaths | Where-Object { $_ -like '*.rs' } | Select-Object -First 1
    if ($hasRustChanges -and (Get-Command mise -ErrorAction SilentlyContinue)) {
        Push-Location $repoRoot
        try {
            $fmtOut = mise exec -- cargo fmt --all -- --check 2>&1 | Out-String
            if ($LASTEXITCODE -ne 0) {
                $snippet = $fmtOut.Trim()
                if ($snippet.Length -gt 600) { $snippet = $snippet.Substring(0, 600) + '...' }
                $failures.Add("cargo fmt --all -- --check failed:`n$snippet")
            }
        } finally {
            Pop-Location
        }
    }

    $tomlFiles = @($changedPaths | Where-Object { $_ -like '*.toml' } | ForEach-Object { Join-Path $repoRoot $_ } | Where-Object { Test-Path -LiteralPath $_ })
    if ($tomlFiles.Count -gt 0 -and (Get-Command mise -ErrorAction SilentlyContinue)) {
        $taploOut = mise exec -- taplo check @tomlFiles 2>&1 | Out-String
        if ($LASTEXITCODE -ne 0) {
            $snippet = $taploOut.Trim()
            if ($snippet.Length -gt 600) { $snippet = $snippet.Substring(0, 600) + '...' }
            $failures.Add("taplo check failed:`n$snippet")
        }
    }

    if (Get-Command mise -ErrorAction SilentlyContinue) {
        Push-Location $repoRoot
        try {
            $vetOut = mise exec -- cargo run --locked --quiet -p vetkit-cli -- check --no-cache --format agent 2>&1 | Out-String
            if ($LASTEXITCODE -ne 0) {
                $snippet = $vetOut.Trim()
                if ($snippet.Length -gt 800) { $snippet = $snippet.Substring(0, 800) + '...' }
                $failures.Add("vetkit check failed:`n$snippet")
            }
        } finally {
            Pop-Location
        }
    }

    if ($failures.Count -gt 0) {
        @{
            decision = 'continue'
            reason   = "Pre-stop verification failed:`n`n" + ($failures -join "`n`n") + "`n`nPlease fix these issues before finishing."
        } | ConvertTo-Json -Compress
        exit 0
    }

    Allow-Stop
} catch {
    Allow-Stop
}
