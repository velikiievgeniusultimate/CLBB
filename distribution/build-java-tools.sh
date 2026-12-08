#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
set -euo pipefail
directory=${1:?expected destination for Java build tools}
mkdir -p "$directory"
pending=$(mktemp "$directory/.jar-XXXXXXXX")
trap 'rm -f -- "$pending"' EXIT

install_jar() {
    local name=$1 artifact=$2 digest=$3 target="$directory/$1.jar"
    if [[ -f $target ]] && [[ $(sha256sum < "$target") == "$digest  -" ]]; then
        return
    fi
    curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
        --retry 3 "https://repo.maven.apache.org/maven2/$artifact" --output "$pending"
    [[ $(sha256sum < "$pending") == "$digest  -" ]] || { echo "Checksum mismatch for $name" >&2; return 1; }
    chmod 0644 "$pending"
    mv -fT -- "$pending" "$target"
    pending=$(mktemp "$directory/.jar-XXXXXXXX")
}

install_jar asm org/ow2/asm/asm/9.7.1/asm-9.7.1.jar 8cadd43ac5eb6d09de05faecca38b917a040bb9139c7edeb4cc81c740b713281
install_jar asm-tree org/ow2/asm/asm-tree/9.7.1/asm-tree-9.7.1.jar 9929881f59eb6b840e86d54570c77b59ce721d104e6dfd7a40978991c2d3b41f
install_jar java-getopt gnu/getopt/java-getopt/1.0.13/java-getopt-1.0.13.jar f09dc6369ffc4fe4362cbd49b6ac6c4a7471375ac5d884c71b0a625a889c38c4
