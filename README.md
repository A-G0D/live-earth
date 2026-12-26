# live-earth

A 3D globe for macOS, written in Rust with GPUI. It draws the Earth with its own CPU raytracer, streams map tiles as you zoom in, and shows things that are moving right now.

- Aircraft from OpenSky and adsb.lol
- Satellites from CelesTrak orbit data, propagated with an SGP4 port of Vallado's near-Earth model
- Ships around Finland (Digitraffic), Amtrak trains (Amtraker) and upcoming rocket launches (Launch Library 2)
- 3D buildings from OpenStreetMap and street-level photos from Panoramax

## Run

    cargo run --release

The large textures and label files are not in the repo. Put these in `assets/` (about 525 MB):

- `assets/earth/bmng_200412_21600.jpg` (NASA Blue Marble)
- `assets/earth/blackmarble_2016_13500.jpg` (NASA Black Marble)
- `assets/stars/starmap_2020_16k.exr` (NASA SVS star map)
- `assets/labels/countries.geojson`, `places.geojson` (Natural Earth) and `cities500.txt` (GeoNames)

Needs macOS, Rust and `curl`. GPUI compiles Metal shaders at build time, which needs Xcode's Metal Toolchain; without it, add `--features gpui/runtime_shaders`.

Keys: `r` reset view, `d` daylight, `p` planes, `s` satellites, `Esc` leave street view. Pinch, rotate and double-click work on the trackpad.

## Tests

    cargo test

## Data

Imagery: Esri World Imagery (Esri, Maxar, Earthstar Geographics) and NASA GIBS. Map data: OpenStreetMap contributors (ODbL). Place names: Natural Earth and GeoNames (CC BY 4.0). Live data belongs to the services listed above and follows their terms.
