@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0fetch-runtime.ps1" %*
