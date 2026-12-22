#!/usr/bin/env bash
# Regenerate the Zed theme extension's theme file from luxe's own theme.
#
# `editors/zed/themes/luxe.json` is not authored by hand: `luxe-core`'s theme JSON is the source
# and `crates/luxe-tui/examples/zed_theme.rs` writes Zed's copy from it, the way the site's CSS is
# written. Run this after anything that changes the theme or how it maps, and commit the result.
# CI runs it with `--check`, which regenerates to a temp file and fails if the committed one
# differs, or if the extension's version has fallen behind the workspace's.
#
# Usage:
#   scripts/zed-theme.sh [--check]

set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
theme="${repo_root}/editors/zed/themes/luxe.json"
manifest="${repo_root}/editors/zed/extension.toml"
check=false

case "${1:-}" in
"") ;;
--check) check=true ;;
-h | --help)
	sed -n '2,12p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
	exit 0
	;;
*)
	echo "unknown argument: $1" >&2
	exit 2
	;;
esac

generate() { cargo run --quiet --release -p luxe-tui --example zed_theme; }

if ! $check; then
	generate >"${theme}"
	echo "wrote ${theme#"${repo_root}/"}"
	exit 0
fi

scratch="$(mktemp)"
trap 'rm -f "${scratch}"' EXIT
generate >"${scratch}"
if ! diff -u "${theme}" "${scratch}"; then
	echo "editors/zed/themes/luxe.json is stale: run scripts/zed-theme.sh and commit the result" >&2
	exit 1
fi

# The manifest repeats the workspace version, and a release that bumps one must bump both.
workspace="$(sed -n 's/^version = "\(.*\)"/\1/p' "${repo_root}/Cargo.toml" | head -1)"
extension="$(sed -n 's/^version = "\(.*\)"/\1/p' "${manifest}" | head -1)"
if [[ "${workspace}" != "${extension}" ]]; then
	echo "editors/zed/extension.toml is at ${extension}, the workspace at ${workspace}" >&2
	exit 1
fi
echo "zed theme is up to date"
