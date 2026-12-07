use std::{
    env,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use opencut_editor_core::{
    AudioAnalysisOptions, BatchEditOperation, CaptionStyle, CommitGeneratedAssetRequest,
    CommitTranscriptionRequest, CoreError, EditOperation, EditorCore, ExportOptions,
    GeneratedAssetOrigin, MediaProbeFacts, MediaType, PathPolicy, PreviewRangeOptions,
    PreviewResolution, PreviewReviewOptions, ProjectSettings, Renderer,
    ReplaceGeneratedAssetRequest, TranscriptionSegment,
};
use serde::{Deserialize, Serialize};

mod worker;

const HEADLESS_PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Deserialize, strum::VariantNames)]
#[serde(
    tag = "operation",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[strum(serialize_all = "snake_case")]
enum Request {
    AnalyzeAudio {
        project_id: String,
        expected_revision: u64,
        start_ms: u64,
        end_ms: u64,
        waveform_bins: u32,
    },
    Status {
        #[serde(default)]
        protocol_version: Option<u32>,
        #[serde(default)]
        text_layout_version: Option<u32>,
        #[serde(default)]
        styled_text_layers_version: Option<u32>,
    },
    NarrationBlocksPlan {
        input: opencut_editor_core::NarrationPlanInput,
    },
    CommitNarrationBlocks {
        input: opencut_editor_core::CommitNarrationBlocksInput,
    },
    NarrationRepairPlan {
        input: opencut_editor_core::NarrationRepairInput,
    },
    NarrationRepairPreview {
        input: opencut_editor_core::NarrationRepairInput,
        #[serde(default)]
        context_before_ms: Option<u64>,
        #[serde(default)]
        context_after_ms: Option<u64>,
        #[serde(default)]
        resolution: PreviewResolution,
        fps: Option<u32>,
        include_audio: Option<bool>,
    },
    CommitNarrationRepair {
        input: opencut_editor_core::NarrationRepairInput,
    },
    DetachNarrationBlock {
        project_id: String,
        expected_revision: u64,
        manifest_id: String,
        block_id: String,
    },
    NarrationProfileList {},
    ChannelPackList {},
    ChannelPackGet {
        pack_id: String,
    },
    ChannelPackCapture {
        capture: opencut_editor_core::ChannelCaptureInput,
    },
    ChannelPackUpdate {
        pack_id: String,
        expected_version: u64,
        capture: opencut_editor_core::ChannelCaptureInput,
    },
    ChannelPackImport {
        name: String,
        package_json: String,
    },
    ChannelPackApply {
        project_id: String,
        expected_revision: u64,
        pack_id: String,
        expected_version: u64,
        images: Vec<opencut_editor_core::ChannelImageBinding>,
        narration: opencut_editor_core::ChannelNarrationChoice,
        application: opencut_editor_core::ChannelApplyMode,
    },
    NarrationProfileGet {
        profile_id: String,
    },
    NarrationProfileCreate {
        settings: opencut_editor_core::NarrationProfileSettings,
    },
    NarrationProfileUpdate {
        profile_id: String,
        expected_version: u64,
        settings: opencut_editor_core::NarrationProfileSettings,
    },
    NarrationProfileResolve {
        application: opencut_editor_core::NarrationProfileApplication,
    },
    ListProjects {},
    CreateProject {
        name: String,
        #[serde(default)]
        settings: Option<ProjectSettings>,
    },
    OpenProject {
        project_id: String,
    },
    GetState {
        project_id: String,
        start_ms: Option<u64>,
        end_ms: Option<u64>,
    },
    PrepareArtwork {
        project_id: String,
        expected_revision: u64,
        source_asset_id: String,
        parameters: opencut_editor_core::ArtworkParameters,
    },
    CommitArtwork {
        manifest: opencut_editor_core::ArtworkManifest,
    },
    ImportAsset {
        project_id: String,
        expected_revision: u64,
        path: PathBuf,
        media_type: MediaType,
    },
    DeleteAsset {
        project_id: String,
        expected_revision: u64,
        asset_id: String,
    },
    CommitGeneratedAsset {
        #[serde(default)]
        marker_policy: opencut_editor_core::SpeechMarkerPolicy,
        project_id: String,
        expected_revision: u64,
        path: PathBuf,
        track_id: String,
        start_ms: u64,
        display_name: String,
        origin: GeneratedAssetOrigin,
    },
    ReplaceGeneratedAsset {
        project_id: String,
        expected_revision: u64,
        path: PathBuf,
        item_id: String,
        origin: GeneratedAssetOrigin,
    },
    Edit {
        project_id: String,
        expected_revision: u64,
        edit: Box<EditOperation>,
    },
    EditBatch {
        project_id: String,
        expected_revision: u64,
        operations: Vec<BatchEditOperation>,
    },
    CreateDraft {
        project_id: String,
        expected_revision: u64,
        operations: Vec<EditOperation>,
        label: Option<String>,
    },
    GetDraft {
        project_id: String,
        draft_id: String,
    },
    UpdateDraft {
        project_id: String,
        draft_id: String,
        expected_revision: u64,
        operations: Vec<EditOperation>,
        label: Option<String>,
    },
    RebaseDraft {
        project_id: String,
        draft_id: String,
        expected_revision: u64,
    },
    GetDraftState {
        project_id: String,
        draft_id: String,
    },
    CommitDraft {
        project_id: String,
        draft_id: String,
        expected_revision: u64,
    },
    DiscardDraft {
        project_id: String,
        draft_id: String,
    },
    RenderDraftPreview {
        project_id: String,
        draft_id: String,
        time_ms: u64,
    },
    ResolveAssetInput {
        project_id: String,
        asset_id: String,
    },
    ValidateSpeechAlignment {
        project_id: String,
        asset_id: String,
        known_text: String,
        expected_revision: Option<u64>,
        #[serde(default, deserialize_with = "present_speech_alignment")]
        alignment: Option<opencut_editor_core::SpeechAlignment>,
    },
    CommitTranscription {
        project_id: String,
        expected_revision: u64,
        asset_id: String,
        caption_track_id: Option<String>,
        provider_id: String,
        model_id: String,
        model_version: Option<String>,
        language: String,
        generated_at_ms: u64,
        segments: Vec<TranscriptionSegment>,
        style: CaptionStyle,
    },
    Undo {
        project_id: String,
        expected_revision: u64,
    },
    Redo {
        project_id: String,
        expected_revision: u64,
    },
    RenderPreview {
        project_id: String,
        expected_revision: u64,
        time_ms: u64,
    },
    RenderPreviewRange {
        project_id: String,
        expected_revision: u64,
        start_ms: u64,
        end_ms: u64,
        width: u32,
        height: u32,
        fps: u32,
        include_audio: bool,
    },
    RenderReviewRange {
        project_id: String,
        expected_revision: u64,
        start_ms: u64,
        end_ms: u64,
        #[serde(default)]
        resolution: PreviewResolution,
        fps: Option<u32>,
        include_audio: Option<bool>,
    },
    ExportVideo {
        project_id: String,
        expected_revision: u64,
        relative_path: PathBuf,
        width: u32,
        height: u32,
        overwrite: bool,
    },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event<T: Serialize> {
    Progress { progress: f64 },
    Result { result: T },
    Error { error: ErrorBody },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ErrorBody {
    code: opencut_editor_core::ErrorCode,
    message: String,
    retryable: bool,
    failed_stage: Option<String>,
    ffmpeg_exit_code: Option<i32>,
    ffmpeg_stderr_excerpt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ffmpeg_spawn: Option<Box<opencut_editor_core::FfmpegSpawnDiagnostic>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    render_budget: Option<Box<opencut_editor_core::RenderBudgetDiagnostic>>,
}

impl From<CoreError> for ErrorBody {
    fn from(error: CoreError) -> Self {
        Self {
            code: error.code,
            message: error.message,
            retryable: error.retryable,
            failed_stage: error.failed_stage,
            ffmpeg_exit_code: error.ffmpeg_exit_code,
            ffmpeg_stderr_excerpt: error.ffmpeg_stderr_excerpt,
            ffmpeg_spawn: error.ffmpeg_spawn,
            render_budget: error.render_budget,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubsystemStatus {
    ready: bool,
    capabilities: Vec<&'static str>,
    error: Option<ErrorBody>,
}

#[derive(Serialize)]
struct HeadlessSubsystems {
    editor: SubsystemStatus,
    rendering: SubsystemStatus,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    project_schema_version: u32,
    text_layout_version: u32,
    ready: bool,
    version: &'static str,
    protocol_version: u32,
    capabilities: Vec<&'static str>,
    subsystems: HeadlessSubsystems,
}

fn main() {
    if let Err(error) = run() {
        let _ = emit(Event::<serde_json::Value>::Error {
            error: error.into(),
        });
        std::process::exit(1);
    }
}

fn run() -> Result<(), CoreError> {
    if env::args().any(|argument| argument == "--dispose-owned-preview") {
        return dispose_preview_input();
    }
    let (core, renderer) = configured_services()?;
    if env::args().any(|argument| argument == "--render-worker") {
        return worker::run(&core, &renderer);
    }
    if env::args().any(|argument| argument == "--health") {
        emit(Event::Result {
            result: status(&renderer),
        })?;
        return Ok(());
    }

    let mut input = String::new();
    io::stdin().read_to_string(&mut input).map_err(|error| {
        CoreError::new(
            opencut_editor_core::ErrorCode::InvalidArgument,
            error.to_string(),
        )
    })?;
    let request = parse_request(input.trim())?;
    dispatch(&core, &renderer, request, &mut EventSink(&mut emit))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OwnedPreviewInput {
    project_id: String,
    relative_path: String,
}

fn dispose_preview_input() -> Result<(), CoreError> {
    let unsafe_input = || {
        CoreError::new(
            opencut_editor_core::ErrorCode::ValidationFailed,
            "Preview artifact disposal is unavailable or unsafe",
        )
    };
    let mut input = Vec::new();
    io::stdin()
        .take(1025)
        .read_to_end(&mut input)
        .map_err(|_| unsafe_input())?;
    if input.len() > 1024 {
        return Err(unsafe_input());
    }
    let input: OwnedPreviewInput = serde_json::from_slice(&input).map_err(|_| unsafe_input())?;
    let root = env::var_os("OPENCUT_PROJECTS_DIR").ok_or_else(unsafe_input)?;
    opencut_editor_core::dispose_owned_preview(
        Path::new(&root),
        &input.project_id,
        &input.relative_path,
    )?;
    emit(Event::Result {
        result: serde_json::json!({"disposed": true}),
    })
}

struct EventSink<'a>(&'a mut dyn FnMut(serde_json::Value) -> Result<(), CoreError>);
impl EventSink<'_> {
    fn value(&mut self, value: impl Serialize) -> Result<(), CoreError> {
        self.event(Event::Result { result: value })
    }
    fn event(&mut self, event: impl Serialize) -> Result<(), CoreError> {
        (self.0)(serde_json::to_value(event)?)
    }
}

fn dispatch(
    core: &EditorCore,
    renderer: &Renderer,
    request: Request,
    sink: &mut EventSink<'_>,
) -> Result<(), CoreError> {
    match request {
        Request::Status {
            protocol_version,
            text_layout_version,
            styled_text_layers_version,
        } => {
            negotiate_protocol_version(protocol_version)?;
            if styled_text_layers_version.is_some_and(|version| version != 1) {
                return Err(CoreError::new(
                    opencut_editor_core::ErrorCode::InvalidArgument,
                    "unsupported styled text layers contract version",
                ));
            }
            if text_layout_version.is_some_and(|version| version != 2) {
                return Err(CoreError::new(
                    opencut_editor_core::ErrorCode::InvalidArgument,
                    "unsupported text layout contract version",
                ));
            }
            sink.value(status(renderer))
        }
        Request::NarrationBlocksPlan { input } => sink.value(core.plan_narration_blocks(input)?),
        Request::CommitNarrationBlocks { mut input } => {
            let paths = core.validate_narration_blocks_input(&input)?;
            for (block, path) in input.blocks.iter_mut().zip(paths) {
                let probe = renderer.probe(&path)?;
                if !probe.has_audio || probe.duration_ms != Some(block.duration_ms) {
                    return Err(CoreError::new(
                        opencut_editor_core::ErrorCode::ValidationFailed,
                        "narration duration/audio must match actual probed generated media",
                    ));
                }
                block.path = path;
                block.probe = MediaProbeFacts {
                    duration_ms: probe.duration_ms,
                    has_audio: probe.has_audio,
                    has_video: probe.has_video,
                    format_name: probe.format_name,
                    video_codec: probe.video_codec,
                    video_width: probe.video_width,
                    video_height: probe.video_height,
                    audio_codec: probe.audio_codec,
                    audio_channels: probe.audio_channels,
                    audio_sample_rate_hz: probe.audio_sample_rate_hz,
                };
            }
            sink.value(core.commit_narration_blocks(input)?)
        }
        Request::NarrationRepairPlan { mut input } => {
            let path = core.validate_narration_repair_input(&input)?;
            probe_repair_media(renderer, &path, &mut input.replacement)?;
            sink.value(core.plan_narration_repair(&input)?)
        }
        Request::NarrationRepairPreview {
            mut input,
            context_before_ms,
            context_after_ms,
            resolution,
            fps,
            include_audio,
        } => {
            let path = core.validate_narration_repair_input(&input)?;
            probe_repair_media(renderer, &path, &mut input.replacement)?;
            let project_dir = core.paths().project_dir(&input.project_id)?;
            let staged = format!(
                "previews/repair-{}-{}.wav",
                input.block_id,
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            );
            let candidate = core.narration_repair_candidate(
                &input,
                &staged,
                context_before_ms
                    .unwrap_or(opencut_editor_core::DEFAULT_NARRATION_REPAIR_CONTEXT_MS),
                context_after_ms
                    .unwrap_or(opencut_editor_core::DEFAULT_NARRATION_REPAIR_CONTEXT_MS),
            )?;
            let staged_path = project_dir.join(&staged);
            std::fs::copy(&path, &staged_path).map_err(|_| {
                CoreError::new(
                    opencut_editor_core::ErrorCode::InternalError,
                    "could not stage narration repair preview media",
                )
            })?;
            let rendered = renderer.render_review_range(
                &candidate.project,
                &project_dir,
                PreviewReviewOptions {
                    start_ms: candidate.start_ms,
                    end_ms: candidate.end_ms,
                    resolution,
                    fps,
                    include_audio,
                },
                |progress| {
                    let _ = sink.event(Event::<serde_json::Value>::Progress {
                        progress: progress.progress,
                    });
                },
            );
            let _ = std::fs::remove_file(&staged_path);
            sink.value(serde_json::json!({
                "plan": candidate.plan,
                "startMs": candidate.start_ms,
                "endMs": candidate.end_ms,
                "artifact": rendered?,
            }))
        }
        Request::CommitNarrationRepair { mut input } => {
            let path = core.validate_narration_repair_input(&input)?;
            probe_repair_media(renderer, &path, &mut input.replacement)?;
            sink.value(core.commit_narration_repair(input)?)
        }
        Request::DetachNarrationBlock {
            project_id,
            expected_revision,
            manifest_id,
            block_id,
        } => sink.value(core.detach_narration_block(
            &project_id,
            expected_revision,
            &manifest_id,
            &block_id,
        )?),
        Request::NarrationProfileList {} => sink.value(core.list_narration_profiles()?),
        Request::ChannelPackList {} => sink.value(core.list_channel_packs()?),
        Request::ChannelPackGet { pack_id } => sink.value(core.get_channel_pack(&pack_id)?),
        Request::ChannelPackCapture { capture } => sink.value(core.capture_channel_pack(capture)?),
        Request::ChannelPackUpdate {
            pack_id,
            expected_version,
            capture,
        } => sink.value(core.update_channel_pack(&pack_id, expected_version, capture)?),
        Request::ChannelPackImport { name, package_json } => {
            sink.value(core.import_channel_pack(&name, &package_json)?)
        }
        Request::ChannelPackApply {
            project_id,
            expected_revision,
            pack_id,
            expected_version,
            images,
            narration,
            application,
        } => sink.value(
            core.apply_channel_pack(opencut_editor_core::ChannelApplyInput {
                project_id,
                expected_revision,
                pack_id,
                expected_version,
                images,
                narration,
                application,
            })?,
        ),
        Request::NarrationProfileGet { profile_id } => {
            sink.value(core.get_narration_profile(&profile_id)?)
        }
        Request::NarrationProfileCreate { settings } => {
            sink.value(core.create_narration_profile(settings)?)
        }
        Request::NarrationProfileUpdate {
            profile_id,
            expected_version,
            settings,
        } => sink.value(core.update_narration_profile(&profile_id, expected_version, settings)?),
        Request::NarrationProfileResolve { application } => {
            sink.value(core.resolve_narration_profile(application)?)
        }
        Request::ListProjects {} => sink.value(core.list_projects()?),
        Request::CreateProject { name, settings } => {
            sink.value(core.create_project(&name, settings.unwrap_or_default())?)
        }
        Request::OpenProject { project_id } => sink.value(core.get_state(&project_id, None)?),
        Request::GetState {
            project_id,
            start_ms,
            end_ms,
        } => {
            let range = match (start_ms, end_ms) {
                (None, None) => None,
                (Some(start), Some(end)) => Some((start, end)),
                _ => {
                    return Err(CoreError::new(
                        opencut_editor_core::ErrorCode::InvalidArgument,
                        "startMs and endMs must be supplied together",
                    ));
                }
            };
            sink.value(core.get_state(&project_id, range)?)
        }
        Request::PrepareArtwork {
            project_id,
            expected_revision,
            source_asset_id,
            parameters,
        } => sink.value(core.prepare_artwork(
            &project_id,
            expected_revision,
            &source_asset_id,
            parameters,
        )?),
        Request::CommitArtwork { manifest } => sink.value(core.commit_artwork(manifest)?),
        Request::ImportAsset {
            project_id,
            expected_revision,
            path,
            media_type,
        } => {
            let resolved = core.paths().import_path(&path)?;
            let probe = renderer.probe(&resolved)?;
            match media_type {
                MediaType::Image if !probe.has_video => {
                    return Err(CoreError::new(
                        opencut_editor_core::ErrorCode::UnsupportedMedia,
                        "selected file is not an image",
                    ));
                }
                MediaType::Video if !probe.has_video => {
                    return Err(CoreError::new(
                        opencut_editor_core::ErrorCode::UnsupportedMedia,
                        "selected file has no video stream",
                    ));
                }
                MediaType::Audio if !probe.has_audio => {
                    return Err(CoreError::new(
                        opencut_editor_core::ErrorCode::UnsupportedMedia,
                        "selected file has no audio stream",
                    ));
                }
                _ => {}
            }
            sink.value(core.import_asset(
                &project_id,
                expected_revision,
                resolved,
                media_type,
                MediaProbeFacts {
                    duration_ms: probe.duration_ms,
                    has_audio: probe.has_audio,
                    has_video: probe.has_video,
                    format_name: probe.format_name,
                    video_codec: probe.video_codec,
                    video_width: probe.video_width,
                    video_height: probe.video_height,
                    audio_codec: probe.audio_codec,
                    audio_channels: probe.audio_channels,
                    audio_sample_rate_hz: probe.audio_sample_rate_hz,
                },
            )?)
        }
        Request::DeleteAsset {
            project_id,
            expected_revision,
            asset_id,
        } => sink.value(core.delete_asset(&project_id, expected_revision, &asset_id)?),
        Request::CommitGeneratedAsset {
            marker_policy,
            project_id,
            expected_revision,
            path,
            track_id,
            start_ms,
            display_name,
            origin,
        } => {
            let resolved = core.paths().generated_media_path(&path)?;
            let probe = renderer.probe(&resolved)?;
            if !probe.has_audio {
                return Err(CoreError::new(
                    opencut_editor_core::ErrorCode::UnsupportedMedia,
                    "generated speech has no audio stream",
                ));
            }
            let duration_ms = probe
                .duration_ms
                .filter(|duration| *duration > 0)
                .ok_or_else(|| {
                    CoreError::new(
                        opencut_editor_core::ErrorCode::UnsupportedMedia,
                        "generated speech has no positive duration",
                    )
                })?;
            sink.value(core.commit_generated_asset(CommitGeneratedAssetRequest {
                marker_policy,
                project_id,
                expected_revision,
                path: resolved,
                track_id,
                start_ms,
                duration_ms,
                display_name,
                origin,
                probe: MediaProbeFacts {
                    duration_ms: probe.duration_ms,
                    has_audio: probe.has_audio,
                    has_video: probe.has_video,
                    format_name: probe.format_name,
                    video_codec: probe.video_codec,
                    video_width: probe.video_width,
                    video_height: probe.video_height,
                    audio_codec: probe.audio_codec,
                    audio_channels: probe.audio_channels,
                    audio_sample_rate_hz: probe.audio_sample_rate_hz,
                },
            })?)
        }
        Request::ReplaceGeneratedAsset {
            project_id,
            expected_revision,
            path,
            item_id,
            origin,
        } => {
            let resolved = core.paths().generated_media_path(&path)?;
            let probe = renderer.probe(&resolved)?;
            if !probe.has_audio {
                return Err(CoreError::new(
                    opencut_editor_core::ErrorCode::UnsupportedMedia,
                    "generated speech has no audio stream",
                ));
            }
            let duration_ms = probe
                .duration_ms
                .filter(|duration| *duration > 0)
                .ok_or_else(|| {
                    CoreError::new(
                        opencut_editor_core::ErrorCode::UnsupportedMedia,
                        "generated speech has no positive duration",
                    )
                })?;
            sink.value(core.replace_generated_asset(ReplaceGeneratedAssetRequest {
                project_id,
                expected_revision,
                path: resolved,
                item_id,
                duration_ms,
                origin,
                probe: MediaProbeFacts {
                    duration_ms: probe.duration_ms,
                    has_audio: probe.has_audio,
                    has_video: probe.has_video,
                    format_name: probe.format_name,
                    video_codec: probe.video_codec,
                    video_width: probe.video_width,
                    video_height: probe.video_height,
                    audio_codec: probe.audio_codec,
                    audio_channels: probe.audio_channels,
                    audio_sample_rate_hz: probe.audio_sample_rate_hz,
                },
            })?)
        }
        Request::Edit {
            project_id,
            expected_revision,
            edit,
        } => sink.value(core.edit(&project_id, expected_revision, *edit)?),
        Request::EditBatch {
            project_id,
            expected_revision,
            operations,
        } => sink.value(core.edit_batch(&project_id, expected_revision, operations)?),
        Request::CreateDraft {
            project_id,
            expected_revision,
            operations,
            label,
        } => sink.value(core.create_draft(&project_id, expected_revision, operations, label)?),
        Request::GetDraft {
            project_id,
            draft_id,
        } => sink.value(core.get_draft(&project_id, &draft_id)?),
        Request::UpdateDraft {
            project_id,
            draft_id,
            expected_revision,
            operations,
            label,
        } => sink.value(core.update_draft(
            &project_id,
            &draft_id,
            expected_revision,
            operations,
            label,
        )?),
        Request::RebaseDraft {
            project_id,
            draft_id,
            expected_revision,
        } => sink.value(core.rebase_draft(&project_id, &draft_id, expected_revision)?),
        Request::GetDraftState {
            project_id,
            draft_id,
        } => sink.value(core.get_draft_state(&project_id, &draft_id)?),
        Request::CommitDraft {
            project_id,
            draft_id,
            expected_revision,
        } => sink.value(core.commit_draft(&project_id, &draft_id, expected_revision)?),
        Request::DiscardDraft {
            project_id,
            draft_id,
        } => sink.value(core.discard_draft(&project_id, &draft_id)?),
        Request::RenderDraftPreview {
            project_id,
            draft_id,
            time_ms,
        } => {
            let state = core.get_draft_state(&project_id, &draft_id)?;
            let dir = core.project_directory(&project_id)?;
            sink.value(renderer.render_preview(&state.project, &dir, time_ms)?)
        }
        Request::ResolveAssetInput {
            project_id,
            asset_id,
        } => sink.value(core.resolve_asset_input(&project_id, &asset_id)?),
        Request::ValidateSpeechAlignment {
            project_id,
            asset_id,
            known_text,
            expected_revision,
            alignment,
        } => sink.value(core.validate_speech_alignment(
            &project_id,
            &asset_id,
            &known_text,
            expected_revision,
            alignment.as_ref(),
        )?),
        Request::CommitTranscription {
            project_id,
            expected_revision,
            asset_id,
            caption_track_id,
            provider_id,
            model_id,
            model_version,
            language,
            generated_at_ms,
            segments,
            style,
        } => sink.value(core.commit_transcription(CommitTranscriptionRequest {
            project_id,
            expected_revision,
            asset_id,
            caption_track_id,
            provider_id,
            model_id,
            model_version,
            language,
            generated_at_ms,
            segments,
            style,
        })?),
        Request::Undo {
            project_id,
            expected_revision,
        } => sink.value(core.undo(&project_id, expected_revision)?),
        Request::Redo {
            project_id,
            expected_revision,
        } => sink.value(core.redo(&project_id, expected_revision)?),
        Request::AnalyzeAudio {
            project_id,
            expected_revision,
            start_ms,
            end_ms,
            waveform_bins,
        } => {
            let project = core.validate_revision(&project_id, expected_revision)?;
            let project_dir = core.paths().project_dir(&project_id)?;
            let result = renderer.analyze_audio(
                &project,
                &project_dir,
                AudioAnalysisOptions {
                    start_ms,
                    end_ms,
                    waveform_bins,
                },
                |progress| {
                    let _ = sink.event(Event::<serde_json::Value>::Progress {
                        progress: progress.progress,
                    });
                },
            )?;
            sink.value(result)
        }
        Request::RenderPreview {
            project_id,
            expected_revision,
            time_ms,
        } => {
            let project = core.validate_revision(&project_id, expected_revision)?;
            let project_dir = core.paths().project_dir(&project_id)?;
            sink.value(renderer.render_preview(&project, &project_dir, time_ms)?)
        }
        Request::RenderPreviewRange {
            project_id,
            expected_revision,
            start_ms,
            end_ms,
            width,
            height,
            fps,
            include_audio,
        } => {
            let project = core.validate_revision(&project_id, expected_revision)?;
            let project_dir = core.paths().project_dir(&project_id)?;
            let result = renderer.render_preview_range(
                &project,
                &project_dir,
                PreviewRangeOptions {
                    start_ms,
                    end_ms,
                    width,
                    height,
                    fps,
                    include_audio,
                },
                |progress| {
                    let _ = sink.event(Event::<serde_json::Value>::Progress {
                        progress: progress.progress,
                    });
                },
            )?;
            sink.value(result)
        }
        Request::RenderReviewRange {
            project_id,
            expected_revision,
            start_ms,
            end_ms,
            resolution,
            fps,
            include_audio,
        } => {
            let project = core.validate_revision(&project_id, expected_revision)?;
            let project_dir = core.paths().project_dir(&project_id)?;
            let result = renderer.render_review_range(
                &project,
                &project_dir,
                PreviewReviewOptions {
                    start_ms,
                    end_ms,
                    resolution,
                    fps,
                    include_audio,
                },
                |progress| {
                    let _ = sink.event(Event::<serde_json::Value>::Progress {
                        progress: progress.progress,
                    });
                },
            )?;
            sink.value(result)
        }
        Request::ExportVideo {
            project_id,
            expected_revision,
            relative_path,
            width,
            height,
            overwrite,
        } => {
            let project = core.validate_revision(&project_id, expected_revision)?;
            let project_dir = core.paths().project_dir(&project_id)?;
            let output = core.paths().export_path(&relative_path)?;
            let result = renderer.export_video(
                &project,
                &project_dir,
                ExportOptions {
                    output: &output,
                    width,
                    height,
                    overwrite,
                },
                |progress| {
                    let _ = sink.event(Event::<serde_json::Value>::Progress {
                        progress: progress.progress,
                    });
                },
            )?;
            let relative = output
                .strip_prefix(core.paths().exports_root())
                .unwrap_or(Path::new("export.mp4"))
                .to_string_lossy()
                .replace('\\', "/");
            sink.value(opencut_editor_core::RenderArtifact {
                relative_path: relative,
                ..result
            })
        }
    }
}

/// Transport probe of actual generated repair audio, mirroring block commit.
fn probe_repair_media(
    renderer: &Renderer,
    path: &std::path::Path,
    replacement: &mut opencut_editor_core::NarrationGeneratedBlock,
) -> Result<(), CoreError> {
    let probe = renderer.probe(path)?;
    if !probe.has_audio || probe.duration_ms != Some(replacement.duration_ms) {
        return Err(CoreError::new(
            opencut_editor_core::ErrorCode::ValidationFailed,
            "narration duration/audio must match actual probed generated media",
        ));
    }
    replacement.path = path.to_path_buf();
    replacement.probe = MediaProbeFacts {
        duration_ms: probe.duration_ms,
        has_audio: probe.has_audio,
        has_video: probe.has_video,
        format_name: probe.format_name,
        video_codec: probe.video_codec,
        video_width: probe.video_width,
        video_height: probe.video_height,
        audio_codec: probe.audio_codec,
        audio_channels: probe.audio_channels,
        audio_sample_rate_hz: probe.audio_sample_rate_hz,
    };
    Ok(())
}

fn configured_services() -> Result<(EditorCore, Renderer), CoreError> {
    let projects = required_path("OPENCUT_PROJECTS_DIR")?;
    let exports = required_path("OPENCUT_EXPORTS_DIR")?;
    let media = env::var_os("OPENCUT_ALLOWED_MEDIA_DIRS").ok_or_else(|| {
        CoreError::new(
            opencut_editor_core::ErrorCode::InvalidArgument,
            "OPENCUT_ALLOWED_MEDIA_DIRS is required",
        )
    })?;
    let media = env::split_paths(&media).collect::<Vec<_>>();
    let mut policy = PathPolicy::new(projects, &media, exports)?;
    if let Some(generated) = env::var_os("OPENCUT_GENERATED_MEDIA_DIRS") {
        policy = policy.with_generated_media_roots(env::split_paths(&generated))?;
    }
    if let Some(generated) = env::var_os("OPENCUT_TTS_WORK_DIR") {
        policy = policy.with_generated_media_root(PathBuf::from(generated))?;
    }
    let ffmpeg = env::var_os("OPENCUT_FFMPEG_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let ffprobe = env::var_os("OPENCUT_FFPROBE_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("ffprobe"));
    let font = env::var_os("OPENCUT_DEFAULT_FONT_PATH")
        .map(PathBuf::from)
        .or_else(discover_default_font);
    let font_roots = env::var_os("OPENCUT_ALLOWED_FONT_DIRS")
        .map(|value| env::split_paths(&value).collect::<Vec<_>>())
        .unwrap_or_default();
    Ok((
        EditorCore::new(policy).with_font_config(opencut_editor_core::FontConfig {
            roots: font_roots.clone(),
            default_path: env::var_os("OPENCUT_DEFAULT_FONT_PATH").map(PathBuf::from),
        }),
        Renderer::new(ffmpeg, ffprobe, font).with_font_roots(font_roots),
    ))
}

fn discover_default_font() -> Option<PathBuf> {
    [
        PathBuf::from(r"C:\Windows\Fonts\arial.ttf"),
        PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf"),
        PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
        PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf"),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

fn required_path(name: &str) -> Result<PathBuf, CoreError> {
    env::var_os(name).map(PathBuf::from).ok_or_else(|| {
        CoreError::new(
            opencut_editor_core::ErrorCode::InvalidArgument,
            format!("{name} is required"),
        )
    })
}

fn editor_capabilities() -> Vec<&'static str> {
    vec![
        "marker_relative_timing",
        "projects",
        "assets",
        "timeline",
        "text",
        "text_styling",
        "solid_color",
        "rectangle",
        "keyframes",
        "typed_animation_channels_v1",
        "animation_presets_v1",
        "initial_motion_preset_pack_v1",
        "deterministic_animation_curves_v1",
        "animation_loops_v1",
        "inherited_animation_timing_v1",
        "extended_visual_animation_v1",
        "mask_models_v1",
        "mask_animation_v1",
        "matte_models_v1",
        "motion_blur_sampling_v1",
        "transitions",
        "audio",
        "audio_roles",
        "audio_ducking",
        "undo_redo",
        "stacking",
        "group_parenting",
        "group_ungroup",
        "component_definitions",
        "component_instance_evaluation",
        "typed_template_slots",
        "component_lifecycle",
        "shape_items",
        "svg_items",
        "grid_items",
        "repeater_items",
        "rich_text_documents",
        "text_font_size_update_v1",
        "content_addressed_text_layout_v2",
        "styled_text_layers_v1",
        "advanced_text_layout_v1",
        "blend_models_v1",
        "parameterized_effect_models_v1",
        "group_compositing_models_v1",
        "speech_alignment_validation_v1",
        "speech_alignment_markers_v1",
        "project_audio_buses_v1",
        "semantic_sound_event_definitions_v1",
        "timeline_audio_events_v1",
        "solid_graphic_color_slots_v1",
    ]
}

fn present_speech_alignment<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<opencut_editor_core::SpeechAlignment>, D::Error> {
    opencut_editor_core::SpeechAlignment::deserialize(deserializer).map(Some)
}

fn render_capabilities() -> Vec<&'static str> {
    vec![
        "preview",
        "preview_range",
        "preview_review_presets_v1",
        "mp4_export",
        "evaluated_scene_rendering",
        "linear_light_compositing_v1",
        "mask_rendering_v1",
        "track_mattes_v1",
        "shape_rendering",
        "svg_rendering",
        "grid_rendering",
        "repeater_rendering",
        "transform2d",
        "blend_modes_v1",
        "parameterized_effects_v1",
        "group_compositing_v1",
    ]
}

fn negotiate_protocol_version(requested: Option<u32>) -> Result<u32, CoreError> {
    let requested = requested.unwrap_or(HEADLESS_PROTOCOL_VERSION);
    if requested == HEADLESS_PROTOCOL_VERSION {
        Ok(requested)
    } else {
        Err(CoreError::new(
            opencut_editor_core::ErrorCode::InvalidArgument,
            format!(
                "unsupported headless protocol version {requested}; supported version is {HEADLESS_PROTOCOL_VERSION}"
            ),
        ))
    }
}

fn status(renderer: &Renderer) -> Status {
    let rendering = match renderer.readiness() {
        Ok(()) => SubsystemStatus {
            ready: true,
            capabilities: {
                let mut capabilities = render_capabilities();
                if renderer.audio_bus_dsp_readiness().is_ok() {
                    capabilities.push("audio_bus_dsp_v1");
                }
                if renderer.audio_bus_ducking_readiness().is_ok() {
                    capabilities.push("audio_bus_ducking_v1");
                }
                if renderer.audio_analysis_readiness().is_ok() {
                    capabilities.push("audio_analysis_v1");
                }
                if renderer.master_normalization_readiness().is_ok() {
                    capabilities.push("audio_master_normalization_v1");
                }
                capabilities
            },
            error: None,
        },
        Err(error) => SubsystemStatus {
            ready: false,
            capabilities: vec![],
            error: Some(error.into()),
        },
    };
    let mut capabilities = editor_capabilities();
    capabilities.extend(rendering.capabilities.iter().copied());
    Status {
        project_schema_version: opencut_editor_core::PROJECT_SCHEMA_VERSION,
        text_layout_version: 2,
        ready: true,
        version: env!("CARGO_PKG_VERSION"),
        protocol_version: HEADLESS_PROTOCOL_VERSION,
        capabilities,
        subsystems: HeadlessSubsystems {
            editor: SubsystemStatus {
                ready: true,
                capabilities: editor_capabilities(),
                error: None,
            },
            rendering,
        },
    }
}

fn parse_request(input: &str) -> Result<Request, CoreError> {
    serde_json::from_str(input).map_err(|error| {
        let message = format!("invalid headless request: {error}");
        let classified = CoreError::from(error);
        if classified.code == opencut_editor_core::ErrorCode::InvalidArgument {
            classified
        } else {
            CoreError::new(opencut_editor_core::ErrorCode::InvalidArgument, message)
        }
    })
}

fn emit(event: impl Serialize) -> Result<(), CoreError> {
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, &event)?;
    stdout.write_all(b"\n").map_err(|error| {
        CoreError::new(
            opencut_editor_core::ErrorCode::InternalError,
            error.to_string(),
        )
    })?;
    stdout.flush().map_err(|error| {
        CoreError::new(
            opencut_editor_core::ErrorCode::InternalError,
            error.to_string(),
        )
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn canonical_channel_pack_requests_use_actual_closed_native_variants() {
        let contract: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/channel-style-packs-v1.json"
        ))
        .unwrap();
        for request in contract["requests"].as_array().unwrap() {
            serde_json::from_value::<super::Request>(request.clone()).unwrap();
            let mut extra = request.clone();
            extra["script"] = "forbidden".into();
            assert!(serde_json::from_value::<super::Request>(extra).is_err());
        }
    }
    #[test]
    fn channel_pack_native_placement_fields_reject_unknown_special_keys() {
        let contract: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/channel-style-packs-v1.json"
        ))
        .unwrap();
        let request = contract["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|value| value["operation"] == "channel_pack_apply")
            .unwrap();
        for key in ["__proto__", "constructor", "toString"] {
            for field in ["transform", "parent", "transform2d", "anchor", "position"] {
                let mut value = request.clone();
                let placement = &mut value["application"]["placements"][0];
                placement["parent"] = serde_json::json!({"scope":"project", "id":"parent_item"});
                placement["transform2d"] = serde_json::json!({"anchor":{"x":0.0,"y":0.0},"opacity":1.0,"position":{"unit":"pixels","x":0.0,"y":0.0},"rotationDeg":0.0,"scaleX":1.0,"scaleY":1.0,"skewXDeg":0.0,"skewYDeg":0.0});
                serde_json::from_value::<super::Request>(value.clone()).unwrap();
                let selected = if field == "anchor" || field == "position" {
                    &mut value["application"]["placements"][0]["transform2d"][field]
                } else {
                    &mut value["application"]["placements"][0][field]
                };
                selected[key] = true.into();
                assert!(
                    serde_json::from_value::<super::Request>(value).is_err(),
                    "{field}/{key}"
                );
            }
        }
    }
    use super::*;
    use serde::de::DeserializeOwned;
    use strum::VariantNames;

    #[test]
    fn canonical_final_spawn_diagnostics_use_the_actual_typed_error_serializer() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/ffmpeg-spawn-diagnostics-v1.json"
        ))
        .unwrap();
        let platform =
            serde_json::to_value(opencut_editor_core::FfmpegSpawnPlatform::current()).unwrap();
        let error = CoreError::ffmpeg_spawn_failure(std::io::Error::from_raw_os_error(2));
        let actual = serde_json::to_value(Event::<serde_json::Value>::Error {
            error: error.into(),
        })
        .unwrap();
        let mut expected = fixture["headlessErrorExample"].clone();
        expected["error"]["ffmpegSpawn"]["platform"] = platform;
        assert_eq!(actual, expected);
        let old = serde_json::to_value(ErrorBody::from(CoreError::render_failure(
            "render",
            Some(7),
            None,
        )))
        .unwrap();
        assert!(old.get("ffmpegSpawn").is_none());
        assert_eq!(old["ffmpegExitCode"], 7);
    }

    const UNKNOWN_OPERATION_PROBE: &str = "__opencut_unknown_contract_operation__";

    #[test]
    fn review_request_contract_defaults_and_strict_resolution() {
        let contract: serde_json::Value =
            serde_json::from_str(include_str!("../../../contracts/headless-protocol-v1.json"))
                .unwrap();
        let request: Request =
            serde_json::from_value(contract["requests"]["reviewRangeDefaults"].clone()).unwrap();
        assert!(matches!(
            request,
            Request::RenderReviewRange {
                resolution: PreviewResolution::Preset(opencut_editor_core::PreviewPreset::Project),
                fps: None,
                include_audio: None,
                ..
            }
        ));
        let request: Request =
            serde_json::from_value(contract["requests"]["reviewRangeSilentCustom"].clone())
                .unwrap();
        assert!(matches!(
            request,
            Request::RenderReviewRange {
                resolution: PreviewResolution::Custom(_),
                fps: Some(10),
                include_audio: Some(false),
                ..
            }
        ));
        let selections: serde_json::Value =
            serde_json::from_str(include_str!("../../../contracts/preview-review-v1.json"))
                .unwrap();
        for value in selections["validResolutions"].as_array().unwrap() {
            let mut request = contract["requests"]["reviewRangeDefaults"].clone();
            request["resolution"] = value.clone();
            assert!(serde_json::from_value::<Request>(request).is_ok());
        }
        for value in selections["invalidResolutions"].as_array().unwrap() {
            let mut request = contract["requests"]["reviewRangeDefaults"].clone();
            request["resolution"] = value.clone();
            assert_eq!(
                parse_request(&request.to_string()).unwrap_err().code,
                opencut_editor_core::ErrorCode::InvalidArgument
            );
        }
    }

    fn serde_accepts_operation<RequestType: DeserializeOwned>(operation: &str) -> bool {
        match serde_json::from_value::<RequestType>(serde_json::json!({ "operation": operation })) {
            Ok(_) => true,
            Err(error) => !error.to_string().starts_with("unknown variant "),
        }
    }

    #[derive(Deserialize, strum::VariantNames)]
    #[serde(tag = "operation", rename_all = "snake_case")]
    #[strum(serialize_all = "snake_case")]
    enum RenamedRequestProbe {
        #[serde(rename = "serde_wire_name")]
        DerivedName {},
    }

    #[test]
    fn layout_request_errors_expose_core_classification_without_private_markers() {
        for layout in [
            serde_json::json!(null),
            serde_json::json!({"bounds":{"widthPx":null}}),
            serde_json::json!({"fit":"auto"}),
        ] {
            let request = serde_json::json!({"operation":"edit","projectId":"p","expectedRevision":0,"edit":{"operation":"update_item","itemId":"t","style":{"layout":layout}}});
            let error = parse_request(&request.to_string()).unwrap_err();
            assert_eq!(error.code, opencut_editor_core::ErrorCode::InvalidArgument);
            assert!(!error.retryable);
            assert!(!error.message.contains("OPENCUT_LAYOUT_DECODE"));
            assert!(error.message.starts_with("invalid text layout:"));
        }
        let error = parse_request(r#"{"operation":"OPENCUT_LAYOUT_DECODE:user"}"#).unwrap_err();
        assert!(error.message.starts_with("invalid headless request:"));
    }

    #[test]
    fn capability_sets_match_the_canonical_headless_contract() {
        let contract: serde_json::Value =
            serde_json::from_str(include_str!("../../../contracts/headless-protocol-v1.json"))
                .unwrap();
        assert_eq!(
            serde_json::to_value(editor_capabilities()).unwrap(),
            contract["status"]["editorCapabilities"]
        );
        assert_eq!(
            serde_json::to_value({
                let mut capabilities = render_capabilities();
                capabilities.push("audio_bus_dsp_v1");
                capabilities.push("audio_bus_ducking_v1");
                capabilities.push("audio_analysis_v1");
                capabilities.push("audio_master_normalization_v1");
                capabilities
            })
            .unwrap(),
            contract["status"]["renderingCapabilities"]
        );
        assert_eq!(
            HEADLESS_PROTOCOL_VERSION,
            contract["version"].as_u64().unwrap() as u32
        );
        let mut request_variants = Request::VARIANTS.to_vec();
        request_variants.sort_unstable();
        assert_eq!(serde_json::json!(request_variants), contract["operations"]);
        assert!(!serde_accepts_operation::<Request>(UNKNOWN_OPERATION_PROBE));
        for operation in Request::VARIANTS {
            assert!(
                serde_accepts_operation::<Request>(operation),
                "derived operation {operation:?} is not accepted by the Request deserializer"
            );
        }
    }

    #[test]
    fn serde_operation_probe_detects_renamed_variant_drift() {
        assert_eq!(RenamedRequestProbe::VARIANTS, ["derived_name"]);
        assert!(!serde_accepts_operation::<RenamedRequestProbe>(
            UNKNOWN_OPERATION_PROBE
        ));
        assert!(!serde_accepts_operation::<RenamedRequestProbe>(
            RenamedRequestProbe::VARIANTS[0]
        ));
        assert!(serde_accepts_operation::<RenamedRequestProbe>(
            "serde_wire_name"
        ));
    }

    #[test]
    fn generated_asset_command_deserializes_provider_neutral_provenance() {
        let request: Request = serde_json::from_value(serde_json::json!({
            "operation": "commit_generated_asset",
            "projectId": "project",
            "expectedRevision": 3,
            "path": "generated.wav",
            "trackId": "audio",
            "startMs": 250,
            "displayName": "speech.wav",
            "origin": {
                "type": "speech_synthesis",
                "generation": {
                    "request": {
                        "text": "Hello",
                        "language": "en-US",
                        "voiceId": "voice",
                        "speed": 1.0
                    },
                    "providerId": "provider",
                    "modelId": "model",
                    "modelVersion": null,
                    "sampleRateHz": 24_000,
                    "generatedAtMs": 1
                }
            }
        }))
        .unwrap();

        match request {
            Request::CommitGeneratedAsset {
                project_id,
                expected_revision,
                origin: GeneratedAssetOrigin::SpeechSynthesis(generation),
                ..
            } => {
                assert_eq!(project_id, "project");
                assert_eq!(expected_revision, 3);
                assert_eq!(generation.provider_id, "provider");
                assert_eq!(generation.request.voice_id.0, "voice");
                assert_eq!(generation.sample_rate_hz, 24_000);
            }
            _ => panic!("unexpected request variant"),
        }
    }
    #[test]
    fn canonical_native_preparation_progress_preserves_numeric_event_shape() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/render-preparation-progress-v1.json"
        ))
        .unwrap();
        for value in fixture["sampledProgress"].as_array().unwrap() {
            let actual = serde_json::to_value(Event::<()>::Progress {
                progress: value.as_f64().unwrap(),
            })
            .unwrap();
            assert_eq!(
                actual,
                serde_json::json!({"type":"progress","progress":value.as_f64().unwrap()})
            );
        }
    }
    #[test]
    fn artwork_operations_consume_the_canonical_manifest_without_parallel_policy() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/artwork-preparation-v1.json"
        ))
        .unwrap();
        let prepare = serde_json::json!({"operation":"prepare_artwork","projectId":fixture["manifest"]["projectId"],"expectedRevision":2,"sourceAssetId":fixture["manifest"]["sourceAssetId"],"parameters":fixture["parameters"]});
        let request: Request = serde_json::from_value(prepare.clone()).unwrap();
        assert!(matches!(
            request,
            Request::PrepareArtwork {
                expected_revision: 2,
                ..
            }
        ));
        let commit =
            serde_json::json!({"operation":"commit_artwork","manifest":fixture["manifest"]});
        let request: Request = serde_json::from_value(commit.clone()).unwrap();
        match request {
            Request::CommitArtwork { manifest } => {
                assert_eq!(serde_json::to_value(manifest).unwrap(), fixture["manifest"])
            }
            _ => panic!("unexpected artwork request"),
        }
        let mut extra = prepare;
        extra["unsafePath"] = serde_json::json!("/tmp/foreign.png");
        assert!(serde_json::from_value::<Request>(extra).is_err());
        let mut extra = commit;
        extra["manifest"]["overwrite"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Request>(extra).is_err());
    }
}
