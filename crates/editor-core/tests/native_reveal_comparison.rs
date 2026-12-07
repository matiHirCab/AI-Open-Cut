//! Scenario tests for openspec change add-reveal-comparison-scenes (issue #212).
//! The canonical recipe is ordinary read-only edit data; these tests drive it
//! through the existing core operations only.
use opencut_editor_core::{
    BatchEditOperation, EditOperation, EditorCore, ErrorCode, MediaProbeFacts, MediaType,
    PathPolicy, ProjectSettings, TrackType,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const RECIPES: [&str; 3] = ["reveal", "comparison", "verdict"];
const VARIANTS: [&str; 2] = ["landscape", "short"];

fn recipe() -> Value {
    serde_json::from_str(include_str!(
        "../../../contracts/native-reveal-comparison-v1.json"
    ))
    .unwrap()
}
fn op(v: Value) -> EditOperation {
    serde_json::from_value(v).unwrap()
}

struct Fixture {
    root: tempfile::TempDir,
    core: EditorCore,
    id: String,
    track: String,
    art: String,
    alt: String,
}

fn import(core: &EditorCore, id: &str, revision: u64, path: &Path, bytes: &[u8]) -> String {
    std::fs::write(path, bytes).unwrap();
    core.import_asset(
        id,
        revision,
        path,
        MediaType::Image,
        MediaProbeFacts::default(),
    )
    .unwrap()
    .changed_ids[0]
        .clone()
}

fn setup(variant: &str) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let media = root.path().join("media");
    std::fs::create_dir(&media).unwrap();
    let core = EditorCore::new(
        PathPolicy::new(
            root.path().join("projects"),
            [&media],
            root.path().join("exports"),
        )
        .unwrap(),
    );
    let canvas = &recipe()["recipes"]["reveal"][variant]["canvas"];
    let settings = ProjectSettings {
        width: canvas["width"].as_u64().unwrap() as u32,
        height: canvas["height"].as_u64().unwrap() as u32,
        fps: 30,
    };
    let id = core
        .create_project("Reveal and comparison", settings)
        .unwrap()
        .project_id;
    let track = core
        .get_project(&id)
        .unwrap()
        .tracks
        .iter()
        .find(|t| t.track_type == TrackType::Overlay)
        .unwrap()
        .id
        .clone();
    let art = import(
        &core,
        &id,
        0,
        &media.join("current.bmp"),
        b"Original synthetic current artwork for domain-only ownership",
    );
    let alt = import(
        &core,
        &id,
        1,
        &media.join("redesigned.bmp"),
        b"Original synthetic redesigned artwork for domain-only ownership",
    );
    Fixture {
        root,
        core,
        id,
        track,
        art,
        alt,
    }
}

fn replace(v: &mut Value, map: &[(&str, &str)]) {
    match v {
        Value::String(s) => {
            if let Some((_, to)) = map.iter().find(|(from, _)| s == from) {
                *s = (*to).into();
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| replace(x, map)),
        Value::Object(o) => o.values_mut().for_each(|x| replace(x, map)),
        _ => {}
    }
}

fn operations(f: &Fixture, name: &str, variant: &str) -> Value {
    let mut v = recipe()["recipes"][name][variant]["operations"].clone();
    replace(
        &mut v,
        &[
            ("$overlay", &f.track),
            ("$artwork", &f.art),
            ("$artwork_alt", &f.alt),
        ],
    );
    v
}

fn build(f: &Fixture, name: &str, variant: &str, revision: u64) -> BTreeMap<String, String> {
    let result = f
        .core
        .edit_batch::<BatchEditOperation>(
            &f.id,
            revision,
            serde_json::from_value(operations(f, name, variant)).unwrap(),
        )
        .unwrap();
    assert_eq!(result.revision, revision + 1);
    result.aliases.into_iter().collect()
}

fn files(core: &EditorCore, id: &str) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, result: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, result);
            } else {
                result.insert(path.clone(), std::fs::read(path).unwrap());
            }
        }
    }
    let mut result = BTreeMap::new();
    walk(&core.paths().project_dir(id).unwrap(), &mut result);
    result
}

fn content(core: &EditorCore, id: &str) -> Value {
    let mut p = serde_json::to_value(core.get_project(id).unwrap()).unwrap();
    p.as_object_mut().unwrap().remove("revision");
    p.as_object_mut().unwrap().remove("updatedAtMs");
    p
}

fn root_item(state: &Value, id: &str) -> Value {
    state["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|t| t["items"].as_array().unwrap())
        .find(|i| i["id"] == id)
        .unwrap()
        .clone()
}

fn update(item: &str, component: &str, values: Value) -> Value {
    json!({"operation":"component_instance_update","itemId":item,"componentId":component,
        "startMs":0,"durationMs":3000,"trimStartMs":0,"timeScale":1,"slotValues":values})
}

fn asset_value(id: &str) -> Value {
    json!({"type":"asset","value":{"kind":"asset","scope":"project","id":id}})
}

fn slots(name: &str, variant: &str) -> Vec<Value> {
    recipe()["recipes"][name][variant]["operations"][1]["slots"]
        .as_array()
        .unwrap()
        .clone()
}

fn leaves(name: &str, variant: &str) -> Vec<Value> {
    recipe()["recipes"][name][variant]["operations"][0]["tracks"][0]["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn inside(rect: (f64, f64, f64, f64), area: &Value) -> bool {
    let (x, y, w, h) = rect;
    let ax = area["x"].as_f64().unwrap();
    let ay = area["y"].as_f64().unwrap();
    x >= ax
        && y >= ay
        && x + w <= ax + area["width"].as_f64().unwrap()
        && y + h <= ay + area["height"].as_f64().unwrap()
}

/// R1/D2: the canonical data is bounded, original, uses only existing slot
/// properties and keeps text and artwork frames inside the safe areas.
#[test]
fn canonical_recipe_shape_slots_and_safe_areas() {
    let r = recipe();
    assert_eq!(r["recipeId"], "native-reveal-comparison-v1");
    assert_eq!(r["provenance"]["externalArtwork"], json!([]));
    let allowed = [
        "text.document",
        "text.color",
        "media.asset",
        "shape.fill.color",
        "visual.hidden",
    ];
    let min_frame = r["artwork"]["minimumFrame"].as_f64().unwrap();
    for name in RECIPES {
        for variant in VARIANTS {
            let area = &r["safeAreas"][variant];
            let items = leaves(name, variant);
            assert!(items.len() <= r["caps"]["maximumVisualLeaves"].as_u64().unwrap() as usize);
            let layers: Vec<&str> = items.iter().map(|i| i["id"].as_str().unwrap()).collect();
            for slot in slots(name, variant) {
                assert!(allowed.contains(&slot["binding"]["property"].as_str().unwrap()));
                assert!(layers.contains(&slot["binding"]["targetLayerId"].as_str().unwrap()));
            }
            for item in &items {
                let pos = &item["transform2d"]["position"];
                let (x, y) = (pos["x"].as_f64().unwrap(), pos["y"].as_f64().unwrap());
                match item["type"].as_str().unwrap() {
                    "text" => {
                        let layout = &item["style"]["layout"];
                        assert_eq!(layout["fit"], "shrink", "{name}/{variant}");
                        assert_eq!(layout["wrap"], "word");
                        let b = &layout["bounds"];
                        let rect = (
                            x,
                            y,
                            b["widthPx"].as_f64().unwrap(),
                            b["heightPx"].as_f64().unwrap(),
                        );
                        assert!(inside(rect, area), "{name}/{variant}/{}", item["id"]);
                    }
                    "media" => {
                        let anchor = &item["transform2d"]["anchor"];
                        assert_eq!(anchor, &json!({"x":0.5,"y":0.5}));
                        assert_eq!(item["transform2d"]["scaleX"], 1);
                        assert_eq!(item["transform2d"]["scaleY"], 1);
                        // The centred artwork sits at the centre of its frame.
                        let frame_id = item["id"].as_str().unwrap().replace("artwork", "frame");
                        let frame_id = if frame_id == "frame" {
                            "artwork_frame".to_string()
                        } else {
                            frame_id
                        };
                        let frame = items.iter().find(|i| i["id"] == frame_id).unwrap();
                        let fp = &frame["transform2d"]["position"];
                        let (fw, fh) = (
                            frame["geometry"]["width"].as_f64().unwrap(),
                            frame["geometry"]["height"].as_f64().unwrap(),
                        );
                        assert!(fw >= min_frame && fh >= min_frame);
                        assert_eq!(x, fp["x"].as_f64().unwrap() + fw / 2.0);
                        assert_eq!(y, fp["y"].as_f64().unwrap() + fh / 2.0);
                        assert!(inside(
                            (fp["x"].as_f64().unwrap(), fp["y"].as_f64().unwrap(), fw, fh),
                            area
                        ));
                    }
                    _ => {}
                }
            }
        }
    }
}

/// R2, R7: every recipe and variant builds in one batch/undo step, and two
/// instances resolve values independently, with reset restoring defaults.
#[test]
fn every_recipe_builds_atomically_with_independent_instances_and_history() {
    for name in RECIPES {
        for variant in VARIANTS {
            let f = setup(variant);
            let before = content(&f.core, &f.id);
            let a = build(&f, name, variant, 2);
            let built = content(&f.core, &f.id);
            let def = &built["components"][0];
            assert_eq!(
                def["tracks"][0]["items"].as_array().unwrap().len(),
                leaves(name, variant).len()
            );
            assert_eq!(
                def["slots"].as_array().unwrap().len(),
                slots(name, variant).len()
            );
            let component = &a[name];
            let first = &a[&format!("{name}_scene")];
            if name == "reveal" {
                assert_eq!(
                    root_item(&built, first)["animationChannels"][0]["property"],
                    "transform.opacity"
                );
            }
            // Second, independent instance of the same definition.
            let text_slot = slots(name, variant)
                .into_iter()
                .find(|s| s["kind"] == "text")
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            let color_slot = slots(name, variant)
                .into_iter()
                .find(|s| s["kind"] == "color")
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            let second = f
                .core
                .edit(
                    &f.id,
                    3,
                    op(json!({"operation":"add_component_instance","trackId":f.track,
                        "componentId":component,"startMs":0,"durationMs":3000,"trimStartMs":0,
                        "timeScale":1,"transform":{"positionX":0,"positionY":0,"scale":1,"opacity":1},
                        "slotValues":{}})),
                )
                .unwrap()
                .changed_ids[0]
                .clone();
            let other = json!({text_slot.clone():{"type":"text","value":"Second instance"},
                color_slot.clone():{"type":"color","value":"#00ff00"}});
            f.core
                .edit(&f.id, 4, op(update(&second, component, other.clone())))
                .unwrap();
            let state = content(&f.core, &f.id);
            assert_eq!(state["components"], built["components"]);
            assert_eq!(root_item(&state, &second)["slotValues"], other);
            assert_eq!(
                root_item(&state, first)["slotValues"],
                root_item(&built, first)["slotValues"]
            );
            f.core
                .edit(&f.id, 5, op(update(&second, component, json!({}))))
                .unwrap();
            let reset = content(&f.core, &f.id);
            assert_eq!(root_item(&reset, &second)["slotValues"], json!({}));
            assert_eq!(
                root_item(&reset, first)["slotValues"],
                root_item(&built, first)["slotValues"]
            );
            // History: undo all three edits and the build, then redo the build.
            for revision in 6..=9 {
                f.core.undo(&f.id, revision).unwrap();
            }
            assert_eq!(content(&f.core, &f.id), before);
            f.core.redo(&f.id, 10).unwrap();
            assert_eq!(content(&f.core, &f.id), built);
            // Reopen through a fresh core over the same root.
            let reopened = EditorCore::new(
                PathPolicy::new(
                    f.root.path().join("projects"),
                    [f.root.path().join("media")],
                    f.root.path().join("exports"),
                )
                .unwrap(),
            );
            assert_eq!(content(&reopened, &f.id), built);
        }
    }
}

/// R3: swapping and replacing comparison artwork never cross-wires sides.
#[test]
fn comparison_swap_and_replace_keep_side_labels_and_provenance() {
    for variant in VARIANTS {
        let f = setup(variant);
        let a = build(&f, "comparison", variant, 2);
        let (item, component) = (&a["comparison_scene"], &a["comparison"]);
        let state = content(&f.core, &f.id);
        let values = root_item(&state, item)["slotValues"].clone();
        assert_eq!(values["current_artwork"], asset_value(&f.art));
        assert_eq!(values["redesigned_artwork"], asset_value(&f.alt));
        // Swap both artwork slots in one explicit update.
        let swapped =
            json!({"current_artwork":asset_value(&f.alt),"redesigned_artwork":asset_value(&f.art)});
        f.core
            .edit(&f.id, 3, op(update(item, component, swapped.clone())))
            .unwrap();
        let state = content(&f.core, &f.id);
        assert_eq!(root_item(&state, item)["slotValues"], swapped);
        // Replace only the redesigned side with a third asset.
        let third = import(
            &f.core,
            &f.id,
            4,
            &f.root.path().join("media/third.bmp"),
            b"Third original synthetic artwork",
        );
        let replaced =
            json!({"current_artwork":asset_value(&f.alt),"redesigned_artwork":asset_value(&third)});
        f.core
            .edit(&f.id, 5, op(update(item, component, replaced.clone())))
            .unwrap();
        let state = content(&f.core, &f.id);
        assert_eq!(root_item(&state, item)["slotValues"], replaced);
        // Labels stay bound to their own layers in the shared definition.
        let def_slots = state["components"][0]["slots"].as_array().unwrap();
        for side in ["current", "redesigned"] {
            for suffix in ["label", "artwork", "accent"] {
                let id = format!("{side}_{suffix}");
                let slot = def_slots.iter().find(|s| s["id"] == id).unwrap();
                assert_eq!(slot["binding"]["targetLayerId"], id);
            }
        }
    }
}

/// R4, R6: text bounds are inclusive; missing, unknown and non-image inputs and
/// over-long text fail atomically with existing codes.
#[test]
fn text_bounds_and_invalid_inputs_fail_without_publication() {
    let f = setup("landscape");
    let a = build(&f, "verdict", "landscape", 2);
    let (item, component) = (&a["verdict_scene"], &a["verdict"]);
    let max = json!({"verdict":{"type":"text","value":"W".repeat(120)},
        "cta":{"type":"text","value":"😀".repeat(40)}});
    f.core
        .edit(&f.id, 3, op(update(item, component, max)))
        .unwrap();
    let audio = {
        let path = f.root.path().join("media/tone.wav");
        std::fs::write(&path, b"RIFF synthetic audio placeholder").unwrap();
        f.core
            .import_asset(
                &f.id,
                4,
                &path,
                MediaType::Audio,
                MediaProbeFacts::default(),
            )
            .unwrap()
            .changed_ids[0]
            .clone()
    };
    for (value, code) in [
        (
            json!({"verdict":{"type":"text","value":"W".repeat(121)}}),
            ErrorCode::InvalidArgument,
        ),
        (
            json!({"verdict":{"type":"text","value":""}}),
            ErrorCode::InvalidArgument,
        ),
        (
            json!({"cta":{"type":"text","value":"X".repeat(41)}}),
            ErrorCode::InvalidArgument,
        ),
        (
            json!({"artwork":asset_value("missing")}),
            ErrorCode::AssetNotFound,
        ),
        (
            json!({"artwork":asset_value(&audio)}),
            ErrorCode::InvalidArgument,
        ),
    ] {
        let before = files(&f.core, &f.id);
        let error = f
            .core
            .edit(&f.id, 5, op(update(item, component, value.clone())))
            .unwrap_err();
        assert_eq!(error.code, code, "{value}");
        assert!(!error.retryable);
        assert_eq!(files(&f.core, &f.id), before);
    }
}

/// R6, R7: a missing artwork default, an invalid tail, a stale revision and a
/// locked track reject the complete build without publication.
#[test]
fn build_failures_preserve_complete_state() {
    for failure in ["asset", "tail", "stale", "lock"] {
        let f = setup("landscape");
        let mut ops = operations(&f, "comparison", "landscape");
        let mut revision = 2;
        let (code, retryable) = match failure {
            "asset" => {
                ops[1]["slots"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .filter(|s| s["kind"] == "asset")
                    .for_each(|s| s["defaultValue"]["value"]["id"] = json!("absent"));
                (ErrorCode::AssetNotFound, false)
            }
            "tail" => {
                ops.as_array_mut()
                    .unwrap()
                    .push(json!({"operation":"delete_item","itemId":"absent"}));
                (ErrorCode::ItemNotFound, false)
            }
            "stale" => {
                revision = 1;
                (ErrorCode::RevisionConflict, true)
            }
            _ => {
                let path = f
                    .core
                    .paths()
                    .project_dir(&f.id)
                    .unwrap()
                    .join("project.json");
                let mut p = serde_json::to_value(f.core.get_project(&f.id).unwrap()).unwrap();
                for t in p["tracks"].as_array_mut().unwrap() {
                    if t["id"] == f.track {
                        t["locked"] = json!(true)
                    }
                }
                std::fs::write(path, serde_json::to_vec_pretty(&p).unwrap()).unwrap();
                (ErrorCode::TrackLocked, false)
            }
        };
        let before = files(&f.core, &f.id);
        let error = f
            .core
            .edit_batch::<BatchEditOperation>(&f.id, revision, serde_json::from_value(ops).unwrap())
            .unwrap_err();
        assert_eq!(error.code, code, "{failure}: {}", error.message);
        assert_eq!(error.retryable, retryable);
        assert_eq!(files(&f.core, &f.id), before);
    }
}
