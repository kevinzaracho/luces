#!/bin/zsh
# Deja el server corriendo siempre (arranca con la sesión, se relanza si muere).
# Uso: pnpm build && zsh deploy/install-launchagent.sh    |  desinstalar: zsh deploy/install-launchagent.sh --remove
#
# macOS sólo le da permiso de "Red local" a un servicio con identidad propia, y lo recuerda por la
# firma de la app. Por eso el LaunchAgent no corre el server directo sino Luces.app: un lanzador
# mínimo (deploy/launcher.c) que se compila y firma UNA sola vez y arranca el server como hijo.
# La primera vez macOS pregunta si "Luces" puede buscar dispositivos en la red local → Permitir.
# Después el server se puede recompilar las veces que haga falta sin que vuelva a preguntar
# (sólo vuelve a preguntar si cambia el lanzador o su Info.plist).
set -e
LABEL=com.kevin.luces
PLIST=~/Library/LaunchAgents/$LABEL.plist
DIR=$(cd "$(dirname "$0")/.." && pwd)
SRC=$DIR/server/target/release/luces
HOME_APP="$HOME/Library/Application Support/Luces"
APP="$HOME_APP/Luces.app"
LAUNCHER="$APP/Contents/MacOS/Luces"
STAMP="$HOME_APP/launcher.sha256"
LOG=~/Library/Logs/luces.log

if [[ "$1" == "--remove" ]]; then
  launchctl bootout gui/$UID "$PLIST" 2>/dev/null || true
  rm -f "$PLIST"
  echo "LaunchAgent removido. (Luces.app queda en $HOME_APP para no perder el permiso de red local.)"
  exit 0
fi

if [[ ! -x "$SRC" ]]; then
  echo "Falta el binario: corré 'pnpm build' (o 'cargo build --release --manifest-path server/Cargo.toml')."
  exit 1
fi

INFO=$(cat <<INFO
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>$LABEL</string>
  <key>CFBundleName</key><string>Luces</string>
  <key>CFBundleExecutable</key><string>Luces</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.0</string>
  <key>LSBackgroundOnly</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>Para controlar las luces Tuya del depto por la red de casa.</string>
</dict>
</plist>
INFO
)

# El lanzador se arma sólo si falta o si cambió (eso sí pide el permiso otra vez).
HASH=$( { cat "$DIR/deploy/launcher.c"; print -r -- "$INFO"; } | shasum -a 256 | cut -d' ' -f1)
NEW_APP=0
if [[ ! -x "$LAUNCHER" || "$(cat "$STAMP" 2>/dev/null)" != "$HASH" ]]; then
  rm -rf "$APP"
  mkdir -p "$APP/Contents/MacOS"
  cc -O2 -Wall -o "$LAUNCHER" "$DIR/deploy/launcher.c"
  print -r -- "$INFO" > "$APP/Contents/Info.plist"
  codesign --force --sign - --identifier "$LABEL" "$APP"
  print -r -- "$HASH" > "$STAMP"
  NEW_APP=1
fi
# La app vieja (antes iba en target/, con el server adentro): ya no se usa.
rm -rf "$DIR/server/target/release/Luces.app"

mkdir -p ~/Library/LaunchAgents
cat > "$PLIST" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$LABEL</string>
  <key>ProgramArguments</key>
  <array><string>$LAUNCHER</string><string>$SRC</string></array>
  <key>AssociatedBundleIdentifiers</key>
  <array><string>$LABEL</string></array>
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
if (( NEW_APP )); then
  echo "Luces.app es nueva: si macOS pregunta si \"Luces\" puede buscar dispositivos en la red local, tocá Permitir."
  echo "Es la última vez: las próximas recompilaciones del server no lo vuelven a pedir."
else
  echo "Mismo lanzador de siempre: no hace falta volver a dar permiso."
fi
