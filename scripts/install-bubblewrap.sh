#!/bin/sh
# Builds the official bubblewrap release for the tests in CI. Not for users:
# they get bubblewrap from their system (`:help plugin-service-sandboxes`).
#
# A service's sandboxes need 0.12 or newer (decision 0068), and Ubuntu 24.04
# has an older one. bubblewrap publishes no programs, only its source. Once
# Ubuntu's own package makes the tests pass, install that one instead and
# delete this file.
#
# Needs a C compiler, meson, pkg-config and libcap's headers.
#
# Usage: ./scripts/install-bubblewrap.sh PREFIX

set -eu

version="0.13.1"
sha256="0e85c8702248b8dd64144f594147553650cdd0e4c951690345faace79c217c4d"

prefix="${1:?usage: install-bubblewrap.sh PREFIX}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

archive="$work/bubblewrap.tar.xz"
curl -fsSL --retry 3 -o "$archive" \
  "https://github.com/containers/bubblewrap/releases/download/v${version}/bubblewrap-${version}.tar.xz"
echo "${sha256}  ${archive}" | sha256sum --check --strict

mkdir "$work/source"
tar -xJf "$archive" -C "$work/source" --strip-components=1
meson setup "$work/build" "$work/source" --prefix "$prefix" --buildtype release \
  -Dman=disabled -Dtests=false -Dselinux=disabled \
  -Dbash_completion=disabled -Dzsh_completion=disabled
meson install -C "$work/build"

# With the rights of root it would be a way to get them.
if [ -u "$prefix/bin/bwrap" ] || [ -g "$prefix/bin/bwrap" ]; then
  echo "error: $prefix/bin/bwrap is setuid" >&2
  exit 1
fi
"$prefix/bin/bwrap" --version
