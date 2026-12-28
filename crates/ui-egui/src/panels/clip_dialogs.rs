//! Edit / Clip / File menu dialogs (M3.10): Paste Attributes, Remove Attributes, Offline File,
//! Make Subclip, Edit Subclip, Modify ▸ Audio Channels, Modify ▸ Timecode, Frame Hold Options,
//! Field Options, Clip Speed / Duration, Nest… (Nested Sequence Name), Rename…, and the Close Project,
//! Open Project and Quit "save changes?" prompts.
//!
//! The open dialog lives in `UiState::clip_dialog` (serde): the engine command it runs and the
//! parameters being edited — the same JSON the command takes — so agents can open a dialog from
//! the menu, change `params` with `ui.set`, and click OK. Menu items and shortcuts invoked without
//! params open the dialog; with params the engine command runs directly.
//!
//! Automation ids (`<p>` = the dialog prefix below, `<key>` = a parameter):
//! - every dialog: `<p>.ok`, `<p>.cancel`, and `<p>.<key>` for each control;
//! - Paste Attributes `pasteAttributes.*`: `motion`, `opacity`, `timeRemapping`, `volume`,
//!   `channelVolume`, `panner`, `effects`, `effect.<id>`, `scaleTimes`;
//! - Remove Attributes `removeAttributes.*`: the same without `scaleTimes`, plus `hint` (the line
//!   that says ticked attributes are removed);
//! - Offline File `offlineFile.*`: `fileName`, `name`, `tapeName`, `video`, `audio`, `width`,
//!   `height`, `fps`, `timecode`, `seconds`, `description`;
//! - Nested Sequence Name `nest.*`: `name`;
//! - Rename `rename.*`: `name` (the selected clip, its linked partners, or Project item);
//! - Make Subclip `makeSubclip.*`: `name`, `startFrame`, `endFrame`, `restrictTrims`;
//! - Edit Subclip `editSubclip.*`: `startFrame`, `endFrame`, `restrictTrims`, `convertToMaster`;
//! - Audio Channels `audioChannels.*`: `format.<mono|stereo|5.1|adaptive>`, `count`,
//!   `clip.<n>.ch.<c>` (n, c 0-based);
//! - Timecode `timecode.*`: `timecode`, `tapeName`, `reset`;
//! - Frame Hold Options `frameHold.*`: `enabled`, `holdOn.<in|out|playhead|sourceTimecode|sequenceTime>`,
//!   `timecode`, `holdFilters`;
//! - Field Options `fieldOptions.*`: `reverseFieldDominance`, `processing.<none|alwaysDeinterlace|flickerRemoval>`;
//! - Clip Speed / Duration `speedDuration.*`: `speed`, `duration`, `reverse`, `maintainPitch`, `ripple`,
//!   `interpolation.<frameSampling|frameBlending|opticalFlow>`;
//! - Close Project `closeProject.save`, `closeProject.dontSave`, `closeProject.cancel`;
//! - Open Project (asked once the project to open is chosen, see [`ask_before_open`])
//!   `openProject.save`, `openProject.dontSave`, `openProject.cancel`;
//! - Quit (asked when the window is closed with unsaved changes, see [`intercept_quit`])
//!   `quit.save`, `quit.dontSave`, `quit.cancel`.

use crate::widgets::CenteredDialog as _;
use egui::RichText;
use filmcraft_project::{AudioChannelMap, AudioChannels, ItemKind, TrackKind};
use serde_json::{Value, json};

use crate::FilmcraftApp;
use crate::state::ClipDialogDraft;

type Elems = Vec<(String, egui::Response, String)>;

fn push(elems: &mut Elems, id: impl Into<String>, r: &egui::Response, label: impl Into<String>) {
    let label = label.into();
    crate::widgets::accessible_name(r.clone(), label.clone());
    elems.push((id.into(), r.clone(), label));
}

/// Dialog title and automation prefix of a command's dialog.
fn meta(command: &str) -> Option<(&'static str, &'static str)> {
    Some(match command {
        "edit.pasteAttributes" => (tl!("Paste Attributes"), "pasteAttributes"),
        "edit.removeAttributes" => (tl!("Remove Attributes"), "removeAttributes"),
        "file.newOfflineFile" => (tl!("New Offline File"), "offlineFile"),
        "clip.nest" => (tl!("Nested Sequence Name"), "nest"),
        "clip.makeSubclip" => (tl!("Make Subclip"), "makeSubclip"),
        "clip.editSubclip" => (tl!("Edit Subclip"), "editSubclip"),
        "clip.audioChannels" => (tl!("Modify Clip: Audio Channels"), "audioChannels"),
        "clip.modifyTimecode" => (tl!("Modify Clip: Timecode"), "timecode"),
        "clip.frameHoldOptions" => (tl!("Frame Hold Options"), "frameHold"),
        "clip.fieldOptions" => (tl!("Field Options"), "fieldOptions"),
        "clip.speedDuration" => (tl!("Clip Speed / Duration"), "speedDuration"),
        "sequence.removeSilence" | "clip.removeSilence" => (tl!("Remove Silence"), "removeSilence"),
        "sequence.matchAudioSample" | "clip.matchAudioSample" => (tl!("Match Audio Sample"), "matchAudioSample"),
        "clip.rename" => (tl!("Rename"), "rename"),
        "file.closeProject" => (tl!("Save Project"), "closeProject"),
        "app.quit" => (tl!("Save Project"), "quit"),
        "file.open" => (tl!("Save Project"), "openProject"),
        _ => return None,
    })
}

fn intrinsic_video() -> [(&'static str, &'static str); 3] {
    [("motion", tl!("Motion")), ("opacity", tl!("Opacity")), ("timeRemapping", tl!("Time Remapping"))]
}
fn intrinsic_audio() -> [(&'static str, &'static str); 3] {
    [("volume", tl!("Volume")), ("channelVolume", tl!("Channel Volume")), ("panner", tl!("Panner"))]
}
fn formats() -> [(&'static str, &'static str); 4] {
    [("mono", tl!("Mono")), ("stereo", tl!("Stereo")), ("5.1", "5.1"), ("adaptive", tl!("Adaptive"))]
}
fn hold_on() -> [(&'static str, &'static str); 5] {
    [
        ("in", tl!("In Point")),
        ("out", tl!("Out Point")),
        ("playhead", tl!("Playhead")),
        ("sourceTimecode", tl!("Source Timecode")),
        ("sequenceTime", tl!("Sequence Time")),
    ]
}

/// What Clip ▸ Rename… renames, with its current name: the selected Project item when the Project
/// panel has focus, else the selected Timeline clip (with its linked partners when they are
/// selected too), else the one selected Project item. None when that is ambiguous or empty.
fn rename_target(app: &FilmcraftApp) -> Option<Value> {
    let s = &app.session;
    let item = || match s.state.project_selection[..] {
        [i] => s.project.item(i).map(|it| json!({"item": i.0, "name": it.name})),
        _ => None,
    };
    if app.ui.focused == crate::dock::PanelKind::Project {
        return item();
    }
    let sel = &s.state.selection;
    let Some(&first) = sel.first() else { return item() };
    let q = s.active_sequence()?;
    let (_, it) = q.find_item(first)?;
    // one clip, or one linked picture and its sound
    let one = sel.len() == 1 || (it.link.is_some() && sel.iter().all(|c| q.find_item(*c).is_some_and(|(_, o)| o.link == it.link)));
    one.then(|| json!({"clips": sel.iter().map(|c| c.0).collect::<Vec<_>>(), "name": it.name}))
}

/// Menu / shortcut entry points without params open a dialog. Returns None for other ids.
pub fn route(app: &mut FilmcraftApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    // Open Recent, the Home screen and a dropped project file ask before replacing unsaved
    // changes; File ▸ Open without a path picks the file first (see `ask_before_open`)
    if id == "file.open" {
        return params.get("path").and_then(Value::as_str).map(str::to_string).and_then(|path| ask_before_open(app, &path));
    }
    let empty = params.as_object().is_none_or(|m| m.is_empty());
    if !empty {
        return None;
    }
    // One project is open at a time, so Close All Projects is Close Project: it asks the same "save
    // changes?" question first instead of refusing because there are unsaved changes
    if id == "file.closeAllProjects" {
        return route(app, "file.closeProject", params);
    }
    // Save All on a never-saved project asks where to save, like Save
    if id == "file.saveAll" && app.session.path.is_none() {
        return Some(app.file_dialog("file.save", params));
    }
    if (id == "file.closeProject" && !app.session.is_dirty()) || id == "app.quit" {
        return None;
    }
    meta(id)?;
    if id == "clip.rename" && rename_target(app).is_none() {
        let e = tl!("Select one clip (or a linked clip) in the Timeline, or one item in the Project panel, to rename").to_string();
        app.ui.status = e.clone();
        return Some(Err(e));
    }
    if let Err(e) = filmcraft_engine::find_command(id).map_or(Ok(()), |c| (c.enabled)(&app.session)) {
        app.ui.status = e.clone();
        return Some(Err(e));
    }
    let (params, info) = defaults(app, id);
    app.ui.clip_dialog = Some(ClipDialogDraft { command: id.into(), params, info, error: String::new() });
    Some(Ok(json!({"dialog": meta(id).map(|m| m.1)})))
}

/// Opening the project at `path` from the UI with unsaved changes: Save / Don't Save / Cancel is
/// asked first, as for Close Project (#3843), and the project opens once the answer lets it.
/// None when there is nothing unsaved, so the caller opens it now.
pub fn ask_before_open(app: &mut FilmcraftApp, path: &str) -> Option<Result<Value, String>> {
    if !app.session.is_dirty() {
        return None;
    }
    app.ui.clip_dialog =
        Some(ClipDialogDraft { command: "file.open".into(), params: json!({"path": path}), info: asked_over(&app.session), error: String::new() });
    Some(Ok(json!({"dialog": "openProject"})))
}

/// A request to close the window (Quit, the title bar's close button, the OS): with unsaved
/// changes it is cancelled and Save / Don't Save / Cancel is asked first, as in Premiere (#266).
/// Returns whether the close must be cancelled.
pub fn intercept_quit(app: &mut FilmcraftApp) -> bool {
    if app.quit_confirmed || !app.session.is_dirty() {
        return false;
    }
    if app.ui.clip_dialog.as_ref().is_none_or(|d| d.command != "app.quit") {
        app.ui.clip_dialog = Some(ClipDialogDraft { command: "app.quit".into(), params: json!({}), info: asked_over(&app.session), error: String::new() });
    }
    true
}

/// Initial parameters (and display info) of a command's dialog.
fn defaults(app: &FilmcraftApp, id: &str) -> (Value, Value) {
    let s = &app.session;
    match id {
        "edit.pasteAttributes" | "edit.removeAttributes" => {
            // effects offered: the copied clips' (Paste) or the selected clips' (Remove) effects that
            // the command copies or removes (not Essential Sound's, which a ticked box would not remove)
            let mut names: Vec<(String, String)> = Vec::new();
            let mut add = |e: &filmcraft_project::EffectInstance| {
                if let Some(d) = e.def().filter(|_| filmcraft_engine::clip_ops::is_attribute_effect(e))
                    && !names.iter().any(|n| n.0 == d.id)
                {
                    names.push((d.id.to_string(), d.name.to_string()));
                }
            };
            let mut has_v = false;
            let mut has_a = false;
            if id == "edit.pasteAttributes" {
                for (k, _, it) in &s.state.clipboard {
                    has_v |= *k == TrackKind::Video;
                    has_a |= *k == TrackKind::Audio;
                    it.effects.iter().for_each(&mut add);
                }
            } else if let Some(q) = s.active_sequence() {
                for c in &s.state.selection {
                    if let Some((tid, it)) = q.find_item(*c) {
                        let v = q.video_tracks.iter().any(|t| t.id == tid);
                        has_v |= v;
                        has_a |= !v;
                        it.effects.iter().for_each(&mut add);
                    }
                }
            }
            let mut p = json!({"motion": has_v, "opacity": has_v, "timeRemapping": has_v, "volume": has_a, "channelVolume": has_a, "panner": has_a,
                "effects": names.iter().map(|n| n.0.clone()).collect::<Vec<_>>()});
            if id == "edit.pasteAttributes" {
                p["scaleTimes"] = json!(true);
                p["replaceEffects"] = json!(true);
            }
            (p, json!({"video": has_v, "audio": has_a, "effects": names}))
        }
        "file.newOfflineFile" => {
            let st = s.active_sequence().map(|q| q.settings.clone()).unwrap_or_default();
            (
                json!({"fileName": "Offline.mov", "name": "", "tapeName": "", "description": "", "video": true, "audio": true, "width": st.width, "height": st.height,
                    "fps": st.frame_rate.as_f64(), "timecode": "00:00:00:00", "seconds": 10.0}),
                Value::Null,
            )
        }
        "clip.nest" => (json!({"name": filmcraft_engine::commands::next_nested_name(s)}), Value::Null),
        "clip.rename" => (rename_target(app).unwrap_or(Value::Null), Value::Null),
        "clip.makeSubclip" => {
            let d = filmcraft_engine::clip_ops::subclip_defaults(s, &json!({})).unwrap_or_else(|| json!({}));
            (json!({"name": d["name"], "startFrame": d["startFrame"], "endFrame": d["endFrame"], "restrictTrims": true}), json!({"fps": d["fps"]}))
        }
        "clip.editSubclip" => {
            let sub = s.state.project_selection.iter().find_map(|i| s.project.item(*i).filter(|it| matches!(it.kind, ItemKind::Subclip { .. })));
            let Some(it) = sub else { return (json!({}), Value::Null) };
            let ItemKind::Subclip { parent, range, restrict_trims } = &it.kind else { return (json!({}), Value::Null) };
            let rate = s.project.item(*parent).and_then(|p| p.as_media()).map(|m| m.frame_rate()).unwrap_or_default();
            (
                json!({"item": it.id.0, "startFrame": rate.frame_at(range.start), "endFrame": rate.frame_at(range.end()), "restrictTrims": restrict_trims, "convertToMaster": false}),
                json!({"name": it.name, "fps": rate.as_f64()}),
            )
        }
        "clip.audioChannels" => {
            let item = s.state.project_selection.iter().find_map(|i| s.project.item(*i).and_then(|it| it.as_media()).filter(|m| m.info.has_audio()));
            match item {
                Some(m) => {
                    let n = m.info.audio().map_or(2, |a| a.channels) as u16;
                    let map = m.interpret.audio_channels.clone().unwrap_or_else(|| AudioChannelMap::for_format(AudioChannels::Stereo, n));
                    (json!({"format": format_name(map.format), "clips": map.clips}), json!({"channels": n, "items": true}))
                }
                None => (json!({"channels": [0, 1]}), json!({"channels": 2, "items": false})),
            }
        }
        "clip.modifyTimecode" => {
            let it = s.state.project_selection.iter().find_map(|i| s.project.item(*i).and_then(|it| Some((it, it.as_media()?))));
            let (tc, tape) = it
                .map(|(it, m)| {
                    let f = m.info.start_timecode.unwrap_or(0);
                    (filmcraft_time::format_timecode_frames(f, m.frame_rate(), false), it.metadata.get("Tape Name").cloned().unwrap_or_default())
                })
                .unwrap_or_else(|| ("00:00:00:00".into(), String::new()));
            (json!({"timecode": tc, "tapeName": tape}), Value::Null)
        }
        "clip.frameHoldOptions" => {
            let it = s.active_sequence().and_then(|q| s.state.selection.iter().find_map(|c| q.find_item(*c).map(|x| x.1.clone())));
            let enabled = it.as_ref().is_none_or(|i| i.frame_hold.is_some());
            let hold_filters = it.as_ref().is_some_and(|i| i.hold_filters);
            let tc = it
                .as_ref()
                .map(|i| {
                    let rate = s.project.item(i.item).and_then(|p| p.as_media()).map(|m| m.frame_rate()).unwrap_or_default();
                    filmcraft_time::format_timecode_frames(rate.frame_at(i.frame_hold.unwrap_or(i.source_in)), rate, false)
                })
                .unwrap_or_else(|| "00:00:00:00".into());
            (json!({"enabled": enabled, "holdOn": "in", "timecode": tc, "holdFilters": hold_filters}), Value::Null)
        }
        "clip.fieldOptions" => (json!({"reverseFieldDominance": false, "processing": "none"}), Value::Null),
        "clip.speedDuration" => {
            // the first selected clip's current speed; its duration at that speed for the readout
            let q = s.active_sequence();
            let it = q.and_then(|q| s.state.selection.iter().find_map(|c| q.find_item(*c).map(|x| x.1.clone())));
            let fps = q.map(|q| q.settings.frame_rate.as_f64()).unwrap_or(24.0);
            let speed = it.as_ref().map_or(1.0, |i| i.speed);
            let interp = it.as_ref().map_or(filmcraft_project::TimeInterpolation::default(), |i| i.time_interpolation);
            let maintain_pitch = it.as_ref().is_some_and(|i| i.maintain_pitch);
            (
                json!({"speed": (speed.abs() * 100.0 * 100.0).round() / 100.0, "reverse": speed < 0.0 || it.as_ref().is_some_and(|i| i.reverse), "maintainPitch": maintain_pitch, "ripple": false, "interpolation": interp.name()}),
                // the setting the checkbox starts at: sent on OK only when changed, so a selection whose
                // clips differ keeps each clip's own setting unless the checkbox is used
                json!({"duration": it.as_ref().map_or(0, |i| i.duration.0), "speed": speed.abs(), "fps": fps, "maintainPitch": maintain_pitch}),
            )
        }
        "sequence.removeSilence" => (
            json!({
                "threshold": s.prefs.silence.threshold,
                "preHead": s.prefs.silence.pre_head,
                "postTail": s.prefs.silence.post_tail,
                "minStrip": s.prefs.silence.min_strip,
                "previewScope": s.prefs.silence.preview_scope.as_deref().unwrap_or("visible")
            }),
            Value::Null,
        ),
        "clip.removeSilence" => {
            let c: Vec<u64> = s.state.selection.iter().map(|id| id.0).collect();
            (
                json!({
                    "threshold": s.prefs.silence.threshold,
                    "preHead": s.prefs.silence.pre_head,
                    "postTail": s.prefs.silence.post_tail,
                    "minStrip": s.prefs.silence.min_strip,
                    "clips": c,
                    "previewScope": s.prefs.silence.preview_scope.as_deref().unwrap_or("all")
                }),
                Value::Null,
            )
        }
        "sequence.matchAudioSample" => (
            json!({
                "samples": [],
                "similarity": (s.prefs.sample_match.similarity * 100.0).round(),
                "prePad": s.prefs.sample_match.pre_pad,
                "postPad": s.prefs.sample_match.post_pad,
                "action": s.prefs.sample_match.action,
                "tracks": s.prefs.sample_match.tracks,
                "allSequence": true,
                "previewScope": s.prefs.sample_match.preview_scope.as_deref().unwrap_or("visible")
            }),
            Value::Null,
        ),
        "clip.matchAudioSample" => {
            let c: Vec<u64> = s.state.selection.iter().map(|id| id.0).collect();
            (
                json!({
                    "samples": [],
                    "clips": c,
                    "similarity": (s.prefs.sample_match.similarity * 100.0).round(),
                    "prePad": s.prefs.sample_match.pre_pad,
                    "postPad": s.prefs.sample_match.post_pad,
                    "action": s.prefs.sample_match.action,
                    "tracks": s.prefs.sample_match.tracks,
                    "allSequence": false,
                    "previewScope": s.prefs.sample_match.preview_scope.as_deref().unwrap_or("all")
                }),
                Value::Null,
            )
        }
        "file.closeProject" => (json!({}), asked_over(s)),
        _ => (json!({}), Value::Null),
    }
}

/// The info of the Close Project, Open Project and Quit prompts: the project they are asked over
/// (`Session::document_epoch`). When another project replaces it, the prompt closes.
fn asked_over(s: &filmcraft_engine::Session) -> Value {
    json!({"project": s.document_epoch})
}

fn format_name(f: AudioChannels) -> &'static str {
    match f {
        AudioChannels::Mono => "mono",
        AudioChannels::Stereo => "stereo",
        AudioChannels::Surround51 => "5.1",
        AudioChannels::Adaptive => "adaptive",
    }
}

fn format_of(name: &str) -> AudioChannels {
    match name {
        "mono" => AudioChannels::Mono,
        "5.1" => AudioChannels::Surround51,
        "adaptive" => AudioChannels::Adaptive,
        _ => AudioChannels::Stereo,
    }
}

fn check(ui: &mut egui::Ui, elems: &mut Elems, pre: &str, p: &mut Value, key: &str, label: &str, enabled: bool) {
    let mut v = p.get(key).and_then(Value::as_bool).unwrap_or(false);
    let r = ui.add_enabled(enabled, egui::Checkbox::new(&mut v, label));
    push(elems, format!("{pre}.{key}"), &r, label);
    if r.changed() {
        p[key] = json!(v);
    }
}

fn text(ui: &mut egui::Ui, elems: &mut Elems, pre: &str, p: &mut Value, key: &str, label: &str, width: f32) {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut v = p.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let r = ui.add(egui::TextEdit::singleline(&mut v).desired_width(width));
        push(elems, format!("{pre}.{key}"), &r, label);
        if r.changed() {
            p[key] = json!(v);
        }
    });
}

struct NumberOptions {
    range: std::ops::RangeInclusive<f64>,
    suffix: &'static str,
}

fn number(ui: &mut egui::Ui, elems: &mut Elems, pre: &str, p: &mut Value, key: &str, label: &str, options: NumberOptions) {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut v = p.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let r = ui.add(crate::widgets::number_drag(&mut v).range(options.range).suffix(options.suffix));
        push(elems, format!("{pre}.{key}"), &r, label);
        if r.changed() {
            p[key] = json!(v);
        }
    });
}

fn frames(ui: &mut egui::Ui, elems: &mut Elems, pre: &str, p: &mut Value, key: &str, label: &str, fps: f64) {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut v = p.get(key).and_then(Value::as_i64).unwrap_or(0);
        let r = ui.add(crate::widgets::number_drag(&mut v).range(0..=i64::MAX / 4).suffix(" fr"));
        push(elems, format!("{pre}.{key}"), &r, label);
        if r.changed() {
            p[key] = json!(v);
        }
        let rate = filmcraft_time::FrameRate::from_f64(if fps > 0.0 { fps } else { 24.0 });
        ui.label(RichText::new(filmcraft_time::format_timecode_frames(v, rate, false)).monospace().weak());
    });
}

/// Draw the open dialog, if any.
pub fn show(app: &mut FilmcraftApp, ctx: &egui::Context) {
    let Some(mut d) = app.ui.clip_dialog.clone() else { return };
    crate::widgets::revert_drag_on_escape(ctx, egui::Id::unique("clip-dialog-before-drag"), &mut d);
    let Some((title, pre)) = meta(&d.command) else {
        app.ui.clip_dialog = None;
        return;
    };
    // a save prompt asked over a project that another one has replaced since (a script opened,
    // created or closed to it) closes without acting on the new project
    if d.info["project"].as_u64().is_some_and(|p| p != app.session.document_epoch) {
        app.ui.clip_dialog = None;
        return;
    }
    let mut elems: Elems = Vec::new();
    let mut action: Option<&'static str> = None;
    let project_name = app.session.project.name.clone();
    // a never-saved project is saved through the Save dialog
    let can_save = app.session.path.is_some() || crate::native_dialogs::FileDialog::SaveProject { name: String::new() }.available(&app.hooks);
    // the title is translated; the window keeps one id whatever the interface language
    let id = egui::Id::unique(("clip-dialog", pre));
    let default_w = if d.command.ends_with(".matchAudioSample") { 430.0 } else { 360.0 };
    let mut valid = true;
    let mut pick_sample_files = false;
    egui::Window::new(title).id(id).collapsible(false).resizable(false).default_width(default_w).centered(ctx).show(ctx, |ui| {
        let p = &mut d.params;
        match d.command.as_str() {
            "edit.pasteAttributes" | "edit.removeAttributes" => {
                let (v, a) = (d.info["video"].as_bool().unwrap_or(true), d.info["audio"].as_bool().unwrap_or(true));
                // a ticked box means "remove", not "keep on" (#3789: an effect was unticked to turn it off)
                if d.command == "edit.removeAttributes" {
                    let hint = tl!("Ticked attributes are removed from the selected clips.");
                    let r = ui.label(RichText::new(hint).weak());
                    push(&mut elems, format!("{pre}.hint"), &r, hint);
                }
                ui.label(RichText::new(tl!("Video Attributes")).strong());
                for (k, l) in intrinsic_video() {
                    check(ui, &mut elems, pre, p, k, l, v);
                }
                ui.label(RichText::new(tl!("Audio Attributes")).strong());
                for (k, l) in intrinsic_audio() {
                    check(ui, &mut elems, pre, p, k, l, a);
                }
                let effects: Vec<(String, String)> = d.info["effects"]
                    .as_array()
                    .map(|x| x.iter().filter_map(|e| Some((e[0].as_str()?.to_string(), e[1].as_str()?.to_string()))).collect())
                    .unwrap_or_default();
                ui.label(RichText::new(tl!("Effects")).strong());
                if effects.is_empty() {
                    ui.label(RichText::new(tl!("No effects")).weak());
                }
                for (id, name) in &effects {
                    let mut on = p["effects"].as_array().is_some_and(|x| x.iter().any(|e| e.as_str() == Some(id)));
                    let r = ui.checkbox(&mut on, crate::i18n::t(name));
                    push(&mut elems, format!("{pre}.effect.{id}"), &r, name.as_str());
                    if r.changed() {
                        let mut list: Vec<Value> = p["effects"].as_array().cloned().unwrap_or_default();
                        list.retain(|e| e.as_str() != Some(id));
                        if on {
                            list.push(json!(id));
                        }
                        p["effects"] = Value::Array(list);
                    }
                }
                if d.command == "edit.pasteAttributes" {
                    ui.separator();
                    let mut replace = p["replaceEffects"].as_bool().unwrap_or(true);
                    ui.horizontal(|ui| {
                        ui.label(tl!("Effects Mode:"));
                        let r_rep = ui.radio_value(&mut replace, true, tl!("Replace"));
                        push(&mut elems, format!("{pre}.replaceEffects.replace"), &r_rep, tl!("Replace"));
                        let r_add = ui.radio_value(&mut replace, false, tl!("Append"));
                        push(&mut elems, format!("{pre}.replaceEffects.append"), &r_add, tl!("Append"));
                    });
                    p["replaceEffects"] = json!(replace);
                    check(ui, &mut elems, pre, p, "scaleTimes", tl!("Scale Attribute Times"), true);
                }
            }
            "file.newOfflineFile" => {
                text(ui, &mut elems, pre, p, "fileName", tl!("File Name:"), 220.0);
                text(ui, &mut elems, pre, p, "name", tl!("Clip Name:"), 220.0);
                text(ui, &mut elems, pre, p, "tapeName", tl!("Tape Name:"), 220.0);
                text(ui, &mut elems, pre, p, "description", tl!("Description:"), 220.0);
                ui.horizontal(|ui| {
                    ui.label(tl!("Contains:"));
                    check(ui, &mut elems, pre, p, "video", tl!("Video"), true);
                    check(ui, &mut elems, pre, p, "audio", tl!("Audio"), true);
                });
                let has_v = p["video"].as_bool().unwrap_or(true);
                ui.add_enabled_ui(has_v, |ui| {
                    number(ui, &mut elems, pre, p, "width", tl!("Width:"), NumberOptions { range: 16.0..=16384.0, suffix: " px" });
                    number(ui, &mut elems, pre, p, "height", tl!("Height:"), NumberOptions { range: 16.0..=16384.0, suffix: " px" });
                    number(ui, &mut elems, pre, p, "fps", tl!("Frame Rate:"), NumberOptions { range: 1.0..=240.0, suffix: " fps" });
                });
                text(ui, &mut elems, pre, p, "timecode", tl!("Media Start:"), 120.0);
                number(ui, &mut elems, pre, p, "seconds", tl!("Duration:"), NumberOptions { range: 0.05..=86_400.0, suffix: " s" });
            }
            "clip.nest" => {
                // the name is ready to type over, and Enter accepts it
                let mut v = p["name"].as_str().unwrap_or_default().to_string();
                ui.horizontal(|ui| {
                    ui.label(tl!("Name:"));
                    let id = egui::Id::unique("nest-name");
                    let r = crate::widgets::accessible_name(ui.add(egui::TextEdit::singleline(&mut v).desired_width(240.0).id(id)), tl!("Name:"));
                    push(&mut elems, format!("{pre}.name"), &r, "Name:");
                    if r.changed() {
                        p["name"] = json!(v);
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        action = Some("ok");
                    }
                    let first = egui::Id::unique("nest-name-focused");
                    if !ui.data(|d| d.get_temp::<bool>(first).unwrap_or(false)) {
                        ui.data_mut(|d| d.insert_temp(first, true));
                        r.request_focus();
                    }
                });
            }
            "clip.rename" => {
                // the current name is ready to type over, and Enter accepts it
                let mut v = p["name"].as_str().unwrap_or_default().to_string();
                ui.horizontal(|ui| {
                    ui.label(tl!("Name:"));
                    let id = egui::Id::unique("rename-name");
                    let r = ui.add(egui::TextEdit::singleline(&mut v).desired_width(240.0).id(id));
                    push(&mut elems, format!("{pre}.name"), &r, "Name:");
                    if r.changed() {
                        p["name"] = json!(v);
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        action = Some("ok");
                    }
                    let first = egui::Id::unique("rename-name-focused");
                    if !ui.data(|d| d.get_temp::<bool>(first).unwrap_or(false)) {
                        ui.data_mut(|d| d.insert_temp(first, true));
                        r.request_focus();
                    }
                });
            }
            "clip.makeSubclip" | "clip.editSubclip" => {
                let fps = d.info["fps"].as_f64().unwrap_or(24.0);
                if d.command == "clip.makeSubclip" {
                    text(ui, &mut elems, pre, p, "name", tl!("Name:"), 240.0);
                } else {
                    ui.label(tlf!("Subclip: {name}", name = d.info["name"].as_str().unwrap_or_default()));
                }
                frames(ui, &mut elems, pre, p, "startFrame", tl!("Start:"), fps);
                frames(ui, &mut elems, pre, p, "endFrame", tl!("End:"), fps);
                check(ui, &mut elems, pre, p, "restrictTrims", tl!("Restrict Trims To Subclip Boundaries"), true);
                if d.command == "clip.editSubclip" {
                    check(ui, &mut elems, pre, p, "convertToMaster", tl!("Convert to Master Clip"), true);
                }
            }
            "clip.audioChannels" => {
                let n = d.info["channels"].as_u64().unwrap_or(2).max(1) as u16;
                if d.info["items"].as_bool().unwrap_or(false) {
                    ui.horizontal(|ui| {
                        ui.label(tl!("Clip Channel Format:"));
                        for (k, l) in formats() {
                            let r = ui.radio(p["format"].as_str() == Some(k), l);
                            push(&mut elems, format!("{pre}.format.{k}"), &r, l);
                            if r.clicked() {
                                p["format"] = json!(k);
                                p["clips"] = json!(AudioChannelMap::for_format(format_of(k), n).clips);
                            }
                        }
                    });
                    let mut clips: Vec<Vec<u16>> = serde_json::from_value(p["clips"].clone()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.label(tl!("Number of Audio Clips:"));
                        let mut count = clips.len() as u32;
                        let r = ui.add(crate::widgets::number_drag(&mut count).range(1..=n as u32));
                        push(&mut elems, format!("{pre}.count"), &r, "Number of Audio Clips");
                        if r.changed() {
                            let count = count.max(1) as usize;
                            while clips.len() < count {
                                let c = (clips.len() as u16).min(n - 1);
                                clips.push(vec![c]);
                            }
                            clips.truncate(count);
                        }
                    });
                    ui.label(RichText::new(tl!("Media Source Channels")).strong());
                    egui::Grid::new("audio-channel-matrix").striped(true).show(ui, |ui| {
                        ui.label("");
                        for c in 0..n {
                            ui.label(tlf!("Ch. {n}", n = c + 1));
                        }
                        ui.end_row();
                        for (ci, chans) in clips.iter_mut().enumerate() {
                            ui.label(tlf!("Clip {n}", n = ci + 1));
                            for c in 0..n {
                                let mut on = chans.contains(&c);
                                let r = ui.checkbox(&mut on, "");
                                push(&mut elems, format!("{pre}.clip.{ci}.ch.{c}"), &r, format!("Clip {} Ch. {}", ci + 1, c + 1));
                                if r.changed() {
                                    if on {
                                        chans.push(c);
                                        chans.sort_unstable();
                                    } else {
                                        chans.retain(|x| *x != c);
                                    }
                                }
                            }
                            ui.end_row();
                        }
                    });
                    p["clips"] = json!(clips);
                } else {
                    ui.label(tl!("Source channels the selected audio clips play:"));
                    let mut chans: Vec<u16> = serde_json::from_value(p["channels"].clone()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        for c in 0..n.max(2) {
                            let mut on = chans.contains(&c);
                            let r = ui.checkbox(&mut on, tlf!("Ch. {n}", n = c + 1));
                            push(&mut elems, format!("{pre}.clip.0.ch.{c}"), &r, format!("Ch. {}", c + 1));
                            if r.changed() {
                                if on {
                                    chans.push(c);
                                    chans.sort_unstable();
                                } else {
                                    chans.retain(|x| *x != c);
                                }
                            }
                        }
                    });
                    p["channels"] = json!(chans);
                }
            }
            "clip.modifyTimecode" => {
                text(ui, &mut elems, pre, p, "timecode", tl!("Set Timecode:"), 120.0);
                text(ui, &mut elems, pre, p, "tapeName", tl!("Tape Name:"), 200.0);
                check(ui, &mut elems, pre, p, "reset", tl!("Use the file's timecode"), true);
            }
            "clip.frameHoldOptions" => {
                check(ui, &mut elems, pre, p, "enabled", tl!("Hold On"), true);
                let on = p["enabled"].as_bool().unwrap_or(true);
                ui.add_enabled_ui(on, |ui| {
                    for (k, l) in hold_on() {
                        let r = ui.radio(p["holdOn"].as_str() == Some(k), l);
                        push(&mut elems, format!("{pre}.holdOn.{k}"), &r, l);
                        if r.clicked() {
                            p["holdOn"] = json!(k);
                        }
                    }
                    if matches!(p["holdOn"].as_str(), Some("sourceTimecode" | "sequenceTime")) {
                        text(ui, &mut elems, pre, p, "timecode", tl!("Timecode:"), 120.0);
                    }
                    check(ui, &mut elems, pre, p, "holdFilters", tl!("Hold Filters"), true);
                });
            }
            "clip.fieldOptions" => {
                check(ui, &mut elems, pre, p, "reverseFieldDominance", tl!("Reverse Field Dominance"), true);
                ui.label(RichText::new(tl!("Processing Options")).strong());
                for (k, l) in [("none", tl!("None")), ("alwaysDeinterlace", tl!("Always Deinterlace")), ("flickerRemoval", tl!("Flicker Removal"))] {
                    let r = ui.radio(p["processing"].as_str() == Some(k), l);
                    push(&mut elems, format!("{pre}.processing.{k}"), &r, l);
                    if r.clicked() {
                        p["processing"] = json!(k);
                    }
                }
            }
            "clip.speedDuration" => {
                number(ui, &mut elems, pre, p, "speed", tl!("Speed:"), NumberOptions { range: 0.01..=100_000.0, suffix: " %" });
                // Both fields describe the same source span. Keep typed text until the speed
                // changes, so incomplete input survives frames and cannot accidentally apply.
                let (dur, was, fps) =
                    (d.info["duration"].as_i64().unwrap_or(0), d.info["speed"].as_f64().unwrap_or(1.0), d.info["fps"].as_f64().unwrap_or(24.0));
                let rate = filmcraft_time::FrameRate::from_f64(if fps.is_finite() && fps > 0.0 { fps } else { 24.0 });
                let now = p["speed"].as_f64().unwrap_or(100.0) / 100.0;
                let refresh_duration = p["duration"].is_null() || d.info["durationSpeed"] != p["speed"];
                if refresh_duration {
                    let ticks =
                        if now.is_finite() && now > 0.0 { filmcraft_time::Tick((dur as f64 * was / now).round() as i64) } else { filmcraft_time::Tick::ZERO };
                    // Match the speed command's minimum applied duration of one frame.
                    p["duration"] = json!(filmcraft_time::format_timecode_frames(rate.frame_at(ticks).max(1), rate, false));
                }
                let before = if refresh_duration { p["duration"].clone() } else { d.info["durationText"].clone() };
                text(ui, &mut elems, pre, p, "duration", tl!("Duration:"), 120.0);
                let frames = filmcraft_time::parse_timecode(p["duration"].as_str().unwrap_or_default(), rate, false, 0);
                let speed =
                    frames.ok().filter(|f| *f > 0).map(|f| rate.tick_of(f)).filter(|ticks| ticks.0 > 0).map(|ticks| dur as f64 * was * 100.0 / ticks.0 as f64);
                valid = speed.is_some_and(|speed| speed.is_finite() && (0.01..=100_000.0).contains(&speed));
                if valid && before != p["duration"] {
                    p["speed"] = json!(speed);
                }
                d.info["durationSpeed"] = p["speed"].clone();
                d.info["durationText"] = p["duration"].clone();
                if !valid {
                    ui.colored_label(egui::Color32::from_rgb(0xe0, 0x60, 0x60), tl!("Enter a positive duration within the supported speed range."));
                }
                check(ui, &mut elems, pre, p, "reverse", tl!("Reverse Speed"), true);
                check(ui, &mut elems, pre, p, "maintainPitch", tl!("Maintain Audio Pitch"), true);
                check(ui, &mut elems, pre, p, "ripple", tl!("Ripple Edit, Shifting Trailing Clips"), true);
                ui.label(RichText::new(tl!("Time Interpolation")).strong());
                for m in filmcraft_project::TimeInterpolation::ALL {
                    let r = ui.radio(p["interpolation"].as_str() == Some(m.name()), crate::i18n::t(m.label()));
                    push(&mut elems, format!("{pre}.interpolation.{}", m.name()), &r, m.label());
                    if r.clicked() {
                        p["interpolation"] = json!(m.name());
                    }
                }
            }
            "sequence.removeSilence" | "clip.removeSilence" => {
                egui::Grid::new("remove-silence-grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                    ui.spacing_mut().slider_width = 170.0;

                    ui.label(tl!("Threshold:"));
                    let mut v = p.get("threshold").and_then(Value::as_f64).unwrap_or(app.session.prefs.silence.threshold as f64);
                    let r = ui.add(egui::Slider::new(&mut v, -80.0..=0.0).suffix(" dB"));
                    push(&mut elems, format!("{pre}.threshold"), &r, "Threshold");
                    if r.changed() {
                        p["threshold"] = json!(v);
                    }
                    ui.end_row();

                    ui.label(tl!("Pre head:"));
                    let mut v = p.get("preHead").and_then(Value::as_i64).unwrap_or(app.session.prefs.silence.pre_head as i64);
                    let r = ui.add(egui::Slider::new(&mut v, 0..=120).suffix(" frames"));
                    push(&mut elems, format!("{pre}.preHead"), &r, "Pre head");
                    if r.changed() {
                        p["preHead"] = json!(v);
                    }
                    ui.end_row();

                    ui.label(tl!("Post tail:"));
                    let mut v = p.get("postTail").and_then(Value::as_i64).unwrap_or(app.session.prefs.silence.post_tail as i64);
                    let r = ui.add(egui::Slider::new(&mut v, 0..=120).suffix(" frames"));
                    push(&mut elems, format!("{pre}.postTail"), &r, "Post tail");
                    if r.changed() {
                        p["postTail"] = json!(v);
                    }
                    ui.end_row();

                    ui.label(tl!("Minimum to strip:"));
                    let mut v = p.get("minStrip").and_then(Value::as_i64).unwrap_or(app.session.prefs.silence.min_strip as i64);
                    let r = ui.add(egui::Slider::new(&mut v, 1..=300).suffix(" frames"));
                    push(&mut elems, format!("{pre}.minStrip"), &r, "Minimum to strip");
                    if r.changed() {
                        p["minStrip"] = json!(v);
                    }
                    ui.end_row();

                    ui.label(tl!("Preview:"));
                    let is_clip = d.command.starts_with("clip.");
                    let mut scope = p.get("previewScope").and_then(Value::as_str).unwrap_or(if is_clip { "all" } else { "visible" }).to_string();
                    ui.horizontal(|ui| {
                        let r1 = ui.selectable_label(scope == "visible", tl!("Visible area"));
                        push(&mut elems, format!("{pre}.previewVisible"), &r1, "Visible area");
                        if r1.clicked() {
                            scope = "visible".to_string();
                        }
                        let all_label = if is_clip { tl!("Entire clip") } else { tl!("Entire sequence") };
                        let r2 = ui.selectable_label(scope == "all", all_label);
                        push(&mut elems, format!("{pre}.previewAll"), &r2, "Entire");
                        if r2.clicked() {
                            scope = "all".to_string();
                        }
                    });
                    if p.get("previewScope").and_then(Value::as_str) != Some(&scope) {
                        p["previewScope"] = json!(scope);
                        if app.session.prefs.silence.preview_scope.as_deref() != Some(scope.as_str()) {
                            let mut next = app.session.prefs.clone();
                            next.silence.preview_scope = Some(scope);
                            let _ = app.session.set_prefs(next);
                        }
                    }
                    ui.end_row();
                });
                if let Some(prev) = &app.tl.silence_preview {
                    ui.add_space(4.0);
                    let count = prev.ranges.len();
                    let sec = format!("{:.1}", prev.total_seconds);
                    ui.label(RichText::new(tlf!("{count} silences detected ({sec}s)", count = count, sec = sec)).color(app.tokens.hot_text));
                } else if app.tl.silence_change_time.is_some() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(tl!("Detecting silences…")).color(app.tokens.text_faint));
                }
            }
            "sequence.matchAudioSample" | "clip.matchAudioSample" => {
                show_match_audio_sample(ui, app, &mut d, pre, &mut elems, &mut valid, &mut pick_sample_files);
            }
            "file.closeProject" | "app.quit" | "file.open" => {
                ui.label(tlf!("Save changes to “{project_name}” before closing?", project_name));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let r = ui.button(tl!("Cancel"));
                    push(&mut elems, format!("{pre}.cancel"), &r, "Cancel");
                    if r.clicked() {
                        action = Some("cancel");
                    }
                    let r = ui.button(tl!("Don't Save"));
                    push(&mut elems, format!("{pre}.dontSave"), &r, "Don't Save");
                    if r.clicked() {
                        action = Some("dontSave");
                    }
                    let r = ui.add_enabled(can_save, egui::Button::new(tl!("Save")));
                    push(&mut elems, format!("{pre}.save"), &r, "Save");
                    if r.clicked() {
                        action = Some("save");
                    }
                });
                return;
            }
            _ => {}
        }
        if !d.error.is_empty() {
            ui.colored_label(egui::Color32::from_rgb(0xe0, 0x60, 0x60), &d.error);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let r = ui.button(tl!("Cancel"));
            push(&mut elems, format!("{pre}.cancel"), &r, "Cancel");
            if r.clicked() {
                action = Some("cancel");
            }
            let ok_label = match d.command.as_str() {
                "sequence.removeSilence" | "clip.removeSilence" => tl!("Remove"),
                "sequence.matchAudioSample" | "clip.matchAudioSample" => match d.params.get("action").and_then(Value::as_str).unwrap_or("cutAndGroup") {
                    "rippleDelete" => tl!("Remove"),
                    "lift" => tl!("Lift"),
                    _ => tl!("Cut & Group"),
                },
                _ => tl!("OK"),
            };
            let r = ui.add_enabled(valid, egui::Button::new(ok_label));
            push(&mut elems, format!("{pre}.ok"), &r, "OK");
            if r.clicked() {
                action = Some("ok");
            }
        });
    });
    for (id, r, l) in elems {
        app.auto.add_response(&id, &r, &l);
    }
    if pick_sample_files {
        open_match_sample_picker(app);
    }
    if crate::widgets::escape_closes(ctx) {
        action = Some("cancel");
    }
    if action.is_none()
        && valid
        && ctx.input(|i| i.key_pressed(egui::Key::Enter) && !i.pointer.any_down())
        && !matches!(d.command.as_str(), "file.closeProject" | "app.quit" | "file.open")
    {
        action = Some("ok");
    }
    if action.is_some() {
        ctx.data_mut(|d| {
            d.remove::<bool>(egui::Id::unique("nest-name-focused"));
            d.remove::<bool>(egui::Id::unique("rename-name-focused"));
        });
    }
    match action {
        Some("cancel") => {
            app.ui.clip_dialog = None;
            return;
        }
        Some("ok") => {
            let params = finish(&d);
            match app.session.execute(&d.command, params) {
                Ok(_) => {
                    app.ui.clip_dialog = None;
                    return;
                }
                Err(e) => d.error = e.to_string(),
            }
        }
        Some("dontSave") => {
            leave(app, ctx, &d);
            return;
        }
        Some("save") => {
            if app.session.path.is_some() {
                // the save failed: the prompt stays, with the reason in the status bar
                if let Err(e) = app.session.execute("file.save", json!({})) {
                    app.ui.status = e.to_string();
                    app.ui.clip_dialog = Some(d);
                    return;
                }
                leave(app, ctx, &d);
                return;
            }
            // A new project: Save As, then go on once it is saved. The host's dialog may answer
            // in a later frame (Linux and Windows run it off the UI thread), so going on is part
            // of its answer, not of this frame (#2211); a cancelled dialog shows the prompt again.
            app.ui.clip_dialog = None;
            let (prompt, ctx2) = (d.clone(), ctx.clone());
            // the project the dialog saves (not one opened, created or closed to meanwhile)
            let project = app.session.document_epoch;
            let name = format!("{}.fcproj", app.session.project.name);
            let r = app.pick(crate::native_dialogs::FileDialog::SaveProject { name }, move |app, paths| {
                if app.session.document_epoch != project {
                    return Ok(Value::Null);
                }
                // a newer prompt (Quit asked while Close Project's dialog was open) is the one to
                // finish or to show again
                let newer = matches!(app.ui.clip_dialog.as_ref().map(|c| c.command.as_str()), Some("app.quit" | "file.closeProject" | "file.open"));
                let prompt = if newer { app.ui.clip_dialog.take().unwrap_or(prompt) } else { prompt };
                let Some(path) = paths.into_iter().next() else {
                    // cancelled: the prompt again, unless another dialog is open now
                    if app.ui.clip_dialog.is_none() {
                        app.ui.clip_dialog = Some(prompt);
                    }
                    return Ok(Value::Null);
                };
                let r = app.session.execute("file.saveAs", json!({"path": path})).map_err(|e| e.to_string());
                match &r {
                    Ok(_) if !app.session.is_dirty() => leave(app, &ctx2, &prompt),
                    Ok(_) => app.ui.clip_dialog = Some(prompt),
                    // the save failed: the prompt stays, with the reason in the status bar
                    Err(e) => {
                        app.ui.status = e.clone();
                        app.ui.clip_dialog = Some(prompt);
                    }
                }
                r
            });
            // no dialog shown (another one is open): the prompt stays, with the reason
            if let Err(e) = r {
                app.ui.status = e;
                app.ui.clip_dialog = Some(d);
            }
            return;
        }
        _ => {}
    }
    app.ui.clip_dialog = Some(d);
}

/// Go on after the unsaved-changes prompt (Don't Save, or Save once it saved): close the project,
/// then for Quit close the window; for Open open the chosen project instead of closing.
fn leave(app: &mut FilmcraftApp, ctx: &egui::Context, prompt: &ClipDialogDraft) {
    let command = prompt.command.as_str();
    // Quit ▸ Don't Save discards the changes: closing the project also clears their recovery
    // snapshot, so the next launch doesn't offer them back. Open replaces the project only once
    // the chosen one has loaded (which leaves the session as clean as closing does), so a file
    // that fails to open keeps the current project and its changes.
    let close = command == "file.closeProject" || (command == "app.quit" && app.session.is_dirty());
    if close && let Err(e) = app.session.execute("file.closeProject", json!({"force": true})) {
        app.ui.status = e.to_string();
    }
    app.ui.clip_dialog = None;
    if command == "app.quit" {
        app.quit_confirmed = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    if command == "file.open"
        && let Some(path) = prompt.params["path"].as_str()
    {
        match app.session.execute("file.open", json!({"path": path})) {
            Ok(_) => edit_after_open(app, prompt),
            Err(e) => app.ui.status = e.to_string(),
        }
    }
}

/// A Recent row on Home asked (`editAfterOpen`): the project it chose is open, so Home switches to
/// Edit, as it does when no prompt was needed.
fn edit_after_open(app: &mut FilmcraftApp, prompt: &ClipDialogDraft) {
    if prompt.info["editAfterOpen"].as_bool() == Some(true) {
        app.ui.mode = crate::state::Mode::Edit;
    }
}

/// The parameters sent on OK (dialog-only fields dropped or converted).
fn finish(d: &ClipDialogDraft) -> Value {
    let mut p = d.params.clone();
    match d.command.as_str() {
        "clip.speedDuration" => {
            if let Some(m) = p.as_object_mut() {
                m.remove("duration");
                // Maintain Audio Pitch is sent only when the checkbox changed: left out, every
                // selected clip keeps its own setting
                if m.get("maintainPitch") == d.info.get("maintainPitch") {
                    m.remove("maintainPitch");
                }
            }
        }
        "file.newOfflineFile" if p["name"].as_str().is_some_and(str::is_empty) => {
            p.as_object_mut().map(|m| m.remove("name"));
        }
        "clip.modifyTimecode" if p["reset"].as_bool() == Some(true) => {
            p.as_object_mut().map(|m| m.remove("timecode"));
        }
        // the timecode field only applies to Source Timecode / Sequence Time
        "clip.frameHoldOptions" if !matches!(p["holdOn"].as_str(), Some("sourceTimecode" | "sequenceTime")) => {
            p.as_object_mut().map(|m| m.remove("timecode"));
        }
        "sequence.removeSilence" | "clip.removeSilence" => {
            p.as_object_mut().map(|m| m.remove("previewScope"));
        }
        "sequence.matchAudioSample" | "clip.matchAudioSample" => {
            if let Some(m) = p.as_object_mut() {
                m.remove("previewScope");
                if m.get("allSequence").and_then(Value::as_bool) == Some(true) {
                    m.remove("clips");
                }
            }
        }
        _ => {}
    }
    p
}

fn show_match_audio_sample(
    ui: &mut egui::Ui,
    app: &mut FilmcraftApp,
    d: &mut ClipDialogDraft,
    pre: &str,
    elems: &mut Elems,
    valid: &mut bool,
    pick_sample_files: &mut bool,
) {
    show_match_sample_list(ui, app, d, pre, elems, valid, pick_sample_files);
    ui.add_space(6.0);
    show_match_sample_grid(ui, app, d, pre, elems);
    if *valid {
        if let Some(prev) = &app.tl.sample_match_preview {
            ui.add_space(4.0);
            let count = prev.ranges.len();
            let sec = format!("{:.1}", prev.total_seconds);
            ui.label(RichText::new(tlf!("{count} matches detected ({sec}s)", count = count, sec = sec)).color(app.tokens.hot_text));
        } else if app.tl.sample_match_change_time.is_some() {
            ui.add_space(4.0);
            ui.label(RichText::new(tl!("Detecting matches…")).color(app.tokens.text_faint));
        }
    }
}

fn show_match_sample_list(
    ui: &mut egui::Ui,
    app: &FilmcraftApp,
    d: &mut ClipDialogDraft,
    pre: &str,
    elems: &mut Elems,
    valid: &mut bool,
    pick_sample_files: &mut bool,
) {
    ui.label(RichText::new(tl!("Audio Samples:")).strong());
    let selectable = filmcraft_engine::sample_match::sample_refs_from_selection(&app.session);
    let can_pick_files = crate::native_dialogs::FileDialog::open_files(filmcraft_media::AUDIO_EXTENSIONS).available(&app.hooks);
    let mut cur_samples = d.params.get("samples").and_then(Value::as_array).cloned().unwrap_or_default();

    ui.horizontal(|ui| {
        let r_files = ui.add_enabled(can_pick_files, egui::Button::new(tl!("Add Files…")));
        push(elems, format!("{pre}.addFiles"), &r_files, "Add Files");
        if r_files.clicked() {
            *pick_sample_files = true;
        }

        let r_clips = ui.add_enabled(!selectable.is_empty(), egui::Button::new(tl!("Add Selected Clips")));
        push(elems, format!("{pre}.addClips"), &r_clips, "Add Selected Clips");
        if r_clips.clicked() {
            for item in selectable {
                let dup = cur_samples.iter().any(|x| {
                    x.get("kind") == item.get("kind")
                        && x.get("item") == item.get("item")
                        && x.get("sourceIn") == item.get("sourceIn")
                        && x.get("duration") == item.get("duration")
                });
                if !dup {
                    cur_samples.push(item);
                }
            }
            d.params["samples"] = json!(cur_samples);
            d.error.clear();
        }

        if !cur_samples.is_empty() {
            let r_clear = ui.button(tl!("Clear All"));
            push(elems, format!("{pre}.clearSamples"), &r_clear, "Clear All");
            if r_clear.clicked() {
                cur_samples.clear();
                d.params["samples"] = json!(cur_samples);
            }
        }
    });

    ui.add_space(2.0);
    if cur_samples.is_empty() {
        *valid = false;
        ui.label(RichText::new(tl!("Add audio files or select clips on the timeline to match.")).color(app.tokens.text_faint));
        return;
    }

    let mut remove_idx: Option<usize> = None;
    egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        egui::ScrollArea::vertical().max_height(105.0).id_salt("match-sample-list").show(ui, |ui| {
            for (idx, entry) in cur_samples.iter().enumerate() {
                let badge = match entry.get("kind").and_then(Value::as_str).unwrap_or("file") {
                    "clip" => "[Clip]",
                    "item" => "[Bin]",
                    _ => "[File]",
                };
                let label = entry.get("label").and_then(Value::as_str).or_else(|| entry.get("path").and_then(Value::as_str)).unwrap_or("Sample");
                ui.horizontal(|ui| {
                    ui.label(RichText::new(badge).color(app.tokens.text_faint).monospace());
                    ui.label(label);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let r_rm = ui.small_button("×");
                        push(elems, format!("{pre}.removeSample.{idx}"), &r_rm, format!("Remove {label}"));
                        if r_rm.clicked() {
                            remove_idx = Some(idx);
                        }
                    });
                });
            }
        });
    });
    if let Some(idx) = remove_idx {
        cur_samples.remove(idx);
        d.params["samples"] = json!(cur_samples);
    }
}

fn show_match_sample_grid(ui: &mut egui::Ui, app: &mut FilmcraftApp, d: &mut ClipDialogDraft, pre: &str, elems: &mut Elems) {
    let p = &mut d.params;
    let is_clip = d.command.starts_with("clip.");
    egui::Grid::new("match-audio-sample-grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
        ui.spacing_mut().slider_width = 175.0;

        ui.label(tl!("Action:"));
        let mut act = p.get("action").and_then(Value::as_str).unwrap_or(app.session.prefs.sample_match.action.as_str()).to_string();
        ui.horizontal(|ui| {
            for (val, lbl, aid) in [
                ("cutAndGroup", tl!("Cut & Group"), "action.cutAndGroup"),
                ("rippleDelete", tl!("Ripple Delete"), "action.rippleDelete"),
                ("lift", tl!("Lift"), "action.lift"),
            ] {
                let r = ui.selectable_label(act == val, lbl);
                push(elems, format!("{pre}.{aid}"), &r, lbl);
                if r.clicked() {
                    act = val.to_string();
                }
            }
        });
        p["action"] = json!(act);
        ui.end_row();

        ui.label(tl!("Affected tracks:"));
        let is_ripple = p.get("action").and_then(Value::as_str) == Some("rippleDelete");
        let mut trk = p.get("tracks").and_then(Value::as_str).unwrap_or(app.session.prefs.sample_match.tracks.as_str()).to_string();
        ui.add_enabled_ui(!is_ripple, |ui| {
            ui.horizontal(|ui| {
                let r1 = ui.selectable_label(is_ripple || trk == "all", tl!("Video + Audio"));
                push(elems, format!("{pre}.tracks.all"), &r1, "Video + Audio");
                if r1.clicked() {
                    trk = "all".to_string();
                }
                let r2 = ui.selectable_label(!is_ripple && trk == "audio", tl!("Audio Only"));
                push(elems, format!("{pre}.tracks.audio"), &r2, "Audio Only");
                if r2.clicked() {
                    trk = "audio".to_string();
                }
            });
        });
        p["tracks"] = json!(trk);
        ui.end_row();

        ui.label(tl!("Analyze:"));
        let mut all_seq = p.get("allSequence").and_then(Value::as_bool).unwrap_or(!is_clip);
        let has_target_clips = p.get("clips").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) || !app.session.state.selection.is_empty();
        ui.horizontal(|ui| {
            let r1 = ui.selectable_label(all_seq, tl!("Entire sequence"));
            push(elems, format!("{pre}.scopeSequence"), &r1, "Entire sequence");
            if r1.clicked() {
                all_seq = true;
            }
            let r2 = ui.add_enabled(has_target_clips, egui::Button::selectable(!all_seq, tl!("Selected clips")));
            push(elems, format!("{pre}.scopeClips"), &r2, "Selected clips");
            if r2.clicked() {
                all_seq = false;
                if p.get("clips").and_then(Value::as_array).is_none_or(|a| a.is_empty()) {
                    let sel: Vec<u64> = app.session.state.selection.iter().map(|c| c.0).collect();
                    p["clips"] = json!(sel);
                }
            }
        });
        p["allSequence"] = json!(all_seq);
        ui.end_row();

        ui.label(tl!("Similarity:"));
        let mut sim = p
            .get("similarity")
            .and_then(Value::as_f64)
            .map(|v| if v <= 1.0 { v * 100.0 } else { v })
            .unwrap_or((app.session.prefs.sample_match.similarity * 100.0) as f64);
        let r = ui.add(egui::Slider::new(&mut sim, 30.0..=99.0).suffix(" %").fixed_decimals(0));
        push(elems, format!("{pre}.similarity"), &r, "Similarity");
        if r.changed() {
            p["similarity"] = json!(sim.round());
        }
        ui.end_row();

        for (key, lbl, aid, def) in [
            ("prePad", tl!("Pre-pad:"), "prePad", app.session.prefs.sample_match.pre_pad as i64),
            ("postPad", tl!("Post-pad:"), "postPad", app.session.prefs.sample_match.post_pad as i64),
        ] {
            ui.label(lbl);
            let mut v = p.get(key).and_then(Value::as_i64).unwrap_or(def);
            let r = ui.add(egui::Slider::new(&mut v, 0..=120).suffix(" frames"));
            push(elems, format!("{pre}.{aid}"), &r, aid);
            if r.changed() {
                p[key] = json!(v);
            }
            ui.end_row();
        }

        ui.label(tl!("Preview:"));
        let mut scope = p.get("previewScope").and_then(Value::as_str).unwrap_or(if is_clip { "all" } else { "visible" }).to_string();
        ui.horizontal(|ui| {
            let r1 = ui.selectable_label(scope == "visible", tl!("Visible area"));
            push(elems, format!("{pre}.previewVisible"), &r1, "Visible area");
            if r1.clicked() {
                scope = "visible".to_string();
            }
            let all_label = if !all_seq { tl!("Entire clip") } else { tl!("Entire sequence") };
            let r2 = ui.selectable_label(scope == "all", all_label);
            push(elems, format!("{pre}.previewAll"), &r2, "Entire");
            if r2.clicked() {
                scope = "all".to_string();
            }
        });
        if p.get("previewScope").and_then(Value::as_str) != Some(&scope) {
            p["previewScope"] = json!(scope);
            if app.session.prefs.sample_match.preview_scope.as_deref() != Some(scope.as_str()) {
                let mut next = app.session.prefs.clone();
                next.sample_match.preview_scope = Some(scope);
                let _ = app.session.set_prefs(next);
            }
        }
        ui.end_row();
    });
}

fn open_match_sample_picker(app: &mut FilmcraftApp) {
    let exts: Vec<&str> = filmcraft_media::AUDIO_EXTENSIONS.iter().chain(filmcraft_media::VIDEO_EXTENSIONS).copied().collect();
    app.pick_ui(crate::native_dialogs::FileDialog::open_files(&exts), |app, paths| {
        if paths.is_empty() {
            return;
        }
        let mut added = Vec::new();
        let mut errs = Vec::new();
        for path in &paths {
            match filmcraft_engine::sample_match::sample_ref_from_file(&app.session, path) {
                Ok(v) => added.push(v),
                Err(e) => errs.push(e.to_string()),
            }
        }
        if let Some(dlg) = app.ui.clip_dialog.as_mut()
            && dlg.command.ends_with(".matchAudioSample")
        {
            let mut cur = dlg.params.get("samples").and_then(Value::as_array).cloned().unwrap_or_default();
            for item in added {
                if !cur.iter().any(|x| x.get("path") == item.get("path") && item.get("path").is_some()) {
                    cur.push(item);
                }
            }
            dlg.params["samples"] = json!(cur);
            if !errs.is_empty() {
                dlg.error = errs.join("; ");
            } else {
                dlg.error.clear();
            }
        }
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Speed/Duration seeds Maintain Audio Pitch from the first selected clip; pressing OK without
    /// touching it must not overwrite the other clips' settings (#1684).
    #[test]
    fn speed_duration_sends_maintain_pitch_only_when_the_checkbox_changed() {
        let mut d = ClipDialogDraft {
            command: "clip.speedDuration".into(),
            params: json!({"speed": 200.0, "duration": "00:00:05:00", "reverse": false, "maintainPitch": false, "ripple": false}),
            info: json!({"maintainPitch": false}),
            ..Default::default()
        };
        let p = finish(&d);
        assert!(p.get("maintainPitch").is_none(), "unchanged: left out, {p}");
        assert!(p.get("duration").is_none());
        assert_eq!(p["speed"], json!(200.0));
        d.params["maintainPitch"] = json!(true);
        assert_eq!(finish(&d)["maintainPitch"], json!(true), "turned on: sent");
        d.info["maintainPitch"] = json!(true);
        d.params["maintainPitch"] = json!(false);
        assert_eq!(finish(&d)["maintainPitch"], json!(false), "turned off: sent");
        // filled without the dialog's defaults (an agent's `ui.set`): sent as given
        d.info = Value::Null;
        assert_eq!(finish(&d)["maintainPitch"], json!(false));
    }

    /// Asserts that every undoable engine command that `opens` says opens a dialog of `table` (run
    /// with no parameters) can be bound to a key, unless `except` names it with a reason (#2024).
    /// The registry is walked instead of listing ids, so a command added to the table later is
    /// checked as well. Non-undoable commands (views such as Properties) stay out of the shortcut
    /// editor by design, so they are not checked.
    pub(crate) fn assert_dialog_commands_bindable(table: &str, opens: impl Fn(&str) -> bool, except: &[&str]) {
        let bindable = filmcraft_engine::Session::default().shortcuts.commands();
        let checked: Vec<&str> =
            filmcraft_engine::command_specs().iter().filter(|c| c.journal && opens(c.id) && !except.contains(&c.id)).map(|c| c.id).collect();
        assert!(!checked.is_empty(), "{table}: no command was checked");
        let missing: Vec<&str> = checked.into_iter().filter(|id| !bindable.iter().any(|b| b.id == *id)).collect();
        assert!(
            missing.is_empty(),
            "{table}: {missing:?} open their dialog when run without parameters, so they must be bindable (mark the parameters the engine defaults as optional)"
        );
        for id in except {
            assert!(opens(id), "{table}: {id} is excepted but no longer opens a dialog here");
        }
    }

    #[test]
    fn every_command_with_a_clip_dialog_can_be_bound() {
        assert_dialog_commands_bindable("clip_dialogs::meta", |id| meta(id).is_some(), &[]);
    }
}
