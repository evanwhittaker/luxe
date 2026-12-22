#!/usr/bin/env bash
# acp-registry-entry — writes luxe's ACP Registry entry, `luxe/agent.json` and `luxe/icon.svg`, from
# a published release.
#
# Usage: scripts/acp-registry-entry.sh <version> [out-dir]   e.g. scripts/acp-registry-entry.sh 0.2.0 /tmp/reg
#
# The ACP Registry (github.com/agentclientprotocol/registry) is where editors such as Zed and the
# JetBrains IDEs install agents from. Its CI loads every archive URL, so this reads a release that
# already exists and pins each archive to the release's own `.sha256` file. Copy the `luxe/` folder
# into a fork of the registry and open a pull request; after that the registry follows new GitHub
# releases by itself. The icon comes from the mark's art, never a hand-drawn copy.
set -euo pipefail

version="${1:?usage: acp-registry-entry.sh <version> [out-dir]}"
out="${2:-.}/luxe"
release="https://github.com/evanwhittaker/luxe/releases/download/v${version}"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# One platform's entry: the registry's platform name, dist's target and archive, and the binary's
# path inside it. dist puts a Unix binary in a folder named for the target, and Windows' at the top
platform() {
	local name="$1" target="$2" ext="$3" cmd="$4" archive sum
	archive="${release}/luxe-cli-${target}.${ext}"
	sum="$(curl -fsSL "${archive}.sha256" | cut -d' ' -f1)"
	printf '      "%s": {\n        "archive": "%s",\n        "sha256": "%s",\n        "cmd": "%s",\n        "args": ["--acp"]\n      }' \
		"${name}" "${archive}" "${sum}" "${cmd}"
}

unix() { platform "$1" "$2" tar.gz "./luxe-cli-$2/luxe"; }

mkdir -p "${out}"
cat >"${out}/agent.json" <<JSON
{
  "id": "luxe",
  "name": "luxe",
  "version": "${version}",
  "description": "A coding agent for any model, with guided diff review and LSP and DAP code intelligence",
  "repository": "https://github.com/evanwhittaker/luxe",
  "website": "https://luxe.dev",
  "authors": ["Evan Whittaker <contact@luxe.dev>"],
  "license": "MIT OR Apache-2.0",
  "license_url": "https://github.com/evanwhittaker/luxe/blob/main/LICENSE-MIT",
  "distribution": {
    "binary": {
$(unix darwin-aarch64 aarch64-apple-darwin),
$(unix darwin-x86_64 x86_64-apple-darwin),
$(unix linux-aarch64 aarch64-unknown-linux-gnu),
$(unix linux-x86_64 x86_64-unknown-linux-gnu),
$(platform windows-x86_64 x86_64-pc-windows-msvc zip ./luxe.exe)
    }
  }
}
JSON
(cd "${repo_root}" && cargo run --quiet -p luxe-tui --example wordmark_svg -- icon) >"${out}/icon.svg"
echo "wrote ${out}/agent.json and icon.svg for luxe ${version}"
