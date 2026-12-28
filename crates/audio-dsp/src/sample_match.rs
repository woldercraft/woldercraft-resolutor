//! Multi-sample audio pattern detection across a timeline buffer.
//!
//! [`find_sample_matches`] locates every occurrence of one or more reference audio clips inside a
//! target mono signal. Detection combines two gain-invariant measures at an internal ~8 kHz
//! analysis rate:
//!
//! 1. **Waveform NCC** — overlap-save FFT cross-correlation normalized by the sliding window's
//!    zero-mean standard deviation (exact for scaled, noisy or polarity-inverted copies, down to
//!    short ~20 ms transients).
//! 2. **Spectral-envelope NCC** — zero-mean normalized correlation over pre-emphasized 12-band log
//!    spectrogram patches, catching re-encoded or phase-shifted copies whose time-domain phase
//!    differs from the reference.

use crate::fft::Fft;
use crate::sync::decimate;

/// Target internal sample rate for pattern search (Hz).
const WORK_RATE: u32 = 8_000;
/// STFT window length at [`WORK_RATE`] (16 ms at 8 kHz).
const STFT_WIN: usize = 128;
/// STFT hop length at [`WORK_RATE`] (8 ms at 8 kHz).
const STFT_HOP: usize = 64;
/// Number of log-spaced spectral bands in `[1, STFT_WIN / 2)`.
const NUM_BANDS: usize = 12;
/// Bin boundaries (`STFT_WIN = 128` -> Nyquist bin 64) for the 12 log-spaced bands.
const BAND_EDGES: [(usize, usize); NUM_BANDS] = [
    (1, 2),
    (2, 3),
    (3, 5),
    (5, 7),
    (7, 10),
    (10, 14),
    (14, 19),
    (19, 26),
    (26, 35),
    (35, 45),
    (45, 55),
    (55, 64),
];

/// Tuning parameters for [`find_sample_matches`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchOptions {
    /// Minimum similarity score in `[0.05, 0.999]` required to report a match (default `0.70`).
    pub similarity: f32,
    /// When set, trims leading and trailing silence below this threshold (dBFS, relative-clamped to
    /// `-26 dB` below the sample's peak) from each reference sample before matching.
    pub trim_silence_db: Option<f32>,
}

impl Default for MatchOptions {
    fn default() -> Self {
        Self { similarity: 0.70, trim_silence_db: Some(-60.0) }
    }
}

/// One detected occurrence of a reference sample inside the target buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SampleMatch {
    /// Start sample index in the input `target` slice (at `sample_rate`).
    pub start: usize,
    /// Exclusive end sample index in the input `target` slice (at `sample_rate`).
    pub end: usize,
    /// Index of the matched sample in the `samples` slice passed to [`find_sample_matches`].
    pub sample_index: usize,
    /// Peak similarity score in `[0.0, 1.0]`.
    pub score: f32,
}

fn sanitize(x: &[f32]) -> Vec<f32> {
    x.iter().map(|&v| if v.is_finite() { v } else { 0.0 }).collect()
}

/// Trim dead leading/trailing silence from a reference waveform so surrounding padding in an
/// imported audio file does not dilute correlation or over-cut neighbouring dialogue.
pub fn trim_sample_edges(samples: &[f32], sample_rate: u32, floor_db: f32) -> (usize, usize) {
    if samples.is_empty() {
        return (0, 0);
    }
    let win = ((sample_rate.max(1) as usize) / 100).max(1);
    let n_wins = samples.len().div_ceil(win);
    let mut rms = Vec::with_capacity(n_wins);
    let mut peak_rms = 0.0f32;
    for chunk in samples.chunks(win) {
        let mean_sq = chunk.iter().map(|&v| if v.is_finite() { v * v } else { 0.0 }).sum::<f32>() / chunk.len().max(1) as f32;
        let r = mean_sq.sqrt();
        peak_rms = peak_rms.max(r);
        rms.push(r);
    }
    let abs_floor = 10.0f32.powf(floor_db.clamp(-120.0, -10.0) / 20.0);
    // Keep everything down to -26 dB below the sample's own peak (or `abs_floor`, whichever is louder).
    let gate = abs_floor.max(peak_rms * 0.05);
    let Some(first) = rms.iter().position(|&r| r >= gate) else {
        return (0, 0);
    };
    let last = rms.iter().rposition(|&r| r >= gate).unwrap_or(first);
    let start = (first * win).min(samples.len());
    let end = ((last + 1) * win).min(samples.len());
    (start, end.max(start))
}

/// Overlap-save linear cross-correlation: `out[k] = sum_{m=0}^{tpl.len()-1} tgt[k + m] * tpl[m]`
/// for `k in 0..=tgt.len() - tpl.len()`.
fn cross_correlate_valid(tgt: &[f32], tpl: &[f32]) -> Vec<f32> {
    let n = tgt.len();
    let m = tpl.len();
    if m == 0 || n < m {
        return Vec::new();
    }
    let out_len = n - m + 1;
    let fft_len = (2 * m).checked_next_power_of_two().unwrap_or(1 << 20).max(64);
    if fft_len < m + 1 {
        return Vec::new();
    }
    let step = fft_len - m + 1;
    let fft = Fft::new(fft_len);

    // Time-reversed template in `h_re[0..m]` so circular convolution at `m - 1 + offset` equals correlation.
    let mut h_re = vec![0.0f32; fft_len];
    let mut h_im = vec![0.0f32; fft_len];
    for (j, &v) in tpl.iter().rev().enumerate() {
        if let Some(slot) = h_re.get_mut(j) {
            *slot = v;
        }
    }
    fft.forward(&mut h_re, &mut h_im);

    let mut x_re = vec![0.0f32; fft_len];
    let mut x_im = vec![0.0f32; fft_len];
    let mut out = vec![0.0f32; out_len];
    let inv_n = 1.0 / fft_len as f32;

    let mut base = 0usize;
    while base < out_len {
        x_re.fill(0.0);
        x_im.fill(0.0);
        let copy_end = (base + fft_len).min(n);
        if let Some(src) = tgt.get(base..copy_end)
            && let Some(dst) = x_re.get_mut(..src.len())
        {
            dst.copy_from_slice(src);
        }
        fft.forward(&mut x_re, &mut x_im);
        for i in 0..fft_len {
            let (ar, ai) = (x_re[i], x_im[i]);
            let (br, bi) = (h_re[i], h_im[i]);
            x_re[i] = ar * br - ai * bi;
            x_im[i] = ar * bi + ai * br;
        }
        fft.inverse(&mut x_re, &mut x_im);

        let valid = step.min(out_len - base);
        for off in 0..valid {
            if let (Some(&val), Some(dst)) = (x_re.get(m - 1 + off), out.get_mut(base + off)) {
                *dst = val * inv_n;
            }
        }
        base += step;
    }
    out
}

/// Zero-mean normalized waveform cross-correlation `|r[k]|` in `[0, 1]`.
fn waveform_ncc(tgt: &[f32], ps: &[f64], ps2: &[f64], min_var_per_sample: f64, tpl: &[f32]) -> Vec<f32> {
    let n = tgt.len();
    let m = tpl.len();
    if m < 2 || n < m {
        return Vec::new();
    }
    let mean_y = tpl.iter().map(|&v| f64::from(v)).sum::<f64>() / m as f64;
    let mut y = Vec::with_capacity(m);
    let mut norm_sq = 0.0f64;
    for &v in tpl {
        let d = f64::from(v) - mean_y;
        norm_sq += d * d;
        y.push(d as f32);
    }
    if norm_sq < 1e-10 {
        return vec![0.0; n - m + 1];
    }
    let inv_norm = (1.0 / norm_sq.sqrt()) as f32;
    for v in &mut y {
        *v *= inv_norm;
    }

    let corr = cross_correlate_valid(tgt, &y);
    let min_var = (min_var_per_sample * m as f64).max(1e-10);
    let mut scores = vec![0.0f32; corr.len()];
    let inv_m = 1.0 / m as f64;
    for (k, &c) in corr.iter().enumerate() {
        let (Some(&s1), Some(&s0), Some(&q1), Some(&q0)) = (ps.get(k + m), ps.get(k), ps2.get(k + m), ps2.get(k)) else {
            continue;
        };
        let sum_x = s1 - s0;
        let var_x = (q1 - q0 - sum_x * sum_x * inv_m).max(0.0);
        if var_x >= min_var
            && let Some(dst) = scores.get_mut(k)
        {
            *dst = (f64::from(c.abs()) / var_x.sqrt()).clamp(0.0, 1.0) as f32;
        }
    }
    scores
}

struct SpecFeatures {
    /// Per-band time series (`bands[b][hop]`), frame-mean-removed log band energy on pre-emphasized audio.
    bands: [Vec<f32>; NUM_BANDS],
    /// Prefix sum of `sum_b bands[b][hop]^2` over `hop` (note per-frame band sum is 0 by construction).
    ps2: Vec<f64>,
    /// Raw frame energy before log, for gating silent regions.
    frame_energy: Vec<f32>,
    hops: usize,
}

fn compute_spec_features(sig: &[f32]) -> Option<SpecFeatures> {
    if sig.len() < STFT_WIN {
        return None;
    }
    let hops = (sig.len() - STFT_WIN) / STFT_HOP + 1;
    if hops == 0 {
        return None;
    }
    let fft = Fft::new(STFT_WIN);
    let hann: Vec<f32> = (0..STFT_WIN)
        .map(|i| {
            let phase = 2.0 * std::f64::consts::PI * i as f64 / STFT_WIN as f64;
            (0.5 - 0.5 * phase.cos()) as f32
        })
        .collect();

    let mut bands: [Vec<f32>; NUM_BANDS] = std::array::from_fn(|_| Vec::with_capacity(hops));
    let mut ps2 = Vec::with_capacity(hops + 1);
    ps2.push(0.0);
    let mut frame_energy = Vec::with_capacity(hops);
    let mut re = vec![0.0f32; STFT_WIN];
    let mut im = vec![0.0f32; STFT_WIN];

    for h in 0..hops {
        let base = h * STFT_HOP;
        let mut raw_e = 0.0f32;
        for i in 0..STFT_WIN {
            let cur = sig.get(base + i).copied().unwrap_or(0.0);
            let prev = if base + i > 0 { sig.get(base + i - 1).copied().unwrap_or(0.0) } else { cur };
            raw_e += cur * cur;
            // First-order pre-emphasis flattens natural -6 dB/octave speech/ambient spectral tilt.
            let pre = cur - 0.95 * prev;
            re[i] = pre * hann[i];
            im[i] = 0.0;
        }
        frame_energy.push(raw_e / STFT_WIN as f32);
        fft.forward(&mut re, &mut im);

        let mut row = [0.0f32; NUM_BANDS];
        let mut row_sum = 0.0f32;
        for (b, &(b0, b1)) in BAND_EDGES.iter().enumerate() {
            let mut e = 0.0f32;
            for k in b0..b1 {
                e += re[k] * re[k] + im[k] * im[k];
            }
            let bw = (b1 - b0).max(1) as f32;
            let lv = ((e / bw) + 1e-10).ln();
            row[b] = lv;
            row_sum += lv;
        }
        let mean = row_sum / NUM_BANDS as f32;
        let mut sq = 0.0f64;
        for (b, slot) in bands.iter_mut().enumerate() {
            let centered = row[b] - mean;
            sq += f64::from(centered) * f64::from(centered);
            slot.push(centered);
        }
        let prev_ps2 = ps2.last().copied().unwrap_or(0.0);
        ps2.push(prev_ps2 + sq);
    }

    Some(SpecFeatures { bands, ps2, frame_energy, hops })
}

/// Phase-invariant spectral correlation at hop resolution, mapped onto sample lags `0..out_len`.
fn spectral_ncc(tgt_spec: &SpecFeatures, min_frame_e: f32, tpl: &[f32], out_len: usize) -> Option<Vec<f32>> {
    let tpl_spec = compute_spec_features(tpl)?;
    // Require at least 4 STFT hops (~32 ms at 8 kHz) so the patch has meaningful time-frequency structure.
    if tpl_spec.hops < 4 || tgt_spec.hops < tpl_spec.hops {
        return None;
    }
    let mh = tpl_spec.hops;
    let nh = tgt_spec.hops;
    let hop_out = nh - mh + 1;

    // Template rows are already zero-mean per frame (`sum_b tpl_spec.bands[b][t] == 0`), so total mean is 0.
    let norm_y_sq = tpl_spec.ps2.get(mh).copied().unwrap_or(0.0);
    if norm_y_sq < 1e-6 {
        return None;
    }
    let inv_norm_y = (1.0 / norm_y_sq.sqrt()) as f32;

    let mut corr_sum = vec![0.0f32; hop_out];
    for b in 0..NUM_BANDS {
        let y_band: Vec<f32> = tpl_spec.bands[b].iter().map(|&v| v * inv_norm_y).collect();
        let c = cross_correlate_valid(&tgt_spec.bands[b], &y_band);
        for (dst, &val) in corr_sum.iter_mut().zip(&c) {
            *dst += val;
        }
    }

    // Energy prefix sum on target hops so silent spans never score high.
    let mut e_ps = Vec::with_capacity(nh + 1);
    e_ps.push(0.0f64);
    for &e in &tgt_spec.frame_energy {
        let last = e_ps.last().copied().unwrap_or(0.0);
        e_ps.push(last + f64::from(e));
    }

    let mut hop_scores = vec![0.0f32; hop_out];
    for h in 0..hop_out {
        let mean_e = (e_ps.get(h + mh).copied().unwrap_or(0.0) - e_ps.get(h).copied().unwrap_or(0.0)) / mh as f64;
        if mean_e < f64::from(min_frame_e) {
            continue;
        }
        let var_x = (tgt_spec.ps2.get(h + mh).copied().unwrap_or(0.0) - tgt_spec.ps2.get(h).copied().unwrap_or(0.0)).max(0.0);
        if var_x < 1e-4 {
            continue;
        }
        if let Some(dst) = hop_scores.get_mut(h) {
            *dst = (f64::from(corr_sum[h]) / var_x.sqrt()).clamp(0.0, 1.0) as f32;
        }
    }

    // Linearly interpolate hop scores onto sample lags.
    let mut sample_scores = vec![0.0f32; out_len];
    for (k, dst) in sample_scores.iter_mut().enumerate() {
        let hf = k as f32 / STFT_HOP as f32;
        let h0 = (hf as usize).min(hop_out.saturating_sub(1));
        let h1 = (h0 + 1).min(hop_out.saturating_sub(1));
        let frac = (hf - h0 as f32).clamp(0.0, 1.0);
        let s0 = hop_scores.get(h0).copied().unwrap_or(0.0);
        let s1 = hop_scores.get(h1).copied().unwrap_or(s0);
        *dst = s0 + (s1 - s0) * frac;
    }
    Some(sample_scores)
}

/// Greedily pick non-overlapping local maxima above `threshold`, separated by at least `min_sep`.
fn pick_peaks(scores: &[f32], threshold: f32, min_sep: usize) -> Vec<(usize, f32)> {
    if scores.is_empty() {
        return Vec::new();
    }
    let min_sep = min_sep.max(1);
    let mut cands: Vec<(usize, f32)> = Vec::new();
    let n = scores.len();
    let mut i = 0usize;
    while i < n {
        let s = scores[i];
        if s < threshold {
            i += 1;
            continue;
        }
        let prev = if i > 0 { scores[i - 1] } else { f32::NEG_INFINITY };
        if s < prev {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < n && (scores[j + 1] - s).abs() <= 1e-6 {
            j += 1;
        }
        let next = if j + 1 < n { scores[j + 1] } else { f32::NEG_INFINITY };
        if s >= next {
            cands.push((i + (j - i) / 2, s));
        }
        i = j + 1;
    }

    cands.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut chosen: Vec<(usize, f32)> = Vec::new();
    for (idx, score) in cands {
        if chosen.iter().all(|&(c_idx, _)| idx.abs_diff(c_idx) >= min_sep) {
            chosen.push((idx, score));
        }
    }
    chosen.sort_by_key(|&(idx, _)| idx);
    chosen
}

/// Find every occurrence of any waveform in `samples` inside `target` (both mono at `sample_rate`).
///
/// Returned [`SampleMatch`] spans use sample indices into `target` and are sorted by `(start, end)`.
pub fn find_sample_matches(target: &[f32], samples: &[&[f32]], sample_rate: u32, options: &MatchOptions) -> Vec<SampleMatch> {
    if target.is_empty() || samples.is_empty() || sample_rate == 0 {
        return Vec::new();
    }
    let threshold = options.similarity.clamp(0.05, 0.999);
    let factor = ((sample_rate as usize) / (WORK_RATE as usize)).max(1);
    let eff_rate = (sample_rate / factor as u32).max(1);
    let min_tpl_len = ((eff_rate as usize) / 50).max(8); // >= ~20 ms

    let clean_target = sanitize(target);
    let tgt = decimate(&clean_target, factor);
    if tgt.len() < min_tpl_len {
        return Vec::new();
    }

    // Prefix sums of target and target^2 for O(1) window variance queries + adaptive silence floor.
    let mut ps = Vec::with_capacity(tgt.len() + 1);
    let mut ps2 = Vec::with_capacity(tgt.len() + 1);
    ps.push(0.0f64);
    ps2.push(0.0f64);
    let mut s1 = 0.0f64;
    let mut s2 = 0.0f64;
    for &v in &tgt {
        let fv = f64::from(v);
        s1 += fv;
        s2 += fv * fv;
        ps.push(s1);
        ps2.push(s2);
    }

    // Peak short-term energy in target so near-silent room tone (-60 dB below peak) never false-matches.
    let probe_w = ((eff_rate as usize) / 20).max(1).min(tgt.len());
    let mut peak_mean_sq = 0.0f64;
    for k in (0..=tgt.len() - probe_w).step_by((probe_w / 2).max(1)) {
        let ms = (ps2[k + probe_w] - ps2[k]) / probe_w as f64;
        peak_mean_sq = peak_mean_sq.max(ms);
    }
    let min_var_per_sample = (peak_mean_sq * 1e-6).max(1e-9);
    let tgt_spec = compute_spec_features(&tgt);

    let mut matches = Vec::new();

    for (sample_index, raw_sample) in samples.iter().enumerate() {
        if raw_sample.is_empty() {
            continue;
        }
        let clean_sample = sanitize(raw_sample);
        let trimmed = if let Some(db) = options.trim_silence_db {
            let (a, b) = trim_sample_edges(&clean_sample, sample_rate, db);
            clean_sample.get(a..b).unwrap_or(&[])
        } else {
            clean_sample.as_slice()
        };
        if trimmed.is_empty() {
            continue;
        }
        let tpl = decimate(trimmed, factor);
        let m = tpl.len();
        if m < min_tpl_len || m > tgt.len() {
            continue;
        }

        let mut scores = waveform_ncc(&tgt, &ps, &ps2, min_var_per_sample, &tpl);
        if scores.is_empty() {
            continue;
        }

        if let Some(ref ts) = tgt_spec
            && let Some(spec_scores) = spectral_ncc(ts, min_var_per_sample as f32, &tpl, scores.len())
        {
            for (w, &sp) in scores.iter_mut().zip(&spec_scores) {
                *w = w.max(sp);
            }
        }

        let min_sep = (m * 3 / 4).max(1);
        for (k, score) in pick_peaks(&scores, threshold, min_sep) {
            let start = (k * factor).min(target.len());
            let end = (start + trimmed.len()).min(target.len());
            if end > start {
                matches.push(SampleMatch { start, end, sample_index, score });
            }
        }
    }

    matches.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.end.cmp(&b.end)));
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chirp(sr: u32, dur_s: f32, f0: f32, f1: f32) -> Vec<f32> {
        let n = (sr as f32 * dur_s) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let phase = 2.0 * std::f32::consts::PI * (f0 * t + 0.5 * (f1 - f0) * t * t / dur_s);
                0.6 * phase.sin()
            })
            .collect()
    }

    fn beep(sr: u32, dur_s: f32, freq: f32) -> Vec<f32> {
        let n = (sr as f32 * dur_s) as usize;
        (0..n).map(|i| 0.5 * (2.0 * std::f32::consts::PI * freq * (i as f32 / sr as f32)).sin()).collect()
    }

    #[test]
    fn finds_multiple_samples_across_volume_polarity_and_noise() {
        let sr = 48_000u32;
        let sfx_a = chirp(sr, 0.25, 400.0, 1800.0);
        let sfx_b = beep(sr, 0.20, 1000.0);

        // 4-second timeline with mild deterministic background noise
        let total = sr as usize * 4;
        let mut target: Vec<f32> = (0..total)
            .map(|i| {
                let n = ((i as u64).wrapping_mul(6364136223846793005).wrapping_add(1) >> 33) as f32 / (u32::MAX as f32) - 0.5;
                n * 0.03
            })
            .collect();

        // Place sfx_a at 0.5s (quieter, 0.25x), sfx_b at 1.6s (inverted polarity, -0.8x), sfx_a again at 2.8s (louder, 1.4x)
        let p1 = (0.5 * sr as f32) as usize;
        for (i, &v) in sfx_a.iter().enumerate() {
            target[p1 + i] += 0.25 * v;
        }
        let p2 = (1.6 * sr as f32) as usize;
        for (i, &v) in sfx_b.iter().enumerate() {
            target[p2 + i] -= 0.8 * v;
        }
        let p3 = (2.8 * sr as f32) as usize;
        for (i, &v) in sfx_a.iter().enumerate() {
            target[p3 + i] += 1.4 * v;
        }

        let hits = find_sample_matches(&target, &[&sfx_a, &sfx_b], sr, &MatchOptions { similarity: 0.75, ..Default::default() });
        assert_eq!(hits.len(), 3, "hits: {hits:?}");

        let tol = (sr / 50) as usize; // 20 ms tolerance
        assert_eq!(hits[0].sample_index, 0);
        assert!(hits[0].start.abs_diff(p1) <= tol, "hit 0 start {} vs {p1}", hits[0].start);
        assert_eq!(hits[1].sample_index, 1);
        assert!(hits[1].start.abs_diff(p2) <= tol, "hit 1 start {} vs {p2}", hits[1].start);
        assert_eq!(hits[2].sample_index, 0);
        assert!(hits[2].start.abs_diff(p3) <= tol, "hit 2 start {} vs {p3}", hits[2].start);
    }

    #[test]
    fn phase_shifted_copy_still_matches_via_spectral_envelope() {
        let sr = 48_000u32;
        let sfx = chirp(sr, 0.30, 300.0, 2200.0);
        // Pass through a first-order all-pass filter H(z) = (a + z^-1)/(1 + a z^-1) to scramble waveform phase
        let a = 0.7f32;
        let mut warped = Vec::with_capacity(sfx.len());
        let (mut x1, mut y1) = (0.0f32, 0.0f32);
        for &x in &sfx {
            let y = a * x + x1 - a * y1;
            x1 = x;
            y1 = y;
            warped.push(y);
        }

        let mut target = vec![0.0f32; sr as usize * 2];
        let at = (0.7 * sr as f32) as usize;
        target[at..at + warped.len()].copy_from_slice(&warped);

        let hits = find_sample_matches(&target, &[&sfx], sr, &MatchOptions { similarity: 0.70, ..Default::default() });
        assert_eq!(hits.len(), 1, "expected 1 spectral match, got {hits:?}");
        assert!(hits[0].start.abs_diff(at) <= (sr / 25) as usize);
    }

    #[test]
    fn unrelated_audio_and_hostile_inputs_do_not_false_match_or_panic() {
        let sr = 48_000u32;
        let sfx = chirp(sr, 0.25, 500.0, 2500.0);
        let other = beep(sr, 2.0, 220.0);
        let hits = find_sample_matches(&other, &[&sfx], sr, &MatchOptions { similarity: 0.70, ..Default::default() });
        assert!(hits.is_empty(), "unexpected false match: {hits:?}");

        // Hostile NaNs, Infs, empty slices, zero sample rate
        let hostile = vec![f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0];
        assert!(find_sample_matches(&hostile, &[&hostile], 0, &MatchOptions::default()).is_empty());
        assert!(find_sample_matches(&hostile, &[&sfx], sr, &MatchOptions::default()).is_empty());
    }
}
