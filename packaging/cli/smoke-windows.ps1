# Smoke-test the packaged standalone command line on Windows, as smoke.sh
# does on Linux: install the archive under Program Files as README-CLI.md
# says, provision the real root with the website's own steps
# (docs/src/content/docs/standalone-command-line.md, run as they are written)
# and a SQLite Bookshop snapshot, run the commands through cmd as the
# ordinary user they make, install again over it, and uninstall.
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
# The guide's.
$user = 'ci'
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
    $program = $args[0]
    # A list, of one too: @words would pass a single word letter by letter.
    $words = @($args | Select-Object -Skip 1)
    & $program @words
    if ($LASTEXITCODE -ne 0) { throw "$program $words exited $LASTEXITCODE" }
}
# The website's step that holds $marker, as it is written there.
$guide = [IO.File]::ReadAllText("$PSScriptRoot\..\..\docs\src\content\docs\standalone-command-line.md")
function Get-Step([string] $marker) {
    $steps = @([regex]::Matches($guide, '(?s)```powershell\r?\n(.*?)```') |
        ForEach-Object { $_.Groups[1].Value } | Where-Object { $_.Contains($marker) })
    if ($steps.Count -ne 1) { throw "the guide has $($steps.Count) steps with $marker" }
    [scriptblock]::Create($steps[0])
}
# What an administrator types at the guide's two prompts.
function Read-Host {
    param([string] $Prompt, [switch] $AsSecureString)
    $secret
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
$laid = $false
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
    $made = $true
    . (Get-Step 'New-LocalUser ci')
    $sid = (Get-LocalUser -Name $user).SID.Value
    # Where the user writes what each command said.
    Invoke-Program icacls $dir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' `
        '*S-1-5-32-544:(OI)(CI)F' "*${sid}:(OI)(CI)M" /Q

    Write-Host '== 3. the trusted root, a policy, a snapshot, a profile and its audit folder'
    . (Get-Step 'function New-Held')
    # The guide's block reads these from the folder it is run in.
    $inputs = "$dir\the administrator's"
    $null = New-Item -ItemType Directory -Path $inputs
    Copy-Item "$PSScriptRoot\..\..\crates\tabletist-db\tests\tls\ca.pem" "$inputs\bookshop-ca.pem"
    [Sqlite]::Make("$inputs\shop.sqlite3", @'
PRAGMA journal_mode = DELETE;
CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT NOT NULL, author_id INTEGER);
CREATE TABLE customers (id INTEGER PRIMARY KEY, email TEXT NOT NULL);
INSERT INTO books VALUES (1, 'Notes on the Engine', 1), (2, 'Passages from a Life', 2), (3, 'Sketch of the Engine', 1);
INSERT INTO customers VALUES (1, 'reader@example.com');
'@)
    function Set-Profile([string] $file, [string] $allowed) {
        [IO.File]::WriteAllText($file, @"
version = 1
description = "CI reads of the Bookshop"
allowed_sids = ["$allowed"]

[connections.shop]
engine = "sqlite"
access = "read"
path = '$root\snapshots\ci\shop.sqlite3'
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
path = '$root\snapshots\ci\shop.sqlite3'

[[connections.reports.queries]]
name = "titles"
revision = 1
title = "Every title"
sql = "SELECT title FROM books ORDER BY id"
columns = [{ name = "title", kind = "text" }]

# No server is there: doctor looks at its files, and opens nothing.
[connections.bookshop]
engine = "postgres"
access = "read"
host = "db.internal.example"
port = 5432
database = "bookshop"
user = "tabletist_ci"
password_file = 'secrets\ci\bookshop.password'
ca_file = 'ca\bookshop-ca.pem'
"@)
    }
    # The guide's block puts the user's SID in.
    Set-Profile "$inputs\ci.toml" 'the workload'
    Push-Location -LiteralPath $inputs
    try { . (Get-Step 'New-Held $top $users') } finally { Pop-Location }
    $laid = $true
    # Run again, it stops at the first folder and changes nothing.
    $before = [IO.File]::ReadAllText("$root\profiles\ci.toml")
    [IO.File]::WriteAllText("$inputs\ci.toml", 'another')
    $stopped = ''
    Push-Location -LiteralPath $inputs
    try { . (Get-Step 'New-Held $top $users') } catch { $stopped = "$_" } finally { Pop-Location }
    Write-Host "again: $stopped"
    if (-not $stopped.StartsWith("$top is there already")) { Add-Failure 'the guide ran over an installation' }
    if ([IO.File]::ReadAllText("$root\profiles\ci.toml") -ne $before) { Add-Failure 'the profile was changed' }

    # `Confirm-Said CODE TEXT ARGUMENTS`: tabletist-cli, as the user and
    # through cmd, ends with CODE, and what it writes holds TEXT.
    $script:asked = 0
    function Confirm-Said([int] $code, [string] $text, [string] $arguments) {
        $script:asked += 1
        $said = "$dir\said $($script:asked).txt"
        # Started here and not by Start-Process, which looks the process up
        # by its number after it started it: one that has ended by then has
        # no exit code.
        $start = New-Object Diagnostics.ProcessStartInfo
        $start.FileName = "$env:SystemRoot\System32\cmd.exe"
        $start.Arguments = "/d /s /c `"`"$cli`" $arguments > `"$said`" 2>&1 < nul`""
        $start.WorkingDirectory = $dir
        $start.UserName = $user
        $start.Domain = $env:COMPUTERNAME
        $start.Password = $secret
        $start.LoadUserProfile = $true
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $ask = [Diagnostics.Process]::Start($start)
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
    Set-Profile "$root\profiles\ci.toml.new" 'S-1-5-21-1-2-3-65000'
    Publish-Held "$root\profiles\ci.toml"
    Confirm-Said 3 'profile_not_allowed' '--profile ci connections --format json'
    Set-Profile "$root\profiles\ci.toml.new" $sid
    Publish-Held "$root\profiles\ci.toml"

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
    # Only what this script made: a folder the guide's block refused is not.
    if ($laid) { Remove-Item -LiteralPath $top -Recurse -Force -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $installed, $dir -Recurse -Force -ErrorAction SilentlyContinue
    if ($made) { Remove-LocalUser -Name $user -ErrorAction SilentlyContinue }
}
if ($script:failures -ne 0) {
    Write-Host "smoke test: $($script:failures) failures"
    exit 1
}
Write-Host 'smoke test passed'
exit 0
