//! Reviewed single-block narration repair (#210) through the ordinary staged
//! project transaction. Planning, preview candidates and commit share one
//! builder so a reviewed preview cannot diverge from what accept publishes.
use super::*;
use crate::validation::narration_blocks::{
    bounded, invalid, paragraph, text, trim_narration_request, validate_prepared,
};
use crate::*;

/// Maximum review context on either side of the changed interval.
pub const MAX_NARRATION_REPAIR_CONTEXT_MS: u64 = 10_000;
pub const DEFAULT_NARRATION_REPAIR_CONTEXT_MS: u64 = 2_000;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommitNarrationRepairResult {
    pub write: WriteResult,
    pub plan: NarrationRepairPlan,
    pub asset_id: String,
}

/// Uncommitted review candidate and its clipped review window.
pub struct NarrationRepairCandidate {
    pub project: Project,
    pub plan: NarrationRepairPlan,
    pub start_ms: u64,
    pub end_ms: u64,
}

const SAFE_MS: u64 = 9_007_199_254_740_991;

fn shift(value: u64, delta: i128) -> Option<u64> {
    let shifted = i128::from(value).checked_add(delta)?;
    u64::try_from(shifted).ok().filter(|v| *v <= SAFE_MS)
}

fn end(start: u64, duration: u64) -> Result<u64, CoreError> {
    start
        .checked_add(duration)
        .filter(|end| *end <= SAFE_MS)
        .ok_or_else(|| invalid("narration repair placement exceeds safe integer milliseconds"))
}

fn alignment_segments<'a>(
    manifest: &NarrationManifest,
    generation: &'a SpeechGeneration,
) -> Result<&'a [SpeechTimedText], CoreError> {
    let Some(options) = &manifest.caption else {
        return Ok(&[]);
    };
    let alignment = generation
        .alignment
        .as_ref()
        .ok_or_else(|| invalid("owned narration captions require actual replacement alignment"))?;
    if alignment.model_id.is_none() {
        return Err(invalid(
            "owned narration captions require an actual alignment modelId",
        ));
    }
    let segments = match options.granularity {
        NarrationCaptionGranularity::Sentence => &alignment.sentences,
        NarrationCaptionGranularity::Word => &alignment.words,
    };
    if segments.is_empty() {
        return Err(invalid(
            "owned narration caption granularity is unavailable in replacement alignment",
        ));
    }
    Ok(segments)
}

/// A built repair: the in-memory candidate project, its plan and changed IDs.
pub(crate) struct BuiltRepair {
    pub candidate: Project,
    pub plan: NarrationRepairPlan,
    pub changed: Vec<String>,
    pub asset_id: String,
}

/// Validate the untrusted replacement against the persisted block, before any
/// media import or probe. The replacement must equal the block's pinned
/// request except for wording.
pub(crate) fn validate_repair_input(
    project: &Project,
    input: &NarrationRepairInput,
) -> Result<(), CoreError> {
    bounded(input, MAX_NARRATION_INPUT_BYTES)?;
    let manifest = project
        .narration_manifests
        .iter()
        .find(|m| m.id == input.manifest_id)
        .ok_or_else(|| CoreError::new(ErrorCode::ItemNotFound, "narration manifest not found"))?;
    let block = manifest
        .blocks
        .iter()
        .find(|b| b.id == input.block_id)
        .ok_or_else(|| CoreError::new(ErrorCode::ItemNotFound, "narration block not found"))?;
    if input.fit_action.is_some() && input.timing_policy != NarrationRepairTimingPolicy::KeepTiming
    {
        return Err(invalid(
            "fit actions apply only to keep_timing narration repair",
        ));
    }
    let replacement = &input.replacement;
    let planned = &replacement.prepared.block;
    text(&planned.display_text, manifest.max_text_characters)?;
    let mut expected_request = block.request.clone();
    expected_request.text = trim_narration_request(&planned.display_text).to_owned();
    let scalars = planned.display_text.chars().count();
    if planned.id != block.id
        || planned.start_scalar != block.start_scalar
        || planned.end_scalar != block.start_scalar + scalars
        || planned.paragraph != block.paragraph
        || planned.request != expected_request
    {
        return Err(invalid(
            "replacement must keep the block identity, span start, paragraph and pinned request settings",
        ));
    }
    if planned.display_text == block.display_text {
        return Err(invalid(
            "replacement wording is identical to the current block",
        ));
    }
    validate_prepared(&replacement.prepared, manifest.max_text_characters)?;
    validate_duration(replacement.duration_ms)?;
    replacement
        .origin
        .validate_for_duration(Some(replacement.duration_ms))?;
    let GeneratedAssetOrigin::SpeechSynthesis(generation) = &replacement.origin;
    if generation.request != expected_request {
        return Err(invalid(
            "generated speech request does not match the pinned replacement intent",
        ));
    }
    if replacement.path.as_os_str().len() > 4096 {
        return Err(invalid("generated narration path exceeds4096 bytes"));
    }
    // Marker policy compatibility is checked by speech marker generation
    // inside the candidate build and by whole-project validation.
    alignment_segments(manifest, generation)?;
    Ok(())
}

/// Pure deterministic builder shared by plan, preview and commit. The new
/// asset is referenced at `asset_relative_path`; callers stage the media.
pub(crate) fn build_repair(
    project: &Project,
    input: &NarrationRepairInput,
    asset_id: &str,
    asset_relative_path: &str,
) -> Result<BuiltRepair, CoreError> {
    validate_repair_input(project, input)?;
    let mut candidate = project.clone();
    let manifest_index = candidate
        .narration_manifests
        .iter()
        .position(|m| m.id == input.manifest_id)
        .expect("validated manifest");
    let manifest = candidate.narration_manifests[manifest_index].clone();
    let block_index = manifest
        .blocks
        .iter()
        .position(|b| b.id == input.block_id)
        .expect("validated block");
    let block = manifest.blocks[block_index].clone();
    let binding = block.binding.clone();
    let replacement = &input.replacement;
    let GeneratedAssetOrigin::SpeechSynthesis(generation) = &replacement.origin;
    let new_duration = replacement.duration_ms;
    let old_end = end(binding.start_ms, binding.duration_ms)?;
    let new_end = end(binding.start_ms, new_duration)?;
    let delta = i128::from(new_duration) - i128::from(binding.duration_ms);
    let overflow_ms = new_duration.saturating_sub(binding.duration_ms);
    let underflow_ms = binding.duration_ms.saturating_sub(new_duration);
    let ripple = input.timing_policy == NarrationRepairTimingPolicy::RippleOwnedSequence;
    let mut collisions = Vec::new();

    let audio_index = candidate
        .tracks
        .iter()
        .position(|t| t.id == binding.track_id)
        .ok_or_else(|| invalid("owned narration track is missing"))?;
    let caption_index = manifest
        .caption
        .as_ref()
        .map(|c| {
            candidate
                .tracks
                .iter()
                .position(|t| t.id == c.track_id)
                .ok_or_else(|| invalid("owned narration caption track is missing"))
        })
        .transpose()?;
    if candidate.tracks[audio_index].locked {
        collisions.push(NarrationRepairCollision {
            kind: NarrationRepairCollisionKind::LockedTrack,
            track_id: binding.track_id.clone(),
            item_id: None,
            blocking_item_id: None,
        });
    }
    if let Some(index) = caption_index
        && candidate.tracks[index].locked
    {
        collisions.push(NarrationRepairCollision {
            kind: NarrationRepairCollisionKind::LockedTrack,
            track_id: candidate.tracks[index].id.clone(),
            item_id: None,
            blocking_item_id: None,
        });
    }

    // Owned sequence that ripples: later blocks of this manifest on this track.
    let moving: Vec<usize> = if ripple && delta != 0 {
        manifest
            .blocks
            .iter()
            .enumerate()
            .filter(|(i, b)| {
                *i != block_index
                    && b.binding.track_id == binding.track_id
                    && b.binding.start_ms >= old_end
            })
            .map(|(i, _)| i)
            .collect()
    } else {
        Vec::new()
    };
    let moving_item_ids: Vec<&str> = moving
        .iter()
        .map(|i| manifest.blocks[*i].binding.item_id.as_str())
        .collect();
    let moving_caption_ids: Vec<String> = moving
        .iter()
        .flat_map(|i| {
            manifest.blocks[*i]
                .binding
                .caption_refs
                .iter()
                .map(|c| c.id.clone())
        })
        .collect();
    let moving_cue_ids: Vec<String> = moving
        .iter()
        .flat_map(|i| {
            manifest.blocks[*i]
                .binding
                .cue_refs
                .iter()
                .map(|c| c.id.clone())
        })
        .collect();
    let removed_caption_ids: Vec<String> =
        binding.caption_refs.iter().map(|c| c.id.clone()).collect();
    let removed_cue_ids: Vec<String> = binding.cue_refs.iter().map(|c| c.id.clone()).collect();

    let stationary_overlap =
        |track: &Track, start: u64, end_ms: u64, skip: &dyn Fn(&str) -> bool| {
            track
                .items
                .iter()
                .filter(|item| !skip(item.id()))
                .find(|item| item.overlaps(start, end_ms))
                .map(|item| item.id().to_owned())
        };

    // Newly occupied audio time of the replaced block.
    if new_end > old_end
        && (ripple || input.fit_action == Some(NarrationRepairFitAction::UseFollowingGap))
    {
        let track = &candidate.tracks[audio_index];
        let skip = |id: &str| id == binding.item_id || moving_item_ids.contains(&id);
        if let Some(blocking) = stationary_overlap(track, old_end, new_end, &skip) {
            collisions.push(NarrationRepairCollision {
                kind: NarrationRepairCollisionKind::Overlap,
                track_id: track.id.clone(),
                item_id: Some(binding.item_id.clone()),
                blocking_item_id: Some(blocking),
            });
        }
    }

    // Move the owned sequence and its captions/cues.
    let mut moved_blocks = Vec::new();
    for &index in &moving {
        let moved = &manifest.blocks[index].binding;
        let Some(to) = shift(moved.start_ms, delta) else {
            collisions.push(NarrationRepairCollision {
                kind: NarrationRepairCollisionKind::BeforeZero,
                track_id: moved.track_id.clone(),
                item_id: Some(moved.item_id.clone()),
                blocking_item_id: None,
            });
            continue;
        };
        let to_end = end(to, moved.duration_ms)?;
        let track = &candidate.tracks[audio_index];
        let skip = |id: &str| id == binding.item_id || moving_item_ids.contains(&id);
        if let Some(blocking) = stationary_overlap(track, to, to_end, &skip) {
            collisions.push(NarrationRepairCollision {
                kind: NarrationRepairCollisionKind::Overlap,
                track_id: track.id.clone(),
                item_id: Some(moved.item_id.clone()),
                blocking_item_id: Some(blocking),
            });
        }
        moved_blocks.push(NarrationRepairMove {
            block_id: manifest.blocks[index].id.clone(),
            item_id: moved.item_id.clone(),
            from_start_ms: moved.start_ms,
            to_start_ms: to,
        });
    }
    let mut moved_caption_ids = Vec::new();
    let mut moved_cue_ids = Vec::new();
    let mut moves_ok = collisions
        .iter()
        .all(|c| c.kind != NarrationRepairCollisionKind::BeforeZero);
    if moves_ok {
        for &index in &moving {
            let stored = &mut candidate.narration_manifests[manifest_index].blocks[index];
            let shifted = |v: u64| shift(v, delta);
            let Some(start) = shifted(stored.binding.start_ms) else {
                moves_ok = false;
                break;
            };
            stored.binding.start_ms = start;
            for reference in &mut stored.binding.caption_refs {
                let Some(start) = shifted(reference.start_ms) else {
                    moves_ok = false;
                    break;
                };
                reference.start_ms = start;
                moved_caption_ids.push(reference.id.clone());
            }
            for reference in &mut stored.binding.cue_refs {
                let Some(time) = shifted(reference.time_ms) else {
                    moves_ok = false;
                    break;
                };
                reference.time_ms = time;
                moved_cue_ids.push(reference.id.clone());
            }
        }
    }
    if !moves_ok
        && collisions
            .iter()
            .all(|c| c.kind != NarrationRepairCollisionKind::BeforeZero)
    {
        collisions.push(NarrationRepairCollision {
            kind: NarrationRepairCollisionKind::BeforeZero,
            track_id: binding.track_id.clone(),
            item_id: None,
            blocking_item_id: None,
        });
    }
    if moves_ok {
        for track in &mut candidate.tracks {
            for item in &mut track.items {
                let moves = moving_item_ids.contains(&item.id())
                    || moving_caption_ids.iter().any(|id| id == item.id());
                if moves {
                    let start = shift(item.start_ms(), delta).expect("checked owned shift");
                    match item {
                        TimelineItem::Media(media) => media.start_ms = start,
                        TimelineItem::Caption(caption) => caption.start_ms = start,
                        _ => unreachable!("owned narration items are audio media or captions"),
                    }
                }
            }
        }
        for marker in &mut candidate.markers {
            if marker.scope == "root" && moving_cue_ids.contains(&marker.id) {
                marker.time_ms = shift(marker.time_ms, delta).expect("checked owned cue shift");
            }
        }
    }

    // Replace the block audio: remove its owned captions/cues, swap the asset.
    if let Some(index) = caption_index {
        candidate.tracks[index]
            .items
            .retain(|item| !removed_caption_ids.iter().any(|id| id == item.id()));
    }
    candidate
        .markers
        .retain(|m| !(m.scope == "root" && removed_cue_ids.contains(&m.id)));
    let mut probe = replacement.probe.clone();
    probe.duration_ms = Some(new_duration);
    probe.has_audio = true;
    candidate.assets.push(Asset {
        artwork_derivation: None,
        id: asset_id.to_owned(),
        media_type: MediaType::Audio,
        file_name: generated_display_name(&replacement.origin),
        project_relative_path: asset_relative_path.to_owned(),
        duration_ms: Some(new_duration),
        has_audio: true,
        origin: Some(replacement.origin.clone()),
        content_hash: None,
        size_bytes: None,
        probe: Some(probe),
    });
    {
        let item = candidate.tracks[audio_index]
            .items
            .iter_mut()
            .find(|i| i.id() == binding.item_id)
            .ok_or_else(|| invalid("owned narration audio item is missing"))?;
        let TimelineItem::Media(item) = item else {
            return Err(invalid("owned narration audio item is not media"));
        };
        item.asset_id = asset_id.to_owned();
        item.duration_ms = new_duration;
        item.source_in_ms = 0;
    }
    // Manifest wording: splice source text and shift later spans.
    let scalar_delta = replacement.prepared.block.end_scalar as i128 - block.end_scalar as i128;
    {
        let stored_manifest = &mut candidate.narration_manifests[manifest_index];
        let mut offsets: Vec<usize> = stored_manifest
            .source_text
            .char_indices()
            .map(|(i, _)| i)
            .collect();
        offsets.push(stored_manifest.source_text.len());
        let (start_byte, end_byte) = (offsets[block.start_scalar], offsets[block.end_scalar]);
        stored_manifest.source_text.replace_range(
            start_byte..end_byte,
            &replacement.prepared.block.display_text,
        );
        if stored_manifest.source_text.len() > MAX_NARRATION_SOURCE_BYTES {
            return Err(invalid("repaired narration source exceeds its byte budget"));
        }
        let source = stored_manifest.source_text.clone();
        let mut offsets: Vec<usize> = source.char_indices().map(|(i, _)| i).collect();
        offsets.push(source.len());
        for (index, stored) in stored_manifest.blocks.iter_mut().enumerate() {
            if index == block_index {
                stored.end_scalar = replacement.prepared.block.end_scalar;
                stored.display_text = replacement.prepared.block.display_text.clone();
                stored.request = replacement.prepared.block.request.clone();
                stored.spoken_segments = replacement.prepared.spoken_segments.clone();
                stored.spoken_text = replacement.prepared.spoken_text.clone();
                stored.binding.asset_id = asset_id.to_owned();
                stored.binding.duration_ms = new_duration;
                stored.binding.source_in_ms = 0;
                stored.binding.caption_refs = Vec::new();
                stored.binding.cue_refs = Vec::new();
                stored.repair = Some(NarrationRepairRecord {
                    timing_policy: input.timing_policy,
                    fit_action: input.fit_action,
                    previous_display_text: block.display_text.clone(),
                    previous_asset_id: binding.asset_id.clone(),
                });
            } else if stored.start_scalar >= block.end_scalar {
                let shift_scalar = |v: usize| {
                    usize::try_from(v as i128 + scalar_delta)
                        .map_err(|_| invalid("repaired narration span is invalid"))
                };
                stored.start_scalar = shift_scalar(stored.start_scalar)?;
                stored.end_scalar = shift_scalar(stored.end_scalar)?;
            }
            if stored.end_scalar < offsets.len() {
                stored.paragraph = paragraph(&source[..offsets[stored.start_scalar]]);
            }
        }
        bounded(stored_manifest, MAX_NARRATION_MANIFEST_BYTES)?;
    }
    let mut changed = vec![asset_id.to_owned(), binding.item_id.clone()];
    // Native cue generation validates the whole project; the manifest under
    // repair is reattached with its regenerated refs right after.
    let held_manifest = candidate.narration_manifests.remove(manifest_index);
    let (marker_ids, _) = apply_operation(
        &mut candidate,
        EditOperation::SpeechMarkersGenerate {
            scope: "root".into(),
            asset_id: asset_id.to_owned(),
            start_ms: binding.start_ms,
            marker_policy: manifest.marker_policy.clone(),
            alignment: None,
        },
    )?;
    let mut cue_refs = Vec::new();
    for id in marker_ids {
        if let Some(cue) = candidate.markers.iter().find(|m| m.id == id) {
            cue_refs.push(NarrationCueRef {
                id: cue.id.clone(),
                name: cue.name.clone(),
                time_ms: cue.time_ms,
            });
        }
        if !changed.contains(&id) {
            changed.push(id);
        }
    }
    let mut caption_refs = Vec::new();
    if let Some(index) = caption_index {
        let alignment = generation
            .alignment
            .as_ref()
            .expect("validated caption alignment");
        for segment in alignment_segments(&manifest, generation)? {
            let id = Uuid::new_v4().to_string();
            let start_ms = end(binding.start_ms, segment.start_ms)?;
            let duration_ms = segment.end_ms - segment.start_ms;
            let caption_end = end(start_ms, duration_ms)?;
            if caption_end > old_end {
                let skip = |id: &str| moving_caption_ids.iter().any(|m| m == id);
                if let Some(blocking) = stationary_overlap(
                    &candidate.tracks[index],
                    start_ms.max(old_end),
                    caption_end,
                    &skip,
                ) {
                    collisions.push(NarrationRepairCollision {
                        kind: NarrationRepairCollisionKind::Overlap,
                        track_id: candidate.tracks[index].id.clone(),
                        item_id: Some(id.clone()),
                        blocking_item_id: Some(blocking),
                    });
                }
            }
            candidate.tracks[index]
                .items
                .push(TimelineItem::Caption(CaptionItem {
                    id: id.clone(),
                    text: segment.text.clone(),
                    start_ms,
                    duration_ms,
                    style: CaptionStyle::default(),
                    source: CaptionSource {
                        asset_id: asset_id.to_owned(),
                        provider_id: alignment.provider_id.clone(),
                        model_id: alignment
                            .model_id
                            .clone()
                            .expect("validated caption alignment model"),
                        model_version: alignment.model_version.clone(),
                        language: block.request.language.clone(),
                        generated_at_ms: generation.generated_at_ms,
                        original_text: segment.text.clone(),
                        confidence: None,
                        words: vec![],
                    },
                    visual_properties: VisualProperties::default(),
                }));
            caption_refs.push(NarrationCaptionRef {
                id: id.clone(),
                text: segment.text.clone(),
                start_ms,
                duration_ms,
            });
            changed.push(id);
        }
    }
    candidate
        .narration_manifests
        .insert(manifest_index, held_manifest);
    {
        let stored = &mut candidate.narration_manifests[manifest_index].blocks[block_index];
        stored.binding.caption_refs = caption_refs.clone();
        stored.binding.cue_refs = cue_refs.clone();
    }
    // Moved captions under ripple must not collide with stationary captions.
    if let Some(index) = caption_index
        && moves_ok
    {
        let track = &candidate.tracks[index];
        for id in &moving_caption_ids {
            if let Some(item) = track.items.iter().find(|i| i.id() == id) {
                let start = item.start_ms();
                let stop = end(start, item.duration_ms())?;
                let created: Vec<&str> = caption_refs.iter().map(|c| c.id.as_str()).collect();
                let skip = |other: &str| {
                    moving_caption_ids.iter().any(|m| m == other) || created.contains(&other)
                };
                if let Some(blocking) = stationary_overlap(track, start, stop, &skip) {
                    collisions.push(NarrationRepairCollision {
                        kind: NarrationRepairCollisionKind::Overlap,
                        track_id: track.id.clone(),
                        item_id: Some(id.clone()),
                        blocking_item_id: Some(blocking),
                    });
                }
            }
        }
    }

    bounded(&candidate.narration_manifests, MAX_NARRATION_PROJECT_BYTES)?;
    for id in moving_item_ids
        .iter()
        .map(|s| (*s).to_owned())
        .chain(moved_caption_ids.clone())
        .chain(moved_cue_ids.clone())
    {
        if !changed.contains(&id) {
            changed.push(id);
        }
    }
    changed.push(block.id.clone());
    normalize_stack_order(&mut candidate)?;

    let mut affected_start = binding.start_ms;
    let mut affected_end = old_end.max(new_end);
    for moved in &moved_blocks {
        let duration = manifest
            .blocks
            .iter()
            .find(|b| b.id == moved.block_id)
            .map_or(0, |b| b.binding.duration_ms);
        affected_start = affected_start.min(moved.from_start_ms.min(moved.to_start_ms));
        affected_end = affected_end.max(end(moved.from_start_ms.max(moved.to_start_ms), duration)?);
    }
    let overflow_resolved = overflow_ms == 0
        || ripple
        || input.fit_action == Some(NarrationRepairFitAction::UseFollowingGap);
    let acceptable = collisions.is_empty() && overflow_resolved;
    let plan = NarrationRepairPlan {
        expected_revision: input.expected_revision,
        manifest_id: manifest.id.clone(),
        block_id: block.id.clone(),
        timing_policy: input.timing_policy,
        fit_action: input.fit_action,
        track_id: binding.track_id.clone(),
        item_id: binding.item_id.clone(),
        previous_asset_id: binding.asset_id.clone(),
        previous_display_text: block.display_text.clone(),
        display_text: replacement.prepared.block.display_text.clone(),
        source_span: NarrationRepairSourceSpan {
            start_scalar: block.start_scalar,
            previous_end_scalar: block.end_scalar,
            end_scalar: replacement.prepared.block.end_scalar,
        },
        start_ms: binding.start_ms,
        previous_duration_ms: binding.duration_ms,
        duration_ms: new_duration,
        overflow_ms,
        underflow_ms,
        moved_blocks,
        moved_caption_ids,
        moved_cue_ids,
        removed_caption_ids,
        removed_cue_ids,
        created_caption_count: caption_refs.len(),
        created_cue_count: cue_refs.len(),
        collisions,
        affected_start_ms: affected_start,
        affected_end_ms: affected_end,
        acceptable,
    };
    Ok(BuiltRepair {
        candidate,
        plan,
        changed,
        asset_id: asset_id.to_owned(),
    })
}

/// Review range for a plan: changed interval plus bounded context, clipped.
pub fn narration_repair_review_range(
    plan: &NarrationRepairPlan,
    project_duration_ms: u64,
    context_before_ms: u64,
    context_after_ms: u64,
) -> Result<(u64, u64), CoreError> {
    if context_before_ms > MAX_NARRATION_REPAIR_CONTEXT_MS
        || context_after_ms > MAX_NARRATION_REPAIR_CONTEXT_MS
    {
        return Err(invalid("narration repair review context exceeds10000 ms"));
    }
    let start = plan.affected_start_ms.saturating_sub(context_before_ms);
    let stop = plan
        .affected_end_ms
        .saturating_add(context_after_ms)
        // The candidate is what renders: a shorter keep-timing replacement
        // can end the candidate before the previous audio did.
        .min(project_duration_ms);
    if stop <= start {
        return Err(invalid("narration repair review range is empty"));
    }
    Ok((start, stop))
}

impl EditorCore {
    /// Read-only plan against the expected revision. No project mutation.
    pub fn plan_narration_repair(
        &self,
        input: &NarrationRepairInput,
    ) -> Result<NarrationRepairPlan, CoreError> {
        let project = self.validate_revision(&input.project_id, input.expected_revision)?;
        let built = build_repair(
            &project,
            input,
            "plan-only",
            "assets/narration-repair-plan.wav",
        )?;
        Ok(built.plan)
    }

    /// Validate an untrusted repair and resolve its generated media path.
    pub fn validate_narration_repair_input(
        &self,
        input: &NarrationRepairInput,
    ) -> Result<PathBuf, CoreError> {
        let project = self.validate_revision(&input.project_id, input.expected_revision)?;
        validate_repair_input(&project, input)?;
        self.paths.generated_media_path(&input.replacement.path)
    }

    /// Build the in-memory candidate for review rendering together with its
    /// bounded review window. The candidate references `staged_relative_path`,
    /// which the transport stages in the project preview area and removes
    /// afterwards. Nothing is persisted.
    pub fn narration_repair_candidate(
        &self,
        input: &NarrationRepairInput,
        staged_relative_path: &str,
        context_before_ms: u64,
        context_after_ms: u64,
    ) -> Result<NarrationRepairCandidate, CoreError> {
        let project = self.validate_revision(&input.project_id, input.expected_revision)?;
        let built = build_repair(
            &project,
            input,
            &Uuid::new_v4().to_string(),
            staged_relative_path,
        )?;
        let (start_ms, end_ms) = narration_repair_review_range(
            &built.plan,
            built.candidate.duration_ms(),
            context_before_ms,
            context_after_ms,
        )?;
        Ok(NarrationRepairCandidate {
            project: built.candidate,
            plan: built.plan,
            start_ms,
            end_ms,
        })
    }

    /// Accept: one staged transaction, one revision, one undo step.
    pub fn commit_narration_repair(
        &self,
        input: NarrationRepairInput,
    ) -> Result<CommitNarrationRepairResult, CoreError> {
        let source = self.validate_narration_repair_input(&input)?;
        let asset_id = Uuid::new_v4().to_string();
        let (write, (plan, asset_id)) = self.edit_with_staged_change(
            &input.project_id,
            input.expected_revision,
            false,
            |prepared, dir, rollback| {
                let built = build_repair(
                    &prepared.project,
                    &input,
                    &asset_id,
                    &format!("assets/narration-pending-{asset_id}.wav"),
                )?;
                if !built.plan.acceptable {
                    if let Some(collision) = built.plan.collisions.first()
                        && collision.kind == NarrationRepairCollisionKind::LockedTrack
                    {
                        return Err(CoreError::new(
                            ErrorCode::TrackLocked,
                            "narration repair touches a locked track",
                        ));
                    }
                    return Err(invalid(
                        "narration repair plan is not acceptable; resolve overflow or collisions and replan",
                    ));
                }
                let mut candidate = built.candidate;
                crate::validation::validate_project_visual_properties(&candidate)?;
                crate::validation::narration_blocks::validate_project(&candidate)?;
                let drafts = crate::drafts::read_all_drafts(self.storage.as_ref(), dir)?;
                let asset_drafts = draft_asset_operations(&drafts);
                if crate::assets::blocking_asset_reference(
                    &candidate,
                    &asset_drafts,
                    &built.plan.previous_asset_id,
                )
                .is_none()
                {
                    candidate
                        .assets
                        .retain(|asset| asset.id != built.plan.previous_asset_id);
                }
                // All metadata and bindings were validated before import.
                let stored = crate::assets::store_generated_content_tracked(
                    self.storage.as_ref(),
                    dir,
                    &source,
                    rollback,
                )?;
                let asset = candidate
                    .assets
                    .iter_mut()
                    .find(|a| a.id == built.asset_id)
                    .expect("built repair asset");
                asset.project_relative_path = stored.relative_path;
                asset.content_hash = Some(stored.content_hash);
                asset.size_bytes = Some(stored.size_bytes);
                prepared.project = candidate;
                Ok((
                    AppliedBatch {
                        changed_ids: built.changed,
                        aliases: BTreeMap::new(),
                        summary: "Repaired one narration sentence",
                    },
                    (built.plan, built.asset_id),
                ))
            },
        )?;
        Ok(CommitNarrationRepairResult {
            write,
            plan,
            asset_id,
        })
    }
}
