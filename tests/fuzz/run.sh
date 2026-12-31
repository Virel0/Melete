#!/bin/sh
# Feeds what reads input from strangers with changed inputs for as long as you like, keeping those
# that reach new code (docs/FUZZING.md). Needs a nightly Rust: MELETE_FUZZ_RUST names one, or the
# newest installed is used.
#
#   tests/fuzz/run.sh <seconds> [reader...]      every reader when none is named
set -eu
cd "$(dirname "$0")/../.."
seconds=${1:?"usage: tests/fuzz/run.sh <seconds> [reader...]"}
shift
[ $# -gt 0 ] || set -- torrent release feed subtitles lyrics archive book book-text nfo playlist proxy-header
kept=${MELETE_FUZZ_KEPT:-target/fuzz}
rust=${MELETE_FUZZ_RUST:-nightly}

# What cargo-fuzz asks of the compiler: coverage, to tell which inputs reach something new, the
# address sanitizer, and the checks a debug build has. With a target named, build scripts and
# macros are left as they are.
host=$(rustc "+$rust" -vV | sed -n 's/^host: //p')
export RUSTFLAGS="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 \
-Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table \
-Cllvm-args=-sanitizer-coverage-trace-compares -Zsanitizer=address \
-Cdebug-assertions -Coverflow-checks -Cdebuginfo=line-tables-only"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target}/fuzz-build"
cargo "+$rust" build --locked --release --bin melete --features fuzzing --target "$host"
fuzzer=$CARGO_TARGET_DIR/$host/release/melete

# Leaks would need rights few machines give; everything else is looked for.
export ASAN_OPTIONS=detect_leaks=0

broken=
for reader; do
  mkdir -p "$kept/$reader/inputs" "$kept/$reader/broke"
  MELETE_FUZZ=$reader MELETE_FUZZ_SEEDS=$kept/$reader/inputs "$fuzzer"
  echo "== $reader"
  # Out of memory at 2 GB, or stuck for 20 seconds, is broken too.
  MELETE_FUZZ=$reader "$fuzzer" -max_total_time="$seconds" -timeout=20 -rss_limit_mb=2048 \
    -max_len=65536 -print_final_stats=1 -artifact_prefix="$kept/$reader/broke/" \
    "$kept/$reader/inputs" 2>"$kept/$reader/log" || broken="$broken $reader"
  grep -E '^(stat::number_of_executed_units|SUMMARY|thread .* panicked)|cov: .*DONE' "$kept/$reader/log" || true
done
[ -z "$broken" ] || {
  echo "broke:$broken (what did it is in $kept/<reader>/broke)"
  exit 1
}
