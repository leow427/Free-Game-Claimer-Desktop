# For GitHub's Windows machines, where everything has an administrator's rights: WebView2 then ignores the variables that lead
# to the fake store. This runs a script of Node's with an ordinary user's rights, as people run Lootnap, and passes on what it
# prints and its exit code. Anything with those rights has a window of its own, hence the files.

# Without this PowerShell goes on after an error and ends with 0.
$ErrorActionPreference = "Stop"
if (-not $env:GITHUB_ACTIONS) { throw "only for a machine of GitHub's: it changes the rights of files and closes the desktop" }
# cmd would take a sign such as " or & for its own, and what follows for a command.
foreach ($word in $args) { if ($word -notmatch '\A[\w ,./-]+\z') { throw "only letters, digits, spaces and , . / - are allowed: $word" } }
$folder = "$env:RUNNER_TEMP\as-user"
New-Item -ItemType Directory -Force $folder | Out-Null
Copy-Item (Get-Command node).Source "$folder\node.exe"
Copy-Item $env:ComSpec "$folder\cmd.exe"
# Without the first the processes keep an administrator's level; without the second they may not write here.
foreach ($program in "node", "cmd") { icacls "$folder\$program.exe" /setintegritylevel Medium /Q | Out-Null }
icacls . /grant "${env:USERNAME}:(OI)(CI)F" /T /C /Q | Out-Null
# The desktop has those rights too, and its taskbar then takes no icon from a program without them. The test user stands in for
# it (way-in/user-windows.ps1).
Set-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon" AutoRestartShell 0
Stop-Process -Name explorer -Force
# So does Windows Terminal, which would show the command below. While it is in front, Windows takes no key and no mouse from the test
# user, and Lootnap then holds that nobody is there. The older console has the rights of what runs in it: with the machine's own cmd still an administrator's.
$console = "HKCU:\Console\%%Startup"
New-Item -Force $console | Out-Null
foreach ($part in "DelegationConsole", "DelegationTerminal") { Set-ItemProperty $console $part "{B23D10C0-E52E-411E-9D5B-C09FDF709C7D}" }
$words = ($args | ForEach-Object { "`"$_`"" }) -join " "
Set-Content "$folder\run.cmd" @"
@cd /d "$PWD"
@"$folder\node.exe" $words > "$folder\output.txt" 2>&1
@> "$folder\code.txt" echo %errorlevel%
"@
runas /trustlevel:0x20000 "$folder\cmd.exe /c `"$folder\run.cmd`""

$shown = 0
$start = Get-Date
do {
    Start-Sleep 2
    $isOver = Test-Path "$folder\code.txt"
    if (Test-Path "$folder\output.txt") {
        $lines = @(Get-Content "$folder\output.txt" -Encoding utf8)
        $lines | Select-Object -Skip $shown
        $shown = $lines.Count
    } elseif ((Get-Date) - $start -gt [TimeSpan]::FromMinutes(1)) {
        throw "it did not start"
    }
} until ($isOver)
# The file is there a moment before its text.
Start-Sleep 1
$code = "$(Get-Content "$folder\code.txt")".Trim()
if ($code -notmatch '^-?\d+$') { throw "it ended without an exit code: $code" }
exit [int]$code
