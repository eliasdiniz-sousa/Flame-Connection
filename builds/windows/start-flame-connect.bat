@echo off
title Flame Connect
cd /d "%~dp0"

net session >nul 2>&1
if %errorlevel% neq 0 (
    echo Solicitando permissao de Administrador para criar a rede virtual Wintun...
    powershell -Command "Start-Process -FilePath '%~f0' -Verb RunAs"
    exit /b
)

if not exist "%~dp0wintun.dll" (
    echo [ERRO] wintun.dll nao encontrado na pasta %~dp0
    echo Extraia TODOS os arquivos do zip juntos na mesma pasta.
    pause
    exit /b 1
)

start "" "%~dp0flame-connect.exe"
