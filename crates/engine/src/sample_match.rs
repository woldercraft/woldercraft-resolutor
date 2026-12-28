//! Match Audio Sample: detect occurrences of one or more reference sounds (from external files,
//! timeline clips, or project items) across a sequence or selected clips, and either cut & group
//! the matched segments, lift them, or ripple-delete them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use filmcraft_audio_dsp::sample_match::{MatchOptions, find_sample_matches};
use filmcraft_audio_dsp::sync::mixdown;
use filmcraft_edit::EditCtx;
use filmcraft_media::SharedSource;
use filmcraft_project::{ClipId, ItemId, Sequence, Track, TrackId};
use filmcraft_time::{TICKS_PER_SECOND, Tick, TimeRange, format_timecode_frames};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{EngineError, Result, Session};

/// Internal mono sample rate used when decoding reference samples and sequence audio for matching.
pub const MATCH_SAMPLE_RATE: u32 = 16_000;
/// Default similarity threshold (`0.70` = 70%).
pub const DEFAULT_SIMILARITY: f32 = 0.70;
/// Default pre-match padding in frames.
pub const DEFAULT_PRE_PAD_FRAMES: usize = 1;
/// Default post-match padding in frames.
pub const DEFAULT_POST_PAD_FRAMES: usize = 1;
/// Longest reference sample decoded (30 seconds).
const MAX_SAMPLE_SECONDS: i64 = 30;
/// Longest sequence span analyzed in one pass (60 minutes).
const MAX_TARGET_SECONDS: i64 = 60 * 60;

/// User preferences for Match Audio Sample (`Sequence ▸ Match Audio Sample…` and `Clip ▸ Audio Options ▸ Match Audio Sample…`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SampleMatchPrefs {
    pub similarity: f32,
    pub pre_pad: usize,
    pub post_pad: usize,
    /// `"cutAndGroup"`, `"rippleDelete"`, or `"lift"`.
    pub action: String,
    /// `"all"` (video + audio) or `"audio"` (audio tracks only).
    pub tracks: String,
    #[serde(default)]
    pub preview_scope: Option<String>,
}

impl Default for SampleMatchPrefs {
    fn default() -> Self {
        Self {
            similarity: DEFAULT_SIMILARITY,
            pre_pad: DEFAULT_PRE_PAD_FRAMES,
            post_pad: DEFAULT_POST_PAD_FRAMES,
            action: "cutAndGroup".to_string(),
            tracks: "all".to_string(),
            preview_scope: None,
        }
    }
}

/// Action taken on detected sample ranges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchAction {
    CutAndGroup,
    RippleDelete,
    Lift,
}

impl MatchAction {
    pub fn parse(s: Option<&str>) -> Self {
        match s.unwrap_or("cutAndGroup") {
            "rippleDelete" | "remove" | "ripple" | "extract" => Self::RippleDelete,
            "lift" | "clear" => Self::Lift,
            _ => Self::CutAndGroup,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::CutAndGroup => "cutAndGroup",
            Self::RippleDelete => "rippleDelete",
            Self::Lift => "lift",
        }
    }
}

/// Which tracks are affected by `CutAndGroup` and `Lift`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchTracks {
    All,
    AudioOnly,
}

impl MatchTracks {
    pub fn parse(s: Option<&str>) -> Self {
        match s.unwrap_or("all") {
            "audio" | "audioOnly" => Self::AudioOnly,
            _ => Self::All,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::AudioOnly => "audio",
        }
    }
}

/// A single reference audio sample source.
#[derive(Clone, Debug, PartialEq)]
pub enum SampleSpec {
    File {
        path: String,
        label: String,
    },
    Clip {
        clip: Option<ClipId>,
        item: Option<ItemId>,
        source_in: Option<Tick>,
        duration: Option<Tick>,
        speed: f64,
        reverse: bool,
        label: String,
    },
    Item {
        item: ItemId,
        source_in: Option<Tick>,
        duration: Option<Tick>,
        label: String,
    },
}

fn file_basename(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string()
}

/// Build a UI-friendly JSON sample descriptor for an external audio/video file, verifying that it
/// contains an audio stream.
pub fn sample_ref_from_file(s: &Session, path: &str) -> Result<Value> {
    let src = s
        .media
        .probe_file(path, s.services.as_ref())
        .map_err(|e| EngineError::Other(format!("{}: {e}", file_basename(path))))?;
    if !src.info().has_audio() {
        return Err(EngineError::Other(format!("{} has no audio stream", file_basename(path))));
    }
    let dur_s = src.info().duration.0 as f64 / TICKS_PER_SECOND as f64;
    let label = if dur_s > 0.0 {
        format!("{} ({dur_s:.2}s)", file_basename(path))
    } else {
        file_basename(path)
    };
    Ok(json!({
        "kind": "file",
        "path": path,
        "label": label,
    }))
}

/// Build UI-friendly JSON sample descriptors from the current Timeline selection (falling back to
/// the Project panel selection when no timeline clips are selected).
pub fn sample_refs_from_selection(s: &Session) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(q) = s.active_sequence()
        && !s.state.selection.is_empty()
    {
        let mut seen_links: HashSet<u64> = HashSet::new();
        let mut seen_clips: HashSet<ClipId> = HashSet::new();
        let fps = q.settings.frame_rate;

        for &cid in &s.state.selection {
            if !seen_clips.insert(cid) {
                continue;
            }
            let Some((_, picked)) = q.find_item(cid) else { continue };
            if let Some(l) = picked.link
                && !seen_links.insert(l)
            {
                continue;
            }
            // Prefer the audio track item when a linked video clip was clicked.
            let target_item = if q.audio_tracks.iter().any(|t| t.items.iter().any(|i| i.id == picked.id)) {
                picked
            } else if let Some(l) = picked.link {
                q.audio_tracks
                    .iter()
                    .flat_map(|t| t.items.iter())
                    .find(|i| i.link == Some(l))
                    .unwrap_or(picked)
            } else {
                picked
            };
            seen_clips.insert(target_item.id);

            let Some(src) = s.source(target_item.item) else { continue };
            if !src.info().has_audio() {
                continue;
            }
            let tc = format_timecode_frames(fps.frame_at(target_item.start), fps, q.settings.drop_frame);
            let dur_s = target_item.duration.0 as f64 / TICKS_PER_SECOND as f64;
            let name = if target_item.name.is_empty() {
                s.project.item(target_item.item).map(|it| it.name.as_str()).unwrap_or("Clip")
            } else {
                target_item.name.as_str()
            };
            let label = format!("{name} @ {tc} ({dur_s:.2}s)");
            out.push(json!({
                "kind": "clip",
                "clip": target_item.id.0,
                "item": target_item.item.0,
                "sourceIn": target_item.source_in.0,
                "duration": target_item.duration.0,
                "speed": target_item.speed,
                "reverse": target_item.reverse,
                "label": label,
            }));
        }
        if !out.is_empty() {
            return out;
        }
    }

    for &iid in &s.state.project_selection {
        let Some(it) = s.project.item(iid) else { continue };
        let Some(src) = s.source(iid) else { continue };
        if !src.info().has_audio() {
            continue;
        }
        let (source_in, duration) = match &it.kind {
            filmcraft_project::ItemKind::Media(m) => {
                let a = m.mark_in.unwrap_or(Tick::ZERO);
                let b = m.mark_out.unwrap_or(src.info().duration);
                (a, (b - a).max(Tick::ZERO))
            }
            filmcraft_project::ItemKind::Subclip { range, .. } => (Tick::ZERO, range.duration),
            _ => continue,
        };
        if duration <= Tick::ZERO {
            continue;
        }
        let dur_s = duration.0 as f64 / TICKS_PER_SECOND as f64;
        out.push(json!({
            "kind": "item",
            "item": iid.0,
            "sourceIn": source_in.0,
            "duration": duration.0,
            "label": format!("{} ({dur_s:.2}s)", it.name),
        }));
    }
    out
}

/// Parse sample specifications from command parameters (`samples`, `paths`, `path`, `sampleClips`, `sampleItems`).
pub fn parse_sample_specs(p: &Value) -> Vec<SampleSpec> {
    let mut specs = Vec::new();

    if let Some(arr) = p.get("samples").and_then(Value::as_array) {
        for entry in arr {
            if let Some(path) = entry.as_str() {
                if !path.is_empty() {
                    specs.push(SampleSpec::File { path: path.to_string(), label: file_basename(path) });
                }
                continue;
            }
            let kind = entry.get("kind").and_then(Value::as_str).unwrap_or("");
            if kind == "file" || (kind.is_empty() && entry.get("path").is_some()) {
                if let Some(path) = entry.get("path").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    let label = entry.get("label").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| file_basename(path));
                    specs.push(SampleSpec::File { path: path.to_string(), label });
                }
            } else if kind == "item" {
                if let Some(id) = entry.get("item").and_then(Value::as_u64).map(ItemId) {
                    let source_in = entry.get("sourceIn").and_then(Value::as_i64).map(Tick);
                    let duration = entry.get("duration").and_then(Value::as_i64).map(Tick);
                    let label = entry.get("label").and_then(Value::as_str).unwrap_or("Item").to_string();
                    specs.push(SampleSpec::Item { item: id, source_in, duration, label });
                }
            } else if kind == "clip" || entry.get("clip").is_some() || entry.get("item").is_some() {
                let clip = entry.get("clip").and_then(Value::as_u64).map(ClipId);
                let item = entry.get("item").and_then(Value::as_u64).map(ItemId);
                let source_in = entry.get("sourceIn").and_then(Value::as_i64).map(Tick);
                let duration = entry.get("duration").and_then(Value::as_i64).map(Tick);
                let speed = entry.get("speed").and_then(Value::as_f64).unwrap_or(1.0);
                let reverse = entry.get("reverse").and_then(Value::as_bool).unwrap_or(false);
                let label = entry.get("label").and_then(Value::as_str).unwrap_or("Clip").to_string();
                if clip.is_some() || item.is_some() {
                    specs.push(SampleSpec::Clip { clip, item, source_in, duration, speed, reverse, label });
                }
            }
        }
    }

    if let Some(path) = p.get("path").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        specs.push(SampleSpec::File { path: path.to_string(), label: file_basename(path) });
    }
    if let Some(paths) = p.get("paths").and_then(Value::as_array) {
        for v in paths.iter().filter_map(Value::as_str).filter(|s| !s.is_empty()) {
            specs.push(SampleSpec::File { path: v.to_string(), label: file_basename(v) });
        }
    }
    if let Some(clips) = p.get("sampleClips").and_then(Value::as_array) {
        for id in clips.iter().filter_map(Value::as_u64).map(ClipId) {
            specs.push(SampleSpec::Clip {
                clip: Some(id),
                item: None,
                source_in: None,
                duration: None,
                speed: 1.0,
                reverse: false,
                label: format!("Clip {}", id.0),
            });
        }
    }
    if let Some(items) = p.get("sampleItems").and_then(Value::as_array) {
        for id in items.iter().filter_map(Value::as_u64).map(ItemId) {
            specs.push(SampleSpec::Item { item: id, source_in: None, duration: None, label: format!("Item {}", id.0) });
        }
    }

    specs
}

fn decode_source_mono(src: &SharedSource, start_tick: Tick, media_dur: Tick, rate: u32) -> Result<Vec<f32>> {
    if !src.info().has_audio() {
        return Err(EngineError::Other("sample has no audio stream".into()));
    }
    let max_dur = Tick(MAX_SAMPLE_SECONDS * TICKS_PER_SECOND);
    let dur = media_dur.clamp(Tick::ZERO, max_dur);
    let sr = i64::from(rate);
    let start = start_tick.max(Tick::ZERO).to_units_floor(sr);
    let total = dur.to_units_floor(sr).max(0) as usize;
    if total == 0 {
        return Ok(Vec::new());
    }
    let chunk = (rate as usize) * 5;
    let mut mono = Vec::with_capacity(total);
    let mut done = 0usize;
    while done < total {
        let n = chunk.min(total - done);
        let Some(pos) = start.checked_add(done as i64) else { break };
        let buf = src.audio(pos, n, rate).map_err(|e| EngineError::Other(e.to_string()))?;
        let chans: Vec<&[f32]> = buf.channels.iter().map(Vec::as_slice).collect();
        let part = mixdown(&chans);
        let short = part.len() < n;
        mono.extend(part);
        if short {
            break;
        }
        done += n;
    }
    Ok(mono)
}

fn apply_speed_and_reverse(mono: Vec<f32>, speed: f64, reverse: bool) -> Vec<f32> {
    let mut out = if (speed - 1.0).abs() > 1e-4 && speed > 0.01 && !mono.is_empty() {
        let new_len = ((mono.len() as f64) / speed).round().clamp(1.0, (MATCH_SAMPLE_RATE as usize * MAX_SAMPLE_SECONDS as usize) as f64) as usize;
        (0..new_len)
            .map(|i| {
                let pos = (i as f64) * speed;
                let idx = pos.floor() as usize;
                let frac = (pos - idx as f64) as f32;
                let a = mono.get(idx).copied().unwrap_or(0.0);
                let b = mono.get(idx + 1).copied().unwrap_or(a);
                a + (b - a) * frac
            })
            .collect()
    } else {
        mono
    };
    if reverse {
        out.reverse();
    }
    out
}

/// Decode every reference sample in `specs` to mono at [`MATCH_SAMPLE_RATE`].
pub fn load_sample_waveforms(s: &Session, specs: &[SampleSpec]) -> Result<Vec<Vec<f32>>> {
    if specs.is_empty() {
        return Err(EngineError::Other("add at least one audio sample (file or timeline clip)".into()));
    }
    let mut waveforms = Vec::with_capacity(specs.len());
    for spec in specs {
        match spec {
            SampleSpec::File { path, label } => {
                let src = s
                    .media
                    .open_file(path, s.services.as_ref())
                    .map_err(|e| EngineError::Other(format!("{label}: {e}")))?;
                let dur = src.info().duration;
                let w = decode_source_mono(&src, Tick::ZERO, dur, MATCH_SAMPLE_RATE)?;
                if w.is_empty() {
                    return Err(EngineError::Other(format!("{label}: audio sample is empty")));
                }
                waveforms.push(w);
            }
            SampleSpec::Clip { clip, item, source_in, duration, speed, reverse, label } => {
                // Resolve from stored item+range if available; otherwise look up the live clip on the active sequence.
                let resolved = if let (Some(iid), Some(sin), Some(dur)) = (*item, *source_in, *duration) {
                    Some((iid, sin, dur, *speed, *reverse))
                } else if let (Some(cid), Some(q)) = (*clip, s.active_sequence()) {
                    q.find_item(cid).map(|(_, picked)| {
                        let ti = if q.audio_tracks.iter().any(|t| t.items.iter().any(|i| i.id == picked.id)) {
                            picked
                        } else if let Some(l) = picked.link {
                            q.audio_tracks
                                .iter()
                                .flat_map(|t| t.items.iter())
                                .find(|i| i.link == Some(l))
                                .unwrap_or(picked)
                        } else {
                            picked
                        };
                        (ti.item, ti.source_in, ti.duration, ti.speed.abs(), ti.reverse || ti.speed < 0.0)
                    })
                } else {
                    None
                };
                let Some((iid, sin, tl_dur, spd, rev)) = resolved else {
                    return Err(EngineError::Other(format!("{label}: clip not found in sequence")));
                };
                let src = s.source(iid).ok_or_else(|| EngineError::Other(format!("{label}: media has no audio or is offline")))?;
                let spd_clamped = if spd.is_finite() && spd > 0.01 { spd } else { 1.0 };
                let media_dur = Tick((tl_dur.0 as f64 * spd_clamped).round() as i64);
                let raw = decode_source_mono(&src, sin, media_dur, MATCH_SAMPLE_RATE)?;
                let w = apply_speed_and_reverse(raw, spd_clamped, rev);
                if w.is_empty() {
                    return Err(EngineError::Other(format!("{label}: audio sample is empty")));
                }
                waveforms.push(w);
            }
            SampleSpec::Item { item, source_in, duration, label } => {
                let src = s.source(*item).ok_or_else(|| EngineError::Other(format!("{label}: media has no audio or is offline")))?;
                let default_range = s.project.item(*item).and_then(|it| match &it.kind {
                    filmcraft_project::ItemKind::Media(m) => {
                        let a = m.mark_in.unwrap_or(Tick::ZERO);
                        let b = m.mark_out.unwrap_or(src.info().duration);
                        Some((a, (b - a).max(Tick::ZERO)))
                    }
                    filmcraft_project::ItemKind::Subclip { range, .. } => Some((Tick::ZERO, range.duration)),
                    _ => None,
                });
                let sin = source_in.or_else(|| default_range.map(|r| r.0)).unwrap_or(Tick::ZERO);
                let dur = duration.or_else(|| default_range.map(|r| r.1)).unwrap_or_else(|| src.info().duration);
                let w = decode_source_mono(&src, sin, dur, MATCH_SAMPLE_RATE)?;
                if w.is_empty() {
                    return Err(EngineError::Other(format!("{label}: audio sample is empty")));
                }
                waveforms.push(w);
            }
        }
    }
    Ok(waveforms)
}

/// Expand `clips` with any linked partners on `seq` so selecting a V1 clip includes its linked A1 audio.
fn expand_linked_clips(seq: &Sequence, clips: &[ClipId]) -> HashSet<ClipId> {
    let mut allowed: HashSet<ClipId> = clips.iter().copied().collect();
    let mut links: HashSet<u64> = HashSet::new();
    for tr in seq.all_tracks() {
        for it in &tr.items {
            if allowed.contains(&it.id)
                && let Some(l) = it.link
            {
                links.insert(l);
            }
        }
    }
    if !links.is_empty() {
        for tr in seq.all_tracks() {
            for it in &tr.items {
                if it.link.is_some_and(|l| links.contains(&l)) {
                    allowed.insert(it.id);
                }
            }
        }
    }
    allowed
}

/// Detect timeline ranges where any of `waveforms` (mono at [`MATCH_SAMPLE_RATE`]) appears in `seq_id`.
#[allow(clippy::too_many_arguments)]
pub fn detect_sample_matches_with_waveforms(
    s: &Session,
    seq_id: ItemId,
    bounds: Option<TimeRange>,
    clips: Option<&[ClipId]>,
    waveforms: &[Vec<f32>],
    similarity: f32,
    pre_pad_frames: usize,
    post_pad_frames: usize,
) -> Result<Vec<TimeRange>> {
    if waveforms.is_empty() {
        return Ok(Vec::new());
    }
    let similarity = similarity.clamp(0.10, 0.999);
    let pre_pad_frames = pre_pad_frames.clamp(0, 120) as i64;
    let post_pad_frames = post_pad_frames.clamp(0, 120) as i64;

    let q = s.project.sequence(seq_id).ok_or(EngineError::NoSequence)?;
    let fps = q.settings.frame_rate;
    let fd = fps.frame_duration();
    let seq_a = q.mark_in.unwrap_or(Tick::ZERO);
    let seq_b = q.mark_out.map(|o| o + fd).unwrap_or_else(|| q.duration());

    let allowed_clips = clips.filter(|c| !c.is_empty()).map(|c| expand_linked_clips(q, c));
    let clip_spans: Vec<TimeRange> = if let Some(ref allowed) = allowed_clips {
        q.all_tracks()
            .flat_map(|t| t.items.iter())
            .filter(|it| allowed.contains(&it.id))
            .map(|it| TimeRange::from_bounds(it.start, it.end()))
            .collect()
    } else {
        Vec::new()
    };

    let (mut a, mut b) = if !clip_spans.is_empty() {
        let min_t = clip_spans.iter().map(|r| r.start).min().unwrap_or(seq_a);
        let max_t = clip_spans.iter().map(|r| r.end()).max().unwrap_or(seq_b);
        (min_t, max_t)
    } else {
        (seq_a, seq_b)
    };

    if let Some(bounds) = bounds {
        a = a.max(bounds.start);
        b = b.min(bounds.end());
    }
    let max_span = Tick(MAX_TARGET_SECONDS * TICKS_PER_SECOND);
    if b - a > max_span {
        b = a + max_span;
    }
    if b <= a {
        return Ok(Vec::new());
    }

    // When target `clips` are specified, mute unrelated audio items on a shallow Project clone so
    // background music on other tracks cannot mask the selected clip's audio.
    let mix_project: Arc<filmcraft_project::Project> = if let Some(ref allowed) = allowed_clips {
        let mut proj = (*s.project).clone();
        if let Some(seq_mut) = proj.sequence_mut(seq_id) {
            for tr in &mut seq_mut.audio_tracks {
                for it in &mut tr.items {
                    if !allowed.contains(&it.id) {
                        it.enabled = false;
                    }
                }
            }
        }
        Arc::new(proj)
    } else {
        s.project.clone()
    };

    let sr = q.settings.sample_rate.max(1);
    let out_sr = i64::from(MATCH_SAMPLE_RATE);
    let out_s0 = a.to_units_floor(out_sr);
    let out_s1 = b.to_units_floor(out_sr);
    let total_out = (out_s1 - out_s0).max(0) as usize;
    if total_out == 0 {
        return Ok(Vec::new());
    }

    let provider = s.media.provider(mix_project.clone(), s.services.clone());
    let mut target_mono = vec![0.0f32; total_out];
    let chunk_out = (MATCH_SAMPLE_RATE as usize) * 5;
    let mut done = 0usize;
    while done < total_out {
        let n_out = chunk_out.min(total_out - done);
        let c_out0 = out_s0 + done as i64;
        let c_out1 = c_out0 + n_out as i64;
        let src_s0 = (c_out0.max(0) as u128 * u128::from(sr) / u128::from(MATCH_SAMPLE_RATE)) as i64;
        let src_s1 = ((c_out1.max(0) as u128 * u128::from(sr)).div_ceil(u128::from(MATCH_SAMPLE_RATE)) as i64).saturating_add(2);
        let n_src = (src_s1 - src_s0).max(0) as usize;
        if n_src > 0 {
            let buf = if allowed_clips.is_some() {
                if let Some(qm) = mix_project.sequence(seq_id) {
                    filmcraft_render::mixer::mix_graph(&mix_project, qm, src_s0, n_src, &provider, None)
                } else {
                    break;
                }
            } else {
                s.previews.mix(&mix_project, seq_id, src_s0, n_src, &provider)
            };
            let chans: Vec<&[f32]> = buf.channels.iter().map(Vec::as_slice).collect();
            let mono_src = mixdown(&chans);
            let mut dst = vec![vec![0.0f32; n_out]];
            filmcraft_media::resample_window_into(&[mono_src], src_s0, sr, c_out0, MATCH_SAMPLE_RATE, &mut dst);
            if let (Some(src_slice), Some(dst_slice)) = (dst.first(), target_mono.get_mut(done..done + n_out)) {
                dst_slice.copy_from_slice(src_slice);
            }
        }
        done += n_out;
    }

    let sample_slices: Vec<&[f32]> = waveforms.iter().map(Vec::as_slice).collect();
    let hits = find_sample_matches(&target_mono, &sample_slices, MATCH_SAMPLE_RATE, &MatchOptions { similarity, trim_silence_db: Some(-60.0) });

    let mut raw_ranges = Vec::with_capacity(hits.len());
    for h in hits {
        let t0 = Tick::from_units(out_s0 + h.start as i64, out_sr);
        let t1 = Tick::from_units(out_s0 + h.end as i64, out_sr);
        let f0 = (fps.frame_at(t0) - pre_pad_frames).max(fps.frame_at(a));
        // Round end up to the frame boundary covering `t1`, then add `post_pad_frames`.
        let mut end_frame = fps.frame_at(t1);
        if fps.tick_of(end_frame) < t1 {
            end_frame += 1;
        }
        let f1 = (end_frame + post_pad_frames).max(f0 + 1);
        let r_start = fps.tick_of(f0).max(a);
        let r_end = fps.tick_of(f1).min(b);
        if r_end <= r_start {
            continue;
        }
        let r = TimeRange::from_bounds(r_start, r_end);
        if !clip_spans.is_empty() && !clip_spans.iter().any(|cs| cs.start < r.end() && r.start < cs.end()) {
            continue;
        }
        raw_ranges.push(r);
    }

    Ok(filmcraft_edit::transcript::merge_ranges(raw_ranges))
}

fn split_at_filtered(track: &mut Track, t: Tick, ctx: &mut EditCtx, links: &mut HashMap<u64, u64>, allowed: &mut Option<HashSet<ClipId>>) {
    if let Some(set) = allowed.as_ref() {
        let hits_allowed = track.item_at(t).is_some_and(|it| set.contains(&it.id));
        if !hits_allowed {
            return;
        }
    }
    if let Some(new_id) = filmcraft_edit::split_track_at(track, t, ctx, links)
        && let Some(set) = allowed.as_mut()
    {
        set.insert(new_id);
    }
}

/// Cut at both edges of every range in `ranges` and assign one fresh `GroupId` to all matched segments.
/// Returns `(group_id, matched_clip_ids)`.
fn cut_and_group_ranges(
    seq: &mut Sequence,
    ranges: &[TimeRange],
    tracks_mode: MatchTracks,
    target_clips: Option<&[ClipId]>,
    ctx: &mut EditCtx,
) -> (u64, Vec<ClipId>) {
    let mut allowed: Option<HashSet<ClipId>> = target_clips.filter(|c| !c.is_empty()).map(|c| expand_linked_clips(seq, c));
    let track_ids: Vec<TrackId> = match tracks_mode {
        MatchTracks::All => seq.all_tracks().filter(|t| !t.locked).map(|t| t.id).collect(),
        MatchTracks::AudioOnly => seq.audio_tracks.iter().filter(|t| !t.locked).map(|t| t.id).collect(),
    };

    for r in ranges {
        if r.is_empty() {
            continue;
        }
        let mut start_links = HashMap::new();
        for &tid in &track_ids {
            if let Some(tr) = seq.track_mut(tid) {
                split_at_filtered(tr, r.start, ctx, &mut start_links, &mut allowed);
            }
        }
        let mut end_links = HashMap::new();
        for &tid in &track_ids {
            if let Some(tr) = seq.track_mut(tid) {
                split_at_filtered(tr, r.end(), ctx, &mut end_links, &mut allowed);
            }
        }
    }

    let group_id = ctx.alloc();
    let mut grouped = Vec::new();
    for &tid in &track_ids {
        let Some(tr) = seq.track_mut(tid) else { continue };
        for it in &mut tr.items {
            if let Some(ref set) = allowed
                && !set.contains(&it.id)
            {
                continue;
            }
            if ranges.iter().any(|r| it.start >= r.start && it.end() <= r.end()) {
                it.group = Some(group_id);
                grouped.push(it.id);
            }
        }
    }
    (group_id, grouped)
}

/// Execute `sequence.matchAudioSample` / `clip.matchAudioSample`.
pub fn match_audio_sample(s: &mut Session, p: &Value) -> Result<Value> {
    let seq_id = s.state.active_sequence.ok_or(EngineError::NoSequence)?;
    let target_clips: Vec<ClipId> = p
        .get("clips")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_u64().map(ClipId)).collect())
        .unwrap_or_default();

    let raw_sim = p
        .get("similarity")
        .and_then(Value::as_f64)
        .map(|v| if v > 1.0 { (v / 100.0) as f32 } else { v as f32 })
        .unwrap_or(s.prefs.sample_match.similarity)
        .clamp(0.10, 0.999);
    let pre_pad = (p.get("prePad").and_then(Value::as_u64).unwrap_or(s.prefs.sample_match.pre_pad as u64) as usize).clamp(0, 120);
    let post_pad = (p.get("postPad").and_then(Value::as_u64).unwrap_or(s.prefs.sample_match.post_pad as u64) as usize).clamp(0, 120);
    let action = MatchAction::parse(p.get("action").and_then(Value::as_str).or(Some(s.prefs.sample_match.action.as_str())));
    let tracks_mode = MatchTracks::parse(p.get("tracks").and_then(Value::as_str).or(Some(s.prefs.sample_match.tracks.as_str())));
    let preview_scope = p
        .get("previewScope")
        .and_then(Value::as_str)
        .filter(|v| *v == "visible" || *v == "all")
        .map(str::to_string);

    if (s.prefs.sample_match.similarity - raw_sim).abs() > 0.001
        || s.prefs.sample_match.pre_pad != pre_pad
        || s.prefs.sample_match.post_pad != post_pad
        || s.prefs.sample_match.action != action.as_str()
        || s.prefs.sample_match.tracks != tracks_mode.as_str()
        || (preview_scope.is_some() && s.prefs.sample_match.preview_scope != preview_scope)
    {
        let mut next = s.prefs.clone();
        next.sample_match.similarity = raw_sim;
        next.sample_match.pre_pad = pre_pad;
        next.sample_match.post_pad = post_pad;
        next.sample_match.action = action.as_str().to_string();
        next.sample_match.tracks = tracks_mode.as_str().to_string();
        if preview_scope.is_some() {
            next.sample_match.preview_scope = preview_scope;
        }
        let _ = s.set_prefs(next);
    }

    let specs = parse_sample_specs(p);
    let waveforms = load_sample_waveforms(s, &specs)?;
    let clips_opt = if target_clips.is_empty() { None } else { Some(target_clips.as_slice()) };
    let ranges = detect_sample_matches_with_waveforms(s, seq_id, None, clips_opt, &waveforms, raw_sim, pre_pad, post_pad)?;

    if ranges.is_empty() {
        s.toast("No matching audio found");
        return Ok(json!({
            "action": action.as_str(),
            "matches": 0,
            "clips": [],
            "ticks": 0,
            "seconds": 0.0,
        }));
    }

    let match_count = ranges.len();
    let total_ticks: i64 = ranges.iter().map(|r| r.duration.0).sum();
    let total_secs = total_ticks as f64 / TICKS_PER_SECOND as f64;

    match action {
        MatchAction::CutAndGroup => {
            let tc_clone = target_clips.clone();
            let ranges_clone = ranges.clone();
            let (group_id, grouped) = s.edit_sequence("Match Audio Sample (Cut & Group)", move |seq, ctx, _| {
                let tc = if tc_clone.is_empty() { None } else { Some(tc_clone.as_slice()) };
                Ok(cut_and_group_ranges(seq, &ranges_clone, tracks_mode, tc, ctx))
            })?;
            s.state.selection = grouped.clone();
            s.toast(format!("Cut and grouped {match_count} matches ({} clips, {total_secs:.1}s)", grouped.len()));
            let clip_ids: Vec<u64> = grouped.iter().map(|c| c.0).collect();
            Ok(json!({
                "action": "cutAndGroup",
                "matches": match_count,
                "group": group_id,
                "clips": clip_ids,
                "ticks": total_ticks,
                "seconds": total_secs,
            }))
        }
        MatchAction::RippleDelete => {
            let total = s.edit_sequence("Remove Matched Audio", |seq, ctx, _| {
                Ok(filmcraft_edit::transcript::ripple_delete_ranges(seq, ranges, ctx))
            })?;
            let secs = total.0 as f64 / TICKS_PER_SECOND as f64;
            s.toast(format!("Removed {match_count} audio matches ({secs:.1}s)"));
            Ok(json!({
                "action": "rippleDelete",
                "matches": match_count,
                "removed": match_count,
                "ticks": total.0,
                "seconds": secs,
            }))
        }
        MatchAction::Lift => {
            let ranges_clone = ranges.clone();
            let removed = s.edit_sequence("Lift Matched Audio", move |seq, ctx, _| {
                let track_ids: Vec<TrackId> = match tracks_mode {
                    MatchTracks::All => seq.all_tracks().filter(|t| !t.locked).map(|t| t.id).collect(),
                    MatchTracks::AudioOnly => seq.audio_tracks.iter().filter(|t| !t.locked).map(|t| t.id).collect(),
                };
                let mut out = Vec::new();
                for r in ranges_clone {
                    out.extend(filmcraft_edit::lift(seq, &track_ids, r, ctx));
                }
                Ok(out)
            })?;
            s.toast(format!("Lifted {match_count} audio matches ({total_secs:.1}s)"));
            Ok(json!({
                "action": "lift",
                "matches": match_count,
                "removed": removed.len(),
                "ticks": total_ticks,
                "seconds": total_secs,
            }))
        }
    }
}
