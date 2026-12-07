mod artwork;
mod channel_style_packs;
mod narration_blocks;
mod narration_profiles;
mod narration_repair;
pub use channel_style_packs::{
    ChannelAppliedCaptionRole, ChannelAppliedComponent, ChannelCaptureResult,
    ChannelPackApplyResult, ChannelPackList,
};
pub use narration_blocks::CommitNarrationBlocksResult;
pub use narration_repair::{
    CommitNarrationRepairResult, DEFAULT_NARRATION_REPAIR_CONTEXT_MS,
    MAX_NARRATION_REPAIR_CONTEXT_MS, NarrationRepairCandidate, narration_repair_review_range,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Asset, AudioSettings, AudioTrackRole, BatchEditOperation, CaptionItem, CaptionSource,
    CaptionStyle, CaptionWord, ContentHash, CoreError, EditOperation, ErrorCode,
    GeneratedAssetOrigin, History, MediaItem, MediaProbeFacts, MediaType, PROJECT_SCHEMA_VERSION,
    PathPolicy, Project, ProjectSettings, ProjectState, TimelineItem, Track, TrackType,
    assets::{
        ASSET_GC_FAILED, DraftAssetOperations, blocking_asset_reference, garbage_collect,
        generated_display_name, migrate_project_assets, missing_draft_asset_reference,
        store_content_addressed, validate_draft_asset_references,
        validate_retained_project_references,
    },
    drafts::{
        DRAFT_VERSION, EditDraft, count_drafts, draft_dir, draft_path, read_all_drafts, read_draft,
        remove_draft,
    },
    migrations::migrate_project_documents,
    persistence::{
        FileSystemStorage, PERSISTENCE_RECOVERY_PENDING, PersistenceFaults, Storage,
        TRANSACTION_FILE, history_path, list_project_directories, persist_transaction,
        project_path, read_json, recover_transaction, transaction_path, write_json_atomic,
    },
    timeline::{
        apply_operation, bump_revision, check_revision, is_single_id_creator,
        normalize_stack_order, now_ms, push_undo, resolve_operation_aliases, validate_alias,
        validate_operations_against,
    },
    validation::{
        validate_color, validate_draft_label, validate_duration, validate_project_settings,
        validate_project_visual_properties, validate_text, validate_track_media,
    },
};

#[cfg(test)]
use crate::persistence::{
    DRAFT_CLEANUP_FAILED, PersistencePhase, ProjectTransaction, StorageEntryKind,
    TRANSACTION_VERSION,
};

enum MaskDraftRequest {
    Rebase,
    Preview,
    Commit,
}
enum MaskDraftResult {
    Draft(EditDraft),
    State(ProjectState),
    Write(WriteResult),
}

const DRAFT_LIMIT: usize = 100;
const EDIT_LIMIT: usize = 100;
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteResult {
    pub project_id: String,
    pub revision: u64,
    pub changed_ids: Vec<String>,
    pub summary: String,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub settings: ProjectSettings,
    pub duration_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TranscriptionSegment {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub confidence: Option<f64>,
    #[serde(default)]
    pub words: Vec<CaptionWord>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommitTranscriptionRequest {
    pub project_id: String,
    pub expected_revision: u64,
    pub asset_id: String,
    pub caption_track_id: Option<String>,
    pub provider_id: String,
    pub model_id: String,
    pub model_version: Option<String>,
    pub language: String,
    pub generated_at_ms: u64,
    pub segments: Vec<TranscriptionSegment>,
    pub style: CaptionStyle,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedAssetInput {
    pub project_id: String,
    pub revision: u64,
    pub asset_id: String,
    pub path: PathBuf,
    pub content_hash: Option<ContentHash>,
    pub probe: Option<MediaProbeFacts>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommitGeneratedAssetRequest {
    #[serde(default)]
    pub marker_policy: crate::SpeechMarkerPolicy,
    pub project_id: String,
    pub expected_revision: u64,
    pub path: PathBuf,
    pub track_id: String,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub display_name: String,
    pub origin: GeneratedAssetOrigin,
    #[serde(default)]
    pub probe: MediaProbeFacts,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommitGeneratedAssetResult {
    pub project_id: String,
    pub revision: u64,
    pub asset_id: String,
    pub item_id: String,
    pub summary: String,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplaceGeneratedAssetRequest {
    pub project_id: String,
    pub expected_revision: u64,
    pub path: PathBuf,
    pub item_id: String,
    pub duration_ms: u64,
    pub origin: GeneratedAssetOrigin,
    #[serde(default)]
    pub probe: MediaProbeFacts,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplaceGeneratedAssetResult {
    pub project_id: String,
    pub revision: u64,
    pub asset_id: String,
    pub item_id: String,
    pub replaced_asset_id: String,
    pub summary: String,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct EditorCore {
    font_config: crate::FontConfig,
    paths: PathPolicy,
    storage: Arc<dyn Storage>,
    persistence_faults: PersistenceFaults,
}

impl EditorCore {
    pub fn new(paths: PathPolicy) -> Self {
        Self {
            font_config: crate::FontConfig::default(),
            paths,
            storage: Arc::new(FileSystemStorage),
            persistence_faults: PersistenceFaults::default(),
        }
    }

    #[cfg(test)]
    fn with_storage(paths: PathPolicy, storage: Arc<dyn Storage>) -> Self {
        Self {
            font_config: crate::FontConfig::default(),
            paths,
            storage,
            persistence_faults: PersistenceFaults::default(),
        }
    }

    pub fn paths(&self) -> &PathPolicy {
        &self.paths
    }

    pub fn with_font_config(mut self, config: crate::FontConfig) -> Self {
        self.font_config = config;
        self
    }

    fn prepare_font_edit(&self, dir: &Path, project: &mut Project) -> Result<(), CoreError> {
        let mut staged = crate::assets::fonts::FontBytes::new();
        crate::assets::fonts::prepare_fonts(
            self.storage.as_ref(),
            dir,
            project,
            &self.font_config,
            &mut staged,
        )?;
        crate::evaluated_scene::preflight_inherited_project(project)?;
        crate::evaluated_scene::preflight_extended_fonts(project, &staged)?;
        crate::assets::fonts::publish_fonts(self.storage.as_ref(), dir, &staged)
    }

    pub fn create_project(
        &self,
        name: &str,
        settings: ProjectSettings,
    ) -> Result<WriteResult, CoreError> {
        validate_project_settings(&settings)?;
        if name.trim().is_empty() {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "project name cannot be empty",
            ));
        }
        let id = Uuid::new_v4().to_string();
        let project_dir = self.paths.project_dir(&id)?;
        self.storage
            .create_dir_all(&project_dir.join("assets"))
            .map_err(|error| CoreError::io("cannot create project assets", error))?;
        self.storage
            .create_dir_all(&project_dir.join("previews"))
            .map_err(|error| CoreError::io("cannot create project previews", error))?;
        let now = now_ms()?;
        let project = Project {
            narration_manifests: Vec::new(),
            master_normalization: None,
            sound_definitions: Vec::new(),
            audio_buses: crate::default_audio_buses(),
            markers: Vec::new(),
            fonts: Default::default(),
            components: vec![],
            schema_version: PROJECT_SCHEMA_VERSION,
            id: id.clone(),
            revision: 0,
            name: name.trim().to_owned(),
            created_at_ms: now,
            updated_at_ms: now,
            settings,
            assets: vec![],
            tracks: vec![
                Track {
                    audio_bus_id: None,
                    id: Uuid::new_v4().to_string(),
                    name: "Video".into(),
                    track_type: TrackType::Video,
                    locked: false,
                    hidden: false,
                    muted: false,
                    audio_role: AudioTrackRole::Unassigned,
                    ducking: None,
                    items: vec![],
                },
                Track {
                    audio_bus_id: None,
                    id: Uuid::new_v4().to_string(),
                    name: "Overlay".into(),
                    track_type: TrackType::Overlay,
                    locked: false,
                    hidden: false,
                    muted: false,
                    audio_role: AudioTrackRole::Unassigned,
                    ducking: None,
                    items: vec![],
                },
                Track {
                    audio_bus_id: None,
                    id: Uuid::new_v4().to_string(),
                    name: "Audio".into(),
                    track_type: TrackType::Audio,
                    locked: false,
                    hidden: false,
                    muted: false,
                    audio_role: AudioTrackRole::Unassigned,
                    ducking: None,
                    items: vec![],
                },
                Track {
                    audio_bus_id: None,
                    id: Uuid::new_v4().to_string(),
                    name: "Captions".into(),
                    track_type: TrackType::Caption,
                    locked: false,
                    hidden: false,
                    muted: false,
                    audio_role: AudioTrackRole::Unassigned,
                    ducking: None,
                    items: vec![],
                },
            ],
        };
        let _lock = self.storage.lock_exclusive(&project_dir)?;
        let warnings = persist(
            self.storage.as_ref(),
            &self.persistence_faults,
            &project_dir,
            &project,
            &History::default(),
        )?;
        Ok(WriteResult {
            project_id: id.clone(),
            revision: 0,
            changed_ids: vec![id],
            summary: "Created project".into(),
            warnings,
            aliases: BTreeMap::new(),
        })
    }

    pub fn get_project(&self, project_id: &str) -> Result<Project, CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let (project, history) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            None,
        )?;
        let _ = collect_asset_garbage(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
        );
        Ok(project)
    }

    pub fn list_projects(&self) -> Result<Vec<ProjectSummary>, CoreError> {
        let mut summaries = Vec::new();
        let entries = list_project_directories(self.storage.as_ref(), self.paths.projects_root())?;
        for path in entries {
            let Some(id) = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
            else {
                continue;
            };
            if !self
                .storage
                .storage_path_is_file(&path.join("project.json"))
                && !self
                    .storage
                    .storage_path_is_file(&path.join(TRANSACTION_FILE))
            {
                continue;
            }
            let project = self.get_project(&id)?;
            summaries.push(ProjectSummary {
                id: project.id.clone(),
                name: project.name.clone(),
                revision: project.revision,
                settings: project.settings.clone(),
                duration_ms: project.duration_ms(),
                updated_at_ms: project.updated_at_ms,
            });
        }
        summaries.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(summaries)
    }

    pub fn get_state(
        &self,
        project_id: &str,
        range: Option<(u64, u64)>,
    ) -> Result<ProjectState, CoreError> {
        let mut project = self.get_project(project_id)?;
        let duration_ms = project.duration_ms();
        if let Some((start_ms, end_ms)) = range {
            if start_ms >= end_ms {
                return Err(CoreError::new(
                    ErrorCode::ValidationFailed,
                    "time range must satisfy startMs < endMs",
                ));
            }
            for track in &mut project.tracks {
                track.items.retain(|item| item.overlaps(start_ms, end_ms));
            }
        }
        Ok(ProjectState {
            project,
            duration_ms,
        })
    }

    pub fn import_asset(
        &self,
        project_id: &str,
        expected_revision: u64,
        requested_path: impl AsRef<Path>,
        media_type: MediaType,
        probe: MediaProbeFacts,
    ) -> Result<WriteResult, CoreError> {
        let source = self.paths.import_path(requested_path)?;
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let (mut project, mut history) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            Some(expected_revision),
        )?;
        let asset_id = Uuid::new_v4().to_string();
        let stored = store_content_addressed(self.storage.as_ref(), &dir, &source)?;
        push_undo(&mut history, &project);
        project.assets.push(Asset {
            artwork_derivation: None,
            id: asset_id.clone(),
            media_type,
            file_name: source
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("media")
                .to_owned(),
            project_relative_path: stored.relative_path,
            duration_ms: probe.duration_ms,
            has_audio: probe.has_audio,
            origin: None,
            content_hash: Some(stored.content_hash),
            size_bytes: Some(stored.size_bytes),
            probe: Some(probe),
        });
        bump_revision(&mut project)?;
        let warnings = persist(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
        )?;
        let mut result = write_result(&project, vec![asset_id], "Imported asset");
        result.warnings = finish_persistence(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
            warnings,
        );
        Ok(result)
    }

    pub fn commit_generated_asset(
        &self,
        mut request: CommitGeneratedAssetRequest,
    ) -> Result<CommitGeneratedAssetResult, CoreError> {
        validate_duration(request.duration_ms)?;
        request
            .origin
            .validate_for_duration(Some(request.duration_ms))?;
        request.probe.duration_ms = Some(request.duration_ms);
        request.probe.has_audio = true;
        let source = self.paths.generated_media_path(&request.path)?;
        let dir = self.existing_project_dir(&request.project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let mut rollback = crate::assets::UncommittedResources::default();
        let result = (|| {
            let PreparedProject {
                mut project,
                mut history,
                mut fonts,
                draft_updates,
                changed,
            } = prepare_project_data(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &self.font_config,
                Some(request.expected_revision),
                Some(&mut rollback),
            )?;
            let track_index = project
                .tracks
                .iter()
                .position(|track| track.id == request.track_id)
                .ok_or_else(|| {
                    CoreError::new(ErrorCode::ValidationFailed, "track was not found")
                })?;
            validate_track_media(project.tracks[track_index].track_type, MediaType::Audio)?;

            let previous = project.clone();
            let asset_id = Uuid::new_v4().to_string();
            let item_id = Uuid::new_v4().to_string();
            let stored = crate::assets::store_generated_content_tracked(
                self.storage.as_ref(),
                &dir,
                &source,
                &mut rollback,
            )?;
            let display_name = generated_display_name(&request.origin);

            project.assets.push(Asset {
                artwork_derivation: None,
                id: asset_id.clone(),
                media_type: MediaType::Audio,
                file_name: display_name,
                project_relative_path: stored.relative_path,
                duration_ms: Some(request.duration_ms),
                has_audio: true,
                origin: Some(request.origin),
                content_hash: Some(stored.content_hash),
                size_bytes: Some(stored.size_bytes),
                probe: Some(request.probe),
            });
            project.tracks[track_index]
                .items
                .push(TimelineItem::Media(MediaItem {
                    audio_event: None,
                    id: item_id.clone(),
                    asset_id: asset_id.clone(),
                    start_ms: request.start_ms,
                    duration_ms: request.duration_ms,
                    source_in_ms: 0,
                    visual_properties: crate::VisualProperties::default(),
                    audio: AudioSettings::default(),
                    keyframes: vec![],
                }));
            apply_operation(
                &mut project,
                EditOperation::SpeechMarkersGenerate {
                    scope: "root".into(),
                    asset_id: asset_id.clone(),
                    start_ms: request.start_ms,
                    marker_policy: request.marker_policy,
                    alignment: None,
                },
            )?;
            normalize_stack_order(&mut project)?;
            crate::assets::fonts::prepare_fonts(
                self.storage.as_ref(),
                &dir,
                &mut project,
                &self.font_config,
                &mut fonts,
            )?;
            crate::validation::narration_blocks::validate_project(&project)?;
            crate::evaluated_scene::preflight_inherited_project(&project)?;
            crate::evaluated_scene::preflight_extended_fonts(&project, &fonts)?;
            push_undo(&mut history, &previous);
            bump_revision(&mut project)?;
            if changed {
                self.persistence_faults
                    .checkpoint(crate::persistence::PersistencePhase::BeforeFontPublish)?;
            }
            crate::assets::fonts::publish_fonts_tracked(
                self.storage.as_ref(),
                &dir,
                &fonts,
                &mut rollback,
            )?;
            if changed {
                self.persistence_faults
                    .checkpoint(crate::persistence::PersistencePhase::AfterFontPublish)?;
            }
            let warnings = match crate::persistence::persist_transaction_with_drafts(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &project,
                &history,
                None,
                draft_updates,
            ) {
                Ok(warnings) => warnings,
                Err(_) if self.storage.storage_path_exists(&transaction_path(&dir)) => {
                    vec![PERSISTENCE_RECOVERY_PENDING.into()]
                }
                Err(error) => return Err(error),
            };
            let warnings = finish_persistence(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &project,
                &history,
                warnings,
            );
            Ok(CommitGeneratedAssetResult {
                project_id: project.id.clone(),
                revision: project.revision,
                asset_id,
                item_id,
                summary: "Generated and inserted speech".into(),
                warnings,
            })
        })();
        result.map_err(|mut error: CoreError| {
            if let Err(cleanup) = rollback.rollback(self.storage.as_ref()) {
                error
                    .message
                    .push_str(&format!("; resource rollback failed: {}", cleanup.message));
            }
            error
        })
    }

    pub fn delete_asset(
        &self,
        project_id: &str,
        expected_revision: u64,
        asset_id: &str,
    ) -> Result<WriteResult, CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let (mut project, mut history) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            Some(expected_revision),
        )?;
        let index = project
            .assets
            .iter()
            .position(|asset| asset.id == asset_id)
            .ok_or_else(|| CoreError::new(ErrorCode::AssetNotFound, "asset was not found"))?;
        let drafts = read_all_drafts(self.storage.as_ref(), &dir)?;
        let asset_drafts = draft_asset_operations(&drafts);
        validate_draft_asset_references(&project, &asset_drafts)?;
        if let Some(reference) = blocking_asset_reference(&project, &asset_drafts, asset_id) {
            return Err(CoreError::new(
                ErrorCode::AssetInUse,
                format!(
                    "asset is referenced by {} {}",
                    reference.kind.label(),
                    reference.owner_id
                ),
            ));
        }
        let previous = project.clone();
        project.assets.remove(index);
        self.prepare_font_edit(&dir, &mut project)?;
        push_undo(&mut history, &previous);
        bump_revision(&mut project)?;
        let warnings = persist(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
        )?;
        let mut result = write_result(&project, vec![asset_id.to_owned()], "Deleted asset");
        result.warnings = finish_persistence(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
            warnings,
        );
        Ok(result)
    }

    pub fn replace_generated_asset(
        &self,
        mut request: ReplaceGeneratedAssetRequest,
    ) -> Result<ReplaceGeneratedAssetResult, CoreError> {
        validate_duration(request.duration_ms)?;
        request
            .origin
            .validate_for_duration(Some(request.duration_ms))?;
        request.probe.duration_ms = Some(request.duration_ms);
        request.probe.has_audio = true;
        let source = self.paths.generated_media_path(&request.path)?;
        let dir = self.existing_project_dir(&request.project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let mut rollback = crate::assets::UncommittedResources::default();
        let result = (|| {
            let PreparedProject {
                mut project,
                mut history,
                mut fonts,
                draft_updates,
                changed,
            } = prepare_project_data(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &self.font_config,
                Some(request.expected_revision),
                Some(&mut rollback),
            )?;
            crate::validation::narration_blocks::validate_legacy_replacement(
                &project,
                &request.item_id,
            )?;
            let drafts = read_all_drafts(self.storage.as_ref(), &dir)?;
            let asset_drafts = draft_asset_operations(&drafts);
            validate_draft_asset_references(&project, &asset_drafts)?;
            let (track_index, item_index) = project
                .tracks
                .iter()
                .enumerate()
                .find_map(|(track_index, track)| {
                    track
                        .items
                        .iter()
                        .position(|item| item.id() == request.item_id)
                        .map(|item_index| (track_index, item_index))
                })
                .ok_or_else(|| CoreError::new(ErrorCode::ItemNotFound, "item was not found"))?;
            let replaced_asset_id = match &project.tracks[track_index].items[item_index] {
                TimelineItem::Media(item) => item.asset_id.clone(),
                _ => {
                    return Err(CoreError::new(
                        ErrorCode::ValidationFailed,
                        "speech regeneration requires a media item",
                    ));
                }
            };
            let replaced_asset = project
                .assets
                .iter()
                .find(|asset| asset.id == replaced_asset_id)
                .ok_or_else(|| CoreError::new(ErrorCode::AssetNotFound, "asset was not found"))?;
            if !matches!(
                replaced_asset.origin,
                Some(GeneratedAssetOrigin::SpeechSynthesis(_))
            ) {
                return Err(CoreError::new(
                    ErrorCode::ValidationFailed,
                    "item does not contain persisted speech intent",
                ));
            }

            let previous = project.clone();
            let asset_id = Uuid::new_v4().to_string();
            let stored = crate::assets::store_generated_content_tracked(
                self.storage.as_ref(),
                &dir,
                &source,
                &mut rollback,
            )?;
            project.assets.push(Asset {
                artwork_derivation: None,
                id: asset_id.clone(),
                media_type: MediaType::Audio,
                file_name: generated_display_name(&request.origin),
                project_relative_path: stored.relative_path,
                duration_ms: Some(request.duration_ms),
                has_audio: true,
                origin: Some(request.origin),
                content_hash: Some(stored.content_hash),
                size_bytes: Some(stored.size_bytes),
                probe: Some(request.probe),
            });
            let TimelineItem::Media(item) = &mut project.tracks[track_index].items[item_index]
            else {
                unreachable!("media item was checked above")
            };
            item.asset_id = asset_id.clone();
            item.duration_ms = request.duration_ms;
            if blocking_asset_reference(&project, &asset_drafts, &replaced_asset_id).is_none() {
                project.assets.retain(|asset| asset.id != replaced_asset_id);
            }
            crate::assets::fonts::prepare_fonts(
                self.storage.as_ref(),
                &dir,
                &mut project,
                &self.font_config,
                &mut fonts,
            )?;
            crate::validation::narration_blocks::validate_project(&project)?;
            crate::evaluated_scene::preflight_inherited_project(&project)?;
            crate::evaluated_scene::preflight_extended_fonts(&project, &fonts)?;
            push_undo(&mut history, &previous);
            bump_revision(&mut project)?;
            if changed {
                self.persistence_faults
                    .checkpoint(crate::persistence::PersistencePhase::BeforeFontPublish)?;
            }
            crate::assets::fonts::publish_fonts_tracked(
                self.storage.as_ref(),
                &dir,
                &fonts,
                &mut rollback,
            )?;
            if changed {
                self.persistence_faults
                    .checkpoint(crate::persistence::PersistencePhase::AfterFontPublish)?;
            }
            let warnings = match crate::persistence::persist_transaction_with_drafts(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &project,
                &history,
                None,
                draft_updates,
            ) {
                Ok(warnings) => warnings,
                Err(_) if self.storage.storage_path_exists(&transaction_path(&dir)) => {
                    vec![PERSISTENCE_RECOVERY_PENDING.into()]
                }
                Err(error) => return Err(error),
            };
            let warnings = finish_persistence(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &project,
                &history,
                warnings,
            );
            Ok(ReplaceGeneratedAssetResult {
                project_id: project.id,
                revision: project.revision,
                asset_id,
                item_id: request.item_id,
                replaced_asset_id,
                summary: "Regenerated speech in place".into(),
                warnings,
            })
        })();
        result.map_err(|mut error: CoreError| {
            if let Err(cleanup) = rollback.rollback(self.storage.as_ref()) {
                error
                    .message
                    .push_str(&format!("; resource rollback failed: {}", cleanup.message));
            }
            error
        })
    }

    pub fn edit(
        &self,
        project_id: &str,
        expected_revision: u64,
        operation: EditOperation,
    ) -> Result<WriteResult, CoreError> {
        if matches!(operation, EditOperation::ApplyAnimationPreset { .. })
            || requires_composition_staging(std::slice::from_ref(&operation))?
        {
            return self.edit_with_staged_migration(
                project_id,
                expected_revision,
                vec![BatchEditOperation {
                    edit: operation,
                    result_alias: None,
                }],
                false,
            );
        }
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        if existing_bounded_composition(self.storage.as_ref(), &dir) {
            drop(_lock);
            return self.edit_with_staged_migration(
                project_id,
                expected_revision,
                vec![BatchEditOperation {
                    edit: operation,
                    result_alias: None,
                }],
                false,
            );
        }

        let (mut project, mut history) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            Some(expected_revision),
        )?;
        let previous = project.clone();
        let (changed_ids, summary) = apply_operation(&mut project, operation)?;
        self.prepare_font_edit(&dir, &mut project)?;
        push_undo(&mut history, &previous);
        bump_revision(&mut project)?;
        let warnings = persist(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
        )?;
        let mut result = write_result(&project, changed_ids, summary);
        result.warnings = finish_persistence(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
            warnings,
        );
        Ok(result)
    }

    pub fn edit_batch<T: Into<BatchEditOperation>>(
        &self,
        project_id: &str,
        expected_revision: u64,
        operations: Vec<T>,
    ) -> Result<WriteResult, CoreError> {
        if operations.is_empty() || operations.len() > EDIT_LIMIT {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "edit batches must contain between 1 and 100 operations",
            ));
        }
        let operations: Vec<BatchEditOperation> = operations.into_iter().map(Into::into).collect();
        let has_masks = requires_composition_staging(
            &operations
                .iter()
                .map(|op| op.edit.clone())
                .collect::<Vec<_>>(),
        )?;
        if has_masks
            || operations
                .iter()
                .any(|op| matches!(op.edit, EditOperation::ApplyAnimationPreset { .. }))
        {
            return self.edit_with_staged_migration(
                project_id,
                expected_revision,
                operations,
                true,
            );
        }
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        if existing_bounded_composition(self.storage.as_ref(), &dir) {
            drop(_lock);
            return self.edit_with_staged_migration(
                project_id,
                expected_revision,
                operations,
                true,
            );
        }

        let (mut project, mut history) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            Some(expected_revision),
        )?;
        let previous = project.clone();
        let AppliedBatch {
            changed_ids,
            aliases,
            ..
        } = apply_edit_batch(&mut project, operations)?;
        self.prepare_font_edit(&dir, &mut project)?;
        push_undo(&mut history, &previous);
        bump_revision(&mut project)?;
        let warnings = persist(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
        )?;
        let mut result = write_result(&project, changed_ids, "Applied timeline edit batch");
        result.aliases = aliases;
        result.warnings = finish_persistence(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
            warnings,
        );
        Ok(result)
    }

    fn edit_with_staged_migration(
        &self,
        project_id: &str,
        expected_revision: u64,
        operations: Vec<BatchEditOperation>,
        is_batch: bool,
    ) -> Result<WriteResult, CoreError> {
        self.edit_with_staged_change(
            project_id,
            expected_revision,
            is_batch,
            |prepared, _dir, _rollback| {
                Ok((apply_edit_batch(&mut prepared.project, operations)?, ()))
            },
        )
        .map(|(result, ())| result)
    }

    fn edit_with_staged_change<R>(
        &self,
        project_id: &str,
        expected_revision: u64,
        is_batch: bool,
        apply: impl FnOnce(
            &mut PreparedProject,
            &Path,
            &mut crate::assets::UncommittedResources,
        ) -> Result<(AppliedBatch, R), CoreError>,
    ) -> Result<(WriteResult, R), CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let mut rollback = crate::assets::UncommittedResources::default();
        let edit = (|| {
            let mut prepared = prepare_project_data(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &self.font_config,
                Some(expected_revision),
                Some(&mut rollback),
            )?;
            let previous = prepared.project.clone();
            let (
                AppliedBatch {
                    changed_ids,
                    aliases,
                    summary,
                },
                extra,
            ) = apply(&mut prepared, &dir, &mut rollback)?;
            crate::assets::fonts::prepare_fonts(
                self.storage.as_ref(),
                &dir,
                &mut prepared.project,
                &self.font_config,
                &mut prepared.fonts,
            )?;
            crate::validation::narration_blocks::validate_project(&prepared.project)?;
            crate::evaluated_scene::preflight_inherited_project(&prepared.project)?;
            crate::evaluated_scene::preflight_extended_fonts(&prepared.project, &prepared.fonts)?;
            push_undo(&mut prepared.history, &previous);
            bump_revision(&mut prepared.project)?;
            if prepared.changed {
                self.persistence_faults
                    .checkpoint(crate::persistence::PersistencePhase::BeforeFontPublish)?;
            }
            crate::assets::fonts::publish_fonts_tracked(
                self.storage.as_ref(),
                &dir,
                &prepared.fonts,
                &mut rollback,
            )?;
            if prepared.changed {
                self.persistence_faults
                    .checkpoint(crate::persistence::PersistencePhase::AfterFontPublish)?;
            }
            let warnings = match crate::persistence::persist_transaction_with_drafts(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &prepared.project,
                &prepared.history,
                None,
                prepared.draft_updates,
            ) {
                Ok(warnings) => warnings,
                // A parent-sync error can follow journal rename. Recovery owns
                // the resources when this request's commit durability is uncertain.
                Err(_) if self.storage.storage_path_exists(&transaction_path(&dir)) => {
                    vec![PERSISTENCE_RECOVERY_PENDING.into()]
                }
                Err(error) => return Err(error),
            };
            let mut result = write_result(
                &prepared.project,
                changed_ids,
                if is_batch {
                    "Applied timeline edit batch"
                } else {
                    summary
                },
            );
            result.aliases = aliases;
            result.warnings = finish_persistence(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &prepared.project,
                &prepared.history,
                warnings,
            );
            Ok((result, extra))
        })();
        edit.map_err(|mut error: CoreError| {
            if let Err(cleanup) = rollback.rollback(self.storage.as_ref()) {
                error
                    .message
                    .push_str(&format!("; resource rollback failed: {}", cleanup.message));
            }
            error
        })
    }

    pub fn create_draft(
        &self,
        project_id: &str,
        expected_revision: u64,
        operations: Vec<EditOperation>,
        label: Option<String>,
    ) -> Result<EditDraft, CoreError> {
        crate::drafts::reject_preset_intents(&operations)?;
        validate_operations(&operations)?;
        validate_draft_label(label.as_deref())?;
        if requires_composition_staging(&operations)? {
            return self.write_mask_draft(project_id, None, expected_revision, operations, label);
        }
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        if existing_bounded_composition(self.storage.as_ref(), &dir) {
            drop(_lock);
            return self.write_mask_draft(project_id, None, expected_revision, operations, label);
        }

        let (project, _) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            Some(expected_revision),
        )?;
        validate_operations_against(&project, &operations)?;
        let drafts = draft_dir(&dir);
        self.storage
            .create_dir_all(&drafts)
            .map_err(|error| CoreError::io("cannot create draft directory", error))?;
        if count_drafts(self.storage.as_ref(), &drafts)? >= DRAFT_LIMIT {
            return Err(CoreError::new(
                ErrorCode::DraftLimitReached,
                "project has reached the retained draft limit",
            ));
        }
        let now = now_ms()?;
        let mut draft = EditDraft {
            audio_event_asset_ids: None,
            font_catalog: None,
            font_steps: None,
            version: DRAFT_VERSION,
            id: Uuid::new_v4().to_string(),
            project_id: project_id.into(),
            base_revision: expected_revision,
            label,
            operations,
            created_at_ms: now,
            updated_at_ms: now,
        };
        let mut staged = crate::assets::fonts::FontBytes::new();
        prepare_draft_fonts(
            self.storage.as_ref(),
            &dir,
            &project,
            &self.font_config,
            &mut draft,
            &mut staged,
            None,
        )?;
        crate::assets::fonts::publish_fonts(self.storage.as_ref(), &dir, &staged)?;
        write_json_atomic(self.storage.as_ref(), &draft_path(&dir, &draft.id)?, &draft)?;
        Ok(draft)
    }

    pub fn get_draft(&self, project_id: &str, draft_id: &str) -> Result<EditDraft, CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let (project, _) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            None,
        )?;
        let draft = read_draft(self.storage.as_ref(), &dir, draft_id)?;
        validate_single_draft_assets(&project, &draft)?;
        Ok(draft)
    }

    pub fn update_draft(
        &self,
        project_id: &str,
        draft_id: &str,
        expected_revision: u64,
        operations: Vec<EditOperation>,
        label: Option<String>,
    ) -> Result<EditDraft, CoreError> {
        crate::drafts::reject_preset_intents(&operations)?;
        validate_operations(&operations)?;
        validate_draft_label(label.as_deref())?;
        if requires_composition_staging(&operations)? {
            return self.write_mask_draft(
                project_id,
                Some(draft_id),
                expected_revision,
                operations,
                label,
            );
        }
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        if existing_bounded_composition(self.storage.as_ref(), &dir) {
            drop(_lock);
            return self.write_mask_draft(
                project_id,
                Some(draft_id),
                expected_revision,
                operations,
                label,
            );
        }

        if let Ok(existing) = read_draft(self.storage.as_ref(), &dir, draft_id)
            && requires_composition_staging(&existing.operations)?
        {
            drop(_lock);
            return self.write_mask_draft(
                project_id,
                Some(draft_id),
                expected_revision,
                operations,
                label,
            );
        }

        let (project, _) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            Some(expected_revision),
        )?;
        let mut draft = read_draft(self.storage.as_ref(), &dir, draft_id)?;
        if draft.base_revision != expected_revision {
            return Err(CoreError::new(
                ErrorCode::RevisionConflict,
                format!(
                    "draft is based on revision {}, current revision is {expected_revision}",
                    draft.base_revision
                ),
            ));
        }
        // Persisted input must obey the same bound before cubic matching work.
        validate_operations(&draft.operations)?;
        let mut component_bindings = vec![];
        replay_font_draft(&mut project.clone(), &draft, |state, operation| {
            component_bindings.push(crate::assets::fonts::component_font_bindings(
                state, operation,
            ));
        })?;
        let steps =
            crate::assets::fonts::align_draft_font_steps(&draft, &operations, component_bindings)?;
        draft.operations = operations;
        draft.font_steps = None;
        draft.label = label;
        draft.updated_at_ms = now_ms()?;
        let mut staged = crate::assets::fonts::FontBytes::new();
        prepare_draft_fonts(
            self.storage.as_ref(),
            &dir,
            &project,
            &self.font_config,
            &mut draft,
            &mut staged,
            Some(&steps),
        )?;
        crate::assets::fonts::publish_fonts(self.storage.as_ref(), &dir, &staged)?;
        write_json_atomic(self.storage.as_ref(), &draft_path(&dir, draft_id)?, &draft)?;
        Ok(draft)
    }

    // Mask-bearing requests stage migration and their draft document in the
    // same existing journal, so failed domain checks cannot publish adoption.
    fn write_mask_draft(
        &self,
        project_id: &str,
        draft_id: Option<&str>,
        expected_revision: u64,
        operations: Vec<EditOperation>,
        label: Option<String>,
    ) -> Result<EditDraft, CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let mut rollback = crate::assets::UncommittedResources::default();
        let result = (|| {
            let mut prepared = prepare_project_data(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &self.font_config,
                Some(expected_revision),
                Some(&mut rollback),
            )?;
            let now = now_ms()?;
            let (mut draft, retained) = if let Some(id) = draft_id {
                let mut draft: EditDraft = if let Some(bytes) = prepared.draft_updates.get(id) {
                    serde_json::from_slice(bytes)?
                } else {
                    read_draft(self.storage.as_ref(), &dir, id)?
                };
                if draft.base_revision != expected_revision {
                    return Err(CoreError::new(
                        ErrorCode::RevisionConflict,
                        format!(
                            "draft is based on revision {}, current revision is {expected_revision}",
                            draft.base_revision
                        ),
                    ));
                }
                validate_operations(&draft.operations)?;
                let mut bindings = vec![];
                replay_font_draft(&mut prepared.project.clone(), &draft, |state, operation| {
                    bindings.push(crate::assets::fonts::component_font_bindings(
                        state, operation,
                    ));
                })?;
                let steps =
                    crate::assets::fonts::align_draft_font_steps(&draft, &operations, bindings)?;
                draft.operations = operations;
                draft.font_steps = None;
                draft.label = label;
                draft.updated_at_ms = now;
                (draft, Some(steps))
            } else {
                let drafts = draft_dir(&dir);
                if self.storage.storage_path_exists(&drafts)
                    && count_drafts(self.storage.as_ref(), &drafts)? >= DRAFT_LIMIT
                {
                    return Err(CoreError::new(
                        ErrorCode::DraftLimitReached,
                        "project has reached the retained draft limit",
                    ));
                }
                (
                    EditDraft {
                        audio_event_asset_ids: None,
                        font_catalog: None,
                        font_steps: None,
                        version: DRAFT_VERSION,
                        id: Uuid::new_v4().to_string(),
                        project_id: project_id.into(),
                        base_revision: expected_revision,
                        label,
                        operations,
                        created_at_ms: now,
                        updated_at_ms: now,
                    },
                    None,
                )
            };
            validate_operations_against(&prepared.project, &draft.operations)?;
            prepare_draft_fonts(
                self.storage.as_ref(),
                &dir,
                &prepared.project,
                &self.font_config,
                &mut draft,
                &mut prepared.fonts,
                retained.as_ref(),
            )?;
            if prepared.changed {
                self.persistence_faults
                    .checkpoint(crate::persistence::PersistencePhase::BeforeFontPublish)?;
            }
            crate::assets::fonts::publish_fonts_tracked(
                self.storage.as_ref(),
                &dir,
                &prepared.fonts,
                &mut rollback,
            )?;
            if prepared.changed {
                self.persistence_faults
                    .checkpoint(crate::persistence::PersistencePhase::AfterFontPublish)?;
            }
            self.storage
                .create_dir_all(&draft_dir(&dir))
                .map_err(|error| CoreError::io("cannot create draft directory", error))?;
            prepared
                .draft_updates
                .insert(draft.id.clone(), serde_json::to_vec(&draft)?);
            let warnings = match crate::persistence::persist_transaction_with_drafts(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &prepared.project,
                &prepared.history,
                None,
                prepared.draft_updates,
            ) {
                Ok(warnings) => warnings,
                Err(_) if self.storage.storage_path_exists(&transaction_path(&dir)) => {
                    vec![PERSISTENCE_RECOVERY_PENDING.into()]
                }
                Err(error) => return Err(error),
            };
            finish_persistence(
                self.storage.as_ref(),
                &self.persistence_faults,
                &dir,
                &prepared.project,
                &prepared.history,
                warnings,
            );
            Ok(draft)
        })();
        result.map_err(|mut error: CoreError| {
            if let Err(cleanup) = rollback.rollback(self.storage.as_ref()) {
                error
                    .message
                    .push_str(&format!("; resource rollback failed: {}", cleanup.message));
            }
            error
        })
    }

    fn mask_draft_request(
        &self,
        dir: &Path,
        draft_id: &str,
        expected_revision: Option<u64>,
        request: MaskDraftRequest,
    ) -> Result<MaskDraftResult, CoreError> {
        let mut rollback = crate::assets::UncommittedResources::default();
        let result = (|| {
            let mut prepared = prepare_project_data(
                self.storage.as_ref(),
                &self.persistence_faults,
                dir,
                &self.font_config,
                expected_revision,
                Some(&mut rollback),
            )?;
            let mut draft: EditDraft = if let Some(bytes) = prepared.draft_updates.get(draft_id) {
                serde_json::from_slice(bytes)?
            } else {
                read_draft(self.storage.as_ref(), dir, draft_id)?
            };
            validate_single_draft_assets(&prepared.project, &draft)?;
            if matches!(
                request,
                MaskDraftRequest::Preview | MaskDraftRequest::Commit
            ) {
                check_revision(&prepared.project, draft.base_revision)?;
            }
            validate_operations_against(&prepared.project, &draft.operations)?;
            if prepared.changed {
                self.persistence_faults
                    .checkpoint(crate::persistence::PersistencePhase::BeforeFontPublish)?;
            }
            crate::assets::fonts::publish_fonts_tracked(
                self.storage.as_ref(),
                dir,
                &prepared.fonts,
                &mut rollback,
            )?;
            if prepared.changed {
                self.persistence_faults
                    .checkpoint(crate::persistence::PersistencePhase::AfterFontPublish)?;
            }
            let mut candidate = prepared.project.clone();
            let changed_ids =
                materialize_font_draft(self.storage.as_ref(), dir, &mut candidate, &draft)?;
            crate::evaluated_scene::preflight_inherited_project(&candidate)?;
            let (output, committed_draft_id, publish) = match request {
                MaskDraftRequest::Rebase => {
                    let roots =
                        crate::assets::audio_event_roots_for_items(&candidate, &changed_ids);
                    draft.audio_event_asset_ids =
                        (!roots.is_empty()).then(|| roots.into_iter().collect());
                    draft.base_revision = prepared.project.revision;
                    draft.updated_at_ms = now_ms()?;
                    prepared
                        .draft_updates
                        .insert(draft.id.clone(), serde_json::to_vec(&draft)?);
                    (MaskDraftResult::Draft(draft), None, true)
                }
                MaskDraftRequest::Preview => {
                    let duration_ms = candidate.duration_ms();
                    (
                        MaskDraftResult::State(ProjectState {
                            project: candidate,
                            duration_ms,
                        }),
                        None,
                        prepared.changed,
                    )
                }
                MaskDraftRequest::Commit => {
                    let previous = prepared.project.clone();
                    prepared.project = candidate;
                    crate::assets::fonts::prepare_fonts(
                        self.storage.as_ref(),
                        dir,
                        &mut prepared.project,
                        &self.font_config,
                        &mut prepared.fonts,
                    )?;
                    crate::validation::narration_blocks::validate_project(&prepared.project)?;
                    crate::evaluated_scene::preflight_inherited_project(&prepared.project)?;
                    crate::evaluated_scene::preflight_extended_fonts(
                        &prepared.project,
                        &prepared.fonts,
                    )?;
                    crate::assets::fonts::publish_fonts_tracked(
                        self.storage.as_ref(),
                        dir,
                        &prepared.fonts,
                        &mut rollback,
                    )?;
                    push_undo(&mut prepared.history, &previous);
                    bump_revision(&mut prepared.project)?;
                    // A committed draft is removed; publishing its migration
                    // update again would revive it after cleanup.
                    prepared.draft_updates.remove(draft_id);
                    (
                        MaskDraftResult::Write(write_result(
                            &prepared.project,
                            changed_ids,
                            "Committed edit draft",
                        )),
                        Some(draft_id),
                        true,
                    )
                }
            };
            if publish {
                let warnings = match crate::persistence::persist_transaction_with_drafts(
                    self.storage.as_ref(),
                    &self.persistence_faults,
                    dir,
                    &prepared.project,
                    &prepared.history,
                    committed_draft_id,
                    prepared.draft_updates,
                ) {
                    Ok(warnings) => warnings,
                    Err(_) if self.storage.storage_path_exists(&transaction_path(dir)) => {
                        vec![PERSISTENCE_RECOVERY_PENDING.into()]
                    }
                    Err(error) => return Err(error),
                };
                let warnings = finish_persistence(
                    self.storage.as_ref(),
                    &self.persistence_faults,
                    dir,
                    &prepared.project,
                    &prepared.history,
                    warnings,
                );
                if let MaskDraftResult::Write(mut result) = output {
                    result.warnings = warnings;
                    return Ok(MaskDraftResult::Write(result));
                }
            }
            Ok(output)
        })();
        result.map_err(|mut error: CoreError| {
            if let Err(cleanup) = rollback.rollback(self.storage.as_ref()) {
                error
                    .message
                    .push_str(&format!("; resource rollback failed: {}", cleanup.message));
            }
            error
        })
    }

    pub fn rebase_draft(
        &self,
        project_id: &str,
        draft_id: &str,
        expected_revision: u64,
    ) -> Result<EditDraft, CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        // Selection must not bypass recovery or the existing revision/error
        // precedence when a draft is missing or has invalid wire structure.
        let staged = existing_bounded_composition(self.storage.as_ref(), &dir)
            || if let Ok(original_draft) = read_draft(self.storage.as_ref(), &dir, draft_id) {
                requires_composition_staging(&original_draft.operations)?
            } else {
                false
            };
        if staged {
            let MaskDraftResult::Draft(result) = self.mask_draft_request(
                &dir,
                draft_id,
                Some(expected_revision),
                MaskDraftRequest::Rebase,
            )?
            else {
                unreachable!()
            };
            return Ok(result);
        }

        let (project, _) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            Some(expected_revision),
        )?;
        let mut draft = read_draft(self.storage.as_ref(), &dir, draft_id)?;
        validate_single_draft_assets(&project, &draft)?;
        validate_operations_against(&project, &draft.operations)?;
        let mut candidate = project.clone();
        materialize_font_draft(self.storage.as_ref(), &dir, &mut candidate, &draft)?;
        crate::evaluated_scene::preflight_inherited_project(&candidate)?;
        draft.base_revision = expected_revision;
        draft.updated_at_ms = now_ms()?;
        write_json_atomic(self.storage.as_ref(), &draft_path(&dir, draft_id)?, &draft)?;
        Ok(draft)
    }

    pub fn get_draft_state(
        &self,
        project_id: &str,
        draft_id: &str,
    ) -> Result<ProjectState, CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        // Selection must not bypass recovery or the existing revision/error
        // precedence when a draft is missing or has invalid wire structure.
        let staged = existing_bounded_composition(self.storage.as_ref(), &dir)
            || if let Ok(original_draft) = read_draft(self.storage.as_ref(), &dir, draft_id) {
                requires_composition_staging(&original_draft.operations)?
            } else {
                false
            };
        if staged {
            let MaskDraftResult::State(result) =
                self.mask_draft_request(&dir, draft_id, None, MaskDraftRequest::Preview)?
            else {
                unreachable!()
            };
            return Ok(result);
        }

        let (mut project, _) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            None,
        )?;
        let draft = read_draft(self.storage.as_ref(), &dir, draft_id)?;
        validate_single_draft_assets(&project, &draft)?;
        check_revision(&project, draft.base_revision)?;
        materialize_font_draft(self.storage.as_ref(), &dir, &mut project, &draft)?;
        crate::validation::narration_blocks::validate_project(&project)?;
        crate::evaluated_scene::preflight_inherited_project(&project)?;
        let duration_ms = project.duration_ms();
        Ok(ProjectState {
            project,
            duration_ms,
        })
    }

    pub fn commit_draft(
        &self,
        project_id: &str,
        draft_id: &str,
        expected_revision: u64,
    ) -> Result<WriteResult, CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        // Selection must not bypass recovery or the existing revision/error
        // precedence when a draft is missing or has invalid wire structure.
        let staged = existing_bounded_composition(self.storage.as_ref(), &dir)
            || if let Ok(original_draft) = read_draft(self.storage.as_ref(), &dir, draft_id) {
                requires_composition_staging(&original_draft.operations)?
            } else {
                false
            };
        if staged {
            let MaskDraftResult::Write(result) = self.mask_draft_request(
                &dir,
                draft_id,
                Some(expected_revision),
                MaskDraftRequest::Commit,
            )?
            else {
                unreachable!()
            };
            return Ok(result);
        }

        let (mut project, mut history) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            Some(expected_revision),
        )?;
        let draft = read_draft(self.storage.as_ref(), &dir, draft_id)?;
        validate_single_draft_assets(&project, &draft)?;
        if draft.base_revision != expected_revision {
            return Err(CoreError::new(
                ErrorCode::RevisionConflict,
                format!(
                    "draft is based on revision {}, current revision is {expected_revision}",
                    draft.base_revision
                ),
            ));
        }
        let previous = project.clone();
        let changed_ids =
            materialize_font_draft(self.storage.as_ref(), &dir, &mut project, &draft)?;
        self.prepare_font_edit(&dir, &mut project)?;
        push_undo(&mut history, &previous);
        bump_revision(&mut project)?;
        let warnings = persist_transaction(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
            Some(draft_id),
        )?;
        let mut result = write_result(&project, changed_ids, "Committed edit draft");
        result.warnings = finish_persistence(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
            warnings,
        );
        Ok(result)
    }

    pub fn discard_draft(&self, project_id: &str, draft_id: &str) -> Result<EditDraft, CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let _ = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            None,
        )?;
        let draft = read_draft(self.storage.as_ref(), &dir, draft_id)?;
        remove_draft(self.storage.as_ref(), &dir, draft_id)?;
        Ok(draft)
    }

    pub fn project_directory(&self, project_id: &str) -> Result<PathBuf, CoreError> {
        self.existing_project_dir(project_id)
    }

    /// Validate an ephemeral known-text inference source/result in its owning layer.
    /// Ordinary project-open migration behavior is reused; no editor mutation is added.
    pub fn validate_speech_alignment(
        &self,
        project_id: &str,
        asset_id: &str,
        known_text: &str,
        expected_revision: Option<u64>,
        alignment: Option<&crate::SpeechAlignment>,
    ) -> Result<ResolvedAssetInput, CoreError> {
        if known_text.trim().is_empty() || known_text.len() > 4096 {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "known alignment text must be nonblank and at most 4096 UTF-8 bytes",
            ));
        }
        let project = self.get_project(project_id)?;
        if let Some(expected) = expected_revision {
            check_revision(&project, expected)?;
        }
        let (input, asset_duration) =
            self.resolve_loaded_asset_input(project_id, &project, asset_id)?;
        input
            .probe
            .as_ref()
            .and_then(|probe| probe.duration_ms)
            .filter(|duration| *duration > 0)
            .ok_or_else(|| {
                CoreError::new(
                    ErrorCode::ValidationFailed,
                    "alignment requires probed positive audio duration",
                )
            })?;
        let duration = asset_duration
            .filter(|duration| *duration > 0)
            .ok_or_else(|| {
                CoreError::new(
                    ErrorCode::ValidationFailed,
                    "alignment requires positive owning asset duration",
                )
            })?;
        if let Some(alignment) = alignment {
            if alignment.quality != crate::SpeechAlignmentQuality::Forced {
                return Err(CoreError::new(
                    ErrorCode::ValidationFailed,
                    "known-text alignment requires forced quality",
                ));
            }
            alignment.validate_for_duration(Some(duration))?;
        }
        Ok(input)
    }

    pub fn resolve_asset_input(
        &self,
        project_id: &str,
        asset_id: &str,
    ) -> Result<ResolvedAssetInput, CoreError> {
        let project = self.get_project(project_id)?;
        self.resolve_loaded_asset_input(project_id, &project, asset_id)
            .map(|(input, _)| input)
    }

    fn resolve_loaded_asset_input(
        &self,
        project_id: &str,
        project: &Project,
        asset_id: &str,
    ) -> Result<(ResolvedAssetInput, Option<u64>), CoreError> {
        let asset = project
            .assets
            .iter()
            .find(|asset| asset.id == asset_id)
            .ok_or_else(|| CoreError::new(ErrorCode::AssetNotFound, "asset was not found"))?;
        if !asset.has_audio {
            return Err(CoreError::new(
                ErrorCode::UnsupportedMedia,
                "transcription requires an asset with audio",
            ));
        }
        Ok((
            ResolvedAssetInput {
                project_id: project.id.clone(),
                revision: project.revision,
                asset_id: asset.id.clone(),
                path: self.project_asset_path(project_id, &asset.project_relative_path)?,
                content_hash: asset.content_hash.clone(),
                probe: asset.probe.clone(),
            },
            asset.duration_ms,
        ))
    }

    pub fn commit_transcription(
        &self,
        request: CommitTranscriptionRequest,
    ) -> Result<WriteResult, CoreError> {
        validate_transcription_request(&request)?;
        let dir = self.existing_project_dir(&request.project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let (mut project, mut history) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            Some(request.expected_revision),
        )?;
        let asset = project
            .assets
            .iter()
            .find(|asset| asset.id == request.asset_id)
            .ok_or_else(|| CoreError::new(ErrorCode::AssetNotFound, "asset was not found"))?;
        if !asset.has_audio {
            return Err(CoreError::new(
                ErrorCode::UnsupportedMedia,
                "transcription requires an asset with audio",
            ));
        }
        let previous = project.clone();
        let mut changed_ids = Vec::new();
        let track_index = if let Some(track_id) = request.caption_track_id.as_deref() {
            let index = project
                .tracks
                .iter()
                .position(|track| track.id == track_id)
                .ok_or_else(|| CoreError::new(ErrorCode::TrackNotFound, "track was not found"))?;
            if project.tracks[index].track_type != TrackType::Caption {
                return Err(CoreError::new(
                    ErrorCode::ValidationFailed,
                    "transcription requires a caption track",
                ));
            }
            if project.tracks[index].locked {
                return Err(CoreError::new(ErrorCode::TrackLocked, "track is locked"));
            }
            index
        } else if let Some(index) = project
            .tracks
            .iter()
            .position(|track| track.track_type == TrackType::Caption && !track.locked)
        {
            index
        } else {
            let track_id = Uuid::new_v4().to_string();
            changed_ids.push(track_id.clone());
            project.tracks.push(Track {
                audio_bus_id: None,
                id: track_id,
                name: "Captions".into(),
                track_type: TrackType::Caption,
                locked: false,
                hidden: false,
                muted: false,
                audio_role: AudioTrackRole::Unassigned,
                ducking: None,
                items: vec![],
            });
            project.tracks.len() - 1
        };
        for segment in request.segments {
            let id = Uuid::new_v4().to_string();
            let source = CaptionSource {
                asset_id: request.asset_id.clone(),
                provider_id: request.provider_id.clone(),
                model_id: request.model_id.clone(),
                model_version: request.model_version.clone(),
                language: request.language.clone(),
                generated_at_ms: request.generated_at_ms,
                original_text: segment.text.clone(),
                confidence: segment.confidence,
                words: segment.words,
            };
            project.tracks[track_index]
                .items
                .push(TimelineItem::Caption(CaptionItem {
                    id: id.clone(),
                    text: segment.text,
                    start_ms: segment.start_ms,
                    duration_ms: segment.end_ms - segment.start_ms,
                    style: request.style.clone(),
                    source,
                    visual_properties: crate::VisualProperties::default(),
                }));
            changed_ids.push(id);
        }
        normalize_stack_order(&mut project)?;
        self.prepare_font_edit(&dir, &mut project)?;
        push_undo(&mut history, &previous);
        bump_revision(&mut project)?;
        let warnings = persist(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
        )?;
        let mut result = write_result(&project, changed_ids, "Committed transcription captions");
        result.warnings = finish_persistence(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &project,
            &history,
            warnings,
        );
        Ok(result)
    }

    pub fn undo(&self, project_id: &str, expected_revision: u64) -> Result<WriteResult, CoreError> {
        self.apply_history(project_id, expected_revision, true)
    }

    pub fn redo(&self, project_id: &str, expected_revision: u64) -> Result<WriteResult, CoreError> {
        self.apply_history(project_id, expected_revision, false)
    }

    pub fn validate_revision(
        &self,
        project_id: &str,
        expected_revision: u64,
    ) -> Result<Project, CoreError> {
        let project = self.get_project(project_id)?;
        check_revision(&project, expected_revision)?;
        Ok(project)
    }

    pub fn project_asset_path(
        &self,
        project_id: &str,
        relative: &str,
    ) -> Result<PathBuf, CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let candidate = dir.join(relative);
        let resolved = self
            .storage
            .canonicalize_storage_path(&candidate)
            .map_err(|error| CoreError::io("cannot resolve project asset", error))?;
        if !resolved.starts_with(&dir) {
            return Err(CoreError::new(
                ErrorCode::PathNotAllowed,
                "project asset path escapes its project",
            ));
        }
        Ok(resolved)
    }

    fn apply_history(
        &self,
        project_id: &str,
        expected_revision: u64,
        undo: bool,
    ) -> Result<WriteResult, CoreError> {
        let dir = self.existing_project_dir(project_id)?;
        let _lock = self.storage.lock_exclusive(&dir)?;
        let (project, mut history) = load_project_data(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &self.font_config,
            Some(expected_revision),
        )?;
        let target = if undo {
            history.undo.pop()
        } else {
            history.redo.pop()
        }
        .ok_or_else(|| {
            CoreError::new(
                ErrorCode::ValidationFailed,
                if undo {
                    "nothing to undo"
                } else {
                    "nothing to redo"
                },
            )
        })?;
        let mut restored = target;
        restored.revision = project
            .revision
            .checked_add(1)
            .ok_or_else(|| CoreError::new(ErrorCode::InternalError, "project revision overflow"))?;
        restored.updated_at_ms = now_ms()?;
        let drafts = read_all_drafts(self.storage.as_ref(), &dir)?;
        let asset_drafts = draft_asset_operations(&drafts);
        validate_draft_asset_references(&project, &asset_drafts)?;
        if let Some(reference) = missing_draft_asset_reference(&restored, &asset_drafts) {
            return Err(CoreError::new(
                ErrorCode::AssetInUse,
                format!(
                    "history change would detach {} {} from asset {}",
                    reference.kind.label(),
                    reference.owner_id,
                    reference.asset_id
                ),
            ));
        }
        if undo {
            history.redo.push(project);
        } else {
            history.undo.push(project);
        }
        let warnings = persist(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &restored,
            &history,
        )?;
        let mut result = write_result(
            &restored,
            vec![],
            if undo {
                "Undid last edit"
            } else {
                "Redid last edit"
            },
        );
        result.warnings = finish_persistence(
            self.storage.as_ref(),
            &self.persistence_faults,
            &dir,
            &restored,
            &history,
            warnings,
        );
        Ok(result)
    }

    fn existing_project_dir(&self, project_id: &str) -> Result<PathBuf, CoreError> {
        let dir = self.paths.project_dir(project_id)?;
        let resolved = match self.storage.canonicalize_storage_path(&dir) {
            Ok(resolved) => resolved,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(CoreError::new(
                    ErrorCode::ProjectNotFound,
                    "project was not found",
                ));
            }
            Err(error) => return Err(CoreError::io("cannot resolve project directory", error)),
        };
        if !resolved.starts_with(self.paths.projects_root()) {
            return Err(CoreError::new(
                ErrorCode::PathNotAllowed,
                "project directory escapes the configured project root",
            ));
        }
        if !self.storage.storage_path_is_file(&project_path(&resolved))
            && !self
                .storage
                .storage_path_is_file(&transaction_path(&resolved))
        {
            return Err(CoreError::new(
                ErrorCode::ProjectNotFound,
                "project was not found",
            ));
        }
        Ok(resolved)
    }
}

fn validate_operations(operations: &[EditOperation]) -> Result<(), CoreError> {
    crate::validation::mask::validate_operations(operations)?;
    crate::validation::matte::validate_operations(operations)?;
    if operations.is_empty() || operations.len() > EDIT_LIMIT {
        return Err(CoreError::new(
            ErrorCode::ValidationFailed,
            "edit batches must contain between 1 and 100 operations",
        ));
    }
    Ok(())
}

fn validate_transcription_request(request: &CommitTranscriptionRequest) -> Result<(), CoreError> {
    if request.provider_id.trim().is_empty()
        || request.model_id.trim().is_empty()
        || request.language.trim().is_empty()
        || request.generated_at_ms == 0
        || request.segments.is_empty()
        || request.segments.len() > 10_000
    {
        return Err(CoreError::new(
            ErrorCode::ValidationFailed,
            "transcription metadata or segment count is invalid",
        ));
    }
    validate_text("caption", request.style.font_size, &request.style.color)?;
    validate_color(&request.style.background_color)?;
    if request.style.bottom_margin_px > 4_320 {
        return Err(CoreError::new(
            ErrorCode::ValidationFailed,
            "caption bottom margin is outside supported bounds",
        ));
    }
    let mut previous_end = 0;
    for segment in &request.segments {
        if segment.text.trim().is_empty()
            || segment.text.len() > 4_096
            || segment.start_ms >= segment.end_ms
            || segment.start_ms < previous_end
            || segment
                .confidence
                .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
        {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "transcription segments must be ordered, non-overlapping, and valid",
            ));
        }
        for word in &segment.words {
            if word.word.trim().is_empty()
                || word.start_ms >= word.end_ms
                || word.start_ms < segment.start_ms
                || word.end_ms > segment.end_ms
                || word
                    .confidence
                    .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
            {
                return Err(CoreError::new(
                    ErrorCode::ValidationFailed,
                    "transcription word timestamps are invalid",
                ));
            }
        }
        previous_end = segment.end_ms;
    }
    Ok(())
}

fn write_result(project: &Project, mut changed_ids: Vec<String>, summary: &str) -> WriteResult {
    let mut seen = std::collections::HashSet::new();
    changed_ids.retain(|id| seen.insert(id.clone()));
    WriteResult {
        project_id: project.id.clone(),
        revision: project.revision,
        changed_ids,
        summary: summary.into(),
        warnings: vec![],
        aliases: BTreeMap::new(),
    }
}

fn persist(
    storage: &dyn Storage,
    faults: &PersistenceFaults,
    dir: &Path,
    project: &Project,
    history: &History,
) -> Result<Vec<String>, CoreError> {
    crate::validation::narration_blocks::validate_project(project)?;
    persist_transaction(storage, faults, dir, project, history, None)
}

struct AppliedBatch {
    changed_ids: Vec<String>,
    aliases: BTreeMap<String, String>,
    summary: &'static str,
}

fn apply_edit_batch(
    project: &mut Project,
    operations: Vec<BatchEditOperation>,
) -> Result<AppliedBatch, CoreError> {
    let mut changed_ids = Vec::new();
    let mut aliases = BTreeMap::new();
    let mut summary = "";
    for batch_operation in operations {
        let BatchEditOperation {
            mut edit,
            result_alias,
        } = batch_operation;
        resolve_operation_aliases(&mut edit, &aliases)?;
        if result_alias.is_some() && !is_single_id_creator(&edit) {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "resultAlias requires an operation that creates exactly one ID",
            ));
        }
        if let Some(alias) = result_alias.as_deref() {
            validate_alias(alias)?;
            if aliases.contains_key(alias) {
                return Err(CoreError::new(
                    ErrorCode::ValidationFailed,
                    "resultAlias must be unique within the batch",
                ));
            }
        }
        let speech_markers = matches!(edit, EditOperation::SpeechMarkersGenerate { .. });
        let operation = edit;
        let (ids, operation_summary) =
            crate::timeline::apply_operation_in_batch(project, operation)?;
        if let Some(alias) = result_alias {
            if speech_markers && ids.len() != 1 {
                return Err(CoreError::new(
                    ErrorCode::ValidationFailed,
                    "speech marker resultAlias requires exactly one generated marker",
                ));
            }
            let id = ids.first().ok_or_else(|| {
                CoreError::new(ErrorCode::InternalError, "aliased operation returned no ID")
            })?;
            aliases.insert(alias, id.clone());
        }
        changed_ids.extend(ids);
        summary = operation_summary;
    }
    crate::validation::matte::validate_project(project)?;
    Ok(AppliedBatch {
        changed_ids,
        aliases,
        summary,
    })
}

fn load_project_data(
    storage: &dyn Storage,
    faults: &PersistenceFaults,
    dir: &Path,
    config: &crate::FontConfig,
    expected_revision: Option<u64>,
) -> Result<(Project, History), CoreError> {
    let prepared = prepare_project_data(storage, faults, dir, config, expected_revision, None)?;
    if prepared.changed {
        faults.checkpoint(crate::persistence::PersistencePhase::BeforeFontPublish)?;
        crate::assets::fonts::publish_fonts(storage, dir, &prepared.fonts)?;
        faults.checkpoint(crate::persistence::PersistencePhase::AfterFontPublish)?;
        let _ = crate::persistence::persist_transaction_with_drafts(
            storage,
            faults,
            dir,
            &prepared.project,
            &prepared.history,
            None,
            prepared.draft_updates,
        )?;
    }
    Ok((prepared.project, prepared.history))
}

struct PreparedProject {
    project: Project,
    history: History,
    fonts: crate::assets::fonts::FontBytes,
    draft_updates: BTreeMap<String, Vec<u8>>,
    changed: bool,
}

fn matched_draft_base<'a>(
    project: &'a Project,
    history: &'a History,
    revision: u64,
) -> Option<&'a Project> {
    std::iter::once(project)
        .chain(history.undo.iter())
        .chain(history.redo.iter())
        .find(|p| p.revision == revision)
}
fn raw_composition_draft_operations(raw: &serde_json::Value) -> bool {
    raw.get("audioEventAssetIds").is_some()
        || raw
            .get("operations")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|ops| {
                ops.iter()
                    .any(|op| op["operation"] == "timeline_add_audio_event")
            })
        || raw.get("operations").is_some_and(|ops| {
            crate::reject_raw_matte_edit_fields(ops).is_err()
                || crate::reject_raw_blend_edit_fields(ops).is_err()
                || crate::reject_raw_color_effect_edit_fields(ops).is_err()
                || crate::reject_raw_group_compositing_edit_fields(ops).is_err()
        })
}
fn validate_matte_journal_draft_sources(
    project: &Project,
    history: &History,
    updates: &BTreeMap<String, Vec<u8>>,
) -> Result<(), CoreError> {
    for bytes in updates.values() {
        let raw: serde_json::Value = serde_json::from_slice(bytes)?;
        if let Some(base) = raw
            .get("baseRevision")
            .and_then(serde_json::Value::as_u64)
            .and_then(|revision| matched_draft_base(project, history, revision))
            && base.schema_version < 41
            && (raw.get("audioEventAssetIds").is_some()
                || raw
                    .get("operations")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|ops| {
                        ops.iter()
                            .any(|op| op["operation"] == "timeline_add_audio_event")
                    }))
        {
            return Err(CoreError::new(
                ErrorCode::InvalidArgument,
                "semantic audio draft intent requires schema 41 source",
            ));
        }
        if let Some(base) = raw
            .get("baseRevision")
            .and_then(serde_json::Value::as_u64)
            .and_then(|revision| matched_draft_base(project, history, revision))
            && base.schema_version < 37
            && let Some(operations) = raw.get("operations")
        {
            crate::reject_source_group_compositing_edits(base, operations)
                .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
        }
        if let Some(revision) = raw.get("baseRevision").and_then(serde_json::Value::as_u64)
            && matched_draft_base(project, history, revision)
                .is_some_and(|base| base.schema_version < 36)
            && let Some(operations) = raw.get("operations")
        {
            crate::reject_raw_color_effect_edit_fields(operations)
                .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
        }
        if let Some(revision) = raw.get("baseRevision").and_then(serde_json::Value::as_u64)
            && matched_draft_base(project, history, revision)
                .is_some_and(|base| base.schema_version < 35)
            && let Some(operations) = raw.get("operations")
        {
            crate::reject_raw_blend_edit_fields(operations)
                .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
        }
        if let Some(revision) = raw.get("baseRevision").and_then(serde_json::Value::as_u64)
            && matched_draft_base(project, history, revision)
                .is_some_and(|base| base.schema_version < 34)
            && let Some(operations) = raw.get("operations")
        {
            crate::reject_raw_matte_edit_fields(operations)
                .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
        }
    }
    Ok(())
}
fn validate_matte_journal_candidates(
    storage: &dyn Storage,
    dir: &Path,
    project: &Project,
    history: &History,
    updates: &BTreeMap<String, Vec<u8>>,
) -> Result<(), CoreError> {
    for (id, bytes) in updates {
        let raw: serde_json::Value = serde_json::from_slice(bytes)?;
        let base = raw
            .get("baseRevision")
            .and_then(serde_json::Value::as_u64)
            .and_then(|r| matched_draft_base(project, history, r));
        let active_base = base.is_some_and(|base| {
            base.tracks
                .iter()
                .chain(base.components.iter().flat_map(|c| &c.tracks))
                .flat_map(|t| &t.items)
                .any(|item| {
                    item.visual_properties().matte.is_some()
                        || item.visual_properties().matte_only
                        || !item.visual_properties().blend_mode.is_normal()
                        || !item.visual_properties().effects.is_empty()
                        || item.visual_properties().clip.is_some()
                })
        });
        if !raw_composition_draft_operations(&raw) && !active_base {
            continue;
        }
        let draft: EditDraft = serde_json::from_slice(bytes)?;
        if draft.id != *id || draft.project_id != project.id {
            return Err(CoreError::new(
                ErrorCode::InvalidArgument,
                "journal draft identity is inconsistent",
            ));
        }
        crate::drafts::validate_draft_envelope(&draft)?;
        validate_operations(&draft.operations)?;
        crate::validation::styled_text::validate_draft_text(&draft.operations)?;
        if let Some(catalog) = &draft.font_catalog {
            crate::fonts::validate_catalog(catalog)?;
            for step in draft.font_steps.iter().flatten() {
                for binding in step.values() {
                    crate::fonts::validate_binding(binding, catalog)?;
                }
            }
            for face in catalog.values() {
                crate::assets::fonts::managed_bytes(storage, dir, face)?;
            }
        }
        // Unavailable-base current-schema drafts stay retained without an unrelated
        // current lookup. Their known metadata/resource checks still precede replay.
        if let Some(base) = base {
            validate_operations_against(base, &draft.operations)?;
            let mut candidate = base.clone();
            if draft.version == DRAFT_VERSION {
                materialize_font_draft(storage, dir, &mut candidate, &draft)?;
            } else {
                for operation in &draft.operations {
                    crate::timeline::apply_operation_in_batch(&mut candidate, operation.clone())?;
                }
                crate::validation::matte::validate_project(&candidate)?;
            }
            crate::evaluated_scene::preflight_inherited_project(&candidate)?;
            let mut faces = BTreeMap::new();
            for (hash, face) in &candidate.fonts {
                faces.insert(
                    hash.clone(),
                    crate::assets::fonts::managed_bytes(storage, dir, face)?,
                );
            }
            crate::evaluated_scene::preflight_extended_fonts(&candidate, &faces)?;
        }
    }
    Ok(())
}

fn reject_source_matte_draft_fields(
    storage: &dyn Storage,
    dir: &Path,
    project: &Project,
    history: &History,
) -> Result<(), CoreError> {
    for path in crate::drafts::draft_file_paths(storage, dir)? {
        let raw: serde_json::Value = read_json(storage, &path)?;
        // Match the actual retained source generation before introduced-field
        // deserialization. An unavailable base is never borrowed from current.
        let Some(revision) = raw.get("baseRevision").and_then(serde_json::Value::as_u64) else {
            continue;
        };
        let Some(base) = std::iter::once(project)
            .chain(history.undo.iter())
            .chain(history.redo.iter())
            .find(|p| p.revision == revision)
        else {
            continue;
        };
        if base.schema_version < 37
            && let Some(operations) = raw.get("operations")
        {
            crate::reject_source_group_compositing_edits(base, operations)
                .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
        }
        if base.schema_version < 36
            && let Some(operations) = raw.get("operations")
        {
            crate::reject_raw_color_effect_edit_fields(operations)
                .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
        }
        if base.schema_version < 35
            && let Some(operations) = raw.get("operations")
        {
            crate::reject_raw_blend_edit_fields(operations)
                .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
        }
        if base.schema_version < 34
            && let Some(operations) = raw.get("operations")
        {
            crate::reject_raw_matte_edit_fields(operations)
                .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
        }
    }
    Ok(())
}
// A non-failing routing peek preserves canonical recovery/revision/read errors
// in the selected owner. Retained-history routing is limited to ordered effects.
fn existing_bounded_composition(storage: &dyn Storage, dir: &Path) -> bool {
    let bounded = |project: &Project| {
        project
            .tracks
            .iter()
            .chain(project.components.iter().flat_map(|c| &c.tracks))
            .flat_map(|t| &t.items)
            .any(|item| {
                let visual = item.visual_properties();
                visual.matte.is_some()
                    || visual.matte_only
                    || !visual.blend_mode.is_normal()
                    || !visual.effects.is_empty()
                    || visual.clip.is_some()
            })
    };
    read_json::<Project>(storage, &project_path(dir)).is_ok_and(|project| bounded(&project))
        || read_json::<History>(storage, &history_path(dir)).is_ok_and(|history| {
            history.undo.iter().chain(&history.redo).any(|project| {
                project
                    .tracks
                    .iter()
                    .chain(project.components.iter().flat_map(|c| &c.tracks))
                    .flat_map(|t| &t.items)
                    .any(|item| {
                        !item.visual_properties().effects.is_empty()
                            || item.visual_properties().clip.is_some()
                    })
            })
        })
}

fn prepare_project_data(
    storage: &dyn Storage,
    faults: &PersistenceFaults,
    dir: &Path,
    config: &crate::FontConfig,
    expected_revision: Option<u64>,
    rollback: Option<&mut crate::assets::UncommittedResources>,
) -> Result<PreparedProject, CoreError> {
    recover_transaction(
        storage,
        faults,
        dir,
        |source_project, source_history, draft_updates| {
            validate_matte_journal_draft_sources(source_project, source_history, draft_updates)?;
            let project = source_project;
            let history = source_history;
            // Validate the committed generation on private migrated copies before
            // recovery can replay any authoritative document or draft bytes.
            let mut project = project.clone();
            let mut history = history.clone();
            migrate_project_documents(&mut project, &mut history)?;
            for snapshot in std::iter::once(&project)
                .chain(history.undo.iter())
                .chain(history.redo.iter())
            {
                crate::validation::animation_channels::validate_project_retained_clocks(snapshot)?;
                validate_project_visual_properties(snapshot)?;
                crate::evaluated_scene::preflight_inherited_project(snapshot)?;
            }
            validate_retained_project_references(&project, &history)?;
            validate_matte_journal_candidates(storage, dir, &project, &history, draft_updates)
        },
    )?;
    let project_file = project_path(dir);
    let history_file = history_path(dir);
    let mut project: Project = read_json(storage, &project_file)?;
    if let Some(expected) = expected_revision {
        check_revision(&project, expected)?;
    }
    let mut history: History = if storage.storage_path_exists(&history_file) {
        read_json(storage, &history_file)?
    } else {
        History::default()
    };

    reject_source_matte_draft_fields(storage, dir, &project, &history)?;
    let retained_drafts = read_all_drafts(storage, dir)?;
    for draft in &retained_drafts {
        crate::validation::mask::validate_operations(&draft.operations)?;
        crate::validation::matte::validate_operations(&draft.operations)?;
        let matching_base = std::iter::once(&project)
            .chain(history.undo.iter())
            .chain(history.redo.iter())
            .find(|p| p.revision == draft.base_revision);
        let base = matching_base.unwrap_or(&project);
        if let Some(source) = matching_base
            && source.schema_version < 37
        {
            let raw: serde_json::Value = read_json(storage, &draft_path(dir, &draft.id)?)?;
            if let Some(operations) = raw.get("operations") {
                crate::reject_source_group_compositing_edits(source, operations)
                    .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
            }
        }
        if matching_base.is_some_and(|base| base.schema_version < 36) {
            let raw: serde_json::Value = read_json(storage, &draft_path(dir, &draft.id)?)?;
            if let Some(operations) = raw.get("operations") {
                crate::reject_raw_color_effect_edit_fields(operations)
                    .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
            }
        }
        if matching_base.is_some_and(|base| base.schema_version < 35) {
            let raw: serde_json::Value = read_json(storage, &draft_path(dir, &draft.id)?)?;
            if let Some(operations) = raw.get("operations") {
                crate::reject_raw_blend_edit_fields(operations)
                    .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
            }
        }
        if matching_base.is_some_and(|base| base.schema_version < 34) {
            let raw: serde_json::Value = read_json(storage, &draft_path(dir, &draft.id)?)?;
            if let Some(operations) = raw.get("operations") {
                crate::reject_raw_matte_edit_fields(operations)
                    .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
            }
        }
        if (project.schema_version < 33 || base.schema_version < 33)
            && let Some(message) = crate::find_mask_animation_edit_fields(&draft.operations)?
        {
            return Err(CoreError::new(ErrorCode::InvalidArgument, message));
        }
        if project.schema_version < 32 || base.schema_version < 32 {
            let raw: serde_json::Value = read_json(storage, &draft_path(dir, &draft.id)?)?;
            if let Some(operations) = raw.get("operations") {
                crate::reject_raw_mask_edit_fields(operations)
                    .map_err(|message| CoreError::new(ErrorCode::InvalidArgument, message))?;
            }
        }
        if base.schema_version < 28
            && let Some(message) = crate::find_motion_blur_edit_fields(&draft.operations)?
        {
            return Err(CoreError::new(ErrorCode::InvalidArgument, message));
        }
        if base.schema_version < 27
            && let Some(message) = crate::find_extended_visual_edit_fields(&draft.operations)?
        {
            return Err(CoreError::new(ErrorCode::InvalidArgument, message));
        }
    }
    let schema_migrated = migrate_project_documents(&mut project, &mut history)?;
    let mut changed = schema_migrated;
    validate_project_visual_properties(&project)?;
    for snapshot in history.undo.iter().chain(&history.redo) {
        validate_project_visual_properties(snapshot)?;
    }
    validate_retained_project_references(&project, &history)?;
    for snapshot in std::iter::once(&project)
        .chain(history.undo.iter())
        .chain(history.redo.iter())
    {
        crate::evaluated_scene::preflight_inherited_project(snapshot)?;
    }
    // Certify every mask-bearing retained candidate against its own matching
    // generation before any managed asset/font staging or publication. An
    // evicted base stays stale; its known metadata has already been validated.
    for draft in &retained_drafts {
        // Preserve unconditional text-shape validation before target-dependent
        // replay, including typed component Normal omitted by serialization.
        crate::validation::styled_text::validate_draft_text(&draft.operations)?;
        if requires_composition_staging(&draft.operations)?
            && let Some(base) = std::iter::once(&project)
                .chain(history.undo.iter())
                .chain(history.redo.iter())
                .find(|p| p.revision == draft.base_revision)
        {
            validate_operations_against(base, &draft.operations)?;
        }
    }
    let mut asset_copies = Vec::new();
    for snapshot in std::iter::once(&mut project)
        .chain(history.undo.iter_mut())
        .chain(history.redo.iter_mut())
    {
        changed |= if rollback.is_some() {
            crate::assets::prepare_project_assets(storage, snapshot, dir, &mut asset_copies)?
        } else {
            migrate_project_assets(storage, snapshot, dir)?
        };
    }
    if let Some(rollback) = rollback {
        // Source-font resolution must see exactly the migration assets the
        // eager loader exposes. These speculative copies belong to the request
        // rollback ledger until its document journal commits.
        crate::assets::publish_migrated_assets(storage, dir, &asset_copies, rollback)?;
    }
    let mut staged = crate::assets::fonts::FontBytes::new();
    for snapshot in std::iter::once(&mut project)
        .chain(history.undo.iter_mut())
        .chain(history.redo.iter_mut())
    {
        crate::assets::fonts::prepare_fonts(storage, dir, snapshot, config, &mut staged)?;
        crate::evaluated_scene::preflight_extended_fonts(snapshot, &staged)?;
    }
    let mut draft_updates = BTreeMap::new();
    for mut draft in retained_drafts {
        if draft.version == 1 {
            let base = std::iter::once(&project)
                .chain(history.undo.iter())
                .chain(history.redo.iter())
                .find(|p| p.revision == draft.base_revision)
                .unwrap_or(&project);
            prepare_draft_fonts(storage, dir, base, config, &mut draft, &mut staged, None)?;
            draft_updates.insert(
                draft.id.clone(),
                serde_json::to_vec(&draft).map_err(|_| {
                    CoreError::new(ErrorCode::InternalError, "cannot serialize migrated draft")
                })?,
            );
            changed = true;
        } else if let Some(catalog) = &draft.font_catalog {
            crate::fonts::validate_catalog(catalog)?;
            for step in draft.font_steps.iter().flatten() {
                for binding in step.values() {
                    crate::fonts::validate_binding(binding, catalog)?;
                }
            }
            for face in catalog.values() {
                crate::assets::fonts::managed_bytes(storage, dir, face)?;
            }
            let base = std::iter::once(&project)
                .chain(history.undo.iter())
                .chain(history.redo.iter())
                .find(|p| p.revision == draft.base_revision);
            // A draft with an evicted base remains stale. Its structural and
            // resource checks above still apply, but candidate replay requires
            // the matching revision, never the unrelated current project.
            let Some(base) = base else { continue };
            if schema_migrated
                || crate::find_extended_visual_edit_fields(&draft.operations)?.is_some()
                || crate::reject_extended_visual_fields(&serde_json::to_value(base)?).is_err()
            {
                let mut candidate = base.clone();
                validate_operations_against(&candidate, &draft.operations)?;
                materialize_font_draft(storage, dir, &mut candidate, &draft)?;
                crate::evaluated_scene::preflight_inherited_project(&candidate)?;
                let mut faces = staged.clone();
                for (hash, face) in catalog {
                    faces
                        .entry(hash.clone())
                        .or_insert(crate::assets::fonts::managed_bytes(storage, dir, face)?);
                }
                crate::evaluated_scene::preflight_extended_fonts(&candidate, &faces)?;
            }
        }
    }
    Ok(PreparedProject {
        project,
        history,
        fonts: staged,
        draft_updates,
        changed,
    })
}

fn prepare_draft_fonts(
    storage: &dyn Storage,
    dir: &Path,
    project: &Project,
    config: &crate::FontConfig,
    draft: &mut EditDraft,
    staged: &mut crate::assets::fonts::FontBytes,
    retained: Option<&crate::assets::fonts::DraftFontMatches>,
) -> Result<(), CoreError> {
    let mut candidate = project.clone();
    let mut catalog = draft.font_catalog.clone().unwrap_or_default();
    let mut steps = vec![];
    let mut audio_roots = std::collections::BTreeSet::new();
    for (index, operation) in draft.operations.iter().enumerate() {
        let (ids, _) =
            crate::timeline::apply_operation_in_batch(&mut candidate, operation.clone())?;
        audio_roots.extend(crate::assets::audio_event_roots_for_items(&candidate, &ids));
        let unresolved = candidate.clone();
        let mut inherited = BTreeMap::new();
        if let Some(matches) = retained {
            let step = matches.for_step(index, &candidate, operation)?;
            inherited = crate::assets::fonts::apply_retained_fonts(
                &mut candidate,
                operation,
                &catalog,
                &step,
            )?;
        } else if let Some(step) = draft.font_steps.as_ref().and_then(|s| s.get(index)) {
            crate::assets::fonts::apply_draft_bindings(&mut candidate, &catalog, step)?;
        }
        crate::assets::fonts::prepare_fonts(storage, dir, &mut candidate, config, staged)?;
        crate::assets::fonts::validate_resolved_component_fonts(&candidate, operation, &inherited)?;
        steps.push(crate::assets::fonts::draft_binding_step(
            &unresolved,
            &candidate,
        )?);
        catalog.extend(candidate.fonts.clone());
    }
    crate::validation::matte::validate_project(&candidate)?;
    crate::fonts::validate_catalog(&catalog)?;
    crate::evaluated_scene::preflight_inherited_project(&candidate)?;
    crate::evaluated_scene::preflight_extended_fonts(&candidate, staged)?;
    draft.version = DRAFT_VERSION;
    draft.font_catalog = Some(catalog);
    draft.font_steps = Some(steps);
    draft.audio_event_asset_ids =
        (!audio_roots.is_empty()).then(|| audio_roots.into_iter().collect());
    Ok(())
}

fn materialize_font_draft(
    storage: &dyn Storage,
    dir: &Path,
    project: &mut Project,
    draft: &EditDraft,
) -> Result<Vec<String>, CoreError> {
    let changed_ids = replay_font_draft(project, draft, |_, _| {})?;
    crate::assets::fonts::verify_project_fonts(storage, dir, project)?;
    Ok(changed_ids)
}

fn replay_font_draft(
    project: &mut Project,
    draft: &EditDraft,
    mut observe: impl FnMut(&Project, &EditOperation),
) -> Result<Vec<String>, CoreError> {
    let catalog = draft.font_catalog.as_ref().ok_or_else(|| {
        CoreError::new(
            ErrorCode::AssetIntegrityFailed,
            "draft font catalog is absent",
        )
    })?;
    let steps = draft
        .font_steps
        .as_ref()
        .filter(|s| s.len() == draft.operations.len())
        .ok_or_else(|| {
            CoreError::new(
                ErrorCode::AssetIntegrityFailed,
                "draft font steps are absent",
            )
        })?;
    let mut changed_ids = vec![];
    let mut audio_roots = std::collections::BTreeSet::new();
    for (operation, step) in draft.operations.iter().zip(steps) {
        let (ids, _) = crate::timeline::apply_operation_in_batch(project, operation.clone())?;
        audio_roots.extend(crate::assets::audio_event_roots_for_items(project, &ids));
        crate::assets::fonts::apply_draft_bindings(project, catalog, step)?;
        observe(project, operation);
        changed_ids.extend(ids);
    }
    crate::validation::matte::validate_project(project)?;
    if project.revision == draft.base_revision
        && draft.audio_event_asset_ids.as_deref().unwrap_or_default()
            != audio_roots.into_iter().collect::<Vec<_>>()
    {
        return Err(CoreError::new(
            ErrorCode::AssetIntegrityFailed,
            "draft captured audio event roots do not match replay",
        ));
    }
    Ok(changed_ids)
}

fn collect_asset_garbage(
    storage: &dyn Storage,
    faults: &PersistenceFaults,
    dir: &Path,
    project: &Project,
    history: &History,
) -> Vec<String> {
    let drafts = match read_all_drafts(storage, dir) {
        Ok(drafts) => drafts,
        Err(_) => return vec![ASSET_GC_FAILED.into()],
    };
    let asset_drafts = draft_asset_operations(&drafts);
    garbage_collect(storage, faults, dir, project, history, &asset_drafts)
}

fn draft_asset_operations(drafts: &[EditDraft]) -> Vec<DraftAssetOperations<'_>> {
    drafts
        .iter()
        .map(|draft| DraftAssetOperations {
            audio_event_asset_ids: draft.audio_event_asset_ids.as_deref(),
            font_catalog: draft.font_catalog.as_ref(),
            id: &draft.id,
            operations: &draft.operations,
        })
        .collect()
}

fn validate_single_draft_assets(project: &Project, draft: &EditDraft) -> Result<(), CoreError> {
    validate_draft_asset_references(
        project,
        &[DraftAssetOperations {
            audio_event_asset_ids: draft.audio_event_asset_ids.as_deref(),
            font_catalog: draft.font_catalog.as_ref(),
            id: &draft.id,
            operations: &draft.operations,
        }],
    )
}

fn finish_persistence(
    storage: &dyn Storage,
    faults: &PersistenceFaults,
    dir: &Path,
    project: &Project,
    history: &History,
    mut warnings: Vec<String>,
) -> Vec<String> {
    if !warnings
        .iter()
        .any(|warning| warning == PERSISTENCE_RECOVERY_PENDING)
    {
        warnings.extend(collect_asset_garbage(
            storage, faults, dir, project, history,
        ));
    }
    warnings
}

// Stage composition adoption until the complete mutation validates. Slot edits
// can fail on missing bindings/overrides after an otherwise valid migration.
fn requires_composition_staging(
    operations: &[crate::EditOperation],
) -> Result<bool, crate::CoreError> {
    Ok(operations.iter().any(|operation| {
        matches!(
            operation,
            crate::EditOperation::TimelineAddAudioEvent { .. }
                | crate::EditOperation::SoundEventRegister { .. }
                | crate::EditOperation::AudioBusSetRoute { .. }
                | crate::EditOperation::AudioBusSetDsp { .. }
                | crate::EditOperation::AudioBusSetDucking { .. }
                | crate::EditOperation::AudioMasterSetNormalization { .. }
                | crate::EditOperation::AudioTrackRoute { .. }
                | crate::EditOperation::ComponentCreate { .. }
                | crate::EditOperation::ComponentUpdate { .. }
                | crate::EditOperation::ComponentDefineSlots { .. }
                | crate::EditOperation::ComponentInstanceUpdate { .. }
                | crate::EditOperation::UpdateItem {
                    effects: Some(_),
                    ..
                }
        )
    }) || crate::find_mask_edit_fields(operations)?.is_some())
}

#[cfg(test)]
mod tests {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/support/slot_migration.rs"
    ));
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/support/font_migration.rs"
    ));
    use super::*;
    use crate::{
        DuckingSettings, Keyframe, KeyframeProperty, KeyframeValue, TextStyle, Transform,
        timeline::HISTORY_LIMIT, validation::validate_keyframes,
    };
    use tempfile::tempdir;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum StorageFailure {
        Lock,
        Create,
        List,
        Read,
        AtomicReplace,
        JournalAfterReplace,
        AssetCopyCorruption,
        DraftRemove,
        AssetClassification,
        CanonicalEscape,
        LinkedProjectEntry,
    }

    #[derive(Debug, Default)]
    struct FailingFacadeStorage {
        next: std::sync::Mutex<Option<StorageFailure>>,
        lock_calls: std::sync::atomic::AtomicUsize,
        read_calls: std::sync::atomic::AtomicUsize,
        list_calls: std::sync::atomic::AtomicUsize,
        file_probe_calls: std::sync::atomic::AtomicUsize,
    }

    impl FailingFacadeStorage {
        fn fail_next(&self, failure: StorageFailure) {
            *self.next.lock().unwrap() = Some(failure);
        }

        fn take(&self, failure: StorageFailure) -> bool {
            let mut next = self.next.lock().unwrap();
            if *next == Some(failure) {
                *next = None;
                true
            } else {
                false
            }
        }
    }

    impl Storage for FailingFacadeStorage {
        fn lock_exclusive(
            &self,
            dir: &Path,
        ) -> Result<Box<dyn crate::persistence::StorageLock>, CoreError> {
            self.lock_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if self.take(StorageFailure::Lock) {
                Err(CoreError::io(
                    "cannot lock project",
                    std::io::Error::other("injected lock failure"),
                ))
            } else {
                FileSystemStorage.lock_exclusive(dir)
            }
        }

        fn open_read(&self, path: &Path) -> std::io::Result<Box<dyn std::io::Read>> {
            FileSystemStorage.open_read(path)
        }

        fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
            self.read_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if self.take(StorageFailure::Read) {
                Err(std::io::Error::other("injected read failure"))
            } else {
                FileSystemStorage.read(path)
            }
        }

        fn list(&self, path: &Path) -> std::io::Result<Vec<PathBuf>> {
            self.list_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if self.take(StorageFailure::List) {
                Err(std::io::Error::other("injected list failure"))
            } else {
                FileSystemStorage.list(path)
            }
        }

        fn create_dir_all(&self, path: &Path) -> std::io::Result<()> {
            if self.take(StorageFailure::Create) {
                Err(std::io::Error::other("injected create failure"))
            } else {
                FileSystemStorage.create_dir_all(path)
            }
        }

        fn copy(&self, from: &Path, to: &Path) -> std::io::Result<u64> {
            let size = FileSystemStorage.copy(from, to)?;
            if self.take(StorageFailure::AssetCopyCorruption) {
                std::fs::write(to, b"changed after source hashing")?;
            }
            Ok(size)
        }

        fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
            FileSystemStorage.rename(from, to)
        }

        fn storage_path_is_file(&self, path: &Path) -> bool {
            self.file_probe_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            FileSystemStorage.storage_path_is_file(path)
        }

        fn storage_path_exists(&self, path: &Path) -> bool {
            FileSystemStorage.storage_path_exists(path)
        }

        fn entry_kind(&self, path: &Path) -> std::io::Result<StorageEntryKind> {
            if self.take(StorageFailure::LinkedProjectEntry) {
                Ok(StorageEntryKind::Symlink)
            } else if path.extension().is_some()
                && path
                    .components()
                    .any(|component| component.as_os_str() == "assets")
                && self.take(StorageFailure::AssetClassification)
            {
                Err(std::io::Error::other(
                    "injected asset classification failure",
                ))
            } else {
                FileSystemStorage.entry_kind(path)
            }
        }

        fn canonicalize_storage_path(&self, path: &Path) -> std::io::Result<PathBuf> {
            if self.take(StorageFailure::CanonicalEscape) {
                Ok(PathBuf::from("outside-project-root"))
            } else {
                FileSystemStorage.canonicalize_storage_path(path)
            }
        }

        fn atomic_replace(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
            if path
                .file_name()
                .is_some_and(|name| name == TRANSACTION_FILE)
                && self.take(StorageFailure::JournalAfterReplace)
            {
                FileSystemStorage.atomic_replace(path, bytes)?;
                Err(std::io::Error::other(
                    "injected journal sync failure after rename",
                ))
            } else if self.take(StorageFailure::AtomicReplace) {
                Err(std::io::Error::other("injected atomic replacement failure"))
            } else {
                FileSystemStorage.atomic_replace(path, bytes)
            }
        }

        fn remove_durable(&self, path: &Path) -> std::io::Result<()> {
            if path
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "drafts")
                && self.take(StorageFailure::DraftRemove)
            {
                Err(std::io::Error::other("injected draft removal failure"))
            } else {
                FileSystemStorage.remove_durable(path)
            }
        }
    }

    fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, CoreError> {
        crate::persistence::read_json(&FileSystemStorage, path)
    }

    fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), CoreError> {
        crate::persistence::write_json_atomic(&FileSystemStorage, path, value)
    }

    fn core() -> (EditorCore, tempfile::TempDir) {
        let root = tempdir().unwrap();
        let media = root.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let policy = PathPolicy::new(
            root.path().join("projects"),
            [&media],
            root.path().join("exports"),
        )
        .unwrap();
        (EditorCore::new(policy), root)
    }

    fn core_with_storage() -> (EditorCore, Arc<FailingFacadeStorage>, tempfile::TempDir) {
        let root = tempdir().unwrap();
        let media = root.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let policy = PathPolicy::new(
            root.path().join("projects"),
            [&media],
            root.path().join("exports"),
        )
        .unwrap();
        let storage = Arc::new(FailingFacadeStorage::default());
        (
            EditorCore::with_storage(policy, storage.clone()),
            storage,
            root,
        )
    }

    #[test]
    fn facade_storage_injects_lock_create_list_read_and_atomic_failures() {
        for (failure, expected_message) in [
            (StorageFailure::Create, "cannot create project assets"),
            (StorageFailure::Lock, "cannot lock project"),
            (StorageFailure::AtomicReplace, "cannot publish data"),
        ] {
            let (core, storage, _) = core_with_storage();
            storage.fail_next(failure);
            let error = core
                .create_project("Injected", ProjectSettings::default())
                .unwrap_err();
            assert_eq!(error.code, ErrorCode::InternalError);
            assert!(error.message.contains(expected_message));
        }

        let (core, storage, _) = core_with_storage();
        let created = core
            .create_project("Injected", ProjectSettings::default())
            .unwrap();
        storage.fail_next(StorageFailure::List);
        assert!(
            core.list_projects()
                .unwrap_err()
                .message
                .contains("cannot list projects")
        );
        storage.fail_next(StorageFailure::List);
        assert_eq!(
            core.get_project(&created.project_id).unwrap_err().code,
            ErrorCode::ProjectRecoveryFailed
        );
        storage.fail_next(StorageFailure::Read);
        assert!(
            core.get_project(&created.project_id)
                .unwrap_err()
                .message
                .contains("cannot read persisted JSON")
        );
    }

    #[test]
    fn facade_rejects_canonical_project_escape_before_lock_read_or_gc() {
        let (core, storage, _) = core_with_storage();
        let file_probes = storage
            .file_probe_calls
            .load(std::sync::atomic::Ordering::Relaxed);
        let locks = storage
            .lock_calls
            .load(std::sync::atomic::Ordering::Relaxed);
        let reads = storage
            .read_calls
            .load(std::sync::atomic::Ordering::Relaxed);
        let lists = storage
            .list_calls
            .load(std::sync::atomic::Ordering::Relaxed);

        storage.fail_next(StorageFailure::CanonicalEscape);
        let error = core.get_project("external-empty").unwrap_err();

        assert_eq!(error.code, ErrorCode::PathNotAllowed);
        assert_eq!(
            storage
                .file_probe_calls
                .load(std::sync::atomic::Ordering::Relaxed),
            file_probes
        );
        assert_eq!(
            storage
                .lock_calls
                .load(std::sync::atomic::Ordering::Relaxed),
            locks
        );
        assert_eq!(
            storage
                .read_calls
                .load(std::sync::atomic::Ordering::Relaxed),
            reads
        );
        assert_eq!(
            storage
                .list_calls
                .load(std::sync::atomic::Ordering::Relaxed),
            lists
        );
    }

    #[test]
    fn facade_preserves_project_not_found_for_an_ordinary_missing_directory() {
        let (core, _, _) = core_with_storage();

        assert_eq!(
            core.get_project("ordinary-missing").unwrap_err().code,
            ErrorCode::ProjectNotFound
        );
    }

    #[test]
    fn facade_skips_entries_classified_as_project_links() {
        let (core, storage, _) = core_with_storage();
        core.create_project("Linked", ProjectSettings::default())
            .unwrap();

        storage.fail_next(StorageFailure::LinkedProjectEntry);

        assert!(core.list_projects().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn linked_project_directories_are_not_listed_or_opened() {
        use std::os::unix::fs::symlink;

        let (core, root) = core();
        let created = core
            .create_project("Linked", ProjectSettings::default())
            .unwrap();
        let project_dir = root.path().join("projects").join(&created.project_id);
        let external_dir = root.path().join("external-project");
        std::fs::remove_dir_all(&project_dir).unwrap();
        std::fs::create_dir_all(&external_dir).unwrap();
        symlink(&external_dir, &project_dir).unwrap();

        assert!(core.list_projects().unwrap().is_empty());
        assert_eq!(
            core.get_project(&created.project_id).unwrap_err().code,
            ErrorCode::PathNotAllowed
        );
    }

    #[test]
    fn facade_storage_preserves_draft_cleanup_and_gc_warnings() {
        let (core, storage, _) = core_with_storage();
        let created = core
            .create_project("Injected", ProjectSettings::default())
            .unwrap();
        let draft = core
            .create_draft(
                &created.project_id,
                created.revision,
                vec![create_test_track()],
                None,
            )
            .unwrap();
        storage.fail_next(StorageFailure::DraftRemove);
        let committed = core
            .commit_draft(&created.project_id, &draft.id, created.revision)
            .unwrap();
        assert!(committed.warnings.contains(&DRAFT_CLEANUP_FAILED.into()));
        assert!(
            committed
                .warnings
                .contains(&PERSISTENCE_RECOVERY_PENDING.into())
        );

        let current = core.get_project(&created.project_id).unwrap();
        let project_dir = core.project_directory(&created.project_id).unwrap();
        std::fs::write(project_dir.join("assets/orphan.bin"), b"orphan").unwrap();
        storage.fail_next(StorageFailure::AssetClassification);
        let edited = core
            .edit(
                &created.project_id,
                current.revision,
                EditOperation::CreateTrack {
                    name: "GC warning".into(),
                    track_type: TrackType::Overlay,
                    index: None,
                    audio_role: AudioTrackRole::Unassigned,
                    ducking: None,
                },
            )
            .unwrap();
        assert!(edited.warnings.contains(&ASSET_GC_FAILED.into()));
    }

    fn set_persistence_fault(core: &EditorCore, phase: PersistencePhase) {
        core.persistence_faults.inject(phase);
    }

    #[test]
    fn audio_bus_routes_preserve_all_publication_fault_and_recovery_boundaries() {
        for draft_commit in [false, true] {
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let (core, _) = core();
                let id = core
                    .create_project("Bus recovery", ProjectSettings::default())
                    .unwrap()
                    .project_id;
                let operation: crate::EditOperation = serde_json::from_value(serde_json::json!({"operation":"audio_bus_set_route","busId":"music","outputBusId":"sfx"})).unwrap();
                let draft = core
                    .create_draft(&id, 0, vec![operation.clone()], None)
                    .unwrap();
                let dir = core.project_directory(&id).unwrap();
                let mut legacy = serde_json::to_value(core.get_project(&id).unwrap()).unwrap();
                legacy["schemaVersion"] = serde_json::json!(38);
                legacy.as_object_mut().unwrap().remove("narrationManifests");
                legacy.as_object_mut().unwrap().remove("audioBuses");
                legacy.as_object_mut().unwrap().remove("soundDefinitions");
                std::fs::write(
                    project_path(&dir),
                    serde_json::to_vec_pretty(&legacy).unwrap(),
                )
                .unwrap();
                let before = project_file_bytes(&dir);
                let apply = || {
                    if draft_commit {
                        core.commit_draft(&id, &draft.id, 0)
                    } else {
                        core.edit(&id, 0, operation.clone())
                    }
                };
                set_persistence_fault(&core, phase);
                let result = apply();
                if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert_eq!(
                        result.unwrap_err().code,
                        ErrorCode::InternalError,
                        "{phase:?}, draft={draft_commit}"
                    );
                    assert_eq!(
                        project_file_bytes(&dir),
                        before,
                        "{phase:?}, draft={draft_commit}"
                    );
                    assert!(!transaction_path(&dir).exists());
                    apply().unwrap();
                } else {
                    assert_eq!(
                        result.unwrap().revision,
                        1,
                        "{phase:?}, draft={draft_commit}"
                    );
                }
                let reopened = EditorCore::new(core.paths().clone());
                let current = reopened.get_project(&id).unwrap();
                assert_eq!(current.revision, 1);
                assert_eq!(current.schema_version, PROJECT_SCHEMA_VERSION);
                assert_eq!(current.audio_buses[1].output_bus_id.as_deref(), Some("sfx"));
                assert!(!transaction_path(&dir).exists());
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert_eq!(history.undo.len(), 1);
                assert!(
                    history
                        .undo
                        .iter()
                        .chain(&history.redo)
                        .all(|project| project.audio_buses.len() == 4
                            && project.schema_version == PROJECT_SCHEMA_VERSION)
                );
                reopened.undo(&id, 1).unwrap();
                assert_eq!(
                    reopened.get_project(&id).unwrap().audio_buses,
                    crate::default_audio_buses()
                );
                reopened.redo(&id, 2).unwrap();
                assert_eq!(
                    reopened.get_project(&id).unwrap().audio_buses,
                    current.audio_buses
                );
                let stable = project_file_bytes(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
            }
        }
    }

    #[test]
    fn sound_definitions_preserve_all_publication_fault_and_recovery_boundaries() {
        for draft_commit in [false, true] {
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let (core, root) = core();
                let id = core
                    .create_project("Sound definition recovery", ProjectSettings::default())
                    .unwrap()
                    .project_id;
                let asset_id = import_test_audio(&core, &root, &id, 0, "registered.wav");
                let operation = crate::EditOperation::SoundEventRegister {
                    event: "impact".into(),
                    variant_asset_ids: vec![asset_id.clone()],
                    default_gain_db: -3.0,
                    bus_id: "sfx".into(),
                    variant_seed: 42,
                };
                let draft = core
                    .create_draft(&id, 1, vec![operation.clone()], None)
                    .unwrap();
                let dir = core.project_directory(&id).unwrap();
                let mut legacy = serde_json::to_value(core.get_project(&id).unwrap()).unwrap();
                legacy["schemaVersion"] = serde_json::json!(39);
                legacy.as_object_mut().unwrap().remove("narrationManifests");
                legacy.as_object_mut().unwrap().remove("soundDefinitions");
                std::fs::write(
                    project_path(&dir),
                    serde_json::to_vec_pretty(&legacy).unwrap(),
                )
                .unwrap();
                let before = project_file_bytes(&dir);
                let apply = || {
                    if draft_commit {
                        core.commit_draft(&id, &draft.id, 1)
                    } else {
                        core.edit(&id, 1, operation.clone())
                    }
                };
                set_persistence_fault(&core, phase);
                let result = apply();
                if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert_eq!(
                        result.unwrap_err().code,
                        ErrorCode::InternalError,
                        "{phase:?}, draft={draft_commit}"
                    );
                    assert_eq!(
                        project_file_bytes(&dir),
                        before,
                        "{phase:?}, draft={draft_commit}"
                    );
                    assert!(!transaction_path(&dir).exists());
                    apply().unwrap();
                } else {
                    assert_eq!(
                        result.unwrap().revision,
                        2,
                        "{phase:?}, draft={draft_commit}"
                    );
                }
                let reopened = EditorCore::new(core.paths().clone());
                let current = reopened.get_project(&id).unwrap();
                assert_eq!(current.revision, 2);
                assert_eq!(current.schema_version, PROJECT_SCHEMA_VERSION);
                assert_eq!(current.audio_buses, crate::default_audio_buses());
                assert_eq!(current.sound_definitions.len(), 1);
                assert_eq!(
                    current.sound_definitions[0].variant_asset_ids,
                    vec![asset_id.clone()]
                );
                assert_eq!(
                    current
                        .resolve_sound_event_variant("impact", None)
                        .unwrap()
                        .asset
                        .id,
                    asset_id
                );
                assert!(!transaction_path(&dir).exists());
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert_eq!(history.undo.len(), 2);
                assert!(
                    history
                        .undo
                        .iter()
                        .chain(&history.redo)
                        .all(|project| project.audio_buses.len() == 4
                            && project.schema_version == PROJECT_SCHEMA_VERSION)
                );
                reopened.undo(&id, 2).unwrap();
                assert_eq!(reopened.get_project(&id).unwrap().sound_definitions, vec![]);
                reopened.redo(&id, 3).unwrap();
                assert_eq!(
                    reopened.get_project(&id).unwrap().sound_definitions,
                    current.sound_definitions
                );
                let stable = project_file_bytes(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
            }
        }
    }

    #[test]
    fn semantic_audio_events_preserve_all_publication_fault_and_recovery_boundaries() {
        for draft_commit in [false, true] {
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let (core, root) = core();
                let id = core
                    .create_project("Audio event recovery", ProjectSettings::default())
                    .unwrap()
                    .project_id;
                let asset = import_test_audio(&core, &root, &id, 0, "event.wav");
                core.edit(
                    &id,
                    1,
                    crate::EditOperation::SoundEventRegister {
                        event: "impact".into(),
                        variant_asset_ids: vec![asset.clone()],
                        default_gain_db: -6.0,
                        bus_id: "sfx".into(),
                        variant_seed: 0,
                    },
                )
                .unwrap();
                let project = core.get_project(&id).unwrap();
                let track = project.tracks[2].id.clone();
                let operation:crate::EditOperation=serde_json::from_value(serde_json::json!({"operation":"timeline_add_audio_event","scope":"root","trackId":track,"event":"impact","at":{"type":"milliseconds","valueMs":100},"durationMs":500,"gainDb":-3})).unwrap();
                let draft = core
                    .create_draft(&id, 2, vec![operation.clone()], None)
                    .unwrap();
                let dir = core.project_directory(&id).unwrap();
                let mut history: History = read_json(&history_path(&dir)).unwrap();
                for retained in history.undo.iter_mut().chain(&mut history.redo) {
                    retained.schema_version = 40;
                }
                std::fs::write(
                    history_path(&dir),
                    serde_json::to_vec_pretty(&history).unwrap(),
                )
                .unwrap();
                let before = project_file_bytes(&dir);
                let apply = || {
                    if draft_commit {
                        core.commit_draft(&id, &draft.id, 2)
                    } else {
                        core.edit(&id, 2, operation.clone())
                    }
                };
                set_persistence_fault(&core, phase);
                let result = apply();
                if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert_eq!(
                        result.unwrap_err().code,
                        ErrorCode::InternalError,
                        "{phase:?}/{draft_commit}"
                    );
                    assert_eq!(project_file_bytes(&dir), before, "{phase:?}/{draft_commit}");
                    assert!(!transaction_path(&dir).exists());
                    apply().unwrap();
                } else {
                    assert_eq!(result.unwrap().revision, 3, "{phase:?}/{draft_commit}");
                }
                let reopened = EditorCore::new(core.paths().clone());
                let current = reopened.get_project(&id).unwrap();
                assert_eq!(current.schema_version, PROJECT_SCHEMA_VERSION);
                assert_eq!(current.revision, 3);
                let TimelineItem::Media(media) = &current.tracks[2].items[0] else {
                    panic!("event missing")
                };
                assert_eq!(media.asset_id, asset);
                let provenance = media.audio_event.as_ref().unwrap();
                assert_eq!(
                    (provenance.default_gain_db, provenance.gain_db),
                    (-6.0, -3.0)
                );
                assert_eq!(current.sound_definitions, project.sound_definitions);
                assert_eq!(current.audio_buses, project.audio_buses);
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert!(
                    history
                        .undo
                        .iter()
                        .chain(&history.redo)
                        .all(|snapshot| snapshot.schema_version == PROJECT_SCHEMA_VERSION)
                );
                reopened.undo(&id, 3).unwrap();
                assert!(
                    reopened.get_project(&id).unwrap().tracks[2]
                        .items
                        .is_empty()
                );
                reopened.redo(&id, 4).unwrap();
                assert_eq!(
                    serde_json::to_value(&reopened.get_project(&id).unwrap().tracks).unwrap(),
                    serde_json::to_value(&current.tracks).unwrap()
                );
                assert!(!transaction_path(&dir).exists());
                let stable = project_file_bytes(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
            }
        }
    }

    #[test]
    fn audio_bus_dsp_preserves_all_publication_fault_and_recovery_boundaries() {
        for draft_commit in [false, true] {
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let (core, _root) = core();
                let id = core
                    .create_project("DSP recovery", ProjectSettings::default())
                    .unwrap()
                    .project_id;
                let operation:crate::EditOperation=serde_json::from_str(r#"{"operation":"audio_bus_set_dsp","busId":"music","dsp":{"gainDb":-6,"pan":-0.5,"eq":[],"compressor":null}}"#).unwrap();
                let draft = core
                    .create_draft(&id, 0, vec![operation.clone()], None)
                    .unwrap();
                let dir = core.project_directory(&id).unwrap();
                let mut old: Project = read_json(&project_path(&dir)).unwrap();
                old.schema_version = 41;
                std::fs::write(project_path(&dir), serde_json::to_vec_pretty(&old).unwrap())
                    .unwrap();
                std::fs::write(
                    history_path(&dir),
                    serde_json::to_vec_pretty(&History {
                        undo: vec![old.clone()],
                        redo: vec![old.clone()],
                    })
                    .unwrap(),
                )
                .unwrap();
                let before = project_file_bytes(&dir);
                let apply = || {
                    if draft_commit {
                        core.commit_draft(&id, &draft.id, 0)
                    } else {
                        core.edit(&id, 0, operation.clone())
                    }
                };
                set_persistence_fault(&core, phase);
                let result = apply();
                if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert_eq!(
                        result.unwrap_err().code,
                        ErrorCode::InternalError,
                        "{phase:?}/{draft_commit}"
                    );
                    assert_eq!(project_file_bytes(&dir), before, "{phase:?}/{draft_commit}");
                    assert!(!transaction_path(&dir).exists());
                    apply().unwrap();
                } else {
                    assert_eq!(result.unwrap().revision, 1, "{phase:?}/{draft_commit}");
                }
                let reopened = EditorCore::new(core.paths().clone());
                let current = reopened.get_project(&id).unwrap();
                assert_eq!(current.schema_version, PROJECT_SCHEMA_VERSION);
                assert_eq!(current.revision, 1);
                let expected = match &operation {
                    crate::EditOperation::AudioBusSetDsp { dsp, .. } => dsp,
                    _ => unreachable!(),
                };
                assert_eq!(current.audio_buses[1].dsp.as_ref(), Some(expected));
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert!(
                    history
                        .undo
                        .iter()
                        .chain(&history.redo)
                        .all(|p| p.schema_version == PROJECT_SCHEMA_VERSION)
                );
                assert!(!transaction_path(&dir).exists());
                reopened.undo(&id, 1).unwrap();
                assert!(
                    reopened.get_project(&id).unwrap().audio_buses[1]
                        .dsp
                        .is_none()
                );
                reopened.redo(&id, 2).unwrap();
                assert_eq!(
                    reopened.get_project(&id).unwrap().audio_buses[1]
                        .dsp
                        .as_ref(),
                    Some(expected)
                );
                let stable = project_file_bytes(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
            }
        }
    }

    #[test]
    fn audio_bus_ducking_preserves_all_publication_fault_and_recovery_boundaries() {
        for draft_commit in [false, true] {
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let (core, _root) = core();
                let id = core
                    .create_project("Ducking recovery", ProjectSettings::default())
                    .unwrap()
                    .project_id;
                let operation:crate::EditOperation=serde_json::from_str(r#"{"operation":"audio_bus_set_ducking","busId":"music","ducking":{"enabled":true,"sourceBusId":"voiceover","gain":0.25,"attackMs":100,"releaseMs":200}}"#).unwrap();
                let draft = core
                    .create_draft(&id, 0, vec![operation.clone()], None)
                    .unwrap();
                let dir = core.project_directory(&id).unwrap();
                let mut old: Project = read_json(&project_path(&dir)).unwrap();
                old.schema_version = 42;
                std::fs::write(project_path(&dir), serde_json::to_vec_pretty(&old).unwrap())
                    .unwrap();
                std::fs::write(
                    history_path(&dir),
                    serde_json::to_vec_pretty(&History {
                        undo: vec![old.clone()],
                        redo: vec![old.clone()],
                    })
                    .unwrap(),
                )
                .unwrap();
                let before = project_file_bytes(&dir);
                let apply = || {
                    if draft_commit {
                        core.commit_draft(&id, &draft.id, 0)
                    } else {
                        core.edit(&id, 0, operation.clone())
                    }
                };
                set_persistence_fault(&core, phase);
                let result = apply();
                if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert_eq!(
                        result.unwrap_err().code,
                        ErrorCode::InternalError,
                        "{phase:?}/{draft_commit}"
                    );
                    assert_eq!(project_file_bytes(&dir), before, "{phase:?}/{draft_commit}");
                    assert!(!transaction_path(&dir).exists());
                    apply().unwrap();
                } else {
                    assert_eq!(result.unwrap().revision, 1, "{phase:?}/{draft_commit}");
                }
                let reopened = EditorCore::new(core.paths().clone());
                let current = reopened.get_project(&id).unwrap();
                assert_eq!(current.schema_version, PROJECT_SCHEMA_VERSION);
                assert_eq!(current.revision, 1);
                let expected = match &operation {
                    crate::EditOperation::AudioBusSetDucking { ducking, .. } => ducking,
                    _ => unreachable!(),
                };
                assert_eq!(current.audio_buses[1].ducking.as_ref(), Some(expected));
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert!(
                    history
                        .undo
                        .iter()
                        .chain(&history.redo)
                        .all(|p| p.schema_version == PROJECT_SCHEMA_VERSION)
                );
                assert!(!transaction_path(&dir).exists());
                reopened.undo(&id, 1).unwrap();
                assert!(
                    reopened.get_project(&id).unwrap().audio_buses[1]
                        .ducking
                        .is_none()
                );
                reopened.redo(&id, 2).unwrap();
                assert_eq!(
                    reopened.get_project(&id).unwrap().audio_buses[1]
                        .ducking
                        .as_ref(),
                    Some(expected)
                );
                let stable = project_file_bytes(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
            }
        }
    }

    #[test]
    fn master_normalization_preserves_all18_publication_fault_and_recovery_boundaries() {
        for draft_commit in [false, true] {
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let (core, _root) = core();
                let id = core
                    .create_project("Normalization recovery", ProjectSettings::default())
                    .unwrap()
                    .project_id;
                let operation: crate::EditOperation = serde_json::from_value(
                    serde_json::from_str::<serde_json::Value>(include_str!(
                        "../../../contracts/master-normalization-v1.json"
                    ))
                    .unwrap()["input"]
                        .clone(),
                )
                .unwrap();
                let draft = core
                    .create_draft(&id, 0, vec![operation.clone()], None)
                    .unwrap();
                let dir = core.project_directory(&id).unwrap();
                let mut old: Project = read_json(&project_path(&dir)).unwrap();
                old.schema_version = 43;
                std::fs::write(project_path(&dir), serde_json::to_vec_pretty(&old).unwrap())
                    .unwrap();
                std::fs::write(
                    history_path(&dir),
                    serde_json::to_vec_pretty(&History {
                        undo: vec![old.clone()],
                        redo: vec![old.clone()],
                    })
                    .unwrap(),
                )
                .unwrap();
                let before = project_file_bytes(&dir);
                let apply = || {
                    if draft_commit {
                        core.commit_draft(&id, &draft.id, 0)
                    } else {
                        core.edit(&id, 0, operation.clone())
                    }
                };
                set_persistence_fault(&core, phase);
                let result = apply();
                if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert_eq!(
                        result.unwrap_err().code,
                        ErrorCode::InternalError,
                        "{phase:?}/{draft_commit}"
                    );
                    assert_eq!(project_file_bytes(&dir), before, "{phase:?}/{draft_commit}");
                    assert!(!transaction_path(&dir).exists());
                    apply().unwrap();
                } else {
                    assert_eq!(result.unwrap().revision, 1, "{phase:?}/{draft_commit}");
                }
                let reopened = EditorCore::new(core.paths().clone());
                let current = reopened.get_project(&id).unwrap();
                assert_eq!(current.schema_version, PROJECT_SCHEMA_VERSION);
                assert_eq!(current.revision, 1);
                let expected = match &operation {
                    crate::EditOperation::AudioMasterSetNormalization { normalization } => {
                        normalization
                    }
                    _ => unreachable!(),
                };
                assert_eq!(current.master_normalization.as_ref(), Some(expected));
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert!(
                    history
                        .undo
                        .iter()
                        .chain(&history.redo)
                        .all(|p| p.schema_version == PROJECT_SCHEMA_VERSION)
                );
                assert!(!transaction_path(&dir).exists());
                reopened.undo(&id, 1).unwrap();
                assert!(
                    reopened
                        .get_project(&id)
                        .unwrap()
                        .master_normalization
                        .is_none()
                );
                reopened.redo(&id, 2).unwrap();
                assert_eq!(
                    reopened
                        .get_project(&id)
                        .unwrap()
                        .master_normalization
                        .as_ref(),
                    Some(expected)
                );
                let stable = project_file_bytes(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
            }
        }
    }

    #[test]
    fn font_resolution_rejects_storage_reported_symlink_escape() {
        let (core, storage, root) = core_with_storage();
        let id = core
            .create_project("Font escape", ProjectSettings::default())
            .unwrap()
            .project_id;
        let mut project = core.get_project(&id).unwrap();
        let operation = serde_json::from_value(serde_json::json!({"operation":"add_text","trackId":project.tracks[1].id,"text":"x","fontPath":"font.ttf","fontSize":24,"color":"#ffffff","startMs":0,"durationMs":1000,"transform":{"positionX":0,"positionY":0,"scale":1,"opacity":1}})).unwrap();
        apply_operation(&mut project, operation).unwrap();
        let dir = core.project_directory(&id).unwrap();
        storage.fail_next(StorageFailure::CanonicalEscape);
        let error = crate::assets::fonts::prepare_fonts(
            storage.as_ref(),
            &dir,
            &mut project,
            &crate::FontConfig {
                roots: vec![root.path().join("media")],
                default_path: None,
            },
            &mut Default::default(),
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::PathNotAllowed);
        assert!(core.get_project(&id).unwrap().fonts.is_empty());
    }

    fn preset_legacy_resource_fixture(core: &EditorCore) -> (String, String, PathBuf) {
        let id = core
            .create_project("Preset migration", ProjectSettings::default())
            .unwrap()
            .project_id;
        let base = core.get_project(&id).unwrap();
        let text: EditOperation = serde_json::from_value(serde_json::json!({
            "operation":"add_text","trackId":base.tracks[1].id,"text":"fresh staged font",
            "fontSize":24,"color":"#ffffff","startMs":0,"durationMs":1000,
            "transform":{"positionX":0,"positionY":0,"scale":1,"opacity":1}
        }))
        .unwrap();
        let draft = core.create_draft(&id, 0, vec![text.clone()], None).unwrap();
        let mut project = base.clone();
        apply_operation(&mut project, text).unwrap();
        let (ids, _) = apply_operation(
            &mut project,
            serde_json::from_value(serde_json::json!({
                "operation":"add_rectangle","trackId":base.tracks[1].id,"startMs":0,
                "durationMs":1000,"width":32,"height":32,"color":"#ff0000",
                "transform":{"positionX":0,"positionY":0,"scale":1,"opacity":1}
            }))
            .unwrap(),
        )
        .unwrap();
        let component_track = project.tracks[1].clone();
        apply_operation(
            &mut project,
            serde_json::from_value(serde_json::json!({
                "operation":"component_create","name":"Retained legacy text and rectangle",
                "width":64,"height":64,"durationMs":1000,"tracks":[component_track]
            }))
            .unwrap(),
        )
        .unwrap();
        project.revision = 1;
        let dir = core.project_directory(&id).unwrap();
        std::fs::write(dir.join("assets/legacy.bin"), b"legacy asset bytes").unwrap();
        let mut legacy = serde_json::to_value(project).unwrap();
        legacy["schemaVersion"] = serde_json::json!(18);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        clear_legacy_font_fields(&mut legacy);
        legacy["assets"] = serde_json::json!([{
            "id":"legacy-asset","mediaType":"image","fileName":"legacy.bin",
            "projectRelativePath":"assets/legacy.bin","hasAudio":false
        }]);
        let mut old_base = serde_json::to_value(base).unwrap();
        old_base["schemaVersion"] = serde_json::json!(18);
        old_base
            .as_object_mut()
            .unwrap()
            .remove("narrationManifests");
        old_base.as_object_mut().unwrap().remove("audioBuses");
        old_base.as_object_mut().unwrap().remove("soundDefinitions");
        clear_legacy_font_fields(&mut old_base);
        write_json_atomic(&project_path(&dir), &legacy).unwrap();
        write_json_atomic(
            &history_path(&dir),
            &serde_json::json!({"undo":[old_base],"redo":[legacy]}),
        )
        .unwrap();
        let mut old_draft = serde_json::to_value(&draft).unwrap();
        old_draft["version"] = serde_json::json!(1);
        old_draft.as_object_mut().unwrap().remove("fontCatalog");
        old_draft.as_object_mut().unwrap().remove("fontSteps");
        write_json_atomic(&draft_path(&dir, &draft.id).unwrap(), &old_draft).unwrap();
        for entry in std::fs::read_dir(dir.join("fonts")).unwrap() {
            std::fs::remove_file(entry.unwrap().path()).unwrap();
        }
        std::fs::write(dir.join("fonts/preexisting.bin"), b"preserve before commit").unwrap();
        (id, ids[0].clone(), dir)
    }

    fn preset_edit(item: &str, version: u32) -> EditOperation {
        serde_json::from_value(serde_json::json!({"operation":"apply_animation_preset",
            "itemId":item,"presetId":"scalar_tween","presetVersion":version,
            "parameters":{"property":"transform.opacity","startMs":0,"durationMs":400,
                "from":0,"to":1,"curve":"linear"}}))
        .unwrap()
    }

    fn project_file_bytes(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn visit(dir: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    visit(&path, files);
                } else {
                    files.insert(path.clone(), std::fs::read(path).unwrap());
                }
            }
        }
        let mut files = BTreeMap::new();
        visit(dir, &mut files);
        files
    }

    #[test]
    fn rejected_legacy_presets_stage_assets_fonts_history_and_drafts_without_writes() {
        let (core, _) = core();
        let (id, item, dir) = preset_legacy_resource_fixture(&core);
        let before = project_file_bytes(&dir);
        for (revision, operation, code) in [
            (1, preset_edit(&item, 2), ErrorCode::InvalidArgument),
            (0, preset_edit(&item, 1), ErrorCode::RevisionConflict),
            (1, preset_edit("missing", 1), ErrorCode::ItemNotFound),
        ] {
            assert_eq!(core.edit(&id, revision, operation).unwrap_err().code, code);
            assert_eq!(project_file_bytes(&dir), before);
        }
        let batch = vec![preset_edit(&item, 1), preset_edit(&item, 1)];
        assert_eq!(
            core.edit_batch(&id, 1, batch).unwrap_err().code,
            ErrorCode::InvalidArgument
        );
        assert_eq!(project_file_bytes(&dir), before);
    }

    #[test]
    fn preset_migration_publication_preserves_precommit_and_recovery_semantics() {
        for phase in [
            PersistencePhase::BeforeFontPublish,
            PersistencePhase::AfterFontPublish,
            PersistencePhase::BeforeJournal,
            PersistencePhase::AfterJournal,
            PersistencePhase::AfterProject,
            PersistencePhase::AfterHistory,
            PersistencePhase::AfterDraftUpdates,
            PersistencePhase::AfterDraftCleanup,
            PersistencePhase::AfterJournalCleanup,
        ] {
            let (core, _) = core();
            let (id, item, dir) = preset_legacy_resource_fixture(&core);
            let before = project_file_bytes(&dir);
            set_persistence_fault(&core, phase);
            let edited = core.edit(&id, 1, preset_edit(&item, 1));
            if matches!(
                phase,
                PersistencePhase::BeforeFontPublish
                    | PersistencePhase::AfterFontPublish
                    | PersistencePhase::BeforeJournal
            ) {
                assert_eq!(
                    edited.unwrap_err().code,
                    ErrorCode::InternalError,
                    "{phase:?}"
                );
                assert_eq!(project_file_bytes(&dir), before, "{phase:?}");
                assert!(!transaction_path(&dir).exists());
                core.edit(&id, 1, preset_edit(&item, 1)).unwrap();
            } else {
                assert_eq!(edited.unwrap().revision, 2);
            }
            let reopened = EditorCore::new(core.paths().clone());
            let current = reopened.get_project(&id).unwrap();
            assert_eq!(current.revision, 2, "{phase:?}");
            assert_eq!(current.schema_version, PROJECT_SCHEMA_VERSION);
            crate::assets::fonts::verify_project_fonts(&FileSystemStorage, &dir, &current).unwrap();
            let history: History = read_json(&history_path(&dir)).unwrap();
            assert!(
                history
                    .undo
                    .iter()
                    .chain(&history.redo)
                    .all(|p| p.schema_version == PROJECT_SCHEMA_VERSION)
            );
            let drafts = read_all_drafts(&FileSystemStorage, &dir).unwrap();
            assert_eq!(drafts[0].version, 2);
            assert!(!transaction_path(&dir).exists());
            reopened.undo(&id, 2).unwrap();
            reopened.redo(&id, 3).unwrap();
            assert_eq!(reopened.get_project(&id).unwrap().revision, 4);
        }
    }

    #[test]
    fn schema29_pack_publication_faults_preserve_complete_generations() {
        for phase in [
            PersistencePhase::BeforeFontPublish,
            PersistencePhase::AfterFontPublish,
            PersistencePhase::BeforeJournal,
            PersistencePhase::AfterJournal,
            PersistencePhase::AfterProject,
            PersistencePhase::AfterHistory,
            PersistencePhase::AfterDraftUpdates,
            PersistencePhase::AfterDraftCleanup,
            PersistencePhase::AfterJournalCleanup,
        ] {
            let (core, _) = core();
            let (id, item, dir) = preset_legacy_resource_fixture(&core);
            core.get_project(&id).unwrap();
            let mut current: Project = read_json(&project_path(&dir)).unwrap();
            let mut history: History = read_json(&history_path(&dir)).unwrap();
            current.schema_version = 29;
            current.audio_buses.clear();
            for snapshot in history.undo.iter_mut().chain(&mut history.redo) {
                snapshot.schema_version = 29;
                snapshot.audio_buses.clear();
            }
            std::fs::write(project_path(&dir), serde_json::to_vec(&current).unwrap()).unwrap();
            std::fs::write(history_path(&dir), serde_json::to_vec(&history).unwrap()).unwrap();
            let fixture: serde_json::Value = serde_json::from_str(include_str!(
                "../../../contracts/initial-motion-preset-pack-v1.json"
            ))
            .unwrap();
            let edit:EditOperation=serde_json::from_value(serde_json::json!({"operation":"apply_animation_preset","itemId":item,"presetId":"impact_slam","presetVersion":1,"parameters":fixture["presets"][0]["parameters"]})).unwrap();
            let before = project_file_bytes(&dir);
            set_persistence_fault(&core, phase);
            let result = core.edit(&id, 1, edit.clone());
            if matches!(
                phase,
                PersistencePhase::BeforeFontPublish
                    | PersistencePhase::AfterFontPublish
                    | PersistencePhase::BeforeJournal
            ) {
                assert_eq!(
                    result.unwrap_err().code,
                    ErrorCode::InternalError,
                    "{phase:?}"
                );
                assert_eq!(project_file_bytes(&dir), before, "{phase:?}");
                core.edit(&id, 1, edit).unwrap();
            } else {
                assert_eq!(result.unwrap().revision, 2, "{phase:?}");
            }
            let reopened = EditorCore::new(core.paths().clone());
            let saved = reopened.get_project(&id).unwrap();
            assert_eq!(saved.schema_version, PROJECT_SCHEMA_VERSION);
            assert_eq!(saved.revision, 2);
            assert_eq!(
                serde_json::to_value(
                    &saved
                        .find_item(&item)
                        .unwrap()
                        .visual_properties()
                        .animation_preset_provenance
                )
                .unwrap(),
                fixture["presets"][0]["expectedProvenance"]
            );
            let history: History = read_json(&history_path(&dir)).unwrap();
            assert!(
                history
                    .undo
                    .iter()
                    .chain(&history.redo)
                    .all(|p| p.schema_version == PROJECT_SCHEMA_VERSION)
            );
            crate::assets::fonts::verify_project_fonts(&FileSystemStorage, &dir, &saved).unwrap();
            assert!(!transaction_path(&dir).exists());
            reopened.undo(&id, 2).unwrap();
            reopened.redo(&id, 3).unwrap();
            assert_eq!(reopened.get_project(&id).unwrap().revision, 4);
        }
    }

    #[test]
    fn preset_asset_staging_preserves_explicit_and_default_font_selection_failures() {
        for use_default in [false, true] {
            let (mut core, _) = core();
            let (id, item, dir) = preset_legacy_resource_fixture(&core);
            let project: Project = read_json(&project_path(&dir)).unwrap();
            let text = project.tracks[1].items[0].id().to_owned();
            let digest =
                crate::assets::hash_file(&FileSystemStorage, &dir.join("assets/legacy.bin"))
                    .unwrap()
                    .0;
            let future = dir.join(crate::assets::hash_relative_path(&digest));
            core.font_config.roots = vec![dir.clone()];
            if use_default {
                core.font_config.default_path = Some(future.clone());
            }
            let before = project_file_bytes(&dir);
            let error = if use_default {
                core.edit(&id, 1, preset_edit(&item, 1)).unwrap_err()
            } else {
                core.edit_batch(
                    &id,
                    1,
                    vec![
                        serde_json::from_value(serde_json::json!({"operation":"update_item",
                        "itemId":text,"fontPath":future}))
                        .unwrap(),
                        preset_edit(&item, 1),
                    ],
                )
                .unwrap_err()
            };
            assert_eq!(error.code, ErrorCode::DependencyUnavailable);
            assert_eq!(error.message, "font filename needs extension");
            assert_eq!(project_file_bytes(&dir), before);
            assert!(!future.exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn preset_rollback_preserves_dangling_asset_and_font_destination_links() {
        use std::os::unix::fs::symlink;
        for is_font in [false, true] {
            let (core, _) = core();
            let (id, item, dir) = preset_legacy_resource_fixture(&core);
            let mut project: Project = read_json(&project_path(&dir)).unwrap();
            let mut history: History = read_json(&history_path(&dir)).unwrap();
            migrate_project_documents(&mut project, &mut history).unwrap();
            crate::assets::prepare_project_assets(
                &FileSystemStorage,
                &mut project,
                &dir,
                &mut Vec::new(),
            )
            .unwrap();
            crate::assets::fonts::prepare_fonts(
                &FileSystemStorage,
                &dir,
                &mut project,
                &core.font_config,
                &mut Default::default(),
            )
            .unwrap();
            let relative = if is_font {
                project.fonts.values().next().unwrap().relative_path.clone()
            } else {
                project.assets[0].project_relative_path.clone()
            };
            let path = dir.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let before = project_file_bytes(&dir);
            let missing = dir.join("missing-destination");
            symlink(&missing, &path).unwrap();
            assert_eq!(
                core.edit(&id, 1, preset_edit(&item, 2)).unwrap_err().code,
                if is_font {
                    ErrorCode::InvalidArgument
                } else {
                    ErrorCode::AssetIntegrityFailed
                }
            );
            assert_eq!(std::fs::read_link(&path).unwrap(), missing);
            assert_eq!(
                core.edit(&id, 1, preset_edit(&item, 1)).unwrap_err().code,
                ErrorCode::AssetIntegrityFailed
            );
            assert_eq!(std::fs::read_link(&path).unwrap(), missing);
            std::fs::remove_file(path).unwrap();
            assert_eq!(project_file_bytes(&dir), before);
        }
    }

    #[test]
    fn preset_resource_copy_and_font_write_errors_remove_only_uncommitted_bytes() {
        for (fault, expected) in [
            (
                StorageFailure::AssetCopyCorruption,
                ErrorCode::AssetIntegrityFailed,
            ),
            (StorageFailure::AtomicReplace, ErrorCode::InternalError),
        ] {
            let (core, storage, _) = core_with_storage();
            let (id, item, dir) = preset_legacy_resource_fixture(&core);
            let before = project_file_bytes(&dir);
            storage.fail_next(fault);
            assert_eq!(
                core.edit(&id, 1, preset_edit(&item, 1)).unwrap_err().code,
                expected
            );
            assert_eq!(project_file_bytes(&dir), before, "{fault:?}");
            assert!(!transaction_path(&dir).exists());
            let accepted = core.edit(&id, 1, preset_edit(&item, 1)).unwrap();
            assert_eq!(accepted.revision, 2);
        }
    }

    #[test]
    fn preset_journal_sync_error_after_rename_keeps_committed_resources_for_recovery() {
        let (core, storage, _) = core_with_storage();
        let (id, item, dir) = preset_legacy_resource_fixture(&core);
        storage.fail_next(StorageFailure::JournalAfterReplace);
        let result = core.edit(&id, 1, preset_edit(&item, 1)).unwrap();
        assert_eq!(result.revision, 2);
        assert!(
            result
                .warnings
                .contains(&PERSISTENCE_RECOVERY_PENDING.into())
        );
        assert!(transaction_path(&dir).exists());
        let reopened = EditorCore::new(core.paths().clone());
        let project = reopened.get_project(&id).unwrap();
        assert_eq!(project.revision, 2);
        crate::assets::fonts::verify_project_fonts(&FileSystemStorage, &dir, &project).unwrap();
        assert!(dir.join(&project.assets[0].project_relative_path).is_file());
        assert!(!transaction_path(&dir).exists());
    }

    #[test]
    fn pending_schema_18_journal_recovers_before_font_migration() {
        let (core, _root) = core();
        let id = core
            .create_project("Old journal", ProjectSettings::default())
            .unwrap()
            .project_id;
        let mut old = core.get_project(&id).unwrap();
        old.schema_version = 18;
        old.audio_buses.clear();
        old.revision = 1;
        let dir = core.project_directory(&id).unwrap();
        write_json_atomic(
            &dir.join(crate::persistence::TRANSACTION_FILE),
            &crate::persistence::ProjectTransaction {
                draft_updates: Default::default(),
                version: 1,
                project: old,
                history: History::default(),
                committed_draft_id: None,
            },
        )
        .unwrap();
        let recovered = core.get_project(&id).unwrap();
        assert_eq!(recovered.revision, 1);
        assert_eq!(recovered.schema_version, crate::PROJECT_SCHEMA_VERSION);
        assert!(!dir.join(crate::persistence::TRANSACTION_FILE).exists());
    }

    #[test]
    fn font_and_legacy_draft_activation_recovers_every_publication_phase() {
        for source_version in [18, 19] {
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let (core, _root) = core();
                let id = core
                    .create_project("Font recovery", ProjectSettings::default())
                    .unwrap()
                    .project_id;
                let base = core.get_project(&id).unwrap();
                let operation: EditOperation = serde_json::from_value(serde_json::json!({"operation":"add_text","trackId":base.tracks[1].id,"text":"AV ffi","fontSize":24,"color":"#ffffff","startMs":0,"durationMs":1000,"transform":{"positionX":0,"positionY":0,"scale":1,"opacity":1}})).unwrap();
                let draft = core
                    .create_draft(&id, 0, vec![operation.clone()], None)
                    .unwrap();
                let added = core.edit(&id, 0, operation).unwrap();
                let dir = core.project_directory(&id).unwrap();
                let mut legacy = serde_json::to_value(core.get_project(&id).unwrap()).unwrap();
                legacy["schemaVersion"] = serde_json::json!(source_version);
                if legacy["schemaVersion"]
                    .as_u64()
                    .is_some_and(|version| version < 47)
                {
                    legacy.as_object_mut().unwrap().remove("narrationManifests");
                }
                if source_version < 39 {
                    legacy.as_object_mut().unwrap().remove("audioBuses");
                }
                if source_version < 40 {
                    legacy.as_object_mut().unwrap().remove("soundDefinitions");
                }
                clear_legacy_font_fields(&mut legacy);
                write_json_atomic(&project_path(&dir), &legacy).unwrap();
                write_json_atomic(
                    &history_path(&dir),
                    &serde_json::json!({"undo":[],"redo":[]}),
                )
                .unwrap();
                let mut old_draft = serde_json::to_value(draft).unwrap();
                if source_version == 18 {
                    old_draft["version"] = serde_json::json!(1);
                    old_draft.as_object_mut().unwrap().remove("fontCatalog");
                    old_draft.as_object_mut().unwrap().remove("fontSteps");
                }
                let draft_id = old_draft["id"].as_str().unwrap();
                let draft_file = draft_path(&dir, draft_id).unwrap();
                write_json_atomic(&draft_file, &old_draft).unwrap();
                let before = std::fs::read(project_path(&dir)).unwrap();
                let before_draft = std::fs::read(&draft_file).unwrap();
                // Force activation to publish fresh content rather than verifying
                // the files created while arranging this historical fixture.
                if source_version == 18 {
                    for entry in std::fs::read_dir(dir.join("fonts")).unwrap() {
                        std::fs::remove_file(entry.unwrap().path()).unwrap();
                    }
                }
                set_persistence_fault(&core, phase);
                let opened = core.get_project(&id);
                if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert!(opened.is_err(), "{phase:?}");
                    assert_eq!(std::fs::read(project_path(&dir)).unwrap(), before);
                    assert_eq!(std::fs::read(&draft_file).unwrap(), before_draft);
                } else {
                    opened.unwrap();
                }
                let reopened = EditorCore::new(core.paths().clone());
                let recovered = reopened.get_project(&id).unwrap();
                assert_eq!(recovered.revision, added.revision);
                assert_eq!(recovered.schema_version, crate::PROJECT_SCHEMA_VERSION);
                assert_eq!(recovered.fonts.len(), 4);
                assert_eq!(reopened.get_draft(&id, draft_id).unwrap().version, 2);
                let stable = std::fs::read(project_path(&dir)).unwrap();
                reopened.get_project(&id).unwrap();
                assert_eq!(std::fs::read(project_path(&dir)).unwrap(), stable);
            }
        }
    }

    fn create_test_track() -> EditOperation {
        EditOperation::CreateTrack {
            name: "Recovery track".into(),
            track_type: TrackType::Overlay,
            index: None,
            audio_role: AudioTrackRole::Unassigned,
            ducking: None,
        }
    }

    fn import_test_audio(
        core: &EditorCore,
        root: &tempfile::TempDir,
        project_id: &str,
        expected_revision: u64,
        name: &str,
    ) -> String {
        let source = root.path().join("media").join(name);
        std::fs::write(&source, format!("audio fixture {name}")).unwrap();
        core.import_asset(
            project_id,
            expected_revision,
            &source,
            MediaType::Audio,
            MediaProbeFacts {
                duration_ms: Some(1_000),
                has_audio: true,
                ..MediaProbeFacts::default()
            },
        )
        .unwrap()
        .changed_ids
        .remove(0)
    }

    fn commit_test_caption(
        core: &EditorCore,
        project_id: &str,
        expected_revision: u64,
        asset_id: &str,
    ) -> WriteResult {
        core.commit_transcription(CommitTranscriptionRequest {
            project_id: project_id.into(),
            expected_revision,
            asset_id: asset_id.into(),
            caption_track_id: None,
            provider_id: "test-provider".into(),
            model_id: "test-model".into(),
            model_version: Some("1".into()),
            language: "en".into(),
            generated_at_ms: 1,
            segments: vec![TranscriptionSegment {
                text: "Caption source".into(),
                start_ms: 0,
                end_ms: 500,
                confidence: Some(0.9),
                words: vec![],
            }],
            style: CaptionStyle::default(),
        })
        .unwrap()
    }

    fn assert_no_managed_transaction_files(dir: &Path) {
        let names = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name == TRANSACTION_FILE || name.contains(".tmp-"))
            .collect::<Vec<_>>();
        assert!(
            names.is_empty(),
            "managed transaction files remain: {names:?}"
        );
    }

    fn assert_no_content_addressed_assets(dir: &Path) {
        assert!(
            !dir.join("assets/sha256").exists(),
            "content-addressed assets were published"
        );
    }

    fn add_legacy_asset(project: &mut serde_json::Value, dir: &Path) {
        project["assets"] = serde_json::json!([{
            "id": "legacy-asset",
            "mediaType": "audio",
            "fileName": "legacy.wav",
            "projectRelativePath": "assets/legacy.wav",
            "durationMs": 1_000,
            "hasAudio": true
        }]);
        std::fs::write(dir.join("assets/legacy.wav"), b"legacy audio").unwrap();
    }

    fn speech_origin() -> GeneratedAssetOrigin {
        GeneratedAssetOrigin::SpeechSynthesis(crate::SpeechGeneration {
            alignment: None,
            request: crate::SpeechSynthesisRequest {
                narration_profile: None,
                text: "Local speech".into(),
                language: "en-US".into(),
                voice_id: crate::SpeechVoiceId("af_heart".into()),
                speed: 1.0,
                text_options: crate::SpeechTextOptions::default(),
            },
            provider_id: "kokoro".into(),
            model_id: "hexgrad/Kokoro-82M".into(),
            model_version: None,
            sample_rate_hz: 24_000,
            generated_at_ms: 1_777_000_000_000,
        })
    }

    #[test]
    fn generated_speech_names_are_portable_human_readable_and_bounded() {
        let mut origin = speech_origin();
        {
            let GeneratedAssetOrigin::SpeechSynthesis(generation) = &mut origin;
            generation.request.voice_id = crate::SpeechVoiceId("provider_voice_one".into());
            generation.request.text = "  HÃ©llo   ../ AUX:\nworld***  and a deliberately very long Unicode excerpt that must be shortened  ".into();
        }
        let name = generated_display_name(&origin);
        assert!(name.starts_with("Provider Voice One - HÃ©llo"));
        assert!(name.ends_with(".wav"));
        assert!(!name.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                )
        }));
        assert!(name.chars().count() <= 100);

        {
            let GeneratedAssetOrigin::SpeechSynthesis(generation) = &mut origin;
            generation.request.voice_id = crate::SpeechVoiceId("af_heart".into());
            generation.request.text = "   ".into();
        }
        assert_eq!(generated_display_name(&origin), "Heart - Speech.wav");
    }

    #[test]
    fn schema_one_projects_and_history_are_migrated_before_persisting() {
        let (core, _) = core();
        let created = core
            .create_project("legacy", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let path = project_path(&dir);
        let mut legacy: serde_json::Value = read_json(&path).unwrap();
        legacy["schemaVersion"] = serde_json::json!(1);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        clear_legacy_font_fields(&mut legacy);
        legacy["assets"] = serde_json::json!([{
            "id": "legacy-asset",
            "mediaType": "audio",
            "fileName": "legacy.wav",
            "projectRelativePath": "assets/legacy.wav",
            "durationMs": 1_000,
            "hasAudio": true
        }]);
        std::fs::write(dir.join("assets/legacy.wav"), b"legacy audio").unwrap();
        write_json_atomic(&path, &legacy).unwrap();

        let migrated = core.get_project(&created.project_id).unwrap();
        assert_eq!(migrated.schema_version, PROJECT_SCHEMA_VERSION);
        assert!(migrated.assets[0].origin.is_none());

        let overlay = migrated
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Overlay)
            .unwrap()
            .id
            .clone();
        let edited = core
            .edit(
                &created.project_id,
                0,
                EditOperation::AddText {
                    track_id: overlay,
                    document: None,
                    text: Some("migrate".into()),
                    start_ms: 0,
                    duration_ms: 1_000,
                    font_size: 48,
                    color: "#ffffff".into(),
                    font_family: None,
                    font_path: None,
                    style: TextStyle::default(),
                    transform: Transform::default(),
                },
            )
            .unwrap();

        let persisted: serde_json::Value = read_json(&path).unwrap();
        assert_eq!(persisted["schemaVersion"], PROJECT_SCHEMA_VERSION);
        assert!(persisted["assets"][0]["origin"].is_null());
        let history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
        assert_eq!(history["undo"][0]["schemaVersion"], PROJECT_SCHEMA_VERSION);
        assert!(history["undo"][0]["assets"][0]["origin"].is_null());

        core.undo(&created.project_id, edited.revision).unwrap();
        let restored: serde_json::Value = read_json(&path).unwrap();
        assert_eq!(restored["schemaVersion"], PROJECT_SCHEMA_VERSION);
        assert!(restored["assets"][0]["origin"].is_null());
    }

    #[test]
    fn schema_six_common_visual_defaults_migrate_current_and_retained_history() {
        let (core, _) = core();
        let created = core
            .create_project("visual migration", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let project_file = project_path(&dir);
        let history_file = history_path(&dir);
        let mut legacy: serde_json::Value = read_json(&project_file).unwrap();
        legacy["schemaVersion"] = serde_json::json!(6);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        clear_legacy_font_fields(&mut legacy);
        legacy["assets"] = serde_json::json!([{
            "id": "caption-asset",
            "mediaType": "audio",
            "fileName": "caption.wav",
            "projectRelativePath": "assets/caption.wav",
            "durationMs": 1_000,
            "hasAudio": true
        }]);
        std::fs::write(dir.join("assets/caption.wav"), b"caption audio").unwrap();
        let caption_track = legacy["tracks"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|track| track["trackType"] == "caption")
            .unwrap();
        caption_track["items"] = serde_json::json!([{
            "type": "caption",
            "id": "caption",
            "text": "Migrated caption",
            "startMs": 0,
            "durationMs": 1_000,
            "style": {
                "fontSize": 48,
                "color": "#ffffff",
                "backgroundColor": "#000000",
                "bottomMarginPx": 64
            },
            "source": {
                "assetId": "caption-asset",
                "providerId": "provider",
                "modelId": "model",
                "modelVersion": null,
                "language": "en",
                "generatedAtMs": 1,
                "originalText": "Migrated caption",
                "confidence": null,
                "words": []
            },
            "hidden": true
        }]);
        let overlay_track = legacy["tracks"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|track| track["trackType"] == "overlay")
            .unwrap();
        overlay_track["items"] = serde_json::json!([{
            "type": "rectangle",
            "id": "transformed-rectangle",
            "color": "#123456",
            "width": 320,
            "height": 180,
            "startMs": 25,
            "durationMs": 900,
            "transform": {
                "positionX": 17.0,
                "positionY": -9.0,
                "scale": 1.25,
                "opacity": 0.625
            },
            "keyframes": [],
            "hidden": false
        }]);
        let mut oldest = legacy.clone();
        oldest["schemaVersion"] = serde_json::json!(1);
        oldest.as_object_mut().unwrap().remove("narrationManifests");
        oldest.as_object_mut().unwrap().remove("audioBuses");
        oldest.as_object_mut().unwrap().remove("soundDefinitions");
        clear_legacy_font_fields(&mut oldest);
        oldest["tracks"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|track| track["trackType"] == "caption")
            .unwrap()["items"][0]["hidden"] = serde_json::json!(false);
        write_json_atomic(&project_file, &legacy).unwrap();
        write_json_atomic(
            &history_file,
            &serde_json::json!({ "undo": [oldest], "redo": [legacy] }),
        )
        .unwrap();

        let migrated = core.get_project(&created.project_id).unwrap();
        let caption = migrated.find_item("caption").unwrap();
        assert_eq!(caption.visual_properties().transform, Transform::default());
        assert!(caption.hidden());
        let rectangle = migrated.find_item("transformed-rectangle").unwrap();
        assert_eq!(rectangle.visual_properties().transform.position_x, 17.0);
        assert_eq!(rectangle.visual_properties().transform.position_y, -9.0);
        assert_eq!(rectangle.visual_properties().transform.scale, 1.25);
        assert_eq!(rectangle.visual_properties().transform.opacity, 0.625);
        let persisted: serde_json::Value = read_json(&project_file).unwrap();
        assert_eq!(persisted["schemaVersion"], PROJECT_SCHEMA_VERSION);
        assert_eq!(
            persisted["tracks"][3]["items"][0]["transform"]["scale"],
            1.0
        );
        let history: serde_json::Value = read_json(&history_file).unwrap();
        for snapshot in history["undo"]
            .as_array()
            .unwrap()
            .iter()
            .chain(history["redo"].as_array().unwrap())
        {
            assert_eq!(snapshot["schemaVersion"], PROJECT_SCHEMA_VERSION);
            assert_eq!(snapshot["tracks"][3]["items"][0]["transform"]["scale"], 1.0);
            let rectangle = snapshot["tracks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|track| track["trackType"] == "overlay")
                .unwrap()["items"][0]
                .clone();
            assert_eq!(rectangle["transform"]["positionX"], 17.0);
            assert_eq!(rectangle["transform"]["positionY"], -9.0);
            assert_eq!(rectangle["transform"]["scale"], 1.25);
            assert_eq!(rectangle["transform"]["opacity"], 0.625);
        }

        let project_bytes = std::fs::read(&project_file).unwrap();
        let history_bytes = std::fs::read(&history_file).unwrap();
        core.get_project(&created.project_id).unwrap();
        assert_eq!(std::fs::read(&project_file).unwrap(), project_bytes);
        assert_eq!(std::fs::read(&history_file).unwrap(), history_bytes);
    }

    #[test]
    fn invalid_retained_visual_properties_abort_migration_without_rewrite() {
        let (core, _) = core();
        let created = core
            .create_project("invalid retained visual", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let project_file = project_path(&dir);
        let history_file = history_path(&dir);
        let mut legacy: serde_json::Value = read_json(&project_file).unwrap();
        legacy["schemaVersion"] = serde_json::json!(6);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        clear_legacy_font_fields(&mut legacy);
        add_legacy_asset(&mut legacy, &dir);
        let mut invalid_snapshot = legacy.clone();
        invalid_snapshot["tracks"][0]["items"] = serde_json::json!([{
            "type": "transition",
            "id": "invalid-transition",
            "transitionType": "fade",
            "fromItemId": "source",
            "toItemId": null,
            "startMs": 0,
            "durationMs": 100,
            "transform": {
                "positionX": 0.0,
                "positionY": 0.0,
                "scale": 1.0,
                "opacity": 2.0
            },
            "hidden": false
        }]);
        write_json_atomic(&project_file, &legacy).unwrap();
        write_json_atomic(
            &history_file,
            &serde_json::json!({ "undo": [invalid_snapshot], "redo": [] }),
        )
        .unwrap();
        let project_before = std::fs::read(&project_file).unwrap();
        let history_before = std::fs::read(&history_file).unwrap();

        let error = core.get_project(&created.project_id).unwrap_err();
        assert_eq!(error.code, ErrorCode::ValidationFailed);
        assert_eq!(std::fs::read(&project_file).unwrap(), project_before);
        assert_eq!(std::fs::read(&history_file).unwrap(), history_before);
        assert_no_managed_transaction_files(&dir);
        assert_no_content_addressed_assets(&dir);
    }

    #[test]
    fn dangling_retained_asset_reference_aborts_before_asset_publication() {
        let (core, _) = core();
        let created = core
            .create_project("dangling retained asset", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let project_file = project_path(&dir);
        let history_file = history_path(&dir);
        let mut legacy: serde_json::Value = read_json(&project_file).unwrap();
        legacy["schemaVersion"] = serde_json::json!(6);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        clear_legacy_font_fields(&mut legacy);
        add_legacy_asset(&mut legacy, &dir);
        let mut invalid_snapshot = legacy.clone();
        let audio_track = invalid_snapshot["tracks"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|track| track["trackType"] == "audio")
            .unwrap();
        audio_track["items"] = serde_json::json!([{
            "type": "media",
            "id": "dangling-media",
            "assetId": "missing-asset",
            "startMs": 0,
            "durationMs": 500,
            "sourceInMs": 0,
            "audio": {
                "volume": 1.0,
                "muted": false,
                "fadeInMs": 0,
                "fadeOutMs": 0
            },
            "keyframes": [],
            "transform": Transform::default(),
            "hidden": false
        }]);
        write_json_atomic(&project_file, &legacy).unwrap();
        write_json_atomic(
            &history_file,
            &serde_json::json!({ "undo": [invalid_snapshot], "redo": [] }),
        )
        .unwrap();
        let project_before = std::fs::read(&project_file).unwrap();
        let history_before = std::fs::read(&history_file).unwrap();

        let error = core.get_project(&created.project_id).unwrap_err();
        assert_eq!(error.code, ErrorCode::AssetIntegrityFailed);
        assert!(error.message.contains("undo history snapshot"));
        assert_eq!(std::fs::read(&project_file).unwrap(), project_before);
        assert_eq!(std::fs::read(&history_file).unwrap(), history_before);
        assert_no_managed_transaction_files(&dir);
        assert_no_content_addressed_assets(&dir);
    }

    #[test]
    fn unsupported_project_schema_versions_are_rejected_without_rewrite() {
        let (core, _) = core();
        let created = core
            .create_project("future", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let path = project_path(&dir);
        let mut future: serde_json::Value = read_json(&path).unwrap();
        future["schemaVersion"] = serde_json::json!(PROJECT_SCHEMA_VERSION + 1);
        clear_legacy_font_fields(&mut future);
        write_json_atomic(&path, &future).unwrap();

        let error = core.get_project(&created.project_id).unwrap_err();
        assert_eq!(error.code, ErrorCode::InternalError);
        assert!(error.message.contains("unsupported project schema version"));

        let unchanged: serde_json::Value = read_json(&path).unwrap();
        assert_eq!(unchanged["schemaVersion"], PROJECT_SCHEMA_VERSION + 1);
    }

    #[test]
    fn invalid_retained_clock_journal_leaves_all_authoritative_bytes_unchanged() {
        for location in 0..3 {
            for component in [false, true] {
                for case in [
                    "window",
                    "empty_typed",
                    "empty_legacy",
                    "typed_source",
                    "legacy_source",
                    "order",
                    "spring",
                    "target",
                    "loop",
                    "legacy_order",
                ] {
                    let (core, _) = core();
                    let created = core
                        .create_project("invalid clock journal", ProjectSettings::default())
                        .unwrap();
                    let id = &created.project_id;
                    let track = core.get_project(id).unwrap().tracks[1].id.clone();
                    let item=core.edit(id,0,serde_json::from_value(serde_json::json!({"operation":"add_rectangle","trackId":track,"startMs":0,"durationMs":1000,"width":10,"height":10,"color":"#ff0000","transform":Transform::default()})).unwrap()).unwrap().changed_ids[0].clone();
                    core.edit(id,1,serde_json::from_value(serde_json::json!({"operation":"set_animation_channels","itemId":item,"animationChannels":[{"property":"transform.position_x","keyframes":[{"timeMs":0,"value":{"type":"scalar","value":0},"curve":"linear"},{"timeMs":500,"value":{"type":"scalar","value":10},"curve":"hold"}]}]})).unwrap()).unwrap();
                    let dir = core.paths().project_dir(id).unwrap();
                    let mut project = core.get_project(id).unwrap();
                    if component {
                        project.components.push(serde_json::from_value(serde_json::json!({"id":"local","name":"Local","width":64,"height":64,"durationMs":1000,"markers":[],"slots":[],"tracks":[project.tracks[1]]})).unwrap());
                    }
                    let mut transaction = ProjectTransaction {
                        draft_updates: Default::default(),
                        version: TRANSACTION_VERSION,
                        project: project.clone(),
                        history: History {
                            undo: vec![project.clone()],
                            redo: vec![project],
                        },
                        committed_draft_id: None,
                    };
                    let snapshot = match location {
                        0 => &mut transaction.project,
                        1 => &mut transaction.history.undo[0],
                        _ => &mut transaction.history.redo[0],
                    };
                    let item = if component {
                        &mut snapshot.components[0].tracks[0].items[0]
                    } else {
                        &mut snapshot.tracks[1].items[0]
                    };
                    let clock = crate::AnimationClock {
                        offset_ms: if case == "window" {
                            9_007_199_254_740_991
                        } else {
                            0
                        },
                        source_duration_ms: if case.ends_with("source") { 100 } else { 1000 },
                    };
                    if case.contains("legacy") {
                        item.visual_properties_mut().legacy_animation_clock = Some(clock);
                        if case == "legacy_source" || case == "legacy_order" {
                            let key = crate::Keyframe {
                                property: crate::KeyframeProperty::Opacity,
                                time_ms: 500,
                                value: crate::KeyframeValue::Scalar { value: 0.5 },
                                easing: crate::Easing::Linear,
                            };
                            *item.keyframes_mut().unwrap() = if case == "legacy_order" {
                                vec![key.clone(), key]
                            } else {
                                vec![key]
                            };
                        }
                    } else {
                        item.visual_properties_mut().animation_channels[0].clock = Some(clock);
                        let channel = &mut item.visual_properties_mut().animation_channels[0];
                        match case {
                            "empty_typed" => channel.keyframes.clear(),
                            "order" => channel.keyframes[1].time_ms = 0,
                            "spring" => {
                                channel.keyframes[0].curve = crate::AnimationCurve::Parameterized(
                                    crate::ParameterizedAnimationCurve::Spring {
                                        mass: 0.0,
                                        stiffness: 100.0,
                                        damping: 5.0,
                                        initial_velocity: 0.0,
                                    },
                                )
                            }
                            "target" => {
                                channel.target = Some(crate::AnimationTarget {
                                    kind: crate::AnimationTargetKind::GraphicGeometry,
                                    scope: "root".into(),
                                    id: "missing".into(),
                                })
                            }
                            "loop" => {
                                channel.r#loop = Some(crate::AnimationLoop {
                                    mode: crate::AnimationLoopMode::PingPong,
                                    iterations: crate::AnimationLoopIterations::Finite(0),
                                })
                            }
                            _ => {}
                        }
                    }
                    write_json_atomic(&transaction_path(&dir), &transaction).unwrap();
                    let before = (
                        std::fs::read(project_path(&dir)).unwrap(),
                        std::fs::read(history_path(&dir)).unwrap(),
                        std::fs::read(transaction_path(&dir)).unwrap(),
                    );
                    assert_eq!(
                        core.get_project(id).unwrap_err().code,
                        ErrorCode::ProjectRecoveryFailed,
                        "{case} location={location} component={component}"
                    );
                    assert_eq!(
                        before,
                        (
                            std::fs::read(project_path(&dir)).unwrap(),
                            std::fs::read(history_path(&dir)).unwrap(),
                            std::fs::read(transaction_path(&dir)).unwrap()
                        )
                    );
                }
            }
        }
    }

    #[test]
    fn schema30_provenance_journals_validate_before_replay_and_preserve_all_sources() {
        let catalog: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/initial-motion-preset-pack-v1.json"
        ))
        .unwrap();
        for entry in catalog["presets"].as_array().unwrap() {
            for location in 0..3 {
                for invalid in [
                    None,
                    Some("version"),
                    Some("timing"),
                    Some("order"),
                    Some("clock"),
                ] {
                    for component in [false, true] {
                        let (core, _root) = core();
                        let id = core
                            .create_project("Pack journal", ProjectSettings::default())
                            .unwrap()
                            .project_id;
                        let track = core.get_project(&id).unwrap().tracks[1].id.clone();
                        let item = core.edit(&id,0,serde_json::from_value(serde_json::json!({"operation":"add_rectangle","trackId":track,"startMs":0,"durationMs":1000,"width":32,"height":32,"color":"#ff0000","transform":{"positionX":0,"positionY":0,"scale":1,"opacity":1}})).unwrap()).unwrap().changed_ids[0].clone();
                        core.edit(&id,1,serde_json::from_value(serde_json::json!({"operation":"apply_animation_preset","itemId":item,"presetId":entry["id"],"presetVersion":1,"parameters":entry["parameters"]})).unwrap()).unwrap();
                        let dir = core.paths().project_dir(&id).unwrap();
                        let mut source =
                            serde_json::to_value(core.get_project(&id).unwrap()).unwrap();
                        source["schemaVersion"] = serde_json::json!(30);
                        source.as_object_mut().unwrap().remove("narrationManifests");
                        source.as_object_mut().unwrap().remove("audioBuses");
                        source.as_object_mut().unwrap().remove("soundDefinitions");
                        let mut local_track = source["tracks"][1].clone();
                        local_track["id"] = serde_json::json!("local-track");
                        source["components"] = serde_json::json!([{"id":"pack-source","name":"Pack source","width":1280,"height":720,"durationMs":1000,"tracks":[local_track],"slots":[],"markers":[]}]);
                        let mut journal = serde_json::json!({"version":TRANSACTION_VERSION,"project":source.clone(),"history":{"undo":[source.clone()],"redo":[source.clone()]},"committedDraftId":null,"draftUpdates":{}});
                        let target = match location {
                            0 => &mut journal["project"],
                            1 => &mut journal["history"]["undo"][0],
                            _ => &mut journal["history"]["redo"][0],
                        };
                        let target = if component {
                            &mut target["components"][0]["tracks"][0]["items"][0]
                        } else {
                            &mut target["tracks"][1]["items"][0]
                        };
                        let property = target["animationChannels"][0]["property"]
                            .as_str()
                            .unwrap()
                            .to_owned();
                        match invalid {
                            Some("version") => {
                                target["animationPresetProvenance"][&property]["presetVersion"] =
                                    serde_json::json!(0)
                            }
                            Some("timing") => {
                                target["animationPresetProvenance"][&property]["parameters"]["durationMs"] =
                                    serde_json::json!(0)
                            }
                            Some("order") => {
                                target["animationChannels"][0]["keyframes"][1]["timeMs"] =
                                    target["animationChannels"][0]["keyframes"][0]["timeMs"].clone()
                            }
                            Some("clock") => {
                                target["animationChannels"][0]["clock"] =
                                    serde_json::json!({"offsetMs":0,"sourceDurationMs":1000})
                            }
                            None => (),
                            _ => unreachable!(),
                        }
                        write_json_atomic(&transaction_path(&dir), &journal).unwrap();
                        let before = project_file_bytes(&dir);
                        if let Some(case) = invalid {
                            let error = core.get_project(&id).unwrap_err();
                            assert_eq!(
                                error.code,
                                ErrorCode::ProjectRecoveryFailed,
                                "{} {location} {component} {case}: {}",
                                entry["id"],
                                error.message
                            );
                            assert_eq!(project_file_bytes(&dir), before);
                        } else {
                            let migrated =
                                serde_json::to_value(core.get_project(&id).unwrap()).unwrap();
                            let mut expected = source.clone();
                            expected["schemaVersion"] = serde_json::json!(PROJECT_SCHEMA_VERSION);
                            expected
                                .as_object_mut()
                                .unwrap()
                                .entry("narrationManifests")
                                .or_insert_with(|| serde_json::json!([]));
                            expected["audioBuses"] =
                                serde_json::json!(crate::default_audio_buses());
                            expected["soundDefinitions"] = serde_json::json!([]);
                            assert_eq!(migrated, expected);
                            let history: serde_json::Value =
                                read_json(&history_path(&dir)).unwrap();
                            assert_eq!(
                                history,
                                serde_json::json!({"undo":[expected.clone()],"redo":[expected]})
                            );
                            assert!(!transaction_path(&dir).exists());
                            let stable = project_file_bytes(&dir);
                            core.get_project(&id).unwrap();
                            assert_eq!(project_file_bytes(&dir), stable);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn future_schema_journal_rejects_before_replay_for_current_and_history() {
        for location in 0..3 {
            let (core, _) = core();
            let created = core
                .create_project("future journal", ProjectSettings::default())
                .unwrap();
            let dir = core.paths().project_dir(&created.project_id).unwrap();
            let project: Project = read_json(&project_path(&dir)).unwrap();
            let mut transaction = ProjectTransaction {
                draft_updates: Default::default(),
                version: TRANSACTION_VERSION,
                project: project.clone(),
                history: History {
                    undo: vec![project.clone()],
                    redo: vec![project],
                },
                committed_draft_id: None,
            };
            match location {
                0 => transaction.project.schema_version = PROJECT_SCHEMA_VERSION + 1,
                1 => transaction.history.undo[0].schema_version = PROJECT_SCHEMA_VERSION + 1,
                _ => transaction.history.redo[0].schema_version = PROJECT_SCHEMA_VERSION + 1,
            }
            write_json_atomic(&transaction_path(&dir), &transaction).unwrap();
            let before = (
                std::fs::read(project_path(&dir)).unwrap(),
                std::fs::read(history_path(&dir)).unwrap(),
                std::fs::read(transaction_path(&dir)).unwrap(),
            );
            let error = core.get_project(&created.project_id).unwrap_err();
            assert_eq!(error.code, ErrorCode::ProjectRecoveryFailed);
            assert!(error.message.contains(&format!(
                "unsupported project schema version {}",
                PROJECT_SCHEMA_VERSION + 1
            )));
            assert_eq!(
                before,
                (
                    std::fs::read(project_path(&dir)).unwrap(),
                    std::fs::read(history_path(&dir)).unwrap(),
                    std::fs::read(transaction_path(&dir)).unwrap()
                )
            );
        }
    }

    #[test]
    fn schema_zero_current_and_retained_state_are_rejected_without_publication() {
        for retained in [false, true] {
            let (core, _) = core();
            let created = core
                .create_project(
                    if retained {
                        "schema zero retained"
                    } else {
                        "schema zero current"
                    },
                    ProjectSettings::default(),
                )
                .unwrap();
            let dir = core.paths().project_dir(&created.project_id).unwrap();
            let project_file = project_path(&dir);
            let history_file = history_path(&dir);
            let mut legacy: serde_json::Value = read_json(&project_file).unwrap();
            legacy["schemaVersion"] = serde_json::json!(6);
            legacy.as_object_mut().unwrap().remove("narrationManifests");
            legacy.as_object_mut().unwrap().remove("audioBuses");
            legacy.as_object_mut().unwrap().remove("soundDefinitions");
            clear_legacy_font_fields(&mut legacy);
            add_legacy_asset(&mut legacy, &dir);
            let mut history = serde_json::json!({ "undo": [], "redo": [] });
            if retained {
                let mut invalid_snapshot = legacy.clone();
                invalid_snapshot["schemaVersion"] = serde_json::json!(0);
                invalid_snapshot
                    .as_object_mut()
                    .unwrap()
                    .remove("narrationManifests");
                invalid_snapshot
                    .as_object_mut()
                    .unwrap()
                    .remove("audioBuses");
                invalid_snapshot
                    .as_object_mut()
                    .unwrap()
                    .remove("soundDefinitions");
                clear_legacy_font_fields(&mut invalid_snapshot);
                history["undo"] = serde_json::json!([invalid_snapshot]);
            } else {
                legacy["schemaVersion"] = serde_json::json!(0);
                legacy.as_object_mut().unwrap().remove("narrationManifests");
                legacy.as_object_mut().unwrap().remove("audioBuses");
                legacy.as_object_mut().unwrap().remove("soundDefinitions");
                clear_legacy_font_fields(&mut legacy);
            }
            write_json_atomic(&project_file, &legacy).unwrap();
            write_json_atomic(&history_file, &history).unwrap();
            let project_before = std::fs::read(&project_file).unwrap();
            let history_before = std::fs::read(&history_file).unwrap();

            let error = core.get_project(&created.project_id).unwrap_err();
            assert_eq!(error.code, ErrorCode::InternalError);
            assert!(
                error
                    .message
                    .contains("unsupported project schema version 0")
            );
            assert_eq!(std::fs::read(&project_file).unwrap(), project_before);
            assert_eq!(std::fs::read(&history_file).unwrap(), history_before);
            assert_no_managed_transaction_files(&dir);
            assert_no_content_addressed_assets(&dir);
        }
    }

    #[test]
    fn schema_seven_missing_visual_fields_default_without_read_rewrite() {
        let (core, _) = core();
        let created = core
            .create_project("schema seven defaults", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let project_file = project_path(&dir);
        let mut project: serde_json::Value = read_json(&project_file).unwrap();
        let overlay = project["tracks"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|track| track["trackType"] == "overlay")
            .unwrap();
        overlay["items"] = serde_json::json!([{
            "type": "rectangle",
            "id": "defaulted-rectangle",
            "zIndex": 0,
            "stackOrder": 0,
            "color": "#123456",
            "width": 320,
            "height": 180,
            "startMs": 0,
            "durationMs": 500,
            "keyframes": []
        }]);
        write_json_atomic(&project_file, &project).unwrap();
        let before = std::fs::read(&project_file).unwrap();

        let state = core.get_state(&created.project_id, None).unwrap();
        let item = state.project.find_item("defaulted-rectangle").unwrap();
        assert_eq!(
            item.visual_properties(),
            &crate::VisualProperties::default()
        );
        let response = serde_json::to_value(&state.project).unwrap();
        let response_item = &response["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|track| track["trackType"] == "overlay")
            .unwrap()["items"][0];
        assert!(response_item.get("transform").is_some());
        assert_eq!(response_item["hidden"], false);
        assert_eq!(std::fs::read(&project_file).unwrap(), before);

        core.edit(&created.project_id, 0, create_test_track())
            .unwrap();
        let persisted: serde_json::Value = read_json(&project_file).unwrap();
        let persisted_item = &persisted["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|track| track["trackType"] == "overlay")
            .unwrap()["items"][0];
        assert!(persisted_item.get("transform").is_some());
        assert_eq!(persisted_item["hidden"], false);
    }

    #[test]
    fn schema_four_track_flags_migrate_in_state_and_history_without_caption_ids() {
        let (core, _) = core();
        let created = core
            .create_project("version four", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let path = project_path(&dir);
        let mut legacy: serde_json::Value = read_json(&path).unwrap();
        legacy["schemaVersion"] = serde_json::json!(4);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        clear_legacy_font_fields(&mut legacy);
        legacy["tracks"]
            .as_array_mut()
            .unwrap()
            .retain(|track| track["trackType"] != serde_json::Value::String("caption".into()));
        for track in legacy["tracks"].as_array_mut().unwrap() {
            let object = track.as_object_mut().unwrap();
            object.remove("locked");
            object.remove("hidden");
            object.remove("muted");
        }
        write_json_atomic(&path, &legacy).unwrap();
        write_json_atomic(
            &history_path(&dir),
            &serde_json::json!({ "undo": [legacy], "redo": [] }),
        )
        .unwrap();

        let migrated = core.get_project(&created.project_id).unwrap();
        assert_eq!(migrated.schema_version, PROJECT_SCHEMA_VERSION);
        assert!(migrated.tracks.iter().all(|track| {
            !track.locked
                && !track.hidden
                && !track.muted
                && track.audio_role == AudioTrackRole::Unassigned
                && track.ducking.is_none()
                && track.track_type != TrackType::Caption
        }));
        let history: History = read_json(&history_path(&dir)).unwrap();
        assert_eq!(history.undo[0].schema_version, PROJECT_SCHEMA_VERSION);
        assert!(history.undo[0].tracks.iter().all(|track| {
            !track.locked
                && !track.hidden
                && !track.muted
                && track.audio_role == AudioTrackRole::Unassigned
                && track.ducking.is_none()
                && track.track_type != TrackType::Caption
        }));
    }

    #[test]
    fn edits_conflict_and_undo_redo_are_revisioned() {
        let (core, _) = core();
        let created = core
            .create_project("test", ProjectSettings::default())
            .unwrap();
        let state = core.get_state(&created.project_id, None).unwrap();
        let overlay = state
            .project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Overlay)
            .unwrap()
            .id
            .clone();
        let added = core
            .edit(
                &created.project_id,
                0,
                EditOperation::AddText {
                    track_id: overlay,
                    document: None,
                    text: Some("hello".into()),
                    start_ms: 0,
                    duration_ms: 1_000,
                    font_size: 48,
                    color: "#ffffff".into(),
                    font_family: None,
                    font_path: None,
                    style: TextStyle::default(),
                    transform: Transform::default(),
                },
            )
            .unwrap();
        assert_eq!(added.revision, 1);
        assert_eq!(
            core.undo(&created.project_id, 0).unwrap_err().code,
            ErrorCode::RevisionConflict
        );
        assert_eq!(core.undo(&created.project_id, 1).unwrap().revision, 2);
        assert_eq!(core.redo(&created.project_id, 2).unwrap().revision, 3);
    }

    #[test]
    fn validates_keyframe_shapes_and_order() {
        let invalid = vec![
            Keyframe {
                property: KeyframeProperty::Scale,
                time_ms: 100,
                value: KeyframeValue::Scalar { value: 1.0 },
                easing: crate::Easing::Linear,
            },
            Keyframe {
                property: KeyframeProperty::Scale,
                time_ms: 100,
                value: KeyframeValue::Scalar { value: 2.0 },
                easing: crate::Easing::Linear,
            },
        ];
        assert_eq!(
            validate_keyframes(&invalid).unwrap_err().code,
            ErrorCode::ValidationFailed
        );

        let interleaved = vec![
            Keyframe {
                property: KeyframeProperty::Volume,
                time_ms: 1_000,
                value: KeyframeValue::Scalar { value: 1.0 },
                easing: crate::Easing::Linear,
            },
            Keyframe {
                property: KeyframeProperty::Opacity,
                time_ms: 0,
                value: KeyframeValue::Scalar { value: 1.0 },
                easing: crate::Easing::Linear,
            },
            Keyframe {
                property: KeyframeProperty::Volume,
                time_ms: 500,
                value: KeyframeValue::Scalar { value: 0.5 },
                easing: crate::Easing::Linear,
            },
        ];
        assert_eq!(
            validate_keyframes(&interleaved).unwrap_err().code,
            ErrorCode::ValidationFailed
        );
    }

    #[test]
    fn nullable_item_and_track_updates_clear_stored_values() {
        let (core, _) = core();
        let created = core
            .create_project("nullable updates", ProjectSettings::default())
            .unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        let overlay = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Overlay)
            .unwrap()
            .id
            .clone();
        let audio = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap()
            .id
            .clone();
        let added = core
            .edit(
                &created.project_id,
                0,
                EditOperation::AddText {
                    track_id: overlay,
                    document: None,
                    text: Some("clear selectors".into()),
                    start_ms: 0,
                    duration_ms: 1_000,
                    font_size: 48,
                    color: "#ffffff".into(),
                    font_family: Some("Requested Family".into()),
                    font_path: Some("requested.ttf".into()),
                    style: TextStyle::default(),
                    transform: Transform::default(),
                },
            )
            .unwrap();
        let item_id = added.changed_ids[0].clone();
        let clear_item: EditOperation = serde_json::from_value(serde_json::json!({
            "operation": "update_item",
            "itemId": item_id,
            "fontFamily": null,
            "fontPath": null
        }))
        .unwrap();
        core.edit(&created.project_id, 1, clear_item).unwrap();

        core.edit(
            &created.project_id,
            2,
            EditOperation::UpdateTrack {
                track_id: audio.clone(),
                name: None,
                index: None,
                locked: None,
                hidden: None,
                muted: None,
                audio_role: Some(AudioTrackRole::Music),
                ducking: Some(Some(DuckingSettings {
                    enabled: true,
                    gain: 0.25,
                    attack_ms: 100,
                    release_ms: 200,
                })),
            },
        )
        .unwrap();
        let clear_ducking: EditOperation = serde_json::from_value(serde_json::json!({
            "operation": "update_track",
            "trackId": audio,
            "ducking": null
        }))
        .unwrap();
        core.edit(&created.project_id, 3, clear_ducking).unwrap();

        let project = core.get_project(&created.project_id).unwrap();
        let TimelineItem::Text(text) = project.find_item(&item_id).unwrap() else {
            panic!("expected text item")
        };
        assert_eq!(text.font_family, None);
        assert_eq!(text.font_path, None);
        let audio = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap();
        assert_eq!(audio.audio_role, AudioTrackRole::Music);
        assert_eq!(audio.ducking, None);
    }

    #[test]
    fn media_add_move_trim_delete_and_undo_are_persistent() {
        let (core, root) = core();
        let media_path = root.path().join("media").join("frame.png");
        std::fs::write(&media_path, b"fixture").unwrap();
        let created = core
            .create_project("commands", ProjectSettings::default())
            .unwrap();
        let imported = core
            .import_asset(
                &created.project_id,
                0,
                &media_path,
                MediaType::Image,
                MediaProbeFacts {
                    has_video: true,
                    ..MediaProbeFacts::default()
                },
            )
            .unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        let video_track = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Video)
            .unwrap()
            .id
            .clone();
        let asset_id = imported.changed_ids[0].clone();
        let added = core
            .edit(
                &created.project_id,
                1,
                EditOperation::AddMedia {
                    track_id: video_track.clone(),
                    asset_id,
                    start_ms: 0,
                    duration_ms: 5_000,
                    source_in_ms: 0,
                },
            )
            .unwrap();
        let item_id = added.changed_ids[0].clone();
        core.edit(
            &created.project_id,
            2,
            EditOperation::MoveItem {
                item_id: item_id.clone(),
                track_id: video_track,
                start_ms: 500,
            },
        )
        .unwrap();
        core.edit(
            &created.project_id,
            3,
            EditOperation::TrimItem {
                item_id: item_id.clone(),
                start_ms: 750,
                duration_ms: 2_000,
                source_in_ms: Some(250),
            },
        )
        .unwrap();
        core.edit(
            &created.project_id,
            4,
            EditOperation::DeleteItem {
                item_id: item_id.clone(),
            },
        )
        .unwrap();
        assert!(
            core.get_project(&created.project_id)
                .unwrap()
                .find_item(&item_id)
                .is_none()
        );
        assert_eq!(core.undo(&created.project_id, 5).unwrap().revision, 6);
        let restored = core.get_project(&created.project_id).unwrap();
        let restored = restored.find_item(&item_id).unwrap();
        assert_eq!(restored.start_ms(), 750);
        assert_eq!(restored.duration_ms(), 2_000);
    }

    #[test]
    fn generated_audio_is_imported_and_inserted_atomically() {
        let root = tempdir().unwrap();
        let media = root.path().join("media");
        let generated = root.path().join("generated");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::create_dir_all(&generated).unwrap();
        let speech = generated.join("speech.wav");
        std::fs::write(&speech, b"fixture").unwrap();
        let policy = PathPolicy::new(
            root.path().join("projects"),
            [&media],
            root.path().join("exports"),
        )
        .unwrap()
        .with_generated_media_root(&generated)
        .unwrap();
        let core = EditorCore::new(policy);
        let created = core
            .create_project("speech", ProjectSettings::default())
            .unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        let audio_track = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap()
            .id
            .clone();

        let request = CommitGeneratedAssetRequest {
            marker_policy: Default::default(),
            project_id: created.project_id.clone(),
            expected_revision: 0,
            path: speech,
            track_id: audio_track,
            start_ms: 250,
            duration_ms: 1_500,
            display_name: "tts-af_heart.wav".into(),
            origin: speech_origin(),
            probe: MediaProbeFacts::default(),
        };
        let result = core.commit_generated_asset(request.clone()).unwrap();
        assert_eq!(result.revision, 1);
        assert!(!result.asset_id.is_empty());
        assert!(!result.item_id.is_empty());
        let project = core.get_project(&created.project_id).unwrap();
        assert_eq!(project.assets.len(), 1);
        assert_eq!(project.assets[0].media_type, MediaType::Audio);
        assert_eq!(project.assets[0].file_name, "Heart - Local speech.wav");
        assert_eq!(
            project.assets[0].content_hash.as_ref().unwrap().algorithm,
            "sha256"
        );
        assert_eq!(project.assets[0].origin.as_ref(), Some(&speech_origin()));
        let item = project.find_item(&result.item_id).unwrap();
        assert_eq!(item.start_ms(), 250);
        assert_eq!(item.duration_ms(), 1_500);
        assert_eq!(
            core.commit_generated_asset(request).unwrap_err().code,
            ErrorCode::RevisionConflict
        );
        assert_eq!(core.undo(&created.project_id, 1).unwrap().revision, 2);
        let undone = core.get_project(&created.project_id).unwrap();
        assert!(undone.assets.is_empty());
        assert!(undone.find_item(&result.item_id).is_none());
        assert_eq!(core.redo(&created.project_id, 2).unwrap().revision, 3);
        let redone = core.get_project(&created.project_id).unwrap();
        assert_eq!(redone.assets[0].origin.as_ref(), Some(&speech_origin()));
        assert!(redone.find_item(&result.item_id).is_some());
    }

    #[test]
    fn generated_audio_replacement_preserves_item_and_is_undoable() {
        let root = tempdir().unwrap();
        let media = root.path().join("media");
        let generated = root.path().join("generated");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::create_dir_all(&generated).unwrap();
        let first = generated.join("first.wav");
        let second = generated.join("second.wav");
        std::fs::write(&first, b"first speech").unwrap();
        std::fs::write(&second, b"second speech").unwrap();
        let policy = PathPolicy::new(
            root.path().join("projects"),
            [&media],
            root.path().join("exports"),
        )
        .unwrap()
        .with_generated_media_root(&generated)
        .unwrap();
        let core = EditorCore::new(policy);
        let created = core
            .create_project("replace speech", ProjectSettings::default())
            .unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        let audio_track = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap()
            .id
            .clone();
        let inserted = core
            .commit_generated_asset(CommitGeneratedAssetRequest {
                marker_policy: Default::default(),
                project_id: created.project_id.clone(),
                expected_revision: 0,
                path: first,
                track_id: audio_track,
                start_ms: 250,
                duration_ms: 1_500,
                display_name: "ignored.wav".into(),
                origin: speech_origin(),
                probe: MediaProbeFacts::default(),
            })
            .unwrap();
        let audio = AudioSettings {
            volume: 0.5,
            muted: false,
            fade_in_ms: 50,
            fade_out_ms: 75,
        };
        core.edit(
            &created.project_id,
            1,
            EditOperation::SetAudio {
                item_id: inserted.item_id.clone(),
                audio: audio.clone(),
            },
        )
        .unwrap();

        let mut replacement_origin = speech_origin();
        let GeneratedAssetOrigin::SpeechSynthesis(generation) = &mut replacement_origin;
        generation.request.text = "Replacement speech".into();
        generation.request.voice_id = crate::SpeechVoiceId("bf_emma".into());
        assert_eq!(
            core.replace_generated_asset(ReplaceGeneratedAssetRequest {
                project_id: created.project_id.clone(),
                expected_revision: 1,
                path: second.clone(),
                item_id: inserted.item_id.clone(),
                duration_ms: 2_250,
                origin: replacement_origin.clone(),
                probe: MediaProbeFacts::default(),
            })
            .unwrap_err()
            .code,
            ErrorCode::RevisionConflict
        );
        let replaced = core
            .replace_generated_asset(ReplaceGeneratedAssetRequest {
                project_id: created.project_id.clone(),
                expected_revision: 2,
                path: second,
                item_id: inserted.item_id.clone(),
                duration_ms: 2_250,
                origin: replacement_origin,
                probe: MediaProbeFacts::default(),
            })
            .unwrap();
        assert_eq!(replaced.item_id, inserted.item_id);
        assert_eq!(replaced.replaced_asset_id, inserted.asset_id);
        let project = core.get_project(&created.project_id).unwrap();
        assert_eq!(project.assets.len(), 1);
        assert_eq!(project.assets[0].id, replaced.asset_id);
        let TimelineItem::Media(item) = project.find_item(&inserted.item_id).unwrap() else {
            panic!("speech item must remain media")
        };
        assert_eq!(item.id, inserted.item_id);
        assert_eq!(item.start_ms, 250);
        assert_eq!(item.duration_ms, 2_250);
        assert_eq!(item.audio.volume, audio.volume);
        assert_eq!(item.audio.muted, audio.muted);
        assert_eq!(item.audio.fade_in_ms, audio.fade_in_ms);
        assert_eq!(item.audio.fade_out_ms, audio.fade_out_ms);

        core.undo(&created.project_id, 3).unwrap();
        let undone = core.get_project(&created.project_id).unwrap();
        let TimelineItem::Media(item) = undone.find_item(&inserted.item_id).unwrap() else {
            panic!("speech item must remain media")
        };
        assert_eq!(item.asset_id, inserted.asset_id);
        assert_eq!(item.duration_ms, 1_500);
        core.redo(&created.project_id, 4).unwrap();
        let redone = core.get_project(&created.project_id).unwrap();
        let TimelineItem::Media(item) = redone.find_item(&inserted.item_id).unwrap() else {
            panic!("speech item must remain media")
        };
        assert_eq!(item.asset_id, replaced.asset_id);
        assert_eq!(item.duration_ms, 2_250);
    }

    #[test]
    fn generated_audio_replacement_retains_a_shared_old_asset() {
        let root = tempdir().unwrap();
        let generated = root.path().join("generated");
        let media = root.path().join("media");
        std::fs::create_dir_all(&generated).unwrap();
        std::fs::create_dir_all(&media).unwrap();
        let first = generated.join("shared.wav");
        let second = generated.join("replacement.wav");
        std::fs::write(&first, b"shared speech").unwrap();
        std::fs::write(&second, b"replacement speech").unwrap();
        let policy = PathPolicy::new(
            root.path().join("projects"),
            [&media],
            root.path().join("exports"),
        )
        .unwrap()
        .with_generated_media_root(&generated)
        .unwrap();
        let core = EditorCore::new(policy);
        let created = core
            .create_project("shared speech", ProjectSettings::default())
            .unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        let track_id = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap()
            .id
            .clone();
        let inserted = core
            .commit_generated_asset(CommitGeneratedAssetRequest {
                marker_policy: Default::default(),
                project_id: created.project_id.clone(),
                expected_revision: 0,
                path: first,
                track_id: track_id.clone(),
                start_ms: 0,
                duration_ms: 1_000,
                display_name: "ignored.wav".into(),
                origin: speech_origin(),
                probe: MediaProbeFacts::default(),
            })
            .unwrap();
        let shared = core
            .edit(
                &created.project_id,
                1,
                EditOperation::AddMedia {
                    track_id,
                    asset_id: inserted.asset_id.clone(),
                    start_ms: 2_000,
                    duration_ms: 1_000,
                    source_in_ms: 0,
                },
            )
            .unwrap();
        let shared_item_id = shared.changed_ids[0].clone();
        let replaced = core
            .replace_generated_asset(ReplaceGeneratedAssetRequest {
                project_id: created.project_id.clone(),
                expected_revision: 2,
                path: second,
                item_id: inserted.item_id.clone(),
                duration_ms: 1_500,
                origin: speech_origin(),
                probe: MediaProbeFacts::default(),
            })
            .unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        assert_eq!(project.assets.len(), 2);
        assert!(
            project
                .assets
                .iter()
                .any(|asset| asset.id == inserted.asset_id)
        );
        assert!(
            project
                .assets
                .iter()
                .any(|asset| asset.id == replaced.asset_id)
        );
        let TimelineItem::Media(shared) = project.find_item(&shared_item_id).unwrap() else {
            panic!("shared item must remain media")
        };
        assert_eq!(shared.asset_id, inserted.asset_id);
    }

    #[test]
    fn generated_audio_replacement_retains_a_caption_source_asset() {
        let root = tempdir().unwrap();
        let generated = root.path().join("generated");
        let media = root.path().join("media");
        std::fs::create_dir_all(&generated).unwrap();
        std::fs::create_dir_all(&media).unwrap();
        let first = generated.join("caption-source.wav");
        let second = generated.join("caption-replacement.wav");
        std::fs::write(&first, b"caption source speech").unwrap();
        std::fs::write(&second, b"caption replacement speech").unwrap();
        let policy = PathPolicy::new(
            root.path().join("projects"),
            [&media],
            root.path().join("exports"),
        )
        .unwrap()
        .with_generated_media_root(&generated)
        .unwrap();
        let core = EditorCore::new(policy);
        let created = core
            .create_project("captioned speech", ProjectSettings::default())
            .unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        let track_id = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap()
            .id
            .clone();
        let inserted = core
            .commit_generated_asset(CommitGeneratedAssetRequest {
                marker_policy: Default::default(),
                project_id: created.project_id.clone(),
                expected_revision: 0,
                path: first,
                track_id,
                start_ms: 0,
                duration_ms: 1_000,
                display_name: "ignored.wav".into(),
                origin: speech_origin(),
                probe: MediaProbeFacts::default(),
            })
            .unwrap();
        commit_test_caption(&core, &created.project_id, 1, &inserted.asset_id);
        let replaced = core
            .replace_generated_asset(ReplaceGeneratedAssetRequest {
                project_id: created.project_id.clone(),
                expected_revision: 2,
                path: second,
                item_id: inserted.item_id.clone(),
                duration_ms: 1_500,
                origin: speech_origin(),
                probe: MediaProbeFacts::default(),
            })
            .unwrap();

        let project = core.get_project(&created.project_id).unwrap();
        assert!(
            project
                .assets
                .iter()
                .any(|asset| asset.id == inserted.asset_id)
        );
        assert!(
            project
                .assets
                .iter()
                .any(|asset| asset.id == replaced.asset_id)
        );
        assert!(project.tracks.iter().flat_map(|track| &track.items).any(
            |item| matches!(item, TimelineItem::Caption(item) if item.source.asset_id == inserted.asset_id)
        ));
        let TimelineItem::Media(item) = project.find_item(&inserted.item_id).unwrap() else {
            panic!("speech item must remain media")
        };
        assert_eq!(item.asset_id, replaced.asset_id);
    }

    #[test]
    fn duplicate_imports_share_storage_but_keep_logical_assets() {
        let (core, root) = core();
        let source = root.path().join("media/same.bin");
        std::fs::write(&source, b"same content").unwrap();
        let created = core
            .create_project("dedup", ProjectSettings::default())
            .unwrap();
        let facts = MediaProbeFacts {
            has_audio: true,
            ..MediaProbeFacts::default()
        };
        core.import_asset(
            &created.project_id,
            0,
            &source,
            MediaType::Audio,
            facts.clone(),
        )
        .unwrap();
        core.import_asset(&created.project_id, 1, &source, MediaType::Audio, facts)
            .unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        assert_eq!(project.assets.len(), 2);
        assert_ne!(project.assets[0].id, project.assets[1].id);
        assert_eq!(
            project.assets[0].project_relative_path,
            project.assets[1].project_relative_path
        );
        assert_eq!(
            project.assets[0].content_hash,
            project.assets[1].content_hash
        );
    }

    #[test]
    fn asset_gc_keeps_undo_roots_then_collects_after_history_eviction() {
        let (core, root) = core();
        let source = root.path().join("media/unused.bin");
        std::fs::write(&source, b"history-owned content").unwrap();
        let created = core
            .create_project("gc", ProjectSettings::default())
            .unwrap();
        let imported = core
            .import_asset(
                &created.project_id,
                0,
                &source,
                MediaType::Audio,
                MediaProbeFacts {
                    has_audio: true,
                    ..MediaProbeFacts::default()
                },
            )
            .unwrap();
        let asset_id = imported.changed_ids[0].clone();
        let project = core.get_project(&created.project_id).unwrap();
        let stored_path = core
            .project_asset_path(
                &created.project_id,
                &project.assets[0].project_relative_path,
            )
            .unwrap();

        core.delete_asset(&created.project_id, 1, &asset_id)
            .unwrap();
        assert!(
            stored_path.is_file(),
            "undo history must retain physical media"
        );
        core.undo(&created.project_id, 2).unwrap();
        assert_eq!(
            core.get_project(&created.project_id).unwrap().assets.len(),
            1
        );
        core.redo(&created.project_id, 3).unwrap();

        let overlay = core
            .get_project(&created.project_id)
            .unwrap()
            .tracks
            .into_iter()
            .find(|track| track.track_type == TrackType::Overlay)
            .unwrap()
            .id;
        for index in 0..=HISTORY_LIMIT {
            core.edit(
                &created.project_id,
                4 + index as u64,
                EditOperation::AddText {
                    track_id: overlay.clone(),
                    document: None,
                    text: Some(format!("history {index}")),
                    start_ms: index as u64,
                    duration_ms: 1,
                    font_size: 16,
                    color: "#ffffff".into(),
                    font_family: None,
                    font_path: None,
                    style: TextStyle::default(),
                    transform: Transform::default(),
                },
            )
            .unwrap();
        }
        assert!(
            !stored_path.exists(),
            "evicted history must release physical media"
        );
    }

    #[test]
    fn asset_gc_failure_warns_after_metadata_commit() {
        let (core, _) = core();
        let created = core
            .create_project("gc warning", ProjectSettings::default())
            .unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        let overlay = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Overlay)
            .unwrap()
            .id
            .clone();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let orphan = dir.join("assets/orphan.bin");
        std::fs::write(&orphan, b"unreachable").unwrap();

        set_persistence_fault(&core, PersistencePhase::GarbageCollection);
        let result = core
            .edit(
                &created.project_id,
                0,
                EditOperation::AddText {
                    track_id: overlay,
                    document: None,
                    text: Some("committed despite cleanup warning".into()),
                    start_ms: 0,
                    duration_ms: 1_000,
                    font_size: 24,
                    color: "#ffffff".into(),
                    font_family: None,
                    font_path: None,
                    style: TextStyle::default(),
                    transform: Transform::default(),
                },
            )
            .unwrap();

        assert_eq!(result.revision, 1);
        assert_eq!(result.warnings, vec!["ASSET_GC_FAILED"]);
        assert!(orphan.is_file());
        let project = core.get_project(&created.project_id).unwrap();
        assert_eq!(project.revision, 1);
        assert!(project.find_item(&result.changed_ids[0]).is_some());
        assert!(!orphan.exists());
    }

    #[test]
    fn asset_delete_rejects_in_use_assets_and_integrity_drift() {
        let (core, root) = core();
        let source = root.path().join("media/audio.bin");
        std::fs::write(&source, b"audio").unwrap();
        let created = core
            .create_project("integrity", ProjectSettings::default())
            .unwrap();
        let imported = core
            .import_asset(
                &created.project_id,
                0,
                &source,
                MediaType::Audio,
                MediaProbeFacts {
                    duration_ms: Some(1_000),
                    has_audio: true,
                    ..MediaProbeFacts::default()
                },
            )
            .unwrap();
        let asset_id = imported.changed_ids[0].clone();
        let project = core.get_project(&created.project_id).unwrap();
        let track_id = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap()
            .id
            .clone();
        core.edit(
            &created.project_id,
            1,
            EditOperation::AddMedia {
                track_id,
                asset_id: asset_id.clone(),
                start_ms: 0,
                duration_ms: 500,
                source_in_ms: 0,
            },
        )
        .unwrap();
        assert_eq!(
            core.delete_asset(&created.project_id, 2, &asset_id)
                .unwrap_err()
                .code,
            ErrorCode::AssetInUse
        );
        let path = core
            .project_asset_path(
                &created.project_id,
                &project.assets[0].project_relative_path,
            )
            .unwrap();
        std::fs::write(path, b"changed").unwrap();
        assert_eq!(
            core.get_project(&created.project_id).unwrap_err().code,
            ErrorCode::AssetIntegrityFailed
        );
    }

    #[test]
    fn caption_source_blocks_deletion_and_survives_reopen_undo_redo() {
        let (core, root) = core();
        let created = core
            .create_project("caption ownership", ProjectSettings::default())
            .unwrap();
        let asset_id = import_test_audio(&core, &root, &created.project_id, 0, "caption.wav");
        let asset_path = {
            let project = core.get_project(&created.project_id).unwrap();
            core.project_asset_path(
                &created.project_id,
                &project.assets[0].project_relative_path,
            )
            .unwrap()
        };
        let caption = commit_test_caption(&core, &created.project_id, 1, &asset_id);
        let project_dir = core.paths().project_dir(&created.project_id).unwrap();
        let persisted_before_reopen = std::fs::read(project_path(&project_dir)).unwrap();

        let error = core
            .delete_asset(&created.project_id, caption.revision, &asset_id)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::AssetInUse);
        assert!(error.message.contains("caption source"));
        let reopened = core.get_project(&created.project_id).unwrap();
        assert_eq!(
            std::fs::read(project_path(&project_dir)).unwrap(),
            persisted_before_reopen,
            "valid caption provenance must not require a schema rewrite"
        );
        assert_eq!(reopened.assets[0].id, asset_id);
        assert!(reopened.tracks.iter().flat_map(|track| &track.items).any(
            |item| matches!(item, TimelineItem::Caption(item) if item.source.asset_id == asset_id)
        ));
        assert!(asset_path.is_file());

        core.undo(&created.project_id, caption.revision).unwrap();
        assert!(asset_path.is_file());
        let redone = core
            .redo(&created.project_id, caption.revision + 1)
            .unwrap();
        assert_eq!(redone.revision, caption.revision + 2);
        let project = core.get_project(&created.project_id).unwrap();
        assert!(project.tracks.iter().flat_map(|track| &track.items).any(
            |item| matches!(item, TimelineItem::Caption(item) if item.source.asset_id == asset_id)
        ));
        assert!(asset_path.is_file());
    }

    #[test]
    fn durable_draft_reference_blocks_deletion_until_discarded() {
        let (core, root) = core();
        let created = core
            .create_project("draft ownership", ProjectSettings::default())
            .unwrap();
        let asset_id = import_test_audio(&core, &root, &created.project_id, 0, "draft.wav");
        let project = core.get_project(&created.project_id).unwrap();
        let audio_track = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap()
            .id
            .clone();
        let draft = core
            .create_draft(
                &created.project_id,
                1,
                vec![EditOperation::AddMedia {
                    track_id: audio_track,
                    asset_id: asset_id.clone(),
                    start_ms: 0,
                    duration_ms: 500,
                    source_in_ms: 0,
                }],
                Some("retained media".into()),
            )
            .unwrap();

        let error = core
            .delete_asset(&created.project_id, 1, &asset_id)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::AssetInUse);
        assert!(error.message.contains("draft operation"));
        assert_eq!(
            core.get_draft(&created.project_id, &draft.id).unwrap().id,
            draft.id
        );
        assert_eq!(core.get_project(&created.project_id).unwrap().revision, 1);
        let undo_error = core.undo(&created.project_id, 1).unwrap_err();
        assert_eq!(undo_error.code, ErrorCode::AssetInUse);
        assert!(undo_error.message.contains("draft operation"));
        assert_eq!(core.get_project(&created.project_id).unwrap().revision, 1);

        core.discard_draft(&created.project_id, &draft.id).unwrap();
        assert_eq!(
            core.delete_asset(&created.project_id, 1, &asset_id)
                .unwrap()
                .revision,
            2
        );
    }

    #[test]
    fn dangling_persisted_references_fail_closed_with_deterministic_classes() {
        let (core, root) = core();

        let caption_project = core
            .create_project("dangling caption", ProjectSettings::default())
            .unwrap();
        let caption_asset = import_test_audio(
            &core,
            &root,
            &caption_project.project_id,
            0,
            "dangling-caption.wav",
        );
        commit_test_caption(&core, &caption_project.project_id, 1, &caption_asset);
        let caption_dir = core
            .paths()
            .project_dir(&caption_project.project_id)
            .unwrap();
        let mut project: Project = read_json(&project_path(&caption_dir)).unwrap();
        project.assets.clear();
        write_json_atomic(&project_path(&caption_dir), &project).unwrap();
        let error = core.get_project(&caption_project.project_id).unwrap_err();
        assert_eq!(error.code, ErrorCode::AssetIntegrityFailed);
        assert!(error.message.contains("caption source"));

        let media_project = core
            .create_project("dangling media", ProjectSettings::default())
            .unwrap();
        let media_asset = import_test_audio(
            &core,
            &root,
            &media_project.project_id,
            0,
            "dangling-media.wav",
        );
        let media_dir = core.paths().project_dir(&media_project.project_id).unwrap();
        let mut project = core.get_project(&media_project.project_id).unwrap();
        let track_id = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap()
            .id
            .clone();
        core.edit(
            &media_project.project_id,
            1,
            EditOperation::AddMedia {
                track_id,
                asset_id: media_asset,
                start_ms: 0,
                duration_ms: 500,
                source_in_ms: 0,
            },
        )
        .unwrap();
        project = read_json(&project_path(&media_dir)).unwrap();
        project.assets.clear();
        write_json_atomic(&project_path(&media_dir), &project).unwrap();
        let error = core.get_project(&media_project.project_id).unwrap_err();
        assert_eq!(error.code, ErrorCode::AssetIntegrityFailed);
        assert!(error.message.contains("media item"));

        let history_project = core
            .create_project("dangling history", ProjectSettings::default())
            .unwrap();
        let history_asset = import_test_audio(
            &core,
            &root,
            &history_project.project_id,
            0,
            "dangling-history.wav",
        );
        let history_dir = core
            .paths()
            .project_dir(&history_project.project_id)
            .unwrap();
        let project = core.get_project(&history_project.project_id).unwrap();
        let track_id = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap()
            .id
            .clone();
        core.edit(
            &history_project.project_id,
            1,
            EditOperation::AddMedia {
                track_id,
                asset_id: history_asset,
                start_ms: 0,
                duration_ms: 500,
                source_in_ms: 0,
            },
        )
        .unwrap();
        let mut corrupt_snapshot: Project = read_json(&project_path(&history_dir)).unwrap();
        corrupt_snapshot.assets.clear();
        let mut history: History = read_json(&history_path(&history_dir)).unwrap();
        history.undo.push(corrupt_snapshot);
        write_json_atomic(&history_path(&history_dir), &history).unwrap();
        let error = core.get_project(&history_project.project_id).unwrap_err();
        assert_eq!(error.code, ErrorCode::AssetIntegrityFailed);
        assert!(error.message.contains("undo history snapshot"));
        assert!(error.message.contains("media item"));

        let draft_project = core
            .create_project("dangling draft", ProjectSettings::default())
            .unwrap();
        let draft_asset = import_test_audio(
            &core,
            &root,
            &draft_project.project_id,
            0,
            "dangling-draft.wav",
        );
        let draft_dir_path = core.paths().project_dir(&draft_project.project_id).unwrap();
        let project = core.get_project(&draft_project.project_id).unwrap();
        let track_id = project
            .tracks
            .iter()
            .find(|track| track.track_type == TrackType::Audio)
            .unwrap()
            .id
            .clone();
        let draft = core
            .create_draft(
                &draft_project.project_id,
                1,
                vec![EditOperation::AddMedia {
                    track_id,
                    asset_id: draft_asset,
                    start_ms: 0,
                    duration_ms: 500,
                    source_in_ms: 0,
                }],
                None,
            )
            .unwrap();
        let retained_path = core
            .project_asset_path(
                &draft_project.project_id,
                &project.assets[0].project_relative_path,
            )
            .unwrap();
        let mut project: Project = read_json(&project_path(&draft_dir_path)).unwrap();
        project.assets.clear();
        write_json_atomic(&project_path(&draft_dir_path), &project).unwrap();
        core.get_project(&draft_project.project_id).unwrap();
        assert!(
            retained_path.is_file(),
            "garbage collection must fail safe while a retained draft is dangling"
        );
        let error = core
            .get_draft(&draft_project.project_id, &draft.id)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::AssetIntegrityFailed);
        assert!(error.message.contains("draft operation"));
        core.discard_draft(&draft_project.project_id, &draft.id)
            .unwrap();
    }

    #[test]
    fn generated_audio_failure_does_not_mutate_project() {
        let root = tempdir().unwrap();
        let media = root.path().join("media");
        let generated = root.path().join("generated");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::create_dir_all(&generated).unwrap();
        let speech = generated.join("speech.wav");
        std::fs::write(&speech, b"fixture").unwrap();
        let policy = PathPolicy::new(
            root.path().join("projects"),
            [&media],
            root.path().join("exports"),
        )
        .unwrap()
        .with_generated_media_root(&generated)
        .unwrap();
        let core = EditorCore::new(policy);
        let created = core
            .create_project("speech", ProjectSettings::default())
            .unwrap();
        let video_track = core
            .get_project(&created.project_id)
            .unwrap()
            .tracks
            .into_iter()
            .find(|track| track.track_type == TrackType::Video)
            .unwrap()
            .id;
        assert_eq!(
            core.commit_generated_asset(CommitGeneratedAssetRequest {
                marker_policy: Default::default(),
                project_id: created.project_id.clone(),
                expected_revision: 0,
                path: speech,
                track_id: video_track,
                start_ms: 0,
                duration_ms: 1_000,
                display_name: "speech.wav".into(),
                origin: speech_origin(),
                probe: MediaProbeFacts::default(),
            })
            .unwrap_err()
            .code,
            ErrorCode::ValidationFailed
        );
        let project = core.get_project(&created.project_id).unwrap();
        assert_eq!(project.revision, 0);
        assert!(project.assets.is_empty());
    }

    #[test]
    fn batch_edits_roll_back_atomically_and_commit_one_revision() {
        let (core, _) = core();
        let created = core
            .create_project("batch", ProjectSettings::default())
            .unwrap();
        let before = core.get_project(&created.project_id).unwrap();
        let error = core
            .edit_batch(
                &created.project_id,
                0,
                vec![
                    EditOperation::CreateTrack {
                        name: "Temporary".into(),
                        track_type: TrackType::Overlay,
                        index: None,
                        audio_role: AudioTrackRole::Unassigned,
                        ducking: None,
                    },
                    EditOperation::DeleteTrack {
                        track_id: "missing".into(),
                    },
                ],
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::TrackNotFound);
        assert_eq!(
            serde_json::to_value(core.get_project(&created.project_id).unwrap()).unwrap(),
            serde_json::to_value(&before).unwrap()
        );

        let result = core
            .edit_batch(
                &created.project_id,
                0,
                vec![
                    EditOperation::CreateTrack {
                        name: "Captions 2".into(),
                        track_type: TrackType::Caption,
                        index: None,
                        audio_role: AudioTrackRole::Unassigned,
                        ducking: None,
                    },
                    EditOperation::CreateTrack {
                        name: "B-roll".into(),
                        track_type: TrackType::Video,
                        index: Some(1),
                        audio_role: AudioTrackRole::Unassigned,
                        ducking: None,
                    },
                ],
            )
            .unwrap();
        assert_eq!(result.revision, 1);
        assert_eq!(result.changed_ids.len(), 2);
        assert_eq!(core.undo(&created.project_id, 1).unwrap().revision, 2);
        assert_eq!(
            serde_json::to_value(core.get_project(&created.project_id).unwrap().tracks).unwrap(),
            serde_json::to_value(before.tracks).unwrap()
        );
    }

    #[test]
    fn locked_tracks_block_item_edits_and_split_duplicate_keep_timing() {
        let (core, _) = core();
        let created = core
            .create_project("locked", ProjectSettings::default())
            .unwrap();
        let overlay = core
            .get_project(&created.project_id)
            .unwrap()
            .tracks
            .into_iter()
            .find(|track| track.track_type == TrackType::Overlay)
            .unwrap()
            .id;
        let added = core
            .edit(
                &created.project_id,
                0,
                EditOperation::AddText {
                    track_id: overlay.clone(),
                    document: None,
                    text: Some("Split me".into()),
                    start_ms: 100,
                    duration_ms: 1_000,
                    font_size: 48,
                    color: "#ffffff".into(),
                    font_family: None,
                    font_path: None,
                    style: TextStyle::default(),
                    transform: Transform::default(),
                },
            )
            .unwrap();
        let item_id = added.changed_ids[0].clone();
        core.edit(
            &created.project_id,
            1,
            EditOperation::UpdateTrack {
                track_id: overlay.clone(),
                name: None,
                index: None,
                locked: Some(true),
                hidden: None,
                muted: None,
                audio_role: None,
                ducking: None,
            },
        )
        .unwrap();
        assert_eq!(
            core.edit(
                &created.project_id,
                2,
                EditOperation::SplitItem {
                    item_id: item_id.clone(),
                    split_ms: 600,
                },
            )
            .unwrap_err()
            .code,
            ErrorCode::TrackLocked
        );
        core.edit(
            &created.project_id,
            2,
            EditOperation::UpdateTrack {
                track_id: overlay,
                name: None,
                index: None,
                locked: Some(false),
                hidden: None,
                muted: None,
                audio_role: None,
                ducking: None,
            },
        )
        .unwrap();
        let split = core
            .edit(
                &created.project_id,
                3,
                EditOperation::SplitItem {
                    item_id: item_id.clone(),
                    split_ms: 600,
                },
            )
            .unwrap();
        assert_eq!(split.changed_ids[0], item_id);
        let duplicate = core
            .edit(
                &created.project_id,
                4,
                EditOperation::DuplicateItems {
                    item_ids: vec![split.changed_ids[1].clone()],
                    offset_ms: 250,
                },
            )
            .unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        let items = project
            .tracks
            .iter()
            .flat_map(|track| &track.items)
            .collect::<Vec<_>>();
        assert_eq!(project.find_item(&item_id).unwrap().start_ms(), 100);
        assert_eq!(
            project.find_item(&split.changed_ids[1]).unwrap().start_ms(),
            600
        );
        assert_eq!(
            project
                .find_item(&duplicate.changed_ids[0])
                .unwrap()
                .start_ms(),
            850
        );
        assert_eq!(items.len(), 3);
    }

    #[test]
    fn splitting_an_animated_shape_retains_source_clock_and_is_undoable() {
        let (core, _) = core();
        let created = core
            .create_project("animated split", ProjectSettings::default())
            .unwrap();
        let overlay = core
            .get_project(&created.project_id)
            .unwrap()
            .tracks
            .into_iter()
            .find(|track| track.track_type == TrackType::Overlay)
            .unwrap()
            .id;
        let added = core
            .edit(
                &created.project_id,
                0,
                EditOperation::AddRectangle {
                    track_id: overlay,
                    color: "#336699".into(),
                    width: 320,
                    height: 180,
                    start_ms: 100,
                    duration_ms: 1_000,
                    transform: Transform::default(),
                },
            )
            .unwrap();
        let item_id = added.changed_ids[0].clone();
        let keyframes = vec![
            Keyframe {
                property: KeyframeProperty::Opacity,
                time_ms: 0,
                value: KeyframeValue::Scalar { value: 0.0 },
                easing: crate::Easing::Linear,
            },
            Keyframe {
                property: KeyframeProperty::Opacity,
                time_ms: 1_000,
                value: KeyframeValue::Scalar { value: 1.0 },
                easing: crate::Easing::Linear,
            },
        ];
        core.edit(
            &created.project_id,
            1,
            EditOperation::SetKeyframes {
                item_id: item_id.clone(),
                keyframes: keyframes.clone(),
            },
        )
        .unwrap();
        let split = core
            .edit(
                &created.project_id,
                2,
                EditOperation::SplitItem {
                    item_id: item_id.clone(),
                    split_ms: 600,
                },
            )
            .unwrap();
        assert_eq!(split.revision, 3);
        let right_id = &split.changed_ids[1];
        let project = core.get_project(&created.project_id).unwrap();
        let TimelineItem::Rectangle(left) = project.find_item(&item_id).unwrap() else {
            panic!("expected left rectangle")
        };
        let TimelineItem::Rectangle(right) = project.find_item(right_id).unwrap() else {
            panic!("expected right rectangle")
        };
        assert_eq!(left.duration_ms, 500);
        assert_eq!(right.duration_ms, 500);
        assert_eq!(
            serde_json::to_value(&left.keyframes).unwrap(),
            serde_json::to_value(&keyframes).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&right.keyframes).unwrap(),
            serde_json::to_value(&keyframes).unwrap()
        );
        assert_eq!(
            left.visual_properties.legacy_animation_clock,
            Some(crate::AnimationClock {
                offset_ms: 0,
                source_duration_ms: 1000
            })
        );
        assert_eq!(
            right.visual_properties.legacy_animation_clock,
            Some(crate::AnimationClock {
                offset_ms: 500,
                source_duration_ms: 1000
            })
        );
        for local in [0, 125, 250, 499] {
            let expected = crate::animation::evaluate_keyframe_value(
                &keyframes,
                KeyframeProperty::Opacity,
                local + 500,
            )
            .unwrap()
            .0;
            let observed = crate::animation::evaluate_keyframe_value(
                &right.keyframes,
                KeyframeProperty::Opacity,
                local
                    + right
                        .visual_properties
                        .legacy_animation_clock
                        .unwrap()
                        .offset_ms as u64,
            )
            .unwrap()
            .0;
            assert_eq!(
                serde_json::to_value(observed).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
        }

        core.undo(&created.project_id, 3).unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        let TimelineItem::Rectangle(restored) = project.find_item(&item_id).unwrap() else {
            panic!("expected restored rectangle")
        };
        assert_eq!(restored.duration_ms, 1_000);
        assert_eq!(restored.keyframes.len(), keyframes.len());
        assert!(project.find_item(right_id).is_none());

        core.redo(&created.project_id, 4).unwrap();
        let project = core.get_project(&created.project_id).unwrap();
        let TimelineItem::Rectangle(redone_left) = project.find_item(&item_id).unwrap() else {
            panic!("expected redone left rectangle")
        };
        let TimelineItem::Rectangle(redone_right) = project.find_item(right_id).unwrap() else {
            panic!("expected redone right rectangle")
        };
        assert_eq!(redone_left.duration_ms, 500);
        assert_eq!(redone_right.start_ms, 600);
        assert_eq!(redone_right.keyframes.first().unwrap().time_ms, 0);
    }

    #[test]
    fn persistence_transaction_recovers_every_publication_phase() {
        let phases = [
            PersistencePhase::AfterJournal,
            PersistencePhase::AfterProject,
            PersistencePhase::AfterHistory,
            PersistencePhase::AfterDraftCleanup,
            PersistencePhase::AfterJournalCleanup,
        ];

        for phase in phases {
            let (core, _) = core();
            let created = core
                .create_project(&format!("phase {phase:?}"), ProjectSettings::default())
                .unwrap();
            let dir = core.paths().project_dir(&created.project_id).unwrap();
            set_persistence_fault(&core, phase);
            let committed = core
                .edit(&created.project_id, 0, create_test_track())
                .unwrap();
            assert_eq!(committed.revision, 1);
            if phase == PersistencePhase::AfterJournalCleanup {
                assert!(committed.warnings.is_empty());
            } else {
                assert_eq!(
                    committed.warnings,
                    vec![PERSISTENCE_RECOVERY_PENDING.to_owned()]
                );
                assert!(transaction_path(&dir).is_file());
            }

            let reopened = EditorCore::new(core.paths().clone());
            let project = reopened.get_project(&created.project_id).unwrap();
            let history: History = read_json(&history_path(&dir)).unwrap();
            assert_eq!(project.revision, 1, "failed after {phase:?}");
            assert_eq!(history.undo.len(), 1, "failed after {phase:?}");
            assert_eq!(history.undo[0].revision, 0, "failed after {phase:?}");
            assert_no_managed_transaction_files(&dir);
        }
    }

    #[test]
    fn preset_provenance_recovers_all_publication_phases_without_recompilation() {
        for phase in [
            PersistencePhase::BeforeJournal,
            PersistencePhase::AfterJournal,
            PersistencePhase::AfterProject,
            PersistencePhase::AfterHistory,
            PersistencePhase::AfterDraftUpdates,
            PersistencePhase::AfterDraftCleanup,
            PersistencePhase::AfterJournalCleanup,
        ] {
            let (core, _root) = core();
            let id = core
                .create_project("Preset recovery", ProjectSettings::default())
                .unwrap()
                .project_id;
            let track = core.get_project(&id).unwrap().tracks[1].id.clone();
            let add=serde_json::from_value(serde_json::json!({"operation":"add_rectangle","trackId":track,"startMs":0,"durationMs":1000,"width":32,"height":32,"color":"#ff0000","transform":{"positionX":0,"positionY":0,"scale":1,"opacity":1}})).unwrap();
            let item_id = core.edit(&id, 0, add).unwrap().changed_ids[0].clone();
            let dir = core.paths().project_dir(&id).unwrap();
            let before = (
                std::fs::read(project_path(&dir)).unwrap(),
                std::fs::read(history_path(&dir)).unwrap(),
            );
            let mut request: serde_json::Value =
                serde_json::from_str(include_str!("../../../contracts/animation-presets-v1.json"))
                    .unwrap();
            request = request["examples"]["apply"].clone();
            request["itemId"] = serde_json::json!(item_id);
            set_persistence_fault(&core, phase);
            let result = core.edit(&id, 1, serde_json::from_value(request).unwrap());
            if phase == PersistencePhase::BeforeJournal {
                assert!(result.is_err());
                assert_eq!(
                    (
                        std::fs::read(project_path(&dir)).unwrap(),
                        std::fs::read(history_path(&dir)).unwrap()
                    ),
                    before
                );
            } else {
                let committed = result.unwrap();
                assert_eq!(committed.revision, 2);
                if phase == PersistencePhase::AfterJournalCleanup {
                    assert!(committed.warnings.is_empty());
                } else {
                    assert!(
                        committed
                            .warnings
                            .contains(&PERSISTENCE_RECOVERY_PENDING.to_owned())
                    );
                }
            }
            let reopened = EditorCore::new(core.paths().clone());
            let project = reopened.get_project(&id).unwrap();
            let visual = project.find_item(&item_id).unwrap().visual_properties();
            assert_eq!(
                project.revision,
                if phase == PersistencePhase::BeforeJournal {
                    1
                } else {
                    2
                }
            );
            assert_eq!(
                visual.animation_preset_provenance.len(),
                if phase == PersistencePhase::BeforeJournal {
                    0
                } else {
                    1
                }
            );
            if phase != PersistencePhase::BeforeJournal {
                let fixture: serde_json::Value = serde_json::from_str(include_str!(
                    "../../../contracts/animation-presets-v1.json"
                ))
                .unwrap();
                assert_eq!(
                    serde_json::to_value(&visual.animation_channels).unwrap(),
                    serde_json::json!([fixture["examples"]["resolvedChannel"]])
                );
                assert_eq!(
                    serde_json::to_value(
                        visual.animation_preset_provenance.values().next().unwrap()
                    )
                    .unwrap(),
                    fixture["examples"]["provenance"]
                );
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert_eq!(history.undo.len(), 2);
            }
            assert_no_managed_transaction_files(&dir);
        }
    }

    #[test]
    fn supported_migrations_recover_every_publication_phase() {
        let phases = [
            PersistencePhase::AfterJournal,
            PersistencePhase::AfterProject,
            PersistencePhase::AfterHistory,
            PersistencePhase::AfterDraftCleanup,
            PersistencePhase::AfterJournalCleanup,
        ];

        for (version, phase) in [
            6, 9, 10, 11, 12, 13, 16, 17, 20, 21, 22, 25, 26, 27, 28, 29, 30,
        ]
        .into_iter()
        .flat_map(|version| phases.map(|phase| (version, phase)))
        {
            let (core, _) = core();
            let created = core
                .create_project(
                    &format!("migration phase {phase:?}"),
                    ProjectSettings::default(),
                )
                .unwrap();
            let dir = core.paths().project_dir(&created.project_id).unwrap();
            let project_file = project_path(&dir);
            let history_file = history_path(&dir);
            let mut legacy: serde_json::Value = read_json(&project_file).unwrap();
            legacy["schemaVersion"] = serde_json::json!(version);
            if legacy["schemaVersion"]
                .as_u64()
                .is_some_and(|version| version < 47)
            {
                legacy.as_object_mut().unwrap().remove("narrationManifests");
            }
            if version < 39 {
                legacy.as_object_mut().unwrap().remove("audioBuses");
            }
            if version < 40 {
                legacy.as_object_mut().unwrap().remove("soundDefinitions");
            }
            if version < 19 {
                clear_legacy_font_fields(&mut legacy);
            }
            if version == 11 {
                legacy["components"] = serde_json::json!([
                    {"id":"leaf","name":"Leaf","width":320,"height":240,"durationMs":1000,"tracks":[]},
                    {"id":"outer","name":"Outer","width":320,"height":240,"durationMs":1000,"tracks":[{"id":"local","name":"Local","trackType":"overlay","items":[{"type":"component_instance","id":"instance","componentId":"leaf","startMs":0,"durationMs":1000,"trimStartMs":0,"timeScale":1}]}]}
                ]);
            }
            if version == 12 {
                legacy["components"] = serde_json::json!([
                    {"id":"leaf","name":"Leaf","width":320,"height":240,"durationMs":1000,"tracks":[],"slots":[]},
                    {"id":"outer","name":"Outer","width":320,"height":240,"durationMs":1000,"slots":[],"tracks":[{"id":"local","name":"Local","trackType":"overlay","items":[{"type":"component_instance","id":"instance","componentId":"leaf","startMs":0,"durationMs":1000,"trimStartMs":0,"timeScale":1,"slotValues":{}}]}]}
                ]);
            }
            if version == 17 {
                legacy["tracks"][1]["items"] = serde_json::json!([{
                    "type":"text","id":"legacy-text","text":"Unicode Ã©\nbody",
                    "fontSize":24,"color":"#ffffff","startMs":0,"durationMs":1000,
                    "keyframes":[],"zIndex":0,"stackOrder":0
                }]);
            }
            let mut oldest = legacy.clone();
            oldest["schemaVersion"] = serde_json::json!(1);
            oldest.as_object_mut().unwrap().remove("narrationManifests");
            oldest.as_object_mut().unwrap().remove("audioBuses");
            oldest.as_object_mut().unwrap().remove("soundDefinitions");
            clear_legacy_font_fields(&mut oldest);
            oldest["components"] = serde_json::json!([]);
            write_json_atomic(&project_file, &legacy).unwrap();
            write_json_atomic(
                &history_file,
                &serde_json::json!({ "undo": [oldest], "redo": [legacy] }),
            )
            .unwrap();

            set_persistence_fault(&core, phase);
            let opened = core.get_project(&created.project_id).unwrap();
            assert_eq!(opened.schema_version, PROJECT_SCHEMA_VERSION);

            let reopened = EditorCore::new(core.paths().clone());
            let recovered = reopened.get_project(&created.project_id).unwrap();
            let history: History = read_json(&history_file).unwrap();
            assert_eq!(recovered.schema_version, PROJECT_SCHEMA_VERSION);
            assert!(
                history
                    .undo
                    .iter()
                    .chain(&history.redo)
                    .all(|snapshot| snapshot.schema_version == PROJECT_SCHEMA_VERSION),
                "mixed schema versions after recovery from {phase:?}"
            );
            assert_no_managed_transaction_files(&dir);
        }
    }

    #[test]
    fn historical_slot_collision_migration_faults_preserve_generations() {
        mod seed {
            use crate as audit_core;
            mod implementation {
                include!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/support/historical_animation_seed.rs"
                ));
            }
            pub(super) use implementation::{historical, inventory, seed, slot_generation, write};
        }
        for version in [21, 23, 25, 26, 27] {
            for phase in [
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterProject,
            ] {
                let (_root, core, id, current) = seed::seed();
                let undo = seed::slot_generation(current.clone(), 0.2);
                let redo = seed::slot_generation(current.clone(), 0.9);
                let dir = core.paths().project_dir(&id).unwrap();
                seed::write(
                    &dir,
                    &seed::historical(current.clone(), version),
                    &seed::historical(undo.clone(), version),
                    &seed::historical(redo.clone(), version),
                );
                let before = seed::inventory(&dir);
                set_persistence_fault(&core, phase);
                let result = core.get_project(&id);
                if phase == PersistencePhase::BeforeJournal {
                    assert_eq!(result.unwrap_err().code, ErrorCode::InternalError);
                    assert_eq!(seed::inventory(&dir), before);
                    assert_no_managed_transaction_files(&dir);
                } else {
                    // A durable journal commits the generation. The existing load
                    // API returns its complete prepared snapshot while disk replay
                    // remains pending; it does not turn that committed result into
                    // a pre-commit failure.
                    assert_eq!(serde_json::to_value(result.unwrap()).unwrap(), current);
                    let journal: ProjectTransaction = read_json(&transaction_path(&dir)).unwrap();
                    assert_eq!(serde_json::to_value(&journal.project).unwrap(), current);
                    assert_eq!(
                        serde_json::to_value(&journal.history).unwrap(),
                        serde_json::json!({"undo":[undo],"redo":[redo]})
                    );
                    let published: serde_json::Value = read_json(&project_path(&dir)).unwrap();
                    assert_eq!(published, current);
                    assert_eq!(
                        std::fs::read(history_path(&dir)).unwrap(),
                        before[&history_path(&dir)]
                    );
                    let mut remaining_before = before.clone();
                    remaining_before.remove(&project_path(&dir));
                    remaining_before.remove(&history_path(&dir));
                    let mut remaining_after = seed::inventory(&dir);
                    remaining_after.remove(&project_path(&dir));
                    remaining_after.remove(&history_path(&dir));
                    remaining_after.remove(&transaction_path(&dir));
                    assert_eq!(remaining_after, remaining_before);
                }
                let reopened = EditorCore::new(core.paths().clone());
                assert_eq!(
                    serde_json::to_value(reopened.get_project(&id).unwrap()).unwrap(),
                    current
                );
                let history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
                assert_eq!(history, serde_json::json!({"undo":[undo],"redo":[redo]}));
                assert_no_managed_transaction_files(&dir);
                let stable = seed::inventory(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(seed::inventory(&dir), stable);
            }
        }
    }

    #[test]
    fn supported_migration_before_journal_failure_preserves_generation() {
        for version in [9, 13, 16, 17, 20, 21, 22, 25, 26] {
            let (core, _) = core();
            let created = core
                .create_project("migration pre-commit", ProjectSettings::default())
                .unwrap();
            let dir = core.paths().project_dir(&created.project_id).unwrap();
            let project_file = project_path(&dir);
            let history_file = history_path(&dir);
            let mut legacy: serde_json::Value = read_json(&project_file).unwrap();
            legacy["schemaVersion"] = serde_json::json!(version);
            if legacy["schemaVersion"]
                .as_u64()
                .is_some_and(|version| version < 47)
            {
                legacy.as_object_mut().unwrap().remove("narrationManifests");
            }
            if version < 39 {
                legacy.as_object_mut().unwrap().remove("audioBuses");
            }
            if version < 40 {
                legacy.as_object_mut().unwrap().remove("soundDefinitions");
            }
            if version < 19 {
                clear_legacy_font_fields(&mut legacy);
            }
            write_json_atomic(&project_file, &legacy).unwrap();
            write_json_atomic(
                &history_file,
                &serde_json::json!({ "undo": [legacy], "redo": [] }),
            )
            .unwrap();
            let project_before = std::fs::read(&project_file).unwrap();
            let history_before = std::fs::read(&history_file).unwrap();

            set_persistence_fault(&core, PersistencePhase::BeforeJournal);
            let error = core.get_project(&created.project_id).unwrap_err();
            assert_eq!(error.code, ErrorCode::InternalError);
            assert_eq!(std::fs::read(&project_file).unwrap(), project_before);
            assert_eq!(std::fs::read(&history_file).unwrap(), history_before);
            assert_no_managed_transaction_files(&dir);

            let reopened = EditorCore::new(core.paths().clone());
            let migrated = reopened.get_project(&created.project_id).unwrap();
            assert_eq!(migrated.schema_version, PROJECT_SCHEMA_VERSION);
            let history: History = read_json(&history_file).unwrap();
            assert!(
                history
                    .undo
                    .iter()
                    .chain(&history.redo)
                    .all(|snapshot| snapshot.schema_version == PROJECT_SCHEMA_VERSION)
            );
            assert_no_managed_transaction_files(&dir);
        }
    }

    #[test]
    fn schema_24_channels_migrate_current_and_retained_history_without_output_drift() {
        let (core, _) = core();
        let created = core
            .create_project("channel history migration", ProjectSettings::default())
            .unwrap();
        let id = &created.project_id;
        let track_id = core.get_project(id).unwrap().tracks[1].id.clone();
        let added = core
            .edit(
                id,
                0,
                serde_json::from_value(serde_json::json!({
                    "operation":"add_rectangle","trackId":track_id,"startMs":0,
                    "durationMs":1000,"width":10,"height":10,"color":"#ff0000",
                    "transform":{"positionX":0,"positionY":0,"scale":1,"opacity":1}
                }))
                .unwrap(),
            )
            .unwrap();
        let item_id = &added.changed_ids[0];
        for (revision, value) in [(1, 10), (2, 20), (3, 30)] {
            core.edit(
                id,
                revision,
                serde_json::from_value(serde_json::json!({
                    "operation":"set_animation_channels","itemId":item_id,
                    "animationChannels":[{"property":"transform.position_x","keyframes":[
                        {"timeMs":0,"value":{"type":"scalar","value":0},"curve":"linear"},
                        {"timeMs":500,"value":{"type":"scalar","value":value},"curve":"hold"}
                    ]}]
                }))
                .unwrap(),
            )
            .unwrap();
        }
        core.undo(id, 4).unwrap();
        let dir = core.paths().project_dir(id).unwrap();
        let project_file = project_path(&dir);
        let history_file = history_path(&dir);
        let mut source: serde_json::Value = read_json(&project_file).unwrap();
        let mut history: serde_json::Value = read_json(&history_file).unwrap();
        source["schemaVersion"] = serde_json::json!(24);
        source.as_object_mut().unwrap().remove("narrationManifests");
        source.as_object_mut().unwrap().remove("audioBuses");
        source.as_object_mut().unwrap().remove("soundDefinitions");
        for name in ["undo", "redo"] {
            for snapshot in history[name].as_array_mut().unwrap() {
                snapshot["schemaVersion"] = serde_json::json!(24);
                snapshot
                    .as_object_mut()
                    .unwrap()
                    .remove("narrationManifests");
                snapshot.as_object_mut().unwrap().remove("audioBuses");
                snapshot.as_object_mut().unwrap().remove("soundDefinitions");
            }
        }
        assert!(history["undo"].as_array().unwrap().iter().any(|snapshot| {
            snapshot["tracks"][1]["items"][0]["animationChannels"]
                .as_array()
                .is_some_and(|channels| !channels.is_empty())
        }));
        assert!(
            history["redo"][0]["tracks"][1]["items"][0]["animationChannels"]
                .as_array()
                .is_some_and(|channels| !channels.is_empty())
        );
        let source_project: Project = serde_json::from_value(source.clone()).unwrap();
        let source_scene = crate::evaluated_scene::evaluate_project(&source_project, 64, 64, 20)
            .unwrap()
            .scene;
        write_json_atomic(&project_file, &source).unwrap();
        write_json_atomic(&history_file, &history).unwrap();

        let reopened = EditorCore::new(core.paths().clone());
        let migrated = reopened.get_project(id).unwrap();
        assert_eq!(migrated.schema_version, PROJECT_SCHEMA_VERSION);
        assert_eq!(
            crate::evaluated_scene::evaluate_project(&migrated, 64, 64, 20)
                .unwrap()
                .scene,
            source_scene
        );
        let migrated_history: serde_json::Value = read_json(&history_file).unwrap();
        assert!(
            migrated_history["undo"]
                .as_array()
                .unwrap()
                .iter()
                .chain(migrated_history["redo"].as_array().unwrap().iter(),)
                .all(|snapshot| snapshot["schemaVersion"] == PROJECT_SCHEMA_VERSION)
        );
        let stable_project = std::fs::read(&project_file).unwrap();
        let stable_history = std::fs::read(&history_file).unwrap();
        reopened.get_project(id).unwrap();
        assert_eq!(std::fs::read(&project_file).unwrap(), stable_project);
        assert_eq!(std::fs::read(&history_file).unwrap(), stable_history);
        reopened.undo(id, migrated.revision).unwrap();
        let undone = reopened.get_project(id).unwrap();
        reopened.redo(id, undone.revision).unwrap();
        assert_eq!(
            reopened.get_project(id).unwrap().tracks[1].items[0]
                .visual_properties()
                .animation_channels,
            migrated.tracks[1].items[0]
                .visual_properties()
                .animation_channels
        );

        let mut invalid_history = history.clone();
        invalid_history["redo"][0]["tracks"][1]["items"][0]["animationChannels"][0]["loop"] =
            serde_json::json!({"mode":"repeat","iterations":2});
        write_json_atomic(&project_file, &source).unwrap();
        write_json_atomic(&history_file, &invalid_history).unwrap();
        let before_project = std::fs::read(&project_file).unwrap();
        let before_history = std::fs::read(&history_file).unwrap();
        assert!(reopened.get_project(id).is_err());
        assert_eq!(std::fs::read(&project_file).unwrap(), before_project);
        assert_eq!(std::fs::read(&history_file).unwrap(), before_history);
    }

    #[test]
    fn schema_21_rejects_channel_data_in_retained_history_without_rewrite() {
        let (core, _) = core();
        let created = core
            .create_project("channel migration guard", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let project_file = project_path(&dir);
        let history_file = history_path(&dir);
        let mut legacy: serde_json::Value = read_json(&project_file).unwrap();
        legacy["schemaVersion"] = serde_json::json!(21);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        let mut invalid_snapshot = legacy.clone();
        invalid_snapshot["tracks"][1]["items"] = serde_json::json!([{
            "type":"rectangle", "id":"rect", "color":"#ffffff", "width":10,
            "height":10, "startMs":0, "durationMs":1000, "keyframes":[],
            "stackOrder":0, "animationChannels":[]
        }]);
        write_json_atomic(&project_file, &legacy).unwrap();
        write_json_atomic(
            &history_file,
            &serde_json::json!({
                "undo":[legacy], "redo":[invalid_snapshot]
            }),
        )
        .unwrap();
        let project_before = std::fs::read(&project_file).unwrap();
        let history_before = std::fs::read(&history_file).unwrap();
        assert!(core.get_project(&created.project_id).is_err());
        assert_eq!(std::fs::read(&project_file).unwrap(), project_before);
        assert_eq!(std::fs::read(&history_file).unwrap(), history_before);
    }

    #[test]
    fn schema_22_rejects_parameterized_curve_in_retained_history_without_rewrite() {
        let (core, _) = core();
        let created = core
            .create_project("curve migration guard", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let project_file = project_path(&dir);
        let history_file = history_path(&dir);
        let mut legacy: serde_json::Value = read_json(&project_file).unwrap();
        legacy["schemaVersion"] = serde_json::json!(22);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        let mut invalid_snapshot = legacy.clone();
        invalid_snapshot["tracks"][1]["items"] = serde_json::json!([{
            "type":"rectangle", "id":"rect", "color":"#ffffff", "width":10,
            "height":10, "startMs":0, "durationMs":1000, "keyframes":[],
            "stackOrder":0, "animationChannels":[{"property":"transform.position_x","keyframes":[
                {"timeMs":0,"value":{"type":"scalar","value":0},"curve":{"type":"spring","mass":1,"stiffness":100,"damping":20,"initialVelocity":0}},
                {"timeMs":500,"value":{"type":"scalar","value":10},"curve":"hold"}
            ]}]
        }]);
        write_json_atomic(&project_file, &legacy).unwrap();
        write_json_atomic(
            &history_file,
            &serde_json::json!({"undo":[legacy],"redo":[invalid_snapshot]}),
        )
        .unwrap();
        let project_before = std::fs::read(&project_file).unwrap();
        let history_before = std::fs::read(&history_file).unwrap();
        assert!(core.get_project(&created.project_id).is_err());
        assert_eq!(std::fs::read(&project_file).unwrap(), project_before);
        assert_eq!(std::fs::read(&history_file).unwrap(), history_before);
    }

    #[test]
    fn persistence_transaction_rejects_before_commit_without_mutation() {
        let (core, _) = core();
        let created = core
            .create_project("pre-commit", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let project_before = std::fs::read(project_path(&dir)).unwrap();
        let history_before = std::fs::read(history_path(&dir)).unwrap();

        set_persistence_fault(&core, PersistencePhase::BeforeJournal);
        let error = core
            .edit(&created.project_id, 0, create_test_track())
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InternalError);
        assert_eq!(std::fs::read(project_path(&dir)).unwrap(), project_before);
        assert_eq!(std::fs::read(history_path(&dir)).unwrap(), history_before);
        assert_no_managed_transaction_files(&dir);
    }

    #[test]
    fn persistence_transaction_recovery_is_repeatable_after_interruption() {
        let (core, _) = core();
        let created = core
            .create_project("repeat recovery", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();

        set_persistence_fault(&core, PersistencePhase::AfterJournal);
        core.edit(&created.project_id, 0, create_test_track())
            .unwrap();
        set_persistence_fault(&core, PersistencePhase::AfterProject);
        let interrupted = core.get_project(&created.project_id).unwrap_err();
        assert_eq!(interrupted.code, ErrorCode::ProjectRecoveryFailed);
        assert!(transaction_path(&dir).is_file());

        let recovered = core.get_project(&created.project_id).unwrap();
        assert_eq!(recovered.revision, 1);
        let history: History = read_json(&history_path(&dir)).unwrap();
        assert_eq!(history.undo.len(), 1);
        assert_no_managed_transaction_files(&dir);
    }

    #[test]
    fn persistence_transaction_reaps_only_recognized_orphan_temps() {
        let (core, _) = core();
        let created = core
            .create_project("orphan cleanup", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let orphan_names = [
            format!("project.tmp-{}", Uuid::new_v4()),
            format!("history.tmp-{}", Uuid::new_v4()),
            format!(".project-transaction.tmp-{}", Uuid::new_v4()),
        ];
        for name in &orphan_names {
            std::fs::write(dir.join(name), b"interrupted write").unwrap();
        }
        let unrelated_file = dir.join("project.tmp-not-a-uuid");
        let unrelated_directory = dir.join(format!("history.tmp-{}", Uuid::new_v4()));
        std::fs::write(&unrelated_file, b"preserve me").unwrap();
        std::fs::create_dir(&unrelated_directory).unwrap();

        let reopened = EditorCore::new(core.paths().clone());
        assert_eq!(
            reopened.get_project(&created.project_id).unwrap().revision,
            0
        );
        for name in orphan_names {
            assert!(!dir.join(name).exists());
        }
        assert!(unrelated_file.is_file());
        assert!(unrelated_directory.is_dir());
    }

    #[test]
    fn persistence_transaction_rejects_irrecoverable_journals_without_rewrite() {
        let (core, _) = core();
        let created = core
            .create_project("invalid recovery", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let project_before = std::fs::read(project_path(&dir)).unwrap();
        let history_before = std::fs::read(history_path(&dir)).unwrap();

        std::fs::write(transaction_path(&dir), b"not-json").unwrap();
        let malformed = core.get_project(&created.project_id).unwrap_err();
        assert_eq!(malformed.code, ErrorCode::ProjectRecoveryFailed);
        assert!(transaction_path(&dir).is_file());
        assert_eq!(std::fs::read(project_path(&dir)).unwrap(), project_before);
        assert_eq!(std::fs::read(history_path(&dir)).unwrap(), history_before);

        let project: Project = read_json(&project_path(&dir)).unwrap();
        let history: History = read_json(&history_path(&dir)).unwrap();
        let invalid_transactions = [
            ProjectTransaction {
                draft_updates: Default::default(),
                version: TRANSACTION_VERSION + 1,
                project: project.clone(),
                history: history.clone(),
                committed_draft_id: None,
            },
            ProjectTransaction {
                draft_updates: Default::default(),
                version: TRANSACTION_VERSION,
                project: Project {
                    fonts: Default::default(),
                    components: vec![],
                    id: "different-project".into(),
                    ..project.clone()
                },
                history,
                committed_draft_id: None,
            },
        ];
        for transaction in invalid_transactions {
            write_json_atomic(&transaction_path(&dir), &transaction).unwrap();
            let error = core.get_project(&created.project_id).unwrap_err();
            assert_eq!(error.code, ErrorCode::ProjectRecoveryFailed);
            assert!(transaction_path(&dir).is_file());
            assert_eq!(std::fs::read(project_path(&dir)).unwrap(), project_before);
            assert_eq!(std::fs::read(history_path(&dir)).unwrap(), history_before);
        }
    }

    #[test]
    fn draft_commit_recovery_warns_and_never_applies_twice() {
        let (core, _) = core();
        let created = core
            .create_project("draft recovery", ProjectSettings::default())
            .unwrap();
        let dir = core.paths().project_dir(&created.project_id).unwrap();
        let draft = core
            .create_draft(&created.project_id, 0, vec![create_test_track()], None)
            .unwrap();

        set_persistence_fault(&core, PersistencePhase::AfterHistory);
        let committed = core
            .commit_draft(&created.project_id, &draft.id, 0)
            .unwrap();
        assert_eq!(committed.revision, 1);
        assert_eq!(
            committed.warnings,
            vec![
                PERSISTENCE_RECOVERY_PENDING.to_owned(),
                DRAFT_CLEANUP_FAILED.to_owned()
            ]
        );
        assert!(draft_path(&dir, &draft.id).unwrap().is_file());
        assert!(transaction_path(&dir).is_file());

        let retry = core
            .commit_draft(&created.project_id, &draft.id, 1)
            .unwrap_err();
        assert_eq!(retry.code, ErrorCode::DraftNotFound);
        let project = core.get_project(&created.project_id).unwrap();
        assert_eq!(project.revision, 1);
        assert_eq!(
            project
                .tracks
                .iter()
                .filter(|track| track.name == "Recovery track")
                .count(),
            1
        );
        assert_no_managed_transaction_files(&dir);
    }

    #[test]
    fn draft_commit_recovery_preserves_draft_before_commit_point() {
        let (core, _) = core();
        let created = core
            .create_project("draft pre-commit", ProjectSettings::default())
            .unwrap();
        let draft = core
            .create_draft(&created.project_id, 0, vec![create_test_track()], None)
            .unwrap();

        set_persistence_fault(&core, PersistencePhase::BeforeJournal);
        assert!(
            core.commit_draft(&created.project_id, &draft.id, 0)
                .is_err()
        );
        assert!(core.get_draft(&created.project_id, &draft.id).is_ok());
        let committed = core
            .commit_draft(&created.project_id, &draft.id, 0)
            .unwrap();
        assert_eq!(committed.revision, 1);

        let discarded = core
            .create_draft(&created.project_id, 1, vec![create_test_track()], None)
            .unwrap();
        core.discard_draft(&created.project_id, &discarded.id)
            .unwrap();
        assert_eq!(core.get_project(&created.project_id).unwrap().revision, 1);
        assert_eq!(
            core.get_draft(&created.project_id, &discarded.id)
                .unwrap_err()
                .code,
            ErrorCode::DraftNotFound
        );
    }

    #[test]
    fn drafts_are_durable_conflict_safe_and_commit_atomically() {
        let (core, _) = core();
        let created = core
            .create_project("draft", ProjectSettings::default())
            .unwrap();
        let draft = core
            .create_draft(
                &created.project_id,
                0,
                vec![EditOperation::CreateTrack {
                    name: "Agent captions".into(),
                    track_type: TrackType::Caption,
                    index: None,
                    audio_role: AudioTrackRole::Unassigned,
                    ducking: None,
                }],
                Some("caption plan".into()),
            )
            .unwrap();
        assert_eq!(core.get_project(&created.project_id).unwrap().revision, 0);
        assert_eq!(
            core.get_draft(&created.project_id, &draft.id)
                .unwrap()
                .label
                .as_deref(),
            Some("caption plan")
        );

        core.edit(
            &created.project_id,
            0,
            EditOperation::CreateTrack {
                name: "Concurrent".into(),
                track_type: TrackType::Overlay,
                index: None,
                audio_role: AudioTrackRole::Unassigned,
                ducking: None,
            },
        )
        .unwrap();
        assert_eq!(
            core.commit_draft(&created.project_id, &draft.id, 1)
                .unwrap_err()
                .code,
            ErrorCode::RevisionConflict
        );
        assert!(core.get_draft(&created.project_id, &draft.id).is_ok());
        core.rebase_draft(&created.project_id, &draft.id, 1)
            .unwrap();
        assert_eq!(
            core.commit_draft(&created.project_id, &draft.id, 1)
                .unwrap()
                .revision,
            2
        );
        assert_eq!(
            core.get_draft(&created.project_id, &draft.id)
                .unwrap_err()
                .code,
            ErrorCode::DraftNotFound
        );
    }

    #[test]
    fn batch_aliases_resolve_shapes_and_roll_back_forward_references() {
        let (core, _) = core();
        let created = core
            .create_project("aliases", ProjectSettings::default())
            .unwrap();
        let overlay = core
            .get_project(&created.project_id)
            .unwrap()
            .tracks
            .into_iter()
            .find(|track| track.track_type == TrackType::Overlay)
            .unwrap()
            .id;
        let operations: Vec<BatchEditOperation> = serde_json::from_value(serde_json::json!([
            {
                "operation": "add_rectangle", "trackId": overlay, "color": "#112233",
                "width": 320, "height": 180, "startMs": 100, "durationMs": 1000,
                "transform": { "positionX": 10.0, "positionY": 20.0, "scale": 1.0, "opacity": 1.0 },
                "resultAlias": "panel"
            },
            {
                "operation": "set_keyframes", "itemId": "@panel",
                "keyframes": [{ "property": "opacity", "timeMs": 0, "value": { "type": "scalar", "value": 0.5 }, "easing": "linear" }]
            }
        ])).unwrap();
        let result = core.edit_batch(&created.project_id, 0, operations).unwrap();
        let panel = result.aliases.get("panel").unwrap();
        assert_eq!(result.revision, 1);
        assert!(matches!(
            core.get_project(&created.project_id)
                .unwrap()
                .find_item(panel),
            Some(TimelineItem::Rectangle(_))
        ));
        core.undo(&created.project_id, 1).unwrap();
        assert!(
            core.get_project(&created.project_id)
                .unwrap()
                .find_item(panel)
                .is_none()
        );

        let before = core.get_project(&created.project_id).unwrap();
        let invalid: Vec<BatchEditOperation> = serde_json::from_value(serde_json::json!([
            { "operation": "delete_item", "itemId": "@later" },
            {
                "operation": "add_solid_color", "trackId": overlay, "color": "#000000",
                "startMs": 0, "durationMs": 100, "transform": { "positionX": 0.0, "positionY": 0.0, "scale": 1.0, "opacity": 1.0 },
                "resultAlias": "later"
            }
        ])).unwrap();
        assert_eq!(
            core.edit_batch(&created.project_id, before.revision, invalid)
                .unwrap_err()
                .code,
            ErrorCode::ValidationFailed
        );
        assert_eq!(
            core.get_project(&created.project_id).unwrap().revision,
            before.revision
        );
    }
    #[test]
    fn mask_migration_publication_preserves_precommit_and_recovery_generations() {
        for phase in [
            PersistencePhase::BeforeFontPublish,
            PersistencePhase::AfterFontPublish,
            PersistencePhase::BeforeJournal,
            PersistencePhase::AfterJournal,
            PersistencePhase::AfterProject,
            PersistencePhase::AfterHistory,
            PersistencePhase::AfterDraftUpdates,
            PersistencePhase::AfterDraftCleanup,
            PersistencePhase::AfterJournalCleanup,
        ] {
            let (core, _) = core();
            let (id, item, dir) = preset_legacy_resource_fixture(&core);
            let before = project_file_bytes(&dir);
            let catalog: serde_json::Value =
                serde_json::from_str(include_str!("../../../contracts/mask-models-v1.json"))
                    .unwrap();
            let mask = catalog["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["accepted"] == true)
                .unwrap()["value"]
                .clone();
            let edit: EditOperation = serde_json::from_value(serde_json::json!({
                "operation":"update_item","itemId":item,"masks":[mask]
            }))
            .unwrap();
            set_persistence_fault(&core, phase);
            let result = core.edit(&id, 1, edit.clone());
            if matches!(
                phase,
                PersistencePhase::BeforeFontPublish
                    | PersistencePhase::AfterFontPublish
                    | PersistencePhase::BeforeJournal
            ) {
                assert_eq!(
                    result.unwrap_err().code,
                    ErrorCode::InternalError,
                    "{phase:?}"
                );
                assert_eq!(project_file_bytes(&dir), before, "{phase:?}");
                assert!(!transaction_path(&dir).exists());
                core.edit(&id, 1, edit).unwrap();
            } else {
                assert_eq!(result.unwrap().revision, 2, "{phase:?}");
            }
            let reopened = EditorCore::new(core.paths().clone());
            let current = reopened.get_project(&id).unwrap();
            assert_eq!(current.revision, 2, "{phase:?}");
            assert_eq!(current.schema_version, crate::PROJECT_SCHEMA_VERSION);
            assert_eq!(
                current
                    .tracks
                    .iter()
                    .flat_map(|t| &t.items)
                    .find(|i| i.id() == item)
                    .unwrap()
                    .visual_properties()
                    .masks
                    .len(),
                1
            );
            let history: History = read_json(&history_path(&dir)).unwrap();
            assert!(
                history
                    .undo
                    .iter()
                    .chain(&history.redo)
                    .all(|p| p.schema_version == crate::PROJECT_SCHEMA_VERSION)
            );
            let stable = project_file_bytes(&dir);
            reopened.get_project(&id).unwrap();
            assert_eq!(project_file_bytes(&dir), stable, "{phase:?}");
            assert_no_managed_transaction_files(&dir);
        }
    }
    #[test]
    fn mask_edits_reject_on_legacy_resources_without_migration_writes() {
        let (core, _) = core();
        let (id, item, dir) = preset_legacy_resource_fixture(&core);
        let before = project_file_bytes(&dir);
        let catalog: serde_json::Value =
            serde_json::from_str(include_str!("../../../contracts/mask-models-v1.json")).unwrap();
        let mask = catalog["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["accepted"] == true)
            .unwrap()["value"]
            .clone();
        let edit = |id: &str, value: serde_json::Value| -> EditOperation {
            serde_json::from_value(serde_json::json!({
                "operation":"update_item","itemId":id,"masks":[value]
            }))
            .unwrap()
        };
        let mut invalid = mask.clone();
        invalid["featherPx"] = serde_json::json!(129);
        for (revision, operation, code) in [
            (1, edit(&item, invalid), ErrorCode::InvalidArgument),
            (0, edit(&item, mask.clone()), ErrorCode::RevisionConflict),
            (1, edit("absent", mask.clone()), ErrorCode::ItemNotFound),
        ] {
            assert_eq!(core.edit(&id, revision, operation).unwrap_err().code, code);
            assert_eq!(project_file_bytes(&dir), before);
        }
        assert_eq!(
            core.edit_batch(
                &id,
                1,
                vec![edit(&item, mask.clone()), edit("absent", mask)]
            )
            .unwrap_err()
            .code,
            ErrorCode::ItemNotFound
        );
        assert_eq!(project_file_bytes(&dir), before);
        assert_no_managed_transaction_files(&dir);
    }
    #[test]
    fn mask_draft_create_and_update_failures_preserve_legacy_envelope_resources() {
        let (core, _) = core();
        let (id, _item, dir) = preset_legacy_resource_fixture(&core);
        let draft_path = std::fs::read_dir(draft_dir(&dir))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let mut retained: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&draft_path).unwrap()).unwrap();
        retained["baseRevision"] = serde_json::json!(1);
        std::fs::write(&draft_path, serde_json::to_vec(&retained).unwrap()).unwrap();
        let draft_id = retained["id"].as_str().unwrap();
        let before = project_file_bytes(&dir);
        let catalog: serde_json::Value =
            serde_json::from_str(include_str!("../../../contracts/mask-models-v1.json")).unwrap();
        let mask = catalog["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["accepted"] == true)
            .unwrap()["value"]
            .clone();
        let operation: EditOperation = serde_json::from_value(serde_json::json!({
            "operation":"update_item","itemId":"missing","masks":[mask]
        }))
        .unwrap();
        assert_eq!(
            core.create_draft(&id, 1, vec![operation.clone()], None)
                .unwrap_err()
                .code,
            ErrorCode::ItemNotFound
        );
        assert_eq!(project_file_bytes(&dir), before);
        assert_eq!(
            core.update_draft(&id, draft_id, 1, vec![operation], None)
                .unwrap_err()
                .code,
            ErrorCode::ItemNotFound
        );
        assert_eq!(project_file_bytes(&dir), before);
        assert_no_managed_transaction_files(&dir);
    }

    #[test]
    fn mask_draft_failures_do_not_publish_unrelated_retained_migration() {
        for action in ["update", "rebase", "preview", "commit"] {
            let (core, _) = core();
            let id = core
                .create_project(
                    "Draft atomicity",
                    ProjectSettings {
                        width: 64,
                        height: 64,
                        fps: 10,
                    },
                )
                .unwrap()
                .project_id;
            let track = core.get_project(&id).unwrap().tracks[1].id.clone();
            let item = core
                .edit(
                    &id,
                    0,
                    serde_json::from_value(serde_json::json!({
                        "operation":"add_rectangle","trackId":track,"startMs":0,"durationMs":600,
                        "width":20,"height":16,"color":"#cc3311",
                        "transform":{"positionX":0,"positionY":0,"scale":1,"opacity":1}
                    }))
                    .unwrap(),
                )
                .unwrap()
                .changed_ids[0]
                .clone();
            let catalog: serde_json::Value =
                serde_json::from_str(include_str!("../../../contracts/mask-models-v1.json"))
                    .unwrap();
            let mask = catalog["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["accepted"] == true)
                .unwrap()["value"]
                .clone();
            let draft = core
                .create_draft(
                    &id,
                    1,
                    vec![
                        serde_json::from_value(serde_json::json!({
                            "operation":"update_item","itemId":item,"masks":[mask]
                        }))
                        .unwrap(),
                    ],
                    None,
                )
                .unwrap();
            if action != "update" {
                core.edit(
                    &id,
                    1,
                    serde_json::from_value(serde_json::json!({
                        "operation":"delete_item","itemId":item
                    }))
                    .unwrap(),
                )
                .unwrap();
            }
            let dir = core.project_directory(&id).unwrap();
            let mut history: serde_json::Value =
                serde_json::from_slice(&std::fs::read(history_path(&dir)).unwrap()).unwrap();
            history["undo"][0]["schemaVersion"] = serde_json::json!(31);
            history["undo"][0]
                .as_object_mut()
                .unwrap()
                .remove("narrationManifests");
            history["undo"][0]
                .as_object_mut()
                .unwrap()
                .remove("audioBuses");
            history["undo"][0]
                .as_object_mut()
                .unwrap()
                .remove("soundDefinitions");
            std::fs::write(history_path(&dir), serde_json::to_vec(&history).unwrap()).unwrap();
            let before = project_file_bytes(&dir);
            let error = match action {
                "update" => core
                    .update_draft(
                        &id,
                        &draft.id,
                        1,
                        vec![
                            serde_json::from_value(serde_json::json!({
                                "operation":"update_item","itemId":"missing","color":"#ffffff"
                            }))
                            .unwrap(),
                        ],
                        None,
                    )
                    .unwrap_err(),
                "rebase" => core.rebase_draft(&id, &draft.id, 2).unwrap_err(),
                "preview" => core.get_draft_state(&id, &draft.id).unwrap_err(),
                "commit" => core.commit_draft(&id, &draft.id, 2).unwrap_err(),
                _ => unreachable!(),
            };
            assert_eq!(
                error.code,
                if action == "update" || action == "rebase" {
                    ErrorCode::ItemNotFound
                } else {
                    ErrorCode::RevisionConflict
                },
                "{action}"
            );
            assert_eq!(project_file_bytes(&dir), before, "{action}");
            assert_no_managed_transaction_files(&dir);
        }
    }

    #[test]
    fn mask_draft_selector_preserves_missing_draft_stale_revision_precedence() {
        let (core, _) = core();
        let id = core
            .create_project("Missing draft", ProjectSettings::default())
            .unwrap()
            .project_id;
        for error in [
            core.rebase_draft(&id, "missing", 9).unwrap_err(),
            core.commit_draft(&id, "missing", 9).unwrap_err(),
        ] {
            assert_eq!(error.code, ErrorCode::RevisionConflict);
            assert!(error.retryable);
        }
    }
    #[test]
    fn staged_mask_draft_requests_preserve_journal_commit_boundaries() {
        for channels_only in [false, true] {
            for action in ["create", "update", "rebase", "commit"] {
                for phase in [
                    PersistencePhase::BeforeJournal,
                    PersistencePhase::AfterDraftUpdates,
                    PersistencePhase::AfterDraftCleanup,
                ] {
                    if phase == PersistencePhase::AfterDraftCleanup && action != "commit" {
                        continue;
                    }
                    let (core, _) = core();
                    let (id, item, dir) = preset_legacy_resource_fixture(&core);
                    let catalog: serde_json::Value = serde_json::from_str(include_str!(
                        "../../../contracts/mask-models-v1.json"
                    ))
                    .unwrap();
                    let mask = catalog["cases"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|c| c["accepted"] == true)
                        .unwrap()["value"]
                        .clone();
                    let edit: EditOperation = serde_json::from_value(serde_json::json!({
                        "operation":"update_item","itemId":item,"masks":[mask]
                    }))
                    .unwrap();
                    // Both metadata edits and channel-only edits must select the
                    // same staged transaction owner, including migrated drafts.
                    let (base_revision, edit) = if channels_only {
                        core.edit(&id, 1, edit).unwrap();
                        (2, serde_json::from_value(serde_json::json!({
                        "operation":"set_animation_channels","itemId":item,"animationChannels":[{
                            "property":"mask.transform.opacity","target":{"kind":"mask","scope":"root","id":mask["id"]},
                            "keyframes":[{"timeMs":0,"value":{"type":"scalar","value":0.5},"curve":"linear"},
                                {"timeMs":99,"value":{"type":"scalar","value":0.5},"curve":"linear"}]
                        }]
                    })).unwrap())
                    } else {
                        (1, edit)
                    };
                    // Establish a valid current-base masked program, then require
                    // adoption of one unrelated legacy retained generation.
                    let draft = core
                        .create_draft(&id, base_revision, vec![edit.clone()], None)
                        .unwrap();
                    let mut history: serde_json::Value =
                        serde_json::from_slice(&std::fs::read(history_path(&dir)).unwrap())
                            .unwrap();
                    history["undo"][0]["schemaVersion"] = serde_json::json!(31);
                    history["undo"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("narrationManifests");
                    history["undo"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("audioBuses");
                    history["undo"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("soundDefinitions");
                    std::fs::write(history_path(&dir), serde_json::to_vec(&history).unwrap())
                        .unwrap();
                    let before = project_file_bytes(&dir);
                    set_persistence_fault(&core, phase);
                    let result: Result<(), CoreError> = match action {
                        "create" => core
                            .create_draft(&id, base_revision, vec![edit], None)
                            .map(|_| ()),
                        "update" => core
                            .update_draft(
                                &id,
                                &draft.id,
                                base_revision,
                                vec![edit],
                                Some("Updated".into()),
                            )
                            .map(|_| ()),
                        "rebase" => core.rebase_draft(&id, &draft.id, base_revision).map(|_| ()),
                        "commit" => core.commit_draft(&id, &draft.id, base_revision).map(|_| ()),
                        _ => unreachable!(),
                    };
                    if phase == PersistencePhase::BeforeJournal {
                        assert_eq!(
                            result.unwrap_err().code,
                            ErrorCode::InternalError,
                            "{action}"
                        );
                        assert_eq!(project_file_bytes(&dir), before, "{action}");
                    } else {
                        result.unwrap();
                        let reopened = EditorCore::new(core.paths().clone());
                        let current = reopened.get_project(&id).unwrap();
                        assert_eq!(current.schema_version, crate::PROJECT_SCHEMA_VERSION);
                        assert_eq!(
                            current.revision,
                            if action == "commit" {
                                base_revision + 1
                            } else {
                                base_revision
                            }
                        );
                        let history: History = read_json(&history_path(&dir)).unwrap();
                        assert!(
                            history
                                .undo
                                .iter()
                                .chain(&history.redo)
                                .all(|p| p.schema_version == crate::PROJECT_SCHEMA_VERSION)
                        );
                        if action == "commit" {
                            assert!(!draft_path(&dir, &draft.id).unwrap().exists());
                        } else {
                            assert_eq!(reopened.get_draft(&id, &draft.id).unwrap().version, 2);
                        }
                        let stable = project_file_bytes(&dir);
                        reopened.get_project(&id).unwrap();
                        assert_eq!(project_file_bytes(&dir), stable);
                    }
                    assert_no_managed_transaction_files(&dir);
                }
            }
        }
    }
    #[test]
    fn matte_only_and_reference_edits_preserve_staged_resources_and_fault_generations() {
        composition_edits_preserve_staged_resources_and_fault_generations(false);
    }
    #[test]
    fn genuine_schema34_blend_adoption_preserves_active_resources_all_retained_generations() {
        let (core, _) = core();
        let (id, item, dir) = preset_legacy_resource_fixture(&core);
        let adopted = core.get_project(&id).unwrap();
        let provider = adopted
            .tracks
            .iter()
            .flat_map(|track| &track.items)
            .find(|item| matches!(item, crate::TimelineItem::Text { .. }))
            .unwrap()
            .id()
            .to_owned();
        let mask = serde_json::json!({"id":"retained-mask","source":{"type":"path","path":{"fillRule":"nonzero","commands":[{"type":"moveTo","to":{"x":0,"y":0}},{"type":"lineTo","to":{"x":32,"y":0}},{"type":"lineTo","to":{"x":32,"y":32}},{"type":"close"}]},"paint":{"type":"solid","color":{"r":1,"g":1,"b":1,"a":0.5}}},"channel":"alpha","operation":"add","inverted":false,"featherPx":0,"expansionPx":0,"transform":crate::Transform2D::default()});
        core.edit(&id, adopted.revision, serde_json::from_value(serde_json::json!({"operation":"update_item","itemId":item,"masks":[mask],"matte":{"sourceId":provider,"channel":"alpha"}})).unwrap()).unwrap();
        let revision = core.get_project(&id).unwrap().revision;
        core.edit(&id, revision, preset_edit(&item, 1)).unwrap();
        let revision = core.get_project(&id).unwrap().revision;
        core.edit(
            &id,
            revision,
            serde_json::from_value(
                serde_json::json!({"operation":"update_item","itemId":item,"color":"#0000ff"}),
            )
            .unwrap(),
        )
        .unwrap();
        let revision = core.get_project(&id).unwrap().revision;
        core.undo(&id, revision).unwrap();
        let expected = core.get_project(&id).unwrap();
        let draft = core.create_draft(&id, expected.revision, vec![serde_json::from_value(serde_json::json!({"operation":"update_item","itemId":item,"color":"#00ff00"})).unwrap()], None).unwrap();
        let expected_history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
        assert!(!expected.assets.is_empty());
        assert!(!expected.fonts.is_empty());
        let visual = expected.find_item(&item).unwrap().visual_properties();
        assert!(!visual.masks.is_empty());
        assert!(visual.matte.is_some());
        assert!(!visual.animation_preset_provenance.is_empty());
        assert!(!expected_history["undo"].as_array().unwrap().is_empty());
        assert!(!expected_history["redo"].as_array().unwrap().is_empty());
        let expected_draft = std::fs::read(draft_path(&dir, &draft.id).unwrap()).unwrap();
        let mut retained_drafts = Vec::new();
        for (suffix, base_revision) in [
            (
                "stale",
                expected_history["undo"].as_array().unwrap().last().unwrap()["revision"]
                    .as_u64()
                    .unwrap(),
            ),
            ("unavailable", 999),
        ] {
            let mut raw: serde_json::Value = serde_json::from_slice(&expected_draft).unwrap();
            let draft_id = format!("{}-{suffix}", draft.id);
            raw["id"] = serde_json::json!(draft_id);
            raw["baseRevision"] = serde_json::json!(base_revision);
            let path = draft_path(&dir, &draft_id).unwrap();
            write_json_atomic(&path, &raw).unwrap();
            retained_drafts.push((draft_id, std::fs::read(path).unwrap()));
        }

        let resource_bytes = |files: BTreeMap<PathBuf, Vec<u8>>| {
            files
                .into_iter()
                .filter(|(path, _)| {
                    path.starts_with(dir.join("assets")) || path.starts_with(dir.join("fonts"))
                })
                .collect::<BTreeMap<_, _>>()
        };
        let expected_resources = resource_bytes(project_file_bytes(&dir));
        let mut legacy = serde_json::to_value(&expected).unwrap();
        legacy["schemaVersion"] = serde_json::json!(34);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        write_json_atomic(&project_path(&dir), &legacy).unwrap();
        let mut legacy_history = expected_history.clone();
        for project in legacy_history["undo"].as_array_mut().unwrap() {
            project["schemaVersion"] = serde_json::json!(34);
            project
                .as_object_mut()
                .unwrap()
                .remove("narrationManifests");
            project.as_object_mut().unwrap().remove("audioBuses");
            project.as_object_mut().unwrap().remove("soundDefinitions");
        }
        for project in legacy_history["redo"].as_array_mut().unwrap() {
            project["schemaVersion"] = serde_json::json!(34);
            project
                .as_object_mut()
                .unwrap()
                .remove("narrationManifests");
            project.as_object_mut().unwrap().remove("audioBuses");
            project.as_object_mut().unwrap().remove("soundDefinitions");
        }
        write_json_atomic(&history_path(&dir), &legacy_history).unwrap();
        let reopened = EditorCore::new(core.paths().clone());
        let actual = reopened.get_project(&id).unwrap();
        assert_eq!(
            serde_json::to_value(&actual).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        let actual_history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
        assert_eq!(actual_history, expected_history);
        assert_eq!(
            std::fs::read(draft_path(&dir, &draft.id).unwrap()).unwrap(),
            expected_draft
        );
        assert_eq!(resource_bytes(project_file_bytes(&dir)), expected_resources);
        assert_eq!(
            reopened
                .get_draft_state(&id, &draft.id)
                .unwrap()
                .project
                .schema_version,
            crate::PROJECT_SCHEMA_VERSION
        );
        for (draft_id, bytes) in &retained_drafts {
            reopened.get_draft(&id, draft_id).unwrap();
            let error = reopened.get_draft_state(&id, draft_id).unwrap_err();
            assert_eq!(error.code, ErrorCode::RevisionConflict);
            assert!(error.retryable);
            assert_eq!(
                std::fs::read(draft_path(&dir, draft_id).unwrap()).unwrap(),
                *bytes
            );
        }
        let stable = project_file_bytes(&dir);
        reopened.get_project(&id).unwrap();
        assert_eq!(project_file_bytes(&dir), stable);
        reopened.redo(&id, actual.revision).unwrap();
        let redone = reopened.get_project(&id).unwrap();
        assert_eq!(redone.schema_version, crate::PROJECT_SCHEMA_VERSION);
        assert_eq!(
            redone.find_item(&item).unwrap().visual_properties().matte,
            visual.matte
        );
        assert_eq!(resource_bytes(project_file_bytes(&dir)), expected_resources);
        reopened.undo(&id, redone.revision).unwrap();
        assert_eq!(resource_bytes(project_file_bytes(&dir)), expected_resources);
        assert_no_managed_transaction_files(&dir);
    }
    #[test]
    fn invalid_ordered_effect_retained_generations_fail_before_any_resource_or_state_publication() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/extended-visual-animation-v1.json"
        ))
        .unwrap();
        let a = &fixture["orderedEffectCases"]["orders"]["shadeThenWash"];
        let b = &fixture["orderedEffectCases"]["orders"]["washThenShade"];
        for location in ["current", "undo", "redo", "component", "draft"] {
            for invalid in ["effect", "target"] {
                let (core, _) = core();
                let (id, item, dir) = preset_legacy_resource_fixture(&core);
                core.get_project(&id).unwrap();
                for stack in [a, b] {
                    let revision = core.get_project(&id).unwrap().revision;
                    core.edit(&id, revision, serde_json::from_value(serde_json::json!({"operation":"update_item","itemId":item,"effects":stack})).unwrap()).unwrap();
                }
                let revision = core.get_project(&id).unwrap().revision;
                core.undo(&id, revision).unwrap();
                let revision = core.get_project(&id).unwrap().revision;
                let draft = core.create_draft(&id, revision, vec![serde_json::from_value(serde_json::json!({"operation":"update_item","itemId":item,"effects":b})).unwrap()], None).unwrap();
                let mut project: serde_json::Value = read_json(&project_path(&dir)).unwrap();
                let mut history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
                project["schemaVersion"] = serde_json::json!(34);
                project
                    .as_object_mut()
                    .unwrap()
                    .remove("narrationManifests");
                project.as_object_mut().unwrap().remove("audioBuses");
                project.as_object_mut().unwrap().remove("soundDefinitions");
                for key in ["undo", "redo"] {
                    for state in history[key].as_array_mut().unwrap() {
                        state["schemaVersion"] = serde_json::json!(34);
                        state.as_object_mut().unwrap().remove("narrationManifests");
                        state.as_object_mut().unwrap().remove("audioBuses");
                        state.as_object_mut().unwrap().remove("soundDefinitions");
                    }
                }
                let channel = serde_json::json!({"property":"effect.vignette_amount","target":{"kind":"effect","scope":"root","id":"missing"},"keyframes":[{"timeMs":0,"value":{"type":"scalar","value":0.5},"curve":"hold"}]});
                if location == "draft" {
                    let mut raw: serde_json::Value =
                        read_json(&draft_path(&dir, &draft.id).unwrap()).unwrap();
                    raw["operations"][0] = if invalid == "effect" {
                        serde_json::json!({"operation":"update_item","itemId":item,"effects":[{"type":"vignette","id":"shade","amount":1.1}]})
                    } else {
                        serde_json::json!({"operation":"set_animation_channels","itemId":item,"animationChannels":[channel]})
                    };
                    write_json_atomic(&draft_path(&dir, &draft.id).unwrap(), &raw).unwrap();
                } else {
                    let state = match location {
                        "undo" => history["undo"].as_array_mut().unwrap().last_mut().unwrap(),
                        "redo" => history["redo"].as_array_mut().unwrap().last_mut().unwrap(),
                        _ => &mut project,
                    };
                    let component_scope = if location == "component" {
                        Some(format!(
                            "component:{}",
                            state["components"][0]["id"].as_str().unwrap()
                        ))
                    } else {
                        None
                    };
                    let leaf = if location == "component" {
                        &mut state["components"][0]["tracks"][0]["items"][1]
                    } else {
                        state["tracks"][1]["items"]
                            .as_array_mut()
                            .unwrap()
                            .iter_mut()
                            .find(|leaf| leaf["id"] == item)
                            .unwrap()
                    };
                    if invalid == "effect" {
                        leaf["effects"] =
                            serde_json::json!([{"type":"vignette","id":"shade","amount":1.1}]);
                    } else {
                        leaf["effects"] = a.clone();
                        let mut scoped = channel.clone();
                        if let Some(scope) = &component_scope {
                            scoped["target"]["scope"] = serde_json::json!(scope);
                        }
                        leaf["animationChannels"] = serde_json::json!([scoped]);
                    }
                }
                write_json_atomic(&project_path(&dir), &project).unwrap();
                write_json_atomic(&history_path(&dir), &history).unwrap();
                let before = project_file_bytes(&dir);
                let error = EditorCore::new(core.paths().clone())
                    .get_project(&id)
                    .unwrap_err();
                assert!(!error.retryable, "{location}/{invalid}: {error:?}");
                assert_eq!(
                    error.code,
                    if invalid == "target" {
                        ErrorCode::ItemNotFound
                    } else {
                        ErrorCode::InvalidArgument
                    },
                    "{location}/{invalid}: {error:?}"
                );
                assert_eq!(project_file_bytes(&dir), before, "{location}/{invalid}");
                assert_no_managed_transaction_files(&dir);
            }
        }
    }

    #[test]
    fn genuine_schema34_ordered_effect_adoption_preserves_all_orders_resources_and_provenance() {
        let (core, _) = core();
        let (id, item, dir) = preset_legacy_resource_fixture(&core);
        core.get_project(&id).unwrap();
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/extended-visual-animation-v1.json"
        ))
        .unwrap();
        let a = &fixture["orderedEffectCases"]["orders"]["shadeThenWash"];
        let b = &fixture["orderedEffectCases"]["orders"]["washThenShade"];
        let revision = core.get_project(&id).unwrap().revision;
        core.edit(
            &id,
            revision,
            serde_json::from_value(
                serde_json::json!({"operation":"update_item","itemId":item,"effects":a}),
            )
            .unwrap(),
        )
        .unwrap();
        let revision = core.get_project(&id).unwrap().revision;
        core.edit(&id, revision, preset_edit(&item, 1)).unwrap();
        let revision = core.get_project(&id).unwrap().revision;
        core.edit(
            &id,
            revision,
            serde_json::from_value(
                serde_json::json!({"operation":"update_item","itemId":item,"effects":b}),
            )
            .unwrap(),
        )
        .unwrap();
        let revision = core.get_project(&id).unwrap().revision;
        core.undo(&id, revision).unwrap();
        let expected = core.get_project(&id).unwrap();
        let draft = core
            .create_draft(
                &id,
                expected.revision,
                vec![
                    serde_json::from_value(
                        serde_json::json!({"operation":"update_item","itemId":item,"effects":b}),
                    )
                    .unwrap(),
                ],
                None,
            )
            .unwrap();
        let expected_history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
        assert!(!expected.assets.is_empty());
        assert!(!expected.fonts.is_empty());
        let visual = expected.find_item(&item).unwrap().visual_properties();
        let typed_a: Vec<crate::VisualEffect> = serde_json::from_value(a.clone()).unwrap();
        let typed_b: Vec<crate::VisualEffect> = serde_json::from_value(b.clone()).unwrap();
        assert_eq!(visual.effects, typed_a);
        assert!(
            visual.masks.is_empty()
                && visual.matte.is_none()
                && visual.blend_mode == crate::BlendMode::Normal
        );
        assert!(
            expected_history["redo"]
                .as_array()
                .unwrap()
                .iter()
                .any(|generation| generation["tracks"][1]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|entry| entry["id"] == item
                        && entry["effects"] == serde_json::to_value(&typed_b).unwrap()))
        );
        assert!(!visual.animation_preset_provenance.is_empty());
        assert!(!expected_history["undo"].as_array().unwrap().is_empty());
        assert!(!expected_history["redo"].as_array().unwrap().is_empty());
        let expected_draft = std::fs::read(draft_path(&dir, &draft.id).unwrap()).unwrap();
        let mut retained_drafts = Vec::new();
        for (suffix, base_revision) in [
            (
                "stale",
                expected_history["undo"].as_array().unwrap().last().unwrap()["revision"]
                    .as_u64()
                    .unwrap(),
            ),
            ("unavailable", 999),
        ] {
            let mut raw: serde_json::Value = serde_json::from_slice(&expected_draft).unwrap();
            let draft_id = format!("{}-{suffix}", draft.id);
            raw["id"] = serde_json::json!(draft_id);
            raw["baseRevision"] = serde_json::json!(base_revision);
            let path = draft_path(&dir, &draft_id).unwrap();
            write_json_atomic(&path, &raw).unwrap();
            retained_drafts.push((draft_id, std::fs::read(path).unwrap()));
        }

        let resource_bytes = |files: BTreeMap<PathBuf, Vec<u8>>| {
            files
                .into_iter()
                .filter(|(path, _)| {
                    path.starts_with(dir.join("assets")) || path.starts_with(dir.join("fonts"))
                })
                .collect::<BTreeMap<_, _>>()
        };
        let expected_resources = resource_bytes(project_file_bytes(&dir));
        let mut legacy = serde_json::to_value(&expected).unwrap();
        legacy["schemaVersion"] = serde_json::json!(34);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        write_json_atomic(&project_path(&dir), &legacy).unwrap();
        let mut legacy_history = expected_history.clone();
        for project in legacy_history["undo"].as_array_mut().unwrap() {
            project["schemaVersion"] = serde_json::json!(34);
            project
                .as_object_mut()
                .unwrap()
                .remove("narrationManifests");
            project.as_object_mut().unwrap().remove("audioBuses");
            project.as_object_mut().unwrap().remove("soundDefinitions");
        }
        for project in legacy_history["redo"].as_array_mut().unwrap() {
            project["schemaVersion"] = serde_json::json!(34);
            project
                .as_object_mut()
                .unwrap()
                .remove("narrationManifests");
            project.as_object_mut().unwrap().remove("audioBuses");
            project.as_object_mut().unwrap().remove("soundDefinitions");
        }
        write_json_atomic(&history_path(&dir), &legacy_history).unwrap();
        let reopened = EditorCore::new(core.paths().clone());
        let actual = reopened.get_project(&id).unwrap();
        assert_eq!(
            serde_json::to_value(&actual).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        let actual_history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
        assert_eq!(actual_history, expected_history);
        assert_eq!(
            std::fs::read(draft_path(&dir, &draft.id).unwrap()).unwrap(),
            expected_draft
        );
        assert_eq!(resource_bytes(project_file_bytes(&dir)), expected_resources);
        assert_eq!(
            reopened
                .get_draft_state(&id, &draft.id)
                .unwrap()
                .project
                .schema_version,
            crate::PROJECT_SCHEMA_VERSION
        );
        for (draft_id, bytes) in &retained_drafts {
            reopened.get_draft(&id, draft_id).unwrap();
            let error = reopened.get_draft_state(&id, draft_id).unwrap_err();
            assert_eq!(error.code, ErrorCode::RevisionConflict);
            assert!(error.retryable);
            assert_eq!(
                std::fs::read(draft_path(&dir, draft_id).unwrap()).unwrap(),
                *bytes
            );
        }
        let stable = project_file_bytes(&dir);
        reopened.get_project(&id).unwrap();
        assert_eq!(project_file_bytes(&dir), stable);
        reopened.redo(&id, actual.revision).unwrap();
        let redone = reopened.get_project(&id).unwrap();
        assert_eq!(redone.schema_version, crate::PROJECT_SCHEMA_VERSION);
        assert_eq!(
            redone.find_item(&item).unwrap().visual_properties().effects,
            typed_b
        );
        assert_eq!(resource_bytes(project_file_bytes(&dir)), expected_resources);
        reopened.undo(&id, redone.revision).unwrap();
        assert_eq!(resource_bytes(project_file_bytes(&dir)), expected_resources);
        assert_no_managed_transaction_files(&dir);
    }
    #[test]
    fn blend_normal_and_multiply_edits_preserve_staged_resources_and_fault_generations() {
        composition_edits_preserve_staged_resources_and_fault_generations(true);
    }
    fn composition_edits_preserve_staged_resources_and_fault_generations(blend: bool) {
        for reference in [false, true] {
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let (core, _) = core();
                let (id, item, dir) = preset_legacy_resource_fixture(&core);
                let raw: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(project_path(&dir)).unwrap()).unwrap();
                let provider = raw["tracks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .flat_map(|t| t["items"].as_array().unwrap())
                    .find(|i| i["type"] == "text")
                    .unwrap()["id"]
                    .as_str()
                    .unwrap();
                let edit:EditOperation=serde_json::from_value(if blend {serde_json::json!({"operation":"update_item","itemId":item,"blendMode":if reference {"normal"} else {"multiply"}})} else if reference {serde_json::json!({"operation":"update_item","itemId":item,"matte":{"sourceId":provider,"channel":"luma"}})}else{serde_json::json!({"operation":"update_item","itemId":item,"matteOnly":true})}).unwrap();
                let before = project_file_bytes(&dir);
                set_persistence_fault(&core, phase);
                let result = core.edit(&id, 1, edit.clone());
                if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert_eq!(
                        result.unwrap_err().code,
                        ErrorCode::InternalError,
                        "{reference}/{phase:?}"
                    );
                    assert_eq!(project_file_bytes(&dir), before, "{reference}/{phase:?}");
                    assert!(!transaction_path(&dir).exists());
                    core.edit(&id, 1, edit).unwrap();
                } else {
                    assert_eq!(result.unwrap().revision, 2, "{reference}/{phase:?}");
                }
                let reopened = EditorCore::new(core.paths().clone());
                let current = reopened.get_project(&id).unwrap();
                assert_eq!(current.revision, 2);
                assert_eq!(current.schema_version, crate::PROJECT_SCHEMA_VERSION);
                let visual = current.find_item(&item).unwrap().visual_properties();
                if blend {
                    assert_eq!(visual.blend_mode.is_normal(), reference);
                    assert!(visual.matte.is_none());
                    assert!(!visual.matte_only);
                } else {
                    assert_eq!(visual.matte.is_some(), reference);
                    assert_eq!(visual.matte_only, !reference);
                }
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert!(
                    history
                        .undo
                        .iter()
                        .chain(&history.redo)
                        .all(|p| p.schema_version == crate::PROJECT_SCHEMA_VERSION)
                );
                let stable = project_file_bytes(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
                assert_no_managed_transaction_files(&dir);
            }
        }
    }

    fn ordered_generation_reference(
        core: &EditorCore,
        id: &str,
        dir: &Path,
    ) -> (tempfile::TempDir, EditorCore, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let projects = root.path().join("projects");
        let target = projects.join(id);
        for (path, bytes) in project_file_bytes(dir) {
            let destination = target.join(path.strip_prefix(dir).unwrap());
            std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
            std::fs::write(destination, bytes).unwrap();
        }
        let reference = EditorCore::new(
            PathPolicy::new(projects, [root.path()], root.path().join("exports")).unwrap(),
        )
        .with_font_config(core.font_config.clone());
        reference.get_project(id).unwrap();
        (root, reference, target)
    }
    fn ordered_resource_bytes(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        project_file_bytes(dir)
            .into_iter()
            .filter(|(path, _)| {
                path.starts_with(dir.join("assets")) || path.starts_with(dir.join("fonts"))
            })
            .map(|(path, bytes)| (path.strip_prefix(dir).unwrap().to_owned(), bytes))
            .collect()
    }
    #[test]
    fn ordered_effect_edits_preserve_staged_resources_and_fault_generations() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/extended-visual-animation-v1.json"
        ))
        .unwrap();
        for order in ["shadeThenWash", "washThenShade"] {
            let stack = &fixture["orderedEffectCases"]["orders"][order];
            let expected: Vec<crate::VisualEffect> = serde_json::from_value(stack.clone()).unwrap();
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let (core, _) = core();
                let (id, item, dir) = preset_legacy_resource_fixture(&core);
                let edit: EditOperation = serde_json::from_value(
                    serde_json::json!({"operation":"update_item","itemId":item,"effects":stack}),
                )
                .unwrap();
                let (_reference_root, reference, reference_dir) =
                    ordered_generation_reference(&core, &id, &dir);
                let expected_base = reference.get_project(&id).unwrap();
                let mut expected_history: History =
                    read_json(&history_path(&reference_dir)).unwrap();
                push_undo(&mut expected_history, &expected_base);
                let expected_resources = ordered_resource_bytes(&reference_dir);
                let expected_drafts = project_file_bytes(&reference_dir)
                    .into_iter()
                    .filter(|(path, _)| path.starts_with(reference_dir.join("drafts")))
                    .map(|(path, bytes)| {
                        (path.strip_prefix(&reference_dir).unwrap().to_owned(), bytes)
                    })
                    .collect::<BTreeMap<_, _>>();
                let before = project_file_bytes(&dir);
                set_persistence_fault(&core, phase);
                let result = core.edit(&id, 1, edit.clone());
                if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert_eq!(
                        result.unwrap_err().code,
                        ErrorCode::InternalError,
                        "{order}/{phase:?}"
                    );
                    assert_eq!(project_file_bytes(&dir), before, "{order}/{phase:?}");
                    assert!(!transaction_path(&dir).exists());
                    core.edit(&id, 1, edit).unwrap();
                } else {
                    assert_eq!(result.unwrap().revision, 2, "{order}/{phase:?}");
                }
                let reopened = EditorCore::new(core.paths().clone());
                let current = reopened.get_project(&id).unwrap();
                assert_eq!(current.revision, 2);
                assert_eq!(current.schema_version, crate::PROJECT_SCHEMA_VERSION);
                let visual = current.find_item(&item).unwrap().visual_properties();
                assert_eq!(visual.effects, expected, "{order}/{phase:?}");
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert!(
                    history
                        .undo
                        .iter()
                        .chain(&history.redo)
                        .all(|p| p.schema_version == crate::PROJECT_SCHEMA_VERSION)
                );
                assert_eq!(
                    serde_json::to_value(&history).unwrap(),
                    serde_json::to_value(&expected_history).unwrap(),
                    "{order}/{phase:?}"
                );
                assert_eq!(
                    ordered_resource_bytes(&dir),
                    expected_resources,
                    "{order}/{phase:?}"
                );
                let actual_drafts = project_file_bytes(&dir)
                    .into_iter()
                    .filter(|(path, _)| path.starts_with(dir.join("drafts")))
                    .map(|(path, bytes)| (path.strip_prefix(&dir).unwrap().to_owned(), bytes))
                    .collect::<BTreeMap<_, _>>();
                assert_eq!(actual_drafts, expected_drafts, "{order}/{phase:?}");
                let stable = project_file_bytes(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
                assert_no_managed_transaction_files(&dir);
                reopened.undo(&id, current.revision).unwrap();
                assert_eq!(
                    reopened
                        .get_project(&id)
                        .unwrap()
                        .find_item(&item)
                        .unwrap()
                        .visual_properties()
                        .effects,
                    expected_base
                        .find_item(&item)
                        .unwrap()
                        .visual_properties()
                        .effects
                );
                let undone = reopened.get_project(&id).unwrap();
                reopened.redo(&id, undone.revision).unwrap();
                assert_eq!(
                    reopened
                        .get_project(&id)
                        .unwrap()
                        .find_item(&item)
                        .unwrap()
                        .visual_properties()
                        .effects,
                    expected
                );
                assert_eq!(ordered_resource_bytes(&dir), expected_resources);
            }
        }
    }

    #[test]
    fn matte_draft_mutations_keep_legacy_migration_atomic_and_commit_removes_draft() {
        composition_draft_mutations_keep_legacy_migration_atomic(false);
    }
    #[test]
    fn blend_draft_mutations_keep_legacy_migration_atomic_and_commit_removes_draft() {
        composition_draft_mutations_keep_legacy_migration_atomic(true);
    }
    fn composition_draft_mutations_keep_legacy_migration_atomic(blend: bool) {
        for action in ["create", "update", "rebase", "commit"] {
            for phase in [
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
            ] {
                if phase == PersistencePhase::AfterDraftCleanup && action != "commit" {
                    continue;
                }
                let (core, _) = core();
                let (id, item, dir) = preset_legacy_resource_fixture(&core);
                let edit: EditOperation = serde_json::from_value(
                    if blend {serde_json::json!({"operation":"update_item","itemId":item,"blendMode":"multiply"})} else {serde_json::json!({"operation":"update_item","itemId":item,"matteOnly":true})},
                )
                .unwrap();
                let draft = core.create_draft(&id, 1, vec![edit.clone()], None).unwrap();
                let mut history: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(history_path(&dir)).unwrap()).unwrap();
                history["undo"][0]["schemaVersion"] =
                    serde_json::json!(if blend { 34 } else { 33 });
                if history["undo"][0]["schemaVersion"]
                    .as_u64()
                    .is_some_and(|version| version < 47)
                {
                    history["undo"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("narrationManifests");
                }
                history["undo"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("audioBuses");
                history["undo"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("soundDefinitions");
                std::fs::write(history_path(&dir), serde_json::to_vec(&history).unwrap()).unwrap();
                let before = project_file_bytes(&dir);
                set_persistence_fault(&core, phase);
                let result = match action {
                    "create" => core.create_draft(&id, 1, vec![edit], None).map(|_| ()),
                    "update" => core
                        .update_draft(&id, &draft.id, 1, vec![edit], Some("new".into()))
                        .map(|_| ()),
                    "rebase" => core.rebase_draft(&id, &draft.id, 1).map(|_| ()),
                    "commit" => core.commit_draft(&id, &draft.id, 1).map(|_| ()),
                    _ => unreachable!(),
                };
                if phase == PersistencePhase::BeforeJournal {
                    assert_eq!(result.unwrap_err().code, ErrorCode::InternalError);
                    assert_eq!(project_file_bytes(&dir), before);
                } else {
                    result.unwrap();
                    let reopened = EditorCore::new(core.paths().clone());
                    let current = reopened.get_project(&id).unwrap();
                    assert_eq!(current.schema_version, crate::PROJECT_SCHEMA_VERSION);
                    assert_eq!(current.revision, if action == "commit" { 2 } else { 1 });
                    assert_eq!(
                        draft_path(&dir, &draft.id).unwrap().exists(),
                        action != "commit"
                    );
                    let history: History = read_json(&history_path(&dir)).unwrap();
                    assert!(
                        history
                            .undo
                            .iter()
                            .chain(&history.redo)
                            .all(|p| p.schema_version == crate::PROJECT_SCHEMA_VERSION)
                    );
                    let stable = project_file_bytes(&dir);
                    reopened.get_project(&id).unwrap();
                    assert_eq!(project_file_bytes(&dir), stable);
                }
                assert_no_managed_transaction_files(&dir);
            }
        }
    }
    #[test]
    fn ordered_effect_draft_mutations_keep_adoption_atomic_and_recover_complete_orders() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/extended-visual-animation-v1.json"
        ))
        .unwrap();
        let a = &fixture["orderedEffectCases"]["orders"]["shadeThenWash"];
        let b = &fixture["orderedEffectCases"]["orders"]["washThenShade"];
        let typed_a: Vec<crate::VisualEffect> = serde_json::from_value(a.clone()).unwrap();
        let typed_b: Vec<crate::VisualEffect> = serde_json::from_value(b.clone()).unwrap();
        for action in ["create", "update", "rebase", "commit"] {
            for phase in [
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
            ] {
                if phase == PersistencePhase::AfterDraftCleanup && action != "commit" {
                    continue;
                }
                let (core, _) = core();
                let (id, item, dir) = preset_legacy_resource_fixture(&core);
                core.edit(
                    &id,
                    1,
                    serde_json::from_value(
                        serde_json::json!({"operation":"update_item","itemId":item,"effects":a}),
                    )
                    .unwrap(),
                )
                .unwrap();
                let revision = core.get_project(&id).unwrap().revision;
                let edit: EditOperation = serde_json::from_value(
                    serde_json::json!({"operation":"update_item","itemId":item,"effects":b}),
                )
                .unwrap();
                let draft = core
                    .create_draft(&id, revision, vec![edit.clone()], None)
                    .unwrap();
                let mut history: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(history_path(&dir)).unwrap()).unwrap();
                history["undo"][0]["schemaVersion"] = serde_json::json!(34);
                history["undo"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("narrationManifests");
                history["undo"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("audioBuses");
                history["undo"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("soundDefinitions");
                std::fs::write(history_path(&dir), serde_json::to_vec(&history).unwrap()).unwrap();
                let (_reference_root, reference, reference_dir) =
                    ordered_generation_reference(&core, &id, &dir);
                let expected_base = reference.get_project(&id).unwrap();
                let mut expected_history: History =
                    read_json(&history_path(&reference_dir)).unwrap();
                if action == "commit" {
                    push_undo(&mut expected_history, &expected_base);
                }
                let expected_resources = ordered_resource_bytes(&reference_dir);
                let expected_operations = reference.get_draft(&id, &draft.id).unwrap().operations;
                let before = project_file_bytes(&dir);
                set_persistence_fault(&core, phase);
                let result = match action {
                    "create" => core
                        .create_draft(&id, revision, vec![edit], None)
                        .map(|created| created.id),
                    "update" => core
                        .update_draft(&id, &draft.id, revision, vec![edit], Some("new".into()))
                        .map(|_| draft.id.clone()),
                    "rebase" => core
                        .rebase_draft(&id, &draft.id, revision)
                        .map(|_| draft.id.clone()),
                    "commit" => core
                        .commit_draft(&id, &draft.id, revision)
                        .map(|_| draft.id.clone()),
                    _ => unreachable!(),
                };
                if phase == PersistencePhase::BeforeJournal {
                    assert_eq!(result.unwrap_err().code, ErrorCode::InternalError);
                    assert_eq!(project_file_bytes(&dir), before);
                } else {
                    let affected_id = result.unwrap();
                    let reopened = EditorCore::new(core.paths().clone());
                    let current = reopened.get_project(&id).unwrap();
                    if action != "commit" {
                        let retained = reopened.get_draft(&id, &affected_id).unwrap();
                        assert_eq!(retained.base_revision, revision);
                        assert_eq!(
                            serde_json::to_value(&retained.operations).unwrap(),
                            serde_json::to_value(&expected_operations).unwrap()
                        );
                        assert_eq!(
                            reopened
                                .get_draft_state(&id, &affected_id)
                                .unwrap()
                                .project
                                .find_item(&item)
                                .unwrap()
                                .visual_properties()
                                .effects,
                            typed_b
                        );
                        if action == "update" {
                            assert_eq!(retained.label.as_deref(), Some("new"));
                        }
                        if action == "create" {
                            assert_ne!(affected_id, draft.id);
                            reopened.get_draft(&id, &draft.id).unwrap();
                        }
                    }
                    assert_eq!(current.schema_version, crate::PROJECT_SCHEMA_VERSION);
                    assert_eq!(
                        current.revision,
                        if action == "commit" {
                            revision + 1
                        } else {
                            revision
                        }
                    );
                    assert_eq!(
                        draft_path(&dir, &draft.id).unwrap().exists(),
                        action != "commit"
                    );
                    assert_eq!(
                        current
                            .find_item(&item)
                            .unwrap()
                            .visual_properties()
                            .effects,
                        if action == "commit" {
                            typed_b.clone()
                        } else {
                            typed_a.clone()
                        },
                        "{action}/{phase:?}"
                    );
                    if action != "commit" {
                        assert_eq!(
                            reopened
                                .get_draft_state(&id, &draft.id)
                                .unwrap()
                                .project
                                .find_item(&item)
                                .unwrap()
                                .visual_properties()
                                .effects,
                            typed_b,
                            "{action}/{phase:?}"
                        );
                    }
                    let history: History = read_json(&history_path(&dir)).unwrap();
                    assert!(
                        history
                            .undo
                            .iter()
                            .chain(&history.redo)
                            .all(|p| p.schema_version == crate::PROJECT_SCHEMA_VERSION)
                    );
                    assert_eq!(
                        serde_json::to_value(&history).unwrap(),
                        serde_json::to_value(&expected_history).unwrap(),
                        "{action}/{phase:?}"
                    );
                    assert_eq!(
                        ordered_resource_bytes(&dir),
                        expected_resources,
                        "{action}/{phase:?}"
                    );
                    if action != "commit" {
                        assert_eq!(
                            serde_json::to_value(
                                reopened.get_draft(&id, &draft.id).unwrap().operations
                            )
                            .unwrap(),
                            serde_json::to_value(&expected_operations).unwrap()
                        );
                    }
                    let stable = project_file_bytes(&dir);
                    reopened.get_project(&id).unwrap();
                    assert_eq!(project_file_bytes(&dir), stable);
                    if action == "commit" {
                        reopened.undo(&id, current.revision).unwrap();
                        let undone = reopened.get_project(&id).unwrap();
                        assert_eq!(
                            undone.find_item(&item).unwrap().visual_properties().effects,
                            typed_a
                        );
                        reopened.redo(&id, undone.revision).unwrap();
                        assert_eq!(
                            reopened
                                .get_project(&id)
                                .unwrap()
                                .find_item(&item)
                                .unwrap()
                                .visual_properties()
                                .effects,
                            typed_b
                        );
                        assert_eq!(ordered_resource_bytes(&dir), expected_resources);
                    }
                }
                assert_no_managed_transaction_files(&dir);
            }
        }
    }
    #[test]
    fn genuine_schema35_parameterized_effect_adoption_preserves_all_orders_resources_and_provenance()
     {
        let (core, _) = core();
        let (id, item, dir) = preset_legacy_resource_fixture(&core);
        core.get_project(&id).unwrap();
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/extended-visual-animation-v1.json"
        ))
        .unwrap();
        let a = &fixture["orderedEffectCases"]["orders"]["shadeThenWash"];
        let b = &fixture["orderedEffectCases"]["orders"]["washThenShade"];
        let revision = core.get_project(&id).unwrap().revision;
        core.edit(
            &id,
            revision,
            serde_json::from_value(
                serde_json::json!({"operation":"update_item","itemId":item,"effects":a}),
            )
            .unwrap(),
        )
        .unwrap();
        let revision = core.get_project(&id).unwrap().revision;
        core.edit(&id, revision, preset_edit(&item, 1)).unwrap();
        let revision = core.get_project(&id).unwrap().revision;
        core.edit(
            &id,
            revision,
            serde_json::from_value(
                serde_json::json!({"operation":"update_item","itemId":item,"effects":b}),
            )
            .unwrap(),
        )
        .unwrap();
        let revision = core.get_project(&id).unwrap().revision;
        core.undo(&id, revision).unwrap();
        let expected = core.get_project(&id).unwrap();
        let draft = core
            .create_draft(
                &id,
                expected.revision,
                vec![
                    serde_json::from_value(
                        serde_json::json!({"operation":"update_item","itemId":item,"effects":b}),
                    )
                    .unwrap(),
                ],
                None,
            )
            .unwrap();
        let expected_history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
        assert!(!expected.assets.is_empty());
        assert!(!expected.fonts.is_empty());
        let visual = expected.find_item(&item).unwrap().visual_properties();
        let typed_a: Vec<crate::VisualEffect> = serde_json::from_value(a.clone()).unwrap();
        let typed_b: Vec<crate::VisualEffect> = serde_json::from_value(b.clone()).unwrap();
        assert_eq!(visual.effects, typed_a);
        assert!(
            visual.masks.is_empty()
                && visual.matte.is_none()
                && visual.blend_mode == crate::BlendMode::Normal
        );
        assert!(
            expected_history["redo"]
                .as_array()
                .unwrap()
                .iter()
                .any(|generation| generation["tracks"][1]["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|entry| entry["id"] == item
                        && entry["effects"] == serde_json::to_value(&typed_b).unwrap()))
        );
        assert!(!visual.animation_preset_provenance.is_empty());
        assert!(!expected_history["undo"].as_array().unwrap().is_empty());
        assert!(!expected_history["redo"].as_array().unwrap().is_empty());
        let expected_draft = std::fs::read(draft_path(&dir, &draft.id).unwrap()).unwrap();
        let mut retained_drafts = Vec::new();
        for (suffix, base_revision) in [
            (
                "stale",
                expected_history["undo"].as_array().unwrap().last().unwrap()["revision"]
                    .as_u64()
                    .unwrap(),
            ),
            ("unavailable", 999),
        ] {
            let mut raw: serde_json::Value = serde_json::from_slice(&expected_draft).unwrap();
            let draft_id = format!("{}-{suffix}", draft.id);
            raw["id"] = serde_json::json!(draft_id);
            raw["baseRevision"] = serde_json::json!(base_revision);
            let path = draft_path(&dir, &draft_id).unwrap();
            write_json_atomic(&path, &raw).unwrap();
            retained_drafts.push((draft_id, std::fs::read(path).unwrap()));
        }

        let resource_bytes = |files: BTreeMap<PathBuf, Vec<u8>>| {
            files
                .into_iter()
                .filter(|(path, _)| {
                    path.starts_with(dir.join("assets")) || path.starts_with(dir.join("fonts"))
                })
                .collect::<BTreeMap<_, _>>()
        };
        let expected_resources = resource_bytes(project_file_bytes(&dir));
        let mut legacy = serde_json::to_value(&expected).unwrap();
        legacy["schemaVersion"] = serde_json::json!(35);
        legacy.as_object_mut().unwrap().remove("narrationManifests");
        legacy.as_object_mut().unwrap().remove("audioBuses");
        legacy.as_object_mut().unwrap().remove("soundDefinitions");
        write_json_atomic(&project_path(&dir), &legacy).unwrap();
        let mut legacy_history = expected_history.clone();
        for project in legacy_history["undo"].as_array_mut().unwrap() {
            project["schemaVersion"] = serde_json::json!(35);
            project
                .as_object_mut()
                .unwrap()
                .remove("narrationManifests");
            project.as_object_mut().unwrap().remove("audioBuses");
            project.as_object_mut().unwrap().remove("soundDefinitions");
        }
        for project in legacy_history["redo"].as_array_mut().unwrap() {
            project["schemaVersion"] = serde_json::json!(35);
            project
                .as_object_mut()
                .unwrap()
                .remove("narrationManifests");
            project.as_object_mut().unwrap().remove("audioBuses");
            project.as_object_mut().unwrap().remove("soundDefinitions");
        }
        write_json_atomic(&history_path(&dir), &legacy_history).unwrap();
        let reopened = EditorCore::new(core.paths().clone());
        let actual = reopened.get_project(&id).unwrap();
        assert_eq!(
            serde_json::to_value(&actual).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        let actual_history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
        assert_eq!(actual_history, expected_history);
        assert_eq!(
            std::fs::read(draft_path(&dir, &draft.id).unwrap()).unwrap(),
            expected_draft
        );
        assert_eq!(resource_bytes(project_file_bytes(&dir)), expected_resources);
        assert_eq!(
            reopened
                .get_draft_state(&id, &draft.id)
                .unwrap()
                .project
                .schema_version,
            crate::PROJECT_SCHEMA_VERSION
        );
        for (draft_id, bytes) in &retained_drafts {
            reopened.get_draft(&id, draft_id).unwrap();
            let error = reopened.get_draft_state(&id, draft_id).unwrap_err();
            assert_eq!(error.code, ErrorCode::RevisionConflict);
            assert!(error.retryable);
            assert_eq!(
                std::fs::read(draft_path(&dir, draft_id).unwrap()).unwrap(),
                *bytes
            );
        }
        let stable = project_file_bytes(&dir);
        reopened.get_project(&id).unwrap();
        assert_eq!(project_file_bytes(&dir), stable);
        reopened.redo(&id, actual.revision).unwrap();
        let redone = reopened.get_project(&id).unwrap();
        assert_eq!(redone.schema_version, crate::PROJECT_SCHEMA_VERSION);
        assert_eq!(
            redone.find_item(&item).unwrap().visual_properties().effects,
            typed_b
        );
        assert_eq!(resource_bytes(project_file_bytes(&dir)), expected_resources);
        reopened.undo(&id, redone.revision).unwrap();
        assert_eq!(resource_bytes(project_file_bytes(&dir)), expected_resources);
        assert_no_managed_transaction_files(&dir);
    }
    #[test]
    fn parameterized_effect_retained_source_guards_reject_before_state_or_resource_publication() {
        for location in ["current", "undo", "redo", "component", "draft"] {
            for invalid in ["premature", "malformed", "future"] {
                let (core, _) = core();
                let (id, item, dir) = preset_legacy_resource_fixture(&core);
                core.get_project(&id).unwrap();
                let fixture: serde_json::Value = serde_json::from_str(include_str!(
                    "../../../contracts/parameterized-effects-v1.json"
                ))
                .unwrap();
                let grade = fixture["nativeWitness"]["primary"]["effect"].clone();
                for effect in [grade.clone(), fixture["nativeWitness"]["identity"].clone()] {
                    let revision = core.get_project(&id).unwrap().revision;
                    core.edit(&id, revision, serde_json::from_value(serde_json::json!({"operation":"update_item","itemId":item,"effects":[effect]})).unwrap()).unwrap();
                }
                let revision = core.get_project(&id).unwrap().revision;
                core.undo(&id, revision).unwrap();
                let revision = core.get_project(&id).unwrap().revision;
                let draft = core.create_draft(&id, revision, vec![serde_json::from_value(serde_json::json!({"operation":"update_item","itemId":item,"effects":[grade]})).unwrap()], None).unwrap();
                let mut project: serde_json::Value = read_json(&project_path(&dir)).unwrap();
                let mut history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
                if location == "draft" {
                    let mut raw: serde_json::Value =
                        read_json(&draft_path(&dir, &draft.id).unwrap()).unwrap();
                    if invalid == "premature" {
                        // Authentic old base has no newly introduced record; only the
                        // matched-source draft attempts to introduce the new kind.
                        project["schemaVersion"] = serde_json::json!(35);
                        project
                            .as_object_mut()
                            .unwrap()
                            .remove("narrationManifests");
                        project.as_object_mut().unwrap().remove("audioBuses");
                        project.as_object_mut().unwrap().remove("soundDefinitions");
                        for entry in project["tracks"][1]["items"].as_array_mut().unwrap() {
                            entry.as_object_mut().unwrap().remove("effects");
                        }
                    } else if invalid == "future" {
                        project["schemaVersion"] =
                            serde_json::json!(crate::PROJECT_SCHEMA_VERSION + 1);
                    } else {
                        raw["operations"][0]["effects"][0]["saturation"] = serde_json::json!(2.1);
                    }
                    write_json_atomic(&draft_path(&dir, &draft.id).unwrap(), &raw).unwrap();
                } else {
                    let state = match location {
                        "undo" => history["undo"].as_array_mut().unwrap().last_mut().unwrap(),
                        "redo" => history["redo"].as_array_mut().unwrap().last_mut().unwrap(),
                        _ => &mut project,
                    };
                    if invalid == "premature" {
                        state["schemaVersion"] = serde_json::json!(35);
                        state.as_object_mut().unwrap().remove("narrationManifests");
                        state.as_object_mut().unwrap().remove("audioBuses");
                        state.as_object_mut().unwrap().remove("soundDefinitions");
                    }
                    if invalid == "future" {
                        state["schemaVersion"] =
                            serde_json::json!(crate::PROJECT_SCHEMA_VERSION + 1);
                    }
                    let leaf = if location == "component" {
                        &mut state["components"][0]["tracks"][0]["items"][1]
                    } else {
                        state["tracks"][1]["items"]
                            .as_array_mut()
                            .unwrap()
                            .iter_mut()
                            .find(|leaf| leaf["id"] == item)
                            .unwrap()
                    };
                    leaf["effects"] = serde_json::json!([grade]);
                    if invalid == "malformed" {
                        leaf["effects"][0]["contrast"] = serde_json::json!(2.1);
                    }
                }
                write_json_atomic(&project_path(&dir), &project).unwrap();
                write_json_atomic(&history_path(&dir), &history).unwrap();
                let before = project_file_bytes(&dir);
                let error = core.get_project(&id).unwrap_err();
                assert_eq!(
                    error.code,
                    if invalid == "future" {
                        ErrorCode::InternalError
                    } else {
                        ErrorCode::InvalidArgument
                    },
                    "{location}/{invalid}: {error:?}"
                );
                assert!(!error.retryable);
                assert_eq!(project_file_bytes(&dir), before, "{location}/{invalid}");
                assert_no_managed_transaction_files(&dir);
            }
        }
    }
    #[test]
    fn group_overlay_retained_source_guards_reject_before_state_or_resource_publication() {
        for location in ["current", "undo", "redo", "component", "draft"] {
            for invalid in ["premature", "malformed", "future"] {
                let (core, _) = core();
                let (id, item, dir) = preset_legacy_resource_fixture(&core);
                core.get_project(&id).unwrap();
                let fixture: serde_json::Value = serde_json::from_str(include_str!(
                    "../../../contracts/group-compositing-v1.json"
                ))
                .unwrap();
                let grade = fixture["nativeWitness"]["flash"].clone();
                for effect in [grade.clone(), fixture["nativeWitness"]["particles"].clone()] {
                    let revision = core.get_project(&id).unwrap().revision;
                    core.edit(&id, revision, serde_json::from_value(serde_json::json!({"operation":"update_item","itemId":item,"effects":[effect]})).unwrap()).unwrap();
                }
                let revision = core.get_project(&id).unwrap().revision;
                core.undo(&id, revision).unwrap();
                let revision = core.get_project(&id).unwrap().revision;
                let draft = core.create_draft(&id, revision, vec![serde_json::from_value(serde_json::json!({"operation":"update_item","itemId":item,"effects":[grade]})).unwrap()], None).unwrap();
                let mut project: serde_json::Value = read_json(&project_path(&dir)).unwrap();
                let mut history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
                if location == "draft" {
                    let mut raw: serde_json::Value =
                        read_json(&draft_path(&dir, &draft.id).unwrap()).unwrap();
                    if invalid == "premature" {
                        // Authentic old base has no newly introduced record; only the
                        // matched-source draft attempts to introduce the new kind.
                        project["schemaVersion"] = serde_json::json!(36);
                        project
                            .as_object_mut()
                            .unwrap()
                            .remove("narrationManifests");
                        project.as_object_mut().unwrap().remove("audioBuses");
                        project.as_object_mut().unwrap().remove("soundDefinitions");
                        for entry in project["tracks"][1]["items"].as_array_mut().unwrap() {
                            entry.as_object_mut().unwrap().remove("effects");
                        }
                    } else if invalid == "future" {
                        project["schemaVersion"] =
                            serde_json::json!(crate::PROJECT_SCHEMA_VERSION + 1);
                    } else {
                        raw["operations"][0]["effects"][0]["intensity"] = serde_json::json!(1.1);
                    }
                    write_json_atomic(&draft_path(&dir, &draft.id).unwrap(), &raw).unwrap();
                } else {
                    let state = match location {
                        "undo" => history["undo"].as_array_mut().unwrap().last_mut().unwrap(),
                        "redo" => history["redo"].as_array_mut().unwrap().last_mut().unwrap(),
                        _ => &mut project,
                    };
                    if invalid == "premature" {
                        state["schemaVersion"] = serde_json::json!(36);
                        state.as_object_mut().unwrap().remove("narrationManifests");
                        state.as_object_mut().unwrap().remove("audioBuses");
                        state.as_object_mut().unwrap().remove("soundDefinitions");
                    }
                    if invalid == "future" {
                        state["schemaVersion"] =
                            serde_json::json!(crate::PROJECT_SCHEMA_VERSION + 1);
                    }
                    let leaf = if location == "component" {
                        &mut state["components"][0]["tracks"][0]["items"][1]
                    } else {
                        state["tracks"][1]["items"]
                            .as_array_mut()
                            .unwrap()
                            .iter_mut()
                            .find(|leaf| leaf["id"] == item)
                            .unwrap()
                    };
                    leaf["effects"] = serde_json::json!([grade]);
                    if invalid == "malformed" {
                        leaf["effects"][0]["intensity"] = serde_json::json!(1.1);
                    }
                }
                write_json_atomic(&project_path(&dir), &project).unwrap();
                write_json_atomic(&history_path(&dir), &history).unwrap();
                let before = project_file_bytes(&dir);
                let error = core.get_project(&id).unwrap_err();
                assert_eq!(
                    error.code,
                    if invalid == "future" {
                        ErrorCode::InternalError
                    } else {
                        ErrorCode::InvalidArgument
                    },
                    "{location}/{invalid}: {error:?}"
                );
                assert!(!error.retryable);
                assert_eq!(project_file_bytes(&dir), before, "{location}/{invalid}");
                assert_no_managed_transaction_files(&dir);
            }
        }
    }
    #[test]
    fn color_draft_sources_match_retained_old_bases_and_preserve_unavailable_policy() {
        for side in ["undo", "redo", "unavailable"] {
            let (core, _) = core();
            let (id, item, dir) = preset_legacy_resource_fixture(&core);
            core.get_project(&id).unwrap();
            let grade = serde_json::json!({"type":"color_adjustment","id":"grade","exposureStops":0,"contrast":1,"saturation":1});
            let operation: EditOperation = serde_json::from_value(
                serde_json::json!({"operation":"update_item","itemId":item,"effects":[grade]}),
            )
            .unwrap();
            let draft = core
                .create_draft(&id, 1, vec![operation.clone()], None)
                .unwrap();
            core.edit(&id, 1, operation).unwrap();
            if side == "redo" {
                core.undo(&id, 2).unwrap();
            }
            let project: Project = read_json(&project_path(&dir)).unwrap();
            assert_eq!(project.schema_version, PROJECT_SCHEMA_VERSION);
            let mut history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
            let mut raw: serde_json::Value =
                read_json(&draft_path(&dir, &draft.id).unwrap()).unwrap();
            if side == "unavailable" {
                raw["baseRevision"] = serde_json::json!(999);
            } else {
                let base = history[side].as_array_mut().unwrap().last_mut().unwrap();
                base["schemaVersion"] = serde_json::json!(35);
                base.as_object_mut().unwrap().remove("narrationManifests");
                base.as_object_mut().unwrap().remove("audioBuses");
                base.as_object_mut().unwrap().remove("soundDefinitions");
                for tracks in ["tracks"] {
                    for track in base[tracks].as_array_mut().unwrap() {
                        for leaf in track["items"].as_array_mut().unwrap() {
                            leaf.as_object_mut().unwrap().remove("effects");
                        }
                    }
                }
                raw["baseRevision"] = base["revision"].clone();
            }
            write_json_atomic(&history_path(&dir), &history).unwrap();
            write_json_atomic(&draft_path(&dir, &draft.id).unwrap(), &raw).unwrap();
            let before = project_file_bytes(&dir);
            if side == "unavailable" {
                core.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), before);
                for error in [
                    core.get_draft_state(&id, &draft.id).unwrap_err(),
                    core.commit_draft(&id, &draft.id, project.revision)
                        .unwrap_err(),
                ] {
                    assert_eq!(error.code, ErrorCode::RevisionConflict);
                    assert!(error.retryable);
                }
            } else {
                let error = core.get_project(&id).unwrap_err();
                assert_eq!(error.code, ErrorCode::InvalidArgument, "{side}: {error:?}");
                assert!(!error.retryable);
            }
            assert_eq!(project_file_bytes(&dir), before, "{side}");
        }
    }
    #[test]
    fn group_overlay_draft_sources_match_retained_old_bases_and_preserve_unavailable_policy() {
        for side in ["undo", "redo", "unavailable"] {
            let (core, _) = core();
            let (id, item, dir) = preset_legacy_resource_fixture(&core);
            core.get_project(&id).unwrap();
            let grade = serde_json::json!({"type":"screen_flash","id":"flash","startMs":0,"durationMs":1000,"intensity":0.8,"color":{"r":1,"g":0,"b":0,"a":0.6}});
            let operation: EditOperation = serde_json::from_value(
                serde_json::json!({"operation":"update_item","itemId":item,"effects":[grade]}),
            )
            .unwrap();
            let draft = core
                .create_draft(&id, 1, vec![operation.clone()], None)
                .unwrap();
            core.edit(&id, 1, operation).unwrap();
            if side == "redo" {
                core.undo(&id, 2).unwrap();
            }
            let project: Project = read_json(&project_path(&dir)).unwrap();
            assert_eq!(project.schema_version, PROJECT_SCHEMA_VERSION);
            let mut history: serde_json::Value = read_json(&history_path(&dir)).unwrap();
            let mut raw: serde_json::Value =
                read_json(&draft_path(&dir, &draft.id).unwrap()).unwrap();
            if side == "unavailable" {
                raw["baseRevision"] = serde_json::json!(999);
            } else {
                let base = history[side].as_array_mut().unwrap().last_mut().unwrap();
                base["schemaVersion"] = serde_json::json!(36);
                base.as_object_mut().unwrap().remove("narrationManifests");
                base.as_object_mut().unwrap().remove("audioBuses");
                base.as_object_mut().unwrap().remove("soundDefinitions");
                for tracks in ["tracks"] {
                    for track in base[tracks].as_array_mut().unwrap() {
                        for leaf in track["items"].as_array_mut().unwrap() {
                            leaf.as_object_mut().unwrap().remove("effects");
                        }
                    }
                }
                raw["baseRevision"] = base["revision"].clone();
            }
            write_json_atomic(&history_path(&dir), &history).unwrap();
            write_json_atomic(&draft_path(&dir, &draft.id).unwrap(), &raw).unwrap();
            let before = project_file_bytes(&dir);
            if side == "unavailable" {
                core.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), before);
                for error in [
                    core.get_draft_state(&id, &draft.id).unwrap_err(),
                    core.commit_draft(&id, &draft.id, project.revision)
                        .unwrap_err(),
                ] {
                    assert_eq!(error.code, ErrorCode::RevisionConflict);
                    assert!(error.retryable);
                }
            } else {
                let error = core.get_project(&id).unwrap_err();
                assert_eq!(error.code, ErrorCode::InvalidArgument, "{side}: {error:?}");
                assert!(!error.retryable);
            }
            assert_eq!(project_file_bytes(&dir), before, "{side}");
        }
    }
    #[test]
    fn color_effect_journal_geometry_only_candidates_preflight_before_publication() {
        for valid in [true, false] {
            let (core, _) = core();
            let (id, item, dir) = preset_legacy_resource_fixture(&core);
            let revision = core.get_project(&id).unwrap().revision;
            let effects: Vec<_> = (0..16).map(|i| serde_json::json!({"type":"color_adjustment","id":format!("grade-{i}"),"exposureStops":0,"contrast":1,"saturation":1})).collect();
            core.edit(
                &id,
                revision,
                serde_json::from_value(
                    serde_json::json!({"operation":"update_item","itemId":item,"effects":effects}),
                )
                .unwrap(),
            )
            .unwrap();
            let revision = core.get_project(&id).unwrap().revision;
            let draft = core.create_draft(&id, revision, vec![serde_json::from_value(serde_json::json!({"operation":"update_item","itemId":item,"width":32,"height":32})).unwrap()], None).unwrap();
            let mut raw = serde_json::to_value(&draft).unwrap();
            let size = if valid { 64 } else { 3000 };
            raw["operations"][0] = serde_json::json!({"operation":"update_item","itemId":item,"width":size,"height":size});
            assert!(raw["operations"][0].get("effects").is_none());
            let bytes = serde_json::to_vec(&raw).unwrap();
            let transaction = ProjectTransaction {
                version: TRANSACTION_VERSION,
                project: read_json(&project_path(&dir)).unwrap(),
                history: read_json(&history_path(&dir)).unwrap(),
                committed_draft_id: None,
                draft_updates: BTreeMap::from([(draft.id.clone(), bytes.clone())]),
            };
            write_json_atomic(&transaction_path(&dir), &transaction).unwrap();
            let before = project_file_bytes(&dir);
            if valid {
                core.get_project(&id).unwrap();
                assert!(!transaction_path(&dir).exists());
                assert_eq!(
                    std::fs::read(draft_path(&dir, &draft.id).unwrap()).unwrap(),
                    bytes
                );
            } else {
                assert_eq!(
                    core.get_project(&id).unwrap_err().code,
                    ErrorCode::ProjectRecoveryFailed
                );
                assert_eq!(project_file_bytes(&dir), before);
                assert!(transaction_path(&dir).exists());
            }
        }
    }
    #[test]
    fn parameterized_effect_edits_preserve_staged_resources_and_fault_generations() {
        let native: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/parameterized-effects-v1.json"
        ))
        .unwrap();
        let fixture = serde_json::json!({"orderedEffectCases":{"orders":{"shadeThenWash":native["nativeWitness"]["orders"]["gradeThenTint"],"washThenShade":native["nativeWitness"]["orders"]["tintThenGrade"]}}});
        effect_edit_fault_generations(fixture);
    }
    #[test]
    fn group_overlay_edit_fault_generations() {
        let native: serde_json::Value =
            serde_json::from_str(include_str!("../../../contracts/group-compositing-v1.json"))
                .unwrap();
        let fixture = serde_json::json!({"orderedEffectCases":{"orders":{"shadeThenWash":[native["nativeWitness"]["flash"],native["nativeWitness"]["particles"]],"washThenShade":[native["nativeWitness"]["particles"],native["nativeWitness"]["flash"]]}}});
        effect_edit_fault_generations(fixture);
    }
    fn effect_edit_fault_generations(fixture: serde_json::Value) {
        for order in ["shadeThenWash", "washThenShade"] {
            let stack = &fixture["orderedEffectCases"]["orders"][order];
            let expected: Vec<crate::VisualEffect> = serde_json::from_value(stack.clone()).unwrap();
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let (core, _) = core();
                let (id, item, dir) = preset_legacy_resource_fixture(&core);
                let edit: EditOperation = serde_json::from_value(
                    serde_json::json!({"operation":"update_item","itemId":item,"effects":stack}),
                )
                .unwrap();
                let (_reference_root, reference, reference_dir) =
                    ordered_generation_reference(&core, &id, &dir);
                let expected_base = reference.get_project(&id).unwrap();
                let mut expected_history: History =
                    read_json(&history_path(&reference_dir)).unwrap();
                push_undo(&mut expected_history, &expected_base);
                let expected_resources = ordered_resource_bytes(&reference_dir);
                let expected_drafts = project_file_bytes(&reference_dir)
                    .into_iter()
                    .filter(|(path, _)| path.starts_with(reference_dir.join("drafts")))
                    .map(|(path, bytes)| {
                        (path.strip_prefix(&reference_dir).unwrap().to_owned(), bytes)
                    })
                    .collect::<BTreeMap<_, _>>();
                let before = project_file_bytes(&dir);
                set_persistence_fault(&core, phase);
                let result = core.edit(&id, 1, edit.clone());
                if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert_eq!(
                        result.unwrap_err().code,
                        ErrorCode::InternalError,
                        "{order}/{phase:?}"
                    );
                    assert_eq!(project_file_bytes(&dir), before, "{order}/{phase:?}");
                    assert!(!transaction_path(&dir).exists());
                    core.edit(&id, 1, edit).unwrap();
                } else {
                    assert_eq!(result.unwrap().revision, 2, "{order}/{phase:?}");
                }
                let reopened = EditorCore::new(core.paths().clone());
                let current = reopened.get_project(&id).unwrap();
                assert_eq!(current.revision, 2);
                assert_eq!(current.schema_version, crate::PROJECT_SCHEMA_VERSION);
                let visual = current.find_item(&item).unwrap().visual_properties();
                assert_eq!(visual.effects, expected, "{order}/{phase:?}");
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert!(
                    history
                        .undo
                        .iter()
                        .chain(&history.redo)
                        .all(|p| p.schema_version == crate::PROJECT_SCHEMA_VERSION)
                );
                assert_eq!(
                    serde_json::to_value(&history).unwrap(),
                    serde_json::to_value(&expected_history).unwrap(),
                    "{order}/{phase:?}"
                );
                assert_eq!(
                    ordered_resource_bytes(&dir),
                    expected_resources,
                    "{order}/{phase:?}"
                );
                let actual_drafts = project_file_bytes(&dir)
                    .into_iter()
                    .filter(|(path, _)| path.starts_with(dir.join("drafts")))
                    .map(|(path, bytes)| (path.strip_prefix(&dir).unwrap().to_owned(), bytes))
                    .collect::<BTreeMap<_, _>>();
                assert_eq!(actual_drafts, expected_drafts, "{order}/{phase:?}");
                let stable = project_file_bytes(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
                assert_no_managed_transaction_files(&dir);
                reopened.undo(&id, current.revision).unwrap();
                assert_eq!(
                    reopened
                        .get_project(&id)
                        .unwrap()
                        .find_item(&item)
                        .unwrap()
                        .visual_properties()
                        .effects,
                    expected_base
                        .find_item(&item)
                        .unwrap()
                        .visual_properties()
                        .effects
                );
                let undone = reopened.get_project(&id).unwrap();
                reopened.redo(&id, undone.revision).unwrap();
                assert_eq!(
                    reopened
                        .get_project(&id)
                        .unwrap()
                        .find_item(&item)
                        .unwrap()
                        .visual_properties()
                        .effects,
                    expected
                );
                assert_eq!(ordered_resource_bytes(&dir), expected_resources);
            }
        }
    }
    #[test]
    fn parameterized_effect_draft_mutations_keep_adoption_atomic_and_recover_complete_orders() {
        let native: serde_json::Value = serde_json::from_str(include_str!(
            "../../../contracts/parameterized-effects-v1.json"
        ))
        .unwrap();
        let fixture = serde_json::json!({"orderedEffectCases":{"orders":{"shadeThenWash":native["nativeWitness"]["orders"]["gradeThenTint"],"washThenShade":native["nativeWitness"]["orders"]["tintThenGrade"]}}});
        effect_draft_fault_generations(fixture);
    }
    #[test]
    fn group_overlay_draft_fault_generations() {
        let native: serde_json::Value =
            serde_json::from_str(include_str!("../../../contracts/group-compositing-v1.json"))
                .unwrap();
        let fixture = serde_json::json!({"orderedEffectCases":{"orders":{"shadeThenWash":[native["nativeWitness"]["flash"],native["nativeWitness"]["particles"]],"washThenShade":[native["nativeWitness"]["particles"],native["nativeWitness"]["flash"]]}}});
        effect_draft_fault_generations(fixture);
    }
    fn effect_draft_fault_generations(fixture: serde_json::Value) {
        let a = &fixture["orderedEffectCases"]["orders"]["shadeThenWash"];
        let b = &fixture["orderedEffectCases"]["orders"]["washThenShade"];
        let typed_a: Vec<crate::VisualEffect> = serde_json::from_value(a.clone()).unwrap();
        let typed_b: Vec<crate::VisualEffect> = serde_json::from_value(b.clone()).unwrap();
        for action in ["create", "update", "rebase", "commit"] {
            for phase in [
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
            ] {
                if phase == PersistencePhase::AfterDraftCleanup && action != "commit" {
                    continue;
                }
                let (core, _) = core();
                let (id, item, dir) = preset_legacy_resource_fixture(&core);
                core.edit(
                    &id,
                    1,
                    serde_json::from_value(
                        serde_json::json!({"operation":"update_item","itemId":item,"effects":a}),
                    )
                    .unwrap(),
                )
                .unwrap();
                let revision = core.get_project(&id).unwrap().revision;
                let edit: EditOperation = serde_json::from_value(
                    serde_json::json!({"operation":"update_item","itemId":item,"effects":b}),
                )
                .unwrap();
                let draft = core
                    .create_draft(&id, revision, vec![edit.clone()], None)
                    .unwrap();
                let mut history: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(history_path(&dir)).unwrap()).unwrap();
                history["undo"][0]["schemaVersion"] = serde_json::json!(34);
                history["undo"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("narrationManifests");
                history["undo"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("audioBuses");
                history["undo"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("soundDefinitions");
                std::fs::write(history_path(&dir), serde_json::to_vec(&history).unwrap()).unwrap();
                let (_reference_root, reference, reference_dir) =
                    ordered_generation_reference(&core, &id, &dir);
                let expected_base = reference.get_project(&id).unwrap();
                let mut expected_history: History =
                    read_json(&history_path(&reference_dir)).unwrap();
                if action == "commit" {
                    push_undo(&mut expected_history, &expected_base);
                }
                let expected_resources = ordered_resource_bytes(&reference_dir);
                let expected_operations = reference.get_draft(&id, &draft.id).unwrap().operations;
                let before = project_file_bytes(&dir);
                set_persistence_fault(&core, phase);
                let result = match action {
                    "create" => core
                        .create_draft(&id, revision, vec![edit], None)
                        .map(|created| created.id),
                    "update" => core
                        .update_draft(&id, &draft.id, revision, vec![edit], Some("new".into()))
                        .map(|_| draft.id.clone()),
                    "rebase" => core
                        .rebase_draft(&id, &draft.id, revision)
                        .map(|_| draft.id.clone()),
                    "commit" => core
                        .commit_draft(&id, &draft.id, revision)
                        .map(|_| draft.id.clone()),
                    _ => unreachable!(),
                };
                if phase == PersistencePhase::BeforeJournal {
                    assert_eq!(result.unwrap_err().code, ErrorCode::InternalError);
                    assert_eq!(project_file_bytes(&dir), before);
                } else {
                    let affected_id = result.unwrap();
                    let reopened = EditorCore::new(core.paths().clone());
                    let current = reopened.get_project(&id).unwrap();
                    if action != "commit" {
                        let retained = reopened.get_draft(&id, &affected_id).unwrap();
                        assert_eq!(retained.base_revision, revision);
                        assert_eq!(
                            serde_json::to_value(&retained.operations).unwrap(),
                            serde_json::to_value(&expected_operations).unwrap()
                        );
                        assert_eq!(
                            reopened
                                .get_draft_state(&id, &affected_id)
                                .unwrap()
                                .project
                                .find_item(&item)
                                .unwrap()
                                .visual_properties()
                                .effects,
                            typed_b
                        );
                        if action == "update" {
                            assert_eq!(retained.label.as_deref(), Some("new"));
                        }
                        if action == "create" {
                            assert_ne!(affected_id, draft.id);
                            reopened.get_draft(&id, &draft.id).unwrap();
                        }
                    }
                    assert_eq!(current.schema_version, crate::PROJECT_SCHEMA_VERSION);
                    assert_eq!(
                        current.revision,
                        if action == "commit" {
                            revision + 1
                        } else {
                            revision
                        }
                    );
                    assert_eq!(
                        draft_path(&dir, &draft.id).unwrap().exists(),
                        action != "commit"
                    );
                    assert_eq!(
                        current
                            .find_item(&item)
                            .unwrap()
                            .visual_properties()
                            .effects,
                        if action == "commit" {
                            typed_b.clone()
                        } else {
                            typed_a.clone()
                        },
                        "{action}/{phase:?}"
                    );
                    if action != "commit" {
                        assert_eq!(
                            reopened
                                .get_draft_state(&id, &draft.id)
                                .unwrap()
                                .project
                                .find_item(&item)
                                .unwrap()
                                .visual_properties()
                                .effects,
                            typed_b,
                            "{action}/{phase:?}"
                        );
                    }
                    let history: History = read_json(&history_path(&dir)).unwrap();
                    assert!(
                        history
                            .undo
                            .iter()
                            .chain(&history.redo)
                            .all(|p| p.schema_version == crate::PROJECT_SCHEMA_VERSION)
                    );
                    assert_eq!(
                        serde_json::to_value(&history).unwrap(),
                        serde_json::to_value(&expected_history).unwrap(),
                        "{action}/{phase:?}"
                    );
                    assert_eq!(
                        ordered_resource_bytes(&dir),
                        expected_resources,
                        "{action}/{phase:?}"
                    );
                    if action != "commit" {
                        assert_eq!(
                            serde_json::to_value(
                                reopened.get_draft(&id, &draft.id).unwrap().operations
                            )
                            .unwrap(),
                            serde_json::to_value(&expected_operations).unwrap()
                        );
                    }
                    let stable = project_file_bytes(&dir);
                    reopened.get_project(&id).unwrap();
                    assert_eq!(project_file_bytes(&dir), stable);
                    if action == "commit" {
                        reopened.undo(&id, current.revision).unwrap();
                        let undone = reopened.get_project(&id).unwrap();
                        assert_eq!(
                            undone.find_item(&item).unwrap().visual_properties().effects,
                            typed_a
                        );
                        reopened.redo(&id, undone.revision).unwrap();
                        assert_eq!(
                            reopened
                                .get_project(&id)
                                .unwrap()
                                .find_item(&item)
                                .unwrap()
                                .visual_properties()
                                .effects,
                            typed_b
                        );
                        assert_eq!(ordered_resource_bytes(&dir), expected_resources);
                    }
                }
                assert_no_managed_transaction_files(&dir);
            }
        }
    }
    #[test]
    fn matte_journal_draft_updates_validate_original_sources_and_candidates_before_replay() {
        for case in [
            "legacy_false",
            "legacy_null",
            "legacy_malformed",
            "invalid_candidate",
            "unavailable_valid",
            "valid",
        ] {
            let (core, _) = core();
            let (id, item, dir) = preset_legacy_resource_fixture(&core);
            let operation: EditOperation = serde_json::from_value(serde_json::json!({
                "operation":"update_item", "itemId":item, "matteOnly":true
            }))
            .unwrap();
            let draft = core.create_draft(&id, 1, vec![operation], None).unwrap();
            let mut project: Project = read_json(&project_path(&dir)).unwrap();
            let mut history: History = read_json(&history_path(&dir)).unwrap();
            let mut raw = serde_json::to_value(&draft).unwrap();
            if case.starts_with("legacy") {
                project.schema_version = 33;
                project.audio_buses.clear();
                for retained in history.undo.iter_mut().chain(&mut history.redo) {
                    retained.schema_version = 33;
                    retained.audio_buses.clear();
                }
                raw["operations"][0] = match case {
                    "legacy_false" => {
                        serde_json::json!({"operation":"update_item","itemId":item,"matteOnly":false})
                    }
                    "legacy_null" => {
                        serde_json::json!({"operation":"update_item","itemId":item,"matteOnly":null})
                    }
                    _ => {
                        serde_json::json!({"operation":"update_item","itemId":item,"matte":{"channel":"unknown"}})
                    }
                };
            } else if case == "invalid_candidate" {
                raw["operations"][0] = serde_json::json!({"operation":"update_item","itemId":item,"matte":{"sourceId":"missing-provider","channel":"alpha"}});
            }
            if case == "unavailable_valid" {
                raw["baseRevision"] = serde_json::json!(999);
            }
            let bytes = serde_json::to_vec(&raw).unwrap();
            let transaction = ProjectTransaction {
                version: TRANSACTION_VERSION,
                project,
                history,
                committed_draft_id: None,
                draft_updates: BTreeMap::from([(draft.id.clone(), bytes.clone())]),
            };
            write_json_atomic(&transaction_path(&dir), &transaction).unwrap();
            let before = project_file_bytes(&dir);
            if case == "valid" || case == "unavailable_valid" {
                core.get_project(&id).unwrap();
                assert!(!transaction_path(&dir).exists());
                assert_eq!(
                    std::fs::read(draft_path(&dir, &draft.id).unwrap()).unwrap(),
                    bytes
                );
                let stable = project_file_bytes(&dir);
                core.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
            } else {
                let error = core.get_project(&id).unwrap_err();
                assert_eq!(
                    error.code,
                    ErrorCode::ProjectRecoveryFailed,
                    "{case}: {error:?}"
                );
                assert!(!error.retryable);
                assert_eq!(project_file_bytes(&dir), before, "{case}");
            }
        }
    }
    #[test]
    fn speech_legacy_failed_insert_does_not_adopt_or_publish_resources() {
        let root = tempdir().unwrap();
        let media = root.path().join("media");
        let generated = root.path().join("generated");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::create_dir_all(&generated).unwrap();
        let speech = generated.join("speech.wav");
        std::fs::write(&speech, b"new speech bytes").unwrap();
        let core = EditorCore::new(
            PathPolicy::new(
                root.path().join("projects"),
                [&media],
                root.path().join("exports"),
            )
            .unwrap()
            .with_generated_media_root(&generated)
            .unwrap(),
        );
        let id = core
            .create_project("legacy speech", ProjectSettings::default())
            .unwrap()
            .project_id;
        let dir = core.existing_project_dir(&id).unwrap();
        let mut raw: serde_json::Value = read_json(&project_path(&dir)).unwrap();
        raw["schemaVersion"] = serde_json::json!(37);
        raw.as_object_mut().unwrap().remove("narrationManifests");
        raw.as_object_mut().unwrap().remove("audioBuses");
        raw.as_object_mut().unwrap().remove("soundDefinitions");
        write_json_atomic(&project_path(&dir), &raw).unwrap();
        let before = project_file_bytes(&dir);
        let result = core.commit_generated_asset(CommitGeneratedAssetRequest {
            marker_policy: Default::default(),
            project_id: id,
            expected_revision: 0,
            path: speech,
            track_id: "missing-track".into(),
            start_ms: 0,
            duration_ms: 1500,
            display_name: "speech".into(),
            origin: speech_origin(),
            probe: MediaProbeFacts::default(),
        });
        assert_eq!(result.unwrap_err().code, ErrorCode::ValidationFailed);
        assert_eq!(
            project_file_bytes(&dir),
            before,
            "failed request must preserve legacy document and resources"
        );
    }
    #[test]
    fn speech_aligned_generated_mutations_preserve_fault_generation_resources() {
        for (replace, generate_markers) in [(false, false), (true, false), (false, true)] {
            for phase in [
                PersistencePhase::BeforeFontPublish,
                PersistencePhase::AfterFontPublish,
                PersistencePhase::BeforeJournal,
                PersistencePhase::AfterJournal,
                PersistencePhase::AfterProject,
                PersistencePhase::AfterHistory,
                PersistencePhase::AfterDraftUpdates,
                PersistencePhase::AfterDraftCleanup,
                PersistencePhase::AfterJournalCleanup,
            ] {
                let root = tempdir().unwrap();
                let media = root.path().join("media");
                let generated = root.path().join("generated");
                std::fs::create_dir_all(&media).unwrap();
                std::fs::create_dir_all(&generated).unwrap();
                let source = generated.join("speech.wav");
                std::fs::write(&source, b"unaligned original").unwrap();
                let core = EditorCore::new(
                    PathPolicy::new(
                        root.path().join("projects"),
                        [&media],
                        root.path().join("exports"),
                    )
                    .unwrap()
                    .with_generated_media_root(&generated)
                    .unwrap(),
                );
                let id = core
                    .create_project("speech faults", ProjectSettings::default())
                    .unwrap()
                    .project_id;
                let track = core
                    .get_project(&id)
                    .unwrap()
                    .tracks
                    .iter()
                    .find(|track| track.track_type == TrackType::Audio)
                    .unwrap()
                    .id
                    .clone();
                let mut request = CommitGeneratedAssetRequest {
                    marker_policy: Default::default(),
                    project_id: id.clone(),
                    expected_revision: 0,
                    path: source.clone(),
                    track_id: track,
                    start_ms: 0,
                    duration_ms: 1500,
                    display_name: "speech".into(),
                    origin: speech_origin(),
                    probe: MediaProbeFacts::default(),
                };
                let original_item = if replace {
                    Some(
                        core.commit_generated_asset(request.clone())
                            .unwrap()
                            .item_id,
                    )
                } else {
                    None
                };
                let dir = core.existing_project_dir(&id).unwrap();
                let mut raw: serde_json::Value = read_json(&project_path(&dir)).unwrap();
                raw["schemaVersion"] = serde_json::json!(37);
                raw.as_object_mut().unwrap().remove("narrationManifests");
                raw.as_object_mut().unwrap().remove("audioBuses");
                raw.as_object_mut().unwrap().remove("soundDefinitions");
                write_json_atomic(&project_path(&dir), &raw).unwrap();
                std::fs::write(&source, b"new aligned speech").unwrap();
                let GeneratedAssetOrigin::SpeechSynthesis(generation) = &mut request.origin;
                generation.alignment = Some(serde_json::from_value::<crate::SpeechAlignment>(
                    serde_json::json!({"sentences":[],"words":[{"text":"speech", "startMs":0,"endMs":1500}],
                        "phonemes":[],"quality":"forced","providerId":"independent-aligner",
                        "modelId":null,"modelVersion":null})).unwrap());
                if generate_markers {
                    request.marker_policy = crate::SpeechMarkerPolicy::AllWord {};
                }
                request.expected_revision = u64::from(replace);
                let expected_origin = request.origin.clone();
                let before = project_file_bytes(&dir);
                set_persistence_fault(&core, phase);
                let perform = || -> Result<(u64, String), CoreError> {
                    if let Some(item) = &original_item {
                        let result =
                            core.replace_generated_asset(ReplaceGeneratedAssetRequest {
                                project_id: id.clone(),
                                expected_revision: 1,
                                item_id: item.clone(),
                                path: source.clone(),
                                duration_ms: 1500,
                                origin: expected_origin.clone(),
                                probe: MediaProbeFacts::default(),
                            })?;
                        assert_eq!(&result.item_id, item);
                        Ok((result.revision, result.asset_id))
                    } else {
                        let result = core.commit_generated_asset(request.clone())?;
                        Ok((result.revision, result.asset_id))
                    }
                };
                let result = perform();
                let result = if matches!(
                    phase,
                    PersistencePhase::BeforeFontPublish
                        | PersistencePhase::AfterFontPublish
                        | PersistencePhase::BeforeJournal
                ) {
                    assert!(result.is_err(), "replace={replace}/{phase:?}");
                    assert_eq!(
                        project_file_bytes(&dir),
                        before,
                        "replace={replace}/{phase:?}"
                    );
                    assert!(!transaction_path(&dir).exists());
                    perform().unwrap()
                } else {
                    result.unwrap()
                };
                assert_eq!(result.0, 1 + u64::from(replace));
                let reopened = EditorCore::new(core.paths().clone());
                let current = reopened.get_project(&id).unwrap();
                assert_eq!(current.schema_version, crate::PROJECT_SCHEMA_VERSION);
                assert_eq!(current.markers.len(), usize::from(generate_markers));
                if generate_markers {
                    assert_eq!(current.markers[0].name, "speech");
                    assert_eq!(current.markers[0].time_ms, 0);
                }
                let asset = current
                    .assets
                    .iter()
                    .find(|asset| asset.id == result.1)
                    .unwrap();
                assert_eq!(asset.origin.as_ref(), Some(&expected_origin));
                assert_eq!(
                    std::fs::read(dir.join(&asset.project_relative_path)).unwrap(),
                    b"new aligned speech"
                );
                let history: History = read_json(&history_path(&dir)).unwrap();
                assert!(
                    history
                        .undo
                        .iter()
                        .chain(&history.redo)
                        .all(|snapshot| snapshot.schema_version == crate::PROJECT_SCHEMA_VERSION)
                );
                let stable = project_file_bytes(&dir);
                reopened.get_project(&id).unwrap();
                assert_eq!(project_file_bytes(&dir), stable);
                assert!(!transaction_path(&dir).exists());
            }
        }
    }
}

// Typed component payloads omit explicit normal during serialization. Use the
// staged migration owner so a later failure cannot publish a migration.
