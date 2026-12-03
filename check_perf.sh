#!/bin/sh
# gate: every earth_shot view renders 1200x900 in <= ${MAX_MS:-100} ms (release)
EARTH_DAYLIGHT=1 cargo run --release --quiet --example earth_shot > target/perf.log 2>&1 || { tail -20 target/perf.log; exit 1; }
grep 'ms/frame' target/perf.log
awk -v max="${MAX_MS:-100}" '/ms\/frame/ { if ($2+0 > max) bad=1; n++ } END { exit (n < 4 || bad) }' target/perf.log
