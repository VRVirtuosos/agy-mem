#!/bin/sh
# 1-line macOS & Linux installer for agy-mem (SHA-256 verified, zero Node/Python/Rust required).
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.sh | sh -s -- --no-mcp
#   curl -fsSL https://raw.githubusercontent.com/VRVirtuosos/agy-mem/main/install.sh | sh -s -- --replace-node

set -eu

REPO="VRVirtuosos/agy-mem"
VERSION="${AGY_MEM_VERSION:-latest}"
INSTALL_ARGS=""

for arg in "$@"; do
  case "$arg" in
    --version=*)
      VERSION="${arg#--version=}"
      ;;
    --replace-node|--replace-legacy|--no-mcp|--lazy|--skip-doctor)
      INSTALL_ARGS="$INSTALL_ARGS $arg"
      ;;
    *)
      echo "Unknown option: $arg" >&2
      echo "Supported options: --replace-node --no-mcp --lazy --skip-doctor --version=vX.Y.Z" >&2
      exit 1
      ;;
  esac
done

OS="$(uname -s)"
ARCH="$(uname -m)"

ASSET=""
case "$OS/$ARCH" in
  Darwin/arm64|Darwin/aarch64)
    ASSET="agy-mem-macos-arm64"
    ;;
  Linux/x86_64|Linux/amd64)
    ASSET="agy-mem-linux-x64"
    ;;
  *)
    echo "No prebuilt release binary for $OS/$ARCH yet." >&2
    echo "Build natively from source (Rust 1.80+):" >&2
    echo "  git clone https://github.com/$REPO.git && cd agy-mem && cargo build --release && ./target/release/agy-mem install" >&2
    exit 1
    ;;
esac

if [ "$VERSION" = "latest" ]; then
  BASE_URL="https://github.com/$REPO/releases/latest/download"
else
  BASE_URL="https://github.com/$REPO/releases/download/$VERSION"
fi

TMP_DIR="$(mktemp -d 2>/dev/null || mktemp -d -t agy-mem-install)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

download() {
  url="$1"
  out="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --connect-timeout 10 --max-time 120 "$url" -o "$out"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$out" "$url"
  else
    echo "ERROR: Neither curl nor wget is installed." >&2
    exit 1
  fi
}

BIN_PATH="$TMP_DIR/agy-mem"
SUMS_PATH="$TMP_DIR/SHA256SUMS.txt"

echo "Downloading $ASSET from $BASE_URL ..."
download "$BASE_URL/$ASSET" "$BIN_PATH"
download "$BASE_URL/SHA256SUMS.txt" "$SUMS_PATH"

EXPECTED="$(grep " $ASSET\$" "$SUMS_PATH" | awk '{print $1}' | head -n 1 || true)"
if [ -z "$EXPECTED" ]; then
  EXPECTED="$(grep "$ASSET" "$SUMS_PATH" | awk '{print $1}' | head -n 1 || true)"
fi
if [ -z "$EXPECTED" ]; then
  echo "ERROR: Could not find SHA-256 entry for $ASSET in SHA256SUMS.txt" >&2
  exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  ACTUAL="$(sha256sum "$BIN_PATH" | awk '{print $1}')"
elif command -v shasum >/dev/null 2>&1; then
  ACTUAL="$(shasum -a 256 "$BIN_PATH" | awk '{print $1}')"
else
  echo "ERROR: Neither sha256sum nor shasum is installed to verify download integrity." >&2
  exit 1
fi

EXPECTED_LC="$(printf '%s' "$EXPECTED" | tr 'A-F' 'a-f')"
ACTUAL_LC="$(printf '%s' "$ACTUAL" | tr 'A-F' 'a-f')"
if [ "$ACTUAL_LC" != "$EXPECTED_LC" ]; then
  echo "ERROR: SHA-256 mismatch for $ASSET! Expected $EXPECTED_LC, got $ACTUAL_LC" >&2
  exit 1
fi
echo "SHA-256 verified: $ACTUAL_LC"

chmod +x "$BIN_PATH"
if [ "$OS" = "Darwin" ] && command -v xattr >/dev/null 2>&1; then
  xattr -d com.apple.quarantine "$BIN_PATH" 2>/dev/null || true
fi

# shellcheck disable=SC2086
"$BIN_PATH" install $INSTALL_ARGS
