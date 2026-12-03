//! A tilted map's 3D scene: its raised shapes, its ground and skirt, its camera, and picking
//! with a ray. Nothing here draws: the scene is checked as numbers.

use std::sync::Arc;
use std::time::{Duration, Instant};

use proptest::prelude::*;
use slides_engine::*;
use toolkit::{Color, Theme};

/// Where the tests look from: a place in the north, near, flat or tilted.
const MIDDLE: LonLat = LonLat { lon: 10.75, lat: 59.91 };

fn view(tilt: f64) -> MapView {
    MapView { lat: MIDDLE.lat, lon: MIDDLE.lon, zoom: 16.0, turn: 0.0, tilt }
}

fn square(lon: f64, lat: f64, half: f64) -> Vec<LonLat> {
    // Closed, as GeoJSON writes rings.
    [(-half, -half), (half, -half), (half, half), (-half, half), (-half, -half)].iter().map(|(x, y)| LonLat { lon: lon + x, lat: lat + y }).collect()
}

fn feature(shape: Shape, height: Option<&str>) -> Feature {
    let fields = height.map(|height| vec![(Arc::from("height"), height.to_string())]).unwrap_or_default();
    Feature { shape, fields }
}

fn polygon(rings: Vec<Vec<LonLat>>, height: Option<&str>) -> Feature {
    feature(Shape::Polygons(vec![rings]), height)
}

fn data(layers: Vec<Vec<Feature>>) -> MapData {
    let layers = layers
        .into_iter()
        .enumerate()
        .map(|(at, features)| MapLayer { name: format!("layer{at}"), src: format!("assets/layer{at}.geojson"), features, bounds: None })
        .collect();
    MapData { layers, vertices: 0, notices: Vec::new() }
}

fn style(fill: Color) -> MapStyle {
    MapStyle { fill, line: fill, width: MAP_LINE_WIDTH, point_size: MAP_POINT_SIZE, label: None, height: Some("height".to_string()) }
}

fn styles(data: &MapData) -> Vec<MapStyle> {
    let colours = [Color { r: 200, g: 40, b: 40, a: 255 }, Color { r: 40, g: 40, b: 200, a: 90 }];
    (0..data.layers.len()).map(|at| style(colours[at % colours.len()])).collect()
}

fn look(view: MapView) -> MapLook<'static> {
    MapLook { view, hidden: &[], highlight: &[], scale: 1.0, ground: None, attribution: true }
}

/// A ground picture of one colour, as the scene takes it.
fn picture(ground: &GroundView) -> Pixmap {
    let mut picture = Pixmap::new(ground.pixels, ground.pixels).expect("a picture");
    picture.fill(tiny_skia::Color::from_rgba8(120, 160, 90, 255));
    picture
}

/// The scene of `data` seen from `view` in a box `room` at a slide unit a pixel.
fn scene_of(data: &MapData, view: MapView, room: (f64, f64)) -> (MapScene, Projected, Vec<MapStyle>, GroundView) {
    let styles = styles(data);
    let projected = Projected::new(data, &styles);
    let heights = feature_heights(data, &styles);
    let ground = ground_view(view, room, 1.0);
    let scene = build_map_scene(&projected, &styles, &heights, &look(view), &ground, &picture(&ground), &Theme::default());
    (scene, projected, styles, ground)
}

/// How many metres a scene unit is at the ground's middle.
fn metres_per_unit(ground: &GroundView) -> f64 {
    40_075_016.686 * ground.view.lat.to_radians().cos() / (512.0 * ground.view.zoom.exp2())
}

fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn corners(scene: &MapScene) -> usize {
    scene.model.meshes.iter().map(|mesh| mesh.positions.len()).sum()
}

#[test]
fn a_square_of_height_30_becomes_four_walls_and_a_top_30_metres_up() {
    let data = data(vec![vec![polygon(vec![square(MIDDLE.lon, MIDDLE.lat, 0.0005)], Some("30"))]]);
    let (scene, _, _, ground) = scene_of(&data, view(45.0), (960.0, 540.0));
    assert_eq!(scene.raised, [(0, 0)]);
    assert!(scene.notices.is_empty(), "{:?}", scene.notices);
    assert_eq!(scene.model.meshes.len(), 3);
    let mesh = &scene.model.meshes[2];
    assert!(!mesh.textured);
    assert_eq!(mesh.positions.len(), mesh.normals.len());
    assert_eq!(mesh.positions.len(), mesh.colours.len());
    let top = (30.0 / metres_per_unit(&ground)) as f32;
    let (mut walls, mut tops) = (0, 0);
    for (position, normal) in mesh.positions.iter().zip(&mesh.normals) {
        if normal[1] == 1.0 {
            tops += 1;
            assert!((position[1] - top).abs() <= 1e-4, "a top corner is at {}, not {top}", position[1]);
        } else {
            walls += 1;
            assert_eq!(normal[1], 0.0, "a wall's normal {normal:?} isn't level");
            assert!((length(*normal) - 1.0).abs() <= 1e-5, "a wall's normal {normal:?} isn't of length one");
            assert!(position[1] == 0.0 || (position[1] - top).abs() <= 1e-4);
        }
    }
    // Four walls of two triangles, each its own four corners, and a top of two triangles.
    assert_eq!(walls, 16);
    assert!(tops >= 4);
    assert_eq!(mesh.indices.len(), (4 * 2 + 2) * 3);
    // Its colour is its layer's fill, opaque.
    assert!(mesh.colours.iter().all(|colour| colour[3] == 1.0 && colour[0] > colour[2]));
    // Each triangle turns anticlockwise seen from outside: its normal from its corners agrees
    // with its corners' normals.
    for triangle in mesh.indices.chunks(3) {
        let [a, b, c] = [0, 1, 2].map(|i| mesh.positions[triangle[i] as usize]);
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let face = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let normal = mesh.normals[triangle[0] as usize];
        assert!(face[0] * normal[0] + face[1] * normal[1] + face[2] * normal[2] > 0.0, "a triangle faces in");
    }
}

#[test]
fn a_ring_with_a_hole_raises_walls_round_the_hole_too() {
    let rings = vec![square(MIDDLE.lon, MIDDLE.lat, 0.001), square(MIDDLE.lon, MIDDLE.lat, 0.0004)];
    for rings in [rings.clone(), rings.iter().map(|ring| ring.iter().rev().copied().collect()).collect()] {
        let data = data(vec![vec![polygon(rings, Some("12.5"))]]);
        let (scene, _, _, _) = scene_of(&data, view(30.0), (960.0, 540.0));
        assert_eq!(scene.raised, [(0, 0)]);
        let mesh = &scene.model.meshes[2];
        // Eight walls, four round the outside and four round the hole, each facing away from the
        // solid: out of the outside, into the hole. The square's middle is the scene's.
        let mut walls = 0;
        for quad in mesh.indices.chunks(6).filter(|quad| mesh.normals[quad[0] as usize][1] == 0.0) {
            walls += 1;
            let normal = mesh.normals[quad[0] as usize];
            let corners: Vec<[f32; 3]> = quad.iter().map(|&i| mesh.positions[i as usize]).collect();
            let middle = [0, 2].map(|axis| corners.iter().map(|corner| corner[axis]).sum::<f32>() / corners.len() as f32);
            let outward = normal[0] * middle[0] + normal[2] * middle[1];
            // The hole is about 37 units east and west and 74 north and south of the middle, the
            // outside about 93 and 186: Mercator stretches latitude at 60°.
            let near_hole = middle[0].abs() < 60.0 && middle[1].abs() < 120.0;
            assert!(if near_hole { outward < 0.0 } else { outward > 0.0 }, "a wall at {middle:?} faces {normal:?}");
        }
        assert_eq!(walls, 8);
        // No part of the top lies over the hole's middle.
        for triangle in mesh.indices.chunks(3).filter(|triangle| mesh.normals[triangle[0] as usize][1] == 1.0) {
            let [a, b, c] = [0, 1, 2].map(|i| mesh.positions[triangle[i] as usize]);
            let side = |p: [f32; 3], q: [f32; 3]| (q[0] - p[0]) * (0.0 - p[2]) - (q[2] - p[2]) * (0.0 - p[0]);
            let signs = [side(a, b), side(b, c), side(c, a)];
            assert!(!(signs.iter().all(|s| *s > 0.0) || signs.iter().all(|s| *s < 0.0)), "the top covers the hole");
        }
    }
}

#[test]
fn bad_heights_and_shapes_lie_flat() {
    let at = |n: f64| MIDDLE.lon + n * 0.003;
    let mut features: Vec<Feature> = ["-5", "0", "NaN", "tall", "1e30", "inf", "", "1000.5"]
        .iter()
        .enumerate()
        .map(|(n, height)| polygon(vec![square(at(n as f64), MIDDLE.lat, 0.0005)], Some(height)))
        .collect();
    // A square with no height at all.
    features.push(polygon(vec![square(MIDDLE.lon, MIDDLE.lat + 0.003, 0.0005)], None));
    let place = |lon: f64, lat: f64| LonLat { lon, lat };
    let tall = Some("30");
    // A line and a point with a height lie on the ground.
    features.push(feature(Shape::Lines(vec![vec![place(10.7, 59.9), place(10.8, 59.92)]]), tall));
    features.push(feature(Shape::Points(vec![place(10.75, 59.91)]), tall));
    let shapes: Vec<Vec<Vec<LonLat>>> = vec![
        // Two points.
        vec![vec![place(10.75, 59.91), place(10.751, 59.91)]],
        // Every point the same.
        vec![vec![place(10.75, 59.91); 5]],
        // All on a line.
        vec![vec![place(10.75, 59.91), place(10.751, 59.911), place(10.752, 59.912), place(10.75, 59.91)]],
        // Crossing itself: a bow tie.
        vec![vec![place(10.75, 59.91), place(10.752, 59.912), place(10.752, 59.91), place(10.75, 59.912), place(10.75, 59.91)]],
        // A hole outside its ring.
        vec![square(10.75, 59.91, 0.0005), square(10.76, 59.91, 0.0002)],
        // A hole crossing its ring.
        vec![square(10.75, 59.91, 0.0005), square(10.7505, 59.91, 0.0002)],
        // Not numbers.
        vec![vec![place(f64::NAN, 59.91), place(10.751, 59.91), place(10.751, 59.92)]],
        vec![vec![place(10.75, f64::INFINITY), place(10.751, 59.91), place(10.751, 59.92)]],
        // A ring of nothing.
        vec![vec![]],
        vec![],
    ];
    features.extend(shapes.into_iter().map(|rings| polygon(rings, tall)));
    let data = data(vec![features]);
    let styles = styles(&data);
    let heights = feature_heights(&data, &styles);
    for n in 0..9 {
        assert_eq!(heights.layers[0][n], None, "feature {n} has a height");
    }
    assert_eq!(heights.layers[0][9], None, "a line has a height");
    assert_eq!(heights.layers[0][10], None, "a point has a height");
    let (scene, _, _, _) = scene_of(&data, view(45.0), (960.0, 540.0));
    assert!(scene.raised.is_empty(), "raised {:?}", scene.raised);
    assert_eq!(scene.model.meshes.len(), 2);
    assert!(scene.notices.is_empty());
    // Heights given by hand, as bad, lie flat too.
    let bad = Heights { layers: vec![[-5.0, 0.0, f32::NAN, f32::INFINITY, 1e30, 1000.5].into_iter().map(Some).chain(std::iter::repeat(Some(30.0))).take(data.layers[0].features.len()).collect()] };
    let projected = Projected::new(&data, &styles);
    let ground = ground_view(view(45.0), (960.0, 540.0), 1.0);
    let scene = build_map_scene(&projected, &styles, &bad, &look(view(45.0)), &ground, &picture(&ground), &Theme::default());
    // Only the three squares given 30 m here are raised: the line, the point and the bad shapes
    // lie flat whatever their height.
    assert_eq!(scene.raised, [(0, 6), (0, 7), (0, 8)]);
}

#[test]
fn a_height_reads_from_a_number_or_text_of_one() {
    let shape = || Shape::Polygons(vec![vec![square(MIDDLE.lon, MIDDLE.lat, 0.0005)]]);
    let data = data(vec![["30", " 12.5 ", "1000", "1e2", "0.001"].iter().map(|height| feature(shape(), Some(height))).collect()]);
    let heights = feature_heights(&data, &styles(&data));
    assert_eq!(heights.layers[0], [Some(30.0), Some(12.5), Some(1000.0), Some(100.0), Some(0.001)]);
    // A layer whose style names no height field has none.
    let mut plain = styles(&data);
    plain[0].height = None;
    assert!(feature_heights(&data, &plain).layers[0].iter().all(Option::is_none));
}

/// A ring of `points` corners round a circle `radius` degrees about `(lon, lat)`, closed.
fn circle(lon: f64, lat: f64, radius: f64, points: usize) -> Vec<LonLat> {
    let mut ring: Vec<LonLat> = (0..points)
        .map(|at| {
            let turn = at as f64 / points as f64 * std::f64::consts::TAU;
            LonLat { lon: lon + radius * turn.cos(), lat: lat + radius * turn.sin() }
        })
        .collect();
    ring.push(ring[0]);
    ring
}

#[test]
fn raising_stops_at_three_million_corners_with_the_notice() {
    // Each shape is about 5,000 corners, so 700 of them are more than a scene holds.
    let features: Vec<Feature> = (0..700).map(|at| polygon(vec![circle(MIDDLE.lon + (at % 30) as f64 * 0.01, MIDDLE.lat + (at / 30) as f64 * 0.01, 0.003, 1000)], Some("20"))).collect();
    let data = data(vec![features]);
    let (scene, _, _, _) = scene_of(&data, view(45.0), (960.0, 540.0));
    let raised = scene.raised.len();
    assert!(raised > 0 && raised < 700, "{raised} raised");
    assert_eq!(scene.raised, (0..raised).map(|at| (0, at)).collect::<Vec<_>>(), "shapes are raised in file order");
    assert_eq!(scene.notices, [MAP_TOO_MANY_RAISED]);
    let held = corners(&scene);
    let one = scene.model.meshes[2].positions.len();
    assert!(held <= MAP_SCENE_MOST_VERTICES, "{held} corners");
    assert!(held + one > MAP_SCENE_MOST_VERTICES, "the next shape would have fitted: {held} corners");
    assert_eq!(scene.model.meshes.len(), 2 + raised);
}

#[test]
fn a_shape_wholly_past_the_skirt_is_not_raised_and_spends_no_corners() {
    // The skirt reaches 64 ground squares' halves each way: at zoom 16 in a box 960 wide, about
    // a degree of longitude. One shape by the middle, one ten degrees east, one across the
    // skirt's edge.
    let near = polygon(vec![square(MIDDLE.lon, MIDDLE.lat, 0.0005)], Some("20"));
    let far = polygon(vec![square(MIDDLE.lon + 10.0, MIDDLE.lat, 0.0005)], Some("20"));
    let reach_lon = 64.0 * MAP_GROUND_SPAN * 960.0 / 2.0 / 16f64.exp2() / MAP_WORLD * 360.0;
    let across = polygon(vec![square(MIDDLE.lon + reach_lon, MIDDLE.lat, 0.01)], Some("20"));
    let (scene, _, _, _) = scene_of(&data(vec![vec![near, far, across]]), view(45.0), (960.0, 540.0));
    assert_eq!(scene.raised, [(0, 0), (0, 2)], "the far shape lies flat; the one across the edge is raised");
    assert!(scene.notices.is_empty());
}

#[test]
fn the_scene_put_on_the_card_has_every_raised_shape_in_one_mesh() {
    let features: Vec<Feature> = (0..50).map(|at| polygon(vec![square(MIDDLE.lon + f64::from(at) * 0.0005, MIDDLE.lat, 0.0002)], Some("20"))).collect();
    let (scene, _, _, _) = scene_of(&data(vec![features]), view(45.0), (960.0, 540.0));
    assert_eq!(scene.model.meshes.len(), 52);
    let card = scene_for_card(scene.model.clone());
    assert_eq!(card.meshes.len(), 3, "the ground, the skirt and one mesh of every raised shape");
    for (kept, was) in card.meshes[..2].iter().zip(&scene.model.meshes[..2]) {
        assert_eq!((&kept.positions, &kept.indices, kept.textured), (&was.positions, &was.indices, was.textured));
    }
    let one = &card.meshes[2];
    let raised = &scene.model.meshes[2..];
    assert_eq!(one.positions, raised.iter().flat_map(|mesh| mesh.positions.clone()).collect::<Vec<_>>());
    assert_eq!(one.normals.len(), one.positions.len());
    assert_eq!(one.colours.len(), one.positions.len());
    // Each triangle is the same corners it was.
    let mut first = 0;
    let mut indices = Vec::new();
    for mesh in raised {
        indices.extend(mesh.indices.iter().map(|&i| first + i));
        first += mesh.positions.len() as u32;
    }
    assert_eq!(one.indices, indices);
    assert_eq!(card.facts, scene.model.facts);
}

#[test]
fn the_ground_and_skirt_are_unlit_and_the_ground_is_textured() {
    let data = data(vec![vec![polygon(vec![square(MIDDLE.lon, MIDDLE.lat, 0.0005)], Some("30"))]]);
    let styles = styles(&data);
    let projected = Projected::new(&data, &styles);
    let ground = ground_view(view(45.0), (960.0, 540.0), 1.0);
    // Half clear, so that the texture is seen to be straight alpha.
    let mut picture = Pixmap::new(ground.pixels, ground.pixels).unwrap();
    picture.fill(tiny_skia::Color::from_rgba8(200, 100, 50, 128));
    let theme = Theme::default();
    let scene = build_map_scene(&projected, &styles, &feature_heights(&data, &styles), &look(view(45.0)), &ground, &picture, &theme);
    let meshes = &scene.model.meshes;
    assert!(meshes[0].textured);
    assert!(meshes.iter().skip(1).all(|mesh| !mesh.textured));
    for mesh in &meshes[..2] {
        assert!(!mesh.normals.is_empty() && mesh.normals.iter().all(|normal| *normal == [0.0; 3]));
        assert!(mesh.positions.iter().all(|position| position[1] == 0.0));
    }
    assert!(meshes[2..].iter().all(|mesh| mesh.normals.iter().all(|normal| (length(*normal) - 1.0).abs() < 1e-5)));
    // The ground is the square, its picture's top to the north (less z).
    let half = (ground.side / 2.0) as f32;
    let ground_mesh = &meshes[0];
    for (position, coords) in ground_mesh.positions.iter().zip(&ground_mesh.texture_coords) {
        assert!((position[0].abs() - half).abs() < 1e-3 && (position[2].abs() - half).abs() < 1e-3);
        assert_eq!(coords[0], if position[0] < 0.0 { 0.0 } else { 1.0 });
        assert_eq!(coords[1], if position[2] < 0.0 { 0.0 } else { 1.0 });
    }
    assert!(ground_mesh.colours.iter().all(|colour| *colour == [1.0; 4]));
    let texture = scene.model.texture.as_ref().expect("a texture");
    assert_eq!((texture.width, texture.height), (ground.pixels, ground.pixels));
    let first = &texture.rgba[0..4];
    assert!(first[0].abs_diff(200) <= 2 && first[1].abs_diff(100) <= 2 && first[2].abs_diff(50) <= 2 && first[3] == 128, "{first:?}");
    // The skirt reaches 32 squares' sides out each way, in the map's ground colour.
    let skirt = &meshes[1];
    let reach = skirt.positions.iter().fold(0.0f32, |most, position| most.max(position[0].abs()).max(position[2].abs()));
    assert!((reach - 64.0 * half).abs() / reach < 1e-5, "the skirt reaches {reach}");
    let linear = |channel: u8| {
        let c = f32::from(channel) / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let colour = map_ground(&theme);
    for got in &skirt.colours {
        for (channel, want) in [colour.r, colour.g, colour.b].into_iter().enumerate() {
            assert!((got[channel] - linear(want)).abs() < 1e-4);
        }
        assert_eq!(got[3], 1.0);
    }
}

#[test]
fn the_camera_keeps_the_2d_scale_at_the_middle() {
    let room = (960.0, 540.0);
    for scale in [1.0f32, 2.0] {
        for turn in [0.0, 30.0, -135.0] {
            for zoom in [16.0, 16.7] {
                let tilted = MapView { turn, zoom, ..view(0.1) };
                // The ground built at zoom 16, so that a view nearer than its ground is tried too.
                let ground = ground_view(view(0.1), room, scale);
                let (w, h) = ((room.0 * f64::from(scale)) as u32, (room.1 * f64::from(scale)) as u32);
                let flat = MapView { tilt: 0.0, ..tilted };
                let pixel = 1.0 / (tilted.zoom.exp2() * f64::from(scale));
                for at in [(w as f32 / 2.0, h as f32 / 2.0), (w as f32 / 2.0 + 100.0, h as f32 / 2.0), (w as f32 / 2.0 + 100.0, h as f32 / 2.0 + 60.0)] {
                    let got = ground_point(tilted, room, &ground, w, h, at).expect("the ground is under the middle");
                    let want = flat.from_box((f64::from(at.0) / f64::from(scale), f64::from(at.1) / f64::from(scale)), room.0, room.1);
                    let apart = (got.0 - want.0).abs().max((got.1 - want.1).abs());
                    assert!(apart <= pixel / 2.0, "scale {scale}, turn {turn}, zoom {zoom}, at {at:?}: {got:?} is {} pixels from {want:?}", apart / pixel);
                }
            }
        }
    }
    // The camera looks at the view's middle, its tilt from straight down, from a distance that
    // keeps the 2D scale.
    let ground = ground_view(view(45.0), room, 1.0);
    let camera = scene_view(MapView { turn: 20.0, ..view(45.0) }, room, &ground);
    assert!((camera.pitch - 45.0).abs() < 1e-4);
    assert!(camera.target.iter().all(|v| v.abs() < 1e-3), "{:?}", camera.target);
    let distance = 540.0 / (2.0 * 15f64.to_radians().tan());
    assert!((f64::from(camera.distance) - distance).abs() < 1e-2, "{}", camera.distance);
}

#[test]
fn ground_point_is_none_above_the_horizon_at_tilt_60_in_a_tall_box() {
    let room = (300.0, 900.0);
    let tilted = view(60.0);
    let ground = ground_view(tilted, room, 1.0);
    assert_eq!(ground_point(tilted, room, &ground, 300, 900, (150.0, 0.0)), None);
    assert_eq!(ground_point(tilted, room, &ground, 300, 900, (0.0, 2.0)), None);
    assert!(ground_point(tilted, room, &ground, 300, 900, (150.0, 899.0)).is_some());
    let data = data(vec![vec![polygon(vec![square(MIDDLE.lon, MIDDLE.lat, 0.0005)], Some("30"))]]);
    let (scene, projected, styles, _) = scene_of(&data, tilted, room);
    assert_eq!(feature_at_tilted(&projected, &styles, &scene, &[], &look(tilted), room, &ground, 300, 900, (150.0, 0.0)), Picked::Sky);
    // What the scene leaves clear is the map's ground; what it partly covers is laid on it.
    let theme = Theme::default();
    let mut bgra = vec![0u8; 3 * 4];
    bgra[4..8].copy_from_slice(&[10, 20, 30, 255]);
    bgra[8..12].copy_from_slice(&[0, 0, 255, 128]);
    let drawn = slides_model::Picture { width: 3, height: 1, bgra, drawing: Duration::ZERO, reading_back: Duration::ZERO };
    let filled = fill_clear_with_ground(&drawn, &theme);
    let ground_colour = map_ground(&theme);
    let at = |x: u32| filled.pixel(x, 0).unwrap();
    assert_eq!((at(0).red(), at(0).green(), at(0).blue(), at(0).alpha()), (ground_colour.r, ground_colour.g, ground_colour.b, 255));
    assert_eq!((at(1).red(), at(1).green(), at(1).blue(), at(1).alpha()), (30, 20, 10, 255));
    let half = at(2);
    assert_eq!(half.alpha(), 255);
    let mixed = |over: u8, under: u8| ((f32::from(over) * 128.0 + f32::from(under) * 127.0) / 255.0).round() as u8;
    assert!(half.red().abs_diff(mixed(255, ground_colour.r)) <= 1 && half.blue().abs_diff(mixed(0, ground_colour.b)) <= 1);
}

#[test]
fn a_click_picks_the_nearest_raised_shape_then_the_ground() {
    // A raised square in the middle, over a flat polygon of another layer under all the box.
    let data = data(vec![vec![polygon(vec![square(MIDDLE.lon, MIDDLE.lat, 0.0005)], Some("30"))], vec![polygon(vec![square(MIDDLE.lon, MIDDLE.lat, 0.05)], None)]]);
    let room = (960.0, 540.0);
    let tilted = view(45.0);
    let (scene, projected, styles, ground) = scene_of(&data, tilted, room);
    let pick = |look: &MapLook, at: (f32, f32)| feature_at_tilted(&projected, &styles, &scene, &[], look, room, &ground, 960, 540, at);
    assert_eq!(pick(&look(tilted), (480.0, 270.0)), Picked::Feature(0, 0));
    // Higher in the frame, past the middle, the ray still meets the square, raised.
    assert_eq!(pick(&look(tilted), (480.0, 230.0)), Picked::Feature(0, 0));
    assert_eq!(pick(&look(tilted), (480.0, 530.0)), Picked::Feature(1, 0));
    assert_eq!(pick(&look(tilted), (20.0, 20.0)), Picked::Feature(1, 0));
    let hidden = [false, true];
    assert_eq!(pick(&MapLook { hidden: &hidden, ..look(tilted) }, (480.0, 530.0)), Picked::Nothing);
}

#[test]
fn a_click_tests_each_raised_shapes_box_worked_out_once_before_its_triangles() {
    let data = data(vec![vec![polygon(vec![square(MIDDLE.lon, MIDDLE.lat, 0.0005)], Some("30"))], vec![polygon(vec![square(MIDDLE.lon, MIDDLE.lat, 0.05)], None)]]);
    let room = (960.0, 540.0);
    let tilted = view(45.0);
    let (scene, projected, styles, ground) = scene_of(&data, tilted, room);
    // One box a raised shape, holding each of its corners.
    let boxes = raised_boxes(&scene);
    assert_eq!(boxes.len(), scene.raised.len());
    for (mesh, bounds) in scene.model.meshes[2..].iter().zip(&boxes) {
        for p in &mesh.positions {
            assert!((0..3).all(|i| bounds.low[i] <= f64::from(p[i]) && f64::from(p[i]) <= bounds.high[i]), "{p:?} lies outside {bounds:?}");
        }
    }
    let pick = |boxes: &[RaisedBox], at: (f32, f32)| feature_at_tilted(&projected, &styles, &scene, boxes, &look(tilted), room, &ground, 960, 540, at);
    // With its boxes, a click finds what it finds without them.
    for at in [(480.0, 270.0), (480.0, 230.0), (480.0, 530.0), (20.0, 20.0)] {
        assert_eq!(pick(&boxes, at), pick(&[], at), "at {at:?}");
    }
    // The box is tested first: a ray that misses it never reaches the triangles, so a box moved
    // away leaves the click to the ground.
    let away: Vec<RaisedBox> = boxes.iter().map(|bounds| RaisedBox { low: bounds.low.map(|v| v + 1e6), high: bounds.high.map(|v| v + 1e6) }).collect();
    assert_eq!(pick(&boxes, (480.0, 230.0)), Picked::Feature(0, 0));
    assert_eq!(pick(&away, (480.0, 230.0)), Picked::Feature(1, 0));
}

#[test]
fn the_ground_is_at_most_4096_pixels_and_three_boxes_wide() {
    let ground = ground_view(view(45.0), (1920.0, 1080.0), 1.0);
    assert_eq!(ground.side, 3.0 * 1920.0);
    assert_eq!(ground.pixels, MAP_GROUND_MOST_SIDE);
    assert_eq!(ground.view, MapView { turn: 0.0, tilt: 0.0, ..view(45.0) });
    let ground = ground_view(MapView { turn: 40.0, ..view(45.0) }, (400.0, 900.0), 1.5);
    assert_eq!(ground.side, MAP_GROUND_SPAN * 900.0);
    assert_eq!(ground.pixels, 4050);
    assert_eq!((ground.view.turn, ground.view.tilt), (0.0, 0.0));
    let ground = ground_view(view(45.0), (960.0, 540.0), 0.5);
    assert_eq!(ground.pixels, 1440);
    for (room, scale) in [((1.0, 1.0), 1.0), ((0.0, f64::NAN), f32::NAN), ((1e9, 1e9), 1e9)] {
        let ground = ground_view(view(45.0), room, scale);
        assert!(ground.pixels >= 1 && ground.pixels <= MAP_GROUND_MOST_SIDE && ground.side.is_finite() && ground.side > 0.0);
    }
}

#[test]
fn a_ground_is_kept_until_the_view_moves_a_quarter_or_a_zoom() {
    let room = (960.0, 540.0);
    let start = view(45.0);
    let ground = ground_view(start, room, 0.5);
    assert!(ground_still_fits(&ground, start, room, 0.5));
    // Moved east by a part of the square's side, in slide units at the view's zoom.
    let moved = |part: f64, north: f64| {
        let middle = to_world(LonLat { lon: start.lon, lat: start.lat });
        let units = ground.side / start.zoom.exp2();
        let place = from_world((middle.0 + part * units, middle.1 - north * units));
        MapView { lon: place.lon, lat: place.lat, ..start }
    };
    assert!(ground_still_fits(&ground, moved(0.2, 0.0), room, 0.5));
    assert!(ground_still_fits(&ground, moved(0.0, -0.24), room, 0.5));
    assert!(!ground_still_fits(&ground, moved(0.3, 0.0), room, 0.5));
    assert!(!ground_still_fits(&ground, moved(0.0, 0.3), room, 0.5));
    // Turning and tilting keep it.
    assert!(ground_still_fits(&ground, MapView { turn: 170.0, tilt: 10.0, ..start }, room, 0.5));
    for (zoom, kept) in [(0.9, true), (-0.9, true), (1.1, false), (-1.1, false)] {
        assert_eq!(ground_still_fits(&ground, MapView { zoom: start.zoom + zoom, ..start }, room, 0.5), kept, "zoom by {zoom}");
    }
    // The frame grown or shrunk by more than a quarter, in the box or the pixels.
    assert!(ground_still_fits(&ground, start, (1100.0, 600.0), 0.5));
    assert!(!ground_still_fits(&ground, start, (1300.0, 700.0), 0.5));
    assert!(!ground_still_fits(&ground, start, (600.0, 300.0), 0.5));
    assert!(ground_still_fits(&ground, start, room, 0.6));
    assert!(!ground_still_fits(&ground, start, room, 0.7));
    assert!(!ground_still_fits(&ground, start, room, 0.3));
    // Across ±180 the middle is as near as it is.
    let east = MapView { lon: 179.999, ..start };
    let ground = ground_view(east, room, 0.5);
    assert!(ground_still_fits(&ground, MapView { lon: -179.999, ..east }, room, 0.5));
}

fn ring_point() -> impl Strategy<Value = LonLat> {
    let number = prop_oneof![8 => -0.002..0.002f64, 1 => Just(f64::NAN), 1 => Just(0.0)];
    (number.clone(), number).prop_map(|(x, y)| LonLat { lon: MIDDLE.lon + x, lat: MIDDLE.lat + y })
}

fn height() -> impl Strategy<Value = Option<f32>> {
    prop_oneof![4 => (0.0..1200.0f32).prop_map(Some), 1 => Just(Some(f32::NAN)), 1 => Just(Some(-3.0)), 1 => Just(None), 1 => Just(Some(f32::INFINITY))]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn random_rings_and_heights_never_panic(
        shapes in prop::collection::vec((prop::collection::vec(prop::collection::vec(ring_point(), 0..12), 0..3), height()), 1..8),
        tilt in 0.1..60.0f64,
    ) {
        let features: Vec<Feature> = shapes.iter().map(|(rings, _)| polygon(rings.clone(), None)).collect();
        let heights = Heights { layers: vec![shapes.iter().map(|(_, height)| *height).collect()] };
        let data = data(vec![features]);
        let styles = styles(&data);
        let projected = Projected::new(&data, &styles);
        let ground = ground_view(view(tilt), (960.0, 540.0), 1.0);
        let scene = build_map_scene(&projected, &styles, &heights, &look(view(tilt)), &ground, &picture(&ground), &Theme::default());
        prop_assert_eq!(scene.model.meshes.len(), 2 + scene.raised.len());
        for (mesh, &(_, feature)) in scene.model.meshes[2..].iter().zip(&scene.raised) {
            let height = heights.layers[0][feature].unwrap();
            prop_assert!(height.is_finite() && height > 0.0 && height <= 1000.0);
            prop_assert!(mesh.positions.iter().flatten().all(|v| v.is_finite()));
            prop_assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.positions.len()));
            prop_assert_eq!(mesh.indices.len() % 3, 0);
        }
        let _ = feature_at_tilted(&projected, &styles, &scene, &[], &look(view(tilt)), (960.0, 540.0), &ground, 960, 540, (480.0, 270.0));
    }
}

#[test]
#[ignore = "a timing run: scripts/cargo-safe.sh test --release -p slides-engine --test map_scene -- --ignored --nocapture"]
fn map_scene_timing() {
    // 100,000 boxes, each 4 corners and a top, in a grid of 400 by 250.
    let features: Vec<Feature> = (0..100_000)
        .map(|at| {
            let (x, y) = ((at % 400) as f64, (at / 400) as f64);
            let height = format!("{}", 10 + at % 40);
            let mut ring = square(MIDDLE.lon - 0.2 + x * 0.001, MIDDLE.lat - 0.12 + y * 0.001, 0.0003);
            ring.pop();
            polygon(vec![ring], Some(&height))
        })
        .collect();
    let data = data(vec![features]);
    let styles = styles(&data);
    let projected = Projected::new(&data, &styles);
    let heights = feature_heights(&data, &styles);
    let ground = ground_view(view(45.0), (1920.0, 1080.0), 1.0);
    let picture = picture(&ground);
    let theme = Theme::default();
    let mut times: Vec<Duration> = (0..5)
        .map(|_| {
            let started = Instant::now();
            let scene = build_map_scene(&projected, &styles, &heights, &look(view(45.0)), &ground, &picture, &theme);
            let took = started.elapsed();
            assert_eq!(scene.raised.len(), 100_000);
            took
        })
        .collect();
    times.sort();
    println!("100,000 raised boxes built: {:?} median, {:?} at most", times[2], times[4]);
    assert!(times[2] <= Duration::from_millis(1500), "the median was {:?}", times[2]);
}

#[test]
fn a_tilted_stills_tiles_lie_on_its_ground_square_when_the_ground_is_capped() {
    // A full-slide box: its ground square is 5,760 units a side, drawn at the 4,096 pixels a
    // ground has at most, so its pixels aren't its units.
    let on = MapOn {
        srcs: Vec::new(),
        start: Some(MapView { lat: 59.93, lon: 10.74, zoom: 15.0, turn: 0.0, tilt: 45.0 }),
        views: Vec::new(),
        basemap: Basemap::Light,
        online: true,
        style: StyleAttrs::default(),
        rect: Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 },
        rotate: 0.0,
    };
    let ground = ground_view(on.start.unwrap(), (1920.0, 1080.0), 1.0);
    assert_eq!(ground.pixels, MAP_GROUND_MOST_SIDE);
    assert!(ground.side > f64::from(ground.pixels));
    let middle = to_world(LonLat { lon: 10.74, lat: 59.93 });
    let half = ground.side / 2.0 / 15f64.exp2();
    let tiles = map_still_tiles(&on, &MemoryFiles::new(Vec::new()));
    assert!(!tiles.is_empty());
    for id in tiles {
        let side = MAP_WORLD / f64::from(1u32 << id.z);
        let (west, north) = (f64::from(id.x) * side, f64::from(id.y) * side);
        let on_square = west < middle.0 + half && west + side > middle.0 - half && north < middle.1 + half && north + side > middle.1 - half;
        assert!(on_square, "{id:?} lies off the ground square");
    }
}

#[test]
fn a_scene_built_again_for_a_raised_shapes_highlight_keeps_its_ground_picture() {
    // A raised block, and a flat green beside it.
    let data = data(vec![vec![polygon(vec![square(MIDDLE.lon, MIDDLE.lat, 0.0005)], Some("30")), polygon(vec![square(MIDDLE.lon + 0.002, MIDDLE.lat, 0.0005)], None)]]);
    let styles = styles(&data);
    let projected = Projected::new(&data, &styles);
    let heights = feature_heights(&data, &styles);
    let theme = Theme::default();
    let mut fonts = Fonts::bundled_only();
    let mut kept = KeptGround::default();
    let build = |highlight: &[(usize, usize)], hidden: &[bool], stamp: u64, kept: &mut KeptGround, fonts: &mut Fonts| {
        let look = MapLook { view: view(45.0), hidden, highlight, scale: 1.0, ground: None, attribution: false };
        let (_, scene) = tilted_scene_keeping(&projected, &styles, &heights, &look, (960.0, 540.0), &theme, fonts, kept, stamp);
        (scene.model.texture.expect("a ground picture").rgba, kept.reused())
    };
    let (first, reused) = build(&[], &[false], 0, &mut kept, &mut fonts);
    assert!(!reused, "the first ground is drawn");
    // The raised block lit: its picture is the one drawn before.
    let (lit, reused) = build(&[(0, 0)], &[false], 0, &mut kept, &mut fonts);
    assert!(reused, "a raised shape's highlight keeps the ground");
    assert!(lit == first);
    // The flat green lit, a layer hidden, or tiles come since: drawn again.
    let (green, reused) = build(&[(0, 0), (0, 1)], &[false], 0, &mut kept, &mut fonts);
    assert!(!reused, "a flat shape's highlight draws the ground again");
    assert!(green != first);
    let (_, reused) = build(&[(0, 0), (0, 1)], &[false], 1, &mut kept, &mut fonts);
    assert!(!reused, "tiles come since draw the ground again");
    let (_, reused) = build(&[(0, 0), (0, 1)], &[true], 1, &mut kept, &mut fonts);
    assert!(!reused, "a layer hidden draws the ground again");
    // As tilted_scene draws it, alone.
    let look = MapLook { view: view(45.0), hidden: &[false], highlight: &[], scale: 1.0, ground: None, attribution: false };
    let (_, alone) = tilted_scene(&projected, &styles, &heights, &look, (960.0, 540.0), &theme, &mut fonts);
    assert!(alone.model.texture.expect("a ground picture").rgba == first);
}
