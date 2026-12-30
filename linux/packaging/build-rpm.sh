#!/bin/sh
# Builds the .rpm for this Fedora: build-rpm.sh OUTPUT_FOLDER
# Needs the build dependencies of docs/development.md, rpm-build and python3.
set -eu
umask 022
out=$(mkdir -p "${1:?the output folder is missing}" && cd "$1" && pwd)
cd "$(dirname "$0")/.."
version=$(packaging/version.sh)
# Named here, so that no setting of cargo leaves an old binary to be packed.
target=${CARGO_TARGET_DIR:-target}
"${CARGO:-cargo}" build --release --locked --target-dir "$target" --target x86_64-unknown-linux-gnu
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
mkdir "$work/stage"
strip --strip-unneeded -o "$work/stage/slipcard" "$target/x86_64-unknown-linux-gnu/release/slipcard"
packaging/licences.py > "$work/stage/THIRD-PARTY"
cp packaging/slipcard.desktop ../LICENSE ../NOTICE "$work/stage/"
rpmbuild -bb --quiet --define "_topdir $work/rpm" --define "package_version $version" \
  --define "stage $work/stage" packaging/slipcard.spec
cp "$work"/rpm/RPMS/x86_64/slipcard-*.rpm "$out/"
ls "$out"/slipcard-"$version"-*.rpm
