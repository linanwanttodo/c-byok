#!/usr/bin/env bash
# Write the optional extraction provenance header checked by cmd/protocheck.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
OUTPUT="${1:-$PROJECT_DIR/provenance.json}"

CURSOR_VERSION="${CURSOR_VERSION:-}"
EXTRACTED_AT="${EXTRACTED_AT:-$(date -u +%Y-%m-%dT%H:%M:%SZ)}"
PROTOC_VERSION="${PROTOC_VERSION:-$(protoc --version 2>/dev/null | awk '{print $2}' || true)}"

if [[ -z "$CURSOR_VERSION" || "$CURSOR_VERSION" == "unknown" ]]; then
  echo "CURSOR_VERSION is required (for example CURSOR_VERSION=0.48.0 $0)" >&2
  exit 1
fi

cat > "$OUTPUT" <<EOF
{
  "cursor_version": "$CURSOR_VERSION",
  "extracted_at": "$EXTRACTED_AT",
  "protoc_version": "$PROTOC_VERSION"
}
EOF

echo "Wrote $OUTPUT"
