#!/usr/bin/env bash
# PPEW Slides / Sheets / PDF / Writer を macOS の .app にまとめる（Slides PLAN M4-T04・AC-022、Sheets SH-M5-3d、Writer WR-M5-2d）。
# 使い方: bash scripts/bundle-macos.sh [slides|sheets|pdf|writer]   （既定は slides）
#   → target/release/bundle/PPEW Slides.app / PPEW Sheets.app / PPEW PDF.app / PPEW Writer.app
# 署名と /Applications への配置は人間が行う（CLAUDE.md 6章）。手順は README。
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "macOS で実行してください" >&2
  exit 1
fi

case "${1:-slides}" in
  slides) NAME="PPEW Slides" ;;
  sheets) NAME="PPEW Sheets" ;;
  pdf) NAME="PPEW PDF" ;;
  writer) NAME="PPEW Writer" ;;
  *)
    echo "使い方: bash scripts/bundle-macos.sh [slides|sheets|pdf|writer]" >&2
    exit 2
    ;;
esac
CRATE="ppew-${1:-slides}"

VERSION="$(tr -d '[:space:]' < "$REPO/VERSION")"
APP="$REPO/target/release/bundle/$NAME.app"

cargo build --release -p "$CRATE" --bin "$CRATE" --manifest-path "$REPO/Cargo.toml"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$REPO/target/release/$CRATE" "$APP/Contents/MacOS/$CRATE"
sed "s/@VERSION@/$VERSION/g" "$REPO/crates/$CRATE/bundle/macos/Info.plist" > "$APP/Contents/Info.plist"
if [[ -f "$REPO/assets/icon/AppIcon.icns" ]]; then
  cp "$REPO/assets/icon/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
fi
plutil -lint "$APP/Contents/Info.plist"
python3 "$REPO/scripts/third_party.py" "$APP/Contents/Resources/THIRD-PARTY-LICENSES.txt"
cp "$REPO/LICENSE-MIT" "$REPO/LICENSE-APACHE" "$APP/Contents/Resources/"

echo "できました: $APP"
echo "次に（人間が）: codesign --force --deep -s - \"$APP\""
