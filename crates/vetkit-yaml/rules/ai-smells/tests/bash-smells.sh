#!/usr/bin/env bash
set -euo pipefail

# ruleid: smells/bash-debug-trace
set -x

# ok: smells/bash-debug-trace
echo "building"

# ruleid: smells/bash-debug-trace
set -ex

# ruleid: smells/bash-debug-trace
set -xe

# ruleid: smells/bash-debug-trace
set -euxo pipefail

# ruleid: smells/bash-debug-trace
set -o xtrace

# ruleid: smells/bash-debug-trace
set -o xtrace -e

# ok: smells/bash-debug-trace
set +x

# ok: smells/bash-debug-trace
set +o xtrace

# ok: smells/bash-debug-trace
set -- -x

# ok: smells/bash-debug-trace
set -o pipefail

# ok: smells/bash-debug-trace
set -o xtracee

# ok: smells/bash-debug-trace
echo set -x

# ok: smells/bash-debug-trace
set -export
