#!/bin/sh
# gate: library contract tests pass, app builds, main.rs wires every input path
set -e
cargo test --quiet
cargo build --quiet
for p in open_window 'impl Render' render_earth RenderImage gestures::install Gesture::Magnify Gesture::Rotate Gesture::SmartMagnify on_scroll_wheel on_mouse_down on_mouse_move on_key_down drop_image EarthNav spawn_fetcher draw_buildings spawn_building_fetcher daylight last_input Esri draw_markers spawn_opensky spawn_adsblol fetch_celestrak pick selected show_planes show_sats render_pano search_url pano_to_enter Panoramax prefetch 'place(' spawn_vehicles spawn_launches spawn_adsb_mil countdown; do
  grep -q "$p" src/main.rs || { echo "main.rs missing: $p"; exit 1; }
done
