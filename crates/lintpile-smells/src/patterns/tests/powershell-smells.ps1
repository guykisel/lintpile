function Invoke-Build {
    # ruleid: smells/ai-placeholder-comment
    # ... existing code ...

    # ok: smells/ai-placeholder-comment
    # Run the Unreal build graph step
    Write-Output "Building..."
}

$sample = @'
# ok: smells/ai-placeholder-comment
# ... existing code ...
'@
# ruleid: smells/ai-placeholder-comment
<# ... existing code ... #>
