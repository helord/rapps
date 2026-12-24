#!/bin/bash
# Makes dist/rapps.app (rapps + adb + a small Java runtime + licenses) and dist/rapps-<version>-macos-<cpu>.zip,
# for the kind of Mac it runs on. Needs Rust, a JDK (JAVA_HOME, or one macOS or Homebrew knows; the one in Android Studio cannot do it) and
# Android platform-tools (ANDROID_HOME, the default SDK folder, or PATH).
# --no-java leaves Java out: merging, decompiling and compiling then need Java installed on the Mac.
set -euo pipefail
cd "$(dirname "$0")"

java=1
[ "${1:-}" = "--no-java" ] && java=0

if [ $java = 1 ]; then
    jlink=
    for d in "${JAVA_HOME:-}" "$(/usr/libexec/java_home 2>/dev/null || true)" /opt/homebrew/opt/openjdk /usr/local/opt/openjdk; do
        if [ -n "$d" ] && [ -x "$d/bin/jlink" ]; then jlink="$d/bin/jlink"; break; fi
    done
    [ -n "$jlink" ] || { echo 'JDK not found (brew install openjdk), or use --no-java' >&2; exit 1; }
fi

tools=
onpath="$(command -v adb || true)"
[ -n "$onpath" ] && onpath="$(dirname "$(realpath "$onpath")")"
for d in "${ANDROID_HOME:+$ANDROID_HOME/platform-tools}" "$HOME/Library/Android/sdk/platform-tools" "$onpath"; do
    if [ -n "$d" ] && [ -x "$d/adb" ] && [ -f "$d/NOTICE.txt" ]; then tools="$d"; break; fi
done
[ -n "$tools" ] || { echo 'Android platform-tools not found' >&2; exit 1; }

export MACOSX_DEPLOYMENT_TARGET=11.0
cargo build --release

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
app=target/package/rapps.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/platform-tools" "$app/Contents/Resources/licenses"
cp target/release/rapps "$app/Contents/MacOS/"
cp assets/rapps.icns "$app/Contents/Resources/"
cp "$tools/adb" "$tools/NOTICE.txt" "$app/Contents/Resources/platform-tools/"
cp assets/*-LICENSE.txt "$app/Contents/Resources/licenses/"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>rapps</string>
    <key>CFBundleDisplayName</key><string>rapps</string>
    <key>CFBundleIdentifier</key><string>io.github.helord.rapps</string>
    <key>CFBundleExecutable</key><string>rapps</string>
    <key>CFBundleIconFile</key><string>rapps</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleDevelopmentRegion</key><string>ko</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

if [ $java = 1 ]; then
    # The modules APKEditor uses (jdeps --print-module-deps)
    "$jlink" --add-modules java.base,java.desktop --strip-debug --no-header-files --no-man-pages --compress zip-9 --output "$app/Contents/Resources/jre"
fi

# Without a developer certificate: enough to run here, but other Macs ask before the first start
codesign --force --sign - "$app"
codesign --verify --strict "$app"

mkdir -p dist
zip="dist/rapps-$version-macos-$(uname -m).zip"
rm -rf dist/rapps.app "$zip"
cp -R "$app" dist/
ditto -c -k --keepParent "$app" "$zip"
echo "Done: $zip"
