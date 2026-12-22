#!/usr/bin/env bash
# Re-download PKief.material-icon-theme from Open VSX into ide/assets/material-icons.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="$ROOT/.work/icons"
DEST="$ROOT/ide/assets/material-icons"
mkdir -p "$WORK"
META="$WORK/latest.json"
curl -s https://open-vsx.org/api/PKief/material-icon-theme/latest -o "$META"
read -r VERSION URL < <(python3 - "$META" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
print(d["version"], d["files"]["download"])
PY
)
echo "Downloading material-icon-theme $VERSION from $URL"
curl -sL -o "$WORK/material-icon-theme.vsix" "$URL"
rm -rf "$WORK/extracted" && mkdir -p "$WORK/extracted"
unzip -q -o "$WORK/material-icon-theme.vsix" -d "$WORK/extracted"
rm -rf "$DEST" && mkdir -p "$DEST"
cp -r "$WORK/extracted/extension/icons" "$DEST/icons"
cp "$WORK/extracted/extension/dist/material-icons.json" "$DEST/material-icons.json"
cp "$WORK/extracted/extension/LICENSE.txt" "$DEST/LICENSE"
cat > "$DEST/NOTICE" <<'NOTICE'
Material Icon Theme assets
==========================

The files in this directory (dist index `material-icons.json` and the SVG icons
in `icons/`) come from PKief.material-icon-theme, downloaded from Open VSX:

  https://open-vsx.org/extension/PKief/material-icon-theme

Copyright (c) Philipp Kief and contributors.
Licensed under the MIT License. See `LICENSE` in this directory.

Only the runtime assets needed by the IDE are vendored here. Screenshots,
localization files, the logo and the extension manifest are not included.
The index and SVGs are used unchanged.
NOTICE
echo "Installed material icons $VERSION into $DEST"
