#!/bin/bash
# Tests the folder that windows/package.sh has built, with nothing but Windows itself around it
set -euo pipefail
cd "$(dirname "$0")/.."
target=$(cygpath -u "${CARGO_TARGET_DIR:-$PWD/target}")
try="$target/windows/A folder, másik név"
rm -rf "$try"
cp -r "$target/windows/Retag" "$try"

cargo test --locked --no-run --message-format short 2>&1 | tee "$target/windows/tests.txt"
sed -n 's/^ *Executable tests.*(\(.*\))$/\1/p' "$target/windows/tests.txt" | while read -r test; do cp "$(cygpath -u "$test")" "$try"; done
export RETAG_PICTURES=${RETAG_PICTURES:-$(cygpath -m "$PWD/../test")}
unset RETAG_EXIFTOOL
cd "$try"
failed=0
for test in engine fields picture window; do
  PATH=$(cygpath -u "$SYSTEMROOT/System32") "./$test"-*.exe || failed=1
done
exit $failed
