@echo off
rem Builds, tests and packages the Windows release on this Windows machine:
rem   scripts\build_win.bat   ->  dist\OpenGrid-Plugin-Manager-<version>-windows-x64-setup.exe
rem Needs Rust with the MSVC x64 toolchain, the Visual Studio C++ build tools, and Inno Setup 6 or 7.
setlocal
cd /d "%~dp0.."

for /f "tokens=3" %%v in ('findstr /b /c:"version = " Cargo.toml') do set VERSION=%%~v
if not defined VERSION (echo no version in Cargo.toml & exit /b 1)

cargo build --release --locked -p ogpm-app -p ogpm || exit /b 1
cargo test --workspace --locked || exit /b 1

set ISCC=
for %%p in ("%ProgramFiles(x86)%\Inno Setup 7\ISCC.exe" "%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe" "%ProgramFiles%\Inno Setup 7\ISCC.exe" "%ProgramFiles%\Inno Setup 6\ISCC.exe") do if exist %%p set ISCC=%%p
if not defined ISCC (echo Inno Setup was not found & exit /b 1)

%ISCC% /Qp /DAppVersion=%VERSION% "/DRoot=%CD%" installer\windows\OpenGridPluginManager.iss || exit /b 1
certutil -hashfile "dist\OpenGrid-Plugin-Manager-%VERSION%-windows-x64-setup.exe" SHA256
