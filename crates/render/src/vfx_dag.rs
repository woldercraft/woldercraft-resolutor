//! Compiler from [`filmcraft_project::VfxGraph`] into virtual-slot GPU instructions (`VfxDagOp`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use filmcraft_geom::Affine;
use filmcraft_project::{LayerBlendMode, MergeOperator, VfxEndpoint, VfxGraph, VfxInputSlot, VfxNode, VfxNodeId, VfxNodeKind, VfxNodeSettings};

use crate::color_graph::MAX_DAG_SLOTS;
use crate::effects::FxCtx;
use crate::gpufx::{FxOp, GPU_EFFECTS, MaskCoverage, Resample};
use crate::image::Image;
use crate::vfx_graph::{apply_node_settings_raw, composite_merge, is_concat_transform, transform_affine_and_opacity};

const MAX_COMPILE_DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum VfxDagMask {
    Coverage(MaskCoverage),
    ImageSlot(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct VfxDagSettings {
    pub blend: f32,
    pub channels: [bool; 4],
    pub invert_mask: bool,
    pub multiply_by_mask: bool,
    pub mask: Option<VfxDagMask>,
}

impl VfxDagSettings {
    pub fn is_identity(&self) -> bool {
        self.mask.is_none() && (self.blend - 1.0).abs() <= 1e-5 && !self.multiply_by_mask && self.channels == [true, true, true, true]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum VfxDagInstr {
    MaskWhite { cov: MaskCoverage, out_slot: u8 },
    Zero { out_slot: u8 },
    Effect { in_slot: u8, ops: Vec<FxOp>, settings: VfxDagSettings, out_slot: u8 },
    Merge { bg_slot: u8, fg_slot: u8, fg_xform: Option<FxOp>, blend_mode: LayerBlendMode, operator: MergeOperator, settings: VfxDagSettings, out_slot: u8 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct VfxDagOp {
    pub num_slots: u8,
    pub output_slot: u8,
    pub instrs: Vec<VfxDagInstr>,
}

/// Conservative planner precheck: whether all enabled effects reachable from `MediaOut` are in
/// [`GPU_EFFECTS`] and the graph fits inside the virtual DAG slot budget.
pub fn vfx_graph_gpu_ok(graph: &VfxGraph) -> bool {
    let mut visited = HashSet::new();
    let mut stack = vec![VfxEndpoint::MediaOut];
    let mut node_count = 0usize;
    while let Some(ep) = stack.pop() {
        if !visited.insert(ep) {
            continue;
        }
        match ep {
            VfxEndpoint::MediaIn => {}
            VfxEndpoint::MediaOut => {
                if let Some(edge) = graph.edges.iter().find(|e| e.to == VfxEndpoint::MediaOut && e.to_slot == VfxInputSlot::Main) {
                    stack.push(edge.from);
                }
            }
            VfxEndpoint::Node(id) => {
                let Some(node) = graph.node(id) else { return false };
                node_count += 1;
                if node_count >= MAX_DAG_SLOTS {
                    return false;
                }
                if node.enabled && matches!(node.kind, VfxNodeKind::Effect(_) | VfxNodeKind::Instance { .. }) {
                    let Some(fx) = graph.resolve_effect(id) else { continue };
                    if fx.enabled && !GPU_EFFECTS.contains(&fx.effect.as_str()) {
                        return false;
                    }
                }
                for edge in &graph.edges {
                    if edge.to == VfxEndpoint::Node(id) {
                        stack.push(edge.from);
                    }
                }
            }
        }
    }
    true
}

struct Compiler<'a, 'cx> {
    graph: &'a VfxGraph,
    cx: &'a FxCtx<'cx>,
    w: usize,
    h: usize,
    next_slot: u8,
    memo: HashMap<VfxEndpoint, u8>,
    visiting: HashSet<VfxNodeId>,
    instrs: Vec<VfxDagInstr>,
}

impl<'a, 'cx> Compiler<'a, 'cx> {
    fn alloc(&mut self) -> Option<u8> {
        if (self.next_slot as usize) >= MAX_DAG_SLOTS {
            return None;
        }
        let s = self.next_slot;
        self.next_slot += 1;
        Some(s)
    }

    fn incoming(&self, to: VfxEndpoint, slot: VfxInputSlot) -> Option<VfxEndpoint> {
        self.graph.edges.iter().find(|e| e.to == to && e.to_slot == slot).map(|e| e.from)
    }

    fn compile_settings(&mut self, node_id: VfxNodeId, s: &VfxNodeSettings, depth: usize) -> Option<VfxDagSettings> {
        let mask_ep = self.incoming(VfxEndpoint::Node(node_id), VfxInputSlot::EffectMask);
        let mask = match mask_ep {
            None => None,
            Some(VfxEndpoint::Node(mid)) if self.graph.node(mid).is_some_and(|mn| matches!(mn.kind, VfxNodeKind::Mask(_))) => {
                let mn = self.graph.node(mid)?;
                if !mn.enabled {
                    None
                } else if let VfxNodeKind::Mask(m) = &mn.kind {
                    let flat = crate::mask::prepare(std::slice::from_ref(m), self.cx.t, self.cx.px_scale);
                    if flat.iter().any(|fm| fm.mode != filmcraft_project::MaskMode::None) {
                        let cov = MaskCoverage::from_flat(self.w as u32, self.h as u32, Arc::new(flat));
                        if !cov.is_finite() {
                            return None;
                        }
                        Some(VfxDagMask::Coverage(cov))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            Some(ep) => Some(VfxDagMask::ImageSlot(self.compile_ep(ep, depth + 1)?)),
        };
        let blend = (s.blend.f64_at(self.cx.t) as f32).clamp(0.0, 1.0);
        if !blend.is_finite() {
            return None;
        }
        Some(VfxDagSettings { blend, channels: s.channels, invert_mask: s.invert_mask, multiply_by_mask: s.multiply_by_mask, mask })
    }

    fn compile_ep(&mut self, ep: VfxEndpoint, depth: usize) -> Option<u8> {
        if depth >= MAX_COMPILE_DEPTH {
            return None;
        }
        if let Some(&slot) = self.memo.get(&ep) {
            return Some(slot);
        }
        let slot = match ep {
            VfxEndpoint::MediaIn => 0,
            VfxEndpoint::MediaOut => match self.incoming(VfxEndpoint::MediaOut, VfxInputSlot::Main) {
                Some(src) => self.compile_ep(src, depth + 1)?,
                None => 0,
            },
            VfxEndpoint::Node(id) => {
                if !self.visiting.insert(id) {
                    return None;
                }
                let out = self.compile_node(id, depth);
                self.visiting.remove(&id);
                out?
            }
        };
        self.memo.insert(ep, slot);
        Some(slot)
    }

    fn compile_node(&mut self, id: VfxNodeId, depth: usize) -> Option<u8> {
        let node = self.graph.node(id)?.clone();
        let ep = VfxEndpoint::Node(id);
        let main_src = self.incoming(ep, VfxInputSlot::Main);

        if !node.enabled {
            return match &node.kind {
                VfxNodeKind::Mask(_) => {
                    let out_slot = self.alloc()?;
                    self.instrs.push(VfxDagInstr::Zero { out_slot });
                    Some(out_slot)
                }
                _ => match main_src {
                    Some(src) => self.compile_ep(src, depth + 1),
                    None => Some(0),
                },
            };
        }

        match &node.kind {
            VfxNodeKind::PipeRouter => match main_src {
                Some(src) => self.compile_ep(src, depth + 1),
                None => Some(0),
            },
            VfxNodeKind::Mask(mask) => {
                let out_slot = self.alloc()?;
                let flat = crate::mask::prepare(std::slice::from_ref(mask), self.cx.t, self.cx.px_scale);
                if flat.iter().any(|fm| fm.mode != filmcraft_project::MaskMode::None) {
                    let cov = MaskCoverage::from_flat(self.w as u32, self.h as u32, Arc::new(flat));
                    if !cov.is_finite() {
                        return None;
                    }
                    self.instrs.push(VfxDagInstr::MaskWhite { cov, out_slot });
                } else {
                    self.instrs.push(VfxDagInstr::Zero { out_slot });
                }
                Some(out_slot)
            }
            VfxNodeKind::Effect(_) | VfxNodeKind::Instance { .. } => self.compile_effect_node(&node, main_src, depth),
            VfxNodeKind::Merge { blend_mode, operator, center, size, angle } => {
                let bg_slot = match main_src {
                    Some(s) => self.compile_ep(s, depth + 1)?,
                    None => {
                        let z = self.alloc()?;
                        self.instrs.push(VfxDagInstr::Zero { out_slot: z });
                        z
                    }
                };
                let Some(fg_ep) = self.incoming(ep, VfxInputSlot::Foreground) else {
                    return Some(bg_slot);
                };
                let fg_slot = self.compile_ep(fg_ep, depth + 1)?;
                let settings = self.compile_settings(node.id, &node.settings, depth)?;
                let c_val = center.vec2_at(self.cx.t);
                let s_val = (size.f64_at(self.cx.t) as f32).max(1e-4) as f64;
                let a_val = angle.f64_at(self.cx.t);
                let needs_xform = (c_val.x - 0.5).abs() > 1e-4 || (c_val.y - 0.5).abs() > 1e-4 || (s_val - 1.0).abs() > 1e-4 || a_val.abs() > 1e-4;
                let fg_xform = if needs_xform {
                    let cx_px = c_val.x * self.w as f64;
                    let cy_px = c_val.y * self.h as f64;
                    let m = Affine::translate(cx_px, cy_px)
                        .then_apply(&Affine::rotate_deg(a_val))
                        .then_apply(&Affine::scale(s_val, s_val))
                        .then_apply(&Affine::translate(-(self.w as f64) * 0.5, -(self.h as f64) * 0.5));
                    let op = FxOp::Resample(Resample { inv: Some(m), rect: [u32::MAX; 4], opacity: 1.0 });
                    if !op.gpu_ok() {
                        return None;
                    }
                    Some(op)
                } else {
                    None
                };
                let out_slot = self.alloc()?;
                self.instrs.push(VfxDagInstr::Merge { bg_slot, fg_slot, fg_xform, blend_mode: *blend_mode, operator: *operator, settings, out_slot });
                Some(out_slot)
            }
        }
    }

    fn compile_effect_node(&mut self, node: &VfxNode, main_src: Option<VfxEndpoint>, depth: usize) -> Option<u8> {
        let Some(fx) = self.graph.resolve_effect(node.id) else {
            return match main_src {
                Some(s) => self.compile_ep(s, depth + 1),
                None => Some(0),
            };
        };

        // Concatenated unmodified transforms collapse into a single warp pass.
        if is_concat_transform(self.graph, node, self.cx).is_some()
            && let Some(VfxEndpoint::Node(prev_id)) = main_src
            && self.graph.node(prev_id).is_some_and(|pn| is_concat_transform(self.graph, pn, self.cx).is_some())
        {
            let mut chain = Vec::new();
            let mut cur = VfxEndpoint::Node(node.id);
            let mut guard = 0usize;
            while guard < MAX_COMPILE_DEPTH {
                guard += 1;
                let VfxEndpoint::Node(cid) = cur else { break };
                let Some(cn) = self.graph.node(cid) else { break };
                let Some(cfx) = is_concat_transform(self.graph, cn, self.cx) else { break };
                chain.push(cfx);
                cur = self.incoming(cur, VfxInputSlot::Main).unwrap_or(VfxEndpoint::MediaIn);
            }
            let in_slot = self.compile_ep(cur, depth + 1)?;
            let mut m = Affine::IDENTITY;
            let mut op = 1.0f32;
            for cfx in chain.iter().rev() {
                let (step_m, step_op) = transform_affine_and_opacity(cfx, self.cx, self.w, self.h);
                m = step_m.then_apply(&m);
                op *= step_op;
            }
            let resample = FxOp::Resample(Resample { inv: Some(m), rect: [u32::MAX; 4], opacity: op });
            if !resample.gpu_ok() {
                return None;
            }
            let out_slot = self.alloc()?;
            self.instrs.push(VfxDagInstr::Effect {
                in_slot,
                ops: vec![resample],
                settings: VfxDagSettings { blend: 1.0, channels: [true; 4], invert_mask: false, multiply_by_mask: false, mask: None },
                out_slot,
            });
            return Some(out_slot);
        }

        let in_slot = match main_src {
            Some(s) => self.compile_ep(s, depth + 1)?,
            None => 0,
        };
        let settings = self.compile_settings(node.id, &node.settings, depth)?;
        let ops = if fx.enabled {
            let op = FxOp::eval_masked(&fx, self.cx, self.w, self.h).filter(FxOp::gpu_ok)?;
            vec![op]
        } else {
            Vec::new()
        };
        if ops.is_empty() && settings.is_identity() {
            return Some(in_slot);
        }
        let out_slot = self.alloc()?;
        self.instrs.push(VfxDagInstr::Effect { in_slot, ops, settings, out_slot });
        Some(out_slot)
    }
}

pub fn compile_vfx_graph(graph: &VfxGraph, cx: &FxCtx, w: usize, h: usize) -> Option<VfxDagOp> {
    if graph.is_empty() || w == 0 || h == 0 {
        return None;
    }
    let mut compiler = Compiler { graph, cx, w, h, next_slot: 1, memo: HashMap::new(), visiting: HashSet::new(), instrs: Vec::new() };
    let output_slot = compiler.compile_ep(VfxEndpoint::MediaOut, 0)?;
    Some(VfxDagOp { num_slots: compiler.next_slot.max(1), output_slot, instrs: compiler.instrs })
}

fn eval_mask_for_settings(mask: Option<&VfxDagMask>, slots: &[Image]) -> Option<Vec<f32>> {
    match mask? {
        VfxDagMask::Coverage(cov) => Some(cov.resolve_cov().into_owned()),
        VfxDagMask::ImageSlot(slot) => {
            let src = slots.get(*slot as usize)?;
            let pixels = src.px.as_chunks::<4>().0;
            let has_alpha_var = pixels.iter().any(|p| p[3] < 0.999);
            Some(
                pixels
                    .iter()
                    .map(|p| if has_alpha_var { p[3].clamp(0.0, 1.0) } else { (0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]).clamp(0.0, 1.0) })
                    .collect(),
            )
        }
    }
}

/// CPU mirror of [`VfxDagOp`] for tests and `FxOp::apply`.
pub fn apply_vfx_dag(dag: &VfxDagOp, img: &mut Image) {
    let (w, h) = (img.w, img.h);
    let mut slots = vec![Image::new(w, h); dag.num_slots as usize];
    if let Some(s0) = slots.get_mut(0) {
        *s0 = img.clone();
    }
    for instr in &dag.instrs {
        match instr {
            VfxDagInstr::Zero { out_slot } => {
                if let Some(dst) = slots.get_mut(*out_slot as usize) {
                    *dst = Image::new(w, h);
                }
            }
            VfxDagInstr::MaskWhite { cov, out_slot } => {
                let mut out = Image::new(w, h);
                let c = cov.resolve_cov();
                for (p, &v) in out.px.as_chunks_mut::<4>().0.iter_mut().zip(c.iter()) {
                    let cv = v.clamp(0.0, 1.0);
                    p.copy_from_slice(&[cv, cv, cv, cv]);
                }
                if let Some(dst) = slots.get_mut(*out_slot as usize) {
                    *dst = out;
                }
            }
            VfxDagInstr::Effect { in_slot, ops, settings, out_slot } => {
                let Some(base) = slots.get(*in_slot as usize).cloned() else { continue };
                let mut out = base.clone();
                for op in ops {
                    op.apply(&mut out);
                }
                let matte = eval_mask_for_settings(settings.mask.as_ref(), &slots);
                apply_node_settings_raw(&base, &mut out, settings.blend, settings.channels, settings.invert_mask, settings.multiply_by_mask, matte.as_deref());
                if let Some(dst) = slots.get_mut(*out_slot as usize) {
                    *dst = out;
                }
            }
            VfxDagInstr::Merge { bg_slot, fg_slot, fg_xform, blend_mode, operator, settings, out_slot } => {
                let Some(bg) = slots.get(*bg_slot as usize).cloned() else { continue };
                let Some(mut fg) = slots.get(*fg_slot as usize).cloned() else { continue };
                if let Some(xf) = fg_xform {
                    xf.apply(&mut fg);
                }
                let mut out = bg.clone();
                composite_merge(&mut out, &fg, *blend_mode, *operator);
                let matte = eval_mask_for_settings(settings.mask.as_ref(), &slots);
                apply_node_settings_raw(&bg, &mut out, settings.blend, settings.channels, settings.invert_mask, settings.multiply_by_mask, matte.as_deref());
                if let Some(dst) = slots.get_mut(*out_slot as usize) {
                    *dst = out;
                }
            }
        }
    }
    if let Some(res) = slots.get(dag.output_slot as usize) {
        *img = res.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use filmcraft_color::WorkingSpace;
    use filmcraft_project::{VfxEdge, VfxNodeSettings, VfxPortKind, find_effect};
    use filmcraft_time::Tick;

    #[test]
    fn vfx_dag_rejects_cycles_and_slot_overflow() {
        let cx = FxCtx {
            t: Tick::ZERO,
            px_scale: 1.0,
            seconds: 0.0,
            timecode: "",
            clip_name: "",
            project: None,
            env: None,
            frame_rate: 24.0,
            working: WorkingSpace::Rec709,
            mask_scale: 1.0,
        };
        let inv = find_effect("invert").unwrap().instance();

        // Cycle between node 1 and node 2
        let mut cyc = VfxGraph::new();
        cyc.nodes = vec![
            VfxNode {
                id: VfxNodeId(1),
                kind: VfxNodeKind::Effect(inv.clone()),
                label: None,
                pos: [0.0; 2],
                enabled: true,
                settings: VfxNodeSettings::default(),
            },
            VfxNode {
                id: VfxNodeId(2),
                kind: VfxNodeKind::Effect(inv.clone()),
                label: None,
                pos: [0.0; 2],
                enabled: true,
                settings: VfxNodeSettings::default(),
            },
        ];
        cyc.edges = vec![
            VfxEdge { from: VfxEndpoint::Node(VfxNodeId(2)), to: VfxEndpoint::Node(VfxNodeId(1)), to_slot: VfxInputSlot::Main, kind: VfxPortKind::Image },
            VfxEdge { from: VfxEndpoint::Node(VfxNodeId(1)), to: VfxEndpoint::Node(VfxNodeId(2)), to_slot: VfxInputSlot::Main, kind: VfxPortKind::Image },
            VfxEdge { from: VfxEndpoint::Node(VfxNodeId(2)), to: VfxEndpoint::MediaOut, to_slot: VfxInputSlot::Main, kind: VfxPortKind::Image },
        ];
        assert!(compile_vfx_graph(&cyc, &cx, 16, 16).is_none());

        // Slot overflow (>= MAX_DAG_SLOTS)
        let mut big = VfxGraph::new();
        for i in 1..=(MAX_DAG_SLOTS as u64 + 2) {
            big.nodes.push(VfxNode {
                id: VfxNodeId(i),
                kind: VfxNodeKind::Effect(inv.clone()),
                label: None,
                pos: [0.0; 2],
                enabled: true,
                settings: VfxNodeSettings::default(),
            });
            let from = if i == 1 { VfxEndpoint::MediaIn } else { VfxEndpoint::Node(VfxNodeId(i - 1)) };
            big.edges.push(VfxEdge { from, to: VfxEndpoint::Node(VfxNodeId(i)), to_slot: VfxInputSlot::Main, kind: VfxPortKind::Image });
        }
        big.edges.push(VfxEdge {
            from: VfxEndpoint::Node(VfxNodeId(MAX_DAG_SLOTS as u64 + 2)),
            to: VfxEndpoint::MediaOut,
            to_slot: VfxInputSlot::Main,
            kind: VfxPortKind::Image,
        });
        assert!(!vfx_graph_gpu_ok(&big));
        assert!(compile_vfx_graph(&big, &cx, 16, 16).is_none());
    }
}
