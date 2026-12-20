use std::{
    io,
    time::{Duration, Instant},
};

pub(crate) fn measure_samples<const COUNT: usize>(
    mut sample: impl FnMut() -> io::Result<()>,
) -> io::Result<(Duration, Duration)> {
    let mut measured = [Duration::ZERO; COUNT];
    for elapsed in &mut measured {
        let started = Instant::now();
        sample()?;
        *elapsed = started.elapsed();
    }
    measured.sort_unstable();
    Ok((
        measured[COUNT / 2],
        measured[(COUNT * 95).div_ceil(100) - 1],
    ))
}
