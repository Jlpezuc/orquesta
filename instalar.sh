#!/bin/sh
# Compila Orquesta, la copia a ~/.local/bin y crea su lanzador (con ícono) en el menú de aplicaciones.
set -e
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
if ! command -v electron >/dev/null && ! ls /usr/bin/electron[0-9]* >/dev/null 2>&1; then
  echo "Aviso: no encontré Electron. Instálalo con «sudo pacman -S electron» (la ventana lo necesita)."
fi
cargo build --release
BIN="$HOME/.local/bin/orquesta"
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"
install -m 755 target/release/orquesta "$BIN"
for s in 48 64 128 256 512; do
  d="$HOME/.local/share/icons/hicolor/${s}x${s}/apps"
  mkdir -p "$d"
  "$BIN" icon "$d/orquesta.png" "$s"
done
ICON="$HOME/.local/share/icons/hicolor/256x256/apps/orquesta.png"
cat > "$HOME/.local/share/applications/orquesta.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=Orquesta
GenericName=Agentes de IA
Comment=Claude Code, ChatGPT, DeepSeek, modelos gratis y locales en un solo lugar
Exec=$BIN
Icon=$ICON
StartupWMClass=orquesta
StartupNotify=true
Terminal=false
Categories=Development;Utility;
Keywords=claude;ai;ia;opencode;chatgpt;deepseek;
DESK
# Núcleo como servicio de usuario: queda disponible para Puente aunque no haya ventana.
UNITS="$HOME/.config/systemd/user"
mkdir -p "$UNITS"
install -m 644 orquesta.service "$UNITS/orquesta.service"
if command -v systemctl >/dev/null; then
  systemctl --user daemon-reload 2>/dev/null || true
  systemctl --user enable orquesta.service >/dev/null 2>&1 || true
fi
# refrescar cachés del menú (KDE / freedesktop)
command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
for k in kbuildsycoca6 kbuildsycoca5; do command -v $k >/dev/null && $k --noincremental >/dev/null 2>&1 && break; done
echo "Listo: búscala en el menú como «Orquesta» o ejecuta «orquesta»."
