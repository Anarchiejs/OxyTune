#!/usr/bin/env python3
"""Interactive installer for OxyTune.

Detects the operating system and CPU architecture, installs build
prerequisites, downloads official Spotify Soloist, walks through the one-time
Spotify setup, signs in, pairs Soloist, writes the desktop settings, builds
OxyTune, and launches it.
"""

from __future__ import annotations

import argparse
import getpass
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import webbrowser
import zipfile
import zlib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent
DEFAULT_REDIRECT_URI = "http://127.0.0.1:8888/callback"
DASHBOARD_URL = "https://developer.spotify.com/dashboard"
SOLOIST_KEY_URL = "https://developer.spotify.com/dashboard/soloist"
# Spotify replaces these archives in place, publishes no checksums or versioned
# URLs, and expires each build after 90 days, so a pinned hash cannot work here.
SOLOIST_DOWNLOAD_BASE = "https://soloist-builds.spotifycdn.com"
VS_BUILD_TOOLS_URL = "https://aka.ms/vs/17/release/vs_BuildTools.exe"
WEBVIEW2_BOOTSTRAPPER_URL = "https://go.microsoft.com/fwlink/p/?LinkId=2124703"
SOLOIST_LIFETIME_SECS = 90 * 24 * 60 * 60
MIN_RUST_VERSION = (1, 92)

SYSTEM = platform.system()
MACHINE = platform.machine().lower()
IS_WINDOWS = SYSTEM == "Windows"
IS_MACOS = SYSTEM == "Darwin"
IS_LINUX = SYSTEM == "Linux"

DEFAULT_SETTINGS = {
    "clientId": "",
    "redirectUri": DEFAULT_REDIRECT_URI,
    "playlist": "",
    "soloistBin": "",
    "pollIntervalSecs": 90,
    "resumeOnLaunch": True,
    "rememberVolume": True,
    "shuffleEnabled": True,
    "globalShortcutsEnabled": True,
    "notificationsEnabled": True,
    "launchAtLogin": False,
    "openWindowOnLaunch": False,
    "onboardingCompleted": False,
}


class InstallerError(RuntimeError):
    """An installation failure that should be shown without a traceback."""


def info(message: str) -> None:
    print(f"\n==> {message}", flush=True)


def detail(message: str) -> None:
    print(f"    {message}", flush=True)


def ask_yes_no(question: str) -> bool:
    while True:
        try:
            answer = input(f"{question} [Y/N]: ").strip().lower()
        except EOFError as error:
            raise InstallerError("Input ended before the installer could finish.") from error
        if answer in {"y", "yes"}:
            return True
        if answer in {"n", "no"}:
            return False
        print("Please answer Y or N.")


def clean_value(value: str) -> str:
    return value.strip().strip('"').strip("'").strip()


def ask_required(prompt: str) -> str:
    while True:
        try:
            value = clean_value(input(f"{prompt}: "))
        except EOFError as error:
            raise InstallerError("Input ended before the installer could finish.") from error
        if value:
            return value
        print("A value is required.")


def read_secret(prompt: str) -> str:
    """Read a secret from a terminal without echoing it, while keeping paste support."""
    if not sys.stdin.isatty():
        return input(prompt).strip()

    if IS_WINDOWS:
        try:
            import ctypes

            kernel32 = ctypes.windll.kernel32
            handle = kernel32.GetStdHandle(-10)  # STD_INPUT_HANDLE
            mode = ctypes.c_ulong()
            if not kernel32.GetConsoleMode(handle, ctypes.byref(mode)):
                raise OSError("console mode is unavailable")
            original_mode = mode.value
            kernel32.SetConsoleMode(handle, original_mode & ~0x0004)  # clear ENABLE_ECHO_INPUT
            try:
                value = input(prompt)
            finally:
                kernel32.SetConsoleMode(handle, original_mode)
                print()
            return value.strip()
        except Exception:
            return input(prompt).strip()

    return getpass.getpass(prompt).strip()


def open_url(url: str) -> None:
    detail(f"Open this page in your browser: {url}")
    try:
        webbrowser.open(url, new=2)
    except Exception as error:  # Browser launchers are best-effort.
        detail(f"Could not open the browser automatically: {error}")


class SameOriginRedirects(urllib.request.HTTPRedirectHandler):
    """Follow a redirect only when it stays on the same HTTPS server."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        old = urllib.parse.urlsplit(req.full_url)
        new = urllib.parse.urlsplit(newurl)
        if (new.scheme, new.netloc) != (old.scheme, old.netloc):
            raise InstallerError(f"Refusing a redirect from {old.netloc} to another server: {newurl}")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download_file(url: str, destination: Path, same_origin: bool = False) -> None:
    if not url.startswith("https://"):
        raise InstallerError(f"Refusing a non-HTTPS download: {url}")
    detail(f"Downloading {url}")
    request = urllib.request.Request(url, headers={"User-Agent": "OxyTune-installer"})
    opener = urllib.request.build_opener(*([SameOriginRedirects] if same_origin else []))
    try:
        with opener.open(request, timeout=120) as response:
            expected = response.headers.get("Content-Length")
            with destination.open("wb") as target:
                shutil.copyfileobj(response, target, length=1024 * 1024)
    except (urllib.error.URLError, OSError) as error:
        raise InstallerError(f"Could not download {url}: {error}") from error
    if expected is not None and destination.stat().st_size != int(expected):
        raise InstallerError(f"The download of {url} was incomplete. Run the setup again.")


def safe_extract_zip(archive: Path, destination: Path) -> None:
    destination = destination.resolve()
    with zipfile.ZipFile(archive) as bundle:
        for info in bundle.infolist():
            target = (destination / info.filename).resolve()
            if destination not in target.parents and target != destination:
                raise InstallerError(f"Refusing an unsafe archive path: {info.filename}")
        bundle.extractall(destination)


def safe_extract_tar(archive: Path, destination: Path) -> None:
    destination = destination.resolve()
    with tarfile.open(archive, "r:*") as bundle:
        for member in bundle.getmembers():
            target = (destination / member.name).resolve()
            if destination not in target.parents and target != destination:
                raise InstallerError(f"Refusing an unsafe archive path: {member.name}")
        try:
            bundle.extractall(destination, filter="data")
        except TypeError:
            bundle.extractall(destination)


def prepend_path(directory: Path) -> None:
    current = os.environ.get("PATH", "")
    entries = current.split(os.pathsep) if current else []
    if not any(Path(entry).resolve() == directory.resolve() for entry in entries if entry):
        os.environ["PATH"] = str(directory) + os.pathsep + current


def run_interactive(arguments: list[str], env: dict[str, str] | None = None) -> int:
    detail("Running: " + " ".join(arguments))
    try:
        completed = subprocess.run(arguments, cwd=REPO_ROOT, env=env)
    except FileNotFoundError as error:
        raise InstallerError(f"Required command was not found: {arguments[0]}") from error
    except OSError as error:
        raise InstallerError(f"Could not run {arguments[0]}: {error}") from error
    return completed.returncode


def run_quiet(arguments: list[str], env: dict[str, str] | None = None):
    try:
        return subprocess.run(
            arguments,
            cwd=REPO_ROOT,
            env=env,
            capture_output=True,
            text=True,
            timeout=120,
        )
    except (OSError, subprocess.SubprocessError):
        return None


def config_dir() -> Path:
    override = os.environ.get("OXYTUNE_CONFIG_DIR", "").strip()
    if override:
        return Path(override).expanduser()
    if IS_WINDOWS:
        base = os.environ.get("APPDATA") or str(Path.home() / "AppData" / "Roaming")
        return Path(base) / "OxyTune"
    if IS_MACOS:
        return Path.home() / "Library" / "Application Support" / "OxyTune"
    xdg = os.environ.get("XDG_CONFIG_HOME") or str(Path.home() / ".config")
    return Path(xdg) / "OxyTune"


def soloist_install_dir() -> Path:
    if IS_WINDOWS:
        base = os.environ.get("LOCALAPPDATA") or str(Path.home() / "AppData" / "Local")
        return Path(base) / "OxyTune" / "soloist"
    if IS_MACOS:
        return Path.home() / "Library" / "Application Support" / "OxyTune" / "soloist"
    xdg = os.environ.get("XDG_DATA_HOME") or str(Path.home() / ".local" / "share")
    return Path(xdg) / "OxyTune" / "soloist"


def soloist_asset() -> str:
    if IS_WINDOWS:
        if MACHINE not in {"amd64", "x86_64", "arm64", "aarch64"}:
            raise InstallerError(f"Windows architecture {MACHINE!r} is not supported by this installer.")
        if MACHINE in {"arm64", "aarch64"}:
            detail("Windows ARM64 detected. The official x86_64 Soloist build will run under emulation.")
        return "soloist_release_windows_x86_64.zip"
    if IS_MACOS:
        if MACHINE in {"arm64", "aarch64"}:
            return "soloist_release_osx_arm64.tar.gz"
        raise InstallerError("Spotify Soloist provides only an arm64 macOS build. Intel Macs are not supported.")
    if IS_LINUX:
        if MACHINE in {"x86_64", "amd64"}:
            return "soloist_release_x86_64.tar.gz"
        if MACHINE in {"aarch64", "arm64"}:
            return "soloist_release_arm64.tar.gz"
        if MACHINE.startswith("armv7") or MACHINE.startswith("armv6") or MACHINE == "arm":
            return "soloist_release_arm32.tar.gz"
        raise InstallerError(f"Linux architecture {MACHINE!r} is not supported by the installer.")
    raise InstallerError(f"Unsupported operating system: {SYSTEM}. OxyTune supports Windows, macOS, and Linux.")


def rustup_target_triple() -> str:
    if IS_MACOS:
        if MACHINE in {"arm64", "aarch64"}:
            return "aarch64-apple-darwin"
        return "x86_64-apple-darwin"
    if IS_LINUX:
        if MACHINE in {"x86_64", "amd64"}:
            return "x86_64-unknown-linux-gnu"
        if MACHINE in {"aarch64", "arm64"}:
            return "aarch64-unknown-linux-gnu"
        if MACHINE.startswith("armv7") or MACHINE == "arm":
            return "armv7-unknown-linux-gnueabihf"
    raise InstallerError(f"No rustup target mapping for {SYSTEM} {MACHINE}.")


def rust_version():
    completed = run_quiet(["rustc", "--version"])
    if completed is None or completed.returncode != 0:
        return None
    match = re.search(r"rustc (\d+)\.(\d+)\.(\d+)", completed.stdout)
    return tuple(int(part) for part in match.groups()) if match else None


def install_rustup() -> None:
    info("Installing Rust with rustup")
    workspace = Path(tempfile.mkdtemp(prefix="oxytune-rustup-"))
    try:
        if IS_WINDOWS:
            url = (
                "https://win.rustup.rs/aarch64"
                if MACHINE in {"arm64", "aarch64"}
                else "https://win.rustup.rs/x86_64"
            )
            installer = workspace / "rustup-init.exe"
        else:
            url = f"https://static.rust-lang.org/rustup/dist/{rustup_target_triple()}/rustup-init"
            installer = workspace / "rustup-init"
        download_file(url, installer)
        if not IS_WINDOWS:
            installer.chmod(0o755)
        returned = run_interactive([str(installer), "-y", "--profile", "minimal"])
        if returned != 0:
            raise InstallerError("rustup failed to install Rust.")
    finally:
        shutil.rmtree(workspace, ignore_errors=True)


def ensure_rust() -> None:
    info("Checking Rust")
    version = rust_version()
    if version is not None and version >= MIN_RUST_VERSION:
        detail(f"Rust {'.'.join(str(part) for part in version)} is installed.")
        return

    if version is not None and shutil.which("rustup"):
        detail("Rust is older than the required 1.92; updating it.")
        run_interactive(["rustup", "update", "stable"])
        run_interactive(["rustup", "default", "stable"])
    else:
        install_rustup()

    prepend_path(Path.home() / ".cargo" / "bin")
    version = rust_version()
    if version is None or version < MIN_RUST_VERSION:
        raise InstallerError("Rust 1.92 or newer is required but is not available after installation.")
    detail(f"Rust {'.'.join(str(part) for part in version)} is ready.")


def has_vs_build_tools() -> bool:
    program_files_x86 = os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")
    vswhere = Path(program_files_x86) / "Microsoft Visual Studio" / "Installer" / "vswhere.exe"
    if not vswhere.is_file():
        return False
    completed = run_quiet(
        [
            str(vswhere),
            "-latest",
            "-products",
            "*",
            "-requires",
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            "-property",
            "installationPath",
        ]
    )
    return completed is not None and completed.returncode == 0 and bool(completed.stdout.strip())


def winget_path() -> str | None:
    found = shutil.which("winget")
    if found:
        return found
    local = os.environ.get("LOCALAPPDATA")
    if local:
        candidate = Path(local) / "Microsoft" / "WindowsApps" / "winget.exe"
        if candidate.is_file():
            return str(candidate)
    return None


def install_vs_build_tools() -> None:
    info("Installing the Visual Studio C++ Build Tools")
    detail("This can take several minutes and may show a Windows permission prompt.")
    winget = winget_path()
    if winget:
        run_interactive(
            [
                winget,
                "install",
                "--id",
                "Microsoft.VisualStudio.2022.BuildTools",
                "--exact",
                "--source",
                "winget",
                "--accept-source-agreements",
                "--accept-package-agreements",
                "--silent",
                "--override",
                "--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended",
            ]
        )
        if has_vs_build_tools():
            return

    detail("Trying the official Visual Studio Build Tools installer instead.")
    workspace = Path(tempfile.mkdtemp(prefix="oxytune-vs-"))
    try:
        installer = workspace / "vs_BuildTools.exe"
        download_file(VS_BUILD_TOOLS_URL, installer)
        run_interactive(
            [
                str(installer),
                "--wait",
                "--passive",
                "--norestart",
                "--add",
                "Microsoft.VisualStudio.Workload.VCTools",
                "--includeRecommended",
            ]
        )
    finally:
        shutil.rmtree(workspace, ignore_errors=True)

    if not has_vs_build_tools():
        raise InstallerError(
            "The Visual Studio C++ Build Tools are still missing. Install the "
            "'Desktop development with C++' workload from the Visual Studio Installer and run this installer again."
        )


def has_webview2() -> bool:
    try:
        import winreg
    except ImportError:
        return False

    guid = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
    locations = [
        (winreg.HKEY_LOCAL_MACHINE, rf"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{guid}"),
        (winreg.HKEY_LOCAL_MACHINE, rf"SOFTWARE\Microsoft\EdgeUpdate\Clients\{guid}"),
        (winreg.HKEY_CURRENT_USER, rf"Software\Microsoft\EdgeUpdate\Clients\{guid}"),
    ]
    for root, path in locations:
        try:
            with winreg.OpenKey(root, path) as key:
                version, _ = winreg.QueryValueEx(key, "pv")
                if version and version != "0.0.0.0":
                    return True
        except OSError:
            continue
    return False


def install_webview2() -> None:
    if has_webview2():
        detail("Microsoft Edge WebView2 Runtime is already installed.")
        return

    info("Installing the Microsoft Edge WebView2 Runtime")
    winget = winget_path()
    if winget:
        run_interactive(
            [
                winget,
                "install",
                "--id",
                "Microsoft.EdgeWebView2Runtime",
                "--exact",
                "--source",
                "winget",
                "--accept-source-agreements",
                "--accept-package-agreements",
            ]
        )
        if has_webview2():
            return

    workspace = Path(tempfile.mkdtemp(prefix="oxytune-webview2-"))
    try:
        installer = workspace / "MicrosoftEdgeWebview2Setup.exe"
        download_file(WEBVIEW2_BOOTSTRAPPER_URL, installer)
        run_interactive([str(installer), "/silent", "/install"])
    finally:
        shutil.rmtree(workspace, ignore_errors=True)

    if not has_webview2():
        detail(
            "Could not confirm the WebView2 Runtime installation. Windows 11 normally includes it. "
            "If OxyTune does not open its window, install WebView2 from "
            "https://developer.microsoft.com/microsoft-edge/webview2/ and run the app again."
        )


def ensure_windows_dependencies() -> None:
    if not has_vs_build_tools():
        install_vs_build_tools()
    else:
        detail("Visual Studio C++ Build Tools are already installed.")
    install_webview2()


def ensure_linux_dependencies() -> None:
    info("Installing Linux packages required by Tauri")
    prefix = [] if os.geteuid() == 0 else ["sudo"]
    apt_packages = [
        "libwebkit2gtk-4.1-dev",
        "build-essential",
        "curl",
        "wget",
        "file",
        "libxdo-dev",
        "libssl-dev",
        "libayatana-appindicator3-dev",
        "librsvg2-dev",
        "pkg-config",
        "libdbus-1-dev",
        "libasound2-dev",
    ]
    fedora_packages = [
        "webkit2gtk4.1-devel",
        "openssl-devel",
        "curl",
        "wget",
        "file",
        "libappindicator-gtk3-devel",
        "librsvg2-devel",
        "libxdo-devel",
        "gcc",
        "gcc-c++",
        "make",
        "pkgconf-pkg-config",
        "dbus-devel",
        "alsa-lib-devel",
    ]
    arch_packages = [
        "webkit2gtk-4.1",
        "base-devel",
        "curl",
        "wget",
        "file",
        "openssl",
        "appmenu-gtk-module",
        "libappindicator-gtk3",
        "librsvg",
        "xdotool",
        "pkgconf",
        "dbus",
        "alsa-lib",
    ]

    if shutil.which("apt-get"):
        run_interactive(prefix + ["apt-get", "update"])
        returned = run_interactive(prefix + ["apt-get", "install", "-y"] + apt_packages)
    elif shutil.which("dnf"):
        returned = run_interactive(prefix + ["dnf", "install", "-y"] + fedora_packages)
    elif shutil.which("pacman"):
        returned = run_interactive(prefix + ["pacman", "-S", "--needed", "--noconfirm"] + arch_packages)
    elif shutil.which("zypper"):
        returned = run_interactive(prefix + ["zypper", "--non-interactive", "install"] + fedora_packages)
    else:
        raise InstallerError(
            "No supported Linux package manager was found. Install the Tauri prerequisites for your "
            "distribution manually, then run this installer again."
        )

    if returned != 0:
        raise InstallerError("Could not install the Linux packages required by Tauri.")


def ensure_macos_dependencies() -> None:
    info("Checking Xcode Command Line Tools")
    probe = run_quiet(["xcode-select", "-p"])
    if probe is not None and probe.returncode == 0:
        detail("Xcode Command Line Tools are installed.")
        return

    detail("A macOS dialog will ask you to install the Xcode Command Line Tools.")
    subprocess.run(["xcode-select", "--install"], check=False)
    waited = 0
    while True:
        probe = run_quiet(["xcode-select", "-p"])
        if probe is not None and probe.returncode == 0:
            detail("Xcode Command Line Tools are installed.")
            return
        if waited >= 3600:
            raise InstallerError("Timed out waiting for the Xcode Command Line Tools installation.")
        time.sleep(10)
        waited += 10


def ensure_system_dependencies() -> None:
    info(f"Preparing {SYSTEM} ({MACHINE})")
    if IS_WINDOWS:
        ensure_windows_dependencies()
    elif IS_LINUX:
        ensure_linux_dependencies()
    elif IS_MACOS:
        ensure_macos_dependencies()
    else:
        raise InstallerError(f"Unsupported operating system: {SYSTEM}.")


def soloist_expired(version_output: str, now: float) -> bool:
    """Tell from `soloist --version` whether a build is too old to run.

    An expired build still answers `--version` with exit code 0. When Spotify
    changes the format, the age is unknown and the build is not rejected.
    """
    match = re.search(r"\bbuild (\d{9,11})\b", version_output)
    return match is not None and now >= int(match.group(1)) + SOLOIST_LIFETIME_SECS


def configured_soloist() -> Path | None:
    """The existing Soloist executable named in OxyTune's settings, if any."""
    try:
        settings = json.loads((config_dir() / "settings.json").read_text(encoding="utf-8-sig"))
        path = Path(settings["soloistBin"])
    except (OSError, ValueError, KeyError, TypeError):
        return None
    is_soloist = path.name.lower() in {"soloist", "soloist.exe"}
    return path if is_soloist and path.is_absolute() and path.is_file() else None


def download_soloist(asset: str, target: Path | None = None) -> Path:
    info("Downloading Spotify Soloist")
    executable_name = "soloist.exe" if IS_WINDOWS else "soloist"
    if target is None:
        target = soloist_install_dir() / executable_name
    target_dir = target.parent
    try:
        target_dir.mkdir(parents=True, exist_ok=True)
    except OSError as error:
        raise InstallerError(f"Could not create {target_dir}: {error}") from error
    workspace = Path(tempfile.mkdtemp(prefix="oxytune-soloist-"))
    try:
        archive = workspace / asset
        download_file(f"{SOLOIST_DOWNLOAD_BASE}/{asset}", archive, same_origin=True)
        detail("Extracting Spotify Soloist")
        try:
            if zipfile.is_zipfile(archive):
                safe_extract_zip(archive, workspace)
            elif tarfile.is_tarfile(archive):
                safe_extract_tar(archive, workspace)
            else:
                raise InstallerError(f"The downloaded file is not a supported archive: {asset}")
        except (tarfile.TarError, zipfile.BadZipFile, zlib.error, EOFError, OSError) as error:
            raise InstallerError(f"Could not extract {asset}: {error}") from error

        candidates = [
            path
            for path in workspace.rglob("*")
            if path.is_file() and path.name.lower() == executable_name.lower()
        ]
        if not candidates:
            raise InstallerError(f"Could not find {executable_name} inside {asset}.")
        # Try the new program before it replaces one that works.
        candidate = target_dir / f"new-{executable_name}"
        try:
            shutil.copy2(candidates[0], candidate)
            if not IS_WINDOWS:
                candidate.chmod(0o755)
            version = run_quiet([str(candidate), "--version"])
            if version is None or version.returncode != 0:
                output = (version.stderr or version.stdout).strip() if version else "no output"
                raise InstallerError(f"The downloaded Soloist could not be started: {output}")
            if soloist_expired(version.stdout, time.time()):
                raise InstallerError("Spotify's current Soloist download has already expired. Try again later.")
            os.replace(candidate, target)
        except OSError as error:
            raise InstallerError(
                f"Could not replace {target}: {error}. Quit OxyTune from the tray and try again."
            ) from error
        finally:
            candidate.unlink(missing_ok=True)
    finally:
        shutil.rmtree(workspace, ignore_errors=True)

    first_line = next((line for line in version.stdout.splitlines() if line.strip()), "version unknown")
    detail(f"Soloist installed at {target}")
    detail(first_line.strip())
    return target


def store_soloist_api_key(soloist: Path, data_dir: Path) -> None:
    info("Configuring the Spotify Soloist API key")
    open_url(SOLOIST_KEY_URL)
    detail("Generate or copy your personal Soloist API key in the browser.")
    data_dir.mkdir(parents=True, exist_ok=True)

    while True:
        key = read_secret("Paste your Spotify Soloist API key: ")
        if not key:
            print("No key was entered. Please paste the key from the Dashboard.")
            continue
        try:
            completed = subprocess.run(
                [str(soloist), "setup-api-key", "--data-dir", str(data_dir)],
                input=key + "\n",
                capture_output=True,
                text=True,
                timeout=60,
            )
        except (OSError, subprocess.SubprocessError) as error:
            raise InstallerError(f"Could not run Soloist's setup-api-key command: {error}") from error
        finally:
            key = ""

        if completed.returncode == 0:
            detail("The Soloist API key was stored. It was not written to this script's output.")
            return

        print("Soloist could not store that API key.")
        if not ask_yes_no("Try entering the API key again?"):
            raise InstallerError("Soloist needs a valid API key before playback can work.")


def prompt_client_id() -> str:
    open_url(DASHBOARD_URL)
    detail("Open your Spotify app in the Dashboard and copy its Client ID from Basic Information.")
    detail("Use the Client ID, not the Client Secret.")
    while True:
        value = ask_required("Paste your Spotify Client ID")
        if re.fullmatch(r"[A-Za-z0-9]{16,64}", value):
            return value
        print("That does not look like a Spotify Client ID. Copy the Client ID from the app overview.")


def write_desktop_settings(
    destination_dir: Path,
    client_id: str,
    soloist: Path,
) -> Path:
    settings_path = destination_dir / "settings.json"
    settings = dict(DEFAULT_SETTINGS)
    if settings_path.is_file():
        try:
            existing = json.loads(settings_path.read_text(encoding="utf-8-sig"))
        except (OSError, ValueError) as error:
            raise InstallerError(f"Could not read the existing {settings_path}: {error}") from error
        if isinstance(existing, dict):
            settings.update(existing)

    settings.update(
        {
            "clientId": client_id,
            "redirectUri": DEFAULT_REDIRECT_URI,
            "soloistBin": str(soloist),
        }
    )

    destination_dir.mkdir(parents=True, exist_ok=True)
    temporary = settings_path.with_suffix(".json.tmp")
    with temporary.open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(json.dumps(settings, indent=2) + "\n")
    os.replace(temporary, settings_path)
    return settings_path


def run_login(env: dict[str, str]) -> None:
    info("Signing in to Spotify")
    detail("Complete the authorization in the browser window. This terminal will continue automatically.")
    while True:
        returned = run_interactive(["cargo", "run", "--release", "--locked", "--", "login"], env=env)
        if returned == 0:
            return
        print("Spotify sign-in did not complete.")
        if not ask_yes_no("Try signing in again?"):
            raise InstallerError("A Spotify Web API sign-in is required before the installer can continue.")


def load_user_playlists(env: dict[str, str]) -> None:
    info("Loading your Spotify playlists")
    completed = subprocess.run(
        ["cargo", "run", "--release", "--locked", "--", "playlists", "--json"],
        cwd=REPO_ROOT,
        env=env,
        capture_output=True,
        text=True,
    )
    if completed.returncode != 0:
        if completed.stderr.strip():
            print(completed.stderr.strip())
        raise InstallerError(
            "OxyTune could not read the playlists in the signed-in Spotify account."
        )
    json_line = next(
        (line for line in reversed(completed.stdout.splitlines()) if line.strip().startswith("[")),
        None,
    )
    try:
        playlists = json.loads(json_line) if json_line else None
    except ValueError as error:
        raise InstallerError("OxyTune returned an unexpected playlist list.") from error
    if not isinstance(playlists, list):
        raise InstallerError("OxyTune returned an unexpected playlist list.")
    word = "playlist" if len(playlists) == 1 else "playlists"
    detail(f"Found {len(playlists)} {word} in your Spotify account.")
    detail("You will choose the one to use inside OxyTune after the short welcome tour.")


def pair_soloist(env: dict[str, str]) -> None:
    info("Pairing Spotify Soloist")
    detail("Keep the Spotify app open on this computer or on the same local network.")
    detail("When Soloist starts, open the device picker, select 'OxyTune', and start a track once.")
    while not ask_yes_no("Is the Spotify app open and ready to select the 'OxyTune' device?"):
        print("Open the Spotify app on this computer or the same local network, then answer Y.")
    while True:
        returned = run_interactive(["cargo", "run", "--release", "--locked", "--", "pair"], env=env)
        if returned == 0:
            return
        print("Soloist pairing did not complete.")
        if not ask_yes_no("Try pairing again?"):
            raise InstallerError(
                "Spotify Soloist must be paired before OxyTune can play music. "
                "Check that Spotify is open on the same network, then run the installer again."
            )


def build_desktop() -> Path:
    info("Building OxyTune")
    detail("The first release build takes several minutes.")
    returned = run_interactive(["cargo", "build", "--release", "-p", "oxytune-app", "--locked"])
    if returned != 0:
        raise InstallerError("The OxyTune desktop build failed. Review the Cargo output above.")
    executable = REPO_ROOT / "target" / "release" / ("OxyTune.exe" if IS_WINDOWS else "OxyTune")
    if not executable.is_file():
        raise InstallerError(f"The build finished but {executable} was not found.")
    return executable


def launch_application(executable: Path, env: dict[str, str]) -> None:
    info("Launching OxyTune")
    options = {
        "cwd": REPO_ROOT,
        "env": env,
        "stdin": subprocess.DEVNULL,
        "stdout": subprocess.DEVNULL,
        "stderr": subprocess.DEVNULL,
    }
    if IS_WINDOWS:
        options["creationflags"] = getattr(subprocess, "DETACHED_PROCESS", 0) | getattr(
            subprocess, "CREATE_NEW_PROCESS_GROUP", 0
        )
    else:
        options["start_new_session"] = True
    try:
        process = subprocess.Popen([str(executable), "--show-window"], **options)
    except OSError as error:
        raise InstallerError(f"OxyTune was built but could not be launched: {error}") from error
    time.sleep(1.5)
    if process.poll() is not None and process.returncode != 0:
        raise InstallerError(
            f"OxyTune exited immediately with code {process.returncode}. "
            f"Check {config_dir() / 'logs' / 'oxytune.log'} and the Soloist log."
        )
    detail(f"OxyTune launched from {executable}")


def install() -> None:
    asset = soloist_asset()
    print("OxyTune installer")
    print(f"Platform: {SYSTEM} ({MACHINE})")
    print(f"Repository: {REPO_ROOT}")

    if not (REPO_ROOT / "Cargo.toml").is_file():
        raise InstallerError("Run this installer from the OxyTune repository root.")
    if IS_WINDOWS and shutil.which("cargo") is None and shutil.which("rustc") is None:
        detail("Rust is not installed yet. It will be installed next.")

    ensure_system_dependencies()
    ensure_rust()
    if shutil.which("cargo") is None:
        raise InstallerError("Cargo is not available after the Rust installation. Open a new terminal and run the installer again.")

    info("Checking your Spotify account")
    if not ask_yes_no("Do you have a Spotify Premium account?"):
        raise InstallerError("Spotify Premium is required for OxyTune playback. Use a Premium account and run the installer again.")
    open_url(DASHBOARD_URL)
    detail("Create a Spotify Developer Dashboard app.")
    detail(f"Add the redirect URI {DEFAULT_REDIRECT_URI} exactly.")
    detail("Enable the playlist-read-private scope if your app shows an App scopes setting.")
    detail("Confirm that the app uses the Personal Web API tier.")
    while not ask_yes_no("Have you finished?"):
        print("Finish the Spotify developer app setup in your browser, then answer Y.")

    soloist = download_soloist(asset)
    store_soloist_api_key(soloist, config_dir() / "soloist-data")
    client_id = prompt_client_id()

    settings_dir = config_dir()
    env = os.environ.copy()
    env.update(
        {
            "OXYTUNE_CLIENT_ID": client_id,
            "OXYTUNE_REDIRECT_URI": DEFAULT_REDIRECT_URI,
            "OXYTUNE_SOLOIST_BIN": str(soloist),
            "OXYTUNE_CONFIG_DIR": str(settings_dir),
        }
    )

    run_login(env)
    load_user_playlists(env)
    settings_path = write_desktop_settings(settings_dir, client_id, soloist)
    detail(f"Desktop settings saved to {settings_path}")

    pair_soloist(env)
    executable = build_desktop()
    launch_application(executable, env)

    print("\nInstallation complete.")
    print(f"Settings: {settings_path}")
    print(f"Executable: {executable}")
    print(f"Logs: {settings_dir / 'logs' / 'oxytune.log'}")
    print("The OxyTune window should now be open. Future launches can use the executable directly.")


def renew_soloist() -> None:
    """Replace Soloist only. The API key, pairing, and settings are kept."""
    download_soloist(soloist_asset(), configured_soloist())
    print("\nSpotify Soloist was renewed.")
    print("If OxyTune shows an error, press Retry. Otherwise restart OxyTune to use the new build.")


def main() -> int:
    parser = argparse.ArgumentParser(description="Install and configure OxyTune.")
    parser.add_argument(
        "--renew-soloist",
        action="store_true",
        help="download the current Spotify Soloist and replace the installed one, without the rest of the setup",
    )
    arguments = parser.parse_args()
    try:
        if arguments.renew_soloist:
            renew_soloist()
        else:
            install()
    except InstallerError as error:
        print(f"\nError: {error}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("\nInstallation cancelled.", file=sys.stderr)
        return 130
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
