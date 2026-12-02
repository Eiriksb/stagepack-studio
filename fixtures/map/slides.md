---
title: A map
layout: title
---

# A map from the talk's own data

Fields, a walk and some stops

---
layout: content
---

# The farm

<Map id="farm" basemap="light" online="true" src="assets/fields.geojson;assets/walk.gpx;assets/stops.csv" center="59.93 10.74" zoom="13.6" views="59.9205 10.7500 13.2; 59.9300 10.7400 14.5" x="260" y="200" w="1400" h="700" />

<Button label="Show North field" do="highlight" on="farm" value="name=North field" x="260" y="920" w="320" h="96" />

<Button label="Walk on or off" do="toggle" on="farm" value="walk" look="secondary" x="620" y="920" w="320" h="96" />

---
layout: content
---

# The farm in 3D

<Map id="farm3d" basemap="light" online="true" src="assets/fields.geojson;assets/buildings.geojson;assets/walk.gpx;assets/stops.csv" center="59.932 10.7445" zoom="14.4" tilt="45" turn="-35" views="59.9235 10.7180 14.6 20 50; 59.9380 10.7700 14.2 -60 40" x="540" y="200" w="840" h="700" />
