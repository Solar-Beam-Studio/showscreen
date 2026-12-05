$ErrorActionPreference = "Stop"

$BaseUrl = if ($env:SHOWSCREEN_DOWNLOAD_URL) { $env:SHOWSCREEN_DOWNLOAD_URL } else { "https://showscreen.org/downloads" }
$Asset = "showscreen-windows-x64.exe"
$InstallDir = Join-Path $env:LOCALAPPDATA "ShowScreen"
$TargetExe = Join-Path $InstallDir "showscreen.exe"

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

Write-Host "showscreen: downloading $Asset..."
Invoke-WebRequest -Uri "$BaseUrl/$Asset" -OutFile $TargetExe -UseBasicParsing

try {
    $SumsText = (Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -UseBasicParsing).Content
    $Expected = ($SumsText -split "`n" | Where-Object { $_ -match "\s+$Asset\s*$" } | Select-Object -First 1)
    if ($Expected) {
        $ExpectedHash = ($Expected.Trim() -split "\s+")[0].ToLower()
        $ActualHash = (Get-FileHash -Path $TargetExe -Algorithm SHA256).Hash.ToLower()
        if ($ActualHash -ne $ExpectedHash) {
            Remove-Item -Force $TargetExe -ErrorAction SilentlyContinue
            throw "SHA-256 mismatch (expected $ExpectedHash, got $ActualHash)"
        }
    }
} catch {
    if ($_.Exception.Message -like "SHA-256 mismatch*") { throw }
}

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not $UserPath) { $UserPath = "" }
if ($UserPath -notlike "*$InstallDir*") {
    $NewPath = if ($UserPath.TrimEnd(";") -eq "") { $InstallDir } else { "$($UserPath.TrimEnd(';'));$InstallDir" }
    [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
    $env:Path = "$env:Path;$InstallDir"
}

try {
    $StartMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\ShowScreen.lnk"
    $Shell = New-Object -ComObject WScript.Shell
    $Shortcut = $Shell.CreateShortcut($StartMenu)
    $Shortcut.TargetPath = $TargetExe
    $Shortcut.WorkingDirectory = $InstallDir
    $Shortcut.Description = "ShowScreen remote support"
    $Shortcut.Save()
} catch {}

Write-Host "showscreen: installed to $TargetExe and added to your Start Menu."
Write-Host "showscreen: open ShowScreen from Start Menu or run 'showscreen' in a new terminal."
