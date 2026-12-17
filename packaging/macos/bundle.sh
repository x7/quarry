#!/bin/sh
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
app=$root/dist/Quarry.app

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$@" "$app/Contents/MacOS/"
cp "$root/packaging/macos/Info.plist" "$app/Contents/Info.plist"

for bin in "$app/Contents/MacOS/"*; do
    codesign --force --sign - "$bin"
done

codesign --force --sign - "$app"
