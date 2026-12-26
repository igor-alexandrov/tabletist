# Standalone mode as it is installed on Windows: the real root under
# ProgramData, the administrators', an ordinary user and an administrator, for
# tests/standalone_native.rs of both programs.
#
# For a machine that is thrown away after the job, and no other: it makes two
# users and writes under ProgramData. It stops where Tabletist's folder is
# there already, since that one is someone's. For Windows PowerShell 5.1,
# whose commands for local users the newer one takes in second hand.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Stop-Here([string] $why) {
    [Console]::Error.WriteLine("standalone-windows.ps1: $why")
    exit 2
}

if ($env:TABLETIST_STANDALONE_DISPOSABLE -ne '1' -or $env:GITHUB_ACTIONS -ne 'true') {
    Stop-Here 'only for a disposable CI runner'
}
if ($env:OS -ne 'Windows_NT') { Stop-Here 'only for Windows' }

$top = 'C:\ProgramData\Tabletist'
$user = 'tabletistci'
$administrator = 'tabletistadmin'
if (Test-Path -LiteralPath $top) { Stop-Here "$top is there already" }
foreach ($name in $user, $administrator) {
    if (Get-LocalUser -Name $name -ErrorAction SilentlyContinue) {
        Stop-Here "there is a user $name already"
    }
}

# Runs a program that must succeed.
function Invoke-Program {
    $program = $args[0]
    # A list, of one too: @words would pass a single word letter by letter.
    $words = @($args | Select-Object -Skip 1)
    & $program @words
    if ($LASTEXITCODE -ne 0) { throw "$program $words exited $LASTEXITCODE" }
}

Write-Host "--- The system's folders as they come"
[Environment]::OSVersion.VersionString
$env:PROCESSOR_ARCHITECTURE
foreach ($folder in 'C:\', 'C:\ProgramData') {
    $acl = Get-Acl -LiteralPath $folder
    "$folder owner $($acl.Owner)"
    $acl.Sddl
}
Get-Volume -DriveLetter C | Format-List FileSystemType, DriveType
fsutil 8dot3name query C:

# Whether a folder with something in it can be turned into a link, which is
# why a right to change ProgramData's attributes is let by. .NET asks the
# system nothing of the kind, so the call is made here, for the test alone.
Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;
public static class Reparse {
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFileW(string name, uint access, uint share,
        IntPtr security, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool DeviceIoControl(SafeFileHandle file, uint code, byte[] input,
        int size, IntPtr output, int outputSize, out int returned, IntPtr overlapped);
    // Makes `folder` a junction to `target`: 0, or Windows' error.
    public static int Set(string folder, string target) {
        byte[] to = Encoding.Unicode.GetBytes(@"\??\" + target);
        var bytes = new MemoryStream();
        var data = new BinaryWriter(bytes);
        data.Write(0xA0000003u);
        data.Write((ushort)(8 + to.Length + 4));
        data.Write((ushort)0);
        data.Write((ushort)0);
        data.Write((ushort)to.Length);
        data.Write((ushort)(to.Length + 2));
        data.Write((ushort)0);
        data.Write(to);
        data.Write(0);
        using (var file = CreateFileW(folder, 0x40000000, 7, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero)) {
            if (file.IsInvalid) return Marshal.GetLastWin32Error();
            byte[] input = bytes.ToArray();
            int returned;
            return DeviceIoControl(file, 0x000900A4, input, input.Length, IntPtr.Zero, 0,
                out returned, IntPtr.Zero) ? 0 : Marshal.GetLastWin32Error();
        }
    }
}
'@

$dir = Join-Path $env:SystemDrive "\tabletist-native-$([guid]::NewGuid().ToString('N'))"
$made = @()
$code = 1
try {
    Write-Host '--- A junction made of an empty folder, and of one that is not'
    $null = New-Item -ItemType Directory -Path "$dir\empty", "$dir\full\inside"
    $empty = [Reparse]::Set("$dir\empty", 'C:\Windows')
    if ($empty -ne 0) { throw "an empty folder: error $empty" }
    [IO.Directory]::Delete("$dir\empty")
    $full = [Reparse]::Set("$dir\full", 'C:\Windows')
    # ERROR_DIR_NOT_EMPTY
    if ($full -ne 145) { throw "a folder with something in it: error $full" }

    # An ordinary user: in Users and not in Administrators, with a password
    # made here, never shown, and in the environment of the tests alone.
    $bytes = [byte[]]::new(24)
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
    $password = 'aA1!' + [Convert]::ToBase64String($bytes)
    Write-Host "::add-mask::$password"
    $secret = ConvertTo-SecureString $password -AsPlainText -Force
    $null = New-LocalUser -Name $user -Password $secret -Description 'Tabletist CI'
    $made += $user
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $user
    $sid = (Get-LocalUser -Name $user).SID.Value
    if (Get-LocalGroupMember -SID 'S-1-5-32-544' | Where-Object { $_.SID.Value -eq $sid }) {
        throw "$user is an administrator"
    }
    Write-Host "the user is $sid"

    # An administrator with the same password. UAC, which a runner has on
    # though it asks nothing, gives what another starts for them the token
    # that is not elevated: the test looks at that token.
    $null = New-LocalUser -Name $administrator -Password $secret -Description 'Tabletist CI'
    $made += $administrator
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $administrator
    Add-LocalGroupMember -SID 'S-1-5-32-544' -Member $administrator
    $administratorSid = (Get-LocalUser -Name $administrator).SID.Value
    Write-Host "the administrator is $administratorSid"
    Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' |
        Format-List EnableLUA, ConsentPromptBehaviorAdmin

    # Both run copies of the programs there and write what they said.
    Invoke-Program icacls $dir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' `
        '*S-1-5-32-544:(OI)(CI)F' "*${sid}:(OI)(CI)M" `
        "*${administratorSid}:(OI)(CI)M" /Q

    $null = New-Item -ItemType Directory -Path $top
    $null = New-Item -ItemType File -Path "$top\.disposable-ci-runner"

    # A release ships it beside tabletist.exe as tabletist.com.
    Invoke-Program cargo build --locked -p tabletist --features console --bin tabletist-console
    $env:TABLETIST_NATIVE_CONSOLE = Join-Path $PWD 'target\debug\tabletist-console.exe'

    $env:TABLETIST_NATIVE_WORKLOAD = $user
    $env:TABLETIST_NATIVE_PASSWORD = $password
    $env:TABLETIST_NATIVE_SID = $sid
    $env:TABLETIST_NATIVE_ADMINISTRATOR = $administrator
    $env:TABLETIST_NATIVE_ADMINISTRATOR_SID = $administratorSid
    $env:TABLETIST_NATIVE_DIR = $dir
    $env:TABLETIST_STANDALONE_REQUIRED = '1'
    cargo test --locked -p tabletist -p tabletist-cli --test standalone_native --no-fail-fast
    $code = $LASTEXITCODE
} finally {
    Remove-Item Env:TABLETIST_NATIVE_PASSWORD -ErrorAction SilentlyContinue
    # Only what this script made: both were looked for before.
    Remove-Item -LiteralPath $top, $dir -Recurse -Force -ErrorAction SilentlyContinue
    foreach ($name in $made) { Remove-LocalUser -Name $name -ErrorAction SilentlyContinue }
}
exit $code
