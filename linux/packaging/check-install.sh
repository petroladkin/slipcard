#!/bin/sh
# Installs a package into a clean system, runs `slipcard --check` under a
# headless Sway and removes the package:
#   THROWAWAY_SYSTEM=yes check-install.sh FILE
# Changes the system it runs in, so only as root in a throwaway container
# (fedora:45, ubuntu:24.04). scripts/test-sway/test_popup.py checks the popup.
set -eu
file=$(realpath "$1")
[ "${THROWAWAY_SYSTEM:-}" = yes ] || { echo "check-install.sh: set THROWAWAY_SYSTEM=yes in a container that may be spoilt" >&2; exit 1; }
paths="/usr/bin/slipcard /usr/share/applications/io.github.petroladkin.Slipcard.desktop"
case $file in
  *.rpm) dnf -y -q install "$file" >/dev/null 2>&1; docs=/usr/share/licenses/slipcard ;;
  *.deb)
    export DEBIAN_FRONTEND=noninteractive
    # A minimal image leaves /usr/share/doc out.
    rm -f /etc/dpkg/dpkg.cfg.d/excludes
    apt-get update -qq; apt-get install -y -qq --no-install-recommends "$file" >/dev/null
    docs=/usr/share/doc/slipcard ;;
  *) echo "check-install.sh: neither .rpm nor .deb: $file" >&2; exit 1 ;;
esac
for path in $paths $docs; do [ -e "$path" ] || { echo "FAIL: $path is missing"; exit 1; }; done
[ -n "$(find "$docs" -name 'THIRD-PARTY*' -size +50k -o -name 'THIRD-PARTY*.gz' -size +10k)" ] || { echo "FAIL: no third-party licences"; exit 1; }
if ldd /usr/bin/slipcard | grep 'not found'; then echo "FAIL: missing libraries"; exit 1; fi
echo "ok   installed"
case $file in
  *.rpm) dnf -y -q install sway >/dev/null 2>&1 ;;
  *.deb) apt-get install -y -qq --no-install-recommends sway >/dev/null ;;
esac
XDG_RUNTIME_DIR=$(mktemp -d); export XDG_RUNTIME_DIR
# A copy, because Fedora's sway has a file capability that containers refuse.
cp "$(command -v sway)" /tmp/sway
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 /tmp/sway -c /dev/null >/tmp/sway.log 2>&1 &
sway=$!
n=0
until socket=$(find "$XDG_RUNTIME_DIR" -name 'wayland-?' | grep .); do
  n=$((n + 1)); [ $n -lt 30 ] || { cat /tmp/sway.log; echo "FAIL: no Sway"; exit 1; }
  sleep 0.5
done
WAYLAND_DISPLAY=$(basename "$socket") slipcard --check | tee /tmp/check.log
kill $sway
grep -q 'layer shell supported by the compositor: true' /tmp/check.log || { echo "FAIL: the app does not start with layer shell"; exit 1; }
echo "ok   starts, layer shell works"
case $file in
  *.rpm) dnf -y -q remove slipcard >/dev/null 2>&1 ;;
  *.deb) apt-get purge -y -qq slipcard >/dev/null ;;
esac
for path in $paths $docs; do [ ! -e "$path" ] || { echo "FAIL: $path is left"; exit 1; }; done
echo "ok   removed without a trace"
