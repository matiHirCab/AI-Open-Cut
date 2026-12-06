//! #210 single-sentence repair scenarios (narration-sentence-repair spec).
use opencut_editor_core::*;
use serde_json::{Value, json};

#[path = "support/narration_blocks.rs"]
mod support;
use support::*;

struct Fixture {
    root: tempfile::TempDir,
    core: EditorCore,
    project_id: String,
    manifest: NarrationManifest,
}

/// Three contiguous blocks "A. " [100,500), "B. " [500,1200), "C." [1200,1700).
fn three_blocks(captions: bool) -> Fixture {
    let (root, core, profile) = setup();
    let plan = core
        .plan_narration_blocks(input(&profile, "A. B. C.", Some(vec![3, 6, 8])))
        .unwrap();
    let project = core
        .create_project("Repair", ProjectSettings::default())
        .unwrap();
    let state = core.get_project(&project.project_id).unwrap();
    let audio = state
        .tracks
        .iter()
        .find(|t| t.track_type == TrackType::Audio)
        .unwrap()
        .id
        .clone();
    let caption_track = state
        .tracks
        .iter()
        .find(|t| t.track_type == TrackType::Caption)
        .unwrap()
        .id
        .clone();
    let mut blocks: Vec<_> = plan
        .blocks
        .iter()
        .zip([400, 700, 500])
        .map(|(b, d)| generated(root.path(), b, d))
        .collect();
    if captions {
        for block in &mut blocks {
            align(block, 200);
        }
    }
    let result = core
        .commit_narration_blocks(CommitNarrationBlocksInput {
            project_id: state.id.clone(),
            expected_revision: 0,
            plan,
            track_id: audio,
            start_ms: 100,
            blocks,
            marker_policy: if captions {
                SpeechMarkerPolicy::Sentence {}
            } else {
                SpeechMarkerPolicy::default()
            },
            caption: captions.then_some(NarrationCaptionOptions {
                track_id: caption_track,
                granularity: NarrationCaptionGranularity::Sentence,
            }),
        })
        .unwrap();
    Fixture {
        root,
        core,
        project_id: state.id,
        manifest: result.manifest,
    }
}

fn align(block: &mut NarrationGeneratedBlock, end_ms: u64) {
    let GeneratedAssetOrigin::SpeechSynthesis(generation) = &mut block.origin;
    generation.alignment = Some(SpeechAlignment {
        sentences: vec![SpeechTimedText {
            text: generation.request.text.clone(),
            start_ms: 0,
            end_ms,
        }],
        words: vec![],
        phonemes: vec![],
        quality: SpeechAlignmentQuality::Forced,
        provider_id: "independent-alignment-producer".into(),
        model_id: Some("actual-alignment-model".into()),
        model_version: None,
    });
}

fn repair(
    f: &Fixture,
    revision: u64,
    index: usize,
    text: &str,
    duration: u64,
    policy: NarrationRepairTimingPolicy,
    fit: Option<NarrationRepairFitAction>,
) -> NarrationRepairInput {
    let manifest = f
        .core
        .get_project(&f.project_id)
        .unwrap()
        .narration_manifests
        .into_iter()
        .find(|m| m.id == f.manifest.id)
        .unwrap();
    let block = &manifest.blocks[index];
    let mut request = block.request.clone();
    request.text = text.trim().to_owned();
    let planned = NarrationPlannedBlock {
        id: block.id.clone(),
        start_scalar: block.start_scalar,
        end_scalar: block.start_scalar + text.chars().count(),
        paragraph: block.paragraph,
        display_text: text.to_owned(),
        request,
    };
    let mut replacement = generated(f.root.path(), &planned, duration);
    replacement.path = f
        .root
        .path()
        .join(format!("repair-{}-{duration}.wav", uuid_like(text)));
    std::fs::write(&replacement.path, b"owned synthetic repair fixture").unwrap();
    NarrationRepairInput {
        project_id: f.project_id.clone(),
        expected_revision: revision,
        manifest_id: manifest.id.clone(),
        block_id: block.id.clone(),
        timing_policy: policy,
        fit_action: fit,
        replacement,
    }
}

/// Short deterministic file stem; long replacement texts must not exceed
/// file-name limits.
fn uuid_like(text: &str) -> String {
    let hex: String = text.bytes().take(32).map(|b| format!("{b:02x}")).collect();
    format!("{hex}-{}", text.len())
}

use NarrationRepairTimingPolicy::{KeepTiming, RippleOwnedSequence};

fn item_start(project: &Project, id: &str) -> u64 {
    project.find_item(id).unwrap().start_ms()
}

#[test]
fn keep_timing_reports_shorter_equal_and_longer_replacements() {
    let f = three_blocks(false);
    let shorter = f
        .core
        .plan_narration_repair(&repair(&f, 1, 1, "Bee. ", 500, KeepTiming, None))
        .unwrap();
    assert_eq!((shorter.underflow_ms, shorter.overflow_ms), (200, 0));
    assert!(shorter.acceptable && shorter.moved_blocks.is_empty());
    let equal = f
        .core
        .plan_narration_repair(&repair(&f, 1, 1, "Bee. ", 700, KeepTiming, None))
        .unwrap();
    assert_eq!((equal.underflow_ms, equal.overflow_ms), (0, 0));
    assert!(equal.acceptable);
    let longer = f
        .core
        .plan_narration_repair(&repair(&f, 1, 1, "Bee. ", 950, KeepTiming, None))
        .unwrap();
    assert_eq!((longer.underflow_ms, longer.overflow_ms), (0, 250));
    assert!(!longer.acceptable);
    assert!(longer.collisions.is_empty());
    assert_eq!(
        f.core.get_project(&f.project_id).unwrap().revision,
        1,
        "planning never mutates"
    );
    let rejected = f
        .core
        .commit_narration_repair(repair(&f, 1, 1, "Bee. ", 950, KeepTiming, None))
        .unwrap_err();
    assert_eq!(rejected.code, ErrorCode::ValidationFailed);
}

#[test]
fn following_gap_fit_accepts_free_space_and_reports_blocking_item() {
    let f = three_blocks(false);
    let last = f
        .core
        .plan_narration_repair(&repair(
            &f,
            1,
            2,
            "Sea.",
            900,
            KeepTiming,
            Some(NarrationRepairFitAction::UseFollowingGap),
        ))
        .unwrap();
    assert!(last.acceptable && last.moved_blocks.is_empty());
    let blocked = f
        .core
        .plan_narration_repair(&repair(
            &f,
            1,
            0,
            "Ay. ",
            600,
            KeepTiming,
            Some(NarrationRepairFitAction::UseFollowingGap),
        ))
        .unwrap();
    assert!(!blocked.acceptable);
    assert_eq!(blocked.collisions.len(), 1);
    assert_eq!(
        blocked.collisions[0].kind,
        NarrationRepairCollisionKind::Overlap
    );
    assert_eq!(
        blocked.collisions[0].blocking_item_id.as_deref(),
        Some(f.manifest.blocks[1].binding.item_id.as_str())
    );
}

#[test]
fn fit_action_is_rejected_for_ripple() {
    let f = three_blocks(false);
    let error = f
        .core
        .plan_narration_repair(&repair(
            &f,
            1,
            0,
            "Ay. ",
            600,
            RippleOwnedSequence,
            Some(NarrationRepairFitAction::UseFollowingGap),
        ))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ValidationFailed);
}

#[test]
fn ripple_moves_only_the_owned_sequence_and_commits_one_undo_step() {
    let f = three_blocks(true);
    let before = f.core.get_project(&f.project_id).unwrap();
    let mut input = repair(&f, 1, 0, "Ay there. ", 700, RippleOwnedSequence, None);
    align(&mut input.replacement, 300);
    let plan = f.core.plan_narration_repair(&input).unwrap();
    assert!(plan.acceptable, "{plan:?}");
    assert_eq!(
        plan.moved_blocks
            .iter()
            .map(|m| (m.from_start_ms, m.to_start_ms))
            .collect::<Vec<_>>(),
        [(500, 800), (1200, 1500)]
    );
    assert_eq!(plan.moved_caption_ids.len(), 2);
    assert_eq!(plan.moved_cue_ids.len(), 2);
    assert_eq!(plan.removed_caption_ids.len(), 1);
    assert_eq!(plan.source_span.end_scalar, 10);
    let result = f.core.commit_narration_repair(input).unwrap();
    assert_eq!(result.write.revision, 2);
    let after = f.core.get_project(&f.project_id).unwrap();
    let manifest = &after.narration_manifests[0];
    assert_eq!(manifest.source_text, "Ay there. B. C.");
    assert_eq!(
        manifest
            .blocks
            .iter()
            .map(|b| (b.start_scalar, b.end_scalar, b.binding.start_ms))
            .collect::<Vec<_>>(),
        [(0, 10, 100), (10, 13, 800), (13, 15, 1500)]
    );
    assert_eq!(manifest.blocks[0].id, f.manifest.blocks[0].id);
    assert_eq!(
        manifest.blocks[0].binding.item_id,
        f.manifest.blocks[0].binding.item_id
    );
    let record = manifest.blocks[0].repair.as_ref().unwrap();
    assert_eq!(record.timing_policy, RippleOwnedSequence);
    assert_eq!(record.previous_display_text, "A. ");
    assert_eq!(
        record.previous_asset_id,
        f.manifest.blocks[0].binding.asset_id
    );
    for (old, new) in f.manifest.blocks[1..].iter().zip(&manifest.blocks[1..]) {
        assert_eq!(old.id, new.id);
        assert_eq!(old.request, new.request);
        assert_eq!(old.binding.asset_id, new.binding.asset_id);
        assert_eq!(
            item_start(&after, &new.binding.item_id),
            old.binding.start_ms + 300
        );
        assert_eq!(
            item_start(&after, &new.binding.caption_refs[0].id),
            old.binding.caption_refs[0].start_ms + 300
        );
    }
    // Unrelated tracks are byte-identical.
    for (old, new) in before.tracks.iter().zip(&after.tracks) {
        if old.track_type != TrackType::Audio && old.track_type != TrackType::Caption {
            assert_eq!(
                serde_json::to_value(old).unwrap(),
                serde_json::to_value(new).unwrap()
            );
        }
    }
    // One undo step restores exactly, redo restores the repair.
    f.core.undo(&f.project_id, 2).unwrap();
    let undone = f.core.get_project(&f.project_id).unwrap();
    assert_eq!(undone.narration_manifests, before.narration_manifests);
    assert_eq!(
        serde_json::to_value(&undone.tracks).unwrap(),
        serde_json::to_value(&before.tracks).unwrap()
    );
    assert_eq!(undone.markers, before.markers);
    f.core.redo(&f.project_id, 3).unwrap();
    let reopened = EditorCore::new(f.core.paths().clone());
    let redone = reopened.get_project(&f.project_id).unwrap();
    assert_eq!(redone.narration_manifests, after.narration_manifests);
    assert_eq!(
        serde_json::to_value(&redone.tracks).unwrap(),
        serde_json::to_value(&after.tracks).unwrap()
    );
}

#[test]
fn ripple_reports_collision_with_another_manifest_and_leaves_it_fixed() {
    let f = three_blocks(false);
    let (_, _, profile) = setup();
    let _ = profile;
    // Second manifest on the same track at 1800 via a second commit.
    let state = f.core.get_project(&f.project_id).unwrap();
    let audio = f.manifest.blocks[0].binding.track_id.clone();
    let profile = f
        .core
        .create_narration_profile(NarrationProfileSettings {
            name: "Second".into(),
            language: "en".into(),
            voice_id: SpeechVoiceId("test_voice".into()),
            speed: 1.0,
            text_options: SpeechTextOptions::default(),
        })
        .unwrap();
    let plan = f
        .core
        .plan_narration_blocks(input(&profile, "D.", None))
        .unwrap();
    let blocks = vec![generated(f.root.path(), &plan.blocks[0], 300)];
    let second = f
        .core
        .commit_narration_blocks(CommitNarrationBlocksInput {
            project_id: state.id.clone(),
            expected_revision: 1,
            plan,
            track_id: audio,
            start_ms: 1800,
            blocks,
            marker_policy: SpeechMarkerPolicy::default(),
            caption: None,
        })
        .unwrap();
    let plan = f
        .core
        .plan_narration_repair(&repair(
            &f,
            2,
            0,
            "Ay there. ",
            700,
            RippleOwnedSequence,
            None,
        ))
        .unwrap();
    assert!(!plan.acceptable);
    assert_eq!(
        plan.collisions[0].blocking_item_id.as_deref(),
        Some(second.manifest.blocks[0].binding.item_id.as_str())
    );
    assert_eq!(
        plan.collisions[0].item_id.as_deref(),
        Some(f.manifest.blocks[2].binding.item_id.as_str())
    );
    let before = inventory(f.root.path());
    assert!(
        f.core
            .commit_narration_repair(repair(
                &f,
                2,
                0,
                "Ay there. ",
                700,
                RippleOwnedSequence,
                None
            ))
            .is_err()
    );
    assert_eq!(inventory(f.root.path()), before);
}

#[test]
fn ripple_shorter_moves_earlier_and_reports_underflow() {
    let f = three_blocks(false);
    let plan = f
        .core
        .plan_narration_repair(&repair(&f, 1, 1, "Bee. ", 300, RippleOwnedSequence, None))
        .unwrap();
    assert!(plan.acceptable);
    assert_eq!(plan.underflow_ms, 400);
    assert_eq!(plan.moved_blocks[0].to_start_ms, 800);
    assert_eq!((plan.affected_start_ms, plan.affected_end_ms), (500, 1700));
}

#[test]
fn locked_track_is_a_collision_and_commit_fails_unchanged() {
    let f = three_blocks(false);
    f.core
        .edit(
            &f.project_id,
            1,
            serde_json::from_value(json!({
                "operation":"update_track",
                "trackId": f.manifest.blocks[0].binding.track_id,
                "locked": true
            }))
            .unwrap(),
        )
        .unwrap();
    let input = repair(&f, 2, 1, "Bee. ", 700, KeepTiming, None);
    let plan = f.core.plan_narration_repair(&input).unwrap();
    assert_eq!(
        plan.collisions[0].kind,
        NarrationRepairCollisionKind::LockedTrack
    );
    let before = inventory(f.root.path());
    assert_eq!(
        f.core.commit_narration_repair(input).unwrap_err().code,
        ErrorCode::TrackLocked
    );
    assert_eq!(inventory(f.root.path()), before);
}

#[test]
fn stale_revision_conflicts_and_replan_reuses_the_same_media() {
    let f = three_blocks(false);
    let input = repair(&f, 1, 1, "Bee. ", 500, KeepTiming, None);
    f.core
        .edit(
            &f.project_id,
            1,
            serde_json::from_value(json!({
                "operation":"update_track",
                "trackId": f.core.get_project(&f.project_id).unwrap().tracks[0].id,
                "hidden": true
            }))
            .unwrap(),
        )
        .unwrap();
    let before = inventory(f.root.path());
    assert_eq!(
        f.core
            .commit_narration_repair(input.clone())
            .unwrap_err()
            .code,
        ErrorCode::RevisionConflict
    );
    assert_eq!(inventory(f.root.path()), before);
    let mut replanned = input;
    replanned.expected_revision = 2;
    assert!(f.core.plan_narration_repair(&replanned).unwrap().acceptable);
    assert_eq!(
        f.core
            .commit_narration_repair(replanned)
            .unwrap()
            .write
            .revision,
        3
    );
}

#[test]
fn invalid_replacements_fail_without_mutation() {
    let f = three_blocks(false);
    let cases: Vec<(NarrationRepairInput, ErrorCode)> = vec![
        (
            repair(&f, 1, 1, "   ", 500, KeepTiming, None),
            ErrorCode::ValidationFailed,
        ),
        (
            repair(&f, 1, 1, "B. ", 500, KeepTiming, None),
            ErrorCode::ValidationFailed,
        ),
        (
            {
                let mut i = repair(&f, 1, 1, "Bee. ", 500, KeepTiming, None);
                i.replacement.prepared.block.request.speed = 1.5;
                i
            },
            ErrorCode::ValidationFailed,
        ),
        (
            {
                let mut i = repair(&f, 1, 1, "Bee. ", 500, KeepTiming, None);
                i.block_id = "00000000-0000-4000-8000-000000000000".into();
                i
            },
            ErrorCode::ItemNotFound,
        ),
        (
            {
                let mut i = repair(&f, 1, 1, "Bee. ", 500, KeepTiming, None);
                i.replacement.prepared.block.display_text = "x".repeat(4097);
                i
            },
            ErrorCode::ValidationFailed,
        ),
    ];
    let before = inventory(f.root.path());
    for (input, code) in cases {
        assert_eq!(f.core.plan_narration_repair(&input).unwrap_err().code, code);
        assert_eq!(
            f.core.commit_narration_repair(input).unwrap_err().code,
            code
        );
    }
    assert_eq!(inventory(f.root.path()), before);
}

#[test]
fn captioned_manifest_requires_actual_replacement_alignment() {
    let f = three_blocks(true);
    let input = repair(&f, 1, 1, "Bee. ", 700, KeepTiming, None);
    let before = inventory(f.root.path());
    assert_eq!(
        f.core
            .commit_narration_repair(input.clone())
            .unwrap_err()
            .code,
        ErrorCode::ValidationFailed
    );
    assert_eq!(inventory(f.root.path()), before);
    let mut aligned = input;
    align(&mut aligned.replacement, 600);
    let result = f.core.commit_narration_repair(aligned).unwrap();
    let state = f.core.get_project(&f.project_id).unwrap();
    let block = &state.narration_manifests[0].blocks[1];
    assert_eq!(block.binding.caption_refs.len(), 1);
    assert_eq!(block.binding.caption_refs[0].text, "Bee.");
    assert_eq!(block.binding.cue_refs.len(), 1);
    let TimelineItem::Caption(caption) =
        state.find_item(&block.binding.caption_refs[0].id).unwrap()
    else {
        panic!("caption")
    };
    assert_eq!(caption.source.asset_id, result.asset_id);
    assert!(
        state
            .find_item(&f.manifest.blocks[1].binding.caption_refs[0].id)
            .is_none()
    );
}

#[test]
fn unchanged_regions_are_structurally_identical_after_keep_timing() {
    let f = three_blocks(false);
    let before = serde_json::to_value(f.core.get_project(&f.project_id).unwrap()).unwrap();
    f.core
        .commit_narration_repair(repair(&f, 1, 1, "Bee. ", 500, KeepTiming, None))
        .unwrap();
    let after = serde_json::to_value(f.core.get_project(&f.project_id).unwrap()).unwrap();
    let blocks = |v: &Value| v["narrationManifests"][0]["blocks"].clone();
    assert_eq!(blocks(&before)[0], blocks(&after)[0]);
    let mut later = blocks(&before)[2].clone();
    // Only the source span shifts by the two added scalars.
    later["startScalar"] = json!(8);
    later["endScalar"] = json!(10);
    assert_eq!(later, blocks(&after)[2]);
    assert_eq!(before["markers"], after["markers"]);
    let other_assets = |v: &Value| {
        v["assets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| {
                a["id"] != json!(f.manifest.blocks[1].binding.asset_id)
                    && a["fileName"] != json!(null)
                    && v["narrationManifests"][0]["blocks"][1]["binding"]["assetId"] != a["id"]
            })
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(other_assets(&before), other_assets(&after));
}

#[test]
fn repair_record_is_rejected_on_older_schema_and_legacy_duration_edit_still_fails() {
    let f = three_blocks(false);
    f.core
        .commit_narration_repair(repair(&f, 1, 1, "Bee. ", 500, KeepTiming, None))
        .unwrap();
    let state = f.core.get_project(&f.project_id).unwrap();
    // Legacy trim of an owned item still requires detach.
    assert!(
        f.core
            .edit(
                &f.project_id,
                2,
                serde_json::from_value(json!({
                    "operation":"trim_item",
                    "itemId": state.narration_manifests[0].blocks[0].binding.item_id,
                    "durationMs": 100
                }))
                .unwrap_or_else(|_| serde_json::from_value(json!({
                    "operation":"delete_item",
                    "itemId": state.narration_manifests[0].blocks[0].binding.item_id
                }))
                .unwrap()),
            )
            .is_err()
    );
    let mut forged = serde_json::to_value(&state).unwrap();
    forged["schemaVersion"] = json!(48);
    let dir = f.core.paths().projects_root().join(&state.id);
    std::fs::write(
        dir.join("project.json"),
        serde_json::to_vec(&forged).unwrap(),
    )
    .unwrap();
    let before = inventory(f.root.path());
    assert!(f.core.get_project(&state.id).is_err());
    assert_eq!(inventory(f.root.path()), before);
}

#[test]
fn review_range_is_bounded_and_clipped() {
    let f = three_blocks(false);
    let plan = f
        .core
        .plan_narration_repair(&repair(&f, 1, 1, "Bee. ", 500, KeepTiming, None))
        .unwrap();
    assert_eq!(
        narration_repair_review_range(&plan, 1700, 2000, 2000).unwrap(),
        (0, 1700)
    );
    assert_eq!(
        narration_repair_review_range(&plan, 10_000, 100, 100).unwrap(),
        (400, 1300)
    );
    assert_eq!(
        narration_repair_review_range(&plan, 1000, 0, 0).unwrap(),
        (500, 1000),
        "clipped to the candidate when the previous audio ended later"
    );
    assert!(narration_repair_review_range(&plan, 400, 0, 0).is_err());
    assert!(narration_repair_review_range(&plan, 10_000, 10_001, 0).is_err());
}

#[test]
fn preview_candidate_never_writes_project_state() {
    let f = three_blocks(false);
    let before = inventory(f.root.path());
    let NarrationRepairCandidate {
        project: candidate,
        plan,
        start_ms,
        end_ms,
    } = f
        .core
        .narration_repair_candidate(
            &repair(&f, 1, 1, "Bee. ", 500, KeepTiming, None),
            "previews/repair-candidate.wav",
            2000,
            2000,
        )
        .unwrap();
    assert_eq!((start_ms, end_ms), (0, 1700));
    assert!(plan.acceptable);
    assert!(
        candidate
            .assets
            .iter()
            .any(|a| a.project_relative_path == "previews/repair-candidate.wav")
    );
    let mut after = inventory(f.root.path());
    after.retain(|p, _| !p.to_string_lossy().contains("repair-"));
    let mut before_filtered = before;
    before_filtered.retain(|p, _| !p.to_string_lossy().contains("repair-"));
    assert_eq!(after, before_filtered);
}

#[test]
fn replacement_text_uses_the_shared_block_byte_limit_on_a_two_block_manifest() {
    let (root, core, profile) = setup();
    let limit = fixture()["limits"]["blockTextBytes"].as_u64().unwrap() as usize;
    let committed = core
        .commit_narration_blocks(commit_input(root.path(), &core, &profile))
        .unwrap();
    let f = Fixture {
        root,
        core,
        project_id: committed.write.project_id.clone(),
        manifest: committed.manifest,
    };
    let at_limit = format!("{} ", "b".repeat(limit - 1));
    assert!(
        f.core
            .plan_narration_repair(&repair(&f, 1, 1, &at_limit, 700, KeepTiming, None))
            .unwrap()
            .acceptable
    );
    let over = format!("{} ", "b".repeat(limit));
    assert_eq!(
        f.core
            .plan_narration_repair(&repair(&f, 1, 1, &over, 700, KeepTiming, None))
            .unwrap_err()
            .code,
        ErrorCode::ValidationFailed
    );
}

const CONTRACT: &str = include_str!("../../../contracts/narration-repair-v1.json");

fn policy(value: &Value) -> NarrationRepairTimingPolicy {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn contract_timing_and_invalid_cases_match_the_core() {
    let contract: Value = serde_json::from_str(CONTRACT).unwrap();
    assert_eq!(
        contract["projectSchemaVersion"],
        json!(PROJECT_SCHEMA_VERSION)
    );
    let f = three_blocks(false);
    for case in contract["timingCases"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let fit = case
            .get("fitAction")
            .map(|v| serde_json::from_value::<NarrationRepairFitAction>(v.clone()).unwrap());
        let plan = f
            .core
            .plan_narration_repair(&repair(
                &f,
                1,
                case["block"].as_u64().unwrap() as usize,
                case["text"].as_str().unwrap(),
                case["durationMs"].as_u64().unwrap(),
                policy(&case["timingPolicy"]),
                fit,
            ))
            .unwrap();
        assert_eq!(
            plan.overflow_ms,
            case["overflowMs"].as_u64().unwrap(),
            "{name}"
        );
        assert_eq!(
            plan.underflow_ms,
            case["underflowMs"].as_u64().unwrap(),
            "{name}"
        );
        assert_eq!(
            plan.acceptable,
            case["acceptable"].as_bool().unwrap(),
            "{name}"
        );
        let moved: Vec<Value> = plan
            .moved_blocks
            .iter()
            .map(|m| json!([m.from_start_ms, m.to_start_ms]))
            .collect();
        assert_eq!(Value::Array(moved), case["moved"], "{name}");
        if let Some(expected) = case.get("collisions") {
            let kinds: Vec<Value> = plan
                .collisions
                .iter()
                .map(|c| serde_json::to_value(c.kind).unwrap())
                .collect();
            assert_eq!(&Value::Array(kinds), expected, "{name}");
        }
    }
    let cases: Vec<(String, NarrationRepairInput, Value)> = contract["invalidCases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| {
            let mut input = repair(
                &f,
                1,
                1,
                case["text"].as_str().unwrap(),
                500,
                case.get("timingPolicy").map_or(KeepTiming, policy),
                case.get("fitAction")
                    .map(|v| serde_json::from_value(v.clone()).unwrap()),
            );
            if let Some(speed) = case.get("speed") {
                input.replacement.prepared.block.request.speed = speed.as_f64().unwrap() as _;
            }
            if let Some(block) = case.get("blockId") {
                input.block_id = block.as_str().unwrap().into();
            }
            (
                case["name"].as_str().unwrap().to_owned(),
                input,
                case["code"].clone(),
            )
        })
        .collect();
    let before = inventory(f.root.path());
    for (name, input, expected) in cases {
        let code =
            serde_json::to_value(f.core.plan_narration_repair(&input).unwrap_err().code).unwrap();
        assert_eq!(code, expected, "{name}");
        let code =
            serde_json::to_value(f.core.commit_narration_repair(input).unwrap_err().code).unwrap();
        assert_eq!(code, expected, "{name}");
    }
    assert_eq!(inventory(f.root.path()), before);
    assert_eq!(f.core.get_project(&f.project_id).unwrap().revision, 1);
}

#[test]
fn schema48_current_and_history_migrate_and_forged_retained_repair_fails_unchanged() {
    let f = three_blocks(false);
    let dir = f.core.paths().projects_root().join(&f.project_id);
    let mut legacy = serde_json::to_value(f.core.get_project(&f.project_id).unwrap()).unwrap();
    legacy["schemaVersion"] = json!(48);
    let write = |project: &Value, history: &Value| {
        std::fs::write(
            dir.join("project.json"),
            serde_json::to_vec(project).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.join("history.json"),
            serde_json::to_vec(history).unwrap(),
        )
        .unwrap();
    };
    write(&legacy, &json!({"undo":[legacy.clone()],"redo":[]}));
    let migrated = f.core.get_project(&f.project_id).unwrap();
    assert_eq!(migrated.schema_version, 49);
    assert!(
        migrated.narration_manifests[0]
            .blocks
            .iter()
            .all(|b| b.repair.is_none())
    );
    let history: Value =
        serde_json::from_slice(&std::fs::read(dir.join("history.json")).unwrap()).unwrap();
    assert_eq!(history["undo"][0]["schemaVersion"], 49);

    let g = three_blocks(false);
    g.core
        .commit_narration_repair(repair(&g, 1, 1, "Bee. ", 500, KeepTiming, None))
        .unwrap();
    let mut forged = serde_json::to_value(g.core.get_project(&g.project_id).unwrap()).unwrap();
    assert!(forged["narrationManifests"][0]["blocks"][1]["repair"].is_object());
    forged["schemaVersion"] = json!(48);
    write(&legacy, &json!({"undo":[forged],"redo":[]}));
    let before = inventory(f.root.path());
    let error = f.core.get_project(&f.project_id).unwrap_err();
    assert!(error.message.contains("repair"), "{}", error.message);
    assert_eq!(inventory(f.root.path()), before);
}

#[test]
fn late_import_failure_rolls_back_without_any_project_change() {
    let f = three_blocks(false);
    let input = repair(&f, 1, 1, "Bee. ", 500, KeepTiming, None);
    let plan = f.core.plan_narration_repair(&input).unwrap();
    assert!(plan.acceptable);
    // The replacement passes planning, then disappears before managed import.
    std::fs::remove_file(&input.replacement.path).unwrap();
    let before = inventory(f.root.path());
    let state = f.core.get_project(&f.project_id).unwrap();
    assert!(f.core.commit_narration_repair(input).is_err());
    assert_eq!(inventory(f.root.path()), before);
    assert_eq!(
        serde_json::to_value(f.core.get_project(&f.project_id).unwrap()).unwrap(),
        serde_json::to_value(state).unwrap()
    );
}
