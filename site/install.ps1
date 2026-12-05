$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor 12288
} catch {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
}

$BaseUrl = if ($env:SHOWSCREEN_DOWNLOAD_URL) { $env:SHOWSCREEN_DOWNLOAD_URL } else { "https://showscreen.org/downloads" }
if (-not $BaseUrl.StartsWith("https://")) { throw "Refusing non-HTTPS download URL: $BaseUrl" }

$Asset = "showscreen-windows-x64.exe"
$InstallDir = Join-Path $env:LOCALAPPDATA "ShowScreen"
$StageExe = Join-Path $InstallDir "showscreen.exe.tmp"
$TargetExe = Join-Path $InstallDir "showscreen.exe"

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

Write-Host "showscreen: downloading $Asset..."
Invoke-WebRequest -Uri "$BaseUrl/$Asset" -OutFile $StageExe -UseBasicParsing

$SumsText = (Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -UseBasicParsing).Content
$EscAsset = [regex]::Escape($Asset)
$ExpectedLine = ($SumsText -split "`r?`n" | Where-Object { $_ -match "\s+\*?$EscAsset\s*$" } | Select-Object -First 1)
if (-not $ExpectedLine) {
    Remove-Item -Force $StageExe -ErrorAction SilentlyContinue
    throw "Missing SHA-256 entry for $Asset in SHA256SUMS.txt"
}
$ExpectedHash = ($ExpectedLine.Trim() -split "\s+")[0].ToLower()
$ActualHash = (Get-FileHash -Path $StageExe -Algorithm SHA256).Hash.ToLower()
if ($ActualHash -ne $ExpectedHash) {
    Remove-Item -Force $StageExe -ErrorAction SilentlyContinue
    throw "SHA-256 mismatch for $Asset (expected $ExpectedHash, got $ActualHash)"
}
Write-Host "showscreen: verified SHA-256 ($Asset)."
Move-Item -Force $StageExe $TargetExe

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
$PathEntries = @()
if ($UserPath) { $PathEntries = $UserPath -split ";" | Where-Object { $_ -ne "" } }
if (-not ($PathEntries | Where-Object { $_.TrimEnd("\") -ieq $InstallDir.TrimEnd("\") })) {
    $NewPath = if ($UserPath) { "$($UserPath.TrimEnd(';'));$InstallDir" } else { $InstallDir }
    [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
    $env:Path = "$env:Path;$InstallDir"
}

try {
    $StartMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\ShowScreen.lnk"
    $Shell = New-Object -ComObject WScript.Shell
    $Shortcut = $Shell.CreateShortcut($StartMenu)
    $Shortcut.TargetPath = $TargetExe
    $Shortcut.IconLocation = "$TargetExe,0"
    $Shortcut.WorkingDirectory = $InstallDir
    $Shortcut.Description = "ShowScreen remote support"
    $Shortcut.Save()
} catch {}

Write-Host "showscreen: installed to $TargetExe and added to your Start Menu."
Write-Host "showscreen: open ShowScreen from Start Menu or run 'showscreen' in a new terminal."
