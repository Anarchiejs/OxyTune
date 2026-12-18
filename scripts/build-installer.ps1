param(
    [string]$Version = "0.2.0"
)

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    # The desktop and CLI binaries differ only by case. Windows cannot keep both
    # names in target\release, so build and stage them one at a time.
    $staging = Join-Path $repoRoot "target\installer-staging"
    if (Test-Path -LiteralPath $staging) {
        Remove-Item -LiteralPath $staging -Recurse -Force -ErrorAction Stop
    }
    New-Item -ItemType Directory -Force -Path (Join-Path $staging "cli") -ErrorAction Stop | Out-Null

    cargo clean --release -p oxytune-app
    cargo build --release --locked -p oxytune-app
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Copy-Item -LiteralPath (Join-Path $repoRoot "target\release\OxyTune.exe") -Destination (Join-Path $staging "OxyTune.exe") -Force -ErrorAction Stop

    cargo clean --release -p oxytune-cli
    cargo build --release --locked -p oxytune-cli
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Copy-Item -LiteralPath (Join-Path $repoRoot "target\release\oxytune.exe") -Destination (Join-Path $staging "cli\oxytune.exe") -Force -ErrorAction Stop

    $candidates = @(
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe"),
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe"
    )
    $iscc = $candidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (-not $iscc) {
        $command = Get-Command ISCC.exe -ErrorAction SilentlyContinue
        if ($command) { $iscc = $command.Source }
    }
    if (-not $iscc) {
        throw "Inno Setup 6 was not found. Install it from https://jrsoftware.org/isdl.php and run this script again."
    }

    & $iscc "/DMyAppVersion=$Version" (Join-Path $repoRoot "installer\OxyTune.iss")
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Write-Host "Installer written to dist\OxyTune-Setup-$Version.exe"
} finally {
    Pop-Location
}
