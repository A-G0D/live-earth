#!/bin/sh
# gate: live markers render: earth_shot with EARTH_LIVE=1 writes earth_live.png and draws >1000 planes and >1000 satellites
rm -f target/tmp/earth_live.png
EARTH_LIVE=1 cargo run --release --quiet --example earth_shot > target/live.log 2>&1 || { tail -20 target/live.log; exit 1; }
grep '^live:' target/live.log
test -s target/tmp/earth_live.png || exit 1
awk '/^live:/ { if ($3+0 > 1000 && $5+0 > 1000 && $7+0 > 500) ok=1 } END { exit !ok }' target/live.log
