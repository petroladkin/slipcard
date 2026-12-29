#!/bin/sh
# Builds the .rpm for this Fedora: build-rpm.sh OUTPUT_FOLDER
# Needs the build dependencies of docs/development.md, rpm-build and python3.
set -eu
out=$(mkdir -p "${1:?the output folder is missing}" && cd "$1" && pwd)
cd "$(dirname "$0")/.."
version=$(packaging/version.sh)
"${CARGO:-cargo}" build --release --locked
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
mkdir "$work/stage"
strip --strip-unneeded -o "$work/stage/slipcard" "${CARGO_TARGET_DIR:-target}/release/slipcard"
packaging/licences.py > "$work/stage/THIRD-PARTY"
cp packaging/slipcard.desktop ../LICENSE ../NOTICE "$work/stage/"
rpmbuild -bb --quiet --define "_topdir $work/rpm" --define "package_version $version" \
  --define "stage $work/stage" packaging/slipcard.spec
cp "$work"/rpm/RPMS/x86_64/slipcard-*.rpm "$out/"
ls "$out"/slipcard-"$version"-*.rpm
