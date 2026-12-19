#!/bin/sh
# Installs Ruvi on Linux or macOS from its GitHub releases (decision 0030).
#
#   curl -fsSL https://github.com/Rue0612/ruvi/releases/latest/download/install.sh | sh
#   sh install.sh [--version vX.Y.Z] [--dir DIR] [--uninstall]
#
# Downloads the executable for this platform, checks its SHA-256 against the
# release's SHA256SUMS, and installs it to ~/.local/bin without sudo.
# Re-running updates. It never edits PATH or shell startup files and never
# writes config.toml (Ruvi writes its shipped config on first start).
# See `:help install`.

set -eu

REPO_URL="https://github.com/Rue0612/ruvi"
EXE_NAME="ruvi"
ASSET_PREFIX="ruvi-"
ASSET_SUFFIX=".gz"
CHECKSUMS_FILE="SHA256SUMS"
DEFAULT_INSTALL_DIR="${HOME}/.local/bin"
EXE_MODE="0755"
# Tests only: a local file:// URL holding the assets, used in place of the
# GitHub release. Anything but file:// is refused, so it cannot point the
# script at another server.
BASE_URL_OVERRIDE="${RUVI_INSTALL_BASE_URL:-}"
LOCAL_URL_PREFIX="file://"

version=""
install_dir="${DEFAULT_INSTALL_DIR}"
uninstall=false
work_dir=""

say() { printf '%s\n' "$*"; }
fail() {
	printf 'ruvi install: %s\n' "$*" >&2
	exit 1
}

usage() {
	cat <<EOF
Usage: install.sh [--version vX.Y.Z] [--dir DIR] [--uninstall]

  --version vX.Y.Z  Install this release (default: the latest)
  --dir DIR         Install directory (default: ${DEFAULT_INSTALL_DIR})
  --uninstall       Remove the ruvi executable from DIR; keep config and data
  --help            Show this help
EOF
}

parse_args() {
	while [ "$#" -gt 0 ]; do
		case "$1" in
		--version)
			[ "$#" -ge 2 ] || fail "--version needs a value such as v0.1.0"
			version="$2"
			shift 2
			;;
		--dir)
			[ "$#" -ge 2 ] || fail "--dir needs a directory"
			install_dir="$2"
			shift 2
			;;
		--uninstall)
			uninstall=true
			shift
			;;
		--help | -h)
			usage
			exit 0
			;;
		*) fail "unknown option: $1 (see --help)" ;;
		esac
	done
	case "${version}" in
	"" | v[0-9]*) ;;
	*) fail "--version must look like v0.1.0, got: ${version}" ;;
	esac
}

# Prints the platform part of the asset name, e.g. x86_64-linux.
detect_platform() {
	case "$(uname -s)" in
	Linux) os="linux" ;;
	Darwin) os="macos" ;;
	MINGW* | MSYS* | CYGWIN*) fail "on Windows, use install.ps1 (see :help install)" ;;
	*) fail "unsupported operating system: $(uname -s)" ;;
	esac
	case "$(uname -m)" in
	x86_64 | amd64) arch="x86_64" ;;
	aarch64 | arm64) arch="aarch64" ;;
	*) fail "unsupported CPU: $(uname -m)" ;;
	esac
	# A shell under Rosetta reports x86_64 on Apple silicon.
	if [ "${os}" = "macos" ] && [ "${arch}" = "x86_64" ] &&
		[ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = "1" ]; then
		arch="aarch64"
	fi
	say "${arch}-${os}"
}

base_url() {
	if [ -n "${BASE_URL_OVERRIDE}" ]; then
		case "${BASE_URL_OVERRIDE}" in
		"${LOCAL_URL_PREFIX}"/*) say "${BASE_URL_OVERRIDE}" ;;
		*) fail "RUVI_INSTALL_BASE_URL must be a local ${LOCAL_URL_PREFIX} URL" ;;
		esac
	elif [ -z "${version}" ]; then
		say "${REPO_URL}/releases/latest/download"
	else
		say "${REPO_URL}/releases/download/${version}"
	fi
}

# download URL FILE
download() {
	if command -v curl >/dev/null 2>&1; then
		if [ -n "${BASE_URL_OVERRIDE}" ]; then
			curl -fsSL --proto '=file' -o "$2" "$1"
		else
			curl -fsSL --proto '=https' --tlsv1.2 -o "$2" "$1"
		fi
	elif [ -n "${BASE_URL_OVERRIDE}" ]; then
		fail "the local test override needs curl"
	elif command -v wget >/dev/null 2>&1; then
		wget -q --https-only -O "$2" "$1"
	else
		fail "needs curl or wget"
	fi
}

# sha256_of FILE
sha256_of() {
	if command -v sha256sum >/dev/null 2>&1; then
		sha256sum "$1" | cut -d ' ' -f 1
	elif command -v shasum >/dev/null 2>&1; then
		shasum -a 256 "$1" | cut -d ' ' -f 1
	else
		fail "needs sha256sum or shasum"
	fi
}

# verify_checksum ASSET_FILE ASSET_NAME SUMS_FILE
verify_checksum() {
	expected="$(awk -v name="$2" '$2 == name || $2 == "*" name { print $1 }' "$3")"
	[ -n "${expected}" ] || fail "${CHECKSUMS_FILE} has no line for $2"
	actual="$(sha256_of "$1")"
	[ "${expected}" = "${actual}" ] ||
		fail "SHA-256 mismatch for $2 (expected ${expected}, got ${actual}); nothing was installed"
	say "Checked SHA-256 of $2"
}

cleanup() {
	if [ -n "${work_dir}" ]; then
		rm -rf "${work_dir}"
	fi
}

# Prints how to put the install directory on PATH, for the user's shell.
path_hint() {
	case ":${PATH}:" in
	*":${install_dir}:"*) return ;;
	esac
	say ""
	say "${install_dir} is not on your PATH. To add it:"
	case "$(basename "${SHELL:-sh}")" in
	fish) say "  fish_add_path ${install_dir}" ;;
	zsh) say "  echo 'export PATH=\"${install_dir}:\$PATH\"' >> ~/.zshrc" ;;
	bash) say "  echo 'export PATH=\"${install_dir}:\$PATH\"' >> ~/.bashrc" ;;
	*) say "  export PATH=\"${install_dir}:\$PATH\"  (in your shell's startup file)" ;;
	esac
}

do_uninstall() {
	target="${install_dir}/${EXE_NAME}"
	if [ -e "${target}" ]; then
		rm -f "${target}"
		say "Removed ${target}"
	else
		say "No ${EXE_NAME} in ${install_dir}"
	fi
	say "Kept your config in ${XDG_CONFIG_HOME:-${HOME}/.config}/ruvi"
	say "Kept your data in ${XDG_DATA_HOME:-${HOME}/.local/share}/ruvi"
}

do_install() {
	platform="$(detect_platform)"
	asset="${ASSET_PREFIX}${platform}${ASSET_SUFFIX}"
	base="$(base_url)"
	work_dir="$(mktemp -d)"
	trap cleanup EXIT
	trap 'exit 1' INT TERM

	say "Downloading ${asset} (${version:-latest})"
	download "${base}/${asset}" "${work_dir}/${asset}"
	download "${base}/${CHECKSUMS_FILE}" "${work_dir}/${CHECKSUMS_FILE}"
	verify_checksum "${work_dir}/${asset}" "${asset}" "${work_dir}/${CHECKSUMS_FILE}"

	mkdir -p "${install_dir}"
	target="${install_dir}/${EXE_NAME}"
	# Unpack next to the target, then rename: an update never leaves a
	# half-written executable, even while an old ruvi is running.
	staged="${install_dir}/.${EXE_NAME}.new.$$"
	gzip -dc "${work_dir}/${asset}" >"${staged}" || {
		rm -f "${staged}"
		fail "cannot unpack ${asset}"
	}
	chmod "${EXE_MODE}" "${staged}"
	mv -f "${staged}" "${target}"
	say "Installed ${target}"

	if ! installed="$("${target}" --version 2>&1)"; then
		say "${installed}" >&2
		fail "${target} was installed but does not run (Linux needs glibc 2.35 or newer)"
	fi
	say "${installed}"
	path_hint
}

main() {
	parse_args "$@"
	if [ "${uninstall}" = true ]; then
		do_uninstall
	else
		do_install
	fi
}

main "$@"
