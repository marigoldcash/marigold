# Runs the desktop wallet's installer and the app on a Windows machine and
# says what happened: the check behind "it starts on Windows". Used by the
# Windows job of .github/workflows/gui-binaries.yaml after the build; it can
# be run by hand on any Windows machine the same way.
#
#   pwsh scripts/windows-smoke.ps1 -Msi out\marigold-wallet-2.92.360-windows-x86_64.msi `
#        -Exe out\marigold-wallet-windows-x86_64.exe -Out smoke
#
# What it does, in order:
#   1. Looks for Microsoft's WebView2 Runtime, and tries to remove it, so the
#      machine is like an old Windows 10 that never had it. Where Windows will
#      not let it go (it is part of Windows 11), the steps that need it gone
#      are skipped and the report says so.
#   2. Without WebView2: starts the bare app. It must end by itself with exit
#      code 1 and write "no web view" and its message to the startup log. The
#      message box is not shown (MARIGOLD_NO_DIALOG).
#   3. Installs the .msi without questions. With WebView2 gone, the installer
#      must bring it back from the setup program it carries.
#   4. Starts the installed app. It must still be running after half a minute
#      and its log must say "the window is open".
#
# The report goes to the screen, to <Out>\report.md, and to the job summary
# when run by GitHub. The exit code is 0 when every step that ran passed.
param(
    [Parameter(Mandatory = $true)][string]$Msi,
    [Parameter(Mandatory = $true)][string]$Exe,
    [string]$Out = "smoke"
)

$ErrorActionPreference = "Continue"
$env:MARIGOLD_NO_DIALOG = "1"
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$Msi = (Resolve-Path $Msi).Path
$Exe = (Resolve-Path $Exe).Path
$Log = Join-Path $env:LOCALAPPDATA "cash.marigold.wallet\logs\startup.log"
$Lines = New-Object System.Collections.Generic.List[string]
$Failed = 0

function Say([string]$mark, [string]$text) {
    $script:Lines.Add("- $mark $text")
    Write-Host "$mark $text"
}
function Pass([string]$text) { Say "PASS" $text }
function Skip([string]$text) { Say "SKIPPED" $text }
function Fail([string]$text) { $script:Failed++; Say "FAIL" $text }

# The three places the installer itself looks for WebView2 (Tauri's main.wxs).
function WebView2Version {
    $id = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
    foreach ($key in "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$id",
                     "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$id",
                     "HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$id") {
        $pv = (Get-ItemProperty -Path $key -Name pv -ErrorAction SilentlyContinue).pv
        if ($pv -and $pv -ne "0.0.0.0") { return $pv }
    }
    return $null
}

function LogText {
    if (Test-Path $Log) { return (Get-Content $Log -Raw) }
    return ""
}

$os = (Get-CimInstance Win32_OperatingSystem)
Say "INFO" "Windows: $($os.Caption), build $($os.BuildNumber)"
$before = WebView2Version
Say "INFO" "WebView2 Runtime before the test: $(if ($before) { $before } else { 'not installed' })"

# 1. Make the machine one without WebView2.
if ($before) {
    $setups = Get-ChildItem "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application\*\Installer\setup.exe" -ErrorAction SilentlyContinue
    foreach ($setup in $setups) {
        $p = Start-Process -FilePath $setup.FullName -ArgumentList "--uninstall", "--msedgewebview", "--system-level", "--verbose-logging", "--force-uninstall" -PassThru -Wait
        Say "INFO" "asked WebView2 $($setup.Directory.Parent.Name) to uninstall: exit code $($p.ExitCode)"
    }
    Start-Sleep -Seconds 5
}
$gone = -not (WebView2Version)
Say "INFO" "WebView2 Runtime removed for the test: $(if ($gone) { 'yes' } else { 'no, this Windows keeps it' })"

# 2. The bare app on a machine without WebView2.
if ($gone) {
    if (Test-Path $Log) { Remove-Item $Log -Force }
    $p = Start-Process -FilePath $Exe -PassThru
    if ($p.WaitForExit(60000)) {
        if ($p.ExitCode -eq 1) { Pass "without WebView2 the app ends by itself, exit code 1" }
        else { Fail "without WebView2 the app ended with exit code $($p.ExitCode), expected 1" }
    } else {
        Fail "without WebView2 the app was still running after a minute"
        Stop-Process -Id $p.Id -Force
    }
    $text = LogText
    if ($text -match "no web view") { Pass "the startup log says there is no web view" } else { Fail "the startup log does not say 'no web view'" }
    if ($text -match "WebView2 Runtime is missing") { Pass "the app reached its message about WebView2" } else { Fail "the app did not reach its message about WebView2" }
    if (Test-Path $Log) { Copy-Item $Log (Join-Path $Out "startup-without-webview2.log") }
} else {
    Skip "the app's start without WebView2 (it could not be removed here)"
}

# 3. The installer, with nobody at the keyboard.
$installLog = Join-Path $Out "install.log"
$p = Start-Process -FilePath "msiexec.exe" -ArgumentList "/i", "`"$Msi`"", "/qn", "/norestart", "/l*v", "`"$installLog`"" -PassThru -Wait
if ($p.ExitCode -eq 0) { Pass "the installer finished, exit code 0" } else { Fail "the installer ended with exit code $($p.ExitCode)" }
$after = WebView2Version
if ($gone) {
    if ($after) { Pass "the installer put WebView2 Runtime back: $after" } else { Fail "after the install there is still no WebView2 Runtime" }
} else {
    Skip "the installer's own WebView2 setup (WebView2 was already there: $after)"
}
if (Test-Path $installLog) {
    Select-String -Path $installLog -Pattern "INSTALLED_WEBVIEW2_VERSION|Bootstrapper|MainEngineThread is returning|Installation completed successfully" |
        Select-Object -First 20 | ForEach-Object { Write-Host "  install.log: $($_.Line.Trim())" }
}

# 4. The installed app.
$installed = @("$env:ProgramFiles\Marigold\marigold-wallet.exe", "$env:LOCALAPPDATA\Marigold\marigold-wallet.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $installed) {
    Fail "the installed app was not found under Program Files"
} else {
    if (Test-Path $Log) { Remove-Item $Log -Force }
    $p = Start-Process -FilePath $installed -PassThru
    $up = $false
    foreach ($i in 1..30) {
        Start-Sleep -Seconds 2
        if ((LogText) -match "the window is open") { $up = $true; break }
        if ($p.HasExited) { break }
    }
    if ($up) { Pass "the installed app opened its window" } else { Fail "the startup log never said 'the window is open'" }
    Start-Sleep -Seconds 5
    if ($p.HasExited) { Fail "the installed app ended by itself, exit code $($p.ExitCode)" }
    else { Pass "the installed app was still running afterwards"; Stop-Process -Id $p.Id -Force }
    if (Test-Path $Log) {
        Copy-Item $Log (Join-Path $Out "startup-installed.log")
        Get-Content $Log | ForEach-Object { Write-Host "  startup.log: $_" }
    }
}

$verdict = if ($Failed -eq 0) { "every step that ran passed" } else { "$Failed step(s) failed" }
$report = @("## Windows check of the desktop wallet", "", "Result: $verdict.", "") + $Lines
$report | Set-Content -Path (Join-Path $Out "report.md") -Encoding utf8
if ($env:GITHUB_STEP_SUMMARY) { $report | Add-Content -Path $env:GITHUB_STEP_SUMMARY -Encoding utf8 }
Write-Host "Result: $verdict."
exit $(if ($Failed -eq 0) { 0 } else { 1 })
