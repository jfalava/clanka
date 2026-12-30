#!/bin/sh
# Makes <out>/Clanka.app from <bin>/clanka-app and <bin>/clanka (a release
# build), signed ad hoc: there is no Apple Developer ID to sign it with. The app
# runs the clanka beside it, so they always speak one protocol.
#
#   crates/app/bundle.sh target/release <out>
#
# Releases after 0.16.4 don't have the bundle; `hermes/install.sh --source`
# installs it into ~/Applications.
set -eu
bin=$1
app=$2/Clanka.app
version=$("$bin/clanka" --version | cut -d ' ' -f 2)
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin/clanka-app" "$bin/clanka" "$app/Contents/MacOS/"
# macOS registers these for the app alone (ATSApplicationFontsPath below). The Blood app asks for
# them by family; the Rust one has its own inside.
cp -R "$(dirname "$0")/../../app/fonts" "$app/Contents/Resources/Fonts"
cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key>
	<string>Clanka</string>
	<key>CFBundleDisplayName</key>
	<string>Clanka</string>
	<key>CFBundleIdentifier</key>
	<string>dev.jfa.clanka</string>
	<key>CFBundleExecutable</key>
	<string>clanka-app</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$version</string>
	<key>CFBundleVersion</key>
	<string>$version</string>
	<key>LSMinimumSystemVersion</key>
	<string>15.0</string>
	<key>ATSApplicationFontsPath</key>
	<string>Fonts</string>
	<key>NSHighResolutionCapable</key>
	<true/>
</dict>
</plist>
EOF
# The nested binary first: signing the bundle seals what is in it.
codesign --force --sign - "$app/Contents/MacOS/clanka"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app (clanka $version)"
