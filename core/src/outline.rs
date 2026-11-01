//! Where a record's label and its sleeve are in their photos, found by their outlines: the label's round, the sleeve's
//! square.

use std::f32::consts::{PI, TAU};
use std::ops::RangeInclusive;

/// The side of the image outlines are looked for in, in pixels: they are still many pixels long.
const SIZE: usize = 256;
/// The label's square around it, relative to its radius.
const MARGIN: f32 = 1.08;

type Vector = [f32; 2];
/// A symmetric 2×2 matrix: `[xx, xy, yy]`.
type Symmetric = [f32; 3];
/// An ellipse's centre and the matrix `Q` of its points `p`: `(p - centre)ᵀ Q (p - centre) = 1`.
type Ellipse = (Vector, Symmetric);

#[derive(Clone, Copy)]
struct Edge {
    at: Vector,
    normal: Vector,
}

/// The label in the `width` × `height` RGBA image `rgba`, as the corners of the square around it, top left, top right,
/// bottom right then bottom left, relative to the image's size from its top left corner. Seen at an angle, the label is
/// an ellipse and its square a quadrilateral, which mapped onto a square straightens the label round: in perspective too,
/// when its spindle hole, or a ring printed around its centre, shows where that centre is seen.
pub fn label_corners(rgba: &[u8], width: usize, height: usize) -> Option<[Vector; 4]> {
    let (w, h, step, edges) = shrunk_edges(rgba, width, height);
    let short = w.min(h) as f32;
    let radii = (0.15 * short) as usize..=(0.75 * short) as usize;
    let inside =
        |p: Vector| (2.0..w as f32 - 2.0).contains(&p[0]) && (2.0..h as f32 - 2.0).contains(&p[1]);
    let (centre, shape) = centres(&edges, w, h, &radii, |_| true)
        .into_iter()
        .filter_map(|centre| {
            let (_, radius) = radius(&edges, centre, &radii, 90, inside)?;
            let ellipse = sample(&edges, centre, radius, inside)?;
            let ellipse = fit(&edges, ellipse, 0.04)?;
            let (coverage, visible) = coverage(&edges, ellipse, 90, inside);
            let [a, b] = semi_axes(ellipse.1);
            let round = b / a >= 0.5 && radii.contains(&(a as usize)) && inside(ellipse.0);
            (round && visible >= 0.5 && coverage >= 0.85).then_some((coverage, ellipse))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))?
        .1;
    let ring = seen_centre(&edges, (centre, shape), w, h, inside);
    // The outline found is a dark label's on dark vinyl only where their edge is sharp, or a ring of letters printed
    // inside it: it is looked for again in the image unshrunk, around the spindle hole when it shows.
    let unshrunk = |p: Vector| scale(add(p, [0.5, 0.5]), step as f32);
    let colours = colours(rgba, width, height);
    let found = (unshrunk(centre), shape.map(|v| v / (step * step) as f32));
    let hole = hole(&colours, width, height, found);
    let [a, b] = semi_axes(found.1);
    let around = |hole: Vector| (hole, [1.0, 0.0, 1.0].map(|v| v / (a * b)));
    // Seen at an angle, the label is an ellipse which a circle around its hole only nears: it is looked for again
    // around what that finds.
    let refined =
        |ellipse: Ellipse| outline(&colours, width, height, ellipse, 3).unwrap_or(ellipse);
    let (seen, (centre, shape)) = match hole.and_then(|hole| {
        outline(&colours, width, height, around(hole), 6).map(|ellipse| (hole, refined(ellipse)))
    }) {
        Some((hole, ellipse)) => (Some(hole), ellipse),
        None => (ring.map(unshrunk), found),
    };
    let [_, b] = semi_axes(shape);
    let seen = seen
        .filter(|&seen| norm2(apply(root(shape), sub(seen, centre))).sqrt() < reach(shape))
        .unwrap_or(centre);
    // Seen in perspective, the label's centre is not its ellipse's: that seen centre's polar line is where the label's
    // plane meets the horizon, which a homography moves to infinity, leaving an ellipse centred on the label's centre.
    let off = sub(centre, seen);
    let across = apply(shape, off);
    let horizon = dot(off, across) - 1.0;
    let tilt = scale(across, 1.0 / horizon);
    let flat = [
        shape[0] - across[0] * across[0] / horizon,
        shape[1] - across[0] * across[1] / horizon,
        shape[2] - across[1] * across[1] / horizon,
    ]
    .map(|v| v / -horizon);
    let to_flat = inverse(root(flat));
    let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|corner| {
        let u = apply(to_flat, scale(corner, MARGIN));
        (1.0 + dot(tilt, u), u)
    });
    // A square whose corners reach the horizon is seen too much from the side to be straightened.
    if corners
        .iter()
        .any(|&(depth, u)| depth < 0.2 || norm2(u).sqrt() / depth > 4.0 * b)
    {
        return None;
    }
    Some(corners.map(|(depth, u)| {
        let [x, y] = add(seen, scale(u, 1.0 / depth));
        [x / width as f32, y / height as f32]
    }))
}

/// The image's colour channels, smoothed of their noise.
fn colours(rgba: &[u8], width: usize, height: usize) -> [Vec<f32>; 3] {
    [0, 1, 2].map(|channel| {
        let image: Vec<f32> = (0..width * height)
            .map(|i| f32::from(rgba[i * 4 + channel]))
            .collect();
        blur(&image, width, height)
    })
}

/// The colour of the image at `p`, when it is inside.
fn colour(
    colours: &[Vec<f32>; 3],
    width: usize,
    height: usize,
    [x, y]: Vector,
) -> Option<[f32; 3]> {
    let inside = (0.0..width as f32).contains(&x) && (0.0..height as f32).contains(&y);
    inside.then(|| {
        colours
            .each_ref()
            .map(|image| image[y as usize * width + x as usize])
    })
}

/// The label's outline around `ellipse`, the label's or a ring of letters printed just inside it, seen in the image's
/// `colours`: of the outlines around nearly the same centre, short of where a record's grooves start beyond 1.2 times
/// its label's radius, the one that the edges between even colours draw on the most rays out of it, or one further
/// out nearly as drawn.
fn outline(
    colours: &[Vec<f32>; 3],
    width: usize,
    height: usize,
    (centre, shape): Ellipse,
    shifts: isize,
) -> Option<Ellipse> {
    const RAYS: usize = 180;
    /// Outlines from `SMALLEST` of `ellipse` in hundredths, shifted by up to `shifts` hundredths of it either way.
    const SMALLEST: f32 = 0.95;
    const SCALES: usize = 21;
    let to_ellipse = inverse(root(shape));
    let [a, _] = semi_axes(shape);
    let step = 0.5 / a;
    let along = |i: usize| 0.75 + i as f32 * step;
    let at = |ray: usize, t: f32| add(centre, scale(apply(to_ellipse, direction(ray, RAYS)), t));
    let profiles: Vec<Vec<[f32; 3]>> = (0..RAYS)
        .map(|ray| {
            (0..)
                .map(along)
                .take_while(|&t| t <= 1.3)
                .map_while(|t| colour(colours, width, height, at(ray, t)))
                .collect()
        })
        .collect();
    // Where the colour changes from one even colour to another, more than noise does: letters' strokes, a few pixels
    // wide, are not even either side.
    let (gap, across) = ((1.5 / (step * a)) as usize, (4.0 / (step * a)) as usize);
    let edges: Vec<Vec<f32>> = (profiles.iter())
        .map(|profile| {
            let jumps: Vec<f32> = (gap + across..profile.len().saturating_sub(gap + across))
                .map(|i| {
                    let (before, after) = (
                        &profile[i - gap - across..i - gap],
                        &profile[i + gap..i + gap + across],
                    );
                    let (from, to) = (mean(before), mean(after));
                    let uneven = (before.iter().map(|&c| distance(c, from)))
                        .chain(after.iter().map(|&c| distance(c, to)))
                        .fold(0.0, f32::max);
                    let jump = distance(from, to);
                    if jump >= 10.0 && jump >= 2.0 * uneven {
                        jump
                    } else {
                        0.0
                    }
                })
                .collect();
            (1..jumps.len().saturating_sub(1))
                .filter(|&j| jumps[j] > 0.0 && jumps[j] >= jumps[j - 1] && jumps[j] > jumps[j + 1])
                .map(|j| along(j + gap + across))
                .collect()
        })
        .collect();
    let side = (2 * shifts + 1) as usize;
    let cell = |scale: usize, dx: isize, dy: isize| {
        (scale * side + (dy + shifts) as usize) * side + (dx + shifts) as usize
    };
    let mut votes = vec![0usize; SCALES * side * side];
    for (ray, edges) in edges.iter().enumerate() {
        let [x, y] = direction(ray, RAYS);
        let mut voted = vec![false; votes.len()];
        for t in edges {
            for dy in -shifts..=shifts {
                for dx in -shifts..=shifts {
                    let scale =
                        ((t - SMALLEST) / 0.01 - (dx as f32 * x + dy as f32 * y)).round() as isize;
                    for scale in
                        (scale - 1..=scale + 1).filter(|s| (0..SCALES as isize).contains(s))
                    {
                        let i = cell(scale as usize, dx, dy);
                        votes[i] += usize::from(!voted[i]);
                        voted[i] = true;
                    }
                }
            }
        }
    }
    let visible = (profiles.iter())
        .filter(|profile| along(profile.len()) >= 1.2)
        .count();
    let best: Vec<(usize, isize, isize)> = (0..SCALES)
        .map(|scale| {
            let (dx, dy) = (-shifts..=shifts)
                .flat_map(|dy| (-shifts..=shifts).map(move |dx| (dx, dy)))
                .max_by_key(|&(dx, dy)| votes[cell(scale, dx, dy)])
                .unwrap();
            (scale, dx, dy)
        })
        .collect();
    let support = |s: usize| votes[cell(best[s].0, best[s].1, best[s].2)];
    let strongest = (0..SCALES).map(support).max()?;
    let (scale, dx, dy) = (0..SCALES)
        .rev()
        .find(|&s| {
            2 * support(s) >= visible
                && 10 * support(s) >= 9 * strongest
                && (s == 0 || support(s) >= support(s - 1))
                && (s + 1 == SCALES || support(s) >= support(s + 1))
        })
        .map(|s| best[s])?;
    let points: Vec<Vector> = (edges.iter().enumerate())
        .filter_map(|(ray, edges)| {
            let [x, y] = direction(ray, RAYS);
            let expected = SMALLEST + 0.01 * (scale as f32 + dx as f32 * x + dy as f32 * y);
            (edges.iter())
                .filter(|&&t| (t - expected).abs() <= 0.015)
                .min_by(|&&s, &&t| (s - expected).abs().total_cmp(&(t - expected).abs()))
                .map(|&t| at(ray, t))
        })
        .collect();
    let (found, found_shape) = conic(&points)?;
    let [long, short] = semi_axes(found_shape);
    let likely = norm2(sub(found, centre)).sqrt() < 0.15 * a
        && short / long >= 0.5
        && (0.9 * a..1.25 * a).contains(&long);
    likely.then_some((found, found_shape))
}

fn mean(colours: &[[f32; 3]]) -> [f32; 3] {
    let sum = colours.iter().fold([0.0; 3], |sum, c| {
        [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2]]
    });
    sum.map(|v| v / colours.len() as f32)
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

/// The spindle hole near the centre of the label `ellipse`, a small round showing darker through the label. A spindle
/// standing in it is not: seen above the label, it is off its centre.
fn hole(
    colours: &[Vec<f32>; 3],
    width: usize,
    height: usize,
    (centre, shape): Ellipse,
) -> Option<Vector> {
    let [a, _] = semi_axes(shape);
    let grey = |p: Vector| colour(colours, width, height, p).map(|[r, g, b]| (r + g + b) / 3.0);
    let mean = |at: Vector, radius: f32, count: usize| {
        let values: Option<Vec<f32>> = (0..count)
            .map(|k| grey(add(at, scale(direction(k, count), radius))))
            .collect();
        values.map(|values| values.iter().sum::<f32>() / count as f32)
    };
    // A 12-inch record's hole is 7.24 mm across, its label about 100 mm.
    let radii = (0.04 * a).max(2.0) as usize..=(0.12 * a) as usize;
    let search = (0.15 * a) as isize;
    let (_, at, radius, dark, light) = (-search..=search)
        .flat_map(|dy| (-search..=search).map(move |dx| add(centre, [dx as f32, dy as f32])))
        .flat_map(|at| radii.clone().map(move |radius| (at, radius as f32)))
        .filter_map(|(at, radius)| {
            let dark = (grey(at)? + mean(at, 0.4 * radius, 8)? + mean(at, 0.7 * radius, 12)?) / 3.0;
            let light = mean(at, 1.6 * radius, 24)?;
            Some((light - dark, at, radius, dark, light))
        })
        .max_by(|x, y| x.0.total_cmp(&y.0))?;
    let middle = (dark + light) / 2.0;
    // A spindle's metal shines, and its shadow spills out of it.
    let samples = |radius: f32, count: usize| {
        (0..count).filter_map(move |k| grey(add(at, scale(direction(k, count), radius))))
    };
    let uniform = samples(0.7 * radius, 12)
        .chain(samples(0.4 * radius, 8))
        .all(|g| g < middle)
        && samples(1.6 * radius, 24).all(|g| g > middle);
    if !uniform || dark > 0.6 * light || light - dark < 30.0 {
        return None;
    }
    let reach = (1.3 * radius) as isize;
    let within: Vec<Vector> = (-reach..=reach)
        .flat_map(|dy| (-reach..=reach).map(move |dx| add(at, [dx as f32, dy as f32])))
        .filter(|&p| {
            norm2(sub(p, at)) <= (1.3 * radius).powi(2) && grey(p).is_some_and(|g| g < middle)
        })
        .collect();
    let sum = within.iter().fold([0.0, 0.0], |sum, &p| add(sum, p));
    Some(add(scale(sum, 1.0 / within.len() as f32), [0.5, 0.5]))
}

/// How far from the centre of the label's ellipse `shape`, relative to it, perspective may see the label's centre: by
/// at most half the more it flattens it, a label being at most as wide as it is far from the camera.
fn reach(shape: Symmetric) -> f32 {
    let [a, b] = semi_axes(shape);
    0.5 * (1.0 - (b / a).powi(2)).sqrt() + 0.02
}

/// The sleeve filling most of the `width` × `height` RGBA image `rgba`, as the corners of the square it is seen in
/// perspective as, ordered as `label_corners`'. Its corners may be out of the photo.
pub fn sleeve_corners(rgba: &[u8], width: usize, height: usize) -> Option<[Vector; 4]> {
    let (w, h, step, edges) = shrunk_edges(rgba, width, height);
    let mut normals = vec![None; w * h];
    for edge in &edges {
        normals[edge.at[1].round() as usize * w + edge.at[0].round() as usize] = Some(edge.normal);
    }
    let lines = lines(&edges, w, h);
    let short = w.min(h) as f32;
    let middle = [w as f32 / 2.0, h as f32 / 2.0];
    let foot = |&(angle, distance): &(f32, f32)| {
        let normal = [angle.cos(), angle.sin()];
        (
            normal,
            add(middle, scale(normal, distance - dot(middle, normal))),
        )
    };
    // Opposite sides: far apart, and parallel but for perspective.
    let pairs: Vec<((f32, f32), (f32, f32))> = (0..lines.len())
        .flat_map(|i| (i + 1..lines.len()).map(move |j| (i, j)))
        .map(|(i, j)| (lines[i], lines[j]))
        .filter(|(a, b)| {
            let ((normal, at), (other, other_at)) = (foot(a), foot(b));
            dot(normal, other).abs() > 0.85 && dot(sub(other_at, at), normal).abs() > 0.4 * short
        })
        .collect();
    let inside = |p: Vector| (0.0..w as f32).contains(&p[0]) && (0.0..h as f32).contains(&p[1]);
    let (_, corners) = (pairs.iter())
        .flat_map(|a| pairs.iter().map(move |b| (a, b)))
        .filter(|(a, b)| dot(foot(&a.0).0, foot(&b.0).0).abs() < 0.7)
        .filter_map(|((a1, a2), (b1, b2))| {
            let [p, q, r, s] =
                [(a1, b1), (a1, b2), (a2, b2), (a2, b1)].map(|(a, b)| crossing(foot(a), foot(b)));
            let mut corners = [p?, q?, r?, s?];
            let centre = scale(corners.iter().fold([0.0, 0.0], |sum, &c| add(sum, c)), 0.25);
            corners.sort_by(|p, q| {
                let angle = |c: &Vector| (c[1] - centre[1]).atan2(c[0] - centre[0]);
                angle(p).total_cmp(&angle(q))
            });
            let reach = |c: &Vector| {
                (-0.25 * w as f32..1.25 * w as f32).contains(&c[0])
                    && (-0.25 * h as f32..1.25 * h as f32).contains(&c[1])
            };
            let area = (0..4)
                .map(|i| {
                    let (p, q) = (corners[i], corners[(i + 1) % 4]);
                    p[0] * q[1] - q[0] * p[1]
                })
                .sum::<f32>()
                / 2.0;
            // How much of each side inside the image its edges draw, when enough of it is inside.
            let drawn = [0, 1, 2, 3].map(|i| {
                let (from, to) = (corners[i], corners[(i + 1) % 4]);
                let normal = normalised([from[1] - to[1], to[0] - from[0]]);
                let samples: Vec<Vector> = (0..60)
                    .map(|k| add(from, scale(sub(to, from), (k as f32 + 0.5) / 60.0)))
                    .filter(|&p| inside(p))
                    .collect();
                let hit = (samples.iter())
                    .filter(|p| {
                        (-1..=1).any(|dy: isize| {
                            (-1..=1).any(|dx: isize| {
                                let (x, y) = (p[0] as isize + dx, p[1] as isize + dy);
                                (0..w as isize).contains(&x)
                                    && (0..h as isize).contains(&y)
                                    && normals[y as usize * w + x as usize]
                                        .is_some_and(|n| dot(n, normal).abs() > 0.9)
                            })
                        })
                    })
                    .count();
                (samples.len() >= 18).then(|| hit as f32 / samples.len() as f32)
            });
            // A square seen at an angle keeps its corners within 40° of right ones.
            let square = (0..4).all(|i| {
                let corner = corners[i];
                let (to, from) = (
                    sub(corners[(i + 1) % 4], corner),
                    sub(corners[(i + 3) % 4], corner),
                );
                dot(normalised(to), normalised(from)).abs() < 0.64
            });
            // A hand holding the sleeve hides some of a side.
            let seen = drawn.iter().all(|d| d.is_some_and(|d| d >= 0.2));
            let support = drawn.iter().flatten().sum::<f32>();
            (square
                && corners.iter().all(reach)
                && area >= 0.3 * (w * h) as f32
                && seen
                && support >= 1.8)
                .then_some((support * area, corners))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(corners.map(|c| relative(c, step, width, height)))
}

/// The image's straightest edges, as the angle of the direction across them and their distance from its corner.
fn lines(edges: &[Edge], w: usize, h: usize) -> Vec<(f32, f32)> {
    const ANGLES: usize = 180;
    let reach = (w as f32).hypot(h as f32) as usize;
    let mut votes = vec![0.0f32; ANGLES * 2 * reach];
    for edge in edges {
        let across =
            (edge.normal[1].atan2(edge.normal[0]).rem_euclid(PI) / PI * ANGLES as f32) as isize;
        for bin in across - 3..=across + 3 {
            let angle = bin.rem_euclid(ANGLES as isize) as usize;
            let radians = angle as f32 * PI / ANGLES as f32;
            let distance = edge.at[0] * radians.cos() + edge.at[1] * radians.sin();
            votes[angle * 2 * reach + (distance + reach as f32) as usize] += 1.0;
        }
    }
    let line = |i: usize| {
        (
            (i / (2 * reach)) as f32 * PI / ANGLES as f32,
            (i % (2 * reach)) as f32 - reach as f32,
        )
    };
    let mut order: Vec<usize> = (0..votes.len()).filter(|&i| votes[i] > 0.0).collect();
    order.sort_by(|&a, &b| votes[b].total_cmp(&votes[a]));
    let apart = 0.05 * w.min(h) as f32;
    let mut found: Vec<(f32, f32)> = Vec::new();
    for (angle, distance) in order.into_iter().map(line) {
        let close = |&(other, at): &(f32, f32)| {
            let turn = (angle - other).abs();
            // A line at an angle near π is one near 0, its distance negated.
            (turn < 0.14 && (distance - at).abs() < apart)
                || (turn > PI - 0.14 && (distance + at).abs() < apart)
        };
        if !found.iter().any(close) {
            found.push((angle, distance));
        }
        if found.len() == 16 {
            break;
        }
    }
    found
        .into_iter()
        .map(|line| straightened(edges, line))
        .collect()
}

/// The line closest to the edges along `line`, which votes only place to within a few degrees.
fn straightened(edges: &[Edge], (angle, distance): (f32, f32)) -> (f32, f32) {
    let normal = [angle.cos(), angle.sin()];
    let along: Vec<Vector> = (edges.iter())
        .filter(|e| (dot(e.at, normal) - distance).abs() < 3.0 && dot(e.normal, normal).abs() > 0.9)
        .map(|e| e.at)
        .collect();
    if along.len() < 10 {
        return (angle, distance);
    }
    let mean = scale(
        along.iter().fold([0.0, 0.0], |sum, &p| add(sum, p)),
        1.0 / along.len() as f32,
    );
    let [xx, xy, yy] = along.iter().fold([0.0; 3], |[xx, xy, yy], &p| {
        let [x, y] = sub(p, mean);
        [xx + x * x, xy + x * y, yy + y * y]
    });
    let direction = (2.0 * xy).atan2(xx - yy) / 2.0;
    let across = [-direction.sin(), direction.cos()];
    let across = if dot(across, normal) < 0.0 {
        scale(across, -1.0)
    } else {
        across
    };
    (across[1].atan2(across[0]), dot(mean, across))
}

/// Where the lines through `a` and `b`, each a direction across it and a point on it, cross.
fn crossing((n, p): (Vector, Vector), (m, q): (Vector, Vector)) -> Option<Vector> {
    let det = n[0] * m[1] - n[1] * m[0];
    let (c, d) = (dot(n, p), dot(m, q));
    (det.abs() > 1e-3).then(|| [(c * m[1] - d * n[1]) / det, (n[0] * d - m[0] * c) / det])
}

/// The image shrunk to about `SIZE`, its size, how many pixels each of its own covers, and its edges.
fn shrunk_edges(rgba: &[u8], width: usize, height: usize) -> (usize, usize, usize, Vec<Edge>) {
    let step = width.max(height).div_ceil(SIZE);
    let (w, h) = (width / step, height / step);
    // An outline's colour may differ from what surrounds it more than its brightness does.
    let channels = [0, 1, 2].map(|channel| {
        let small: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w * step, i / w * step);
                let block = (y..y + step)
                    .flat_map(|y| (x..x + step).map(move |x| rgba[(y * width + x) * 4 + channel]));
                block.map(f32::from).sum::<f32>() / (step * step) as f32
            })
            .collect();
        blur(&blur(&small, w, h), w, h)
    });
    (w, h, step, edges(&channels, w, h))
}

/// A point of the shrunk image relative to the image's size.
fn relative([x, y]: Vector, step: usize, width: usize, height: usize) -> Vector {
    [
        (x + 0.5) * step as f32 / width as f32,
        (y + 0.5) * step as f32 / height as f32,
    ]
}

fn normalised(a: Vector) -> Vector {
    scale(a, 1.0 / norm2(a).sqrt())
}

/// Where the label's centre is seen, from a ring printed around it: the point whose polar lines through the label's
/// ellipse and the ring's are the same, the horizon.
fn seen_centre(
    edges: &[Edge],
    (centre, shape): Ellipse,
    w: usize,
    h: usize,
    inside: impl Fn(Vector) -> bool + Copy,
) -> Option<Vector> {
    let to_circle = root(shape);
    let to_ellipse = inverse(to_circle);
    let within: Vec<Edge> = (edges.iter())
        .filter(|edge| norm2(apply(to_circle, sub(edge.at, centre))) < 0.9 * 0.9)
        .copied()
        .collect();
    let [a, _] = semi_axes(shape);
    let angle = (2.0 * shape[1]).atan2(shape[0] - shape[2]) / 2.0;
    let shortest = [angle.cos(), angle.sin()];
    // Perspective moves the label's centre off its ellipse's towards its far edge, along its shortest axis.
    let reach = reach(shape);
    let near = |at: Vector| {
        let off = sub(at, centre);
        let distance = norm2(apply(to_circle, off)).sqrt();
        distance < reach
            && (distance < 0.02 || dot(off, shortest).abs() >= 0.94 * norm2(off).sqrt())
    };
    let radii = (0.15 * a) as usize..=(0.8 * a) as usize;
    let (ring, ring_shape) = centres(&within, w, h, &radii, near)
        .into_iter()
        .filter_map(|peak| {
            let (_, radius) = radius(&within, peak, &radii, 36, inside)?;
            let ellipse = sample(&within, peak, radius, inside)?;
            let ellipse = fit(&within, ellipse, 0.04)?;
            let (coverage, _) = coverage(&within, ellipse, 36, inside);
            (coverage >= 0.85 && near(ellipse.0)).then_some(ellipse)
        })
        .max_by(|a, b| semi_axes(a.1)[0].total_cmp(&semi_axes(b.1)[0]))?;
    // Mapped onto the unit circle, the label's polar line of v is `v·x = 1`, the ring's `(x - m)ᵀ P (v - m) = 1`.
    let m = apply(to_circle, sub(ring, centre));
    let p = apply_both(to_ellipse, ring_shape);
    let mut v = m;
    for _ in 0..20 {
        let ratio = 1.0 + dot(m, apply(p, sub(v, m)));
        v = apply(inverse([p[0] - ratio, p[1], p[2] - ratio]), apply(p, m));
    }
    (v.iter().all(|c| c.is_finite()) && norm2(v).sqrt() < reach)
        .then(|| add(centre, apply(to_ellipse, v)))
}

/// `M A M` for symmetric `M` and `A`.
fn apply_both(m: Symmetric, a: Symmetric) -> Symmetric {
    let column = |x: Vector| apply(m, apply(a, apply(m, x)));
    let [xx, xy] = column([1.0, 0.0]);
    let [_, yy] = column([0.0, 1.0]);
    [xx, xy, yy]
}

fn blur(image: &[f32], w: usize, h: usize) -> Vec<f32> {
    let at = |x: usize, y: usize| image[y.min(h - 1) * w + x.min(w - 1)];
    let rows: Vec<f32> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            (at(x.saturating_sub(1), y) + 2.0 * at(x, y) + at(x + 1, y)) / 4.0
        })
        .collect();
    let at = |x: usize, y: usize| rows[y.min(h - 1) * w + x];
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            (at(x, y.saturating_sub(1)) + 2.0 * at(x, y) + at(x, y + 1)) / 4.0
        })
        .collect()
}

/// The crests of the image's sharpest edges, the strongest sixth in any of its `channels`, with the direction across
/// them.
fn edges(channels: &[Vec<f32>; 3], w: usize, h: usize) -> Vec<Edge> {
    let gradients: Vec<(usize, usize, Vector)> = (1..h - 1)
        .flat_map(|y| (1..w - 1).map(move |x| (x, y)))
        .map(|(x, y)| {
            let gradient = (channels.iter())
                .map(|image| {
                    let at = |x: usize, y: usize| image[y * w + x];
                    [
                        at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)
                            - at(x - 1, y - 1)
                            - 2.0 * at(x - 1, y)
                            - at(x - 1, y + 1),
                        at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)
                            - at(x - 1, y - 1)
                            - 2.0 * at(x, y - 1)
                            - at(x + 1, y - 1),
                    ]
                })
                .max_by(|a, b| norm2(*a).total_cmp(&norm2(*b)))
                .unwrap();
            (x, y, gradient)
        })
        .collect();
    let mut magnitude = vec![0.0; w * h];
    for &(x, y, gradient) in &gradients {
        magnitude[y * w + x] = norm2(gradient).sqrt();
    }
    let mut sorted = magnitude.clone();
    sorted.sort_by(f32::total_cmp);
    // A flat image's noise is no edge.
    let threshold = sorted[sorted.len() * 5 / 6].max(24.0);
    (gradients.into_iter())
        .filter_map(|(x, y, gradient)| {
            let here = magnitude[y * w + x];
            let normal = scale(gradient, 1.0 / here);
            let [dx, dy] = normal.map(|v| v.round() as isize);
            let along = |sign: isize| {
                magnitude[(y as isize + sign * dy) as usize * w + (x as isize + sign * dx) as usize]
            };
            let (before, after) = (along(-1), along(1));
            // The edge's crest across it, between pixels: the top of the parabola through the three magnitudes.
            let crest = 0.5 * (before - after) / (before - 2.0 * here + after);
            (here >= threshold && here >= before && here > after).then(|| Edge {
                at: add([x as f32, y as f32], scale([dx as f32, dy as f32], crest)),
                normal,
            })
        })
        .collect()
}

/// The likeliest centres of round outlines that `keep` keeps, which each edge votes for at every radius across it.
fn centres(
    edges: &[Edge],
    w: usize,
    h: usize,
    radii: &RangeInclusive<usize>,
    keep: impl Fn(Vector) -> bool,
) -> Vec<Vector> {
    let mut votes = vec![0.0; w * h];
    for edge in edges {
        for radius in radii.clone() {
            for sign in [-1.0, 1.0] {
                let [x, y] = add(edge.at, scale(edge.normal, sign * radius as f32));
                if (0.0..w as f32).contains(&x) && (0.0..h as f32).contains(&y) {
                    votes[y as usize * w + x as usize] += 1.0;
                }
            }
        }
    }
    let votes = blur(&blur(&votes, w, h), w, h);
    let apart = (0.05 * w.min(h) as f32).powi(2);
    let mut order: Vec<usize> = (0..w * h).collect();
    order.sort_by(|&a, &b| votes[b].total_cmp(&votes[a]));
    let mut peaks: Vec<Vector> = Vec::new();
    for i in order {
        let peak = [(i % w) as f32, (i / w) as f32];
        if keep(peak) && peaks.iter().all(|&p| norm2(sub(p, peak)) > apart) {
            peaks.push(peak);
        }
        if peaks.len() == 10 {
            break;
        }
    }
    peaks
}

/// The radius around `centre` whose circle the edges across it outline in the most of its `sectors` inside the image,
/// and how many of those they do.
fn radius(
    edges: &[Edge],
    centre: Vector,
    radii: &RangeInclusive<usize>,
    sectors: usize,
    inside: impl Fn(Vector) -> bool,
) -> Option<(f32, f32)> {
    let mut drawn = vec![vec![false; sectors]; radii.end() + 2];
    for edge in edges {
        let offset = sub(edge.at, centre);
        let distance = norm2(offset).sqrt();
        let ring = distance.round() as usize;
        if distance >= 1.0 && ring < drawn.len() && dot(edge.normal, offset).abs() > 0.9 * distance
        {
            drawn[ring][sector(offset, sectors)] = true;
        }
    }
    (radii.clone())
        .filter_map(|r| {
            let visible: Vec<usize> = (0..sectors)
                .filter(|&s| inside(add(centre, scale(direction(s, sectors), r as f32))))
                .collect();
            let hit = (visible.iter())
                .filter(|&&s| (r.saturating_sub(1)..=r + 1).any(|r| drawn[r][s]))
                .count();
            (visible.len() >= sectors / 2).then_some((hit as f32 / visible.len() as f32, r as f32))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
}

/// Of the ellipses through five edges around the circle of `radius` at `centre`, one in each fifth of the way round
/// where it can, the one the most edges outline: text inside a label's outline would draw a least-squares fit in.
fn sample(
    edges: &[Edge],
    centre: Vector,
    radius: f32,
    inside: impl Fn(Vector) -> bool + Copy,
) -> Option<Ellipse> {
    let near: Vec<Edge> = (edges.iter())
        .filter(|edge| {
            let offset = sub(edge.at, centre);
            let distance = norm2(offset).sqrt();
            (distance / radius - 1.0).abs() < 0.35
                && dot(edge.normal, offset).abs() > 0.7 * distance
        })
        .copied()
        .collect();
    let wedges: Vec<Vec<Vector>> = (0..5)
        .map(|k| {
            (near.iter())
                .filter(|e| sector(sub(e.at, centre), 5) == k)
                .map(|e| e.at)
                .collect()
        })
        .filter(|wedge: &Vec<Vector>| !wedge.is_empty())
        .collect();
    if wedges.len() < 3 {
        return None;
    }
    let mut seed = 0x9E37_79B9u32;
    let mut pick = |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    (0..300)
        .filter_map(|i| {
            let points: Vec<Vector> = (0..5)
                .map(|k| {
                    let wedge = &wedges[(k + i) % wedges.len()];
                    wedge[pick(wedge.len())]
                })
                .collect();
            let ellipse = conic(&points)?;
            let [a, b] = semi_axes(ellipse.1);
            let (coverage, visible) = coverage(&near, ellipse, 90, inside);
            (b / a >= 0.5 && a < 2.0 * radius && visible >= 0.5).then_some((coverage, ellipse))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, ellipse)| ellipse)
}

/// The ellipse of least squares through the edges lying across `ellipse`'s outline, within `band` of its radius.
fn fit(edges: &[Edge], (centre, shape): Ellipse, band: f32) -> Option<Ellipse> {
    let points: Vec<Vector> = (edges.iter())
        .filter(|edge| on_outline(edge, centre, shape, band))
        .map(|edge| edge.at)
        .collect();
    if points.len() < 12 {
        return None;
    }
    conic(&points)
}

/// The ellipse closest to `points`: the conic `A x² + B xy + C y² + D x + E y + F = 0` of least squares, with
/// `A + C = 1`.
fn conic(points: &[Vector]) -> Option<Ellipse> {
    let count = points.len() as f32;
    let mean = scale(
        points.iter().fold([0.0, 0.0], |sum, &p| add(sum, p)),
        1.0 / count,
    );
    let spread = (points.iter().map(|&p| norm2(sub(p, mean))).sum::<f32>() / count).sqrt();
    let mut normal = [[0.0f64; 6]; 5];
    for &p in points {
        let [x, y] = scale(sub(p, mean), 1.0 / spread).map(f64::from);
        let row = [x * x - y * y, x * y, x, y, 1.0, -y * y];
        for (i, line) in normal.iter_mut().enumerate() {
            for (j, cell) in line.iter_mut().enumerate() {
                *cell += row[i] * row[j];
            }
        }
    }
    let [a, b, d, e, f] = solve(normal)?.map(|v| v as f32);
    let conic = [a, b / 2.0, 1.0 - a];
    let at = scale(apply(inverse(conic), [d / 2.0, e / 2.0]), -1.0);
    let k = dot(at, apply(conic, at)) - f;
    let shape = conic.map(|v| v / (k * spread * spread));
    let positive = shape[0] > 0.0 && shape[0] * shape[2] - shape[1] * shape[1] > 0.0;
    positive.then_some((add(mean, scale(at, spread)), shape))
}

/// Solves the 5 linear equations whose coefficients then right-hand side are `rows`, by Gaussian elimination.
fn solve(mut rows: [[f64; 6]; 5]) -> Option<[f64; 5]> {
    for i in 0..5 {
        let pivot = (i..5).max_by(|&a, &b| rows[a][i].abs().total_cmp(&rows[b][i].abs()))?;
        rows.swap(i, pivot);
        if rows[i][i].abs() < 1e-9 {
            return None;
        }
        let row = rows[i];
        for below in &mut rows[i + 1..] {
            let factor = below[i] / row[i];
            for (cell, &above) in below.iter_mut().zip(&row).skip(i) {
                *cell -= factor * above;
            }
        }
    }
    let mut solution = [0.0; 5];
    for i in (0..5).rev() {
        let known: f64 = (i + 1..5).map(|k| rows[i][k] * solution[k]).sum();
        solution[i] = (rows[i][5] - known) / rows[i][i];
    }
    Some(solution)
}

/// Whether `edge` lies on the ellipse within `band` of its radius, across it.
fn on_outline(edge: &Edge, centre: Vector, shape: Symmetric, band: f32) -> bool {
    let offset = sub(edge.at, centre);
    let across = apply(shape, offset);
    (dot(offset, across).sqrt() - 1.0).abs() < band
        && dot(edge.normal, across).abs() > 0.9 * norm2(across).sqrt()
}

/// How many of the ellipse's `sectors` inside the image its edges draw, and how many of them are inside.
fn coverage(
    edges: &[Edge],
    (centre, shape): Ellipse,
    sectors: usize,
    inside: impl Fn(Vector) -> bool,
) -> (f32, f32) {
    let to_circle = root(shape);
    let to_ellipse = inverse(to_circle);
    let [_, b] = semi_axes(shape);
    let mut hit = vec![false; sectors];
    for edge in edges
        .iter()
        .filter(|edge| on_outline(edge, centre, shape, (2.0 / b).max(0.025)))
    {
        hit[sector(apply(to_circle, sub(edge.at, centre)), sectors)] = true;
    }
    let visible: Vec<usize> = (0..sectors)
        .filter(|&s| inside(add(centre, apply(to_ellipse, direction(s, sectors)))))
        .collect();
    let drawn = visible.iter().filter(|&&s| hit[s]).count();
    (
        drawn as f32 / visible.len().max(1) as f32,
        visible.len() as f32 / sectors as f32,
    )
}

fn sector(offset: Vector, sectors: usize) -> usize {
    let angle = offset[1].atan2(offset[0]).rem_euclid(TAU);
    (angle / TAU * sectors as f32) as usize % sectors
}

fn direction(sector: usize, sectors: usize) -> Vector {
    let angle = (sector as f32 + 0.5) * TAU / sectors as f32;
    [angle.cos(), angle.sin()]
}

/// The longest then the shortest semi-axis of the ellipse `shape`.
fn semi_axes([xx, xy, yy]: Symmetric) -> [f32; 2] {
    let (mid, spread) = ((xx + yy) / 2.0, ((xx - yy) / 2.0).hypot(xy));
    [1.0 / (mid - spread).sqrt(), 1.0 / (mid + spread).sqrt()]
}

/// The symmetric square root of a positive definite matrix: it maps the ellipse onto the unit circle unturned.
fn root(m: Symmetric) -> Symmetric {
    let det = (m[0] * m[2] - m[1] * m[1]).sqrt();
    let t = (m[0] + m[2] + 2.0 * det).sqrt();
    [(m[0] + det) / t, m[1] / t, (m[2] + det) / t]
}

fn inverse([xx, xy, yy]: Symmetric) -> Symmetric {
    let det = xx * yy - xy * xy;
    [yy / det, -xy / det, xx / det]
}

fn apply([xx, xy, yy]: Symmetric, [x, y]: Vector) -> Vector {
    [xx * x + xy * y, xy * x + yy * y]
}

fn add(a: Vector, b: Vector) -> Vector {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1]]
}

fn scale(a: Vector, s: f32) -> Vector {
    [a[0] * s, a[1] * s]
}

fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn norm2(a: Vector) -> f32 {
    dot(a, a)
}
