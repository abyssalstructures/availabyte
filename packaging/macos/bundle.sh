#!/bin/sh
set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_dir=$(CDPATH='' cd -- "$script_dir/../.." && pwd)
profile=${1:-debug}
case "$profile" in
    debug|release) ;;
    *) echo "Usage: $0 [debug|release]" >&2; exit 1 ;;
esac
build_dir="$repo_dir/target/$profile"
binary="$build_dir/availabyte-app"
icon_source="$repo_dir/crates/availabyte-app/assets/icon.png"
bundle="$build_dir/Availabyte.app"
contents="$bundle/Contents"

if [ ! -x "$binary" ]; then
    echo "Missing $binary. Run cargo build --workspace for the $profile profile first." >&2
    exit 1
fi

work_dir=$(mktemp -d "${TMPDIR:-/tmp}/availabyte-icons.XXXXXX")
trap 'rm -rf "$work_dir"' EXIT
iconset="$work_dir/AppIcon.iconset"
mkdir "$iconset"

for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$icon_source" \
        --out "$iconset/icon_${size}x${size}.png" >/dev/null
    retina_size=$((size * 2))
    sips -z "$retina_size" "$retina_size" "$icon_source" \
        --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns -o "$work_dir/AppIcon.icns" "$iconset"

mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 755 "$binary" "$contents/MacOS/availabyte-app"
install -m 644 "$script_dir/Info.plist" "$contents/Info.plist"
install -m 644 "$work_dir/AppIcon.icns" "$contents/Resources/AppIcon.icns"
codesign --force --sign - "$bundle"

printf 'Created %s\n' "$bundle"
