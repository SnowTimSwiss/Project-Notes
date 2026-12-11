//! Port von perfect-freehand 1.2.3 (MIT, Steve Ruiz) — Zeile für Zeile, damit Striche genau so
//! aussehen wie in der Electron-Fassung.

pub type V = [f64; 2];

const RATE_OF_PRESSURE_CHANGE: f64 = 0.275;
const FIXED_PI: f64 = std::f64::consts::PI + 0.0001;
const START_CAP_SEGMENTS: usize = 13;
const END_CAP_SEGMENTS: usize = 29;
const CORNER_CAP_SEGMENTS: usize = 13;
const END_NOISE_THRESHOLD: f64 = 3.0;
const MIN_STREAMLINE_T: f64 = 0.15;
const STREAMLINE_T_RANGE: f64 = 0.85;
const MIN_RADIUS: f64 = 0.01;
const DEFAULT_FIRST_PRESSURE: f64 = 0.25;
const DEFAULT_PRESSURE: f64 = 0.5;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub size: f64,
    pub thinning: f64,
    pub smoothing: f64,
    pub streamline: f64,
    pub simulate_pressure: bool,
    pub last: bool,
}

#[derive(Clone, Copy)]
struct StrokePoint {
    point: V,
    pressure: f64,
    vector: V,
    distance: f64,
    running_length: f64,
}

#[inline]
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1]]
}
#[inline]
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}
#[inline]
fn mul(a: V, n: f64) -> V {
    [a[0] * n, a[1] * n]
}
#[inline]
fn neg(a: V) -> V {
    [-a[0], -a[1]]
}
#[inline]
fn per(a: V) -> V {
    [a[1], -a[0]]
}
#[inline]
fn dpr(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
#[inline]
fn len(a: V) -> f64 {
    a[0].hypot(a[1])
}
#[inline]
fn uni(a: V) -> V {
    let l = len(a);
    [a[0] / l, a[1] / l]
}
#[inline]
fn dist(a: V, b: V) -> f64 {
    (a[1] - b[1]).hypot(a[0] - b[0])
}
#[inline]
fn dist2(a: V, b: V) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}
#[inline]
fn rot_around(a: V, c: V, r: f64) -> V {
    let s = r.sin();
    let co = r.cos();
    let px = a[0] - c[0];
    let py = a[1] - c[1];
    [px * co - py * s + c[0], px * s + py * co + c[1]]
}
#[inline]
fn lrp(a: V, b: V, t: f64) -> V {
    add(a, mul(sub(b, a), t))
}
#[inline]
fn prj(a: V, b: V, c: f64) -> V {
    add(a, mul(b, c))
}

fn stroke_radius(size: f64, thinning: f64, pressure: f64) -> f64 {
    size * (0.5 - thinning * (0.5 - pressure))
}

fn simulate_pressure(prev: f64, distance: f64, size: f64) -> f64 {
    let sp = (distance / size).min(1.0);
    let rp = (1.0 - sp).min(1.0);
    (prev + (rp - prev) * (sp * RATE_OF_PRESSURE_CHANGE)).min(1.0)
}

/// `pts`: [x, y, pressure]; ein Druck < 0 gilt als „nicht vorhanden".
fn stroke_points(input: &[[f64; 3]], o: &Options) -> Vec<StrokePoint> {
    if input.is_empty() {
        return Vec::new();
    }
    let t = MIN_STREAMLINE_T + (1.0 - o.streamline) * STREAMLINE_T_RANGE;
    let mut pts: Vec<[f64; 3]> = input.to_vec();
    if pts.len() == 2 {
        let last = pts[1];
        pts.truncate(1);
        for i in 1..5 {
            let p = lrp([pts[0][0], pts[0][1]], [last[0], last[1]], i as f64 / 4.0);
            // lrp liefert nur x,y: der Druck fehlt danach (→ Standardwert).
            pts.push([p[0], p[1], -1.0]);
        }
    }
    if pts.len() == 1 {
        let p = pts[0];
        pts.push([p[0] + 1.0, p[1] + 1.0, p[2]]);
    }
    let valid = |p: f64| p >= 0.0;
    let mut out = vec![StrokePoint {
        point: [pts[0][0], pts[0][1]],
        pressure: if valid(pts[0][2]) { pts[0][2] } else { DEFAULT_FIRST_PRESSURE },
        vector: [1.0, 1.0],
        distance: 0.0,
        running_length: 0.0,
    }];
    let mut reached = false;
    let mut running = 0.0;
    let mut prev = out[0];
    let max = pts.len() - 1;
    for i in 1..pts.len() {
        let target = [pts[i][0], pts[i][1]];
        let point = if o.last && i == max { target } else { lrp(prev.point, target, t) };
        if point == prev.point {
            continue;
        }
        let distance = dist(point, prev.point);
        running += distance;
        if i < max && !reached {
            if running < o.size {
                continue;
            }
            reached = true;
        }
        prev = StrokePoint {
            point,
            pressure: if valid(pts[i][2]) { pts[i][2] } else { DEFAULT_PRESSURE },
            vector: uni(sub(prev.point, point)),
            distance,
            running_length: running,
        };
        out.push(prev);
    }
    out[0].vector = if out.len() > 1 { out[1].vector } else { [0.0, 0.0] };
    out
}

fn outline(points: &[StrokePoint], o: &Options) -> Vec<V> {
    let size = o.size;
    if points.is_empty() || size <= 0.0 {
        return Vec::new();
    }
    let total = points[points.len() - 1].running_length;
    // Kein Ausdünnen an den Enden (taper = false in der Electron-Fassung).
    let taper_start = 0.0;
    let taper_end = 0.0;
    let min_distance = (size * o.smoothing).powi(2);
    let mut left: Vec<V> = Vec::new();
    let mut right: Vec<V> = Vec::new();

    let mut prev_pressure = {
        let mut acc = points[0].pressure;
        for p in points.iter().take(10) {
            let mut pr = p.pressure;
            if o.simulate_pressure {
                pr = simulate_pressure(acc, p.distance, size);
            }
            acc = (acc + pr) / 2.0;
        }
        acc
    };
    let mut radius = stroke_radius(size, o.thinning, points[points.len() - 1].pressure);
    let mut first_radius: Option<f64> = None;
    let mut prev_vector = points[0].vector;
    let mut prev_left = points[0].point;
    let mut prev_right = prev_left;
    let mut temp_left = prev_left;
    let mut temp_right = prev_right;
    let mut prev_sharp = false;

    for i in 0..points.len() {
        let mut pressure = points[i].pressure;
        let StrokePoint { point, vector, distance, running_length, .. } = points[i];
        let is_last = i == points.len() - 1;
        if !is_last && total - running_length < END_NOISE_THRESHOLD {
            continue;
        }
        if o.thinning != 0.0 {
            if o.simulate_pressure {
                pressure = simulate_pressure(prev_pressure, distance, size);
            }
            radius = stroke_radius(size, o.thinning, pressure);
        } else {
            radius = size / 2.0;
        }
        if first_radius.is_none() {
            first_radius = Some(radius);
        }
        let ts = if running_length < taper_start { 1.0 } else { 1.0 };
        let te = if total - running_length < taper_end { 1.0 } else { 1.0 };
        radius = (radius * f64::min(ts, te)).max(MIN_RADIUS);

        let next_vector = if !is_last { points[i + 1].vector } else { points[i].vector };
        let next_dpr = if !is_last { dpr(vector, next_vector) } else { 1.0 };
        let prev_dpr = dpr(vector, prev_vector);
        let is_sharp = prev_dpr < 0.0 && !prev_sharp;
        let next_sharp = next_dpr < 0.0;

        if is_sharp || next_sharp {
            let offset = mul(per(prev_vector), radius);
            let step = 1.0 / CORNER_CAP_SEGMENTS as f64;
            let mut t = 0.0;
            while t <= 1.0 {
                temp_left = rot_around(sub(point, offset), point, FIXED_PI * t);
                left.push(temp_left);
                temp_right = rot_around(add(point, offset), point, FIXED_PI * -t);
                right.push(temp_right);
                t += step;
            }
            prev_left = temp_left;
            prev_right = temp_right;
            if next_sharp {
                prev_sharp = true;
            }
            continue;
        }
        prev_sharp = false;

        if is_last {
            let offset = mul(per(vector), radius);
            left.push(sub(point, offset));
            right.push(add(point, offset));
            continue;
        }

        let offset = mul(per(lrp(next_vector, vector, next_dpr)), radius);
        temp_left = sub(point, offset);
        if i <= 1 || dist2(prev_left, temp_left) > min_distance {
            left.push(temp_left);
            prev_left = temp_left;
        }
        temp_right = add(point, offset);
        if i <= 1 || dist2(prev_right, temp_right) > min_distance {
            right.push(temp_right);
            prev_right = temp_right;
        }
        prev_pressure = pressure;
        prev_vector = vector;
    }

    let first: V = points[0].point;
    let last: V = if points.len() > 1 { points[points.len() - 1].point } else { add(points[0].point, [1.0, 1.0]) };
    let mut start_cap: Vec<V> = Vec::new();
    let mut end_cap: Vec<V> = Vec::new();

    if points.len() == 1 {
        // taper ist aus: immer ein Punkt.
        let r = first_radius.unwrap_or(radius);
        let start = prj(first, uni(per(sub(first, add(first, [1.0, 1.0])))), -r);
        let step = 1.0 / START_CAP_SEGMENTS as f64;
        let mut out = Vec::new();
        let mut t = step;
        while t <= 1.0 {
            out.push(rot_around(start, first, FIXED_PI * 2.0 * t));
            t += step;
        }
        return out;
    }
    if let Some(&r0) = right.first() {
        let step = 1.0 / START_CAP_SEGMENTS as f64;
        let mut t = step;
        while t <= 1.0 {
            start_cap.push(rot_around(r0, first, FIXED_PI * t));
            t += step;
        }
    }
    let direction = per(neg(points[points.len() - 1].vector));
    {
        let start = prj(last, direction, radius);
        let step = 1.0 / END_CAP_SEGMENTS as f64;
        let mut t = step;
        while t < 1.0 {
            end_cap.push(rot_around(start, last, FIXED_PI * 3.0 * t));
            t += step;
        }
    }
    right.reverse();
    let mut out = left;
    out.extend(end_cap);
    out.extend(right);
    out.extend(start_cap);
    out
}

pub fn get_stroke(points: &[[f64; 3]], o: &Options) -> Vec<V> {
    outline(&stroke_points(points, o), o)
}

/// Optionen wie in `canvas/ink.ts`.
pub fn options(size: f64, highlighter: bool, simulate: bool, last: bool) -> Options {
    if highlighter {
        Options { size, thinning: 0.0, smoothing: 0.6, streamline: 0.5, simulate_pressure: false, last }
    } else {
        Options { size, thinning: 0.62, smoothing: 0.52, streamline: 0.42, simulate_pressure: simulate, last }
    }
}

/// Liefert die Hardware echten Druck? Sonst schätzt perfect-freehand die Breite aus dem Tempo.
pub fn has_pressure_variance(flat: &[f64]) -> bool {
    let n = flat.len() / 3;
    if n < 4 {
        return false;
    }
    let first = flat[2];
    (0..n).any(|i| (flat[i * 3 + 2] - first).abs() > 0.02)
}

/// Umriss eines gespeicherten Strichs (flache Tripel) in Seitenkoordinaten.
pub fn stroke_outline(flat: &[f64], size: f64, highlighter: bool, last: bool) -> Vec<V> {
    let pts: Vec<[f64; 3]> = flat.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
    if pts.is_empty() {
        return Vec::new();
    }
    let simulate = !has_pressure_variance(flat);
    get_stroke(&pts, &options(size, highlighter, simulate, last))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dot_and_line() {
        let dot = stroke_outline(&[10.0, 10.0, 0.5], 4.0, false, true);
        assert!(dot.len() > 8);
        let line = stroke_outline(&[0.0, 0.0, 0.5, 50.0, 0.0, 0.5, 100.0, 0.0, 0.5], 4.0, false, true);
        assert!(line.len() > 20);
        assert!(line.iter().all(|p| p[0].is_finite() && p[1].is_finite()));
    }
}
