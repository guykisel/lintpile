@echo off
setlocal
rem Use installed tools only. Keep sandbox state separate from normal mise state.
set "MISE_STATE_DIR=%TEMP%\vetkit-mise-state"
set "MISE_AUTO_INSTALL=false"
set "MISE_ENV=sandbox"
if not defined RUSTUP_HOME set "RUSTUP_HOME=%USERPROFILE%\.rustup"
if not defined CARGO_HOME set "CARGO_HOME=%USERPROFILE%\.cargo"
mise %*
exit /b %errorlevel%
