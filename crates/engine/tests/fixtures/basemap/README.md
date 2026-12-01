# Background map fixture

`area.pmtiles` holds 47 vector tiles of the area of `fixtures/map`, 59.915–59.945 N and
10.69–10.79 E (central Oslo), at zooms 12 to 14, and every ancestor of those tiles down to zoom 0.
Each tile is stored gzipped, in the OpenMapTiles scheme.

- **Source:** OpenFreeMap, `https://tiles.openfreemap.org/planet`, the planet build
  `20261122_124456_pt`.
- **Fetched:** 2026-12-01, once, by hand, with `scripts/fetch-basemap-fixture.sh` (47 requests,
  one at a time, with the app's user agent). No test goes online.
- **Packed:** by the ignored test `write_basemap_fixture` in `crates/engine/tests/map_basemap.rs`,
  from the raw tiles' folder named by `STUDIO_RAW_TILES`.
- **Attribution:** OpenFreeMap © OpenMapTiles Data from OpenStreetMap. The data is © OpenStreetMap
  contributors, under the Open Database License; the scheme is © OpenMapTiles. The file's metadata
  carries this attribution, and every picture drawn from it shows it.
