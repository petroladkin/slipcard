#!/bin/sh
# Builds the .deb on Ubuntu 24.04: build-deb.sh OUTPUT_FOLDER
# Ubuntu 24.04 has no gtk4-layer-shell, so the binary carries it, linked
# statically. LAYER_SHELL names the folder that a static build of the library
# was installed into (docs/development.md); one under /usr would silently be
# linked as a shared library. Needs dpkg-dev, fakeroot and python3 as well.
set -eu
umask 022
out=$(mkdir -p "${1:?the output folder is missing}" && cd "$1" && pwd)
prefix=${LAYER_SHELL:-/opt/gtk4-layer-shell}
cd "$(dirname "$0")/.."
version=$(packaging/version.sh)
# Named here, so that no setting of cargo leaves an old binary to be packed.
target=${CARGO_TARGET_DIR:-target}
pc=$(find "$prefix" -name gtk4-layer-shell-0.pc | head -n 1)
[ -n "$pc" ] || { echo "build-deb.sh: no gtk4-layer-shell in $prefix" >&2; exit 1; }
PKG_CONFIG_PATH=$(dirname "$pc") SYSTEM_DEPS_GTK4_LAYER_SHELL_0_LINK=static \
  "${CARGO:-cargo}" build --release --locked --target-dir "$target" --target x86_64-unknown-linux-gnu
binary=$target/x86_64-unknown-linux-gnu/release/slipcard
if readelf -d "$binary" | grep -q 'NEEDED.*layer-shell'; then
  echo "build-deb.sh: gtk4-layer-shell was not linked statically" >&2
  exit 1
fi
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
chmod 755 "$work"
root=$work/debian/slipcard; doc=$root/usr/share/doc/slipcard
mkdir -p "$root/DEBIAN" "$root/usr/bin" "$doc"
strip --strip-unneeded -o "$root/usr/bin/slipcard" "$binary"
chmod 755 "$root/usr/bin/slipcard"
install -Dm644 packaging/slipcard.desktop "$root/usr/share/applications/io.github.petroladkin.Slipcard.desktop"
{
  cat ../NOTICE
  printf '\nThe Apache License 2.0 is in /usr/share/common-licenses/Apache-2.0.\n'
  printf 'The licences of the third-party code in the program are in THIRD-PARTY.gz.\n'
} > "$doc/copyright"
# A failure in here has to stop the build, so no pipe.
{
  printf 'Slipcard contains gtk4-layer-shell:\n\n'
  cat "$prefix/LICENSE"
  printf '\n'
  packaging/licences.py
} > "$work/THIRD-PARTY"
gzip -9nc "$work/THIRD-PARTY" > "$doc/THIRD-PARTY.gz"
printf 'slipcard (%s) unstable; urgency=medium\n\n  * See https://github.com/petroladkin/slipcard/blob/main/CHANGELOG.md\n\n -- Petro Ladkin <noreply@github.com>  %s\n' \
  "$version" "$(git log -1 --format=%cD)" | gzip -9n > "$doc/changelog.gz"
chmod 644 "$doc"/*
printf 'Source: slipcard\n\nPackage: slipcard\nArchitecture: amd64\n' > "$work/debian/control"
(cd "$work" && dpkg-shlibdeps -O debian/slipcard/usr/bin/slipcard) > "$work/depends"
depends=$(sed -n 's/^shlibs:Depends=//p' "$work/depends")
[ -n "$depends" ] || { echo "build-deb.sh: no dependencies found" >&2; exit 1; }
cat > "$root/DEBIAN/control" <<EOF
Package: slipcard
Version: $version
Architecture: amd64
Section: education
Priority: optional
Maintainer: Petro Ladkin <noreply@github.com>
Homepage: https://github.com/petroladkin/slipcard
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $depends
Description: Anki vocabulary cards in a timed popup
 A tray icon, and every few minutes an Anki card in the middle of the screen,
 on top of everything and without taking the keyboard. The schedule and the
 sync stay in Anki, reached through AnkiConnect.
EOF
fakeroot dpkg-deb --build "$root" "$out/slipcard_${version}_amd64.deb"
