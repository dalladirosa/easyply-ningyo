#!/bin/sh
# Build the PDFKit helper alongside the server binaries (macOS Command Line Tools).
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
mkdir -p "$root/target"
swiftc=$(xcrun --find swiftc)
include=$(cd "$(dirname "$swiftc")/../include/swift" && pwd)
# An in-place CLT upgrade can leave the old auto-discovered SwiftBridging
# module next to its explicitly loaded replacement. Hide only that stale
# module map for this invocation; never modify the installed toolchain.
set --
if grep -q '^module SwiftBridging ' "$include/module.modulemap" 2>/dev/null &&
   grep -q '^module SwiftBridging ' "$include/bridging.modulemap" 2>/dev/null; then
    overlay=$(mktemp -t pdftext-overlay)
    trap 'rm -f "$overlay"' EXIT
    printf '{"version":0,"case-sensitive":"false","roots":[{"type":"file","name":"%s/module.modulemap","external-contents":"/dev/null"}]}\n' \
        "$include" > "$overlay"
    set -- -Xcc -ivfsoverlay -Xcc "$overlay"
fi
"$swiftc" -sdk "$(xcrun --sdk macosx --show-sdk-path)" "$@" -O \
    "$root/server/native/pdftext/main.swift" -o "$root/target/pdftext"
