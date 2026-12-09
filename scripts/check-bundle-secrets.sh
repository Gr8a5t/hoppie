#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd -- "$root"

if [[ ! -f dist/index.html ]]; then
    echo 'Bundle secret check failed: build dist/ first.' >&2
    exit 1
fi

# Match sk- at a token boundary to exclude CSS names such as mask-type.
if matches=$(LC_ALL=C grep -rlaE -- 'gsk_|nvapi-|(^|[^[:alnum:]_])sk-|Bearer ' dist); then
    echo 'Bundle secret check failed. Key-like patterns found in:' >&2
    printf '%s\n' "$matches" >&2
    exit 1
else
    status=$?
    if (( status != 1 )); then
        exit "$status"
    fi
fi

echo 'Bundle secret check passed. No key-like patterns found in dist/.'
