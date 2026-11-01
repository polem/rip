use rip_core::outline::{label_corners, sleeve_corners};

const WIDTH: usize = 480;
const HEIGHT: usize = 360;
/// The camera's focal length, in pixels.
const FOCAL: f32 = 400.0;
/// A tilt of 40°, as its sine and cosine.
const STEEP: (f32, f32) = (0.643, 0.766);
/// A tilt of 28°.
const SLANTED: (f32, f32) = (0.469, 0.883);
/// The label's centre, in millimetres from the camera.
const LABEL: [f32; 3] = [20.0, -10.0, 200.0];

/// Where pixel (`x`, `y`) of the photo is on the record, in millimetres from its centre: the record lies `LABEL` away
/// from the camera, tilted by `tilt` about the photo's horizontal.
fn on_record(tilt: (f32, f32), x: f32, y: f32) -> [f32; 2] {
    let ray = [
        (x - WIDTH as f32 / 2.0) / FOCAL,
        (y - HEIGHT as f32 / 2.0) / FOCAL,
        1.0,
    ];
    let (sin, cos) = tilt;
    let normal = [0.0, sin, cos];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let t = dot(normal, LABEL) / dot(normal, ray);
    let off = [
        t * ray[0] - LABEL[0],
        t * ray[1] - LABEL[1],
        t * ray[2] - LABEL[2],
    ];
    [off[0], dot(off, [0.0, cos, -sin])]
}

/// An RGBA photo at `tilt` whose pixels are as grey as `shade` says of the point they show.
fn photo(tilt: (f32, f32), shade: impl Fn([f32; 2]) -> u8) -> Vec<u8> {
    (0..WIDTH * HEIGHT)
        .flat_map(|i| {
            let at = on_record(tilt, (i % WIDTH) as f32 + 0.5, (i / WIDTH) as f32 + 0.5);
            let grey = shade(at);
            [grey, grey, grey, 255]
        })
        .collect()
}

/// Whether the 5 × 3 mm cell around `at` holds a letter, one in three at random.
fn letter([x, y]: [f32; 2]) -> bool {
    let cell = ((x / 5.0).floor() as i64).wrapping_mul(73_856_093)
        ^ ((y / 3.0).floor() as i64).wrapping_mul(19_349_663);
    cell.wrapping_mul(2_654_435_761) % 3 == 0
}

#[test]
fn a_label_photographed_at_an_angle_is_squared_around_its_centre() {
    let rgba = photo(STEEP, |at| {
        let radius = at[0].hypot(at[1]);
        match radius {
            r if r < 4.0 => 10,
            r if (12.0..13.0).contains(&r) => 60,
            r if (15.0..42.0).contains(&r) && letter(at) => 60,
            r if r < 50.0 => 210,
            _ => 25,
        }
    });

    let corners = label_corners(&rgba, WIDTH, HEIGHT).expect("a label");

    let flat = corners.map(|[x, y]| on_record(STEEP, x * WIDTH as f32, y * HEIGHT as f32));
    for (corner, next) in flat.iter().zip(flat.iter().cycle().skip(1)) {
        let (from_centre, side) = (
            corner[0].hypot(corner[1]),
            (next[0] - corner[0]).hypot(next[1] - corner[1]),
        );
        assert!((from_centre - 75.0).abs() < 2.5, "{flat:?}");
        assert!((side - 106.0).abs() < 3.5, "{flat:?}");
    }
}

#[test]
fn a_photo_of_text_without_a_label_has_none() {
    let rgba = photo(STEEP, |at| if letter(at) { 40 } else { 200 });

    assert_eq!(label_corners(&rgba, WIDTH, HEIGHT), None);
}

#[test]
fn a_sleeve_photographed_at_an_angle_on_a_busy_table_is_found_with_its_corners_out_of_the_photo() {
    let rgba = photo(SLANTED, |[x, y]| match x.abs().max(y.abs()) {
        r if r < 70.0 && letter([x, y]) => 50,
        r if r < 80.0 => 200,
        _ if letter([x * 2.0, y * 3.0]) => 100,
        _ => 60,
    });

    let corners = sleeve_corners(&rgba, WIDTH, HEIGHT).expect("a sleeve");

    for [x, y] in corners.map(|[x, y]| on_record(SLANTED, x * WIDTH as f32, y * HEIGHT as f32)) {
        assert!(
            (x.abs() - 80.0).abs() < 5.0 && (y.abs() - 80.0).abs() < 5.0,
            "{corners:?}"
        );
    }
}
