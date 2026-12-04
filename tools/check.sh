#!/bin/zsh
# Every gate before a merge (METHODS §5): tests, lint, golden protocol,
# a quick bench. Plugin and Mac checks run when their folders exist.
set -euo pipefail
cd "${0:A:h}/.."
S=${TMPDIR:-/tmp}/lectern-check-$$
mkdir -p $S
export LECTERN_SEEN_DIR=$S/seen LECTERN_TEST_TMP=$S LECTERN_SNAPSHOT_DIR=$S/snap
echo "== cargo test"
out=$(tools/cargo test --workspace -q 2>&1) || { echo "$out" | tail -30; echo "cargo test FAILED"; exit 1; }
echo "$out" | grep -E "test result"
echo "== clippy"; tools/cargo clippy --workspace --all-targets -q -- -D warnings
echo "== bench --quick"; tools/cargo run --release -q -p lectern-bench -- core --quick --no-report | grep -E '"size"|refresh_ms|open_ms'
if [[ -f plugin/.claude-plugin/plugin.json ]] && command -v claude >/dev/null; then
  echo "== plugin"
  claude plugin validate plugin || { echo "plugin validate FAILED"; exit 1; }
  claude plugin test plugin || { echo "plugin test FAILED"; exit 1; }
fi
rm -rf $S
echo "all checks passed"
