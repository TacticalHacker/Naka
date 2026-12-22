#!/usr/bin/env bash
# Builds the CI summary as Markdown and prints it. The workflow
# (.github/workflows/ci.yml) puts it on the run's Summary page and in one
# comment on the pull request.
#
# Reads these environment variables:
#   FMT, LINT, BUILD, TEST  outcome of each step: success, failure, cancelled or skipped
#   TEST_OUTPUT             file with the output of `cargo test ... 2>&1` (missing if Test didn't run)
#   SHA                     commit that was checked
#   RUN_URL                 link to the CI run
#
# Try it locally:
#   cargo test --no-fail-fast 2>&1 | tee /tmp/test-output.txt
#   FMT=success LINT=success BUILD=success TEST=success TEST_OUTPUT=/tmp/test-output.txt \
#     SHA=$(git rev-parse HEAD) RUN_URL=# bash .github/scripts/ci-summary.sh
set -euo pipefail

# The comment job finds its earlier comment by this marker and edits it,
# instead of adding a new comment on every push. It doesn't show on the page.
marker='<!-- naka-ci-summary -->'

result() {
  case "${1:-}" in
    success) echo "✅ pass" ;;
    failure) echo "❌ fail" ;;
    cancelled) echo "⚪ cancelled" ;;
    *) echo "⏭️ didn't run" ;;
  esac
}

# Turn the cargo test output into simple lines:
#   R <tab> label <tab> passed <tab> failed <tab> ignored   (one per test binary)
#   F <tab> test name                                        (one per failed test)
# Cargo's own lines ("Running", "Doc-tests") carry colour codes, so strip those first.
parse_tests() {
  # printf makes the escape character itself, which works with both GNU and macOS sed.
  local esc
  esc=$(printf '\033')
  sed "s/${esc}\[[0-9;]*m//g" "$1" | awk '
    # "Running unittests src/lib.rs (target/.../naka_core-3dd5281cd407a6f5)"
    # "Running tests/proxy.rs (target/.../proxy-0a1b2c3d4e5f6a7b)"
    $1 == "Running" {
      path = $NF; gsub(/[()]/, "", path)
      sub(/.*\//, "", path)          # keep the file name
      sub(/-[0-9a-f]+$/, "", path)   # drop the hash: naka_core
      label = path " (" $(NF-1) ")"
      next
    }
    # "Doc-tests naka_core"
    $1 == "Doc-tests" { label = $2 " (doc tests)"; next }
    # "test result: ok. 46 passed; 0 failed; 0 ignored; 0 measured; ..."
    $1 == "test" && $2 == "result:" {
      p = f = i = 0
      for (n = 3; n <= NF; n++) {
        if ($n == "passed;") p = $(n-1)
        if ($n == "failed;") f = $(n-1)
        if ($n == "ignored;") i = $(n-1)
      }
      print "R\t" label "\t" p "\t" f "\t" i
      next
    }
    # "test config::tests::bad_key ... FAILED"
    $1 == "test" && / \.\.\. FAILED$/ {
      name = $0
      sub(/^test /, "", name); sub(/ \.\.\. FAILED$/, "", name)
      print "F\t" name
    }
  '
}

tests=""
if [ -f "${TEST_OUTPUT:-}" ]; then
  tests=$(parse_tests "$TEST_OUTPUT")
fi

# Totals across every test binary.
read -r passed failed ignored < <(
  printf '%s\n' "$tests" | awk -F'\t' '$1 == "R" { p += $3; f += $4; i += $5 } END { print p+0, f+0, i+0 }'
)

# Headline: green only if all four steps passed.
if [ "${FMT:-}${LINT:-}${BUILD:-}${TEST:-}" = "successsuccesssuccesssuccess" ]; then
  headline="✅ CI passed"
elif [ "${FMT:-}" = failure ] || [ "${LINT:-}" = failure ] || [ "${BUILD:-}" = failure ] || [ "${TEST:-}" = failure ]; then
  headline="❌ CI failed"
else
  headline="⚪ CI didn't finish"
fi

# The Test row shows counts when cargo test got as far as reporting them.
test_result=$(result "${TEST:-}")
if printf '%s\n' "$tests" | grep -q '^R'; then
  test_result="${test_result%% *} $passed passed, $failed failed, $ignored ignored"
fi

echo "$marker"
echo "### $headline"
echo
sha=${SHA:-unknown}
echo "Commit \`${sha:0:7}\` · [Full log](${RUN_URL:-#})"
echo
echo "| Check | Result |"
echo "| --- | --- |"
echo "| Format | $(result "${FMT:-}") |"
echo "| Lint | $(result "${LINT:-}") |"
echo "| Build | $(result "${BUILD:-}") |"
echo "| Test | $test_result |"

# The names of failed tests, shown openly because that's what people look for.
failed_names=$(printf '%s\n' "$tests" | awk -F'\t' '$1 == "F" { print $2 }')
if [ -n "$failed_names" ]; then
  echo
  echo "**Failed tests**"
  echo
  printf '%s\n' "$failed_names" | head -n 30 | sed 's/.*/- `&`/'
  count=$(printf '%s\n' "$failed_names" | wc -l | tr -d ' ')
  if [ "$count" -gt 30 ]; then
    echo "- …and $((count - 30)) more, see the full log"
  fi
elif [ "${TEST:-}" = failure ]; then
  echo
  echo "\`cargo test\` failed before it reported a failed test (a compile error or a crash). See the full log."
fi

# Per-crate counts, folded away so the comment stays short.
if printf '%s\n' "$tests" | grep -q '^R'; then
  echo
  echo "<details><summary>Tests by crate</summary>"
  echo
  echo "| Tests | Result |"
  echo "| --- | --- |"
  printf '%s\n' "$tests" | awk -F'\t' '$1 == "R" {
    if ($4 > 0) r = "❌ " $3 " passed, " $4 " failed"
    else if ($3 + $5 == 0) r = "no tests"
    else r = "✅ " $3 " passed"
    if ($5 > 0) r = r ", " $5 " ignored"
    print "| " $2 " | " r " |"
  }'
  echo
  echo "</details>"
fi
