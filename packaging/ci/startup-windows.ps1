# Login start on Windows with the real Task Scheduler
# (crates/tabletist-core/tests/startup_native.rs):
#
#   packaging/ci/startup-windows.ps1 <startup_native test program>
#
# For a machine that is thrown away after the job, and no other: it makes an
# ordinary user, a folder on C: and scheduled tasks. The program that is
# started is a stand-in, which only writes down that it was. Nobody logs on
# at a runner's screen as that user, so what their task does when it runs is
# seen with a copy of it for the runner's own user, which this script starts.
# For Windows PowerShell 5.1, and in ASCII, as that reads a script.
param([Parameter(Mandatory)][string] $tests)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Stop-Here([string] $why) {
    [Console]::Error.WriteLine("startup-windows.ps1: $why")
    exit 2
}

if ($env:TABLETIST_STARTUP_DISPOSABLE -ne '1' -or $env:GITHUB_ACTIONS -ne 'true') {
    Stop-Here 'only for a disposable CI runner'
}
if ($env:OS -ne 'Windows_NT') { Stop-Here 'only for Windows' }

$user = 'tabletiststartup'
$dir = 'C:\tabletist startup'
$name = 'dev.tabletist.Tabletist.service'
if (Get-LocalUser -Name $user -ErrorAction SilentlyContinue) { Stop-Here "there is a user $user" }
if (Test-Path -LiteralPath $dir) { Stop-Here "$dir is there already" }
if (Get-ScheduledTask -TaskPath '\' -TaskName "$name*" -ErrorAction SilentlyContinue) {
    Stop-Here 'there is such a task already'
}

function Invoke-Icacls {
    icacls @args /Q
    if ($LASTEXITCODE -ne 0) { throw "icacls $args exited $LASTEXITCODE" }
}

# What XML, a command line and Task Scheduler could read as their own.
$folder = "$dir\R&D $([char]0xE9) (1) it's"
$program = "$folder\tabletist.exe"
$started = "$folder\started"
$made = $false
$unproved = $null
try {
    # Its password is made here, never shown, and used by this script alone.
    $bytes = [byte[]]::new(24)
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    $password = 'aA1!' + [Convert]::ToBase64String($bytes)
    Write-Host "::add-mask::$password"
    $secret = ConvertTo-SecureString $password -AsPlainText -Force
    $null = New-LocalUser -Name $user -Password $secret -Description 'Tabletist CI'
    $made = $true
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $user
    $sid = (Get-LocalUser -Name $user).SID.Value
    if (Get-LocalGroupMember -SID 'S-1-5-32-544' | Where-Object { $_.SID.Value -eq $sid }) {
        throw "$user is an administrator"
    }
    Write-Host "the user is $sid"

    # Nobody but that user and administrators may write the program.
    $null = New-Item -ItemType Directory -Path $folder
    Invoke-Icacls $dir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' `
        '*S-1-5-32-544:(OI)(CI)F' "*${sid}:(OI)(CI)M"
    Add-Type -OutputAssembly $program -OutputType WindowsApplication -TypeDefinition @'
using System;
using System.IO;
using System.Threading;
static class Program {
    static void Main(string[] words) {
        File.WriteAllLines(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "started"), words);
        Thread.Sleep(600000);
    }
}
'@
    Copy-Item -LiteralPath $tests -Destination "$dir\tests.exe"
    Invoke-Icacls $dir /setowner '*S-1-5-32-544' /T

    # One phase of the test, as the ordinary user.
    function Invoke-Phase([string] $phase) {
        $start = New-Object Diagnostics.ProcessStartInfo
        $start.FileName = "$dir\tests.exe"
        $start.Arguments = '--nocapture'
        $start.WorkingDirectory = $dir
        $start.UserName = $user
        $start.Domain = $env:COMPUTERNAME
        $start.Password = $secret
        $start.LoadUserProfile = $true
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $start.RedirectStandardOutput = $true
        $start.RedirectStandardError = $true
        # Who the user is comes from their token, whatever these say.
        $start.EnvironmentVariables['USERNAME'] = 'nobody'
        $start.EnvironmentVariables['USERDOMAIN'] = 'NOWHERE'
        $start.EnvironmentVariables['TABLETIST_STARTUP_PHASE'] = $phase
        $start.EnvironmentVariables['TABLETIST_STARTUP_PROGRAM'] = $program
        $process = [Diagnostics.Process]::Start($start)
        $said = $process.StandardOutput.ReadToEndAsync()
        $failed = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(120000)) {
            $process.Kill()
            throw "phase $phase took too long"
        }
        Write-Host $said.Result $failed.Result
        if ($process.ExitCode -ne 0) { throw "phase $phase exited $($process.ExitCode)" }
        if ($said.Result -match 'SKIPPED') { throw "phase $phase was skipped" }
    }

    Write-Host '--- Turned on by an ordinary user'
    Invoke-Phase 'on'
    $xml = Export-ScheduledTask -TaskPath '\' -TaskName "$name.$sid"
    Write-Host $xml
    # In quotes, as it was written: the path has spaces.
    $command = ([xml] $xml).Task.Actions.Exec.Command
    if ($command -ne "`"$program`"") { throw "the task's command is $command" }
    # Whose rights it has is by SID. Whose logon starts it Windows may give
    # back by name.
    $runs = ([xml] $xml).Task.Principals.Principal.UserId
    $starts = ([xml] $xml).Task.Triggers.LogonTrigger.UserId
    if ($runs -ne $sid) { throw "the task runs as $runs" }
    if ($starts -notin $sid, "$env:COMPUTERNAME\$user") { throw "a logon of $starts starts it" }
    $task = Get-ScheduledTask -TaskPath '\' -TaskName "$name.$sid"
    $is = "$($task.State) $($task.Principal.LogonType) $($task.Principal.RunLevel)"
    if ($is -ne 'Ready Interactive Limited') { throw "the task is $is" }
    Start-Sleep -Seconds 3
    if (Test-Path -LiteralPath $started) { throw 'turning it on started it' }

    Write-Host '--- What an elevated program is told'
    $env:TABLETIST_STARTUP_PHASE = 'look'
    $env:TABLETIST_STARTUP_PROGRAM = $program
    & "$dir\tests.exe" --nocapture
    if ($LASTEXITCODE -ne 0) { throw "phase look exited $LASTEXITCODE" }

    Write-Host '--- The same task for the runner''s user, started'
    $me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    # Both users by their place, however each is written.
    $other = [xml] $xml
    $other.Task.Principals.Principal.UserId = $me
    $other.Task.Triggers.LogonTrigger.UserId = $me
    $about = $other.Task.RegistrationInfo
    foreach ($uri in @($about.ChildNodes | Where-Object { $_.LocalName -eq 'URI' })) {
        $null = $about.RemoveChild($uri)
    }
    $copy = $other.OuterXml
    if ($copy.Contains($sid) -or $copy.Contains("\$user<")) { throw 'the copy still names the user' }
    $null = Register-ScheduledTask -TaskPath '\' -TaskName "$name.run" -Xml $copy
    Start-Sleep -Seconds 3
    if (Test-Path -LiteralPath $started) { throw 'registering it started it' }
    Start-ScheduledTask -TaskPath '\' -TaskName "$name.run"
    foreach ($try in 1..100) {
        if (Test-Path -LiteralPath $started) { break }
        Start-Sleep -Milliseconds 200
    }
    if (Test-Path -LiteralPath $started) {
        Start-Sleep -Seconds 1
        $words = (Get-Content -LiteralPath $started) -join ' '
        if ($words -ne 'serve --at-login') { throw "it was started with: $words" }
        $running = Get-Process -Name tabletist
        if (@($running).Count -ne 1 -or $running.Path -ne $program) {
            throw "it runs $(@($running).Path)"
        }
        function Assert-Running([string] $after) {
            Start-Sleep -Seconds 3
            if ($running.HasExited) { throw "$after ended it" }
            if (@(Get-Process -Name tabletist).Count -ne 1) { throw "$after started another" }
        }
        # A second start is passed over.
        Start-ScheduledTask -TaskPath '\' -TaskName "$name.run"
        Assert-Running 'starting it again'
        $null = Disable-ScheduledTask -TaskPath '\' -TaskName "$name.run"
        Assert-Running 'turning it off'
        $null = Register-ScheduledTask -TaskPath '\' -TaskName "$name.run" -Xml $copy -Force
        Assert-Running 'writing it again'
        Unregister-ScheduledTask -TaskPath '\' -TaskName "$name.run" -Confirm:$false
        Assert-Running 'removing it'
        Write-Host 'startup: a running service is left alone'
    } else {
        # The rest is still tried, for what it shows, and the job fails.
        $unproved = 'the task did not start its program in 20 seconds'
        Get-ScheduledTask -TaskPath '\' -TaskName "$name.run" | Format-List State
        Get-ScheduledTaskInfo -TaskPath '\' -TaskName "$name.run" | Format-List
        query user
    }

    Write-Host '--- Turned off and removed by the ordinary user'
    Invoke-Phase 'off'
    if (Get-ScheduledTask -TaskPath '\' -TaskName "$name.$sid" -ErrorAction SilentlyContinue) {
        throw 'the task is still there'
    }
    Write-Host 'startup: turned on, turned off and removed by an ordinary user'
    if ($unproved) { throw $unproved }
} finally {
    # Only what this script made: each was looked for before.
    Get-ScheduledTask -TaskPath '\' -TaskName "$name*" -ErrorAction SilentlyContinue | ForEach-Object {
        Write-Host (Export-ScheduledTask -TaskPath '\' -TaskName $_.TaskName)
        Unregister-ScheduledTask -TaskPath '\' -TaskName $_.TaskName -Confirm:$false
    }
    Get-Process -Name tabletist -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq $program } | Stop-Process -Force
    if ($made) { Remove-LocalUser -Name $user -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue
}
