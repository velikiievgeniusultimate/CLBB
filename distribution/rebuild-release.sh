#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the public payload using only its corresponding source and host build dependencies.
set -euo pipefail
archive=$(realpath -- "${1:?expected corresponding source archive}")
output=$(realpath -- "${2:?expected existing output directory}")
scratch=$(mktemp -d -- "$output/../.clbb-clean-build-XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
mkdir -p "$scratch/source" "$scratch/output"
tar -xzf "$archive" -C "$scratch/source" --no-same-owner
test -s "$scratch/source/SOURCE_REVISION"
test -s "$scratch/source/SOURCE_RELEASE"
bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp \
    --dir /tmp/clbb-build --bind "$scratch" /tmp/clbb-build --chdir /tmp/clbb-build/source \
    --unsetenv CLBB_ROOT --unsetenv CLBB_STATE_ROOT --unsetenv LD_PRELOAD --unsetenv LD_LIBRARY_PATH \
    --setenv XDG_CACHE_HOME /tmp/clbb-build/cache --setenv CARGO_HOME /tmp/clbb-build/cargo \
    --setenv TMPDIR /tmp --setenv TZ UTC --setenv LC_ALL C.UTF-8 \
    --setenv SOURCE_DATE_EPOCH 946684800 \
    /bin/bash -euc '
        bash distribution/build-from-source.sh
        python3 distribution/package-release.py --output /tmp/clbb-build/output
    '
for file in "$scratch/output/"*; do
    dest="$output/${file##*/}"
    if [[ -e "$dest" ]]; then echo "Release asset already exists: $dest" >&2; exit 1; fi
done
mv -- "$scratch/output/"* "$output/"
