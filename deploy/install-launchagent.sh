#!/bin/zsh
# Deja el server corriendo siempre (arranca con la sesión, se relanza si muere).
# Uso: pnpm build && zsh deploy/install-launchagent.sh    |  desinstalar: zsh deploy/install-launchagent.sh --remove
set -e
LABEL=com.kevin.luces
PLIST=~/Library/LaunchAgents/$LABEL.plist
DIR=$(cd "$(dirname "$0")/.." && pwd)
BIN=$DIR/server/target/release/luces
LOG=~/Library/Logs/luces.log

if [[ "$1" == "--remove" ]]; then
  launchctl bootout gui/$UID "$PLIST" 2>/dev/null || true
  rm -f "$PLIST"
  echo "LaunchAgent removido."
  exit 0
fi

if [[ ! -x "$BIN" ]]; then
  echo "Falta el binario: corré 'pnpm build' (o 'cargo build --release --manifest-path server/Cargo.toml')."
  exit 1
fi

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
