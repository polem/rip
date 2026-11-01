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
        assert!((from_centre - 76.4).abs() < 2.5, "{flat:?}");
        assert!((side - 108.0).abs() < 3.5, "{flat:?}");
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

/// A phone's photo, as the app hands it to `label_corners`: RGBA, 384 × 512.
fn phone_photo(name: &str) -> Vec<u8> {
    let jpeg = std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let options = zune_jpeg::zune_core::options::DecoderOptions::default()
        .jpeg_set_out_colorspace(zune_jpeg::zune_core::colorspace::ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(
        zune_jpeg::zune_core::bytestream::ZCursor::new(jpeg),
        options,
    );
    decoder.decode().unwrap()
}

/// Where the point `[x, y]` of the photo lands in the square `corners` are straightened onto, from 0 to 1 across it.
fn in_square(corners: [[f32; 2]; 4], [x, y]: [f32; 2]) -> [f32; 2] {
    let [p0, p1, p2, p3] = corners.map(|[x, y]| [x * 384.0, y * 512.0]);
    let (sx, sy) = (p0[0] - p1[0] + p2[0] - p3[0], p0[1] - p1[1] + p2[1] - p3[1]);
    let (dx1, dx2, dy1, dy2) = (p1[0] - p2[0], p3[0] - p2[0], p1[1] - p2[1], p3[1] - p2[1]);
    let det = dx1 * dy2 - dx2 * dy1;
    let (g, h) = ((sx * dy2 - dx2 * sy) / det, (dx1 * sy - sx * dy1) / det);
    // The square onto the photo: [a b c; d e f; g h 1].
    let (a, b, c) = (p1[0] - p0[0] + g * p1[0], p3[0] - p0[0] + h * p3[0], p0[0]);
    let (d, e, f) = (p1[1] - p0[1] + g * p1[1], p3[1] - p0[1] + h * p3[1], p0[1]);
    let (u, v, w) = (
        (e - f * h) * x + (c * h - b) * y + (b * f - c * e),
        (f * g - d) * x + (a - c * g) * y + (c * d - a * f),
        (d * h - e * g) * x + (b * g - a * h) * y + (a * e - b * d),
    );
    [u / w, v / w]
}

/// How far from the middle of the straightened square, relative to its side, the outline of the label on the photo
/// lands all the way round: its centre at `[x, y]`, its radius `r`, measured on the photo.
fn label_in_square(corners: [[f32; 2]; 4], [x, y]: [f32; 2], r: f32) -> (f32, f32) {
    (0..72)
        .map(|k| {
            let angle = k as f32 * std::f32::consts::TAU / 72.0;
            let [u, v] = in_square(corners, [x + r * angle.cos(), y + r * angle.sin()]);
            (u - 0.5).hypot(v - 0.5)
        })
        .fold((f32::MAX, 0.0), |(near, far), d| (near.min(d), far.max(d)))
}

#[test]
fn a_dark_label_held_in_hand_is_straightened_whole_and_round() {
    let corners = label_corners(&phone_photo("dark-label-held.jpg"), 384, 512).expect("a label");

    let (near, far) = label_in_square(corners, [201.5, 245.0], 157.0);
    assert!(far < 0.5 && near > 0.43, "{near} {far} {corners:?}");
}

#[test]
fn a_dark_label_on_dark_vinyl_with_letters_round_its_rim_is_straightened_whole_and_round() {
    let corners =
        label_corners(&phone_photo("dark-label-lettered-rim.jpg"), 384, 512).expect("a label");

    let (near, far) = label_in_square(corners, [192.5, 254.0], 181.5);
    assert!(far < 0.5 && near > 0.43, "{near} {far} {corners:?}");
}
