/// The polyline `g` cut into pieces at most `piece` long; each piece starts where the last ended.
pub(super) fn split(g: &[[f64; 2]], piece: f64) -> Vec<Vec<[f64; 2]>> {
    let Some(&first) = g.first() else { return Vec::new() };
    let mut out = Vec::new();
    let mut cur = vec![first];
    let mut acc = 0.0;
    for w in g.windows(2) {
        let (mut a, b) = (w[0], w[1]);
        let mut seg = dist(a, b);
        while acc + seg > piece && seg > 0.0 {
            let t = ((piece - acc) / seg).clamp(0.0, 1.0);
            let m = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            cur.push(m);
            out.push(std::mem::replace(&mut cur, vec![m]));
            a = m;
            seg = dist(a, b);
            acc = 0.0;
        }
        cur.push(b);
        acc += seg;
    }
    out.push(cur);
    out
}

/// Ramer–Douglas–Peucker: drops points within `tol` of the line through their neighbours that
/// stay, keeping both ends.
pub(super) fn simplify(p: &[[f64; 2]], tol: f64) -> Vec<[f64; 2]> {
    let n = p.len();
    if n < 3 {
        return p.to_vec();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let tol2 = tol * tol;
    let mut stack = vec![(0usize, n - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (Some(&pa), Some(&pb)) = (p.get(a), p.get(b)) else { continue };
        let mut far = (0.0, a);
        for (k, q) in p.iter().enumerate().take(b).skip(a + 1) {
            let d2 = dist2_segment(*q, pa, pb);
            if d2 > far.0 {
                far = (d2, k);
            }
        }
        if far.0 > tol2 {
            if let Some(k) = keep.get_mut(far.1) {
                *k = true;
            }
            stack.push((a, far.1));
            stack.push((far.1, b));
        }
    }
    p.iter().zip(&keep).filter(|(_, k)| **k).map(|(q, _)| *q).collect()
}

/// Length of a polyline.
pub(super) fn length(p: &[[f64; 2]]) -> f64 {
    p.windows(2).map(|w| dist(w[0], w[1])).sum()
}

pub(super) fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub(super) fn dist2_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (vx, vy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = vx * vx + vy * vy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (dx, dy) = (p[0] - (a[0] + t * vx), p[1] - (a[1] + t * vy));
    dx * dx + dy * dy
}
