#!/bin/sh
# Fetch only the pinned public baseline. The checksum is reviewed with the importer.
set -eu

archive=pear-plugin-marketplace-2.2.0.zip
digest=1675ddfb5a853b14b1338b99d22ad28828255b395fbd825103febe9c0ecf7409
dir=${1:-target/fixtures}
mkdir -p "$dir"
cd "$dir"
verify() {
    if command -v sha256sum >/dev/null; then
        printf '%s  %s\n' "$digest" "$1" | sha256sum -c - >&2
    else
        printf '%s  %s\n' "$digest" "$1" | shasum -a 256 -c - >&2
    fi
}
if [ ! -e "$archive" ]; then
    tmp=$(mktemp "$archive.XXXXXXXX")
    trap 'rm -f "$tmp"' EXIT
    curl --fail --silent --show-error --location --retry 2 --max-time 120 \
        --proto '=https' --proto-redir '=https' \
        "https://github.com/DavidHSiang/pear-admin-laravel/releases/download/v2.2.0/$archive" -o "$tmp"
    verify "$tmp"
    mv "$tmp" "$archive"
fi
verify "$archive"
printf '%s/%s\n' "$(pwd -P)" "$archive"
