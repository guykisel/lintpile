$ErrorActionPreference = 'Stop'

try {
    $raw = [Console]::In.ReadToEnd()
    if ([string]::IsNullOrWhiteSpace($raw)) {
        Write-Output '{}'
        exit 0
    }

    $payload = $raw | ConvertFrom-Json
    $cmd = [string]$payload.toolCall.args.CommandLine
    if ([string]::IsNullOrWhiteSpace($cmd)) {
        Write-Output '{}'
        exit 0
    }

    $destructivePatterns = @(
        @{ Regex = '(?i)\bgit\s+push\b.*(--force\b|--force-with-lease\b|-f\b)'; Reason = 'Force-pushing git history requires explicit user approval.' },
        @{ Regex = '(?i)\bgit\s+reset\s+--hard\b'; Reason = 'git reset --hard discards uncommitted work and requires explicit user approval.' },
        @{ Regex = '(?i)\bgit\s+clean\b.*-[a-zA-Z]*f'; Reason = 'git clean -f permanently deletes untracked files and requires explicit user approval.' },
        @{ Regex = '(?i)\bgit\s+checkout\s+--\s+\.'; Reason = 'Discarding all working-tree changes requires explicit user approval.' }
    )

    foreach ($rule in $destructivePatterns) {
        if ($cmd -match $rule.Regex) {
            @{
                decision = 'ask'
                reason   = $rule.Reason
            } | ConvertTo-Json -Compress
            exit 0
        }
    }

    Write-Output '{}'
} catch {
    Write-Output '{}'
}
