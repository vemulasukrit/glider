//! Work side by side on all cores. A person waits for the picture, so it is done at the usual priority.

use std::sync::atomic::{AtomicUsize, Ordering};

/// How many hands work at once.
pub fn hands() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 32)
}

/// Does `work` for 0..n and gives the results back in order. The order in which
/// the threads finish never shows in the result.
pub fn each<T: Send>(n: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let mut out: Vec<(usize, T)> = std::thread::scope(|s| {
        let team: Vec<_> = (0..hands().min(n.max(1)))
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= n {
                            return mine;
                        }
                        mine.push((i, work(i)));
                    }
                })
            })
            .collect();
        team.into_iter().flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    });
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| x.1).collect()
}

/// Cuts a picture into strips of rows and works on them side by side.
pub fn rows<T: Send>(px: &mut [T], wide: usize, rows_each: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let strips: Vec<_> = px.chunks_mut(wide * rows_each).map(|s| std::sync::Mutex::new(Some(s))).collect();
    each(strips.len(), |i| {
        let strip = strips[i].lock().ok().and_then(|mut s| s.take());
        if let Some(s) = strip {
            work(i * rows_each, s);
        }
    });
}

/// Says how long each step of the work took, when ARTIST_TIMES is set. For tuning only.
/// The second number is the work of all cores together: it stays the same when the PC is busy.
pub struct Watch(Option<(std::time::Instant, f32)>);

/// Seconds of work that this process has done on all cores so far.
#[cfg(windows)]
pub fn work_done() -> f32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(process: isize, made: *mut u64, gone: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    }
    let mut t = [0u64; 4];
    let [a, b, c, d] = &mut t;
    // SAFETY: four places for four times, each 8 bytes as the call wants them.
    unsafe { GetProcessTimes(GetCurrentProcess(), a, b, c, d) };
    (t[2] + t[3]) as f32 * 1e-7
}

#[cfg(not(windows))]
pub fn work_done() -> f32 {
    0.0
}

impl Watch {
    pub fn new() -> Watch {
        Watch(std::env::var_os("ARTIST_TIMES").map(|_| (std::time::Instant::now(), work_done())))
    }
    pub fn lap(&mut self, what: &str) {
        if let Some((t, w)) = &mut self.0 {
            let now = work_done();
            eprintln!("  {what}: {:.2} s, work {:.2} s", t.elapsed().as_secs_f32(), now - *w);
            (*t, *w) = (std::time::Instant::now(), now);
        }
    }
}
