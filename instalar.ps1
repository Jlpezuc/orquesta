# Compila Orquesta, la empaqueta con Electron e instala el resultado (Windows 10/11, sin administrador).
#
#   powershell -ExecutionPolicy Bypass -File .\instalar.ps1
#
# Requisitos: Rust (https://rustup.rs, con las «Build Tools» de Visual Studio), Node.js 20+ y Git.
# También necesitas el CLI de Claude Code (`claude`), con al menos una cuenta con sesión iniciada.
# Sin compilar nada: baja «Orquesta-Setup-….exe» de la página de Releases del repositorio, si hay uno publicado.
param([switch]$SoloEmpaquetar)

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

function Need($cmd, $hint) {
  if (-not (Get-Command $cmd -ErrorAction SilentlyContinue)) { throw "No encontré «$cmd». $hint" }
}
Need cargo 'Instala Rust desde https://rustup.rs'
Need node  'Instala Node.js 20 o superior desde https://nodejs.org'
Need npm   'Viene con Node.js'

if (-not (Get-Command claude -ErrorAction SilentlyContinue) -and -not (Test-Path "$env:USERPROFILE\.local\bin\claude.exe")) {
  Write-Warning 'No encontré el CLI «claude». Instálalo (https://claude.ai/install.ps1) antes de crear sesiones.'
}

cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'falló cargo build' }
node packaging/windows/build.mjs
if ($LASTEXITCODE -ne 0) { throw 'falló el empaquetado' }

$setup = Get-ChildItem packaging/windows/stage/dist -Filter 'Orquesta-Setup-*.exe' | Select-Object -First 1
if (-not $setup) { throw 'no se generó el instalador' }
Write-Host "Instalador: $($setup.FullName)"
if ($SoloEmpaquetar) { return }
Start-Process -FilePath $setup.FullName -Wait
Write-Host 'Listo: búscala en el menú Inicio como «Orquesta».'
