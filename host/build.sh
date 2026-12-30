#!/bin/sh
# Compila y empaqueta build/not-vnc.app
# NOTVNC_SIGN_ID="Apple Development: ..." conserva los permisos de macOS entre compilaciones.
set -e
cd "$(dirname "$0")"
swift build -c release
APP=build/not-vnc.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$(swift build -c release --show-bin-path)/NotVNCHost" "$APP/Contents/MacOS/"
cat > "$APP/Contents/Info.plist" <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>local.not-vnc.host</string>
<key>CFBundleName</key><string>not-vnc</string>
<key>CFBundleExecutable</key><string>NotVNCHost</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>LSUIElement</key><true/>
</dict></plist>
P
codesign --force --sign "${NOTVNC_SIGN_ID:--}" "$APP"
echo "Listo: host/$APP"
# --restart: cierra el host abierto y abre el nuevo; el cliente se reconecta solo
if [ "$1" = "--restart" ]; then
  pkill -x NotVNCHost || true
  while pgrep -x NotVNCHost >/dev/null; do sleep 0.2; done
  open "$APP"
fi
