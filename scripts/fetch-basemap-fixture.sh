#!/usr/bin/env bash
# Fetches, once, the background-map tiles the engine's tests and the map example use: the area of
# fixtures/map (59.915–59.945 N, 10.69–10.79 E) at zooms 12 to 14, and every ancestor of those
# tiles down to zoom 0, from OpenFreeMap. The tiles are OpenStreetMap data, © OpenMapTiles,
# served by OpenFreeMap: "OpenFreeMap © OpenMapTiles Data from OpenStreetMap".
#
# It is run by hand, never by a test. At most 60 tiles, one request at a time, with the app's
# user agent, as OpenFreeMap asks of an offline download.
#
# Usage: scripts/fetch-basemap-fixture.sh <empty folder for the raw tiles>
set -euo pipefail

out=${1:?give an empty folder for the raw tiles}
mkdir -p "$out"
agent="stagepack-studio/0.1.0-fixture"
south=59.915 north=59.945 west=10.69 east=10.79

template=$(curl -fsS --user-agent "$agent" https://tiles.openfreemap.org/planet | jq -r '.tiles[0]')
case "$template" in
  https://tiles.openfreemap.org/*'{z}/{x}/{y}'*) ;;
  *) echo "unexpected tile template: $template" >&2; exit 1 ;;
esac
echo "$template" > "$out/template.txt"

# The tiles: x and y ranges at zooms 12–14, then their ancestors, one "z x y" a line.
tiles=$(python3 -I - "$south" "$north" "$west" "$east" <<'PY'
import math, sys
south, north, west, east = map(float, sys.argv[1:])
def tile(lat, lon, z):
    n = 2 ** z
    x = int((lon + 180) / 360 * n)
    r = math.radians(lat)
    y = int((1 - math.log(math.tan(r) + 1 / math.cos(r)) / math.pi) / 2 * n)
    return x, y
seen = set()
for z in (12, 13, 14):
    x0, y0 = tile(north, west, z)
    x1, y1 = tile(south, east, z)
    for x in range(x0, x1 + 1):
        for y in range(y0, y1 + 1):
            # Its own names, so that walking up doesn't change the loop's zoom.
            tz, tx, ty = z, x, y
            while True:
                seen.add((tz, tx, ty))
                if tz == 0:
                    break
                tz, tx, ty = tz - 1, tx // 2, ty // 2
for z, x, y in sorted(seen):
    print(z, x, y)
PY
)
count=$(echo "$tiles" | wc -l)
if [ "$count" -gt 60 ]; then
  echo "that is $count tiles, more than 60" >&2
  exit 1
fi
echo "$tiles" | while read -r z x y; do
  url=${template//\{z\}/$z}
  url=${url//\{x\}/$x}
  url=${url//\{y\}/$y}
  mkdir -p "$out/$z/$x"
  curl -fsS --user-agent "$agent" -o "$out/$z/$x/$y.mvt" "$url"
  if [ ! -s "$out/$z/$x/$y.mvt" ]; then
    echo "tile $z/$x/$y came empty" >&2
    exit 1
  fi
done
echo "$count tiles in $out"
du -sh "$out"
