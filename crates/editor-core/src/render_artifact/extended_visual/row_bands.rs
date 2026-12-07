//! Deterministic row-band parallelism for per-pixel raster passes.
//!
//! Every pass that uses these helpers computes each output pixel from
//! read-only inputs only, so splitting the rows into contiguous bands and
//! running the bands on scoped threads produces bit-identical results to a
//! serial row-major loop. Failures are reported in row-major order, so the
//! first error a serial loop would return is the error returned here.

/// Rows below this count are processed on the calling thread; spawning
/// threads costs more than it saves for small layers such as text glyphs.
const MIN_PARALLEL_PIXELS: usize = 64 * 1024;
/// Upper bound on scoped worker threads for one pass.
const MAX_WORKERS: usize = 16;

fn worker_count(pixels: usize, rows: usize) -> usize {
    if pixels < MIN_PARALLEL_PIXELS || rows < 2 {
        return 1;
    }
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, MAX_WORKERS)
        .min(rows)
}

/// Runs `pass(first_row, band)` over contiguous row bands of `data`, where
/// each row holds `width * per_pixel` elements. Returns the first error in
/// row-major order.
pub(super) fn try_for_each_band<T, E>(
    data: &mut [T],
    width: usize,
    per_pixel: usize,
    pass: impl Fn(usize, &mut [T]) -> Result<(), E> + Sync,
) -> Result<(), E>
where
    T: Send,
    E: Send,
{
    let row_len = width * per_pixel;
    if row_len == 0 || data.is_empty() {
        return Ok(());
    }
    let rows = data.len() / row_len;
    let workers = worker_count(width * rows, rows);
    if workers == 1 {
        return pass(0, data);
    }
    let rows_per_band = rows.div_ceil(workers);
    let pass = &pass;
    std::thread::scope(|scope| {
        let handles = data
            .chunks_mut(rows_per_band * row_len)
            .enumerate()
            .map(|(band, chunk)| scope.spawn(move || pass(band * rows_per_band, chunk)))
            .collect::<Vec<_>>();
        // Join every band before reporting, then report in row-major order.
        let results = handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|p| std::panic::resume_unwind(p))
            })
            .collect::<Vec<_>>();
        results.into_iter().collect()
    })
}

/// Infallible variant of [`try_for_each_band`].
pub(super) fn for_each_band<T: Send>(
    data: &mut [T],
    width: usize,
    per_pixel: usize,
    pass: impl Fn(usize, &mut [T]) + Sync,
) {
    let _ =
        try_for_each_band::<T, std::convert::Infallible>(data, width, per_pixel, |row, band| {
            pass(row, band);
            Ok(())
        });
}

/// Runs `pass(first_row, pixels_band, bytes_band)` over matching row bands
/// of a pixel slice and its packed output bytes.
pub(super) fn for_each_paired_band<P: Sync, B: Send>(
    pixels: &[P],
    bytes: &mut [B],
    width: usize,
    bytes_per_pixel: usize,
    pass: impl Fn(&[P], &mut [B]) + Sync,
) {
    if width == 0 || pixels.is_empty() {
        return;
    }
    let rows = pixels.len() / width;
    let workers = worker_count(pixels.len(), rows);
    if workers == 1 {
        pass(pixels, bytes);
        return;
    }
    let rows_per_band = rows.div_ceil(workers);
    let pass = &pass;
    std::thread::scope(|scope| {
        for (source, target) in pixels
            .chunks(rows_per_band * width)
            .zip(bytes.chunks_mut(rows_per_band * width * bytes_per_pixel))
        {
            scope.spawn(move || pass(source, target));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_cover_every_row_once_in_order() {
        let (width, rows) = (300, 517);
        let mut data = vec![0_u32; width * rows];
        for_each_band(&mut data, width, 1, |first_row, band| {
            for (i, value) in band.iter_mut().enumerate() {
                *value = (first_row * width + i) as u32;
            }
        });
        assert!(data.iter().enumerate().all(|(i, v)| *v as usize == i));
    }

    #[test]
    fn first_error_is_reported_in_row_major_order() {
        let (width, rows) = (512, 512);
        let mut data = vec![0_u8; width * rows];
        let error = try_for_each_band(&mut data, width, 1, |first_row, band| {
            for row in 0..band.len() / width {
                let y = first_row + row;
                if y == 100 || y == 400 {
                    return Err(y);
                }
            }
            Ok(())
        });
        assert_eq!(error, Err(100));
    }

    #[test]
    fn paired_bands_match_serial_output() {
        let (width, rows) = (640, 333);
        let pixels = (0..width * rows).map(|i| i as u32).collect::<Vec<_>>();
        let mut bytes = vec![0_u8; pixels.len() * 4];
        for_each_paired_band(&pixels, &mut bytes, width, 4, |source, target| {
            for (p, out) in source.iter().zip(target.chunks_exact_mut(4)) {
                out.copy_from_slice(&p.to_le_bytes());
            }
        });
        let serial = pixels
            .iter()
            .flat_map(|p| p.to_le_bytes())
            .collect::<Vec<_>>();
        assert_eq!(bytes, serial);
    }
}
