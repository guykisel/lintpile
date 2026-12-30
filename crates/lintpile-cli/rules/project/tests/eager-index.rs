fn lookup(items: &[u8], other: &[u8], i: usize, j: usize) {
    // ruleid: project/eager-index
    let _ = (!items.is_empty()).then_some(items[0]);
    // ruleid: project/eager-index
    let _ = (i < items.len()).then_some(items[i]);
    // ruleid: project/eager-index
    let _ = (2 < items.len()).then_some(items[2]);
    // ok: project/eager-index
    let _ = (next() < items.len()).then_some(items[next()]);
    // ok: project/eager-index
    let _ = (i < items.len()).then_some({ let i = 0; items[i] });
    // ok: project/eager-index
    let _ = (!items.is_empty()).then(|| items[0]);
    // ok: project/eager-index
    let _ = items.first().copied();
    // ok: project/eager-index
    let _ = items.get(i).copied();
    // ok: project/eager-index
    let _ = (!items.is_empty()).then_some(other[0]);
    // ok: project/eager-index
    let _ = (i < items.len()).then_some(other[i]);
    // ok: project/eager-index
    let _ = (i < items.len()).then_some(items[j]);
    // ok: project/eager-index
    let _ = (i < items.len()).then_some({ let items = [1]; items[0] });
    // ok: project/eager-index
    let _ = available.then_some(items[0]);
    // ok: project/eager-index
    let _ = (!next().is_empty()).then_some(next()[0]);
}
