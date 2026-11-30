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

<Map id="farm" src="assets/fields.geojson;assets/walk.gpx;assets/stops.csv" views="59.9205 10.7500 13.2; 59.9300 10.7400 14.5" x="260" y="200" w="1400" h="700" />

<Button label="Show North field" do="highlight" on="farm" value="name=North field" x="260" y="920" w="320" h="96" />

<Button label="Walk on or off" do="toggle" on="farm" value="walk" look="secondary" x="620" y="920" w="320" h="96" />
