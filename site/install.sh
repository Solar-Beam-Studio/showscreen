#!/bin/sh
set -eu

BASE_URL="${SHOWSCREEN_DOWNLOAD_URL:-https://showscreen.org/downloads}"
OS="$(uname -s)"
ARCH="$(uname -m)"

say() { printf 'showscreen: %s\n' "$*"; }
die() { printf 'showscreen: error: %s\n' "$*" >&2; exit 1; }

command -v curl >/dev/null 2>&1 || die "curl is required"

TMP_DIR="$(mktemp -d 2>/dev/null || mktemp -d -t showscreen)"
cleanup() { rm -rf "$TMP_DIR"; }
trap cleanup EXIT INT TERM

verify_sha256() {
  file="$1"
  name="$2"
  sums="$TMP_DIR/SHA256SUMS.txt"
  if ! curl -fsSL "$BASE_URL/SHA256SUMS.txt" -o "$sums" 2>/dev/null; then
    return 0
  fi
  expected="$(awk -v f="$name" '$2 == f { print $1 }' "$sums")"
  [ -n "$expected" ] || return 0
  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$file" | awk '{ print $1 }')"
  elif command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 "$file" | awk '{ print $1 }')"
  else
    return 0
  fi
  [ "$actual" = "$expected" ] || die "SHA-256 mismatch for $name (expected $expected, got $actual)"
}

case "$OS" in
  Linux)
    case "$ARCH" in
      x86_64|amd64) ASSET="showscreen-linux-x86_64.tar.gz" ;;
      *) die "unsupported Linux architecture: $ARCH (build from source with cargo install --git https://github.com/Solar-Beam-Studio/showscreen)" ;;
    esac

    BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
    APP_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
    ICON_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
    mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"

    say "downloading $ASSET..."
    curl -fL --progress-bar "$BASE_URL/$ASSET" -o "$TMP_DIR/$ASSET"
    verify_sha256 "$TMP_DIR/$ASSET" "$ASSET"

    tar -xzf "$TMP_DIR/$ASSET" -C "$TMP_DIR"
    install -m 755 "$TMP_DIR/showscreen" "$BIN_DIR/showscreen"

    cat > "$ICON_DIR/showscreen.svg" <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
  <rect x="2" y="2" width="60" height="60" rx="15" fill="#14161B" stroke="#2D313D" stroke-width="2"/>
  <rect x="14" y="17" width="36" height="24" rx="5" fill="none" stroke="#EDEFF3" stroke-width="3.6"/>
  <path d="M24 48h16" stroke="#6E7BF2" stroke-width="3.8" stroke-linecap="round"/>
</svg>
SVG

    cat > "$APP_DIR/showscreen.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=ShowScreen
Comment=Peer-to-peer remote support with built-in AI debugging
Exec=$BIN_DIR/showscreen
Icon=showscreen
Terminal=false
Categories=Network;RemoteAccess;Utility;
StartupWMClass=showscreen
DESK

    if command -v update-desktop-database >/dev/null 2>&1; then
      update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
    fi

    say "installed to $BIN_DIR/showscreen (and added to your app launcher)."
    case ":${PATH:-}:" in
      *":$BIN_DIR:"*) say "run 'showscreen' or open ShowScreen from your desktop menu." ;;
      *) say "add $BIN_DIR to your PATH (export PATH=\"$BIN_DIR:\$PATH\") or open ShowScreen from your desktop menu." ;;
    esac
    ;;

  Darwin)
    case "$ARCH" in
      arm64|aarch64) ASSET="showscreen-macos-arm64.zip" ;;
      *) die "unsupported macOS architecture: $ARCH (Apple Silicon prebuilt; Intel can build with cargo install --git https://github.com/Solar-Beam-Studio/showscreen)" ;;
    esac

    DEST_APPS="/Applications"
    if [ ! -w "$DEST_APPS" ]; then
      DEST_APPS="$HOME/Applications"
      mkdir -p "$DEST_APPS"
    fi
    BIN_DIR="$HOME/.local/bin"
    mkdir -p "$BIN_DIR"

    say "downloading $ASSET..."
    curl -fL --progress-bar "$BASE_URL/$ASSET" -o "$TMP_DIR/$ASSET"
    verify_sha256 "$TMP_DIR/$ASSET" "$ASSET"

    ditto -x -k "$TMP_DIR/$ASSET" "$TMP_DIR" 2>/dev/null || unzip -q "$TMP_DIR/$ASSET" -d "$TMP_DIR"
    rm -rf "$DEST_APPS/ShowScreen.app"
    mv "$TMP_DIR/ShowScreen.app" "$DEST_APPS/ShowScreen.app"
    ln -sf "$DEST_APPS/ShowScreen.app/Contents/MacOS/showscreen" "$BIN_DIR/showscreen"

    say "installed $DEST_APPS/ShowScreen.app and linked $BIN_DIR/showscreen."
    say "open ShowScreen from Applications or run 'showscreen'."
    ;;

  *)
    die "unsupported OS: $OS (on Windows, run: irm https://showscreen.org/install.ps1 | iex)"
    ;;
esac
