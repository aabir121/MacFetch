#!/bin/bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
SUPPORT_DIR="$HOME/Library/Application Support/MacFetch"
EXT_DEST="$SUPPORT_DIR/Extension"
HOST_DEST="$SUPPORT_DIR/macfetch-native-host"

clear
echo "============================================"
echo "  MacFetch Installer (App + Browser Bridge)"
echo "============================================"
echo ""

# 1. Locate MacFetch.app (either next to this script or in build/dist)
APP_SRC=""
for candidate in \
  "$SCRIPT_DIR/MacFetch.app" \
  "$REPO_DIR/dist/MacFetch-1.1.15/MacFetch.app" \
  "$REPO_DIR/build/DerivedData/Build/Products/Debug/MacFetch.app" \
  "$REPO_DIR/build/DerivedData/Build/Products/Release/MacFetch.app"; do
  if [ -d "$candidate" ]; then
    APP_SRC="$candidate"
    break
  fi
done

if [ -n "$APP_SRC" ]; then
  echo "[1/3] Installing MacFetch.app to /Applications..."
  rm -rf "/Applications/MacFetch.app"
  cp -R "$APP_SRC" "/Applications/MacFetch.app"
  xattr -dr com.apple.quarantine "/Applications/MacFetch.app" 2>/dev/null || true
else
  echo "[1/3] MacFetch.app not found next to installer — skipping app copy."
fi

# 2. Install Extension & Native Messaging Host
echo "[2/3] Installing Extension and Native Host..."
mkdir -p "$SUPPORT_DIR"

EXT_SRC="$SCRIPT_DIR/Extension"
[ -d "$EXT_SRC" ] || EXT_SRC="$REPO_DIR/Extension"
if [ -d "$EXT_SRC" ]; then
  rm -rf "$EXT_DEST"
  cp -R "$EXT_SRC" "$EXT_DEST"
fi

HOST_SRC="$SCRIPT_DIR/NativeHost/macfetch-native-host"
[ -f "$HOST_SRC" ] || HOST_SRC="$REPO_DIR/NativeHost/macfetch-native-host"
if [ -f "$HOST_SRC" ]; then
  cp "$HOST_SRC" "$HOST_DEST"
  chmod +x "$HOST_DEST"
fi

write_manifest() {
  local ext_id="$1"
  local origins="[\"chrome-extension://ojlhnfdbkeokolnkbobkoigegeaiaape/\""
  if [ -n "$ext_id" ]; then
    origins="$origins, \"chrome-extension://$ext_id/\""
  fi
  origins="$origins]"

  for browser_dir in \
    "$HOME/Library/Application Support/Google/Chrome/NativeMessagingHosts" \
    "$HOME/Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts" \
    "$HOME/Library/Application Support/Microsoft Edge/NativeMessagingHosts"; do
    mkdir -p "$browser_dir"
    cat > "$browser_dir/com.macfetch.native.json" <<EOF
{
  "name": "com.macfetch.native",
  "description": "MacFetch browser Native Messaging host",
  "path": "$HOST_DEST",
  "type": "stdio",
  "allowed_origins": $origins
}
EOF
  done
}

write_manifest ""

# 3. Guide user through loading the unpacked extension (Chrome blocks silent sideloading)
echo "[3/3] Opening Chrome Extensions page..."
echo ""
echo "Chrome requires one quick manual step for non-Store extensions:"
echo "  1. Enable 'Developer mode' (top-right toggle)"
echo "  2. Click 'Load unpacked' and select:"
echo "     $EXT_DEST"
echo ""
open -a "Google Chrome" "chrome://extensions" 2>/dev/null || open "chrome://extensions" 2>/dev/null || true
open -R "$EXT_DEST" 2>/dev/null || true

read -r -p "Optional: Paste the Extension ID here and press Enter to finish wiring: " EXT_ID
EXT_ID="$(echo "$EXT_ID" | tr -d '[:space:]')"
if [ -n "$EXT_ID" ]; then
  write_manifest "$EXT_ID"
  echo "Updated Native Messaging manifest with Extension ID: $EXT_ID"
fi

echo ""
echo "Done! Launching MacFetch..."
[ -d "/Applications/MacFetch.app" ] && open -a "/Applications/MacFetch.app" || true
echo "You can close this window."
