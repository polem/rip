#!/bin/sh
# Builds the app for a connected iPhone and installs it: `./ios/deploy.sh [device id]`, the first paired iPhone by default.
set -eu
cd "$(dirname "$0")"
device=${1:-$(xcrun devicectl list devices --hide-default-columns --columns Identifier --filter "Platform == 'iOS' AND Reality == 'physical'" 2>/dev/null | awk 'NR>2 {print $1; exit}')}
xcodegen -q
xcodebuild -project Rip.xcodeproj -scheme Rip -configuration Release -destination "id=$device" \
    -derivedDataPath build -allowProvisioningUpdates -quiet build
xcrun devicectl device install app --device "$device" build/Build/Products/Release-iphoneos/Rip.app
