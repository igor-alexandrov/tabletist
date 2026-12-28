# Login start through an install, an update and an uninstall, with the built
# installer and the real Task Scheduler:
#
#   packaging/ci/installer-startup-windows.ps1 <setup program>
#
# For a machine that is thrown away after the job, and no other: it makes an
# ordinary user, whose own tasks and folders are all that is changed. A
# runner's user is elevated, and Tabletist tells an elevated program nothing
# of the task. No service is started here.
# For Windows PowerShell 5.1, and in ASCII, as that reads a script.
param([Parameter(Mandatory)][string] $setup)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Stop-Here([string] $why) {
    [Console]::Error.WriteLine("installer-startup-windows.ps1: $why")
    exit 2
}

if ($env:TABLETIST_STARTUP_DISPOSABLE -ne '1' -or $env:GITHUB_ACTIONS -ne 'true') {
    Stop-Here 'only for a disposable CI runner'
}
if ($env:OS -ne 'Windows_NT') { Stop-Here 'only for Windows' }

$user = 'tabletistsetup'
$dir = 'C:\tabletist setup'
$name = 'dev.tabletist.Tabletist.service'
if (Get-LocalUser -Name $user -ErrorAction SilentlyContinue) { Stop-Here "there is a user $user" }
if (Test-Path -LiteralPath $dir) { Stop-Here "$dir is there already" }
if (Get-ScheduledTask -TaskPath '\' -TaskName "$name*" -ErrorAction SilentlyContinue) {
    Stop-Here 'there is such a task already'
}

$made = $false
$sid = $null
$holder = $null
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

    $null = New-Item -ItemType Directory -Path $dir
    icacls $dir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' `
        "*${sid}:(OI)(CI)RX" /Q
    if ($LASTEXITCODE -ne 0) { throw "icacls exited $LASTEXITCODE" }
    Copy-Item -LiteralPath $setup -Destination "$dir\setup.exe"

    # A program as that user. Its environment is not touched: Windows makes
    # the user's own, where one given here would have the runner's folders.
    function Start-AsUser([string] $file, [string] $words) {
        $start = New-Object Diagnostics.ProcessStartInfo
        $start.FileName = $file
        $start.Arguments = $words
        $start.WorkingDirectory = $dir
        $start.UserName = $user
        $start.Domain = $env:COMPUTERNAME
        $start.Password = $secret
        $start.LoadUserProfile = $true
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $start.RedirectStandardOutput = $true
        $start.RedirectStandardError = $true
        [Diagnostics.Process]::Start($start)
    }

    # One that must come to an end with success, and what it wrote.
    function Invoke-AsUser([string] $file, [string] $words) {
        $process = Start-AsUser $file $words
        $said = $process.StandardOutput.ReadToEndAsync()
        $failed = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(120000)) {
            $process.Kill()
            throw "$file $words took too long"
        }
        if ($process.ExitCode -ne 0) {
            throw "$file $words exited $($process.ExitCode): $($said.Result) $($failed.Result)"
        }
        $said.Result
    }

    # The user's part of the registry stays loaded while this one runs: the
    # uninstaller goes on in a copy of itself after it has returned.
    $holder = Start-AsUser "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" `
        '-NoProfile -NonInteractive -Command "Start-Sleep -Seconds 900"'
    $profileDir = $null
    foreach ($try in 1..100) {
        $about = Get-CimInstance Win32_UserProfile -Filter "SID='$sid'"
        if ($about -and (Test-Path -LiteralPath "$($about.LocalPath)\AppData\Roaming")) {
            $profileDir = $about.LocalPath
            break
        }
        Start-Sleep -Milliseconds 200
    }
    if (-not $profileDir) { throw "$user has no profile" }
    $app = "$profileDir\AppData\Local\Programs\Tabletist"
    $command = "$app\tabletist.com"

    function Install-App {
        $null = Invoke-AsUser "$dir\setup.exe" '/SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART'
        if (-not (Test-Path -LiteralPath $command)) { throw "not installed to $app" }
    }
    function Uninstall-App {
        $null = Invoke-AsUser "$app\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART'
        foreach ($try in 1..300) {
            if (-not (Test-Path -LiteralPath $app)) { return }
            Start-Sleep -Milliseconds 200
        }
        throw "$app is left after uninstall"
    }
    function Invoke-Service([string] $program, [string] $word) {
        Invoke-AsUser $program "service $word --format json" | ConvertFrom-Json
    }
    # The task as Windows has it, whole, or nothing.
    function Get-Entry {
        if (Get-ScheduledTask -TaskPath '\' -TaskName "$name.$sid" -ErrorAction SilentlyContinue) {
            Export-ScheduledTask -TaskPath '\' -TaskName "$name.$sid"
        }
    }
    function Assert-Entry([string] $program, [string] $state) {
        $task = Get-ScheduledTask -TaskPath '\' -TaskName "$name.$sid"
        $runs = $task.Actions[0].Execute
        if ($runs -ne "`"$program`"") { throw "the task runs $runs" }
        if ("$($task.State)" -ne $state) { throw "the task is $($task.State), not $state" }
    }
    # Neither setup nor a change to the entry starts anything.
    function Assert-NothingRuns {
        $running = @(Get-Process -Name tabletist* -ErrorAction SilentlyContinue)
        if ($running.Count -ne 0) { throw "it runs: $($running.Path)" }
    }

    Write-Host '--- An install and an update add no login start'
    Install-App
    Install-App
    if (Get-Entry) { throw 'setup turned login start on' }

    Write-Host '--- An update leaves it as the person has it, on and off'
    foreach ($how in @('enable', 'Ready'), @('disable', 'Disabled')) {
        $null = Invoke-Service $command $how[0]
        Assert-Entry "$app\tabletist.exe" $how[1]
        $before = Get-Entry
        Install-App
        if ((Get-Entry) -ne $before) { throw "an update changed a task that is $($how[1])" }
        $startup = (Invoke-Service $command 'status').startup
        if ($startup.definition -ne 'current') { throw "after an update it is $($startup.definition)" }
        Assert-NothingRuns
    }

    Write-Host "--- An uninstall leaves another copy's"
    $other = "$profileDir\Another copy"
    $null = New-Item -ItemType Directory -Path $other
    Copy-Item -LiteralPath "$app\tabletist.exe", $command -Destination $other
    $moved = Invoke-Service "$other\tabletist.com" 'enable'
    if ($moved.entry -ne 'repaired') { throw "the other copy's enable said $($moved.entry)" }
    Assert-Entry "$other\tabletist.exe" 'Ready'
    # What the person has of Tabletist stays through every uninstall.
    $notes = "$profileDir\AppData\Roaming\tabletist\Tabletist\config"
    $null = New-Item -ItemType Directory -Path $notes -Force
    Set-Content -LiteralPath "$notes\kept.txt" -Value 'kept'
    $before = Get-Entry
    Uninstall-App
    if ((Get-Entry) -ne $before) { throw "an uninstall changed another copy's task" }

    foreach ($how in @('enable', 'Ready'), @('install', 'Disabled')) {
        Write-Host "--- An uninstall takes its own, which is $($how[1])"
        Install-App
        $null = Invoke-Service $command $how[0]
        Assert-Entry "$app\tabletist.exe" $how[1]
        Uninstall-App
        if (Get-Entry) { throw "a task that was $($how[1]) is left after uninstall" }
        Assert-NothingRuns
    }
    if ((Get-Content -LiteralPath "$notes\kept.txt") -ne 'kept') { throw "the person's file is gone" }
    if (-not (Test-Path -LiteralPath "$other\tabletist.exe")) { throw 'the other copy is gone' }
    Write-Host 'installer: login start is kept by updates and goes with its own copy'
} finally {
    # Only what this script made: each was looked for before.
    if ($sid) {
        Get-ScheduledTask -TaskPath '\' -TaskName "$name.$sid" -ErrorAction SilentlyContinue | ForEach-Object {
            Write-Host (Export-ScheduledTask -TaskPath '\' -TaskName $_.TaskName)
            Unregister-ScheduledTask -TaskPath '\' -TaskName $_.TaskName -Confirm:$false
        }
    }
    if ($holder -and -not $holder.HasExited) { $holder.Kill() }
    if ($made) { Remove-LocalUser -Name $user -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue
}
