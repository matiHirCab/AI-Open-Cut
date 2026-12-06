mod artwork;
pub use artwork::*;
mod buffered;
use buffered::BufferedValue;
mod sound_events;
pub use sound_events::*;
mod audio_buses;
pub use audio_buses::*;
mod master_normalization;
pub use master_normalization::*;
mod narration_blocks;
pub use narration_blocks::*;
mod narration_profiles;
pub use narration_profiles::*;
mod channel_style_packs;
pub use channel_style_packs::*;
mod speech_alignment;
pub use speech_alignment::*;
mod animation_channels;
mod animation_presets;
pub use animation_channels::*;
pub use animation_presets::*;
mod motion_blur;
pub use motion_blur::*;
mod mask;
pub use mask::*;
mod blend;
pub use blend::*;
mod matte;
pub use matte::*;
mod visual_effects;
pub use visual_effects::*;
mod font;
mod grid;
pub use font::*;
mod repeater;
mod shape;
mod styled_text;
mod svg;
mod text_layout;
pub use grid::*;
pub use repeater::*;
use serde::{Deserialize, Deserializer, Serialize};
pub use shape::*;
pub use styled_text::*;
pub use svg::*;
pub use text_layout::*;

use crate::error::{CoreError, ErrorCode};

pub const PROJECT_SCHEMA_VERSION: u32 = 49;

pub const MAX_MARKERS_PER_COMPOSITION: usize = 4096;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Marker {
    pub id: String,
    pub name: String,
    pub scope: String,
    pub time_ms: u64,
    pub kind: MarkerKind,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MarkerKind {
    Cue,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum TimeExpression {
    Milliseconds { value_ms: u64 },
    Marker { marker_name: String, offset_ms: i64 },
}

fn deserialize_double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[serde(try_from = "ProjectDocument")]
pub struct Project {
    pub narration_manifests: Vec<NarrationManifest>,
    pub master_normalization: Option<MasterNormalization>,
    pub sound_definitions: Vec<SoundEventDefinition>,
    pub audio_buses: Vec<AudioBus>,
    pub fonts: std::collections::BTreeMap<String, FontRecord>,
    pub schema_version: u32,
    pub id: String,
    pub revision: u64,
    pub name: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub settings: ProjectSettings,
    pub assets: Vec<Asset>,
    pub tracks: Vec<Track>,
    pub components: Vec<ComponentDefinition>,
    pub markers: Vec<Marker>,
}

impl Serialize for Project {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct(
            "Project",
            (if self.schema_version >= 40 {
                14
            } else if self.schema_version >= 39 {
                13
            } else if self.schema_version >= 24 {
                12
            } else if self.schema_version >= 19 {
                11
            } else {
                10
            }) + usize::from(self.master_normalization.is_some())
                + usize::from(self.schema_version >= 47),
        )?;
        if self.schema_version >= 47 {
            state.serialize_field("narrationManifests", &self.narration_manifests)?;
        }
        if self.schema_version >= 40 {
            state.serialize_field("soundDefinitions", &self.sound_definitions)?;
        }
        if self.schema_version >= 39 {
            state.serialize_field("audioBuses", &self.audio_buses)?;
        }
        if self.schema_version >= 19 {
            state.serialize_field("fonts", &self.fonts)?;
        }
        state.serialize_field("schemaVersion", &self.schema_version)?;
        state.serialize_field("id", &self.id)?;
        state.serialize_field("revision", &self.revision)?;
        state.serialize_field("name", &self.name)?;
        state.serialize_field("createdAtMs", &self.created_at_ms)?;
        state.serialize_field("updatedAtMs", &self.updated_at_ms)?;
        state.serialize_field("settings", &self.settings)?;
        state.serialize_field("assets", &self.assets)?;
        state.serialize_field("tracks", &self.tracks)?;
        state.serialize_field("components", &self.components)?;
        if self.schema_version >= 24 {
            state.serialize_field("markers", &self.markers)?;
        }
        if let Some(normalization) = &self.master_normalization {
            state.serialize_field("masterNormalization", normalization)?;
        }
        state.end()
    }
}

// Keep older documents readable while requiring explicit stacking in schema 9.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectDocument {
    #[serde(default, deserialize_with = "deserialize_double_option")]
    narration_manifests: Option<Option<Vec<NarrationManifest>>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    master_normalization: Option<Option<MasterNormalization>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    sound_definitions: Option<Option<Vec<SoundEventDefinition>>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    audio_buses: Option<Option<Vec<AudioBus>>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    fonts: Option<Option<std::collections::BTreeMap<String, FontRecord>>>,
    schema_version: u32,
    id: String,
    revision: u64,
    name: String,
    created_at_ms: u64,
    updated_at_ms: u64,
    settings: ProjectSettings,
    assets: BufferedValue,
    tracks: BufferedValue,
    #[serde(default)]
    components: Option<BufferedValue>,
    #[serde(default)]
    markers: Option<Vec<Marker>>,
}

impl TryFrom<ProjectDocument> for Project {
    type Error = String;

    fn try_from(mut value: ProjectDocument) -> Result<Self, Self::Error> {
        if value.schema_version < 47 && value.narration_manifests.is_some() {
            return Err("narration manifests require schema47".into());
        }
        if value.schema_version < 49
            && value
                .narration_manifests
                .as_ref()
                .and_then(Option::as_ref)
                .is_some_and(|manifests| {
                    manifests
                        .iter()
                        .any(|m| m.blocks.iter().any(|b| b.repair.is_some()))
                })
        {
            return Err("narration repair records require schema 49".into());
        }
        if value.schema_version >= 47
            && value
                .narration_manifests
                .as_ref()
                .is_none_or(Option::is_none)
        {
            return Err("schema47 requires narrationManifests array".into());
        }
        if value.master_normalization.is_some() && value.schema_version < 44 {
            return Err("master normalization requires schema44".into());
        }
        if let Some(normalization) = &value.master_normalization {
            normalization
                .as_ref()
                .ok_or_else(|| "master normalization must not be null".to_owned())?
                .validate()
                .map_err(|error| error.message)?;
        }
        if value.schema_version < 43
            && value
                .audio_buses
                .as_ref()
                .and_then(Option::as_ref)
                .is_some_and(|buses| buses.iter().any(|bus| bus.ducking.is_some()))
        {
            return Err("audio bus ducking requires schema43".into());
        }
        if value.schema_version < 42
            && value
                .audio_buses
                .as_ref()
                .and_then(Option::as_ref)
                .is_some_and(|buses| buses.iter().any(|bus| bus.dsp.is_some()))
        {
            return Err("audio bus DSP requires schema42".into());
        }
        if value.schema_version < 40 {
            if value.sound_definitions.is_some() {
                return Err("sound definitions require schema40".into());
            }
        } else if value.sound_definitions.as_ref().is_none_or(Option::is_none) {
            return Err("schema40 requires sound definitions".into());
        }
        if value.schema_version < 39 {
            if value.audio_buses.is_some() {
                return Err("audio buses require schema 39".into());
            }
            let premature = |tracks: &BufferedValue| {
                tracks.as_array().is_some_and(|tracks| {
                    tracks.iter().any(|track| {
                        track
                            .as_object()
                            .is_some_and(|t| t.contains_key("audioBusId"))
                    })
                })
            };
            if premature(&value.tracks)
                || value.components.as_ref().is_some_and(|components| {
                    components.as_array().is_some_and(|components| {
                        components.iter().any(|component| {
                            component.get("tracks").is_some_and(|tracks| {
                                tracks.as_array().is_some_and(|tracks| {
                                    tracks.iter().any(|track| {
                                        track
                                            .as_object()
                                            .is_some_and(|t| t.contains_key("audioBusId"))
                                    })
                                })
                            })
                        })
                    })
                })
            {
                return Err("audio track routing requires schema 39".into());
            }
        } else if value.audio_buses.as_ref().is_none_or(Option::is_none) {
            return Err("schema 39 requires audio buses".into());
        }
        if value.schema_version < 48
            && value.assets.as_array().is_some_and(|assets| {
                assets.iter().any(|asset| {
                    asset
                        .as_object()
                        .is_some_and(|asset| asset.contains_key("artworkDerivation"))
                })
            })
        {
            return Err("artwork derivation requires schema 48; development artwork schema47 is unsupported".into());
        }
        if value.schema_version < 38
            && value.assets.as_array().is_some_and(|assets| {
                assets.iter().any(|asset| {
                    asset
                        .get("origin")
                        .and_then(|origin| origin.get("generation"))
                        .and_then(serde_json::Value::as_object)
                        .is_some_and(|generation| generation.contains_key("alignment"))
                })
            })
        {
            return Err("speech alignment requires schema 38".into());
        }
        if value.schema_version < 46
            && value.assets.as_array().is_some_and(|assets| {
                assets.iter().any(|asset| {
                    asset
                        .get("origin")
                        .and_then(|origin| origin.get("generation"))
                        .and_then(|generation| generation.get("request"))
                        .and_then(serde_json::Value::as_object)
                        .is_some_and(|request| request.contains_key("narrationProfile"))
                })
            })
        {
            return Err("narration profile attribution requires schema 46".into());
        }
        let assets = value
            .assets
            .decode::<Vec<Asset>>()
            .map_err(|e| e.to_string())?;
        if value.schema_version < 37 {
            reject_group_compositing_fields(&value.tracks).map_err(|e| {
                format!("{}{e}", crate::error::GROUP_COMPOSITING_DECODE_ERROR_PREFIX)
            })?;
            if let Some(components) = &value.components {
                reject_group_compositing_fields(components).map_err(|e| {
                    format!("{}{e}", crate::error::GROUP_COMPOSITING_DECODE_ERROR_PREFIX)
                })?;
            }
        }
        if value.schema_version < 36 {
            reject_color_effect_fields(&value.tracks)
                .map_err(|e| format!("{}{e}", crate::error::COLOR_EFFECT_DECODE_ERROR_PREFIX))?;
            if let Some(components) = &value.components {
                reject_color_effect_fields(components).map_err(|e| {
                    format!("{}{e}", crate::error::COLOR_EFFECT_DECODE_ERROR_PREFIX)
                })?;
            }
        }
        if value.schema_version < 35 {
            reject_blend_fields(&value.tracks)
                .map_err(|e| format!("{}{e}", crate::error::BLEND_DECODE_ERROR_PREFIX))?;
            if let Some(components) = &value.components {
                reject_blend_fields(components)
                    .map_err(|e| format!("{}{e}", crate::error::BLEND_DECODE_ERROR_PREFIX))?;
            }
        }
        if value.schema_version < 34 {
            reject_matte_fields(&value.tracks)
                .map_err(|e| format!("{}{e}", crate::error::MATTE_DECODE_ERROR_PREFIX))?;
            if let Some(components) = &value.components {
                reject_matte_fields(components)
                    .map_err(|e| format!("{}{e}", crate::error::MATTE_DECODE_ERROR_PREFIX))?;
            }
        }
        if value.schema_version < 33 {
            reject_mask_animation_fields(&value.tracks)
                .map_err(|e| format!("{}{e}", crate::error::MASK_ACTIVATION_DECODE_ERROR_PREFIX))?;
            if let Some(components) = &value.components {
                reject_mask_animation_fields(components).map_err(|e| {
                    format!("{}{e}", crate::error::MASK_ACTIVATION_DECODE_ERROR_PREFIX)
                })?;
            }
        }
        if value.schema_version < 32 {
            reject_mask_fields(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_mask_fields(components)?;
            }
        }
        if value.schema_version < 31 {
            reject_animation_clocks(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_animation_clocks(components)?;
            }
        }
        if value.schema_version < 24
            && value
                .markers
                .as_ref()
                .is_some_and(|markers| !markers.is_empty())
        {
            return Err("markers require schema 24".into());
        }
        if value.schema_version >= 24 && value.markers.is_none() {
            return Err("schema 24 requires markers".into());
        }
        if value.schema_version < 24 {
            reject_marker_start_times(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_marker_start_times(components)?;
            }
        }
        if value.schema_version < 19 && value.fonts.is_some() {
            return Err("font catalogs require schema 19".into());
        }
        if (19..=PROJECT_SCHEMA_VERSION).contains(&value.schema_version)
            && value.fonts.as_ref().is_none_or(Option::is_none)
        {
            return Err("schema 19 requires font catalog".into());
        }
        if value.schema_version < 20 {
            reject_styled_text_fields(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_styled_text_fields(components)?;
            }
        }
        if value.schema_version < 22 {
            reject_animation_channels(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_animation_channels(components)?;
            }
        }
        if value.schema_version < 23 {
            reject_parameterized_curves(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_parameterized_curves(components)?;
            }
        }
        if value.schema_version < 25 {
            reject_animation_loops(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_animation_loops(components)?;
            }
        }
        if value.schema_version < 26 {
            reject_inherited_timing(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_inherited_timing(components)?;
            }
        }
        if value.schema_version < 30 {
            reject_pack_provenance(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_pack_provenance(components)?;
            }
        }
        if value.schema_version < 29 {
            reject_preset_provenance(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_preset_provenance(components)?;
            }
        }
        if value.schema_version < 28 {
            reject_motion_blur_fields(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_motion_blur_fields(components)?;
            }
        }
        if value.schema_version < 27 {
            reject_extended_visual_fields(&value.tracks)?;
            if let Some(components) = &value.components {
                reject_extended_visual_fields(components)?;
            }
        }
        prepare_text_documents(&mut value.tracks, value.schema_version)?;
        for item in value
            .tracks
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|track| track["items"].as_array().into_iter().flatten())
        {
            if item["type"] == "component_instance" {
                if value.schema_version < 13 {
                    return Err("root component instances require schema 13".into());
                }
                if item.get("slotValues").is_none() {
                    return Err("schema 13 requires root slotValues".into());
                }
            }
            if item["type"] == "repeater" && value.schema_version < 17 {
                return Err("repeater items require schema 17".into());
            }
        }
        if (9..=PROJECT_SCHEMA_VERSION).contains(&value.schema_version) {
            for track in value.tracks.as_array().into_iter().flatten() {
                for item in track["items"].as_array().into_iter().flatten() {
                    if item.get("zIndex").is_none() || item.get("stackOrder").is_none() {
                        return Err("schema 9 requires zIndex and stackOrder".into());
                    }
                }
            }
        }
        if (11..=PROJECT_SCHEMA_VERSION).contains(&value.schema_version)
            && value.components.is_none()
        {
            return Err("schema 11 requires components".into());
        }
        if value.schema_version < 11
            && value
                .components
                .as_ref()
                .is_some_and(|v| v.as_array().is_none_or(|v| !v.is_empty()))
        {
            return Err("components require schema 11".into());
        }
        if let Some(components) = value.components.as_mut() {
            for component in components
                .as_array_mut()
                .ok_or("components must be an array")?
            {
                let fields = component
                    .as_object_mut()
                    .ok_or("component must be an object")?;
                if value.schema_version < 12 {
                    if fields
                        .get("slots")
                        .is_some_and(|v| v.as_array().is_none_or(|v| !v.is_empty()))
                    {
                        return Err("slots require schema 12".into());
                    }
                    fields.insert("slots".into(), serde_json::json!([]));
                } else if !fields.contains_key("slots") {
                    return Err("schema 12 requires slots".into());
                }
                if value.schema_version < 24 {
                    if fields.get("markers").is_some_and(|markers| {
                        markers.as_array().is_none_or(|markers| !markers.is_empty())
                    }) {
                        return Err("component markers require schema 24".into());
                    }
                    fields.insert("markers".into(), serde_json::json!([]));
                } else if !fields.contains_key("markers") {
                    return Err("schema 24 requires component markers".into());
                }
                if let Some(tracks) = fields.get_mut("tracks") {
                    prepare_text_documents(tracks, value.schema_version)?;
                }
                for track in fields
                    .get_mut("tracks")
                    .and_then(serde_json::Value::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    for item in track
                        .get_mut("items")
                        .and_then(serde_json::Value::as_array_mut)
                        .into_iter()
                        .flatten()
                    {
                        if item["type"] == "component_instance" {
                            if value.schema_version < 12 {
                                if item
                                    .get("slotValues")
                                    .is_some_and(|v| v.as_object().is_none_or(|v| !v.is_empty()))
                                {
                                    return Err("slot values require schema 12".into());
                                }
                                item["slotValues"] = serde_json::json!({});
                            } else if item.get("slotValues").is_none() {
                                return Err("schema 12 requires slotValues".into());
                            }
                        }
                        if item["type"] == "repeater" && value.schema_version < 17 {
                            return Err("repeater items require schema 17".into());
                        }
                    }
                }
            }
        }
        let project = Self {
            narration_manifests: value.narration_manifests.flatten().unwrap_or_default(),
            master_normalization: value.master_normalization.flatten(),
            sound_definitions: value.sound_definitions.flatten().unwrap_or_default(),
            audio_buses: value.audio_buses.flatten().unwrap_or_default(),
            fonts: value.fonts.flatten().unwrap_or_default(),
            components: value
                .components
                .unwrap_or_else(|| serde_json::json!([]).into())
                .decode()
                .map_err(|e| e.to_string())?,
            schema_version: value.schema_version,
            id: value.id,
            revision: value.revision,
            name: value.name,
            created_at_ms: value.created_at_ms,
            updated_at_ms: value.updated_at_ms,
            settings: value.settings,
            assets,
            markers: value.markers.unwrap_or_default(),
            tracks: value.tracks.decode().map_err(|error| error.to_string())?,
        };
        project
            .validate_graphic_slot_schema()
            .map_err(|error| error.message)?;
        Ok(project)
    }
}

// Legacy preprocessing is restricted to the enclosing persisted schema. Direct
// current-schema persisted item decoding always requires a document.
fn reject_styled_text_fields(value: &serde_json::Value) -> Result<(), String> {
    match value {
        serde_json::Value::Object(object) => {
            if (object.get("runs").is_some_and(serde_json::Value::is_array)
                && object.contains_key("spans"))
                || (object.get("type").is_some_and(|v| v == "text")
                    && object
                        .get("style")
                        .is_some_and(|v| v.get("paintLayers").is_some()))
            {
                return Err("styled text spans and paints require schema 20".into());
            }
            for child in object.values() {
                reject_styled_text_fields(child)?;
            }
        }
        serde_json::Value::Array(values) => {
            for child in values {
                reject_styled_text_fields(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

// ProjectDocument supplies root tracks or component-definition arrays. Only
// actual tracks/items are model envelopes; dynamic slot maps are never visited.
fn inspect_model_items(
    value: &serde_json::Value,
    inspect: &impl Fn(&serde_json::Value) -> Result<(), String>,
) -> Result<(), String> {
    match value {
        serde_json::Value::Array(values) => {
            for value in values {
                inspect_model_items(value, inspect)?;
            }
        }
        serde_json::Value::Object(fields) => {
            if let Some(items) = fields.get("items").and_then(serde_json::Value::as_array) {
                for item in items {
                    inspect(item)?;
                }
            }
            if let Some(tracks) = fields.get("tracks") {
                inspect_model_items(tracks, inspect)?;
            }
            if let Some(components) = fields.get("components") {
                inspect_model_items(components, inspect)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn reject_animation_channels(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &|item| {
        if item.get("animationChannels").is_some() {
            return Err("animation channels require schema 22".into());
        }
        Ok(())
    })
}

fn reject_parameterized_curves(value: &serde_json::Value) -> Result<(), String> {
    match value {
        serde_json::Value::Object(object) => {
            if let Some(channels) = object
                .get("animationChannels")
                .and_then(serde_json::Value::as_array)
            {
                for channel in channels {
                    if let Some(keyframes) = channel
                        .get("keyframes")
                        .and_then(serde_json::Value::as_array)
                        && keyframes.iter().any(|keyframe| {
                            keyframe
                                .get("curve")
                                .is_some_and(serde_json::Value::is_object)
                        })
                    {
                        return Err("parameterized animation curves require schema 23".into());
                    }
                }
            }
            for child in object.values() {
                reject_parameterized_curves(child)?;
            }
        }
        serde_json::Value::Array(values) => {
            for child in values {
                reject_parameterized_curves(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn reject_animation_loops(value: &serde_json::Value) -> Result<(), String> {
    match value {
        serde_json::Value::Object(object) => {
            if object
                .get("animationChannels")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|channels| {
                    channels.iter().any(|channel| channel.get("loop").is_some())
                })
            {
                return Err("animation loops require schema 25".into());
            }
            for child in object.values() {
                reject_animation_loops(child)?;
            }
        }
        serde_json::Value::Array(values) => {
            for child in values {
                reject_animation_loops(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn reject_inherited_timing(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &|item| {
        if item.get("staggerMs").is_some()
            || item
                .get("repeater")
                .is_some_and(|repeater| repeater.get("timeOffsetMs").is_some())
        {
            return Err("inherited animation timing requires schema 26".into());
        }
        Ok(())
    })
}

fn reject_animation_clocks(value: &serde_json::Value) -> Result<(), String> {
    match value {
        serde_json::Value::Object(fields) => {
            if let Some(items) = fields.get("items").and_then(serde_json::Value::as_array) {
                for item in items {
                    if item.get("legacyAnimationClock").is_some()
                        || item
                            .get("animationChannels")
                            .and_then(serde_json::Value::as_array)
                            .is_some_and(|channels| {
                                channels
                                    .iter()
                                    .any(|channel| channel.get("clock").is_some())
                            })
                    {
                        return Err("retained animation clocks require schema 31".into());
                    }
                }
            }
            if let Some(tracks) = fields.get("tracks") {
                reject_animation_clocks(tracks)?;
            }
        }
        serde_json::Value::Array(values) => {
            for child in values {
                reject_animation_clocks(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn reject_pack_provenance(value: &serde_json::Value) -> Result<(), String> {
    match value {
        serde_json::Value::Object(fields) => {
            if let Some(items) = fields.get("items").and_then(serde_json::Value::as_array) {
                for item in items {
                    if item
                        .get("animationPresetProvenance")
                        .and_then(serde_json::Value::as_object)
                        .is_some_and(|sources| {
                            sources.values().any(|source| {
                                source
                                    .get("parameters")
                                    .is_some_and(|p| p.get("kind").is_some())
                            })
                        })
                    {
                        return Err("tagged preset provenance requires schema 30".into());
                    }
                }
            }
            if let Some(tracks) = fields.get("tracks") {
                reject_pack_provenance(tracks)?;
            }
        }
        serde_json::Value::Array(values) => {
            for child in values {
                reject_pack_provenance(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn reject_preset_provenance(value: &serde_json::Value) -> Result<(), String> {
    match value {
        serde_json::Value::Object(fields) => {
            // Inspect the item envelope, not user-selected keys in slotValues.
            if let Some(items) = fields.get("items").and_then(serde_json::Value::as_array) {
                for item in items {
                    if item.get("animationPresetProvenance").is_some() {
                        return Err("preset provenance requires schema 29".into());
                    }
                }
            }
            if let Some(tracks) = fields.get("tracks") {
                reject_preset_provenance(tracks)?;
            }
        }
        serde_json::Value::Array(values) => {
            for child in values {
                reject_preset_provenance(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn reject_motion_blur_fields(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &check_motion_blur_fields)
}

fn check_motion_blur_fields(item: &serde_json::Value) -> Result<(), String> {
    if item.get("motionBlur").is_some() {
        return Err("motion blur requires schema 28".into());
    }
    Ok(())
}

pub(crate) fn reject_extended_visual_fields(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &check_extended_visual_fields)
}

fn check_extended_visual_fields(item: &serde_json::Value) -> Result<(), String> {
    if item.get("crop").is_some() || item.get("effects").is_some() {
        return Err("extended visual properties require schema 27".into());
    }
    if item
        .get("animationChannels")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|channels| {
            channels.iter().any(|channel| {
                channel
                    .get("property")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|property| {
                        matches!(
                            property,
                            "transform.rotation_deg"
                                | "media.crop_x"
                                | "media.crop_y"
                                | "media.crop_width"
                                | "media.crop_height"
                                | "graphic.path_points"
                                | "graphic.path_trim"
                                | "graphic.gradient_stops"
                                | "effect.blur_radius"
                                | "effect.glow_radius"
                                | "effect.tint_color"
                                | "effect.vignette_amount"
                        )
                    })
            })
        })
    {
        return Err("extended animation requires schema 27".into());
    }
    Ok(())
}

// Only typed operation owners are inspected. Slot names and values are data,
// even when their keys match historical item fields.
fn find_edit_fields(
    operations: &[EditOperation],
    inspect: &impl Fn(&serde_json::Value) -> Result<(), String>,
    inspect_preset: &impl Fn(&AnimationPresetParameters) -> Result<(), String>,
) -> Result<Option<String>, CoreError> {
    for operation in operations {
        let result = match operation {
            EditOperation::UpdateItem { .. } | EditOperation::SetAnimationChannels { .. } => {
                inspect(&serde_json::to_value(operation)?)
            }
            EditOperation::ComponentCreate { tracks, .. }
            | EditOperation::ComponentUpdate { tracks, .. } => {
                inspect_model_items(&serde_json::to_value(tracks)?, inspect)
            }
            EditOperation::ApplyAnimationPreset { parameters, .. } => inspect_preset(parameters),
            _ => Ok(()),
        };
        if let Err(message) = result {
            return Ok(Some(message));
        }
    }
    Ok(None)
}

pub(crate) fn find_motion_blur_edit_fields(
    operations: &[EditOperation],
) -> Result<Option<String>, CoreError> {
    find_edit_fields(
        operations,
        &check_motion_blur_fields,
        &|parameters| match parameters {
            AnimationPresetParameters::Pack(MotionPresetParameters::ImpactSlam {
                motion_blur,
                ..
            }) => check_motion_blur_fields(&serde_json::json!({"motionBlur": motion_blur})),
            _ => Ok(()),
        },
    )
}

pub(crate) fn find_extended_visual_edit_fields(
    operations: &[EditOperation],
) -> Result<Option<String>, CoreError> {
    find_edit_fields(
        operations,
        &check_extended_visual_fields,
        &|parameters| match parameters {
            AnimationPresetParameters::Scalar(parameters) => check_extended_visual_fields(
                &serde_json::json!({"animationChannels":[{"property": parameters.property}]}),
            ),
            _ => Ok(()),
        },
    )
}

pub(crate) fn reject_group_compositing_fields(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &check_group_compositing_fields)
}
fn check_group_compositing_fields(value: &serde_json::Value) -> Result<(), String> {
    let effects = value.get("effects").and_then(serde_json::Value::as_array);
    if value.get("clip").is_some_and(|clip| !clip.is_null())
        || effects.is_some_and(|effects| {
            effects.iter().any(|effect| {
                matches!(
                    effect.get("type").and_then(serde_json::Value::as_str),
                    Some("screen_flash" | "particle_overlay")
                )
            })
        })
        || (matches!(
            value.get("type").and_then(serde_json::Value::as_str),
            Some("group" | "component_instance")
        ) && effects.is_some_and(|effects| !effects.is_empty()))
    {
        return Err("group clipping and overlays require schema 37".into());
    }
    Ok(())
}
pub(crate) fn reject_raw_group_compositing_edit_fields(
    value: &serde_json::Value,
) -> Result<(), String> {
    if let Some(operations) = value.as_array() {
        for operation in operations {
            match operation
                .get("operation")
                .and_then(serde_json::Value::as_str)
            {
                Some("update_item") => check_group_compositing_fields(operation)?,
                Some("component_create" | "component_update") => {
                    if let Some(tracks) = operation.get("tracks") {
                        reject_group_compositing_fields(tracks)?;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}
/// Source-version guard only: alias/model validation stays in canonical replay.
pub(crate) fn reject_source_group_compositing_edits(
    base: &Project,
    value: &serde_json::Value,
) -> Result<(), String> {
    reject_raw_group_compositing_edit_fields(value)?;
    let mut aggregates: std::collections::BTreeSet<String> = base
        .tracks
        .iter()
        .flat_map(|t| &t.items)
        .filter(|item| {
            matches!(
                item,
                TimelineItem::Group(_) | TimelineItem::ComponentInstance(_)
            )
        })
        .map(|item| item.id().to_owned())
        .collect();
    if let Some(operations) = value.as_array() {
        for operation in operations {
            match operation
                .get("operation")
                .and_then(serde_json::Value::as_str)
            {
                Some("add_group" | "add_component_instance") => {
                    if let Some(alias) = operation
                        .get("resultAlias")
                        .and_then(serde_json::Value::as_str)
                    {
                        aggregates.insert(format!("@{alias}"));
                    }
                }
                Some("duplicate_items") => {
                    if operation
                        .get("itemIds")
                        .and_then(serde_json::Value::as_array)
                        .and_then(|ids| ids.first())
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|id| aggregates.contains(id))
                        && let Some(alias) = operation
                            .get("resultAlias")
                            .and_then(serde_json::Value::as_str)
                    {
                        aggregates.insert(format!("@{alias}"));
                    }
                }
                Some("update_item")
                    if operation
                        .get("itemId")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|id| aggregates.contains(id))
                        && operation
                            .get("effects")
                            .and_then(serde_json::Value::as_array)
                            .is_some_and(|effects| !effects.is_empty()) =>
                {
                    return Err("aggregate effects require schema 37".into());
                }

                _ => {}
            }
        }
    }
    Ok(())
}

pub(crate) fn reject_color_effect_fields(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &check_color_effect_fields)
}
fn check_color_effect_fields(value: &serde_json::Value) -> Result<(), String> {
    if value
        .get("effects")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|effects| {
            effects.iter().any(|effect| {
                effect.get("type").and_then(serde_json::Value::as_str) == Some("color_adjustment")
            })
        })
    {
        return Err("color adjustment requires schema 36".into());
    }
    Ok(())
}
pub(crate) fn reject_raw_color_effect_edit_fields(value: &serde_json::Value) -> Result<(), String> {
    if let Some(operations) = value.as_array() {
        for operation in operations {
            match operation
                .get("operation")
                .and_then(serde_json::Value::as_str)
            {
                Some("update_item") => check_color_effect_fields(operation)?,
                Some("component_create" | "component_update") => {
                    if let Some(tracks) = operation.get("tracks") {
                        reject_color_effect_fields(tracks)?;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

pub(crate) fn reject_blend_fields(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &check_blend_fields)
}
fn check_blend_fields(value: &serde_json::Value) -> Result<(), String> {
    if value.get("blendMode").is_some() {
        return Err("blend modes require schema 35".into());
    }
    Ok(())
}
pub(crate) fn reject_raw_blend_edit_fields(value: &serde_json::Value) -> Result<(), String> {
    if let Some(operations) = value.as_array() {
        for operation in operations {
            match operation
                .get("operation")
                .and_then(serde_json::Value::as_str)
            {
                Some("update_item") => check_blend_fields(operation)?,
                Some("component_create" | "component_update") => {
                    if let Some(tracks) = operation.get("tracks") {
                        reject_blend_fields(tracks)?;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

pub(crate) fn reject_matte_fields(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &check_matte_fields)
}
fn check_matte_fields(value: &serde_json::Value) -> Result<(), String> {
    if value.get("matte").is_some() || value.get("matteOnly").is_some() {
        return Err("track mattes require schema 34".into());
    }
    Ok(())
}
pub(crate) fn reject_raw_matte_edit_fields(value: &serde_json::Value) -> Result<(), String> {
    if let Some(operations) = value.as_array() {
        for operation in operations {
            match operation
                .get("operation")
                .and_then(serde_json::Value::as_str)
            {
                Some("update_item") => check_matte_fields(operation)?,
                Some("component_create" | "component_update") => {
                    if let Some(tracks) = operation.get("tracks") {
                        reject_matte_fields(tracks)?;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

pub(crate) fn reject_mask_fields(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &check_mask_fields)
}
fn check_mask_fields(value: &serde_json::Value) -> Result<(), String> {
    if value.get("masks").is_some() {
        return Err("mask models require schema 32".into());
    }
    Ok(())
}
pub(crate) fn find_mask_edit_fields(
    operations: &[EditOperation],
) -> Result<Option<String>, CoreError> {
    find_edit_fields(
        operations,
        &|value| {
            check_blend_fields(value)?;
            check_matte_fields(value)?;
            check_mask_fields(value)?;
            check_mask_animation_fields(value)
        },
        &|_| Ok(()),
    )
}

fn check_mask_animation_fields(value: &serde_json::Value) -> Result<(), String> {
    if value
        .get("animationChannels")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|channels| {
            channels.iter().any(|c| {
                c.get("property")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|p| p.starts_with("mask."))
                    || c.get("target")
                        .and_then(|t| t.get("kind"))
                        .is_some_and(|k| k == "mask")
            })
        })
    {
        return Err("mask animation requires schema 33".into());
    }
    Ok(())
}
fn reject_mask_animation_fields(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &check_mask_animation_fields)
}
pub(crate) fn find_mask_animation_edit_fields(
    operations: &[EditOperation],
) -> Result<Option<String>, CoreError> {
    find_edit_fields(operations, &check_mask_animation_fields, &|_| Ok(()))
}

// Inspect original operation objects before omitted empty metadata can erase
// presence. Only canonical operation owners are visited; slot data is untouched.
pub(crate) fn reject_raw_mask_edit_fields(value: &serde_json::Value) -> Result<(), String> {
    if let Some(operations) = value.as_array() {
        for operation in operations {
            match operation
                .get("operation")
                .and_then(serde_json::Value::as_str)
            {
                Some("update_item") => check_mask_fields(operation)?,
                Some("component_create" | "component_update") => {
                    if let Some(tracks) = operation.get("tracks") {
                        reject_mask_fields(tracks)?;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}

fn reject_marker_start_times(value: &serde_json::Value) -> Result<(), String> {
    inspect_model_items(value, &|item| {
        if item.get("startTime").is_some() {
            return Err("marker-relative start times require schema 24".into());
        }
        Ok(())
    })
}

fn prepare_text_documents(tracks: &mut serde_json::Value, version: u32) -> Result<(), String> {
    for item in tracks
        .as_array_mut()
        .into_iter()
        .flatten()
        .flat_map(|track| {
            track
                .get_mut("items")
                .and_then(serde_json::Value::as_array_mut)
                .into_iter()
                .flatten()
        })
    {
        if item["type"] == "text" {
            if version < 21 && item.get("style").is_some_and(|s| s.get("layout").is_some()) {
                return Err("advanced text layout requires schema 21".into());
            }
            if version < 19 && item.get("fontBinding").is_some() {
                return Err("text font bindings require schema 19".into());
            }
            if (19..=PROJECT_SCHEMA_VERSION).contains(&version)
                && item.get("fontBinding").is_none_or(|v| v.is_null())
            {
                return Err("schema 19 requires text font binding".into());
            }
        }
        if item["type"] == "text" && version < 18 {
            if item.get("document").is_some() {
                return Err("text item documents require schema 18".into());
            }
            let text = item
                .get("text")
                .and_then(serde_json::Value::as_str)
                .ok_or("text must be a string")?
                .to_owned();
            item["document"] = serde_json::json!({"runs":[{"text":text}]});
        }
    }
    Ok(())
}

impl Project {
    pub(crate) fn validate_graphic_slot_schema(&self) -> Result<(), CoreError> {
        if self.schema_version < 45
            && self
                .components
                .iter()
                .flat_map(|component| &component.slots)
                .any(|slot| {
                    matches!(
                        slot.binding.property,
                        SlotProperty::ShapeFillColor
                            | SlotProperty::ShapeStrokeColor
                            | SlotProperty::GridDotPaintColor
                    )
                })
        {
            return Err(CoreError::new(
                ErrorCode::InvalidArgument,
                "solid graphic color slots require schema45",
            ));
        }
        Ok(())
    }

    pub fn duration_ms(&self) -> u64 {
        self.tracks
            .iter()
            .flat_map(|track| &track.items)
            .map(TimelineItem::end_ms)
            .max()
            .unwrap_or(0)
    }

    pub fn find_item(&self, item_id: &str) -> Option<&TimelineItem> {
        self.tracks
            .iter()
            .flat_map(|track| &track.items)
            .find(|item| item.id() == item_id)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            width: 1_920,
            height: 1_080,
            fps: 30,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaType {
    Image,
    Video,
    Audio,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct SpeechVoiceId(pub String);

impl SpeechVoiceId {
    pub fn validate(&self) -> Result<(), CoreError> {
        validate_speech_identifier(&self.0, "speech voice ID")
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeechSynthesisRequest {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "narration_profiles::deserialize_present_attribution"
    )]
    pub narration_profile: Option<NarrationProfileAttribution>,
    pub text: String,
    pub language: String,
    pub voice_id: SpeechVoiceId,
    pub speed: f64,
    #[serde(default)]
    pub text_options: SpeechTextOptions,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechNormalization {
    None,
    #[default]
    Basic,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechChunking {
    None,
    #[default]
    Sentence,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeechPronunciation {
    pub term: String,
    pub spoken: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeechTextOptions {
    pub normalization: SpeechNormalization,
    pub pronunciations: Vec<SpeechPronunciation>,
    pub chunking: SpeechChunking,
    pub sentence_pause_ms: u64,
}

impl Default for SpeechTextOptions {
    fn default() -> Self {
        Self {
            normalization: SpeechNormalization::Basic,
            pronunciations: vec![],
            chunking: SpeechChunking::Sentence,
            sentence_pause_ms: 120,
        }
    }
}

impl SpeechTextOptions {
    fn validate(&self) -> Result<(), CoreError> {
        if self.pronunciations.len() > 100 || self.sentence_pause_ms > 5_000 {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "speech text options exceed supported limits",
            ));
        }
        let mut terms = std::collections::HashSet::new();
        for pronunciation in &self.pronunciations {
            let term = pronunciation.term.trim();
            let spoken = pronunciation.spoken.trim();
            if term.is_empty()
                || spoken.is_empty()
                || term.chars().count() > 128
                || spoken.chars().count() > 256
                || !terms.insert(term)
            {
                return Err(CoreError::new(
                    ErrorCode::ValidationFailed,
                    "speech pronunciations must be unique, non-empty, and bounded",
                ));
            }
        }
        Ok(())
    }
}

impl SpeechSynthesisRequest {
    pub fn validate(&self) -> Result<(), CoreError> {
        if let Some(profile) = &self.narration_profile {
            profile.validate()?;
        }
        if self.text.trim().is_empty() {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "speech text cannot be empty",
            ));
        }
        validate_speech_identifier(&self.language, "speech language")?;
        self.voice_id.validate()?;
        self.text_options.validate()?;
        if !self.speed.is_finite() || self.speed <= 0.0 {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "speech speed must be finite and positive",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeechGeneration {
    pub request: SpeechSynthesisRequest,
    pub provider_id: String,
    pub model_id: String,
    pub model_version: Option<String>,
    pub sample_rate_hz: u32,
    pub generated_at_ms: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "speech_alignment::deserialize_present_alignment"
    )]
    pub alignment: Option<SpeechAlignment>,
}

impl SpeechGeneration {
    pub fn validate(&self) -> Result<(), CoreError> {
        self.request.validate()?;
        validate_speech_identifier(&self.provider_id, "speech provider ID")?;
        validate_speech_identifier(&self.model_id, "speech model ID")?;
        if self
            .model_version
            .as_ref()
            .is_some_and(|version| version.trim().is_empty())
        {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "speech model version cannot be empty",
            ));
        }
        if self.sample_rate_hz == 0 {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "speech sample rate must be positive",
            ));
        }
        if self.generated_at_ms == 0 {
            return Err(CoreError::new(
                ErrorCode::ValidationFailed,
                "speech generation timestamp must be positive",
            ));
        }
        if let Some(alignment) = &self.alignment {
            alignment.validate()?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", content = "generation", rename_all = "snake_case")]
pub enum GeneratedAssetOrigin {
    SpeechSynthesis(SpeechGeneration),
}

impl GeneratedAssetOrigin {
    pub fn validate(&self) -> Result<(), CoreError> {
        match self {
            Self::SpeechSynthesis(generation) => generation.validate(),
        }
    }
}

fn validate_speech_identifier(value: &str, name: &str) -> Result<(), CoreError> {
    if value.trim().is_empty() {
        return Err(CoreError::new(
            ErrorCode::ValidationFailed,
            format!("{name} cannot be empty"),
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Asset {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "artwork::deserialize_derivation"
    )]
    pub artwork_derivation: Option<ArtworkDerivation>,
    pub id: String,
    pub media_type: MediaType,
    pub file_name: String,
    pub project_relative_path: String,
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub has_audio: bool,
    #[serde(default)]
    pub origin: Option<GeneratedAssetOrigin>,
    #[serde(default)]
    pub content_hash: Option<ContentHash>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub probe: Option<MediaProbeFacts>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContentHash {
    pub algorithm: String,
    pub digest: String,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaProbeFacts {
    pub duration_ms: Option<u64>,
    pub has_audio: bool,
    pub has_video: bool,
    pub format_name: Option<String>,
    pub video_codec: Option<String>,
    pub video_width: Option<u32>,
    pub video_height: Option<u32>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<u32>,
    pub audio_sample_rate_hz: Option<u32>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackType {
    Video,
    Overlay,
    Audio,
    Caption,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Track {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_bus_id: Option<String>,
    pub id: String,
    pub name: String,
    pub track_type: TrackType,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub audio_role: AudioTrackRole,
    #[serde(default)]
    pub ducking: Option<DuckingSettings>,
    pub items: Vec<TimelineItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TimelineItem {
    ComponentInstance(ComponentInstanceItem),
    Group(GroupItem),
    Media(MediaItem),
    Text(TextItem),
    SolidColor(SolidColorItem),
    Rectangle(RectangleItem),
    Shape(ShapeItem),
    Svg(SvgItem),
    Grid(GridItem),
    Repeater(RepeaterItem),
    Caption(CaptionItem),
    Transition(TransitionItem),
}

impl TimelineItem {
    pub fn id(&self) -> &str {
        match self {
            Self::Group(item) => &item.id,
            Self::ComponentInstance(item) => &item.id,
            Self::Media(item) => &item.id,
            Self::Text(item) => &item.id,
            Self::SolidColor(item) => &item.id,
            Self::Rectangle(item) => &item.id,
            Self::Shape(item) => &item.id,
            Self::Svg(item) => &item.id,
            Self::Grid(item) => &item.id,
            Self::Repeater(item) => &item.id,
            Self::Caption(item) => &item.id,
            Self::Transition(item) => &item.id,
        }
    }

    pub fn start_ms(&self) -> u64 {
        match self {
            Self::Group(item) => item.start_ms,
            Self::ComponentInstance(item) => item.start_ms,
            Self::Media(item) => item.start_ms,
            Self::Text(item) => item.start_ms,
            Self::SolidColor(item) => item.start_ms,
            Self::Rectangle(item) => item.start_ms,
            Self::Shape(item) => item.start_ms,
            Self::Svg(item) => item.start_ms,
            Self::Grid(item) => item.start_ms,
            Self::Repeater(item) => item.start_ms,
            Self::Caption(item) => item.start_ms,
            Self::Transition(item) => item.start_ms,
        }
    }

    pub fn duration_ms(&self) -> u64 {
        match self {
            Self::Group(item) => item.duration_ms,
            Self::ComponentInstance(item) => item.duration_ms,
            Self::Media(item) => item.duration_ms,
            Self::Text(item) => item.duration_ms,
            Self::SolidColor(item) => item.duration_ms,
            Self::Rectangle(item) => item.duration_ms,
            Self::Shape(item) => item.duration_ms,
            Self::Svg(item) => item.duration_ms,
            Self::Grid(item) => item.duration_ms,
            Self::Repeater(item) => item.duration_ms,
            Self::Caption(item) => item.duration_ms,
            Self::Transition(item) => item.duration_ms,
        }
    }

    pub fn end_ms(&self) -> u64 {
        self.start_ms().saturating_add(self.duration_ms())
    }

    pub fn overlaps(&self, start_ms: u64, end_ms: u64) -> bool {
        self.start_ms() < end_ms && self.end_ms() > start_ms
    }

    pub fn keyframes(&self) -> &[Keyframe] {
        match self {
            Self::Group(_) | Self::ComponentInstance(_) | Self::Repeater(_) => &[],
            Self::Media(v) => &v.keyframes,
            Self::Text(v) => &v.keyframes,
            Self::SolidColor(v) => &v.keyframes,
            Self::Rectangle(v) => &v.keyframes,
            Self::Shape(v) => &v.keyframes,
            Self::Svg(v) => &v.keyframes,
            Self::Grid(v) => &v.keyframes,
            Self::Caption(_) | Self::Transition(_) => &[],
        }
    }

    pub fn keyframes_mut(&mut self) -> Option<&mut Vec<Keyframe>> {
        match self {
            Self::Group(_) | Self::ComponentInstance(_) | Self::Repeater(_) => None,
            Self::Media(item) => Some(&mut item.keyframes),
            Self::Text(item) => Some(&mut item.keyframes),
            Self::SolidColor(item) => Some(&mut item.keyframes),
            Self::Rectangle(item) => Some(&mut item.keyframes),
            Self::Shape(item) => Some(&mut item.keyframes),
            Self::Svg(item) => Some(&mut item.keyframes),
            Self::Grid(item) => Some(&mut item.keyframes),
            Self::Caption(_) => None,
            Self::Transition(_) => None,
        }
    }

    pub fn hidden(&self) -> bool {
        self.visual_properties().hidden
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        self.visual_properties_mut().hidden = hidden;
    }

    pub fn visual_properties(&self) -> &VisualProperties {
        match self {
            Self::Group(item) => &item.visual_properties,
            Self::ComponentInstance(item) => &item.visual_properties,
            Self::Media(item) => &item.visual_properties,
            Self::Text(item) => &item.visual_properties,
            Self::SolidColor(item) => &item.visual_properties,
            Self::Rectangle(item) => &item.visual_properties,
            Self::Shape(item) => &item.visual_properties,
            Self::Svg(item) => &item.visual_properties,
            Self::Grid(item) => &item.visual_properties,
            Self::Repeater(item) => &item.visual_properties,
            Self::Caption(item) => &item.visual_properties,
            Self::Transition(item) => &item.visual_properties,
        }
    }

    pub fn visual_properties_mut(&mut self) -> &mut VisualProperties {
        match self {
            Self::Group(item) => &mut item.visual_properties,
            Self::ComponentInstance(item) => &mut item.visual_properties,
            Self::Media(item) => &mut item.visual_properties,
            Self::Text(item) => &mut item.visual_properties,
            Self::SolidColor(item) => &mut item.visual_properties,
            Self::Rectangle(item) => &mut item.visual_properties,
            Self::Shape(item) => &mut item.visual_properties,
            Self::Svg(item) => &mut item.visual_properties,
            Self::Grid(item) => &mut item.visual_properties,
            Self::Repeater(item) => &mut item.visual_properties,
            Self::Caption(item) => &mut item.visual_properties,
            Self::Transition(item) => &mut item.visual_properties,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisualProperties {
    #[serde(default, skip_serializing_if = "BlendMode::is_normal")]
    pub blend_mode: BlendMode,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub legacy_animation_clock: Option<AnimationClock>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub crop: Option<MediaCrop>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub clip: Option<CompositionClip>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub motion_blur: Option<MotionBlur>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<VisualEffect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<Mask>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub matte: Option<MatteReference>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub matte_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_time: Option<TimeExpression>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation_channels: Vec<AnimationChannel>,
    #[serde(
        default,
        deserialize_with = "animation_presets::provenance_map",
        skip_serializing_if = "std::collections::BTreeMap::is_empty"
    )]
    pub animation_preset_provenance:
        std::collections::BTreeMap<AnimationChannelProperty, AnimationPresetProvenance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ParentReference>,
    #[serde(default)]
    pub z_index: i32,
    #[serde(default)]
    pub stack_order: u32,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform2d: Option<Transform2D>,
    #[serde(default)]
    pub hidden: bool,
}

impl VisualProperties {
    pub fn new(transform: Transform, hidden: bool) -> Self {
        Self {
            blend_mode: BlendMode::Normal,
            legacy_animation_clock: None,
            crop: None,
            clip: None,
            motion_blur: None,
            effects: Vec::new(),
            masks: Vec::new(),
            matte: None,
            matte_only: false,
            start_time: None,
            animation_channels: Vec::new(),
            animation_preset_provenance: Default::default(),
            parent: None,
            transform,
            hidden,
            transform2d: None,
            z_index: 0,
            stack_order: 0,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParentReference {
    pub scope: String,
    pub id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComponentDefinition {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    pub tracks: Vec<Track>,
    pub slots: Vec<TemplateSlot>,
    #[serde(default)]
    pub markers: Vec<Marker>,
}

fn deserialize_present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SlotKind {
    Text,
    RichText,
    Color,
    Number,
    Boolean,
    Enum,
    Duration,
    Asset,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum SlotProperty {
    #[serde(rename = "text.document")]
    TextDocument,
    #[serde(rename = "text.color")]
    TextColor,
    #[serde(rename = "visual.opacity")]
    VisualOpacity,
    #[serde(rename = "visual.hidden")]
    VisualHidden,
    #[serde(rename = "text.alignment")]
    TextAlignment,
    #[serde(rename = "item.durationMs")]
    ItemDuration,
    #[serde(rename = "media.asset")]
    MediaAsset,
    #[serde(rename = "shape.fill.color")]
    ShapeFillColor,
    #[serde(rename = "shape.stroke.color")]
    ShapeStrokeColor,
    #[serde(rename = "grid.dot.paint.color")]
    GridDotPaintColor,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SlotBinding {
    pub target_layer_id: String,
    pub property: SlotProperty,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SlotConstraints {
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub min_length: Option<u64>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_length: Option<u64>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub min: Option<f64>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub max: Option<f64>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub choices: Option<Vec<String>>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub asset_kinds: Option<Vec<MediaType>>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TemplateSlot {
    pub id: String,
    pub name: String,
    pub kind: SlotKind,
    pub required: bool,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub default_value: Option<SlotValue>,
    pub binding: SlotBinding,
    pub constraints: SlotConstraints,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum SlotValue {
    Text(String),
    RichText(RichTextDocument),
    Color(String),
    Number(f64),
    Boolean(bool),
    Enum(String),
    Duration(u64),
    Asset(SlotAssetReference),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RichTextDocument {
    pub runs: Vec<RichTextRun>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub spans: Option<Box<[TextSpan]>>,
}

impl RichTextDocument {
    pub fn plain(text: String) -> Self {
        Self {
            spans: None,
            runs: vec![RichTextRun {
                text,
                bold: None,
                italic: None,
                color: None,
            }],
        }
    }

    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    pub(crate) fn styled_runs(&self, base_color: &str) -> Option<Vec<RichTextRun>> {
        self.runs
            .iter()
            .any(|run| {
                run.bold == Some(true)
                    || run.italic == Some(true)
                    || run
                        .color
                        .as_ref()
                        .is_some_and(|color| !color.eq_ignore_ascii_case(base_color))
            })
            .then(|| self.runs.clone())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RichTextRun {
    pub text: String,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub bold: Option<bool>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub italic: Option<bool>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub color: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SlotAssetReference {
    pub kind: SlotAssetKind,
    pub scope: SlotAssetScope,
    pub id: String,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SlotAssetKind {
    Asset,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum SlotAssetScope {
    Project,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComponentInstanceItem {
    pub id: String,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub stagger_ms: u64,
    pub component_id: String,
    pub start_ms: u64,
    pub trim_start_ms: u64,
    pub duration_ms: u64,
    pub time_scale: f64,
    #[serde(default)]
    pub slot_values: std::collections::BTreeMap<String, SlotValue>,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GroupItem {
    pub id: String,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub stagger_ms: u64,
    pub start_ms: u64,
    pub duration_ms: u64,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaItem {
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub audio_event: Option<AudioEventItem>,
    pub id: String,
    pub asset_id: String,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub source_in_ms: u64,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
    pub audio: AudioSettings,
    pub keyframes: Vec<Keyframe>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_binding: Option<FontBinding>,
    pub id: String,
    pub text: String,
    pub document: RichTextDocument,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub font_size: u32,
    pub color: String,
    pub font_family: Option<String>,
    #[serde(default)]
    pub font_path: Option<String>,
    #[serde(default)]
    pub style: TextStyle,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
    pub keyframes: Vec<Keyframe>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignment {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorPoint {
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    Center,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextShadow {
    pub color: String,
    pub opacity: f64,
    pub offset_x: i32,
    pub offset_y: i32,
}

impl Default for TextShadow {
    fn default() -> Self {
        Self {
            color: "#000000".into(),
            opacity: 0.0,
            offset_x: 0,
            offset_y: 0,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextPadding {
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub left: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextStyle {
    #[serde(
        default,
        deserialize_with = "deserialize_text_layout",
        skip_serializing_if = "Option::is_none"
    )]
    pub layout: Option<Box<TextLayout>>,
    #[serde(
        default,
        deserialize_with = "deserialize_present",
        skip_serializing_if = "Option::is_none"
    )]
    pub paint_layers: Option<Box<[TextPaintLayer]>>,
    #[serde(default)]
    pub alignment: TextAlignment,
    #[serde(default)]
    pub wrap_width_px: Option<u32>,
    #[serde(default)]
    pub line_spacing_px: i32,
    #[serde(default = "default_black")]
    pub outline_color: String,
    #[serde(default)]
    pub outline_width_px: u32,
    #[serde(default)]
    pub shadow: TextShadow,
    #[serde(default = "default_black")]
    pub background_color: String,
    #[serde(default)]
    pub background_opacity: f64,
    #[serde(default)]
    pub padding: TextPadding,
    #[serde(default)]
    pub anchor: AnchorPoint,
}

fn default_black() -> String {
    "#000000".into()
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            layout: None,
            paint_layers: None,
            alignment: TextAlignment::Left,
            wrap_width_px: None,
            line_spacing_px: 0,
            outline_color: default_black(),
            outline_width_px: 0,
            shadow: TextShadow::default(),
            background_color: default_black(),
            background_opacity: 0.0,
            padding: TextPadding::default(),
            anchor: AnchorPoint::TopLeft,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SolidColorItem {
    pub id: String,
    pub color: String,
    pub start_ms: u64,
    pub duration_ms: u64,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
    pub keyframes: Vec<Keyframe>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RectangleItem {
    pub id: String,
    pub color: String,
    pub width: u32,
    pub height: u32,
    pub start_ms: u64,
    pub duration_ms: u64,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
    pub keyframes: Vec<Keyframe>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShapeItem {
    pub id: String,
    pub geometry: ShapeGeometry,
    #[serde(deserialize_with = "shape::required_nullable")]
    pub fill: Option<crate::Paint>,
    #[serde(deserialize_with = "shape::required_nullable")]
    pub stroke: Option<crate::Stroke>,
    pub start_ms: u64,
    pub duration_ms: u64,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
    pub keyframes: Vec<Keyframe>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SvgItem {
    pub id: String,
    pub document: SvgDocument,
    pub start_ms: u64,
    pub duration_ms: u64,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
    pub keyframes: Vec<Keyframe>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GridItem {
    pub id: String,
    pub grid: GridDescriptor,
    pub start_ms: u64,
    pub duration_ms: u64,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
    pub keyframes: Vec<Keyframe>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepeaterItem {
    pub id: String,
    pub repeater: RepeaterDescriptor,
    pub start_ms: u64,
    pub duration_ms: u64,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptionWord {
    pub word: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub confidence: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptionSource {
    pub asset_id: String,
    pub provider_id: String,
    pub model_id: String,
    pub model_version: Option<String>,
    pub language: String,
    pub generated_at_ms: u64,
    pub original_text: String,
    pub confidence: Option<f64>,
    pub words: Vec<CaptionWord>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptionStyle {
    pub font_size: u32,
    pub color: String,
    pub background_color: String,
    pub bottom_margin_px: u32,
}

impl Default for CaptionStyle {
    fn default() -> Self {
        Self {
            font_size: 48,
            color: "#ffffff".into(),
            background_color: "#000000".into(),
            bottom_margin_px: 64,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptionItem {
    pub id: String,
    pub text: String,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub style: CaptionStyle,
    pub source: CaptionSource,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionType {
    Fade,
    Crossfade,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransitionItem {
    pub id: String,
    pub transition_type: TransitionType,
    pub from_item_id: String,
    pub to_item_id: Option<String>,
    pub start_ms: u64,
    pub duration_ms: u64,
    #[serde(flatten)]
    pub visual_properties: VisualProperties,
}

macro_rules! impl_visual_properties_access {
    ($($item:ty),+ $(,)?) => {
        $(
            impl std::ops::Deref for $item {
                type Target = VisualProperties;

                fn deref(&self) -> &Self::Target {
                    &self.visual_properties
                }
            }

            impl std::ops::DerefMut for $item {
                fn deref_mut(&mut self) -> &mut Self::Target {
                    &mut self.visual_properties
                }
            }
        )+
    };
}

impl_visual_properties_access!(
    MediaItem,
    TextItem,
    SolidColorItem,
    RectangleItem,
    ShapeItem,
    SvgItem,
    GridItem,
    CaptionItem,
    TransitionItem,
);

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Transform {
    pub position_x: f64,
    pub position_y: f64,
    pub scale: f64,
    pub opacity: f64,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position_x: 0.0,
            position_y: 0.0,
            scale: 1.0,
            opacity: 1.0,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AudioSettings {
    pub volume: f64,
    pub muted: bool,
    pub fade_in_ms: u64,
    pub fade_out_ms: u64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioTrackRole {
    #[default]
    Unassigned,
    Voiceover,
    Music,
    SoundEffects,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DuckingSettings {
    pub enabled: bool,
    pub gain: f64,
    pub attack_ms: u64,
    pub release_ms: u64,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            volume: 1.0,
            muted: false,
            fade_in_ms: 0,
            fade_out_ms: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyframeProperty {
    Position,
    Scale,
    Opacity,
    Volume,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Hold,
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Keyframe {
    pub property: KeyframeProperty,
    pub time_ms: u64,
    pub value: KeyframeValue,
    pub easing: Easing,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum KeyframeValue {
    Position { x: f64, y: f64 },
    Scalar { value: f64 },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TimeRange {
    pub start_ms: u64,
    pub end_ms: u64,
}

impl TimeRange {
    pub fn validate(&self) -> bool {
        self.start_ms < self.end_ms
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectState {
    pub project: Project,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(
    tag = "operation",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum EditOperation {
    TimelineAddAudioEvent {
        scope: String,
        track_id: String,
        event: String,
        at: TimeExpression,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "deserialize_present"
        )]
        duration_ms: Option<u64>,
        #[serde(default)]
        gain_db: f64,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "deserialize_present"
        )]
        variant_seed: Option<u64>,
    },
    SoundEventRegister {
        event: String,
        variant_asset_ids: Vec<String>,
        default_gain_db: f64,
        bus_id: String,
        variant_seed: u64,
    },
    AudioBusSetRoute {
        bus_id: String,
        output_bus_id: String,
    },
    AudioBusSetDsp {
        bus_id: String,
        dsp: AudioBusDsp,
    },
    AudioBusSetDucking {
        bus_id: String,
        ducking: AudioBusDucking,
    },
    AudioMasterSetNormalization {
        normalization: MasterNormalization,
    },
    AudioTrackRoute {
        scope: String,
        track_id: String,
        bus_id: Option<String>,
    },
    SpeechMarkersGenerate {
        scope: String,
        asset_id: String,
        start_ms: u64,
        marker_policy: SpeechMarkerPolicy,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "speech_alignment::deserialize_present_alignment"
        )]
        alignment: Option<SpeechAlignment>,
    },
    MarkerCreate {
        scope: String,
        name: String,
        time_ms: u64,
        kind: MarkerKind,
    },
    MarkerUpdate {
        scope: String,
        marker_id: String,
        name: String,
        time_ms: u64,
        kind: MarkerKind,
    },
    MarkerDelete {
        scope: String,
        marker_id: String,
    },
    SetItemStartTime {
        scope: String,
        item_id: String,
        time: TimeExpression,
    },
    AddComponentInstance {
        track_id: String,
        component_id: String,
        start_ms: u64,
        trim_start_ms: u64,
        duration_ms: u64,
        time_scale: f64,
        #[serde(default, skip_serializing_if = "is_zero_u64")]
        stagger_ms: u64,
        #[serde(default)]
        slot_values: std::collections::BTreeMap<String, SlotValue>,
        #[serde(default)]
        transform: Transform,
        transform2d: Option<Transform2D>,
        #[serde(default)]
        hidden: bool,
        #[serde(default)]
        z_index: i32,
        parent: Option<ParentReference>,
    },
    ComponentInstanceDuplicate {
        item_id: String,
        offset_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot_values: Option<std::collections::BTreeMap<String, SlotValue>>,
    },
    ComponentInstanceUpdate {
        item_id: String,
        component_id: String,
        start_ms: u64,
        trim_start_ms: u64,
        duration_ms: u64,
        time_scale: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stagger_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot_values: Option<std::collections::BTreeMap<String, SlotValue>>,
    },
    ComponentCreate {
        name: String,
        width: u32,
        height: u32,
        duration_ms: u64,
        tracks: Vec<Track>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slots: Option<Vec<TemplateSlot>>,
    },
    ComponentUpdate {
        component_id: String,
        name: String,
        width: u32,
        height: u32,
        duration_ms: u64,
        tracks: Vec<Track>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slots: Option<Vec<TemplateSlot>>,
    },
    ComponentDefineSlots {
        component_id: String,
        slots: Vec<TemplateSlot>,
    },
    ComponentDelete {
        component_id: String,
    },

    GroupUngroup {
        group_id: String,
    },
    AddGroup {
        track_id: String,
        start_ms: u64,
        duration_ms: u64,
        #[serde(default, skip_serializing_if = "is_zero_u64")]
        stagger_ms: u64,
        transform2d: Option<Transform2D>,
        parent: Option<ParentReference>,
    },
    ItemSetParent {
        item_id: String,
        parent: Option<ParentReference>,
    },
    ItemSetZIndex {
        item_id: String,
        z_index: i32,
    },
    ItemReorder {
        item_id: String,
        index: usize,
    },
    TrackReorder {
        track_id: String,
        index: usize,
    },
    AddMedia {
        track_id: String,
        asset_id: String,
        start_ms: u64,
        duration_ms: u64,
        source_in_ms: u64,
    },
    AddText {
        track_id: String,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        text: Option<String>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        document: Option<RichTextDocument>,
        start_ms: u64,
        duration_ms: u64,
        font_size: u32,
        color: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        font_family: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        font_path: Option<String>,
        #[serde(default)]
        style: TextStyle,
        transform: Transform,
    },
    AddSolidColor {
        track_id: String,
        color: String,
        start_ms: u64,
        duration_ms: u64,
        transform: Transform,
    },
    AddGrid {
        track_id: String,
        start_ms: u64,
        duration_ms: u64,
        grid: GridDescriptor,
        #[serde(default)]
        transform2d: Option<Transform2D>,
        #[serde(default)]
        parent: Option<ParentReference>,
    },
    AddRepeater {
        track_id: String,
        start_ms: u64,
        duration_ms: u64,
        repeater: RepeaterDescriptor,
    },
    AddSvg {
        track_id: String,
        start_ms: u64,
        duration_ms: u64,
        svg: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transform2d: Option<Transform2D>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<ParentReference>,
    },
    AddShape {
        track_id: String,
        start_ms: u64,
        duration_ms: u64,
        geometry: ShapeGeometry,
        #[serde(deserialize_with = "shape::required_nullable")]
        fill: Option<crate::Paint>,
        #[serde(deserialize_with = "shape::required_nullable")]
        stroke: Option<crate::Stroke>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transform2d: Option<Transform2D>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<ParentReference>,
    },
    AddRectangle {
        track_id: String,
        color: String,
        width: u32,
        height: u32,
        start_ms: u64,
        duration_ms: u64,
        transform: Transform,
    },
    UpdateItem {
        item_id: String,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        crop: Option<Box<MediaCrop>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        clip: Option<Option<CompositionClip>>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        effects: Option<Vec<VisualEffect>>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        masks: Option<Vec<Mask>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        matte: Option<Option<MatteReference>>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        matte_only: Option<bool>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        blend_mode: Option<BlendMode>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        motion_blur: Option<MotionBlur>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        geometry: Option<Box<ShapeGeometry>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grid: Option<Box<GridDescriptor>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repeater: Option<Box<RepeaterDescriptor>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stagger_ms: Option<u64>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        fill: Option<Option<Box<crate::Paint>>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        stroke: Option<Option<Box<crate::Stroke>>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        transform: Option<Transform>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        transform2d: Option<Option<Transform2D>>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        text: Option<String>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        document: Option<RichTextDocument>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        font_size: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        font_family: Option<Option<String>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        font_path: Option<Option<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        style: Option<Box<TextStyle>>,
    },
    MoveItem {
        item_id: String,
        track_id: String,
        start_ms: u64,
    },
    TrimItem {
        item_id: String,
        start_ms: u64,
        duration_ms: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        source_in_ms: Option<u64>,
    },
    DeleteItem {
        item_id: String,
    },
    SetKeyframes {
        item_id: String,
        keyframes: Vec<Keyframe>,
    },
    ApplyAnimationPreset {
        item_id: String,
        preset_id: String,
        preset_version: u32,
        parameters: AnimationPresetParameters,
        #[serde(default)]
        collision_policy: AnimationPresetCollisionPolicy,
    },
    SetAnimationChannels {
        item_id: String,
        animation_channels: Vec<AnimationChannel>,
    },
    AddTransition {
        track_id: String,
        transition_type: TransitionType,
        from_item_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        to_item_id: Option<String>,
        start_ms: u64,
        duration_ms: u64,
    },
    SetAudio {
        item_id: String,
        audio: AudioSettings,
    },
    SplitItem {
        item_id: String,
        split_ms: u64,
    },
    DuplicateItems {
        item_ids: Vec<String>,
        offset_ms: u64,
    },
    CreateTrack {
        name: String,
        track_type: TrackType,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(default)]
        audio_role: AudioTrackRole,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ducking: Option<DuckingSettings>,
    },
    UpdateTrack {
        track_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        locked: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        hidden: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        muted: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        audio_role: Option<AudioTrackRole>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        ducking: Option<Option<DuckingSettings>>,
    },
    DeleteTrack {
        track_id: String,
    },
    SetItemVisibility {
        item_id: String,
        hidden: bool,
    },
}

#[derive(Deserialize)]
#[serde(
    remote = "EditOperation",
    tag = "operation",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum EditOperationDef {
    TimelineAddAudioEvent {
        scope: String,
        track_id: String,
        event: String,
        at: TimeExpression,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "deserialize_present"
        )]
        duration_ms: Option<u64>,
        #[serde(default)]
        gain_db: f64,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "deserialize_present"
        )]
        variant_seed: Option<u64>,
    },
    SoundEventRegister {
        event: String,
        variant_asset_ids: Vec<String>,
        default_gain_db: f64,
        bus_id: String,
        variant_seed: u64,
    },
    AudioBusSetRoute {
        bus_id: String,
        output_bus_id: String,
    },
    AudioBusSetDsp {
        bus_id: String,
        dsp: AudioBusDsp,
    },
    AudioBusSetDucking {
        bus_id: String,
        ducking: AudioBusDucking,
    },
    AudioMasterSetNormalization {
        normalization: MasterNormalization,
    },
    AudioTrackRoute {
        scope: String,
        track_id: String,
        #[serde(deserialize_with = "audio_buses::deserialize_nullable_bus_id")]
        bus_id: Option<String>,
    },
    SpeechMarkersGenerate {
        scope: String,
        asset_id: String,
        start_ms: u64,
        marker_policy: SpeechMarkerPolicy,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "speech_alignment::deserialize_present_alignment"
        )]
        alignment: Option<SpeechAlignment>,
    },
    MarkerCreate {
        scope: String,
        name: String,
        time_ms: u64,
        kind: MarkerKind,
    },
    MarkerUpdate {
        scope: String,
        marker_id: String,
        name: String,
        time_ms: u64,
        kind: MarkerKind,
    },
    MarkerDelete {
        scope: String,
        marker_id: String,
    },
    SetItemStartTime {
        scope: String,
        item_id: String,
        time: TimeExpression,
    },
    AddComponentInstance {
        track_id: String,
        component_id: String,
        start_ms: u64,
        trim_start_ms: u64,
        duration_ms: u64,
        time_scale: f64,
        #[serde(default, skip_serializing_if = "is_zero_u64")]
        stagger_ms: u64,
        #[serde(default)]
        slot_values: std::collections::BTreeMap<String, SlotValue>,
        #[serde(default)]
        transform: Transform,
        transform2d: Option<Transform2D>,
        #[serde(default)]
        hidden: bool,
        #[serde(default)]
        z_index: i32,
        parent: Option<ParentReference>,
    },
    ComponentInstanceDuplicate {
        item_id: String,
        offset_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot_values: Option<std::collections::BTreeMap<String, SlotValue>>,
    },
    ComponentInstanceUpdate {
        item_id: String,
        component_id: String,
        start_ms: u64,
        trim_start_ms: u64,
        duration_ms: u64,
        time_scale: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stagger_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot_values: Option<std::collections::BTreeMap<String, SlotValue>>,
    },
    ComponentCreate {
        name: String,
        width: u32,
        height: u32,
        duration_ms: u64,
        tracks: Vec<Track>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slots: Option<Vec<TemplateSlot>>,
    },
    ComponentUpdate {
        component_id: String,
        name: String,
        width: u32,
        height: u32,
        duration_ms: u64,
        tracks: Vec<Track>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slots: Option<Vec<TemplateSlot>>,
    },
    ComponentDefineSlots {
        component_id: String,
        slots: Vec<TemplateSlot>,
    },
    ComponentDelete {
        component_id: String,
    },

    GroupUngroup {
        group_id: String,
    },
    AddGroup {
        track_id: String,
        start_ms: u64,
        duration_ms: u64,
        #[serde(default, skip_serializing_if = "is_zero_u64")]
        stagger_ms: u64,
        transform2d: Option<Transform2D>,
        parent: Option<ParentReference>,
    },
    ItemSetParent {
        item_id: String,
        parent: Option<ParentReference>,
    },
    ItemSetZIndex {
        item_id: String,
        z_index: i32,
    },
    ItemReorder {
        item_id: String,
        index: usize,
    },
    TrackReorder {
        track_id: String,
        index: usize,
    },
    AddMedia {
        track_id: String,
        asset_id: String,
        start_ms: u64,
        duration_ms: u64,
        source_in_ms: u64,
    },
    AddText {
        track_id: String,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        text: Option<String>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        document: Option<RichTextDocument>,
        start_ms: u64,
        duration_ms: u64,
        font_size: u32,
        color: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        font_family: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        font_path: Option<String>,
        #[serde(default)]
        style: TextStyle,
        transform: Transform,
    },
    AddSolidColor {
        track_id: String,
        color: String,
        start_ms: u64,
        duration_ms: u64,
        transform: Transform,
    },
    AddGrid {
        track_id: String,
        start_ms: u64,
        duration_ms: u64,
        grid: GridDescriptor,
        #[serde(default)]
        transform2d: Option<Transform2D>,
        #[serde(default)]
        parent: Option<ParentReference>,
    },
    AddRepeater {
        track_id: String,
        start_ms: u64,
        duration_ms: u64,
        repeater: RepeaterDescriptor,
    },
    AddSvg {
        track_id: String,
        start_ms: u64,
        duration_ms: u64,
        svg: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transform2d: Option<Transform2D>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<ParentReference>,
    },
    AddShape {
        track_id: String,
        start_ms: u64,
        duration_ms: u64,
        geometry: ShapeGeometry,
        #[serde(deserialize_with = "shape::required_nullable")]
        fill: Option<crate::Paint>,
        #[serde(deserialize_with = "shape::required_nullable")]
        stroke: Option<crate::Stroke>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transform2d: Option<Transform2D>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<ParentReference>,
    },
    AddRectangle {
        track_id: String,
        color: String,
        width: u32,
        height: u32,
        start_ms: u64,
        duration_ms: u64,
        transform: Transform,
    },
    UpdateItem {
        item_id: String,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        crop: Option<Box<MediaCrop>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        clip: Option<Option<CompositionClip>>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        effects: Option<Vec<VisualEffect>>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        masks: Option<Vec<Mask>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        matte: Option<Option<MatteReference>>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        matte_only: Option<bool>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        blend_mode: Option<BlendMode>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        motion_blur: Option<MotionBlur>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        geometry: Option<Box<ShapeGeometry>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grid: Option<Box<GridDescriptor>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repeater: Option<Box<RepeaterDescriptor>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stagger_ms: Option<u64>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        fill: Option<Option<Box<crate::Paint>>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        stroke: Option<Option<Box<crate::Stroke>>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        transform: Option<Transform>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        transform2d: Option<Option<Transform2D>>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        text: Option<String>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        document: Option<RichTextDocument>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(
            default,
            deserialize_with = "deserialize_present",
            skip_serializing_if = "Option::is_none"
        )]
        font_size: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        font_family: Option<Option<String>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        font_path: Option<Option<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        style: Option<Box<TextStyle>>,
    },
    MoveItem {
        item_id: String,
        track_id: String,
        start_ms: u64,
    },
    TrimItem {
        item_id: String,
        start_ms: u64,
        duration_ms: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        source_in_ms: Option<u64>,
    },
    DeleteItem {
        item_id: String,
    },
    SetKeyframes {
        item_id: String,
        keyframes: Vec<Keyframe>,
    },
    ApplyAnimationPreset {
        item_id: String,
        preset_id: String,
        preset_version: u32,
        parameters: AnimationPresetParameters,
        #[serde(default)]
        collision_policy: AnimationPresetCollisionPolicy,
    },
    SetAnimationChannels {
        item_id: String,
        animation_channels: Vec<AnimationChannel>,
    },
    AddTransition {
        track_id: String,
        transition_type: TransitionType,
        from_item_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        to_item_id: Option<String>,
        start_ms: u64,
        duration_ms: u64,
    },
    SetAudio {
        item_id: String,
        audio: AudioSettings,
    },
    SplitItem {
        item_id: String,
        split_ms: u64,
    },
    DuplicateItems {
        item_ids: Vec<String>,
        offset_ms: u64,
    },
    CreateTrack {
        name: String,
        track_type: TrackType,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(default)]
        audio_role: AudioTrackRole,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ducking: Option<DuckingSettings>,
    },
    UpdateTrack {
        track_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        locked: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        hidden: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        muted: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        audio_role: Option<AudioTrackRole>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        ducking: Option<Option<DuckingSettings>>,
    },
    DeleteTrack {
        track_id: String,
    },
    SetItemVisibility {
        item_id: String,
        hidden: bool,
    },
}

impl<'de> Deserialize<'de> for EditOperation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut value = BufferedValue::deserialize(deserializer)?;
        if matches!(
            value["operation"].as_str(),
            Some("component_create" | "component_update")
        ) {
            // A schema-24 component snapshot carries an empty marker collection.
            // Accept that unchanged default when callers derive an update from
            // the snapshot; replacement retains the component's actual markers.
            if value["operation"] == "component_update"
                && value
                    .get("markers")
                    .is_some_and(|markers| markers == &serde_json::json!([]))
            {
                value
                    .as_object_mut()
                    .expect("edit object")
                    .remove("markers");
            }
            for item in value
                .get_mut("tracks")
                .and_then(serde_json::Value::as_array_mut)
                .into_iter()
                .flatten()
                .flat_map(|track| {
                    track
                        .get_mut("items")
                        .and_then(serde_json::Value::as_array_mut)
                        .into_iter()
                        .flatten()
                })
            {
                if item["type"] == "text"
                    && item.get("document").is_none()
                    && let Some(text) = item.get("text").and_then(serde_json::Value::as_str)
                {
                    item["document"] = serde_json::json!({"runs":[{"text":text.to_owned()}]});
                }
            }
        }
        if value["operation"] == "item_set_parent" && value.get("parent").is_none() {
            return Err(serde::de::Error::custom(
                "parent is required; use null to detach",
            ));
        }
        if value.get("slots").is_some_and(serde_json::Value::is_null) {
            return Err(serde::de::Error::custom("slots cannot be null"));
        }
        if value
            .get("slotValues")
            .is_some_and(serde_json::Value::is_null)
        {
            return Err(serde::de::Error::custom("slotValues cannot be null"));
        }
        if value.get("grid").is_some_and(serde_json::Value::is_null) {
            return Err(serde::de::Error::custom("grid cannot be null"));
        }
        if value
            .get("repeater")
            .is_some_and(serde_json::Value::is_null)
        {
            return Err(serde::de::Error::custom("repeater cannot be null"));
        }
        let allowed: Option<&[&str]> = match value["operation"].as_str() {
            Some("timeline_add_audio_event") => Some(&[
                "operation",
                "scope",
                "trackId",
                "event",
                "at",
                "durationMs",
                "gainDb",
                "variantSeed",
            ]),
            Some("sound_event_register") => Some(&[
                "operation",
                "event",
                "variantAssetIds",
                "defaultGainDb",
                "busId",
                "variantSeed",
            ]),
            Some("audio_bus_set_route") => Some(&["operation", "busId", "outputBusId"]),
            Some("audio_track_route") => Some(&["operation", "scope", "trackId", "busId"]),
            Some("add_component_instance") => Some(&[
                "operation",
                "trackId",
                "componentId",
                "startMs",
                "trimStartMs",
                "durationMs",
                "timeScale",
                "staggerMs",
                "slotValues",
                "transform",
                "transform2d",
                "hidden",
                "zIndex",
                "parent",
            ]),
            Some("component_instance_duplicate") => {
                Some(&["operation", "itemId", "offsetMs", "slotValues"])
            }
            Some("component_instance_update") => Some(&[
                "operation",
                "itemId",
                "componentId",
                "startMs",
                "trimStartMs",
                "durationMs",
                "timeScale",
                "staggerMs",
                "slotValues",
            ]),
            Some("component_create") => Some(&[
                "operation",
                "name",
                "width",
                "height",
                "durationMs",
                "tracks",
                "slots",
            ]),
            Some("component_update") => Some(&[
                "operation",
                "componentId",
                "name",
                "width",
                "height",
                "durationMs",
                "tracks",
                "slots",
            ]),
            Some("component_define_slots") => Some(&["operation", "componentId", "slots"]),
            Some("component_delete") => Some(&["operation", "componentId"]),
            Some("group_ungroup") => Some(&["operation", "groupId"]),
            Some("add_grid") => Some(&[
                "operation",
                "trackId",
                "startMs",
                "durationMs",
                "grid",
                "transform2d",
                "parent",
            ]),
            Some("add_repeater") => {
                Some(&["operation", "trackId", "startMs", "durationMs", "repeater"])
            }
            Some("add_svg") => Some(&[
                "operation",
                "trackId",
                "startMs",
                "durationMs",
                "svg",
                "transform2d",
                "parent",
            ]),
            Some("add_shape") => Some(&[
                "operation",
                "trackId",
                "startMs",
                "durationMs",
                "geometry",
                "fill",
                "stroke",
                "transform2d",
                "parent",
            ]),
            Some("add_group") => Some(&[
                "staggerMs",
                "operation",
                "trackId",
                "startMs",
                "durationMs",
                "transform2d",
                "parent",
            ]),
            Some("apply_animation_preset") => Some(&[
                "operation",
                "itemId",
                "presetId",
                "presetVersion",
                "parameters",
                "collisionPolicy",
            ]),
            Some("item_set_parent") => Some(&["operation", "itemId", "parent"]),
            Some("item_set_z_index") => Some(&["operation", "itemId", "zIndex"]),
            Some("item_reorder") => Some(&["operation", "itemId", "index"]),
            Some("track_reorder") => Some(&["operation", "trackId", "index"]),
            Some("audio_master_set_normalization") => Some(&["operation", "normalization"]),
            Some("speech_markers_generate") => Some(&[
                "operation",
                "scope",
                "assetId",
                "startMs",
                "markerPolicy",
                "alignment",
            ]),
            _ => None,
        };
        if let Some(allowed) = allowed
            && value
                .as_object()
                .is_some_and(|fields| fields.keys().any(|key| !allowed.contains(&key.as_str())))
        {
            return Err(serde::de::Error::custom("unknown stacking operation field"));
        }
        value
            .deserialize_with(EditOperationDef::deserialize)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchEditOperation {
    #[serde(flatten)]
    pub edit: EditOperation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_alias: Option<String>,
}

impl<'de> Deserialize<'de> for BatchEditOperation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct BatchFields {
            #[serde(flatten)]
            edit: EditOperation,
            #[serde(default, deserialize_with = "deserialize_double_option")]
            result_alias: Option<Option<String>>,
        }

        let fields = BatchFields::deserialize(deserializer)?;
        if matches!(
            fields.edit,
            EditOperation::GroupUngroup { .. }
                | EditOperation::AudioMasterSetNormalization { .. }
                | EditOperation::ComponentInstanceUpdate { .. }
                | EditOperation::ComponentUpdate { .. }
                | EditOperation::ComponentDefineSlots { .. }
                | EditOperation::ComponentDelete { .. }
        ) && fields.result_alias.is_some()
        {
            return Err(serde::de::Error::custom(
                "operation does not accept resultAlias",
            ));
        }
        Ok(Self {
            edit: fields.edit,
            result_alias: fields.result_alias.flatten(),
        })
    }
}

impl From<EditOperation> for BatchEditOperation {
    fn from(edit: EditOperation) -> Self {
        Self {
            edit,
            result_alias: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[derive(Default)]
pub struct History {
    pub undo: Vec<Project>,
    pub redo: Vec<Project>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nullable_edit_fields_distinguish_missing_clear_and_set() {
        let clear_item: EditOperation = serde_json::from_value(serde_json::json!({
            "operation": "update_item",
            "itemId": "text",
            "fontFamily": null,
            "fontPath": null
        }))
        .unwrap();
        let EditOperation::UpdateItem {
            font_family,
            font_path,
            ..
        } = &clear_item
        else {
            panic!("expected update_item")
        };
        assert_eq!(font_family, &Some(None));
        assert_eq!(font_path, &Some(None));
        let serialized = serde_json::to_value(clear_item).unwrap();
        assert!(serialized["fontFamily"].is_null());
        assert!(serialized["fontPath"].is_null());

        let omitted_item: EditOperation = serde_json::from_value(serde_json::json!({
            "operation": "update_item",
            "itemId": "text"
        }))
        .unwrap();
        let EditOperation::UpdateItem {
            font_family,
            font_path,
            ..
        } = omitted_item
        else {
            panic!("expected update_item")
        };
        assert_eq!(font_family, None);
        assert_eq!(font_path, None);

        let clear_track: EditOperation = serde_json::from_value(serde_json::json!({
            "operation": "update_track",
            "trackId": "music",
            "ducking": null
        }))
        .unwrap();
        let EditOperation::UpdateTrack { ducking, .. } = clear_track else {
            panic!("expected update_track")
        };
        assert_eq!(ducking, Some(None));
    }

    #[test]
    fn speech_generation_uses_provider_neutral_json() {
        let origin = GeneratedAssetOrigin::SpeechSynthesis(SpeechGeneration {
            alignment: None,
            request: SpeechSynthesisRequest {
                narration_profile: None,
                text: "Hello".into(),
                language: "en-US".into(),
                voice_id: SpeechVoiceId("voice-1".into()),
                speed: 1.25,
                text_options: SpeechTextOptions::default(),
            },
            provider_id: "provider-1".into(),
            model_id: "model-1".into(),
            model_version: Some("2026-08".into()),
            sample_rate_hz: 24_000,
            generated_at_ms: 1_777_000_000_000,
        });

        let value = serde_json::to_value(&origin).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "type": "speech_synthesis",
                "generation": {
                    "request": {
                        "text": "Hello",
                        "language": "en-US",
                        "voiceId": "voice-1",
                        "speed": 1.25,
                        "textOptions": {
                            "normalization": "basic",
                            "pronunciations": [],
                            "chunking": "sentence",
                            "sentencePauseMs": 120
                        }
                    },
                    "providerId": "provider-1",
                    "modelId": "model-1",
                    "modelVersion": "2026-08",
                    "sampleRateHz": 24_000,
                    "generatedAtMs": 1_777_000_000_000_u64
                }
            })
        );
        assert_eq!(
            serde_json::from_value::<GeneratedAssetOrigin>(value.clone()).unwrap(),
            origin
        );
        let mut legacy = value;
        legacy["generation"]["request"]
            .as_object_mut()
            .unwrap()
            .remove("textOptions");
        let GeneratedAssetOrigin::SpeechSynthesis(legacy) =
            serde_json::from_value::<GeneratedAssetOrigin>(legacy).unwrap();
        assert_eq!(legacy.request.text_options, SpeechTextOptions::default());

        let project = Project {
            narration_manifests: Vec::new(),
            master_normalization: None,
            sound_definitions: Vec::new(),
            audio_buses: crate::default_audio_buses(),
            markers: Vec::new(),
            fonts: Default::default(),
            components: vec![],
            schema_version: PROJECT_SCHEMA_VERSION,
            id: "project-1".into(),
            revision: 0,
            name: "Speech".into(),
            created_at_ms: 1,
            updated_at_ms: 1,
            settings: ProjectSettings::default(),
            assets: vec![Asset {
                artwork_derivation: None,
                id: "asset-1".into(),
                media_type: MediaType::Audio,
                file_name: "speech.wav".into(),
                project_relative_path: "assets/speech.wav".into(),
                duration_ms: Some(1_000),
                has_audio: true,
                origin: Some(origin.clone()),
                content_hash: None,
                size_bytes: None,
                probe: None,
            }],
            tracks: vec![],
        };
        let restored: Project =
            serde_json::from_value(serde_json::to_value(project).unwrap()).unwrap();
        let restored_origin = restored.assets[0].origin.as_ref().unwrap();
        assert_eq!(restored.schema_version, PROJECT_SCHEMA_VERSION);
        assert_eq!(restored_origin, &origin);
    }

    #[test]
    fn speech_generation_validation_is_provider_neutral() {
        let valid = SpeechGeneration {
            alignment: None,
            request: SpeechSynthesisRequest {
                narration_profile: None,
                text: "Hello".into(),
                language: "en-US".into(),
                voice_id: SpeechVoiceId("provider-voice".into()),
                speed: 1.0,
                text_options: SpeechTextOptions::default(),
            },
            provider_id: "provider".into(),
            model_id: "model".into(),
            model_version: None,
            sample_rate_hz: 24_000,
            generated_at_ms: 1,
        };
        assert!(valid.validate().is_ok());

        let mut invalid = valid.clone();
        invalid.request.text = "   ".into();
        assert_eq!(
            invalid.validate().unwrap_err().code,
            ErrorCode::ValidationFailed
        );
        invalid = valid.clone();
        invalid.request.speed = f64::NAN;
        assert_eq!(
            invalid.validate().unwrap_err().code,
            ErrorCode::ValidationFailed
        );
        invalid = valid;
        invalid.sample_rate_hz = 0;
        assert_eq!(
            invalid.validate().unwrap_err().code,
            ErrorCode::ValidationFailed
        );
    }

    #[test]
    fn shared_speech_contract_matches_persisted_origin() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/speech-provider-v1.json");
        let contract: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let origin: GeneratedAssetOrigin =
            serde_json::from_value(contract["origin"].clone()).unwrap();
        let GeneratedAssetOrigin::SpeechSynthesis(generation) = origin;
        assert_eq!(generation.provider_id, contract["status"]["providerId"]);
        assert_eq!(generation.model_id, contract["synthesis"]["modelId"]);
        assert_eq!(
            generation.sample_rate_hz,
            contract["synthesis"]["sampleRateHz"].as_u64().unwrap() as u32
        );
        assert_eq!(
            generation.request.voice_id.0,
            contract["synthesis"]["voiceId"]
        );
        generation.validate().unwrap();
    }

    #[test]
    fn half_open_overlap_excludes_touching_items() {
        let item = TimelineItem::Text(TextItem {
            font_binding: None,
            id: "text".into(),
            document: crate::RichTextDocument::plain("hello".into()),
            text: "hello".into(),
            start_ms: 1_000,
            duration_ms: 1_000,
            font_size: 48,
            color: "#ffffff".into(),
            font_family: None,
            font_path: None,
            style: TextStyle::default(),
            visual_properties: crate::VisualProperties::default(),
            keyframes: vec![],
        });
        assert!(item.overlaps(0, 1_001));
        assert!(!item.overlaps(0, 1_000));
        assert!(!item.overlaps(2_000, 3_000));
    }

    #[test]
    fn every_timeline_item_serializes_flattened_common_visual_properties() {
        let common = serde_json::json!({
            "transform": {
                "positionX": 12.0,
                "positionY": 34.0,
                "scale": 1.5,
                "opacity": 0.75
            },
            "hidden": true
        });
        let cases = [
            serde_json::json!({
                "type": "media", "id": "media", "assetId": "asset", "startMs": 0,
                "durationMs": 100, "sourceInMs": 0, "audio": {
                    "volume": 1.0, "muted": false, "fadeInMs": 0, "fadeOutMs": 0
                }, "keyframes": [], "transform": common["transform"], "hidden": true
            }),
            serde_json::json!({
                "type": "text", "id": "text", "text": "Text","document":{"runs":[{"text":"Text"}]}, "startMs": 0,
                "durationMs": 100, "fontSize": 24, "color": "#ffffff",
                "fontFamily": null, "fontPath": null, "style": TextStyle::default(),
                "keyframes": [], "transform": common["transform"], "hidden": true
            }),
            serde_json::json!({
                "type": "solid_color", "id": "solid", "color": "#000000",
                "startMs": 0, "durationMs": 100, "keyframes": [],
                "transform": common["transform"], "hidden": true
            }),
            serde_json::json!({
                "type": "rectangle", "id": "rectangle", "color": "#000000",
                "width": 10, "height": 20, "startMs": 0, "durationMs": 100,
                "keyframes": [], "transform": common["transform"], "hidden": true
            }),
            serde_json::json!({
                "type": "caption", "id": "caption", "text": "Caption", "startMs": 0,
                "durationMs": 100, "style": CaptionStyle::default(), "source": {
                    "assetId": "asset", "providerId": "provider", "modelId": "model",
                    "modelVersion": null, "language": "en", "generatedAtMs": 1,
                    "originalText": "Caption", "confidence": null, "words": []
                }, "transform": common["transform"], "hidden": true
            }),
            serde_json::json!({
                "type": "transition", "id": "transition", "transitionType": "fade",
                "fromItemId": "media", "toItemId": null, "startMs": 0,
                "durationMs": 100, "transform": common["transform"], "hidden": true
            }),
        ];

        for value in cases {
            let item: TimelineItem = serde_json::from_value(value).unwrap();
            assert_eq!(item.visual_properties().transform.position_x, 12.0);
            assert!(item.hidden());
            let serialized = serde_json::to_value(item).unwrap();
            assert_eq!(serialized["transform"], common["transform"]);
            assert_eq!(serialized["hidden"], common["hidden"]);
            assert!(serialized.get("visualProperties").is_none());
        }
    }

    #[test]
    fn legacy_caption_and_transition_default_common_visual_properties() {
        let caption: TimelineItem = serde_json::from_value(serde_json::json!({
            "type": "caption", "id": "caption", "text": "Caption", "startMs": 0,
            "durationMs": 100, "style": CaptionStyle::default(), "source": {
                "assetId": "asset", "providerId": "provider", "modelId": "model",
                "modelVersion": null, "language": "en", "generatedAtMs": 1,
                "originalText": "Caption", "confidence": null, "words": []
            }
        }))
        .unwrap();
        let transition: TimelineItem = serde_json::from_value(serde_json::json!({
            "type": "transition", "id": "transition", "transitionType": "fade",
            "fromItemId": "media", "toItemId": null, "startMs": 0, "durationMs": 100
        }))
        .unwrap();

        assert_eq!(caption.visual_properties(), &VisualProperties::default());
        assert_eq!(transition.visual_properties(), &VisualProperties::default());
        for item in [caption, transition] {
            let serialized = serde_json::to_value(item).unwrap();
            assert_eq!(serialized["transform"]["scale"], 1.0);
            assert_eq!(serialized["hidden"], false);
        }
    }
}

/// Static affine transform. Legacy Transform remains a separate compatibility value.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Transform2D {
    pub position: TransformPosition,
    pub anchor: TransformAnchor,
    pub scale_x: f64,
    pub scale_y: f64,
    pub rotation_deg: f64,
    pub skew_x_deg: f64,
    pub skew_y_deg: f64,
    pub opacity: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransformPosition {
    pub x: f64,
    pub y: f64,
    pub unit: PositionUnit,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransformAnchor {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionUnit {
    Pixels,
    Normalized,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            position: TransformPosition {
                x: 0.0,
                y: 0.0,
                unit: PositionUnit::Pixels,
            },
            anchor: TransformAnchor { x: 0.0, y: 0.0 },
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_deg: 0.0,
            skew_x_deg: 0.0,
            skew_y_deg: 0.0,
            opacity: 1.0,
        }
    }
}

impl Transform2D {
    pub fn validate(&self) -> Result<(), CoreError> {
        let position_limit = match self.position.unit {
            PositionUnit::Pixels => 1_000_000.0,
            PositionUnit::Normalized => 100.0,
        };
        let bounded = |v: f64, lo: f64, hi: f64| v.is_finite() && (lo..=hi).contains(&v);
        if !bounded(self.position.x, -position_limit, position_limit)
            || !bounded(self.position.y, -position_limit, position_limit)
            || !bounded(self.anchor.x, 0.0, 1.0)
            || !bounded(self.anchor.y, 0.0, 1.0)
            || !bounded(self.scale_x, 0.0, 100.0)
            || self.scale_x == 0.0
            || !bounded(self.scale_y, 0.0, 100.0)
            || self.scale_y == 0.0
            || !bounded(self.rotation_deg, -36_000.0, 36_000.0)
            || !bounded(self.skew_x_deg, -80.0, 80.0)
            || !bounded(self.skew_y_deg, -80.0, 80.0)
            || !bounded(self.opacity, 0.0, 1.0)
        {
            return Err(CoreError::new(
                ErrorCode::InvalidArgument,
                "Transform2D exceeds its finite numeric bounds",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod historical_draft_guard_tests {
    use super::*;
    use serde_json::{Value, json};

    fn operation(value: Value) -> EditOperation {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn typed_historical_draft_fields_preserve_direct_and_preset_owner_checks() {
        for field in ["crop", "effects", "motionBlur"] {
            let mut value = json!({"operation":"update_item","itemId":"target"});
            value[field] = match field {
                "crop" => json!({"x":0,"y":0,"width":1,"height":1}),
                "effects" => json!([]),
                _ => json!({"shutterAngleDeg":180,"sampleCount":4}),
            };
            let operations = [operation(value)];
            assert_eq!(
                find_extended_visual_edit_fields(&operations)
                    .unwrap()
                    .is_some(),
                field != "motionBlur"
            );
            assert_eq!(
                find_motion_blur_edit_fields(&operations).unwrap().is_some(),
                field == "motionBlur"
            );
        }
        let scalar = operation(
            json!({"operation":"apply_animation_preset","itemId":"target","presetId":"scalar_tween","presetVersion":1,"parameters":{"property":"transform.rotation_deg","startMs":0,"durationMs":100,"from":0,"to":20}}),
        );
        assert_eq!(
            find_extended_visual_edit_fields(&[scalar])
                .unwrap()
                .as_deref(),
            Some("extended animation requires schema 27")
        );
        let impact = operation(
            json!({"operation":"apply_animation_preset","itemId":"target","presetId":"impact_slam","presetVersion":1,"parameters":{"kind":"impact_slam","startMs":0,"durationMs":100,"centerX":0,"centerY":0,"shakeAmplitudePx":5,"scaleFrom":0.5,"scaleOvershoot":1.2,"scaleTo":1,"opacityFrom":0,"opacityTo":1,"flashOpacity":0.5,"motionBlur":{"shutterAngleDeg":180,"sampleCount":4}}}),
        );
        assert_eq!(
            find_motion_blur_edit_fields(&[impact]).unwrap().as_deref(),
            Some("motion blur requires schema 28")
        );
        let values: std::collections::BTreeMap<String, SlotValue> =
            ["crop", "effects", "motionBlur", "animationChannels"]
                .into_iter()
                .map(|name| (name.to_owned(), SlotValue::Number(0.5)))
                .collect();
        let slots = operation(
            json!({"operation":"component_instance_update","itemId":"target","componentId":"component","startMs":0,"durationMs":100,"trimStartMs":0,"timeScale":1,"slotValues":values}),
        );
        assert_eq!(
            find_extended_visual_edit_fields(std::slice::from_ref(&slots)).unwrap(),
            None
        );
        assert_eq!(find_motion_blur_edit_fields(&[slots]).unwrap(), None);
    }
}

#[cfg(test)]
mod mask_wire_red_tests {
    use super::*;
    #[test]
    fn mask_catalog_missing_fields_and_raw_duplicates_reject_wire_requests() {
        let catalog: serde_json::Value =
            serde_json::from_str(include_str!("../../../contracts/mask-models-v1.json")).unwrap();
        for case in catalog["cases"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|case| case["name"].as_str().unwrap().starts_with("missing-"))
        {
            let request = serde_json::json!({"operation":"update_item","itemId":"leaf","masks":[case["value"].clone()]});
            assert!(
                serde_json::from_value::<EditOperation>(request).is_err(),
                "{}",
                case["name"]
            );
        }
        for case in catalog["rawRejectedCases"].as_array().unwrap() {
            let raw = format!(
                "{{\"operation\":\"update_item\",\"itemId\":\"leaf\",\"masks\":[{}]}}",
                case["json"].as_str().unwrap()
            );
            assert!(
                serde_json::from_str::<EditOperation>(&raw).is_err(),
                "{}",
                case["name"]
            );
        }
    }
}
