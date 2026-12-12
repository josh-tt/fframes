use super::*;
use serde_json::{Value, json};
use std::collections::HashMap;

impl Studio {
    pub(crate) fn drag_destination(&self, row: usize, col: usize) -> Value {
        let lane = &self.lanes()[row];
        let clip = &lane.clips[col];
        let target = lane
            .track_id
            .as_ref()
            .and_then(|id| self.arrangement.tracks.iter().position(|t| t.id == id.0))
            .and_then(|index| index.checked_add_signed(self.drag_tracks))
            .and_then(|index| self.arrangement.tracks.get(index));
        json!({"kind":"region_drag","anchor_region_id":clip.region.as_ref().map(|r|&r.id),"target_start_seconds":clip.region.as_ref().map(|r|r.seconds.start+self.drag_seconds),"target_track_id":target.map(|t|&t.id),"track_shift":self.drag_tracks,"delta_seconds":self.drag_seconds,"selected_region_ids":self.selection})
    }

    pub(crate) fn available_views(&self) -> Vec<&'static str> {
        self.views.iter().map(|v| v.kind.label()).collect()
    }

    pub(crate) fn list_lanes(
        &self,
        lane: Option<usize>,
        at: Option<f64>,
        start: Option<f64>,
        end: Option<f64>,
    ) -> Result<Value, String> {
        let view = self
            .views
            .iter()
            .find(|v| v.kind == TimelineViewMode::PackedLanes)
            .ok_or("No packed lanes")?;
        let duration = self.duration_seconds();
        if lane.is_some_and(|i| i == 0 || i > view.lanes.len()) {
            return Err("Unknown lane".into());
        }
        if [at, start, end]
            .into_iter()
            .flatten()
            .any(|s| !s.is_finite() || !(0.0..=duration).contains(&s))
            || at.is_some() && (start.is_some() || end.is_some())
            || start.zip(end).is_some_and(|(a, b)| a >= b)
        {
            return Err("Use --at or a valid half-open interval".into());
        }
        let owners: HashMap<_, _> = self
            .arrangement
            .tracks
            .iter()
            .flat_map(|t| t.regions.iter().map(|r| (r.id.as_str(), t.id.as_str())))
            .collect();
        let fps = self.index.fps as f64;
        let mut lanes = Vec::new();
        for (index, packed) in view.lanes.iter().enumerate() {
            if lane.is_some_and(|number| number != index + 1) {
                continue;
            }
            let mut clips = Vec::new();
            for clip in &packed.clips {
                let id = clip.region.as_ref().map(|region| region.id.as_str());
                let bounds = match &clip.region {
                    Some(region) => region.seconds.clone(),
                    None => clip.frames.start as f64 / fps..clip.frames.end as f64 / fps,
                };
                if at.is_some_and(|point| !bounds.contains(&point))
                    || start.is_some_and(|left| bounds.end <= left)
                    || end.is_some_and(|right| bounds.start >= right)
                {
                    continue;
                }
                clips.push(json!({
                    "region_id":id, "track_id":id.and_then(|region|owners.get(region)),
                    "name":clip.name,"start_seconds":bounds.start,"end_seconds":bounds.end
                }));
            }
            lanes.push(json!({"lane":index+1,"clips":clips}));
        }
        Ok(json!({"lanes":lanes}))
    }
}

impl StudioLayout {
    pub(crate) fn visible_arrangement(&self, model: &Studio) -> Value {
        let duration = model.duration_seconds();
        let row = |i: usize, partial: bool| {
            let lane = &model.lanes()[i];
            json!({"row":i+1,"track_id":lane.track_id.as_ref().map(|id|&id.0),"label":lane.label,"partial":partial})
        };
        let rows: Vec<_> = if self.portrait {
            let first = model
                .state
                .scroll
                .audio
                .min(model.audio_rows().saturating_sub(self.audio_slots));
            (first..model.audio_rows())
                .take(self.audio_slots)
                .map(|i| row(i, false))
                .collect()
        } else {
            self.visible_rows(model, model.state.scroll.audio)
                .map(|(index, top, height)| {
                    let mut entry=row(
                        index,
                        height < self.zoom.lane * self.track_height_in_slots(model, index) as f32,
                    );
                    if model.view_mode()!=TimelineViewMode::PackedLanes && let Some((index,t))=entry["track_id"].as_str().and_then(|id|model.numbered_track(id)) {
                        entry["selected"]=json!(model.header_selected(&t.id));
                        entry["track_number"]=json!(audio_track_number(index));
                        entry["header_label"]=json!(audio_header_label(index,&t.name,self.header_label_width(model.workspace.is_some())));
                    }
                    if model.workspace.is_some() && matches!(model.view_mode(),TimelineViewMode::Regions|TimelineViewMode::Tracks) && let Some(track)=model.arrangement.tracks.iter().find(|t|entry["track_id"].as_str()==Some(&t.id)) {
                        let (menu,dice)=self.roll_buttons(top,height);
                        let count=track.regions.iter().filter(|r|model.selection.contains(&r.id)).count();
                        let targets=model.roll_targets(&track.id);
                        let group=targets.len()>1;
                        entry["roll"]=json!({"succeeded":model.roll_success.contains_key(&track.id),"busy":model.roll_in_progress.as_ref().is_some_and(|(ids,_)|ids.contains(&track.id)),"track_ids":targets,"target":if group {"selected_tracks"} else if count>0 {"selected_regions"} else {"entire_track"},"region_count":if !group && count>0 {count} else {track.regions.len()},"locked":track.state.locked,"dice_center":[dice.center_x(),dice.center_y()],"menu_center":[menu.center_x(),menu.center_y()]});
                    }
                    entry
                })
                .collect()
        };
        let inspector = self
            .inspector()
            .map(|panel| self.visible_inspector(model, panel));
        json!({
            "open":true,"view":model.view_mode().label(),
            "start_seconds":self.zoom.start as f64*duration,
            "end_seconds":(self.zoom.start+self.zoom.span) as f64*duration,
            "first_row":rows.first().map(|r|&r["row"]),"rows":rows,"inspector":inspector
        })
    }

    fn visible_inspector(&self, model: &Studio, panel: Rect) -> Value {
        let geometry = model.inspector_web_geometry.as_ref().map(|g| &g["bounds"]);
        let shown = |key: &str, native: bool| geometry.map_or(native, |g| g.get(key).is_some());
        let mut rows = Vec::new();
        let mut mixer_rows = Self::mixer_rows(model, panel).into_iter();
        if let Some((kind, label, value, r)) = mixer_rows.next() {
            if kind == "master_level" {
                let h = Self::master_heading(r);
                rows.push(json!({"label":"Master","kind":"heading","bounds":[h.left,h.top,h.right,h.bottom]}));
            }
            rows.push(json!({"control":kind,"label":label,"value":value,"bounds":[r.left,r.top,r.right,r.bottom]}));
        }
        if Self::track_header(model, panel).is_some()
            && let Some(track) = model.active_arrangement_track()
        {
            rows.push(json!({"label":"Track","track_id":track.id,"value":track.name}));
            if let Some(host) = &model.workspace {
                let w = host.lock().unwrap();
                rows.push(json!({"label":"Sample libraries","value":w.pool_label(Some(&track.id)),"pool":w.pool_info(Some(&track.id),None).ok()}));
            }
        }
        for (kind, label, value, r) in mixer_rows {
            rows.push(json!({"control":kind,"label":label,"value":value,"bounds":[r.left,r.top,r.right,r.bottom]}));
        }
        let outer = panel;
        let panel = Self::inspector_body(model, panel);
        let content = self.inspector_content(model, panel);
        if let Some(section) = model
            .selected_section
            .as_ref()
            .and_then(|id| model.arrangement.sections.iter().find(|s| &s.id == id))
        {
            rows.push(json!({"label":"Name","value":section.name,"section_id":section.id}));
            rows.push(json!({"label":"Start s","value":section.start,"section_id":section.id}));
        } else if model.view_mode() == TimelineViewMode::PackedLanes {
            for (i, &t) in model.packed_lane_tracks().iter().enumerate() {
                let y = content.top
                    + Self::PACKED_LANE_TRACK_TOP
                    + i as f32 * Self::PACKED_LANE_TRACK_HEIGHT;
                if y < panel.bottom && y + Self::PACKED_LANE_TRACK_HEIGHT > panel.top {
                    rows.push(json!({"track_id":model.arrangement.tracks[t].id,"label":model.arrangement.tracks[t].name}));
                }
            }
        } else {
            if !model.selection.is_empty() {
                for (label, offset, height) in [
                    ("Region", 0., 24.),
                    ("Source", 29., 39.),
                    ("Gain", 80., 48.),
                ] {
                    if shown(
                        label,
                        content.top + offset + height > panel.top
                            && content.top + offset < panel.bottom,
                    ) {
                        rows.push(json!({"label":label}));
                    }
                }
            }
            for (i, r) in model.property_rows().iter().enumerate() {
                let rect = Self::property_rect(content, i);
                if shown(
                    &format!("p{i}"),
                    rect.bottom > panel.top && rect.top < panel.bottom,
                ) {
                    rows.push(json!({"index":i,"label":r.label,"value":r.value}));
                }
            }
        }
        if let Some(g) = geometry {
            rows.retain_mut(|row| {
                let key = row["index"]
                    .as_u64()
                    .map(|i| format!("p{i}"))
                    .unwrap_or_else(|| {
                        row["control"]
                            .as_str()
                            .or(row["label"].as_str())
                            .unwrap_or("")
                            .to_owned()
                    });
                if let Some(r) = g[&key]
                    .as_array()
                    .filter(|r| r.len() == 4 && r.iter().all(|x| x.is_number()))
                {
                    let x = outer.left.trunc() + 4.;
                    let y = outer.top.trunc();
                    row["bounds"] = json!([
                        x + r[0].as_f64().unwrap() as f32,
                        y + r[1].as_f64().unwrap() as f32,
                        x + r[2].as_f64().unwrap() as f32,
                        y + r[3].as_f64().unwrap() as f32
                    ]);
                    return true;
                }
                // Never expose fallback hit boxes behind a collapsed or scrolled card.
                false
            });
        }
        json!({"panel":{"left":outer.left,"top":outer.top,"right":outer.right,"bottom":outer.bottom},"scroll":model.inspector_scroll.min(self.inspector_scroll_limit(model)),"rows":rows})
    }
}

impl TimelineViewport {
    pub(crate) fn restore(
        start: f32,
        span: f32,
        lane: f32,
        duration: usize,
    ) -> Result<Self, String> {
        if ![start, span, lane].iter().all(|v| v.is_finite()) {
            return Err("Expected finite viewport values".into());
        }
        let span = span.clamp(1. / duration.clamp(1, 128) as f32, 1.);
        Ok(Self {
            start: start.clamp(0., 1. - span),
            span,
            lane: lane.clamp(18., 128.),
        })
    }
}
