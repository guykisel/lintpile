fn scan(items: &[Item], other: &[Item], width: usize) {
    // ruleid: project/window-pair
    let _ = items.windows(2).any(|pair| pair[0] == pair[1]);
    // ruleid: project/window-pair
    let _ = items.windows(2).all(|p| p[0] != p[1]);
    // ruleid: project/window-pair
    let _ = items.windows(2).any(|p| conflict(p[0].span, p[1].span));
    // ok: project/window-pair
    let _ = items.array_windows().any(|[a, b]| a == b);
    // ok: project/window-pair
    let _ = items.windows(3).any(|p| p[0] == p[1]);
    // ok: project/window-pair
    let _ = items.windows(width).any(|p| p[0] == p[1]);
    // ok: project/window-pair
    let _ = items.windows(2).any(|p| p[0] == other[1]);
    // ok: project/window-pair
    let _ = items.windows(2).any(|p| other[0] == p[1]);
    // ok: project/window-pair
    let _ = items.windows(2).any(|p| other[0] == other[1]);
    // ok: project/window-pair
    let _ = items.windows(2).any(|p| { let p = other; p[0] == p[1] });
    // ok: project/window-pair
    let _ = items.windows(2).any(|p| test(p[0], |p| p[1]));
    // ok: project/window-pair
    let _ = items.windows(2).map(|p| (p[0], p[1]));
}
