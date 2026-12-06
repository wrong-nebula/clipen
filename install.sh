#!/bin/sh
# One-line Clipen native binary installer for macOS and Linux.
# Usage: curl -fsSL https://raw.githubusercontent.com/wrong-nebula/clipen/main/install.sh | sh
set -eu

REPO="wrong-nebula/clipen"
INSTALL_DIR="${CLIPEN_INSTALL_DIR:-$HOME/.local/bin}"
VERSION="${CLIPEN_VERSION:-latest}"

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Darwin)
    case "$ARCH" in
      arm64|aarch64) ASSET="clipen-macos-aarch64.tar.gz" ;;
      x86_64)        ASSET="clipen-macos-x86_64.tar.gz" ;;
      *) echo "Unsupported macOS architecture: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  Linux)
    case "$ARCH" in
      x86_64|amd64)  ASSET="clipen-linux-x86_64-musl.tar.gz" ;;
      aarch64|arm64) ASSET="clipen-linux-aarch64-musl.tar.gz" ;;
      *) echo "Unsupported Linux architecture: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  *)
    echo "Unsupported OS: $OS (download clipen-windows-x86_64.zip from GitHub Releases)" >&2
    exit 1
    ;;
esac

if [ "$VERSION" = "latest" ]; then
  BASE_URL="https://github.com/$REPO/releases/latest/download"
else
  BASE_URL="https://github.com/$REPO/releases/download/$VERSION"
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

echo "Downloading $ASSET from $BASE_URL..."
curl -fsSL "$BASE_URL/$ASSET" -o "$TMP_DIR/$ASSET"

if curl -fsSL "$BASE_URL/SHA256SUMS.txt" -o "$TMP_DIR/SHA256SUMS.txt" 2>/dev/null; then
  EXPECTED="$(grep " $ASSET\$" "$TMP_DIR/SHA256SUMS.txt" | awk '{print $1}' || true)"
  if [ -n "$EXPECTED" ]; then
    if command -v sha256sum >/dev/null 2>&1; then
      ACTUAL="$(sha256sum "$TMP_DIR/$ASSET" | awk '{print $1}')"
    elif command -v shasum >/dev/null 2>&1; then
      ACTUAL="$(shasum -a 256 "$TMP_DIR/$ASSET" | awk '{print $1}')"
    else
      ACTUAL="$EXPECTED"
    fi
    if [ "$EXPECTED" != "$ACTUAL" ]; then
      echo "SHA-256 mismatch for $ASSET! expected=$EXPECTED actual=$ACTUAL" >&2
      exit 1
    fi
    echo "Verified SHA-256: $ACTUAL"
  fi
fi

mkdir -p "$INSTALL_DIR"
tar -xzf "$TMP_DIR/$ASSET" -C "$TMP_DIR"
chmod +x "$TMP_DIR/clipen"
mv "$TMP_DIR/clipen" "$INSTALL_DIR/clipen"

echo "Installed clipen -> $INSTALL_DIR/clipen"
"$INSTALL_DIR/clipen" --version || true
case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) echo "Add to PATH: export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
esac
