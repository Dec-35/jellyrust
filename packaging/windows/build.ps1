# Build the JellyRust installer for Windows (x64). The app carries its own
# player stack in a `player` folder next to jellyrust.exe (see
# src-tauri/src/platform.rs):
#   mpv.exe, mpv.com, vulkan-1.dll   the mpv project's Windows build
#   libmpv-2.dll                     mpv as a library, for video in the app window
#   portable_config/                 mpv.conf (shared with the Flatpak) + uosc
#   bin/                             yt-dlp, deno and ffmpeg/ffprobe for trailers
# Writes jellyrust-<version>-x86_64-setup.exe at the repository root.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # Invoke-WebRequest is slow with it
Set-Location (Join-Path $PSScriptRoot '../..')
$Root = (Get-Location).Path
$Cache = Join-Path $Root 'packaging/windows/.cache'
$Player = Join-Path $Root 'packaging/windows/player'

# Same versions as packaging/linux/modules/ and packaging/macos/build.sh.
$MPV = '0.42.0'
$UOSC = '5.13.0'
$YTDLP = '2026.11.23'
$DENO = '2.9.8'
$FFMPEG = '9.1'

# Fetch <url> <sha256> <file name in the cache>
function Fetch($Url, $Sha, $Name) {
  $dest = Join-Path $Cache $Name
  if (-not (Test-Path $dest) -or (Get-FileHash -Algorithm SHA256 $dest).Hash -ne $Sha.ToUpper()) {
    Invoke-WebRequest -Uri $Url -OutFile $dest -MaximumRetryCount 3
    $got = (Get-FileHash -Algorithm SHA256 $dest).Hash
    if ($got -ne $Sha.ToUpper()) { throw "$Name`: sha256 $got, expected $Sha" }
  }
  $dest
}

# Unpack <zip> into a fresh temporary folder and return it.
function Unzip($Zip) {
  $dir = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
  Expand-Archive -Path $Zip -DestinationPath $dir
  $dir
}

New-Item -ItemType Directory -Force $Cache | Out-Null
$rel = "https://github.com/mpv-player/mpv/releases/download/v$MPV"
$mpvZip = Fetch "$rel/mpv-v$MPV-x86_64-pc-windows-msvc.zip" `
  8dd69cbab079086765fa5d873c09513b2834b85d146c1301718a757e8c0595ef "mpv-$MPV-msvc.zip"
$libZip = Fetch "$rel/libmpv-v$MPV-x86_64-w64-mingw32-gpl.zip" `
  b99e0d183024ae479d1b36a93fa262c0297dfb025b99715b98da377ffb6c2913 "libmpv-$MPV-gpl.zip"
$uoscZip = Fetch "https://github.com/tomasklaen/uosc/releases/download/$UOSC/uosc.zip" `
  4be9da3289285300fa374496c3f1bfd7bb20ac08e890d25bd5a06b28eebe4882 "uosc-$UOSC.zip"
$ytdlp = Fetch "https://github.com/yt-dlp/yt-dlp/releases/download/$YTDLP/yt-dlp.exe" `
  622ed48023cac1daa52a3bf3a6ac38f03514de214b5f0fa069389fd0f6d17e5c "yt-dlp-$YTDLP.exe"
$denoZip = Fetch "https://github.com/denoland/deno/releases/download/v$DENO/deno-x86_64-pc-windows-msvc.zip" `
  cba84b26e0df5ae7f74fc66b86a95b866872a86292ebd84fa1e959927edd93bf "deno-$DENO.zip"
$ffZip = Fetch "https://github.com/GyanD/codexffmpeg/releases/download/$FFMPEG/ffmpeg-$FFMPEG-essentials_build.zip" `
  b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd "ffmpeg-$FFMPEG.zip"

# The player folder, from scratch.
if (Test-Path $Player) { Remove-Item -Recurse -Force $Player }
$bin = Join-Path $Player 'bin'
$config = Join-Path $Player 'portable_config'
New-Item -ItemType Directory -Force $bin, (Join-Path $config 'script-opts') | Out-Null

$t = Unzip $mpvZip
Copy-Item (Join-Path $t 'mpv.exe'), (Join-Path $t 'mpv.com'), (Join-Path $t 'vulkan-1.dll') $Player
Remove-Item -Recurse -Force $t
$t = Unzip $libZip
Copy-Item (Join-Path $t 'libmpv-2.dll') $Player
Remove-Item -Recurse -Force $t

$t = Unzip $uoscZip
Copy-Item -Recurse (Join-Path $t 'scripts'), (Join-Path $t 'fonts') $config
Remove-Item -Recurse -Force $t
Get-ChildItem (Join-Path $config 'scripts/uosc/bin') | Where-Object Name -ne 'ziggy-windows.exe' | Remove-Item -Force
Copy-Item 'packaging/windows/uosc.conf' (Join-Path $config 'script-opts/uosc.conf')
# Vulkan is the Flatpak's choice; mpv picks Direct3D 11 on Windows.
Get-Content 'packaging/linux/modules/mpv.conf' |
  Where-Object { $_ -notmatch '^gpu-api=' -and $_ -notmatch '^#.*(/app/|\.var/app)' } |
  Set-Content -Encoding utf8 (Join-Path $config 'mpv.conf')

Copy-Item $ytdlp (Join-Path $bin 'yt-dlp.exe')
$t = Unzip $denoZip
Copy-Item (Join-Path $t 'deno.exe') $bin
Remove-Item -Recurse -Force $t
$t = Unzip $ffZip
$ffbin = Get-ChildItem -Recurse -Directory $t | Where-Object Name -eq 'bin' | Select-Object -First 1
Copy-Item (Join-Path $ffbin.FullName 'ffmpeg.exe'), (Join-Path $ffbin.FullName 'ffprobe.exe') $bin
Remove-Item -Recurse -Force $t

# Fail the build if a bundled tool can't run.
& (Join-Path $Player 'mpv.com') "--config-dir=$config" --version; if ($LASTEXITCODE) { throw 'mpv' }
& (Join-Path $bin 'yt-dlp.exe') --version; if ($LASTEXITCODE) { throw 'yt-dlp' }
& (Join-Path $bin 'deno.exe') --version; if ($LASTEXITCODE) { throw 'deno' }
& (Join-Path $bin 'ffmpeg.exe') -hide_banner -version; if ($LASTEXITCODE) { throw 'ffmpeg' }
& (Join-Path $bin 'ffprobe.exe') -hide_banner -version; if ($LASTEXITCODE) { throw 'ffprobe' }

# The installer, with the player folder as a resource next to the app.
Copy-Item -Recurse -Force $Player (Join-Path $Root 'src-tauri/player')
try {
  pnpm tauri build --config packaging/windows/tauri.bundle.json
  if ($LASTEXITCODE) { throw 'tauri build' }
} finally {
  Remove-Item -Recurse -Force (Join-Path $Root 'src-tauri/player')
}

$version = (Get-Content src-tauri/tauri.conf.json | ConvertFrom-Json).version
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'src-tauri/target' }
$setup = Get-ChildItem (Join-Path $target 'release/bundle/nsis') -Filter '*-setup.exe' | Select-Object -First 1
$out = Join-Path $Root "jellyrust-$version-x86_64-setup.exe"
Copy-Item $setup.FullName $out -Force
Write-Host "Built $out"
