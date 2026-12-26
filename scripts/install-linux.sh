#!/usr/bin/env bash
set -euo pipefail

echo "=== BlinkTL Universal Linux Installer ==="

install_deps() {
  if command -v apt-get >/dev/null 2>&1; then
    echo "Detected Debian/Ubuntu/Mint (apt)"
    sudo apt-get update
    sudo apt-get install -y build-essential cmake pkg-config \
      tesseract-ocr tesseract-ocr-eng tesseract-ocr-ind tesseract-ocr-jpn \
      grim maim scrot libx11-dev libxcb-shape0-dev libxcb-xfixes0-dev \
      libxkbcommon-dev libwayland-dev libgl1-mesa-dev
  elif command -v dnf >/dev/null 2>&1; then
    echo "Detected Fedora/RHEL (dnf)"
    sudo dnf install -y gcc-c++ cmake pkgconf-pkg-config \
      tesseract tesseract-langpack-eng tesseract-langpack-ind tesseract-langpack-jpn \
      grim maim scrot libX11-devel libxcb-devel libxkbcommon-devel wayland-devel mesa-libGL-devel
  elif command -v pacman >/dev/null 2>&1; then
    echo "Detected Arch/Manjaro/EndeavourOS (pacman)"
    sudo pacman -S --needed --noconfirm base-devel cmake pkgconf \
      tesseract tesseract-data-eng tesseract-data-ind tesseract-data-jpn \
      grim maim scrot libx11 libxcb libxkbcommon wayland mesa
  elif command -v zypper >/dev/null 2>&1; then
    echo "Detected openSUSE (zypper)"
    sudo zypper install -y gcc-c++ cmake pkg-config \
      tesseract-ocr tesseract-ocr-traineddata-english tesseract-ocr-traineddata-indonesian \
      grim maim scrot libX11-devel libxcb-devel libxkbcommon-devel wayland-devel Mesa-libGL-devel
  else
    echo "Unknown package manager. Please ensure: cmake, g++, tesseract-ocr, and grim (Wayland) or maim/scrot (X11) are installed."
  fi
}

if [[ "${1:-}" != "--skip-deps" ]]; then
  install_deps
fi

echo "Building BlinkTL (release with native CTranslate2 Offline support)..."
cargo build --release

BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
mkdir -p "${BIN_DIR}" "${APP_DIR}"
install -m 755 target/release/blinktl "${BIN_DIR}/blinktl"

cat > "${APP_DIR}/blinktl.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=BlinkTL
Comment=Ultra-lightweight Screen OCR & Instant Translation
Exec=${BIN_DIR}/blinktl
Terminal=false
Categories=Utility;Office;Translation;
Keywords=ocr;translate;screenshot;overlay;
EOF

echo ""
echo "Installed BlinkTL to ${BIN_DIR}/blinktl"
echo "Wayland shortcut commands (bind in GNOME/KDE/Hyprland/Sway settings):"
echo "  Alt+Q  -> blinktl --snip"
echo "  Alt+W  -> blinktl --image-ocr"
echo "  Alt+E  -> blinktl --overlay"
echo "  Alt+R  -> blinktl --show-box"
