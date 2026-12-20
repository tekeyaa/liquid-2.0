$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
function Invoke-Checked {
    param([Parameter(ValueFromRemainingArguments = $true)][string[]] $Arguments)
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) { throw "cargo $Arguments failed: $LASTEXITCODE" }
}
Invoke-Checked fmt --check
Invoke-Checked clippy --all-targets -- -D warnings
Invoke-Checked test --all-targets
Invoke-Checked build --release
Write-Host 'Build complete. Put a trusted mpv Windows distribution in target/release/mpv/ before running.'
