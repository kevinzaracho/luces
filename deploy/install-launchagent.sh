#!/bin/zsh
# Deja el server corriendo siempre (arranca con la sesión, se relanza si muere).
# Uso: pnpm build && zsh deploy/install-launchagent.sh    |  desinstalar: zsh deploy/install-launchagent.sh --remove
#
# El binario va adentro de una app mínima (Luces.app, com.kevin.luces): macOS sólo le da permiso
# de "Red local" a un servicio de launchd si tiene identidad propia. La primera vez (y después de
# cada recompilación) pregunta si "Luces" puede buscar dispositivos en la red local: hay que permitirlo.
set -e
LABEL=com.kevin.luces
PLIST=~/Library/LaunchAgents/$LABEL.plist
DIR=$(cd "$(dirname "$0")/.." && pwd)
SRC=$DIR/server/target/release/luces
APP=$DIR/server/target/release/Luces.app
BIN=$APP/Contents/MacOS/luces
LOG=~/Library/Logs/luces.log

if [[ "$1" == "--remove" ]]; then
  launchctl bootout gui/$UID "$PLIST" 2>/dev/null || true
  rm -f "$PLIST"
  echo "LaunchAgent removido."
  exit 0
fi

if [[ ! -x "$SRC" ]]; then
  echo "Falta el binario: corré 'pnpm build' (o 'cargo build --release --manifest-path server/Cargo.toml')."
  exit 1
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$SRC" "$BIN"
cat > "$APP/Contents/Info.plist" <<INFO
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>$LABEL</string>
  <key>CFBundleName</key><string>Luces</string>
  <key>CFBundleExecutable</key><string>luces</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>LSBackgroundOnly</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>Para controlar las luces Tuya del depto por la red de casa.</string>
</dict>
</plist>
INFO
codesign --force --sign - --identifier "$LABEL" "$APP"

mkdir -p ~/Library/LaunchAgents
cat > "$PLIST" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$LABEL</string>
  <key>ProgramArguments</key>
  <array><string>$BIN</string></array>
  <key>WorkingDirectory</key><string>$DIR</string>
  <key>EnvironmentVariables</key>
  <dict><key>LUCES_ROOT</key><string>$DIR</string><key>PORT</key><string>3080</string></dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardOutPath</key><string>$LOG</string>
  <key>StandardErrorPath</key><string>$LOG</string>
</dict>
</plist>
PLIST
launchctl bootout gui/$UID "$PLIST" 2>/dev/null || true
launchctl bootstrap gui/$UID "$PLIST"
echo "Listo: $LABEL corriendo en http://localhost:3080 (log: $LOG)"
echo "Si macOS pregunta si \"Luces\" puede buscar dispositivos en la red local, tocá Permitir."
