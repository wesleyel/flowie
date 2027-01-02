# Parse every DevOps PowerShell file without executing publishing or packaging code.
$ErrorActionPreference = 'Stop'
$failed = @()
$files = Get-ChildItem -LiteralPath $PSScriptRoot -Filter '*.ps1' -File -Recurse
foreach ($file in $files) {
    $tokens = $null
    $errors = $null
    [System.Management.Automation.Language.Parser]::ParseFile($file.FullName, [ref]$tokens, [ref]$errors) | Out-Null
    foreach ($parseError in $errors) {
        $failed += "$($file.Name): $($parseError.Message)"
    }
}
if ($failed.Count -gt 0) {
    throw ($failed -join "`n")
}
Write-Output "PowerShell syntax OK ($($files.Count) files)"
