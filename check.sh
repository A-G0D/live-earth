#!/bin/sh
# gate: builds, and main.rs opens a gpui window with a rendered view
set -e
cargo build --quiet
grep -q 'open_window' src/main.rs
grep -q 'impl Render' src/main.rs
