#!/bin/sh
# Prints the version of a package built from this checkout: that of the
# release tag on this commit (v0.1.0 gives 0.1.0), or the newest release tag of
# the repository and the number of commits it does not have (0.1.0+12.gabc1234).
# dpkg and rpm sort the second above the release and above every earlier build
# of the branch. The tag may be on another branch: releases are tagged on main,
# and dev does not contain that commit. Changes that are not committed add
# ".dirty". Needs the whole history and the tags: no shallow clone.
set -eu
cd "$(dirname "$0")"
if [ "$(git rev-parse --is-shallow-repository)" = true ]; then
  echo "version.sh: a shallow clone has no usable commit count" >&2
  exit 1
fi
# v1.2.3 and the like; not pre-releases such as v1.2.3-rc1.
releases() { git tag --sort=-v:refname "$@" | grep -E '^v[0-9]+(\.[0-9]+)+$' | head -n 1; }
dirty=
[ -z "$(git status --porcelain --untracked-files=no)" ] || dirty=dirty
here=$(releases --points-at HEAD || true)
if [ -n "$here" ]; then
  echo "${here#v}${dirty:++$dirty}"
  exit 0
fi
newest=$(releases || true)
count=$(git rev-list --count HEAD ${newest:+"^$newest"})
newest=${newest:-v0.0.0}
echo "${newest#v}+$count.g$(git rev-parse --short=7 HEAD)${dirty:+.$dirty}"
