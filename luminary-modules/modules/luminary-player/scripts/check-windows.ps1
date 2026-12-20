$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '../../..')
function Invoke-Checked {
    param([Parameter(ValueFromRemainingArguments = $true)][string[]] $Arguments)
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) { throw "cargo $Arguments failed: $LASTEXITCODE" }
}
Invoke-Checked fmt -p luminary-player --check
Invoke-Checked clippy -p luminary-player --all-targets -- -D warnings
Invoke-Checked test -p luminary-player --all-targets
Invoke-Checked build -p luminary-player --release
Write-Host 'Build complete. Put a trusted mpv Windows distribution in target/release/mpv/ before running.'
