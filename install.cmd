@echo off
setlocal
cd /d "%~dp0"

py -3 -c "import sys; raise SystemExit(0 if sys.version_info >= (3, 9) else 1)" >nul 2>nul
if not errorlevel 1 goto run_py

where python >nul 2>nul
if errorlevel 1 goto install_python
python -c "import sys; raise SystemExit(0 if sys.version_info >= (3, 9) else 1)" >nul 2>nul
if not errorlevel 1 goto run_python
goto install_python

:run_py
py -3 "%~dp0install.py" %*
set "OX_RLT=%ERRORLEVEL%"
goto finish

:run_python
python "%~dp0install.py" %*
set "OX_RLT=%ERRORLEVEL%"
goto finish

:install_python
echo Python 3 was not found. Installing Python 3.12 with winget...
where winget >nul 2>nul
if errorlevel 1 goto no_winget
winget install --id Python.Python.3.12 --exact --scope user --source winget --accept-source-agreements --accept-package-agreements
if errorlevel 1 goto no_python_after_install

set "OX_PYTHON="
for /d %%D in ("%LOCALAPPDATA%\Programs\Python\Python3*") do if exist "%%~fD\python.exe" set "OX_PYTHON=%%~fD\python.exe"
if defined OX_PYTHON goto run_installed_python

py -3 -c "import sys; raise SystemExit(0 if sys.version_info >= (3, 9) else 1)" >nul 2>nul
if not errorlevel 1 goto run_py
goto no_python_after_install

:run_installed_python
"%OX_PYTHON%" "%~dp0install.py" %*
set "OX_RLT=%ERRORLEVEL%"
goto finish

:no_winget
echo Python 3 is required. Install it from https://www.python.org/downloads/ and run install.cmd again.
pause
exit /b 1

:no_python_after_install
echo Python 3 could not be started after installation. Install it from https://www.python.org/downloads/ and run install.cmd again.
pause
exit /b 1

:finish
if not "%OX_RLT%"=="0" (
  echo.
  echo OxyTune installation failed with exit code %OX_RLT%.
  pause
)
exit /b %OX_RLT%
