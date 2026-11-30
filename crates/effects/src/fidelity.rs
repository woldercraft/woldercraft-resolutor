//! Deterministic rendered-frame comparison helpers for the fidelity corpus.

use crate::effectcraft_raster::Image;

/// How far a rendered frame is from its reference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameScore {
    /// Pixels compared (the frames' width × height).
    pub compared_pixels: usize,
    /// Mean absolute difference over every channel sample.
    pub mean_absolute_error: f64,
    /// Largest absolute difference of any channel sample.
    pub max_error: f32,
    /// Peak signal-to-noise ratio in dB (`f64::INFINITY` when frames match exactly).
    pub psnr_db: f64,
    /// Global structural similarity index (`0.0..=1.0`, `1.0` when identical).
    pub ssim: f64,
}

/// Pass/fail summary for one fidelity corpus test case.
#[derive(Clone, Debug, PartialEq)]
pub struct FidelityReport {
    pub case_name: String,
    pub score: FrameScore,
    pub passed: bool,
}

/// Whether `score` meets the configured PSNR, SSIM, and max-error thresholds.
pub fn check_thresholds(score: &FrameScore, min_psnr_db: f64, min_ssim: f64, max_abs_err: f32) -> bool {
    score.psnr_db >= min_psnr_db && score.ssim >= min_ssim && score.max_error <= max_abs_err
}

/// Compare two premultiplied rendered frames. A size mismatch is reported as an error instead of
/// silently producing a misleading score.
pub fn compare_frames(actual: &Image, reference: &Image) -> Result<FrameScore, String> {
    if actual.width != reference.width || actual.height != reference.height || actual.data.len() != reference.data.len() {
        return Err(format!("frame size mismatch: {}x{} vs {}x{}", actual.width, actual.height, reference.width, reference.height));
    }
    let mut sum = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut max = 0.0f32;
    let mut mu_a = 0.0f64;
    let mut mu_b = 0.0f64;
    for (a, b) in actual.data.iter().zip(&reference.data) {
        for (&x, &y) in a.iter().zip(b) {
            let error = (x - y).abs();
            // A NaN would make the mean NaN, which a `mean > tolerance` check reads as a pass.
            if !error.is_finite() {
                return Err("frame has a non-finite sample".into());
            }
            let e64 = f64::from(error);
            sum += e64;
            sum_sq += e64 * e64;
            max = max.max(error);
        }
        let la = 0.2126 * f64::from(a[0]) + 0.7152 * f64::from(a[1]) + 0.0722 * f64::from(a[2]);
        let lb = 0.2126 * f64::from(b[0]) + 0.7152 * f64::from(b[1]) + 0.0722 * f64::from(b[2]);
        mu_a += la;
        mu_b += lb;
    }
    let compared_pixels = actual.data.len();
    let samples = compared_pixels.saturating_mul(4).max(1) as f64;
    let n_px = compared_pixels.max(1) as f64;
    mu_a /= n_px;
    mu_b /= n_px;
    let (mut var_a, mut var_b, mut cov) = (0.0f64, 0.0f64, 0.0f64);
    for (a, b) in actual.data.iter().zip(&reference.data) {
        let da = (0.2126 * f64::from(a[0]) + 0.7152 * f64::from(a[1]) + 0.0722 * f64::from(a[2])) - mu_a;
        let db = (0.2126 * f64::from(b[0]) + 0.7152 * f64::from(b[1]) + 0.0722 * f64::from(b[2])) - mu_b;
        var_a += da * da;
        var_b += db * db;
        cov += da * db;
    }
    var_a /= n_px;
    var_b /= n_px;
    cov /= n_px;
    let c1 = 0.01 * 0.01;
    let c2 = 0.03 * 0.03;
    let ssim = ((2.0 * mu_a * mu_b + c1) * (2.0 * cov + c2)) / ((mu_a * mu_a + mu_b * mu_b + c1) * (var_a + var_b + c2));
    let mse = sum_sq / samples;
    let psnr_db = if mse <= 0.0 { f64::INFINITY } else { 10.0 * (1.0 / mse).log10() };
    Ok(FrameScore { compared_pixels, mean_absolute_error: sum / samples, max_error: max, psnr_db, ssim: ssim.clamp(-1.0, 1.0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_pixel_error_and_rejects_size_mismatch() {
        let mut actual = Image::filled(2, 1, [0.0, 0.0, 0.0, 1.0]);
        let reference = Image::filled(2, 1, [0.0, 0.0, 0.0, 1.0]);
        actual.data[1][0] = 0.5;
        let score = compare_frames(&actual, &reference).expect("same size");
        assert_eq!(score.compared_pixels, 2);
        assert!((score.mean_absolute_error - 0.0625).abs() < f64::EPSILON);
        assert_eq!(score.max_error, 0.5);
        assert!(compare_frames(&actual, &Image::new(1, 1)).is_err());
        actual.data[0][1] = f32::NAN;
        assert!(compare_frames(&actual, &reference).is_err(), "NaN is an error, not a pass");

        let exact = compare_frames(&reference, &reference).expect("identical");
        assert!(exact.psnr_db.is_infinite());
        assert!((exact.ssim - 1.0).abs() < 1e-9);
        assert!(check_thresholds(&exact, 35.0, 0.95, 0.01));
        assert!(!check_thresholds(&score, 40.0, 0.99, 0.1));
    }
}
