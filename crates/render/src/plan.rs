//! Frame plans for the GPU compositor.
//!
//! [`plan_frame`] resolves what is visible at a time into a list of layers the GPU can draw
//! directly: a decoded source frame (YUV planes or RGBA), the matrix from source pixels to output
//! pixels, an opacity and a blend mode (all 27 of [`Blend`] are composited by the GPU). A media
//! clip whose enabled standard effects all have a GPU implementation ([`crate::gpufx`]) carries
//! them as a [`LayerFx`]: their parameters evaluated at the frame's time, run by the GPU on the
//! clip's working image before Motion places it, in the CPU's order (effects → Motion → Opacity /
//! blend). Anything the shaders don't cover yet — other standard effects, masks, adjustment
//! layers other than [`PlanStep::Adjust`]'s, nested sequences, transitions other than dissolves,
//! dips and Push — is rendered on the CPU for that layer (or the whole frame) and handed over as a
//! pre-composited image, so the GPU path is always exact with respect to the CPU reference.
//!
//! A Push transition is planned as ordered [`PlanStep`] operations on isolated clip inputs: each
//! side is drawn into its own image, the two are pushed together, and the result is composited (Normal) over
//! the canvas of the lower tracks, which is preserved for the blends above it. An adjustment layer
//! is a [`PlanStep::Adjust`] on the canvas of the tracks below it. [`execute_cpu`] runs the same
//! steps on the CPU and is the reference.

use std::sync::Arc;

use filmcraft_frame::VideoFrame;
use filmcraft_geom::Affine;
use filmcraft_media::FrameRequest;
use filmcraft_project::{ItemId, ItemKind, Project, Sequence, TrackItem};
use filmcraft_time::Tick;

use crate::gpufx::FxOp;
use crate::{Blend, RenderOptions, SourceProvider, motion_matrix, output_size};

/// A GPU frame plan retains every resolved source frame. Nested sequences may share the same
/// child sequence many times, so recursion depth alone does not bound this expansion.
const MAX_PLAN_LAYERS: usize = 4096;

/// One layer for the GPU, bottom to top.
#[derive(Clone)]
pub struct PlanLayer {
    pub frame: Arc<VideoFrame>,
    /// Maps frame pixels (0..w, 0..h) to output pixels — or, with [`fx`](Self::fx), working-image
    /// pixels (0..fx.size).
    pub matrix: Affine,
    pub opacity: f32,
    /// How the layer combines with what is under it ([`crate::blend::composite`]).
    pub blend: Blend,
    /// Standard effects to run on the frame before it is placed (None: draw the frame directly).
    pub fx: Option<Arc<LayerFx>>,
    /// Colour management of a Y'CbCr frame that needs more than the default decode (HDR, BT.2020,
    /// P3 media on a Rec. 709 sequence; [`crate::colorman::gpu_input`]): run on the GPU as on the
    /// CPU. None: the default decode.
    pub input: Option<Arc<filmcraft_color::InputTransform>>,
}

/// The GPU effect stage of a layer: the frame is decoded into a working image of `size` (the
/// frame box-decimated by `decimation`, as the CPU decodes it, then turned clockwise by `turns`
/// quarter turns), `ops` run on it in order, and the result is placed with the layer's matrix,
/// opacity and blend mode.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerFx {
    pub size: (u32, u32),
    pub decimation: u32,
    /// The container's display rotation, left to this stage (see [`MediaSource::video_frame_unturned`]).
    ///
    /// [`MediaSource::video_frame_unturned`]: filmcraft_media::MediaSource::video_frame_unturned
    pub turns: u8,
    pub ops: Vec<FxOp>,
}

impl PlanLayer {
    /// A layer drawing `frame` directly.
    pub fn new(frame: Arc<VideoFrame>, matrix: Affine, opacity: f32, blend: Blend) -> Self {
        Self { frame, matrix, opacity, blend, fx: None, input: None }
    }

    /// Size of the picture the matrix places: the working image with effects, else the frame.
    pub fn size(&self) -> (u32, u32) {
        match &self.fx {
            Some(fx) => fx.size,
            None => (self.frame.width, self.frame.height),
        }
    }
}

#[derive(Clone)]
pub enum FramePlan {
    /// Draw these layers over black.
    Layers { width: usize, height: usize, layers: Vec<PlanLayer> },
    /// Ordered layer runs and two-input operations; each step composites onto the same canvas.
    Composite { width: usize, height: usize, steps: Vec<PlanStep> },
    /// The CPU produced the final image (fallback).
    Image(crate::Image),
}

#[derive(Clone)]
pub enum PlanStep {
    Layers(Vec<PlanLayer>),
    /// Inputs are isolated clip canvases; transition result composites Normal over lower tracks.
    Transition {
        inputs: [Vec<PlanLayer>; 2],
        effect: filmcraft_project::EffectInstance,
        progress: f32,
        scale: f32,
    },
    /// An adjustment layer: `ops` run on the whole canvas of the tracks below, and the result
    /// is mixed/composited with `opacity`, `blend`, and optional `mask`.
    Adjust {
        ops: Vec<FxOp>,
        opacity: f32,
        blend: Blend,
        mask: Option<crate::gpufx::MaskCoverage>,
    },
    /// Convert the composited working-linear frame into the SDR monitor display space.
    Display(filmcraft_color::ColorPipeline),
}

/// What the device that composites a plan can run. [`plan_frame`] plans a frame with a step the
/// device can't run as one CPU image, on the thread that plans it, instead of leaving the
/// compositor to fall back to the CPU while it draws (the UI thread for a monitor, a renderer slot
/// for an export). The monitor and the export can composite on different GPUs, so each passes its
/// own; a cache of plans keys them by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeviceCaps {
    /// Largest output side whose adjustment layers ([`PlanStep::Adjust`]) the device runs: its
    /// texture limit with an effect stage, 0 without one.
    pub adjust_side: u32,
}

impl DeviceCaps {
    /// A device without an effect stage: a frame with an adjustment layer plans on the CPU.
    pub const NONE: Self = Self { adjust_side: 0 };
    /// A device that runs every step ([`execute_cpu`] does).
    pub const ALL: Self = Self { adjust_side: u32::MAX };

    /// Whether the device runs the adjustment layers of a `w`×`h` frame.
    pub fn adjusts(self, w: usize, h: usize) -> bool {
        w.max(h) <= self.adjust_side as usize
    }
}

#[derive(Default)]
struct PlanStack {
    steps: Vec<PlanStep>,
    exhausted: bool,
    /// Something at this time only the CPU renderer draws (an adjustment layer the GPU can't run):
    /// the whole frame goes to it, as when `exhausted`.
    cpu_only: bool,
    /// When true (`try_plan_frame_gpu`), do not run CPU fallback rendering (`item_layer` /
    /// `render_sequence`) on the planning thread; pre-decode sources and return `None` so the
    /// caller can render CPU frames in parallel across Rayon workers.
    defer_cpu: bool,
    /// Layers held in `steps`, kept as they are pushed so the cap check stays O(1).
    layers: usize,
}

impl PlanStack {
    fn layer_count(&self) -> usize {
        self.layers
    }

    fn push(&mut self, layer: PlanLayer) {
        if self.exhausted {
            return;
        }
        if self.layer_count() >= MAX_PLAN_LAYERS {
            self.exhausted = true;
            return;
        }
        if let Some(PlanStep::Layers(layers)) = self.steps.last_mut() {
            layers.push(layer);
        } else {
            self.steps.push(PlanStep::Layers(vec![layer]));
        }
        self.layers = self.layers.saturating_add(1);
    }

    fn push_transition(&mut self, inputs: [Vec<PlanLayer>; 2], effect: filmcraft_project::EffectInstance, progress: f32, scale: f32) {
        let added: usize = inputs.iter().map(Vec::len).sum();
        if self.exhausted || self.layer_count().saturating_add(added) > MAX_PLAN_LAYERS {
            self.exhausted = true;
            return;
        }
        self.layers = self.layers.saturating_add(added);
        self.steps.push(PlanStep::Transition { inputs, effect, progress, scale });
    }

    fn push_adjust(&mut self, ops: Vec<FxOp>, opacity: f32, blend: Blend, mask: Option<crate::gpufx::MaskCoverage>) {
        if self.exhausted || (ops.is_empty() && blend == Blend::Normal) {
            return;
        }
        self.steps.push(PlanStep::Adjust { ops, opacity, blend, mask });
    }

    fn into_layers(self, width: usize, height: usize) -> Option<Vec<PlanLayer>> {
        if self.exhausted || self.cpu_only {
            return None;
        }
        match self.finish(width, height) {
            FramePlan::Layers { layers, .. } => Some(layers),
            plan => Some(vec![PlanLayer::new(cpu_frame(execute_cpu(&plan)), Affine::IDENTITY, 1.0, Blend::Normal)]),
        }
    }

    fn finish(mut self, width: usize, height: usize) -> FramePlan {
        if self.steps.len() <= 1 && self.steps.first().is_none_or(|s| matches!(s, PlanStep::Layers(_))) {
            let layers = match self.steps.pop() {
                Some(PlanStep::Layers(layers)) => layers,
                _ => Vec::new(),
            };
            FramePlan::Layers { width, height, layers }
        } else {
            FramePlan::Composite { width, height, steps: self.steps }
        }
    }
}

impl FramePlan {
    /// Source storage retained by the plan, before GPU preparation.
    pub fn source_bytes(&self) -> usize {
        let layers = |ls: &[PlanLayer]| ls.iter().map(|l| l.frame.byte_size()).sum::<usize>();
        match self {
            Self::Image(img) => img.px.len() * size_of::<f32>(),
            Self::Layers { layers: ls, .. } => layers(ls),
            Self::Composite { steps, .. } => steps
                .iter()
                .map(|s| match s {
                    PlanStep::Layers(ls) => layers(ls),
                    PlanStep::Transition { inputs, .. } => inputs.iter().map(|ls| layers(ls)).sum(),
                    PlanStep::Adjust { .. } | PlanStep::Display(_) => 0,
                })
                .sum(),
        }
    }

    /// Largest output/source texture side required by the plan.
    pub fn max_side(&self) -> usize {
        let layer_side = |ls: &[PlanLayer]| ls.iter().map(|l| l.frame.width.max(l.frame.height) as usize).max().unwrap_or(0);
        match self {
            Self::Image(img) => img.w.max(img.h),
            Self::Layers { width, height, layers } => (*width).max(*height).max(layer_side(layers)),
            Self::Composite { width, height, steps } => steps
                .iter()
                .map(|s| match s {
                    PlanStep::Layers(ls) => layer_side(ls),
                    PlanStep::Transition { inputs, .. } => inputs.iter().map(|ls| layer_side(ls)).max().unwrap_or(0),
                    PlanStep::Adjust { .. } | PlanStep::Display(_) => 0,
                })
                .fold((*width).max(*height), usize::max),
        }
    }
}

fn cpu_frame(img: crate::Image) -> Arc<VideoFrame> {
    Arc::new(VideoFrame::rgba_f32(img.w as u32, img.h as u32, img.px))
}

fn simple_transition(id: &str) -> bool {
    matches!(id, "cross_dissolve" | "dip_to_black" | "dip_to_white")
}

/// Whether a media clip's effects and color graphs can be evaluated by the GPU effect stage.
/// Returns `Some(true)` if there are active effects/nodes to evaluate, `Some(false)` if plain with no
/// active effects, or `None` if the clip must fall back to CPU rendering.
fn gpu_chain_status(project: &Project, seq: &Sequence, item: &TrackItem, opts: RenderOptions) -> Option<bool> {
    let is_supported = project.item(item.item).is_some_and(|p| matches!(p.kind, ItemKind::Media(_) | ItemKind::Subclip { .. } | ItemKind::Graphic { .. }));
    if !is_supported {
        return None;
    }
    if !opts.effects {
        return Some(item.has_opacity_masks());
    }
    let mut has_any = item.has_opacity_masks();
    if let Some(vg) = item.vfx_graph.as_ref().filter(|g| g.requires_dag_eval()) {
        if !crate::vfx_dag::vfx_graph_gpu_ok(vg) {
            return None;
        }
        has_any = true;
    }
    if let Some(g) = seq.color_group_of(item.id)
        && (g.pre_clip.has_enabled_nodes() || g.effective_post_clip().has_enabled_nodes())
    {
        has_any = true;
    }
    if item.color_graph.as_ref().is_some_and(|cg| cg.has_enabled_nodes()) {
        has_any = true;
    }
    for e in item.effects.iter().filter(|e| e.def().is_some_and(|d| !d.intrinsic) && !filmcraft_project::graphic::is_layer(e)) {
        if !e.enabled {
            continue;
        }
        if !crate::gpufx::GPU_EFFECTS.contains(&e.effect.as_str()) {
            return None;
        }
        has_any = true;
    }
    Some(has_any)
}

fn eval_clip_gpu_ops(
    project: &Project,
    seq: &Sequence,
    item: &TrackItem,
    cx: &crate::effects::FxCtx,
    lw: usize,
    lh: usize,
    run_effects: bool,
) -> Option<Vec<FxOp>> {
    let mut ops = Vec::new();
    if run_effects {
        let grp = seq.color_group_of(item.id);
        if let Some(g) = grp
            && g.pre_clip.has_enabled_nodes()
        {
            ops.extend(crate::color_graph::compile_color_graph(&g.pre_clip, &project.shared_color_nodes, cx, lw, lh)?);
        }
        if let Some(vg) = item.vfx_graph.as_ref().filter(|g| g.requires_dag_eval()) {
            let dag = crate::vfx_dag::compile_vfx_graph(vg, cx, lw, lh)?;
            ops.push(FxOp::VfxDag(Arc::new(dag)));
        }
        if let Some(cg) = &item.color_graph {
            let mut applied_cg = false;
            for e in item.effects.iter().filter(|e| e.def().is_some_and(|d| !d.intrinsic) && !filmcraft_project::graphic::is_layer(e)) {
                if !e.enabled {
                    continue;
                }
                if e.effect == "lumetri" {
                    if !applied_cg {
                        ops.extend(crate::color_graph::compile_color_graph(cg, &project.shared_color_nodes, cx, lw, lh)?);
                        applied_cg = true;
                    }
                } else {
                    ops.push(FxOp::eval_masked(e, cx, lw, lh).filter(FxOp::gpu_ok)?);
                }
            }
            if !applied_cg && cg.has_enabled_nodes() {
                ops.extend(crate::color_graph::compile_color_graph(cg, &project.shared_color_nodes, cx, lw, lh)?);
            }
        } else {
            for e in item.effects.iter().filter(|e| e.enabled && e.def().is_some_and(|d| !d.intrinsic) && !filmcraft_project::graphic::is_layer(e)) {
                ops.push(FxOp::eval_masked(e, cx, lw, lh).filter(FxOp::gpu_ok)?);
            }
        }
        if let Some(g) = grp {
            let post = g.effective_post_clip();
            if post.has_enabled_nodes() {
                ops.extend(crate::color_graph::compile_color_graph(&post, &project.shared_color_nodes, cx, lw, lh)?);
            }
        }
    }
    if let Some(op_fx) = item.effect("opacity").filter(|e| e.enabled && !e.masks.is_empty()) {
        let flat = crate::mask::prepare(&op_fx.masks, cx.t, cx.px_scale);
        if flat.iter().any(|m| m.mode != filmcraft_project::MaskMode::None) {
            let mask = crate::gpufx::MaskCoverage::from_flat(lw as u32, lh as u32, Arc::new(flat));
            if mask.is_finite() {
                ops.push(FxOp::OpacityMask(mask));
            } else {
                return None;
            }
        }
    }
    Some(ops)
}

fn timeline_color_ops(project: &Project, seq: &Sequence, t: Tick, scale: f32, caps: DeviceCaps) -> Option<Vec<FxOp>> {
    if !seq.timeline_color.has_enabled_nodes() {
        return Some(Vec::new());
    }
    let (w, h) = output_size(seq, scale);
    if !caps.adjusts(w, h) {
        return None;
    }
    let cx = crate::effects::FxCtx {
        t,
        px_scale: scale,
        mask_scale: scale,
        seconds: t.seconds(),
        timecode: "",
        clip_name: "Timeline",
        project: Some(project),
        env: None,
        frame_rate: seq.settings.frame_rate.as_f64(),
        working: seq.settings.color.working,
    };
    crate::color_graph::compile_color_graph(&seq.timeline_color, &project.shared_color_nodes, &cx, w, h)
}

/// Plan the frame at timeline `t` for a device that runs `caps`.
pub fn plan_frame(project: &Project, seq_id: ItemId, t: Tick, opts: RenderOptions, caps: DeviceCaps, sources: &dyn SourceProvider) -> FramePlan {
    plan_frame_inner(project, seq_id, t, opts, caps, sources, false)
        .unwrap_or_else(|| FramePlan::Image(crate::render_sequence(project, seq_id, t, opts, sources)))
}

/// Plan the frame at timeline `t` for GPU compositing without executing CPU fallback renders on the
/// calling thread. Returns `None` when the frame (or any layer in it) requires CPU rendering, after
/// sequentially pre-decoding its media sources so GOP caches stay warm.
pub fn try_plan_frame_gpu(
    project: &Project,
    seq_id: ItemId,
    t: Tick,
    opts: RenderOptions,
    caps: DeviceCaps,
    sources: &dyn SourceProvider,
) -> Option<FramePlan> {
    plan_frame_inner(project, seq_id, t, opts, caps, sources, true)
}

fn plan_frame_inner(
    project: &Project,
    seq_id: ItemId,
    t: Tick,
    opts: RenderOptions,
    caps: DeviceCaps,
    sources: &dyn SourceProvider,
    defer_cpu: bool,
) -> Option<FramePlan> {
    let Some(seq) = project.sequence(seq_id) else { return Some(FramePlan::Image(crate::Image::new(1, 1))) };
    let (w, h) = output_size(seq, opts.scale);
    if whole_frame_on_cpu(project, seq, t, opts.scale, caps) {
        if defer_cpu {
            prefetch_sequence_sources(project, seq, t, opts, sources);
            return None;
        }
        return Some(FramePlan::Image(crate::render_sequence(project, seq_id, t, opts, sources)));
    }
    let mut layers = PlanStack { defer_cpu, ..Default::default() };
    push_tracks(Scene { project, seq, t, opts, caps, sources, nest: 0 }, &mut layers);
    if opts.effects && seq.timeline_color.has_enabled_nodes() && !layers.exhausted && !layers.cpu_only {
        match timeline_color_ops(project, seq, t, opts.scale, caps) {
            Some(ops) if !ops.is_empty() => layers.push_adjust(ops, 1.0, Blend::Normal, None),
            Some(_) => {}
            None => layers.cpu_only = true,
        }
    }
    if layers.exhausted || layers.cpu_only {
        return None;
    }
    if opts.captions {
        for o in crate::caption_overlays(seq, t, w, h) {
            layers.push(PlanLayer::new(
                Arc::new(VideoFrame::rgba_f32(o.w as u32, o.h as u32, o.px)),
                Affine::translate(o.x as f64, o.y as f64),
                1.0,
                Blend::Normal,
            ));
        }
    }
    if layers.exhausted {
        return None;
    }
    let plan = layers.finish(w, h);
    if !seq.settings.color.is_plain() && !crate::colorman::display_is_identity(&seq.settings.color) {
        return Some(match plan {
            FramePlan::Layers { width, height, layers } => {
                FramePlan::Composite { width, height, steps: vec![PlanStep::Layers(layers), PlanStep::Display(seq.settings.color)] }
            }
            FramePlan::Composite { width, height, mut steps } => {
                steps.push(PlanStep::Display(seq.settings.color));
                FramePlan::Composite { width, height, steps }
            }
            other => other,
        });
    }
    Some(plan)
}

/// Whether [`plan_frame`] hands the frame at `t` back as one CPU image ([`FramePlan::Image`]) for
/// a device that runs `caps`. A GPU renderer gains nothing on such a frame, so a caller with only a
/// few of them (the export's pool) can render it on the CPU without taking one.
pub fn is_cpu_frame(project: &Project, seq_id: ItemId, t: Tick, opts: RenderOptions, caps: DeviceCaps) -> bool {
    project.sequence(seq_id).is_none_or(|seq| whole_frame_on_cpu(project, seq, t, opts.scale, caps))
}

/// The frames [`plan_frame`] does not plan: a frame with an adjustment layer the device (`caps`)
/// can't run or a complex transition anywhere at `t` (whole-frame fallback).
fn whole_frame_on_cpu(project: &Project, seq: &Sequence, t: Tick, scale: f32, caps: DeviceCaps) -> bool {
    !seq.settings.color.is_plain() || !layered_at(project, seq, t, scale, caps)
}

fn is_adjustment(project: &Project, it: &TrackItem) -> bool {
    project.item(it.item).is_some_and(|p| matches!(p.kind, ItemKind::AdjustmentLayer { .. }))
}

/// The ops, opacity, blend mode, and optional opacity mask of an adjustment layer that can be a
/// [`PlanStep::Adjust`] at `t` and render `scale` on a device that runs `caps`.
fn adjustment_ops(
    project: &Project,
    seq: &Sequence,
    it: &TrackItem,
    t: Tick,
    scale: f32,
    caps: DeviceCaps,
) -> Option<(Vec<FxOp>, f32, Blend, Option<crate::gpufx::MaskCoverage>)> {
    let mt = it.effect_time_at(t);
    let (op, bl) = crate::opacity_blend(it, mt);
    let (w, h) = output_size(seq, scale);
    if !caps.adjusts(w, h) || !crate::adjustment_covers_output(seq, it, project, mt, scale, w, h) {
        return None;
    }
    let cx = crate::effects::FxCtx {
        t: mt,
        px_scale: scale,
        mask_scale: scale,
        seconds: (t - it.start).seconds(),
        timecode: "",
        clip_name: &it.name,
        project: Some(project),
        env: None,
        frame_rate: seq.settings.frame_rate.as_f64(),
        working: seq.settings.color.working,
    };
    let ops: Vec<FxOp> = it
        .effects
        .iter()
        .filter(|e| e.enabled && e.def().is_some_and(|d| !d.intrinsic))
        .map(|e| {
            if e.effect == "track_matte" && crate::vfx::chv(e, "matte") > 0 {
                return None;
            }
            let gpu = crate::gpufx::GPU_EFFECTS.contains(&e.effect.as_str());
            if gpu { FxOp::eval_masked(e, &cx, w, h).filter(FxOp::gpu_ok) } else { None }
        })
        .collect::<Option<Vec<_>>>()?;
    let mask = if let Some(op_fx) = it.effect("opacity").filter(|e| e.enabled && !e.masks.is_empty()) {
        let flat = crate::mask::prepare(&op_fx.masks, mt, scale);
        if flat.iter().any(|m| m.mode != filmcraft_project::MaskMode::None) {
            let m = crate::gpufx::MaskCoverage::from_flat(w as u32, h as u32, Arc::new(flat));
            if !m.is_finite() {
                return None;
            }
            Some(m)
        } else {
            None
        }
    } else {
        None
    };
    Some((ops, op, bl, mask))
}

fn track_effects_ops(project: &Project, seq: &Sequence, tr: &filmcraft_project::Track, t: Tick, scale: f32, caps: DeviceCaps) -> Option<Vec<FxOp>> {
    let (w, h) = output_size(seq, scale);
    if !caps.adjusts(w, h) {
        return None;
    }
    let cx = crate::effects::FxCtx {
        t,
        px_scale: scale,
        mask_scale: scale,
        seconds: t.seconds(),
        timecode: "",
        clip_name: &tr.name,
        project: Some(project),
        env: None,
        frame_rate: seq.settings.frame_rate.as_f64(),
        working: seq.settings.color.working,
    };
    tr.effects
        .iter()
        .filter(|e| e.enabled && e.def().is_some_and(|d| !d.intrinsic))
        .map(|e| {
            if e.effect == "track_matte" && crate::vfx::chv(e, "matte") > 0 {
                return None;
            }
            if crate::gpufx::GPU_EFFECTS.contains(&e.effect.as_str()) { FxOp::eval_masked(e, &cx, w, h).filter(FxOp::gpu_ok) } else { None }
        })
        .collect::<Option<Vec<_>>>()
}

/// Whether the frame of `seq` at `t` and render `scale` can be planned as layers for a device that
/// runs `caps`: no adjustment layer it can't run ([`adjustment_ops`]) and no transition the
/// compositor cannot mix itself is showing (a transition into or out of an adjustment layer counts,
/// also on the side of the cut where the other clip is).
pub(crate) fn layered_at(project: &Project, seq: &Sequence, t: Tick, scale: f32, caps: DeviceCaps) -> bool {
    if seq.timeline_color.has_enabled_nodes() && timeline_color_ops(project, seq, t, scale, caps).is_none() {
        return false;
    }
    let adjustment = |it: &TrackItem| is_adjustment(project, it);
    for tr in &seq.video_tracks {
        if !tr.enabled {
            continue;
        }
        let has_track_fx = tr.effects.iter().any(|e| e.enabled && e.def().is_some_and(|d| !d.intrinsic));
        if has_track_fx
            && (tr.transitions.iter().any(|x| x.range().contains(t))
                || tr.item_at(t).is_some_and(|it| it.enabled && adjustment(it))
                || track_effects_ops(project, seq, tr, t, scale, caps).is_none())
        {
            return false;
        }
        if let Some(trn) = tr.transitions.iter().find(|x| x.range().contains(t)) {
            if !simple_transition(&trn.effect.effect) && !crate::transitions::gpu_supports(&trn.effect.effect) {
                return false;
            }
            if [trn.from, trn.to].into_iter().flatten().filter_map(|c| tr.item(c)).any(adjustment) {
                return false;
            }
        }
        if let Some(it) = tr.item_at(t)
            && it.enabled
            && adjustment(it)
            && adjustment_ops(project, seq, it, t, scale, caps).is_none()
        {
            return false;
        }
    }
    true
}

/// Plan the adjustment layer `item` of `seq` at `t` as a [`PlanStep::Adjust`]. One
/// [`adjustment_ops`] declines sends the frame to the CPU ([`layered_at`] has declined the frame
/// already then).
fn push_adjustment(sc: Scene, item: &TrackItem, out: &mut PlanStack) {
    match adjustment_ops(sc.project, sc.seq, item, sc.t, sc.opts.scale, sc.caps) {
        Some((ops, opacity, blend, mask)) => out.push_adjust(ops, opacity, blend, mask),
        None => out.cpu_only = true,
    }
}

/// Push the layers of every video track of the scene's sequence at its time, bottom track first
/// (the sequence must be [`layered_at`] that time).
fn push_tracks(sc: Scene, layers: &mut PlanStack) {
    let Scene { project, seq, t, opts, .. } = sc;
    let (w, h) = output_size(seq, opts.scale);
    for tr in &seq.video_tracks {
        if layers.exhausted {
            return;
        }
        if !tr.enabled {
            continue;
        }
        if let Some(trn) = tr.transitions.iter().find(|x| x.range().contains(t)) {
            // These dissolves are symmetric: Reverse (play B→A backwards) renders the same frames.
            let p = trn.progress(t) as f32;
            let a = trn.from.and_then(|id| tr.item(id)).filter(|i| i.enabled);
            let b = trn.to.and_then(|id| tr.item(id)).filter(|i| i.enabled);
            match trn.effect.effect.as_str() {
                id if crate::transitions::gpu_supports(id) => {
                    let mut inputs = [Vec::new(), Vec::new()];
                    for (slot, item) in inputs.iter_mut().zip([a, b]) {
                        if let Some(item) = item {
                            let mut input = PlanStack { defer_cpu: layers.defer_cpu, ..Default::default() };
                            push_item(sc, item, 1.0, Some(Blend::Normal), &mut input);
                            if input.cpu_only {
                                layers.cpu_only = true;
                                return;
                            }
                            let Some(input_layers) = input.into_layers(w, h) else {
                                layers.exhausted = true;
                                return;
                            };
                            *slot = input_layers;
                        }
                    }
                    let progress = if trn.reverse {
                        inputs.swap(0, 1);
                        1.0 - p
                    } else {
                        p
                    };
                    layers.push_transition(inputs, trn.effect.clone(), progress, opts.scale);
                }
                "dip_to_black" | "dip_to_white" => {
                    let col = if trn.effect.effect == "dip_to_black" { [0.0, 0.0, 0.0, 1.0] } else { [1.0, 1.0, 1.0, 1.0] };
                    layers.push(PlanLayer::new(Arc::new(VideoFrame::rgba_f32(1, 1, col.to_vec())), Affine::scale(w as f64, h as f64), 1.0, Blend::Normal));
                    let (it, k) = if p < 0.5 { (a, 1.0 - p * 2.0) } else { (b, (p - 0.5) * 2.0) };
                    if let Some(it) = it {
                        push_item(sc, it, k, Some(Blend::Normal), layers);
                    }
                }
                _ => {
                    // cross dissolve: A at full, B over it at p (premultiplied over == linear mix when A is opaque)
                    if let Some(it) = a {
                        push_item(sc, it, 1.0 - if b.is_none() { p } else { 0.0 }, Some(Blend::Normal), layers);
                    }
                    if let Some(it) = b {
                        push_item(sc, it, p, Some(Blend::Normal), layers);
                    }
                }
            }
            continue;
        }
        let Some(item) = tr.item_at(t) else { continue };
        if !item.enabled {
            continue;
        }
        if is_adjustment(project, item) {
            if opts.effects {
                push_adjustment(sc, item, layers);
            }
            continue;
        }
        if opts.effects && tr.effects.iter().any(|e| e.enabled && e.def().is_some_and(|d| !d.intrinsic)) {
            let Some(t_ops) = track_effects_ops(project, seq, tr, t, opts.scale, sc.caps) else {
                layers.cpu_only = true;
                return;
            };
            let mut sub = PlanStack { defer_cpu: layers.defer_cpu, ..Default::default() };
            push_item(sc, item, 1.0, None, &mut sub);
            if sub.cpu_only {
                layers.cpu_only = true;
                return;
            }
            if sub.exhausted {
                layers.exhausted = true;
                return;
            }
            let Some(mut sub_layers) = sub.into_layers(w, h) else {
                layers.exhausted = true;
                return;
            };
            if sub_layers.len() == 1 && near_identity(&sub_layers[0].matrix) && sub_layers[0].size() == (w as u32, h as u32) {
                let mut layer = sub_layers.remove(0);
                if let Some(fx_arc) = &mut layer.fx {
                    Arc::make_mut(fx_arc).ops.extend(t_ops);
                } else {
                    layer.fx = Some(Arc::new(LayerFx { size: (w as u32, h as u32), decimation: 1, turns: 0, ops: t_ops }));
                }
                layers.push(layer);
            } else {
                layers.cpu_only = true;
                return;
            }
            continue;
        }
        push_item(sc, item, 1.0, None, layers);
    }
}

/// Whether a nested sequence can be drawn by pushing its own layers into the plan of the sequence
/// it is in, instead of being rendered to an image on the CPU first. Compositing its layers one
/// by one over what is below gives the same picture as compositing them together first only when
/// they all blend Normal, and the frame must be one that plans as layers in the same colour
/// pipeline. An adjustment layer inside it would adjust the outer tracks below too, so it keeps
/// the nested sequence on the CPU.
fn nest_is_plain(project: &Project, seq: &Sequence, nested: &Sequence, ft: Tick, scale: f32, caps: DeviceCaps) -> bool {
    nested.settings.color == seq.settings.color
        && (nested.settings.width, nested.settings.height) == (seq.settings.width, seq.settings.height)
        && layered_at(project, nested, ft, scale, caps)
        && !nested.video_tracks.iter().any(|tr| tr.enabled && tr.item_at(ft).is_some_and(|i| i.enabled && is_adjustment(project, i)))
        && !nested.video_tracks.iter().any(|tr| tr.enabled && tr.transitions.iter().any(|t| t.range().contains(ft) && !simple_transition(&t.effect.effect)))
        && nested.video_tracks.iter().filter(|tr| tr.enabled).all(|tr| {
            tr.transitions.iter().any(|x| x.range().contains(ft))
                || tr.item_at(ft).filter(|i| i.enabled).is_none_or(|i| crate::opacity_blend(i, i.effect_time_at(ft)).1 == Blend::Normal)
        })
}

/// What a layer is pushed against: the sequence at time `t`, how it is rendered, what the
/// compositing device runs and how many nests were followed to reach it.
#[derive(Clone, Copy)]
struct Scene<'a> {
    project: &'a Project,
    seq: &'a Sequence,
    t: Tick,
    opts: RenderOptions,
    caps: DeviceCaps,
    sources: &'a dyn SourceProvider,
    nest: u32,
}

/// Push the layer(s) of `item`. `blend` overrides the item's own blend mode: inside a transition
/// the CPU reference mixes the clips and composites the result Normal, ignoring their modes.
/// `nest` counts the multi-camera clips already followed to reach `item` (see
/// [`crate::MAX_NEST_DEPTH`]).
fn push_item(sc: Scene, item: &TrackItem, extra_opacity: f32, blend: Option<Blend>, out: &mut PlanStack) {
    let Scene { project, seq, t, opts, caps, sources, nest } = sc;
    if out.exhausted {
        return;
    }
    // frame time (`ft`) vs. effect time (`mt`): they differ inside a frame hold without Hold Filters
    let ft = item.source_time_at(t);
    let mt = item.effect_time_at(t);
    let (op, own) = crate::opacity_blend(item, mt);
    let bl = blend.unwrap_or(own);
    // A multi-camera clip that only shows its angle (no effects, untransformed, same frame size)
    // draws the angle's clip directly: no CPU pass over the nested sequence.
    if let Some(ItemKind::Sequence(nested)) = project.item(item.item).map(|p| &p.kind)
        && nest < crate::MAX_NEST_DEPTH
        && let Some(angle) = item.multicam_angle(nested)
        && !(opts.effects && crate::has_standard_or_group_effects(seq, item))
        && (nested.settings.width, nested.settings.height) == (seq.settings.width, seq.settings.height)
        && near_identity(&motion_matrix(seq, item, (nested.settings.width, nested.settings.height), Some(nested.settings.par), mt))
        && let Some(tr) = nested.angle_video_track_index(angle).and_then(|i| nested.video_tracks.get(i))
        && !tr.transitions.iter().any(|x| x.range().contains(ft))
        && tr.item_at(ft).is_none_or(|i| crate::opacity_blend(i, i.effect_time_at(ft)).1 != Blend::Dissolve)
    {
        // Inside the nested sequence the angle's clip is composited onto an empty canvas, where
        // every mode but Dissolve is Normal; the multicam clip's own mode then applies to it.
        if let Some(inner) = tr.item_at(ft).filter(|i| i.enabled) {
            push_item(Scene { seq: nested, t: ft, nest: nest + 1, ..sc }, inner, extra_opacity * op, Some(bl), out);
        }
        return;
    }
    // A nested sequence that is only shown (no effects, untransformed, fully opaque, blending
    // Normal) contributes its own layers: the compositor draws them like the clips of this
    // sequence, with no CPU pass over the nested sequence. Its captions are part of its picture.
    if let Some(ItemKind::Sequence(nested)) = project.item(item.item).map(|p| &p.kind)
        && nest < crate::MAX_NEST_DEPTH
        && item.multicam_angle(nested).is_none()
        && !(opts.effects && crate::has_standard_or_group_effects(seq, item))
        && !item.has_opacity_masks()
        && bl == Blend::Normal
        && extra_opacity * op >= 1.0 - 1e-6
        && near_identity(&motion_matrix(seq, item, (nested.settings.width, nested.settings.height), Some(nested.settings.par), mt))
        && nest_is_plain(project, seq, nested, ft, opts.scale, caps)
    {
        push_tracks(Scene { seq: nested, t: ft, nest: nest + 1, ..sc }, out);
        if out.exhausted {
            return;
        }
        let (w, h) = output_size(nested, opts.scale);
        for o in crate::caption_overlays(nested, ft, w, h) {
            out.push(PlanLayer::new(
                Arc::new(VideoFrame::rgba_f32(o.w as u32, o.h as u32, o.px)),
                Affine::translate(o.x as f64, o.y as f64),
                1.0,
                Blend::Normal,
            ));
        }
        return;
    }
    // Graphic clips without standard effects: the layers are rasterised (cached) into one tight
    // image the GPU places as a layer.
    if !(opts.effects && crate::has_standard_or_group_effects(seq, item) || item.has_opacity_masks())
        && project.item(item.item).is_some_and(|p| matches!(p.kind, ItemKind::Graphic { .. }))
    {
        let Some(size) = crate::source_size(project, item.item) else { return };
        let (w, h) = output_size(seq, opts.scale);
        let m = Affine::scale(opts.scale as f64, opts.scale as f64).then_apply(&motion_matrix(seq, item, size, None, mt));
        if let Some((img, x, y)) = crate::graphic_clip::render_graphic_tight(item, mt, size, &m, w, h) {
            out.push(PlanLayer::new(cpu_frame(img), Affine::translate(x as f64, y as f64), op * extra_opacity, bl));
        }
        return;
    }
    if project.item(item.item).is_some_and(|p| matches!(p.kind, ItemKind::Graphic { .. })) && gpu_chain_status(project, seq, item, opts) == Some(true) {
        let Some(size) = crate::source_size(project, item.item) else { return };
        let motion = motion_matrix(seq, item, size, None, mt);
        let lin = ((motion.a * motion.a + motion.b * motion.b).sqrt()).max((motion.c * motion.c + motion.d * motion.d).sqrt());
        let want = (lin * opts.scale as f64).clamp(1.0 / 64.0, 1.0) as f32;
        let (gw, gh) = (((size.0 as f32 * want).ceil() as usize).max(1), ((size.1 as f32 * want).ceil() as usize).max(1));
        let px_scale = gw as f32 / size.0.max(1) as f32;
        let m =
            Affine::scale(opts.scale as f64, opts.scale as f64).then_apply(&motion).then_apply(&Affine::scale(1.0 / px_scale as f64, 1.0 / px_scale as f64));
        let has_active_matte = item.effects.iter().any(|e| e.enabled && e.effect == "track_matte" && crate::vfx::chv(e, "matte") > 0);
        if out.defer_cpu && has_active_matte {
            out.cpu_only = true;
            return;
        }
        let plan_env = PlanEnv {
            project,
            seq,
            t,
            opts,
            sources,
            layer_to_output: m,
            clip_seconds: item.duration.seconds(),
            clip_offset: (t - item.start).seconds(),
            frame_rate: seq.settings.frame_rate.as_f64(),
            seq_size: (seq.settings.width, seq.settings.height),
            src_size: size,
            clip_key: item.id.0,
        };
        let cx = crate::effects::FxCtx {
            t: mt,
            px_scale: px_scale.min(crate::MAX_EFFECT_PX_SCALE),
            mask_scale: px_scale,
            seconds: (t - item.start).seconds(),
            timecode: "",
            clip_name: &item.name,
            project: Some(project),
            env: Some(&plan_env),
            frame_rate: seq.settings.frame_rate.as_f64(),
            working: seq.settings.color.working,
        };
        if let Some(ops) = eval_clip_gpu_ops(project, seq, item, &cx, gw, gh, opts.effects) {
            let mut img = crate::Image::new(gw, gh);
            crate::graphic_clip::render_graphic(item, mt, size, &Affine::scale(want as f64, want as f64), &mut img);
            let fx = LayerFx { size: (gw as u32, gh as u32), decimation: 1, turns: 0, ops };
            out.push(PlanLayer { frame: cpu_frame(img), matrix: m, opacity: op * extra_opacity, blend: bl, fx: Some(Arc::new(fx)), input: None });
            return;
        }
    }
    let mut decoded_media = false;
    let is_graphic = project.item(item.item).is_some_and(|p| matches!(p.kind, ItemKind::Graphic { .. }));
    if !is_graphic && let Some(has_fx) = gpu_chain_status(project, seq, item, opts) {
        let Some(src) = sources.source(item.item) else { return };
        let Some(size) = crate::source_size(project, item.item) else { return };
        let motion = motion_matrix(seq, item, size, crate::source_par(project, item.item), mt);
        let lin = ((motion.a * motion.a + motion.b * motion.b).sqrt()).max((motion.c * motion.c + motion.d * motion.d).sqrt());
        let want = (lin * opts.scale as f64).clamp(1.0 / 64.0, 1.0) as f32;
        let time = crate::video_source_time(item, t, src.info().frame_rate());
        // The GPU turns the frame as decoded, the container's display rotation folded into the
        // layer's matrix or its effect stage: turning a 4K frame on the CPU is too slow to play (#3467).
        let Ok((frame, turns)) = src.video_frame_unturned(FrameRequest { time, scale: want }) else { return };
        decoded_media = true;
        let upright = |f: &VideoFrame| if turns % 2 == 1 { (f.height, f.width) } else { (f.width, f.height) };
        let cs = crate::colorman::source_space(project, item.item, &frame);
        // HDR and wide-gamut media on a Rec. 709 sequence is converted on the GPU too (#965); log
        // media and other pipelines are converted on the CPU (below), and so are blended
        // in-between frames (Frame Blending / Optical Flow on speed-changed or rate-conformed clips)
        let pipe = &seq.settings.color;
        let input = if crate::colorman::needs_management(pipe, cs, &frame) { crate::colorman::gpu_input(project, item.item, pipe, cs, &frame) } else { None };
        let plain = (input.is_some() || !crate::colorman::needs_management(pipe, cs, &frame))
            && crate::media_interpolation(item, t, &src, seq.settings.frame_rate).is_none();
        if plain && has_fx {
            // GPU effect stage: the working image the CPU would decode (`base_layer`), the
            // effects evaluated for it, placed as `item_layer` places it
            let (fw, fh) = upright(&frame);
            let n = crate::decimation(fw as f32, size.0 as f32 * want);
            let (lw, lh) = ((fw as usize / n).max(1), (fh as usize / n).max(1));
            let px_scale = lw as f32 / size.0.max(1) as f32;
            let tc = "";
            let m = Affine::scale(opts.scale as f64, opts.scale as f64)
                .then_apply(&motion)
                .then_apply(&Affine::scale(1.0 / px_scale as f64, 1.0 / px_scale as f64));
            let has_active_matte = item.effects.iter().any(|e| e.enabled && e.effect == "track_matte" && crate::vfx::chv(e, "matte") > 0);
            if !(out.defer_cpu && has_active_matte) {
                let plan_env = PlanEnv {
                    project,
                    seq,
                    t,
                    opts,
                    sources,
                    layer_to_output: m,
                    clip_seconds: item.duration.seconds(),
                    clip_offset: (t - item.start).seconds(),
                    frame_rate: seq.settings.frame_rate.as_f64(),
                    seq_size: (seq.settings.width, seq.settings.height),
                    src_size: size,
                    clip_key: item.id.0,
                };
                let cx = crate::effects::FxCtx {
                    t: mt,
                    // as the CPU path: effect sizes are capped, mask outlines use the true ratio
                    px_scale: px_scale.min(crate::MAX_EFFECT_PX_SCALE),
                    mask_scale: px_scale,
                    seconds: (t - item.start).seconds(),
                    timecode: tc,
                    clip_name: &item.name,
                    project: Some(project),
                    env: Some(&plan_env),
                    frame_rate: seq.settings.frame_rate.as_f64(),
                    working: seq.settings.color.working,
                };
                if let Some(ops) = eval_clip_gpu_ops(project, seq, item, &cx, lw, lh, opts.effects) {
                    let fx = LayerFx { size: (lw as u32, lh as u32), decimation: n as u32, turns, ops };
                    out.push(PlanLayer { frame, matrix: m, opacity: op * extra_opacity, blend: bl, fx: Some(Arc::new(fx)), input });
                    return;
                }
            }
        } else if plain {
            // Draft playback at reduced resolution: hand over planes box-filtered to the size
            // drawn instead of the full picture (a quarter at 1/2, a sixteenth at 1/4 of the
            // upload and sampling). The mean is taken over Y'CbCr codes, not linear light as
            // the shader's supersampling does, so this stays limited to the opt-in draft mode.
            let n = if filmcraft_media::cancel::draft() { crate::decimation(upright(&frame).0 as f32, size.0 as f32 * want) } else { 1 };
            let frame = match frame.box_decimated(n) {
                Some(small) => Arc::new(small),
                None => frame,
            };
            let px_scale = upright(&frame).0 as f64 / size.0.max(1) as f64;
            let m = Affine::scale(opts.scale as f64, opts.scale as f64)
                .then_apply(&motion)
                .then_apply(&Affine::scale(1.0 / px_scale, 1.0 / px_scale))
                .then_apply(&quarter_turns(turns, frame.width as f64, frame.height as f64));
            out.push(PlanLayer { input, ..PlanLayer::new(frame, m, op * extra_opacity, bl) });
            return;
        }
    }
    if out.defer_cpu {
        if !decoded_media {
            prefetch_item_source(project, seq, item, t, opts, sources);
        }
        out.cpu_only = true;
        return;
    }
    // CPU-rendered layer (standard effects): drawn by the GPU as a pre-rendered canvas image.
    let tc = filmcraft_time::format_time(t, seq.settings.frame_rate, seq.settings.drop_frame, filmcraft_time::TimeDisplay::Timecode, 48_000);
    if let Some((img, op2, _)) = crate::item_layer(project, seq, item, t, opts, sources, &tc) {
        out.push(PlanLayer::new(cpu_frame(img), Affine::IDENTITY, op2 * extra_opacity, bl));
    }
}

fn prefetch_item_source(project: &Project, seq: &Sequence, item: &TrackItem, t: Tick, opts: RenderOptions, sources: &dyn SourceProvider) {
    let Some(src) = sources.source(item.item) else { return };
    let Some(size) = crate::source_size(project, item.item) else { return };
    let mt = item.effect_time_at(t);
    let motion = motion_matrix(seq, item, size, crate::source_par(project, item.item), mt);
    let lin = ((motion.a * motion.a + motion.b * motion.b).sqrt()).max((motion.c * motion.c + motion.d * motion.d).sqrt());
    let want = (lin * opts.scale as f64).clamp(1.0 / 64.0, 1.0) as f32;
    let time = crate::video_source_time(item, t, src.info().frame_rate());
    let _ = src.video_frame_unturned(FrameRequest { time, scale: want });
}

fn prefetch_sequence_sources(project: &Project, seq: &Sequence, t: Tick, opts: RenderOptions, sources: &dyn SourceProvider) {
    for tr in &seq.video_tracks {
        if !tr.enabled {
            continue;
        }
        if let Some(trn) = tr.transitions.iter().find(|x| x.range().contains(t)) {
            for item in [trn.from, trn.to].into_iter().flatten().filter_map(|id| tr.item(id)).filter(|i| i.enabled) {
                prefetch_item_source(project, seq, item, t, opts, sources);
            }
            continue;
        }
        if let Some(item) = tr.item_at(t).filter(|i| i.enabled) {
            prefetch_item_source(project, seq, item, t, opts, sources);
        }
    }
}

/// Maps a `w`×`h` frame's pixels to the frame turned clockwise by `q` quarter turns, as
/// [`VideoFrame::rotated`] turns it.
pub fn quarter_turns(q: u8, w: f64, h: f64) -> Affine {
    match q % 4 {
        1 => Affine { a: 0.0, b: 1.0, c: -1.0, d: 0.0, e: h, f: 0.0 },
        2 => Affine { a: -1.0, b: 0.0, c: 0.0, d: -1.0, e: w, f: h },
        3 => Affine { a: 0.0, b: -1.0, c: 1.0, d: 0.0, e: 0.0, f: w },
        _ => Affine::IDENTITY,
    }
}

fn near_identity(m: &Affine) -> bool {
    (m.a - 1.0).abs() < 1e-9 && (m.d - 1.0).abs() < 1e-9 && m.b.abs() < 1e-9 && m.c.abs() < 1e-9 && m.e.abs() < 1e-6 && m.f.abs() < 1e-6
}

struct PlanEnv<'a> {
    project: &'a Project,
    seq: &'a Sequence,
    t: Tick,
    opts: RenderOptions,
    sources: &'a dyn SourceProvider,
    layer_to_output: Affine,
    clip_seconds: f64,
    clip_offset: f64,
    frame_rate: f64,
    seq_size: (u32, u32),
    src_size: (u32, u32),
    clip_key: u64,
}

impl crate::vfx::FxEnv for PlanEnv<'_> {
    fn frame(&self, _dt: f64, _upto: &filmcraft_project::EffectInstance) -> Option<crate::Image> {
        None
    }
    fn source_frame(&self, _dt: f64, _scale: f32) -> Option<crate::Image> {
        None
    }
    fn track(&self, index: usize) -> Option<crate::Image> {
        if self.opts.depth >= 4 || index >= self.seq.video_tracks.len() {
            return None;
        }
        let o = RenderOptions { captions: false, working_output: true, depth: self.opts.depth + 1, ..self.opts };
        Some(crate::render_seq_tracks(self.project, self.seq, self.t, o, self.sources, Some(index)))
    }
    fn layer_to_output(&self) -> Affine {
        self.layer_to_output
    }
    fn clip_seconds(&self) -> f64 {
        self.clip_seconds
    }
    fn clip_offset(&self) -> f64 {
        self.clip_offset
    }
    fn frame_rate(&self) -> f64 {
        self.frame_rate
    }
    fn media_timecode(&self) -> String {
        String::new()
    }
    fn file_name(&self) -> String {
        String::new()
    }
    fn sequence_name(&self) -> String {
        String::new()
    }
    fn sequence_size(&self) -> (u32, u32) {
        self.seq_size
    }
    fn source_size(&self) -> (u32, u32) {
        self.src_size
    }
    fn clip_key(&self) -> u64 {
        self.clip_key
    }
}

/// A layer's working image with its effects applied, on the CPU (the reference for the GPU
/// effect stage).
pub fn effect_image(frame: &VideoFrame, fx: &LayerFx) -> crate::Image {
    effect_image_with(frame, fx, None)
}

/// [`effect_image`] of a colour-managed layer ([`PlanLayer::input`]).
pub fn effect_image_with(frame: &VideoFrame, fx: &LayerFx, input: Option<&filmcraft_color::InputTransform>) -> crate::Image {
    let mut img = turned(linear_image(frame, fx.decimation.max(1) as usize, input), fx.turns);
    for op in &fx.ops {
        op.apply(&mut img);
    }
    img
}

/// Execute a plan on the CPU (reference for the GPU compositor).
pub fn execute_cpu(plan: &FramePlan) -> crate::Image {
    match plan {
        FramePlan::Image(img) => img.clone(),
        FramePlan::Composite { width, height, steps } => {
            let mut canvas = crate::Image::new(*width, *height);
            for step in steps {
                match step {
                    PlanStep::Layers(layers) => execute_layers(&mut canvas, layers),
                    PlanStep::Transition { inputs, effect, progress, scale } => {
                        let [a, b] = inputs.each_ref().map(|layers| {
                            let mut input = crate::Image::new(*width, *height);
                            execute_layers(&mut input, layers);
                            input
                        });
                        let mixed = crate::transitions::apply_scaled(effect, &a, &b, *progress, *scale);
                        crate::blend::composite(&mut canvas, &mixed, 1.0, Blend::Normal);
                    }
                    PlanStep::Adjust { ops, opacity, blend, mask } => {
                        if *blend == Blend::Normal {
                            if *opacity >= 1.0 - 1e-6 && mask.is_none() {
                                for op in ops {
                                    op.apply(&mut canvas);
                                }
                            } else {
                                FxOp::AdjustMix { inner: ops.clone(), opacity: *opacity, mask: mask.clone() }.apply(&mut canvas);
                            }
                        } else {
                            let mut adj = canvas.clone();
                            for op in ops {
                                op.apply(&mut adj);
                            }
                            if let Some(m) = mask.as_ref().filter(|m| m.is_valid_for(adj.w as u32, adj.h as u32)) {
                                crate::mask::scale_by(&mut adj, &m.resolve_cov());
                            }
                            crate::blend::composite(&mut canvas, &adj, *opacity, *blend);
                        }
                    }
                    PlanStep::Display(pipe) => crate::colorman::to_display(&mut canvas, pipe),
                }
            }
            canvas
        }
        FramePlan::Layers { width, height, layers } => {
            let mut canvas = crate::Image::new(*width, *height);
            execute_layers(&mut canvas, layers);
            canvas
        }
    }
}

/// A layer's frame (box-decimated by `n`) as a linear working image: the default decode, or
/// `input`'s table and pixel stage as `colorman::decode` runs them.
fn linear_image(frame: &VideoFrame, n: usize, input: Option<&filmcraft_color::InputTransform>) -> crate::Image {
    let (w, h, px) = frame.to_linear_f32_decimated_with(n, input.map(|t| &t.table));
    let mut img = crate::Image { w, h, px };
    if let Some(t) = input.filter(|t| t.has_pixel_stage()) {
        img.map_rgb(|c, _, _| t.apply(c));
    }
    img
}

/// `img` turned clockwise by `q` quarter turns, as [`VideoFrame::rotated`] turns a frame.
fn turned(img: crate::Image, q: u8) -> crate::Image {
    if q.is_multiple_of(4) {
        return img;
    }
    let (w, h) = (img.w, img.h);
    let (ow, oh) = if q % 2 == 1 { (h, w) } else { (w, h) };
    let mut px = vec![0.0; img.px.len()];
    for (i, p) in img.px.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        let (ox, oy) = match q % 4 {
            1 => (h - 1 - y, x),
            2 => (w - 1 - x, h - 1 - y),
            _ => (y, w - 1 - x),
        };
        px[(oy * ow + ox) * 4..][..4].copy_from_slice(p);
    }
    crate::Image { w: ow, h: oh, px }
}

fn execute_layers(canvas: &mut crate::Image, layers: &[PlanLayer]) {
    let (width, height) = (canvas.w, canvas.h);
    for l in layers {
        let src = match &l.fx {
            Some(fx) => effect_image_with(&l.frame, fx, l.input.as_deref()),
            None => linear_image(&l.frame, 1, l.input.as_deref()),
        };
        let placed = if l.matrix == Affine::scale(width as f64, height as f64) && src.w == 1 && src.h == 1 {
            crate::Image::filled(width, height, src.get(0, 0))
        } else {
            src.transformed(width, height, &l.matrix)
        };
        crate::blend::composite(canvas, &placed, l.opacity, l.blend);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turns_place_a_frame_as_rotated_turns_it() {
        // 3×2 frame, every pixel distinct
        let px: Vec<f32> = (0..6).flat_map(|i| [i as f32 / 8.0, 0.0, 0.0, 1.0]).collect();
        let frame = VideoFrame::rgba_f32(3, 2, px);
        for q in 0..4u8 {
            let upright = Arc::new(frame.rotated(q));
            let (w, h) = (upright.width as usize, upright.height as usize);
            let want = execute_cpu(&FramePlan::Layers { width: w, height: h, layers: vec![PlanLayer::new(upright, Affine::IDENTITY, 1.0, Blend::Normal)] });
            let m = quarter_turns(q, 3.0, 2.0);
            let got = execute_cpu(&FramePlan::Layers { width: w, height: h, layers: vec![PlanLayer::new(Arc::new(frame.clone()), m, 1.0, Blend::Normal)] });
            assert_eq!(got.px, want.px, "q = {q}");
            // the effect stage's turn of a working image too
            let img = turned(crate::Image { w: 3, h: 2, px: (0..24).map(|i| i as f32).collect() }, q);
            let frame24 = VideoFrame::rgba_f32(3, 2, (0..24).map(|i| i as f32).collect()).rotated(q);
            let filmcraft_frame::PixelData::RgbaF32(px) = &frame24.data else { panic!("rgba f32") };
            assert_eq!((img.w as u32, img.h as u32, &img.px[..]), (frame24.width, frame24.height, &px[..]), "q = {q}");
        }
    }

    #[test]
    fn flattening_an_operation_preserves_its_picture() {
        let frame = Arc::new(VideoFrame::rgba_f32(1, 1, vec![0.25, 0.0, 0.0, 0.5]));
        let steps = vec![PlanStep::Transition {
            inputs: [vec![PlanLayer::new(frame, Affine::IDENTITY, 1.0, Blend::Normal)], vec![]],
            effect: filmcraft_project::find_effect("push").unwrap().instance(),
            progress: 0.0,
            scale: 1.0,
        }];
        let expected = execute_cpu(&FramePlan::Composite { width: 1, height: 1, steps: steps.clone() });
        let layers = PlanStack { steps, exhausted: false, cpu_only: false, layers: 1, ..Default::default() }.into_layers(1, 1).unwrap();
        let got = execute_cpu(&FramePlan::Layers { width: 1, height: 1, layers });
        assert_eq!(got.px, expected.px);
        assert!(got.px.iter().any(|v| *v != 0.0));
    }

    #[test]
    fn layer_plan_has_a_global_budget() {
        let frame = Arc::new(VideoFrame::rgba_f32(1, 1, vec![0.0; 4]));
        let mut stack = PlanStack::default();
        for _ in 0..=MAX_PLAN_LAYERS {
            stack.push(PlanLayer::new(frame.clone(), Affine::IDENTITY, 1.0, Blend::Normal));
        }
        assert!(stack.exhausted);
        assert_eq!(stack.layer_count(), MAX_PLAN_LAYERS);
    }
}
