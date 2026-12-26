#!/bin/sh
# Builds dist/Bytewatch.app. Optional argument: a Rust target triple.
set -eu
cd "$(dirname "$0")/../.."

target=${1:-$(rustc --print host-tuple)}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
app=dist/Bytewatch.app

cargo build --release --locked --target "$target"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "target/$target/release/bytewatch" "$app/Contents/MacOS/bytewatch"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/AppIcon.iconset"
cargo run --quiet --release --locked --example icon -- "$work/icon.png" 1024
for size in 16 32 128 256 512; do
	sips -z $size $size "$work/icon.png" --out "$work/AppIcon.iconset/icon_${size}x${size}.png" > /dev/null
	double=$((size * 2))
	sips -z $double $double "$work/icon.png" --out "$work/AppIcon.iconset/icon_${size}x${size}@2x.png" > /dev/null
done
iconutil --convert icns --output "$app/Contents/Resources/AppIcon.icns" "$work/AppIcon.iconset"

# Ad-hoc signature: enough to run locally, not a Developer ID.
codesign --force --sign - "$app"
echo "Built $app ($version, $target)"
