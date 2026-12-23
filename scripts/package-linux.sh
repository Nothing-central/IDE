#!/usr/bin/env bash
# Package the Linux release build.
#
# Output (in dist/):
#   nth-ide-<ver>-linux-x86_64.tar.gz
#   SHA256SUMS.linux
#
# The tarball holds the binary, README, the nth license, third-party notices,
# the verbatim upstream license texts, and a .desktop entry.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$ROOT"

VERSION=$(sed -n 's/^version = "\([^"]*\)"/\1/p' ide/Cargo.toml | head -n 1)
if [ -z "$VERSION" ]; then
    echo "package-linux: could not read the version from ide/Cargo.toml" >&2
    exit 1
fi

BIN=${IDE_RELEASE_BINARY:-ide/target/release/nth-ide}
if [ ! -f "$BIN" ]; then
    echo "package-linux: release binary not found at $BIN. Run: cargo build --manifest-path ide/Cargo.toml --release --locked" >&2
    exit 1
fi

NAME="nth-ide-${VERSION}-linux-x86_64"
DIST="$ROOT/dist"
STAGE="$DIST/$NAME"

rm -rf "$STAGE"
mkdir -p "$STAGE/licenses"
cp "$BIN" "$STAGE/nth-ide"
chmod 755 "$STAGE/nth-ide"
cp README.md "$STAGE/README.md"
cp Nthsrc/LICENSE "$STAGE/LICENSE-nth"
cp Nthsrc/THIRD_PARTY_NOTICES.md "$STAGE/THIRD_PARTY_NOTICES.md"
cp -R Nthsrc/licenses/. "$STAGE/licenses/"
cp ide/assets/nth-ide.desktop "$STAGE/nth-ide.desktop"

tar -C "$DIST" -czf "$DIST/$NAME.tar.gz" "$NAME"
rm -rf "$STAGE"
(cd "$DIST" && sha256sum "$NAME.tar.gz" > SHA256SUMS.linux)
echo "Packaged dist/$NAME.tar.gz"
(cd "$DIST" && sha256sum -c SHA256SUMS.linux)
