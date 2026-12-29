#!/bin/sh
# Prints the version of a package built from this checkout: that of the tag on
# this commit (v0.1.0 gives 0.1.0), or the last tag and the number of commits
# since (0.1.0+12.gabc1234). dpkg and rpm sort the second above the release and
# above every earlier build. Needs the whole history: no shallow clone.
set -eu
cd "$(dirname "$0")"
if [ "$(git rev-parse --is-shallow-repository)" = true ]; then
  echo "version.sh: a shallow clone has no usable commit count" >&2
  exit 1
fi
if long=$(git describe --tags --long --abbrev=7 --match 'v[0-9]*' 2>/dev/null); then
  sha=${long##*-g}; rest=${long%-g*}; count=${rest##*-}; tag=${rest%-*}; tag=${tag#v}
else
  sha=$(git rev-parse --short=7 HEAD); count=$(git rev-list --count HEAD); tag=0.0.0
fi
case $tag in *[!0-9.]*) echo "version.sh: not a version: $tag" >&2; exit 1 ;; esac
if [ "$count" = 0 ]; then echo "$tag"; else echo "$tag+$count.g$sha"; fi
