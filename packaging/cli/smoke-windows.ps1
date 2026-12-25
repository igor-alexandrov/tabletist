# Smoke-test the packaged standalone command line on Windows, as smoke.sh
# does on Linux: install the archive under Program Files as README-CLI.md
# says, provision the real root with a SQLite Bookshop snapshot, run the
# commands through cmd as an ordinary user made for it, install again over
# it, and uninstall.
#
#   packaging/cli/smoke-windows.ps1 <tabletist-cli-<tag>-<target>.zip>
#
# For a machine that is thrown away after the job, and no other: it makes a
# user and writes under ProgramData and Program Files. It stops where any of
# that is there already, since it is someone's. For Windows PowerShell 5.1.
param([Parameter(Mandatory = $true)][string] $Archive)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Stop-Here([string] $why) {
    [Console]::Error.WriteLine("smoke-windows.ps1: $why")
    exit 2
}
if ($env:TABLETIST_STANDALONE_DISPOSABLE -ne '1' -or $env:GITHUB_ACTIONS -ne 'true') {
    Stop-Here 'only for a disposable CI runner'
}
if ($env:OS -ne 'Windows_NT') { Stop-Here 'only for Windows' }

$top = 'C:\ProgramData\Tabletist'
$root = "$top\Standalone"
$installed = Join-Path $env:ProgramFiles 'Tabletist CLI'
$cli = "$installed\tabletist-cli.exe"
$user = 'tabletistsmoke'
foreach ($there in $top, $installed) {
    if (Test-Path -LiteralPath $there) { Stop-Here "$there is there already" }
}
if (Get-LocalUser -Name $user -ErrorAction SilentlyContinue) {
    Stop-Here "there is a user $user already"
}

$script:failures = 0
function Add-Failure([string] $what) {
    Write-Host "FAILED: $what"
    $script:failures += 1
}
function Invoke-Program {
    $program, $words = $args
    & $program @words
    if ($LASTEXITCODE -ne 0) { throw "$program $words exited $LASTEXITCODE" }
}
# Gives a folder its owner and whole access control list at once.
function Set-Security([string] $folder, [string] $sddl) {
    $security = New-Object System.Security.AccessControl.DirectorySecurity
    $security.SetSecurityDescriptorSddlForm($sddl)
    [IO.Directory]::SetAccessControl($folder, $security)
}

# Windows' own SQLite makes the snapshot: a runner may have no other.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Sqlite {
    [DllImport("winsqlite3.dll", CharSet = CharSet.Ansi)]
    static extern int sqlite3_open(string file, out IntPtr db);
    [DllImport("winsqlite3.dll", CharSet = CharSet.Ansi)]
    static extern int sqlite3_exec(IntPtr db, string sql, IntPtr row, IntPtr with, IntPtr error);
    [DllImport("winsqlite3.dll")]
    static extern int sqlite3_close(IntPtr db);
    public static void Make(string file, string sql) {
        IntPtr db;
        int opened = sqlite3_open(file, out db);
        int ran = opened == 0 ? sqlite3_exec(db, sql, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero) : opened;
        int closed = sqlite3_close(db);
        if (ran != 0 || closed != 0) throw new Exception("SQLite said " + ran + ", " + closed);
    }
}
'@

$dir = Join-Path $env:SystemDrive "\tabletist smoke $([guid]::NewGuid().ToString('N'))"
$made = $false
try {
    Write-Host "== 1. install $Archive under $installed"
    $null = New-Item -ItemType Directory -Path $dir
    Expand-Archive -LiteralPath $Archive -DestinationPath "$dir\unpacked"
    $folder = "$dir\unpacked\$([IO.Path]::GetFileNameWithoutExtension($Archive))"
    Get-ChildItem -LiteralPath $folder | Format-Table Name, Length
    if (Test-Path -LiteralPath "$folder\tabletist-portable.txt") { Add-Failure "the archive has the app's portable marker" }
    function Install-It {
        $null = New-Item -ItemType Directory -Force -Path $installed
        Copy-Item -Path "$folder\*" -Destination $installed -Force
    }
    Install-It
    $files = @(Get-ChildItem -LiteralPath $installed | ForEach-Object { $_.Name } | Sort-Object) -join ' '
    if ($files -ne 'LICENSE README-CLI.md tabletist-cli.exe THIRD_PARTY_NOTICES.md') { Add-Failure "installed: $files" }
    Invoke-Program $cli --version

    Write-Host '== 2. the workload''s user: in Users, not in Administrators'
    $bytes = [byte[]]::new(24)
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    $password = 'aA1!' + [Convert]::ToBase64String($bytes)
    Write-Host "::add-mask::$password"
    $secret = ConvertTo-SecureString $password -AsPlainText -Force
    $null = New-LocalUser -Name $user -Password $secret -Description 'Tabletist CI'
    $made = $true
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $user
    $sid = (Get-LocalUser -Name $user).SID.Value
    $credential = New-Object System.Management.Automation.PSCredential("$env:COMPUTERNAME\$user", $secret)
    # Where the user writes what each command said.
    Invoke-Program icacls $dir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' `
        '*S-1-5-32-544:(OI)(CI)F' "*${sid}:(OI)(CI)M" /Q

    Write-Host '== 3. the trusted root, a policy, a snapshot, a profile and its audit folder'
    $null = New-Item -ItemType Directory -Path $top
    Set-Security $top 'O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)'
    $null = New-Item -ItemType Directory -Path "$root\profiles", "$root\snapshots", "$root\audit\ci\$sid"
    $utf8 = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::WriteAllText("$root\managed.toml", "version = 1`n", $utf8)
    [Sqlite]::Make("$root\snapshots\shop.sqlite3", @'
PRAGMA journal_mode = DELETE;
CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT NOT NULL, author_id INTEGER);
CREATE TABLE customers (id INTEGER PRIMARY KEY, email TEXT NOT NULL);
INSERT INTO books VALUES (1, 'Notes on the Engine', 1), (2, 'Passages from a Life', 2), (3, 'Sketch of the Engine', 1);
INSERT INTO customers VALUES (1, 'reader@example.com');
'@)
    function Set-Profile([string] $allowed) {
        [IO.File]::WriteAllText("$root\profiles\ci.toml", @"
version = 1
description = "CI reads of the Bookshop"
allowed_sids = ["$allowed"]

[connections.shop]
engine = "sqlite"
access = "read"
path = '$root\snapshots\shop.sqlite3'
hidden = ["customers"]

[[connections.shop.queries]]
name = "books_by_author"
revision = 1
title = "Books by an author"
sql = "SELECT title FROM books WHERE author_id = ? ORDER BY id"
parameters = [{ name = "author", type = "integer" }]
slots = [0]
columns = [{ name = "title", kind = "text" }]

[connections.reports]
engine = "sqlite"
access = "published"
path = '$root\snapshots\shop.sqlite3'

[[connections.reports.queries]]
name = "titles"
revision = 1
title = "Every title"
sql = "SELECT title FROM books ORDER BY id"
columns = [{ name = "title", kind = "text" }]
"@, $utf8)
        Invoke-Program icacls "$root\profiles\ci.toml" /setowner '*S-1-5-32-544' /Q
    }
    Set-Profile $sid
    # What this account makes may be its own, not the administrators'.
    Invoke-Program icacls $root /setowner '*S-1-5-32-544' /T /Q
    Set-Security "$root\audit\ci\$sid" "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200ab;;;$sid)(A;OIIO;FA;;;$sid)"

    # `Confirm-Said CODE TEXT ARGUMENTS`: tabletist-cli, as the user and
    # through cmd, ends with CODE, and what it writes holds TEXT.
    $script:asked = 0
    function Confirm-Said([int] $code, [string] $text, [string] $arguments) {
        $script:asked += 1
        $said = "$dir\said $($script:asked).txt"
        $ask = Start-Process -FilePath "$env:SystemRoot\System32\cmd.exe" -WorkingDirectory $dir `
            -ArgumentList "/d /s /c `"`"$cli`" $arguments > `"$said`" 2>&1 < nul`"" `
            -Credential $credential -LoadUserProfile -WindowStyle Hidden -PassThru
        $null = $ask.Handle
        if (-not $ask.WaitForExit(60000)) { $ask.Kill(); throw "$arguments did not end" }
        $output = [IO.File]::ReadAllText($said)
        Write-Host "> tabletist-cli $arguments"
        Write-Host $output.Trim()
        Write-Host "exit $($ask.ExitCode)"
        if ($ask.ExitCode -ne $code) { Add-Failure "$arguments ended with $($ask.ExitCode), not $code" }
        if (-not $output.Contains($text)) { Add-Failure "$arguments did not say $text" }
    }
    function Confirm-Answers {
        Confirm-Said 0 '"ready":true' '--profile ci doctor --format json'
        Confirm-Said 0 '"shop"' '--profile ci connections --format json'
        Confirm-Said 0 'Sketch of the Engine' '--profile ci run shop books_by_author --param author=1 --format json'
        Confirm-Said 0 'Passages from a Life' '--profile ci run reports titles --format csv'
        Confirm-Said 0 'Passages from a Life' '--profile ci query shop "SELECT title FROM books WHERE id = ?" --params "[2]" --format json'
    }
    Write-Host "== 4. the examples and refusals, as $user"
    Confirm-Answers
    Confirm-Said 5 'table_hidden' '--profile ci query shop "SELECT * FROM customers" --format json'
    Confirm-Said 5 'operations_only' '--profile ci query reports "SELECT 1" --format json'
    Confirm-Said 2 'not_in_standalone' '--profile ci mcp'

    Write-Host '== 5. revocation, at the next command'
    Set-Profile 'S-1-5-21-1-2-3-65000'
    Confirm-Said 3 'profile_not_allowed' '--profile ci connections --format json'
    Set-Profile $sid

    Write-Host '== 6. install over it: the profile, policy and log stay'
    Install-It
    Confirm-Answers
    $log = "$root\audit\ci\$sid\audit.sqlite3"
    if (-not (Test-Path -LiteralPath $log) -or (Get-Item -LiteralPath $log).Length -eq 0) { Add-Failure 'no audit log' }
    if (Get-Process -Name tabletist-cli -ErrorAction SilentlyContinue) { Add-Failure 'a tabletist-cli is left running' }

    Write-Host '== 7. uninstall: the program goes, the administrator''s files stay'
    Remove-Item -LiteralPath $installed -Recurse -Force
    if (Test-Path -LiteralPath $installed) { Add-Failure 'still installed' }
    foreach ($kept in "$root\managed.toml", "$root\profiles\ci.toml", $log) {
        if (-not (Test-Path -LiteralPath $kept)) { Add-Failure "$kept went with the program" }
    }
} finally {
    # Only what this script made: each was looked for before.
    Remove-Item -LiteralPath $top, $installed, $dir -Recurse -Force -ErrorAction SilentlyContinue
    if ($made) { Remove-LocalUser -Name $user -ErrorAction SilentlyContinue }
}
if ($script:failures -ne 0) {
    Write-Host "smoke test: $($script:failures) failures"
    exit 1
}
Write-Host 'smoke test passed'
exit 0
