#!/bin/sh
set -eu
umask 022

main() {
  BASE_URL="${SHOWSCREEN_DOWNLOAD_URL:-https://showscreen.org/downloads}"
  OS="$(uname -s)"
  ARCH="$(uname -m)"

  say() { printf 'showscreen: %s\n' "$*"; }
  die() { printf 'showscreen: error: %s\n' "$*" >&2; exit 1; }

  command -v curl >/dev/null 2>&1 || die "curl is required"

  case "$BASE_URL" in
    https://*) ;;
    *) die "refusing non-HTTPS download URL: $BASE_URL" ;;
  esac

  TMP_DIR="$(mktemp -d 2>/dev/null || mktemp -d -t showscreen)"
  trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

  fetch() {
    curl --proto '=https' --tlsv1.2 -fsSL "$@"
  }

  verify_sha256() {
    file="$1"
    name="$2"
    sums="$TMP_DIR/SHA256SUMS.txt"
    fetch "$BASE_URL/SHA256SUMS.txt" -o "$sums" || die "could not fetch SHA256SUMS.txt"
    expected="$(awk -v f="$name" '{ gsub(/\r/, ""); sub(/^\*/, "", $2); if ($2 == f) { print tolower($1); exit } }' "$sums")"
    case "$expected" in
      [0-9a-fA-F][0-9a-fA-F]*) ;;
      *) die "missing SHA-256 entry for $name in SHA256SUMS.txt" ;;
    esac
    [ "${#expected}" -eq 64 ] || die "invalid SHA-256 length for $name"
    if command -v sha256sum >/dev/null 2>&1; then
      actual="$(sha256sum "$file" | awk '{ print $1 }')"
    elif command -v shasum >/dev/null 2>&1; then
      actual="$(shasum -a 256 "$file" | awk '{ print $1 }')"
    else
      die "sha256sum or shasum is required to verify download integrity"
    fi
    [ "$actual" = "$expected" ] || die "SHA-256 mismatch for $name (expected $expected, got $actual)"
    say "verified SHA-256 ($name)."
  }

  case "$OS" in
    Linux)
      case "$ARCH" in
        x86_64|amd64) ASSET="showscreen-linux-x86_64.tar.gz" ;;
        *) die "unsupported Linux architecture: $ARCH (build with: cargo install --git https://github.com/Solar-Beam-Studio/showscreen)" ;;
      esac

      BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
      DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
      APP_DIR="$DATA_DIR/applications"
      ICON_PNG_DIR="$DATA_DIR/icons/hicolor/512x512/apps"
      ICON_SVG_DIR="$DATA_DIR/icons/hicolor/scalable/apps"
      mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_PNG_DIR" "$ICON_SVG_DIR"

      say "downloading $ASSET..."
      curl --proto '=https' --tlsv1.2 -fL --progress-bar "$BASE_URL/$ASSET" -o "$TMP_DIR/$ASSET"
      verify_sha256 "$TMP_DIR/$ASSET" "$ASSET"

      tar --no-same-owner --no-same-permissions -xzf "$TMP_DIR/$ASSET" -C "$TMP_DIR" showscreen
      [ -f "$TMP_DIR/showscreen" ] && [ ! -L "$TMP_DIR/showscreen" ] || die "archive missing showscreen binary"

      STAGE="$BIN_DIR/.showscreen.tmp.$$"
      install -m 755 "$TMP_DIR/showscreen" "$STAGE"
      mv -f "$STAGE" "$BIN_DIR/showscreen"

      SITE_ORIGIN="${BASE_URL%/downloads}"
      ICON_VALUE="showscreen"
      if curl --proto '=https' --tlsv1.2 -fsSL "$SITE_ORIGIN/icon-512.png" -o "$TMP_DIR/showscreen.png" 2>/dev/null; then
        mv -f "$TMP_DIR/showscreen.png" "$ICON_PNG_DIR/showscreen.png"
        ICON_VALUE="$ICON_PNG_DIR/showscreen.png"
      fi
      if curl --proto '=https' --tlsv1.2 -fsSL "$SITE_ORIGIN/icon.svg" -o "$TMP_DIR/showscreen.svg" 2>/dev/null; then
        mv -f "$TMP_DIR/showscreen.svg" "$ICON_SVG_DIR/showscreen.svg"
      fi

      cat > "$APP_DIR/showscreen.desktop" <<DESK
[Desktop Entry]
Type=Application
Name=ShowScreen
Comment=Peer-to-peer remote support with built-in AI debugging
Exec="$BIN_DIR/showscreen"
Icon=$ICON_VALUE
Terminal=false
Categories=Network;RemoteAccess;Utility;
StartupNotify=true
StartupWMClass=showscreen
DESK

      if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -f -t "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true
      fi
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
        *) die "unsupported macOS architecture: $ARCH (Apple Silicon prebuilt; Intel: cargo install --git https://github.com/Solar-Beam-Studio/showscreen)" ;;
      esac

      DEST_APPS="/Applications"
      if [ ! -w "$DEST_APPS" ]; then
        DEST_APPS="$HOME/Applications"
        mkdir -p "$DEST_APPS"
      fi
      BIN_DIR="$HOME/.local/bin"
      mkdir -p "$BIN_DIR"

      say "downloading $ASSET..."
      curl --proto '=https' --tlsv1.2 -fL --progress-bar "$BASE_URL/$ASSET" -o "$TMP_DIR/$ASSET"
      verify_sha256 "$TMP_DIR/$ASSET" "$ASSET"

      ditto -x -k "$TMP_DIR/$ASSET" "$TMP_DIR/extracted" 2>/dev/null || unzip -q "$TMP_DIR/$ASSET" -d "$TMP_DIR/extracted"
      [ -d "$TMP_DIR/extracted/ShowScreen.app" ] && [ ! -L "$TMP_DIR/extracted/ShowScreen.app" ] \
        || die "archive missing ShowScreen.app"
      if find "$TMP_DIR/extracted/ShowScreen.app" -type l | grep -q .; then
        die "unexpected symlink inside extracted ShowScreen.app"
      fi
      rm -rf "$DEST_APPS/ShowScreen.app"
      mv "$TMP_DIR/extracted/ShowScreen.app" "$DEST_APPS/ShowScreen.app"
      ln -sf "$DEST_APPS/ShowScreen.app/Contents/MacOS/showscreen" "$BIN_DIR/showscreen"

      say "installed $DEST_APPS/ShowScreen.app and linked $BIN_DIR/showscreen."
      say "open ShowScreen from Applications or run 'showscreen'."
      ;;

    *)
      die "unsupported OS: $OS (on Windows, run: irm https://showscreen.org/install.ps1 | iex)"
      ;;
  esac
}

main "$@"
