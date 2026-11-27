// Work on rows of a picture (or of any values) in bands of whole rows, on every
// core when there is enough of it: the colour and the look effects use it.

/// Runs `f` on bands of whole rows `line` values long (each with the number of
/// its first row); in parallel when `big`.
pub(super) fn in_bands<T: Send>(data: &mut [T], line: usize, big: bool, f: impl Fn(usize, &mut [T]) + Sync) {
    let line = line.max(1);
    let rows = data.len() / line;
    let threads = if big { std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) } else { 1 };
    if threads == 1 || rows < threads {
        return f(0, data);
    }
    let per = rows.div_ceil(threads);
    std::thread::scope(|s| {
        for (k, band) in data.chunks_mut(per * line).enumerate() {
            let f = &f;
            s.spawn(move || f(k * per, band));
        }
    });
}
