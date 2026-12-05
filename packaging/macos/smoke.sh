#!/usr/bin/env bash
# Check a built disk image the way a user would get it: mount it, copy the app
# out, make sure nothing depends on libraries from the build machine, drive the
# bundled mpv over IPC, then launch the app. CI runs this after build.sh.
#   packaging/macos/smoke.sh jellyrust-X.Y.Z-<arch>.dmg [output folder]
set -euo pipefail
dmg="$1"
out="${2:-smoke}"
mkdir -p "$out"
work="$(mktemp -d)"
mnt="$work/mnt"
app_pid=""
cleanup() {
  [ -n "$app_pid" ] && kill "$app_pid" 2>/dev/null || true
  hdiutil detach "$mnt" -quiet 2>/dev/null || true
}
trap cleanup EXIT

echo "== disk image"
hdiutil attach "$dmg" -nobrowse -readonly -mountpoint "$mnt" -quiet
[ -L "$mnt/Applications" ]
ditto "$mnt/JellyRust.app" "$work/JellyRust.app"
APP="$work/JellyRust.app"
PLAYER="$APP/Contents/Resources/player"
codesign --verify --deep --verbose=2 "$APP"

echo "== no libraries from outside the app or the system"
bad=0
while IFS= read -r f; do
  file -b "$f" | grep -q 'Mach-O' || continue
  deps="$(otool -L "$f" | grep '^[[:space:]]' | awk '{print $1}' | grep -v -e '^/usr/lib/' -e '^/System/' -e '^@' || true)"
  # A library's first entry is its own install name.
  own="$(otool -D "$f" | sed -n 2p)"
  deps="$(printf '%s\n' "$deps" | grep -v -x -F -e "$own" -e '' || true)"
  if [ -n "$deps" ]; then
    echo "$f depends on:"
    echo "$deps"
    bad=1
  fi
done < <(find "$APP" -type f)
[ "$bad" = 0 ]

echo "== nothing newer than macOS 15.0 is required from the system"
# The runner's own macOS is newer, so launching here can't show this.
sdk="$(ls -d /Applications/Xcode*.app/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX15.0.sdk 2>/dev/null | head -1 || true)"
sdk="${MACOS_MIN_SDK:-$sdk}"
[ -n "$sdk" ] || { echo "no macOS 15.0 SDK (Xcode 16.0); set MACOS_MIN_SDK" >&2; exit 1; }
python3 packaging/macos/check-system-deps.py "$APP" "$sdk"

echo "== ffmpeg merges into mp4"
say -o "$work/voice.aiff" "JellyRust smoke test"
afconvert -f m4af -d aac "$work/voice.aiff" "$work/voice.m4a"
"$PLAYER/bin/ffmpeg" -hide_banner -loglevel error -i "$work/voice.m4a" -c copy "$work/merged.mp4"
"$PLAYER/bin/ffprobe" -hide_banner -loglevel error -show_entries stream=codec_name "$work/merged.mp4" | grep aac

echo "== bundled mpv: config, uosc, IPC, playback"
sock="/tmp/jr-smoke-$$.sock"
"$PLAYER/mpv.app/Contents/MacOS/mpv" --config-dir="$PLAYER/config" \
  --gpu-shader-cache-dir="$work/shaders" --watch-later-dir="$work/watch_later" \
  --idle=yes --vo=null --ao=null --input-ipc-server="$sock" --log-file="$out/mpv.log" >/dev/null &
mpv_pid=$!
python3 - "$sock" "$work/voice.m4a" <<'PY'
import json, socket, sys, time
sock, media = sys.argv[1:]
s = socket.socket(socket.AF_UNIX)
for _ in range(100):
    try:
        s.connect(sock)
        break
    except OSError:
        time.sleep(0.1)
else:
    sys.exit("mpv IPC socket did not appear")
s.settimeout(20)
f = s.makefile("rw")
def send(*cmd):
    f.write(json.dumps({"command": list(cmd)}) + "\n")
    f.flush()
time.sleep(2)
send("loadfile", media)
while True:
    msg = json.loads(f.readline())
    if msg.get("event") == "end-file":
        assert msg["reason"] == "eof", msg
        break
send("quit")
PY
wait "$mpv_pid"
grep -i 'uosc' "$out/mpv.log" | head -5
if grep -E '\[(e|f)\]\[(uosc|cplayer|config)' "$out/mpv.log"; then
  echo "mpv reported errors" >&2
  exit 1
fi
codesign --verify --deep "$APP"

echo "== video: a real window, the app's config"
for i in 1 2 3 4 5; do
  python3 packaging/macos/check-video.py "$PLAYER/mpv.app/Contents/MacOS/mpv" "$PLAYER/config" "$out"
done
codesign --verify --deep "$APP"

echo "== the app starts"
"$APP/Contents/MacOS/jellyrust" >"$out/app.log" 2>&1 &
app_pid=$!
sleep 25
cat "$out/app.log"
kill -0 "$app_pid" || { echo "the app exited" >&2; exit 1; }
# Best effort: runners may refuse screen capture.
osascript -e "tell application \"System Events\" to set frontmost of (first process whose unix id is $app_pid) to true" || true
sleep 2
screencapture -x "$out/screen.png" || echo "no screenshot"
ls "$HOME/Library/Application Support/jellyrust/config.json"
echo "smoke test passed"
