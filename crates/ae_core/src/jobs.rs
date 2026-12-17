//! Work spread over the machine's threads: the engine's job system, for
//! games too.
//!
//! With the `parallel` feature (which `aengine` turns on by default) these
//! run on a shared thread pool; without it, or in the browser, they run
//! one after another on the calling thread, with the same results. Each
//! function keeps the order of its items wherever order shows in the
//! result.
//!
//! ```
//! use ae_core::jobs;
//! // Squares, computed on several threads, in order.
//! let squares = jobs::map(&[1, 2, 3, 4], |x| x * x);
//! assert_eq!(squares, [1, 4, 9, 16]);
//!
//! // A buffer filled row by row (each job gets whole rows).
//! let mut image = vec![0u32; 64 * 48];
//! jobs::rows_mut(&mut image, 64, 8, |first_row, rows| {
//!     for (k, row) in rows.chunks_mut(64).enumerate() {
//!         row.fill((first_row + k) as u32);
//!     }
//! });
//! assert_eq!(image[64 * 47], 47);
//! ```

/// Threads work is spread over (1 without the `parallel` feature, or in
/// the browser).
pub fn threads() -> usize {
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    return rayon::current_num_threads();
    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    1
}

/// Whether jobs run on several threads.
pub fn parallel() -> bool {
    threads() > 1
}

/// Run `f` on every item, spread over the threads (in no set order).
pub fn for_each<T: Send>(items: Vec<T>, f: impl Fn(T) + Sync + Send) {
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    if items.len() > 1 {
        use rayon::prelude::*;
        items.into_par_iter().for_each(f);
        return;
    }
    items.into_iter().for_each(f);
}

/// `f` of every item, in the items' order.
pub fn map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync + Send) -> Vec<R> {
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    if items.len() > 1 {
        use rayon::prelude::*;
        return items.par_iter().map(f).collect();
    }
    items.iter().map(f).collect()
}

/// Split `data` (rows of `row_len` items) into jobs of `rows_per_job` rows
/// and run `f(first row, those rows)` on each. The last job may be
/// shorter; a `row_len` or `rows_per_job` of 0 counts as 1.
pub fn rows_mut<T: Send>(
    data: &mut [T],
    row_len: usize,
    rows_per_job: usize,
    f: impl Fn(usize, &mut [T]) + Sync + Send,
) {
    let per = rows_per_job.max(1);
    let chunk = per * row_len.max(1);
    let jobs: Vec<(usize, &mut [T])> = data.chunks_mut(chunk).enumerate().map(|(k, c)| (k * per, c)).collect();
    for_each(jobs, |(first, rows)| f(first, rows));
}

/// Run `a` and `b`, possibly at the same time; both results.
pub fn join<RA: Send, RB: Send>(a: impl FnOnce() -> RA + Send, b: impl FnOnce() -> RB + Send) -> (RA, RB) {
    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    return rayon::join(a, b);
    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    (a(), b())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn map_keeps_order_and_for_each_visits_all() {
        let items: Vec<u64> = (0..10_000).collect();
        assert_eq!(map(&items, |x| x * 3), items.iter().map(|x| x * 3).collect::<Vec<_>>());
        let sum = AtomicUsize::new(0);
        for_each(items.clone(), |x| {
            sum.fetch_add(x as usize, Ordering::Relaxed);
        });
        assert_eq!(sum.into_inner(), (0..10_000).sum::<usize>());
        assert!(map(&[] as &[u8], |x| *x).is_empty());
    }

    #[test]
    fn rows_cover_every_row_once() {
        let mut data = vec![usize::MAX; 7 * 23];
        rows_mut(&mut data, 7, 4, |first, rows| {
            assert_eq!(rows.len() % 7, 0);
            for (k, row) in rows.chunks_mut(7).enumerate() {
                row.fill(first + k);
            }
        });
        assert!(data.chunks(7).enumerate().all(|(y, row)| row.iter().all(|&v| v == y)));
        // Zero sizes don't loop forever or panic.
        rows_mut(&mut data, 0, 0, |_, _| {});
        assert_eq!(join(|| 1, || "b"), (1, "b"));
    }
}
