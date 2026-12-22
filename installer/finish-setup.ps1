param(
    [string]$AppDir = $PSScriptRoot,
    [switch]$ExtractSoloistOnly
)

$ErrorActionPreference = "Continue"
$ProgressPreference = "SilentlyContinue"

function Write-Step([string]$Message) {
    Write-Host ""
    Write-Host "==> $Message" -ForegroundColor Cyan
}

function Read-YesNo([string]$Question) {
    while ($true) {
        $answer = (Read-Host "$Question [Y/N]").Trim().ToLowerInvariant()
        if ($answer -in @("y", "yes")) { return $true }
        if ($answer -in @("n", "no")) { return $false }
        Write-Host "Please answer Y or N."
    }
}

function Open-Browser([string]$Url) {
    Write-Host "Open this page in your browser: $Url"
    try {
        Start-Process $Url | Out-Null
    } catch {
        Write-Host "Could not open the browser automatically. Visit the URL above."
    }
}

function ConvertTo-PlainText([Security.SecureString]$SecureValue) {
    $pointer = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($SecureValue)
    try {
        return [Runtime.InteropServices.Marshal]::PtrToStringBSTR($pointer)
    } finally {
        [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($pointer)
    }
}

# Spotify replaces the archive in place and publishes no checksums, so there is
# no hash to pin. It comes over HTTPS from Spotify's server, without redirects.
function Expand-SoloistArchive([string]$Archive, [string]$Destination) {
    New-Item -ItemType Directory -Force -Path $Destination | Out-Null
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($Archive)
    try {
        $destinationFull = [System.IO.Path]::GetFullPath($Destination)
        foreach ($entry in $zip.Entries) {
            $target = [System.IO.Path]::GetFullPath((Join-Path $Destination $entry.FullName))
            if (-not $target.StartsWith($destinationFull, [System.StringComparison]::OrdinalIgnoreCase)) {
                throw "The Soloist archive contained an unsafe path."
            }
        }
    } finally {
        $zip.Dispose()
    }
    # Not Expand-Archive: Windows PowerShell can load PowerShell 7's incompatible
    # copy of that module.
    [System.IO.Compression.ZipFile]::ExtractToDirectory($Archive, $Destination)
}

function Ensure-Soloist([string]$PreferredPath) {
    if (Test-Path -LiteralPath $PreferredPath) { return $PreferredPath }

    $bundledArchive = Join-Path (Split-Path -Parent $PreferredPath) "soloist.zip"
    if (Test-Path -LiteralPath $bundledArchive) {
        Write-Step "Extracting Spotify Soloist"
        $expanded = Join-Path $env:TEMP ("oxytune-soloist-" + [guid]::NewGuid().ToString("N"))
        try {
            Expand-SoloistArchive $bundledArchive $expanded
            $binary = Get-ChildItem -LiteralPath $expanded -Recurse -Filter "soloist.exe" | Select-Object -First 1
            if ($null -eq $binary) { throw "The Soloist archive did not contain soloist.exe." }
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $PreferredPath) -ErrorAction Stop | Out-Null
            Copy-Item -LiteralPath $binary.FullName -Destination $PreferredPath -Force -ErrorAction Stop
            return $PreferredPath
        } finally {
            Remove-Item -LiteralPath $expanded -Recurse -Force -ErrorAction SilentlyContinue
            Remove-Item -LiteralPath $bundledArchive -Force -ErrorAction SilentlyContinue
        }
    }

    $fallback = Join-Path $env:LOCALAPPDATA "OxyTune\soloist\soloist.exe"
    if (Test-Path -LiteralPath $fallback) { return $fallback }

    Write-Step "Downloading Spotify Soloist"
    $workspace = Join-Path $env:TEMP ("oxytune-soloist-" + [guid]::NewGuid().ToString("N"))
    $archive = Join-Path $workspace "soloist.zip"
    $expanded = Join-Path $workspace "expanded"
    New-Item -ItemType Directory -Force -Path $workspace | Out-Null
    try {
        Invoke-WebRequest -Uri "https://soloist-builds.spotifycdn.com/soloist_release_windows_x86_64.zip" -OutFile $archive -MaximumRedirection 0 -UseBasicParsing -ErrorAction Stop
        Expand-SoloistArchive $archive $expanded
        $binary = Get-ChildItem -LiteralPath $expanded -Recurse -Filter "soloist.exe" | Select-Object -First 1
        if ($null -eq $binary) { throw "The downloaded Soloist archive did not contain soloist.exe." }
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $fallback) -ErrorAction Stop | Out-Null
        Copy-Item -LiteralPath $binary.FullName -Destination $fallback -Force -ErrorAction Stop
        return $fallback
    } finally {
        Remove-Item -LiteralPath $workspace -Recurse -Force -ErrorAction SilentlyContinue
    }
}

try {
    if (-not (Test-Path -LiteralPath (Join-Path $AppDir "OxyTune.exe"))) {
        throw "OxyTune.exe was not found in $AppDir. Reinstall OxyTune and run this setup again."
    }

    if ($ExtractSoloistOnly) {
        $soloistExe = Join-Path $AppDir "soloist\soloist.exe"
        $null = Ensure-Soloist $soloistExe
        exit 0
    }

    $Host.UI.RawUI.WindowTitle = "OxyTune Setup"
    $oxyTuneExe = Join-Path $AppDir "OxyTune.exe"
    $cliExe = Join-Path $AppDir "cli\oxytune.exe"
    $soloistExe = Join-Path $AppDir "soloist\soloist.exe"
    if (-not (Test-Path -LiteralPath $cliExe)) {
        throw "cli\oxytune.exe was not found in $AppDir. Reinstall OxyTune and run this setup again."
    }

    if ($env:OXYTUNE_CONFIG_DIR) {
        $configDir = $env:OXYTUNE_CONFIG_DIR
    } else {
        $configDir = Join-Path $env:APPDATA "OxyTune"
    }
    $settingsPath = Join-Path $configDir "settings.json"

    $settings = [ordered]@{
        clientId = ""
        redirectUri = "http://127.0.0.1:8888/callback"
        playlist = ""
        soloistBin = ""
        pollIntervalSecs = 90
        resumeOnLaunch = $true
        rememberVolume = $true
        shuffleEnabled = $true
        globalShortcutsEnabled = $true
        notificationsEnabled = $true
        launchAtLogin = $false
        openWindowOnLaunch = $false
        onboardingCompleted = $false
    }
    if (Test-Path -LiteralPath $settingsPath) {
        try {
            $existing = Get-Content -LiteralPath $settingsPath -Raw -Encoding UTF8 | ConvertFrom-Json
            foreach ($property in $existing.PSObject.Properties) {
                $settings[$property.Name] = $property.Value
            }
        } catch {
            Write-Host "Existing settings could not be read. Defaults will be used."
        }
    }

    if ($settings["clientId"] -and $settings["playlist"] -and (Test-Path -LiteralPath $soloistExe)) {
        Write-Host "OxyTune is already configured."
        if (Read-YesNo "Launch OxyTune now?") {
            Start-Process -FilePath $oxyTuneExe -ArgumentList "--show-window"
            exit 0
        }
        if (-not (Read-YesNo "Run the setup again?")) { exit 0 }
    }

    Write-Host ""
    Write-Host "OxyTune setup" -ForegroundColor Cyan
    Write-Host "This will connect OxyTune to your Spotify account. Keep this window open."

    if (-not (Read-YesNo "Do you have a Spotify Premium account?")) {
        Write-Host "Spotify Premium is required for OxyTune playback."
        Read-Host "Press Enter to close this window" | Out-Null
        exit 1
    }

    Write-Step "Create the Spotify developer app"
    Open-Browser "https://developer.spotify.com/dashboard"
    Write-Host "Create a Spotify Developer Dashboard app, then:"
    Write-Host "  1. Add this redirect URI exactly: http://127.0.0.1:8888/callback"
    Write-Host "  2. Enable the playlist-read-private scope if App scopes are shown."
    Write-Host "  3. Confirm that the app uses the Personal Web API tier."
    while (-not (Read-YesNo "Have you finished?")) {
        Write-Host "Finish the developer app setup in your browser, then answer Y."
    }

    $soloistExe = Ensure-Soloist $soloistExe
    Write-Host "Soloist: $soloistExe"

    Write-Step "Configure the Spotify Soloist API key"
    Open-Browser "https://developer.spotify.com/dashboard/soloist"
    Write-Host "Generate or copy your personal Soloist API key."
    $dataDir = Join-Path $configDir "soloist-data"
    New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
    while ($true) {
        $secureKey = Read-Host "Paste your Spotify Soloist API key" -AsSecureString
        $plainKey = ConvertTo-PlainText $secureKey
        $secureKey.Dispose()
        if ([string]::IsNullOrWhiteSpace($plainKey)) {
            Write-Host "No key was entered."
            continue
        }
        try {
            $plainKey | & $soloistExe setup-api-key --data-dir $dataDir
            $stored = ($LASTEXITCODE -eq 0)
        } finally {
            $plainKey = $null
            Remove-Variable plainKey -ErrorAction SilentlyContinue
        }
        if ($stored) {
            Write-Host "The Soloist API key was stored."
            break
        }
        Write-Host "Soloist could not store that API key."
        if (-not (Read-YesNo "Try entering the API key again?")) {
            throw "Soloist needs a valid API key before playback can work."
        }
    }

    Write-Step "Connect the Spotify Web API"
    Open-Browser "https://developer.spotify.com/dashboard"
    Write-Host "Open your app in the Dashboard and copy its Client ID (not the Client Secret)."
    do {
        $clientId = (Read-Host "Paste your Spotify Client ID").Trim()
        if ($clientId -notmatch "^[A-Za-z0-9]{16,64}$") {
            Write-Host "That does not look like a Spotify Client ID."
        }
    } while ($clientId -notmatch "^[A-Za-z0-9]{16,64}$")

    $env:OXYTUNE_CLIENT_ID = $clientId
    $env:OXYTUNE_REDIRECT_URI = "http://127.0.0.1:8888/callback"
    $env:OXYTUNE_SOLOIST_BIN = $soloistExe
    $env:OXYTUNE_CONFIG_DIR = $configDir

    Write-Step "Sign in to Spotify"
    Write-Host "Complete the authorization in your browser. This window will continue automatically."
    do {
        & $cliExe login
        $loginSucceeded = ($LASTEXITCODE -eq 0)
        if (-not $loginSucceeded) {
            Write-Host "Spotify sign-in did not complete."
            if (-not (Read-YesNo "Try signing in again?")) {
                throw "A Spotify Web API sign-in is required to finish setup."
            }
        }
    } while (-not $loginSucceeded)

    Write-Step "Load your Spotify playlists"
    $playlistsOutput = & $cliExe playlists --json 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) {
        Write-Host $playlistsOutput
        throw "OxyTune could not read the playlists in the signed-in Spotify account."
    }
    $jsonLine = ($playlistsOutput -split "`r?`n" | Where-Object { $_.Trim().StartsWith("[") } | Select-Object -Last 1)
    try {
        $loadedPlaylists = $jsonLine | ConvertFrom-Json -ErrorAction Stop
    } catch {
        throw "OxyTune returned an unexpected playlist list."
    }
    $playlistCount = 0
    if ($null -ne $loadedPlaylists) {
        if ($loadedPlaylists -is [System.Array]) {
            $playlistCount = $loadedPlaylists.Count
        } else {
            $playlistCount = 1
        }
    }
    $playlistWord = if ($playlistCount -eq 1) { "playlist" } else { "playlists" }
    Write-Host "Found $playlistCount $playlistWord in your Spotify account."
    Write-Host "You will choose the one to use inside OxyTune after the short welcome tour."

    $settings["clientId"] = $clientId
    $settings["redirectUri"] = "http://127.0.0.1:8888/callback"
    $settings["soloistBin"] = $soloistExe
    New-Item -ItemType Directory -Force -Path $configDir | Out-Null
    $temporarySettings = Join-Path $configDir "settings.json.tmp"
    $settingsJson = $settings | ConvertTo-Json -Depth 4
    [System.IO.File]::WriteAllText($temporarySettings, $settingsJson + [Environment]::NewLine, (New-Object System.Text.UTF8Encoding($false)))
    Move-Item -LiteralPath $temporarySettings -Destination $settingsPath -Force
    Write-Host "Desktop settings saved to $settingsPath"

    Write-Step "Pair Spotify Soloist"
    Write-Host "Open the Spotify app on this PC or the same local network."
    Write-Host "When Soloist starts, choose the 'OxyTune' device in Spotify and play a track once."
    while (-not (Read-YesNo "Is the Spotify app open and ready to select the 'OxyTune' device?")) {
        Write-Host "Open the Spotify app, then answer Y."
    }
    do {
        & $cliExe pair
        $pairSucceeded = ($LASTEXITCODE -eq 0)
        if (-not $pairSucceeded) {
            Write-Host "Soloist pairing did not complete."
            if (-not (Read-YesNo "Try pairing again?")) {
                throw "Spotify Soloist must be paired before OxyTune can play music."
            }
        }
    } while (-not $pairSucceeded)

    Write-Step "Starting OxyTune"
    Start-Process -FilePath $oxyTuneExe -ArgumentList "--show-window"
    Write-Host "Setup is complete. OxyTune is opening now."
    Read-Host "Press Enter to close this setup window" | Out-Null
} catch {
    Write-Host ""
    Write-Host "Setup failed: $($_.Exception.Message)" -ForegroundColor Red
    # Setup runs this mode hidden, where a prompt would freeze it. The guided
    # setup that follows downloads Soloist again and shows any error.
    if ($ExtractSoloistOnly) { exit 1 }
    Read-Host "Press Enter to close this window" | Out-Null
    exit 1
}
