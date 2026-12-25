# Checks Invoke-Program of standalone-windows.ps1 and packaging/cli/
# smoke-windows.ps1, read from each as it is written there: a program gets
# each argument whole, where there is one and where there are several, and
# one that fails stops the script. Changes nothing outside a folder of its
# own in the temporary folder. For Windows PowerShell 5.1; the newer one runs
# it too, on Linux as well.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$dir = Join-Path ([IO.Path]::GetTempPath()) "invoke program $([guid]::NewGuid().ToString('N'))"
$null = New-Item -ItemType Directory -Path $dir
$failures = 0
try {
    # A program that says each argument on a line of its own, in brackets,
    # and one that fails.
    if ($env:OS -eq 'Windows_NT') {
        $says = Join-Path $dir 'says.cmd'
        $fails = Join-Path $dir 'fails.cmd'
        [IO.File]::WriteAllText($says, (@('@echo off', ':next', 'if "%~1"=="" exit /b 0',
            'echo [%~1]', 'shift', 'goto next', '') -join "`r`n"))
        [IO.File]::WriteAllText($fails, "@exit /b 3`r`n")
    } else {
        $says = Join-Path $dir 'says'
        $fails = Join-Path $dir 'fails'
        [IO.File]::WriteAllText($says, "#!/bin/sh`nfor each; do printf '[%s]\n' `"`$each`"; done`n")
        [IO.File]::WriteAllText($fails, "#!/bin/sh`nexit 3`n")
        chmod 755 $says $fails
    }
    foreach ($script in 'standalone-windows.ps1', '../cli/smoke-windows.ps1') {
        $path = (Resolve-Path (Join-Path $PSScriptRoot $script)).Path
        $tokens = $null
        $errors = $null
        $read = [Management.Automation.Language.Parser]::ParseFile($path, [ref] $tokens, [ref] $errors)
        $found = @($read.FindAll({ param($node)
            $node -is [Management.Automation.Language.FunctionDefinitionAst] -and
            $node.Name -eq 'Invoke-Program' }, $true))
        if ($found.Count -ne 1) { throw "$script has $($found.Count) of Invoke-Program" }
        . ([scriptblock]::Create($found[0].Extent.Text))

        $cases = [ordered] @{
            'none' = @('', { Invoke-Program $says })
            'one' = @('[--version]', { Invoke-Program $says --version })
            'one with spaces' = @('[a b c]', { Invoke-Program $says 'a b c' })
            'several' = @('[build][--locked][-p][tabletist]',
                { Invoke-Program $says build --locked -p tabletist })
            'several with spaces' = @('[C:\a folder\b][/grant:r][*S-1-5-18:(OI)(CI)F]',
                { Invoke-Program $says 'C:\a folder\b' /grant:r '*S-1-5-18:(OI)(CI)F' })
        }
        foreach ($case in $cases.Keys) {
            $expected, $run = $cases[$case]
            $said = ''
            try { $said = @(& $run) -join '' } catch { $said = "stopped: $_" }
            if ($said -cne $expected) {
                Write-Host "FAILED: $script, ${case}: $said, not $expected"
                $failures += 1
            }
        }
        $stopped = ''
        try { Invoke-Program $fails --version } catch { $stopped = "$_" }
        if (-not $stopped.EndsWith('--version exited 3')) {
            Write-Host "FAILED: $script, a program that fails: $stopped"
            $failures += 1
        }
    }
} finally {
    Remove-Item -LiteralPath $dir -Recurse -Force
}
if ($failures -ne 0) { exit 1 }
Write-Host 'Invoke-Program passes each argument whole, in both scripts'
exit 0
