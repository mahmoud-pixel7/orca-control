use crate::limits::{agent_display_name, agent_monogram, claude_needs_signin};
use crate::orca_control::{get_accounts, get_installed_agents, get_status};
use crate::orca_rpc::{self, cache_get_or_load, now_ms, truncate_clean};
use crate::paths;
use crate::sqlite_win::{SqlParam, SqliteConn};
use crate::visuals::{self, ClaudeSidecar};
use base64::Engine as _;
use flate2::read::GzDecoder;
use parking_lot::Mutex;
use percent_encoding::percent_decode_str;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// Agent Model Catalogs (Models + Efforts per Agent, incl. OpenCode dynamic sync)
// ---------------------------------------------------------------------------

struct OpenCodeConfigMeta {
    default_model: Option<String>,
    custom_providers: HashMap<String, String>,
    reasoning_models: HashSet<String>,
    explicit_variants: HashMap<String, Vec<String>>,
}

#[derive(Clone, Default)]
struct OpenCodeCatalogEntry {
    name: Option<String>,
    variants: Vec<String>,
}

#[derive(Default)]
struct OpenCodeDesktopState {
    visibility: HashMap<String, String>,
    favorites: HashSet<String>,
    recent_rank: HashMap<String, usize>,
    saved_variants: HashMap<String, String>,
    launch_models: HashMap<String, OpenCodeCatalogEntry>,
    provider_names: HashMap<String, String>,
}

#[derive(Clone, Default)]
struct OpenCodeModelsDevCatalog {
    models: HashMap<String, OpenCodeCatalogEntry>,
    provider_names: HashMap<String, String>,
}

static MODELS_DEV_CACHE: OnceLock<Mutex<Option<(i64, OpenCodeModelsDevCatalog)>>> = OnceLock::new();

fn read_opencode_config_meta() -> OpenCodeConfigMeta {
    let mut meta = OpenCodeConfigMeta {
        default_model: None,
        custom_providers: HashMap::new(),
        reasoning_models: HashSet::new(),
        explicit_variants: HashMap::new(),
    };
    let path = paths::home_dir()
        .join(".config")
        .join("opencode")
        .join("opencode.jsonc");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return meta;
    };
    // Strip simple full-line // comments so JSONC parses cleanly
    let cleaned: String = raw
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let Ok(val) = serde_json::from_str::<Value>(&cleaned) else {
        return meta;
    };
    if let Some(m) = val.get("model").and_then(|v| v.as_str()) {
        meta.default_model = Some(m.to_string());
    }
    if let Some(provs) = val.get("provider").and_then(|v| v.as_object()) {
        for (prov_id, prov_val) in provs {
            let pname = prov_val
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(prov_id)
                .to_string();
            meta.custom_providers.insert(prov_id.clone(), pname);
            if let Some(models) = prov_val.get("models").and_then(|v| v.as_object()) {
                for (mid, mval) in models {
                    let full_id = format!("{prov_id}/{mid}");
                    if mval.get("reasoning").and_then(|v| v.as_bool()) == Some(true) {
                        meta.reasoning_models.insert(full_id.clone());
                    }
                    if let Some(vars) = mval.get("variants").and_then(|v| v.as_object()) {
                        let list: Vec<String> = vars.keys().cloned().collect();
                        if !list.is_empty() {
                            meta.explicit_variants.insert(full_id, list);
                        }
                    }
                }
            }
        }
    }
    meta
}

/// Reads OpenCode Desktop's live model visibility, favorites, recent order, saved effort variants,
/// and cached launch catalog directly from `%APPDATA%\rune-opencode.*\opencode.sqlite` (read-only).
fn read_opencode_desktop_state() -> OpenCodeDesktopState {
    let mut state = OpenCodeDesktopState::default();
    let Some(db_path) = paths::opencode_desktop_state_db() else {
        return state;
    };
    let Ok(con) = SqliteConn::open_readonly(&db_path) else {
        return state;
    };

    // 1. Live user model visibility, favorites, recents, and per-model saved reasoning variant
    if let Ok(rows) = con.query(
        "select value from state where key = 'model' order by updated_at desc limit 1",
        &[],
    ) {
        if let Some(raw) = rows.first().and_then(|r| r.first()).and_then(|v| v.as_str()) {
            if let Ok(val) = serde_json::from_str::<Value>(raw) {
                if let Some(arr) = val.get("user").and_then(|v| v.as_array()) {
                    for entry in arr {
                        let Some(pid) = entry.get("providerID").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let Some(mid) = entry.get("modelID").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let Some(vis) = entry.get("visibility").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        state
                            .visibility
                            .insert(format!("{pid}/{mid}"), vis.to_ascii_lowercase());
                    }
                }
                if let Some(arr) = val.get("favorite").and_then(|v| v.as_array()) {
                    for entry in arr {
                        if let (Some(pid), Some(mid)) = (
                            entry.get("providerID").and_then(|v| v.as_str()),
                            entry.get("modelID").and_then(|v| v.as_str()),
                        ) {
                            state.favorites.insert(format!("{pid}/{mid}"));
                        }
                    }
                }
                if let Some(arr) = val.get("recent").and_then(|v| v.as_array()) {
                    for (idx, entry) in arr.iter().enumerate() {
                        if let (Some(pid), Some(mid)) = (
                            entry.get("providerID").and_then(|v| v.as_str()),
                            entry.get("modelID").and_then(|v| v.as_str()),
                        ) {
                            state.recent_rank.entry(format!("{pid}/{mid}")).or_insert(idx);
                        }
                    }
                }
                if let Some(vars) = val.get("variant").and_then(|v| v.as_object()) {
                    for (k, v) in vars {
                        if let Some(s) = v.as_str().filter(|s| !s.is_empty()) {
                            state.saved_variants.insert(k.clone(), s.to_string());
                        }
                    }
                }
            }
        }
    }

    // 2. Launch catalog (exact model names, exact variants, and provider display names)
    if let Ok(rows) = con.query(
        "select value from state where key = 'rune.launch.catalog' order by updated_at desc limit 1",
        &[],
    ) {
        if let Some(raw) = rows.first().and_then(|r| r.first()).and_then(|v| v.as_str()) {
            if let Ok(val) = serde_json::from_str::<Value>(raw) {
                if let Some(provs) = val.get("providers").and_then(|v| v.as_array()) {
                    for p in provs {
                        if let (Some(pid), Some(pname)) = (
                            p.get("id").and_then(|v| v.as_str()),
                            p.get("name").and_then(|v| v.as_str()),
                        ) {
                            let clean = clean_provider_name(pname);
                            if !clean.is_empty() {
                                state.provider_names.insert(pid.to_string(), clean);
                            }
                        }
                    }
                }
                if let Some(models) = val.get("models").and_then(|v| v.as_array()) {
                    for m in models {
                        let Some(pid) = m.get("providerID").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let Some(mid) = m.get("id").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let name = m
                            .get("name")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string());
                        let variants = m
                            .get("variants")
                            .and_then(|v| v.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|x| x.get("id").and_then(|v| v.as_str()))
                                    .filter(|s| !s.is_empty())
                                    .map(|s| s.to_string())
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        state
                            .launch_models
                            .insert(format!("{pid}/{mid}"), OpenCodeCatalogEntry { name, variants });
                    }
                }
            }
        }
    }

    state
}

/// Reads OpenCode's local `models-dev` catalog from `~/.local/share/opencode/opencode.db` (read-only),
/// cached in memory by its `updatedAt` timestamp, providing exact display names and reasoning variants
/// across all providers dynamically.
fn read_opencode_models_dev_catalog() -> OpenCodeModelsDevCatalog {
    let db_path = paths::opencode_db();
    let Ok(con) = SqliteConn::open_readonly(&db_path) else {
        return OpenCodeModelsDevCatalog::default();
    };

    let updated_at = con
        .query(
            "select value from kv where key = 'models-dev:v9:catalog:meta' limit 1",
            &[],
        )
        .ok()
        .and_then(|rows| rows.first().and_then(|r| r.first()).and_then(|v| v.as_str()).map(|s| s.to_string()))
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.get("updatedAt").and_then(|x| x.as_i64()))
        .unwrap_or(0);

    let cache = MODELS_DEV_CACHE.get_or_init(|| Mutex::new(None));
    if updated_at > 0 {
        let guard = cache.lock();
        if let Some((cached_at, ref cat)) = *guard {
            if cached_at == updated_at {
                return cat.clone();
            }
        }
    }

    let Ok(rows) = con.query(
        "select value from kv where key like 'models-dev:%:catalog' order by key desc limit 1",
        &[],
    ) else {
        return OpenCodeModelsDevCatalog::default();
    };
    let Some(raw) = rows.first().and_then(|r| r.first()).and_then(|v| v.as_str()) else {
        return OpenCodeModelsDevCatalog::default();
    };
    let Ok(top) = serde_json::from_str::<Value>(raw) else {
        return OpenCodeModelsDevCatalog::default();
    };
    let Some(b64) = top.get("base").and_then(|v| v.as_str()) else {
        return OpenCodeModelsDevCatalog::default();
    };
    let Ok(compressed) = base64::engine::general_purpose::STANDARD.decode(b64) else {
        return OpenCodeModelsDevCatalog::default();
    };
    let mut decoder = GzDecoder::new(&compressed[..]);
    let mut decompressed = String::new();
    if decoder.read_to_string(&mut decompressed).is_err() {
        return OpenCodeModelsDevCatalog::default();
    }
    let Ok(providers) = serde_json::from_str::<Vec<Value>>(&decompressed) else {
        return OpenCodeModelsDevCatalog::default();
    };

    let mut out = OpenCodeModelsDevCatalog::default();
    for prov in providers {
        let Some(info) = prov.get("info") else {
            continue;
        };
        let Some(pid) = info.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Some(pname) = info.get("name").and_then(|v| v.as_str()) {
            let clean = clean_provider_name(pname);
            if !clean.is_empty() {
                out.provider_names.insert(pid.to_string(), clean);
            }
        }
        if let Some(models) = prov.get("models").and_then(|v| v.as_array()) {
            for m in models {
                let Some(mid) = m
                    .get("id")
                    .or_else(|| m.get("modelID"))
                    .and_then(|v| v.as_str())
                else {
                    continue;
                };
                let name = m
                    .get("name")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());
                let variants = m
                    .get("variants")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.get("id").and_then(|v| v.as_str()))
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                out.models
                    .insert(format!("{pid}/{mid}"), OpenCodeCatalogEntry { name, variants });
            }
        }
    }

    let stamp = top
        .get("updatedAt")
        .and_then(|v| v.as_i64())
        .unwrap_or(updated_at);
    if stamp > 0 {
        *cache.lock() = Some((stamp, out.clone()));
    }
    out
}

fn clean_provider_name(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_suffix(" API")
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

fn format_effort_label(val: &str) -> String {
    match val.to_ascii_lowercase().as_str() {
        "none" => "None".to_string(),
        "minimal" => "Minimal".to_string(),
        "low" => "Low".to_string(),
        "medium" => "Medium".to_string(),
        "high" => "High".to_string(),
        "xhigh" => "XHigh".to_string(),
        "max" => "Max".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

fn variants_to_efforts(variants: &[String]) -> Vec<Value> {
    variants
        .iter()
        .filter(|v| !v.is_empty() && v.as_str() != "default")
        .map(|v| json!({ "value": v, "label": format_effort_label(v) }))
        .collect()
}

/// Filters live OpenCode models using OpenCode Desktop's own live visibility map.
/// - If any live model is explicitly marked `"show"` or favorited in OpenCode, ONLY those models are shown.
/// - Otherwise (e.g., fresh installs where a user only hid models), all non-`"hide"` models are shown.
/// - If no OpenCode visibility database exists, all live models pass through unchanged.
fn filter_opencode_models<'a>(models: &'a [Value], state: &OpenCodeDesktopState) -> Vec<&'a Value> {
    if state.visibility.is_empty() && state.favorites.is_empty() {
        return models.iter().collect();
    }

    let explicit_shown: Vec<&Value> = models
        .iter()
        .filter(|m| {
            let Some(id) = m.get("id").and_then(|v| v.as_str()) else {
                return false;
            };
            state.visibility.get(id).map(String::as_str) == Some("show")
                || state.favorites.contains(id)
        })
        .collect();

    if !explicit_shown.is_empty() {
        return explicit_shown;
    }

    models
        .iter()
        .filter(|m| {
            let Some(id) = m.get("id").and_then(|v| v.as_str()) else {
                return false;
            };
            state.visibility.get(id).map(String::as_str) != Some("hide")
        })
        .collect()
}

fn opencode_cli_models_fallback() -> Vec<Value> {
    let Some(bin) = paths::detect_opencode_cli() else {
        return Vec::new();
    };
    let out = std::process::Command::new(bin)
        .arg("models")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .creation_flags(orca_rpc::CREATE_NO_WINDOW)
        .output();
    let Ok(o) = out else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        let id = line.trim();
        if id.is_empty() || !id.contains('/') || id.contains(' ') {
            continue;
        }
        list.push(json!({ "id": id, "label": id, "isDefault": false, "efforts": [], "effortsKnown": false }));
    }
    list
}

fn looks_like_reasoning_model(id: &str) -> bool {
    let low = id.to_ascii_lowercase();
    [
        "opus", "sonnet", "fable", "astra", "sol", "neon", "carbon", "gemini-pro",
        "deepseek", "glm-5", "glm-4.7", "qwen3", "minimax", "kimi", "grok",
        "o3", "o4", "r1", "reason", "think",
    ]
    .iter()
    .any(|kw| low.contains(kw))
}

fn standard_opencode_efforts() -> Vec<Value> {
    vec![
        json!({ "value": "low", "label": "Low" }),
        json!({ "value": "medium", "label": "Medium" }),
        json!({ "value": "high", "label": "High" }),
        json!({ "value": "max", "label": "Max" }),
    ]
}

fn load_raw_models(agent_id: &str) -> Value {
    let mut error = String::new();
    let mut take = |res: Result<Value, String>| -> Vec<Value> {
        match res {
            Ok(v) => v.get("models").and_then(|m| m.as_array()).cloned().unwrap_or_default(),
            Err(e) => {
                error = e;
                Vec::new()
            }
        }
    };
    // Orca probes the installed agent itself, so a newer CLI brings its new models along
    let mut models = take(orca_rpc::runtime_rpc(
        "agentSession.modelCatalog",
        json!({ "agent": agent_id }),
        18_000,
    ));
    if models.is_empty() {
        models = take(
            orca_rpc::run_orca_json(
                &["agent".into(), "models".into(), "--agent".into(), agent_id.to_string(), "--json".into()],
                14,
            )
            .and_then(orca_rpc::unwrap_cli_result),
        );
    }
    if models.is_empty() && (agent_id == "opencode2" || agent_id == "opencode") {
        models = opencode_cli_models_fallback();
    }
    json!({
        "ok": !models.is_empty(),
        "models": models,
        "reason": if error.is_empty() { "MODELS_EMPTY".to_string() } else { error },
    })
}

pub fn get_agent_models(agent_id: &str, force: bool) -> Value {
    let raw = cache_get_or_load(
        &format!("models:{agent_id}"),
        Duration::from_secs(180),
        force,
        || load_raw_models(agent_id),
    );
    let raw_models = raw.get("models").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    // Always normalize live so OpenCode visibility toggles in `opencode.sqlite` reflect immediately
    let mut out = normalize_model_list(agent_id, &raw_models);
    if raw_models.is_empty() {
        let reason = raw.get("reason").and_then(|v| v.as_str()).unwrap_or("");
        // Some agents pick their model on their own; that is not a failure
        if reason.contains("does not support --model") {
            out["fixedModel"] = json!(true);
        } else {
            out["error"] = json!(reason);
        }
    }
    out
}

fn normalize_model_list(agent_id: &str, models: &[Value]) -> Value {
    let is_opencode = agent_id == "opencode2" || agent_id == "opencode";
    let oc_meta = if is_opencode {
        Some(read_opencode_config_meta())
    } else {
        None
    };
    let oc_desktop = if is_opencode {
        Some(read_opencode_desktop_state())
    } else {
        None
    };
    let models_dev = if is_opencode {
        Some(read_opencode_models_dev_catalog())
    } else {
        None
    };

    let selected_models: Vec<&Value> = if let Some(ref desk) = oc_desktop {
        filter_opencode_models(models, desk)
    } else {
        models.iter().collect()
    };

    let mut out = Vec::new();
    for m in selected_models {
        let Some(id) = m.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let raw_label = m
            .get("label")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let mut is_default = m
            .get("isDefault")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if let Some(ref meta) = oc_meta {
            if meta.default_model.as_deref() == Some(id) {
                is_default = true;
            }
        }
        let mut default_effort: Option<String> = m
            .get("defaultEffort")
            .or_else(|| m.get("declaredDefaultEffort"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty() && *s != "default")
            .map(|s| s.to_string());

        let mut efforts = Vec::new();
        if let Some(arr) = m.get("efforts").and_then(|v| v.as_array()) {
            for e in arr {
                if let Some(val) = e.get("value").and_then(|v| v.as_str()) {
                    if val == "default" {
                        continue;
                    }
                    efforts.push(json!({
                        "value": val,
                        "label": e.get("label").and_then(|v| v.as_str()).unwrap_or(val),
                    }));
                }
            }
        }

        if is_opencode {
            // 1. Apply exact real variants from OpenCode's own catalog when Orca didn't return them
            if efforts.is_empty() {
                if let Some(entry) = oc_desktop.as_ref().and_then(|d| d.launch_models.get(id)) {
                    efforts = variants_to_efforts(&entry.variants);
                } else if let Some(entry) = models_dev.as_ref().and_then(|c| c.models.get(id)) {
                    efforts = variants_to_efforts(&entry.variants);
                } else if let Some(vars) = oc_meta.as_ref().and_then(|cm| cm.explicit_variants.get(id))
                {
                    efforts = variants_to_efforts(vars);
                } else {
                    let efforts_known = m
                        .get("effortsKnown")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true);
                    if !efforts_known {
                        let in_cfg = oc_meta
                            .as_ref()
                            .map(|cm| cm.reasoning_models.contains(id))
                            .unwrap_or(false);
                        if in_cfg || looks_like_reasoning_model(id) {
                            efforts = standard_opencode_efforts();
                        }
                    }
                }
            }

            // 2. Apply the user's saved default variant from OpenCode (`model.variant[id]`)
            if let Some(saved) = oc_desktop.as_ref().and_then(|d| d.saved_variants.get(id)) {
                if default_effort.is_none() {
                    default_effort = Some(saved.clone());
                }
                if !efforts.is_empty()
                    && !efforts
                        .iter()
                        .any(|e| e.get("value").and_then(|v| v.as_str()) == Some(saved.as_str()))
                {
                    efforts.push(json!({
                        "value": saved,
                        "label": format_effort_label(saved),
                    }));
                }
            }
        }

        let (group, short_label) = if is_opencode {
            let group_name = id.split_once('/').map(|(prov, _)| {
                oc_meta
                    .as_ref()
                    .and_then(|cm| cm.custom_providers.get(prov))
                    .or_else(|| oc_desktop.as_ref().and_then(|d| d.provider_names.get(prov)))
                    .or_else(|| models_dev.as_ref().and_then(|c| c.provider_names.get(prov)))
                    .cloned()
                    .unwrap_or_else(|| format_effort_label(prov))
            });
            let nice_name = oc_desktop
                .as_ref()
                .and_then(|d| d.launch_models.get(id))
                .and_then(|e| e.name.clone())
                .or_else(|| {
                    models_dev
                        .as_ref()
                        .and_then(|c| c.models.get(id))
                        .and_then(|e| e.name.clone())
                })
                .or_else(|| {
                    raw_label
                        .split_once(" / ")
                        .map(|(_, rest)| rest.trim().to_string())
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or_else(|| {
                    id.split_once('/')
                        .map(|(_, rest)| rest.trim_start_matches('~').to_string())
                        .unwrap_or_else(|| raw_label.to_string())
                });
            (group_name, nice_name)
        } else {
            (None, raw_label.to_string())
        };

        out.push(json!({
            "id": id,
            "label": short_label,
            "group": group,
            "isDefault": is_default,
            "defaultEffort": default_effort,
            "efforts": efforts,
        }));
    }

    // Order visible OpenCode models cleanly: default first, then OpenCode's recent order, then favorites, then label
    if is_opencode {
        out.sort_by(|a, b| {
            let rank = |v: &Value| -> (u8, usize, String) {
                let id = v.get("id").and_then(|s| s.as_str()).unwrap_or("");
                let lbl = v.get("label").and_then(|s| s.as_str()).unwrap_or(id);
                let def = v.get("isDefault").and_then(|x| x.as_bool()).unwrap_or(false);
                if def {
                    return (0, 0, lbl.to_ascii_lowercase());
                }
                if let Some(pos) = oc_desktop.as_ref().and_then(|d| d.recent_rank.get(id)) {
                    return (1, *pos, lbl.to_ascii_lowercase());
                }
                if oc_desktop
                    .as_ref()
                    .map(|d| d.favorites.contains(id))
                    .unwrap_or(false)
                {
                    return (2, 0, lbl.to_ascii_lowercase());
                }
                (3, usize::MAX, lbl.to_ascii_lowercase())
            };
            rank(a).cmp(&rank(b))
        });
    }

    json!({
        "agent": agent_id,
        "models": out,
        "supported": !out.is_empty(),
    })
}

// ---------------------------------------------------------------------------
// Live Orca Sessions & Pending Approvals / Questions
// ---------------------------------------------------------------------------

pub fn load_live_agents() -> (Vec<Value>, Option<String>) {
    match orca_rpc::runtime_rpc("agent.list", json!({}), 5000) {
        Ok(res) => {
            let mut rows = Vec::new();
            if let Some(arr) = res.get("agents").and_then(|v| v.as_array()) {
                for r in arr {
                    if r.get("orcaSessionId").and_then(|v| v.as_str()).is_some() {
                        rows.push(r.clone());
                    }
                }
            }
            (rows, None)
        }
        Err(err) => (Vec::new(), Some(err)),
    }
}

pub fn load_orca_session_records() -> (HashMap<String, Value>, Vec<String>) {
    let (records, tabs, _) = load_orca_session_store();
    (records, tabs)
}

fn load_orca_session_store() -> (HashMap<String, Value>, Vec<String>, HashSet<String>) {
    let mut records = HashMap::new();
    let mut tabs = Vec::new();
    let mut non_empty_journals = HashSet::new();
    let db = paths::orca_session_db();
    let Ok(con) = SqliteConn::open_readonly(&db) else {
        return (records, tabs, non_empty_journals);
    };
    if let Ok(rows) = con.query("select session_id, record_json from agent_session_records", &[]) {
        for r in rows {
            if let (Some(sid), Some(js)) = (
                r.first().and_then(|v| v.as_str()),
                r.get(1).and_then(|v| v.as_str()),
            ) {
                if let Ok(val) = serde_json::from_str::<Value>(js) {
                    if val.is_object() {
                        records.insert(sid.to_string(), val);
                    }
                }
            }
        }
    }
    if let Ok(rows) = con.query("select session_id from agent_session_tabs order by position", &[]) {
        for r in rows {
            if let Some(sid) = r.first().and_then(|v| v.as_str()) {
                tabs.push(sid.to_string());
            }
        }
    }
    if let Ok(rows) = con.query("select distinct session_id from journal_items", &[]) {
        for r in rows {
            if let Some(sid) = r.first().and_then(|v| v.as_str()) {
                non_empty_journals.insert(sid.to_string());
            }
        }
    }
    (records, tabs, non_empty_journals)
}

fn workspace_from_record(rec: &Value) -> (String, String) {
    let wid = rec
        .get("location")
        .and_then(|l| l.get("workspaceId"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let full = wid.split_once("::").map(|(_, p)| p).unwrap_or(wid);
    (paths::path_label(full), full.to_string())
}

fn live_title(row: &Value, rec: &Value) -> String {
    let candidates = [
        row.get("title").and_then(|v| v.as_str()),
        rec.get("conversationName").and_then(|v| v.as_str()),
        rec.get("providerConversationTitle")
            .and_then(|p| p.get("title"))
            .and_then(|v| v.as_str()),
        rec.get("lastTurn")
            .and_then(|t| t.get("prompt"))
            .and_then(|v| v.as_str()),
    ];
    for c in candidates.into_iter().flatten() {
        let cleaned = truncate_clean(c, 100);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    String::new()
}

fn session_agents_used(rec: &Value, extra: &[String], current: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(div) = rec.get("providerSwitchDivider").and_then(|v| v.as_object()) {
        for key in ["fromAgent", "toAgent"] {
            if let Some(a) = div.get(key).and_then(|v| v.as_str()) {
                if !a.is_empty() && !out.iter().any(|x| x == a) {
                    out.push(a.to_string());
                }
            }
        }
    }
    for a in extra {
        if !a.is_empty() && !out.iter().any(|x| x == a) {
            out.push(a.clone());
        }
    }
    if !current.is_empty() && !out.iter().any(|x| x == current) {
        out.push(current.to_string());
    }
    out
}

/// The agents' own ids for an Orca chat, one for each agent it went through. Their transcript files
/// carry these ids.
fn native_ids(rec: &Value) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for link in rec["providerHandleChain"].as_array().into_iter().flatten() {
        let id = ["threadId", "sessionId", "nativeId"].iter().find_map(|k| link["handle"][*k].as_str());
        if let Some(id) = id.filter(|id| id.len() >= 8 && !ids.iter().any(|known| known == id)) {
            ids.push(id.to_string());
        }
    }
    ids
}

/// When a chat last moved. Orca touches a record's own `updatedAt` whenever it opens or closes, so that
/// one only counts for a chat with no turn yet.
fn last_activity(row: &Value, rec: &Value) -> i64 {
    let at = |v: Option<&Value>| v.and_then(Value::as_i64);
    at(row.get("updatedAt"))
        .max(at(rec.pointer("/lastTurn/at")))
        .or_else(|| at(rec.get("updatedAt")))
        .or_else(|| at(rec.get("createdAt")))
        .unwrap_or(0)
}

fn is_orca_subagent_session(row: &Value, rec: &Value) -> bool {
    if row.get("kind").and_then(|v| v.as_str()).is_some_and(|k| k.eq_ignore_ascii_case("subagent")) {
        return true;
    }
    if rec.get("parentSessionId").and_then(|v| v.as_str()).is_some_and(|s| !s.trim().is_empty()) {
        return true;
    }
    false
}

fn orca_session_has_content(row: &Value, rec: &Value, has_journal: bool, state: &str) -> bool {
    if matches!(state, "working" | "waiting") || has_journal {
        return true;
    }
    if !live_title(row, rec).is_empty() {
        return true;
    }
    let has_last_msg = row
        .get("lastAssistantMessage")
        .or_else(|| rec.get("lastTurn").and_then(|t| t.get("prompt").or_else(|| t.get("reply"))))
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    has_last_msg
}

pub fn load_orca_sessions() -> (Vec<Value>, Option<String>) {
    let (live_rows, live_error) = load_live_agents();
    let mut live_map: HashMap<String, Value> = HashMap::new();
    for r in &live_rows {
        if let Some(sid) = r.get("orcaSessionId").and_then(|v| v.as_str()) {
            live_map.insert(sid.to_string(), r.clone());
        }
    }
    let (records, tabs, non_empty_journals) = load_orca_session_store();

    let mut ordered_ids = Vec::new();
    let mut seen = HashSet::new();
    for r in &live_rows {
        if let Some(sid) = r.get("orcaSessionId").and_then(|v| v.as_str()) {
            if seen.insert(sid.to_string()) {
                ordered_ids.push(sid.to_string());
            }
        }
    }
    for sid in &tabs {
        if records.contains_key(sid) && seen.insert(sid.clone()) {
            ordered_ids.push(sid.clone());
        }
    }
    for (sid, rec) in &records {
        if seen.contains(sid) {
            continue;
        }
        let has_content = rec.get("conversationName").and_then(|v| v.as_str()).is_some()
            || rec
                .get("providerConversationTitle")
                .and_then(|p| p.get("title"))
                .and_then(|v| v.as_str())
                .is_some()
            || rec
                .get("lastTurn")
                .and_then(|t| t.get("prompt").or_else(|| t.get("reply")))
                .and_then(|v| v.as_str())
                .is_some();
        if has_content && seen.insert(sid.clone()) {
            ordered_ids.push(sid.clone());
        }
    }

    let mut items = Vec::new();
    for sid in ordered_ids {
        let row = live_map.get(&sid).cloned().unwrap_or_else(|| json!({}));
        let rec = records.get(&sid).cloned().unwrap_or_else(|| json!({}));
        if is_orca_subagent_session(&row, &rec) {
            continue;
        }
        let agent = row
            .get("agent")
            .or_else(|| rec.get("provider"))
            .and_then(|v| v.as_str())
            .unwrap_or("codex")
            .to_string();
        let updated = last_activity(&row, &rec);
        let mut state = row
            .get("state")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if state.is_empty() {
            state = if rec.get("lastTurn").is_some() {
                "done".into()
            } else {
                "idle".into()
            };
        }
        // Hide blank Orca tabs that have zero turns, no title, and aren't actively running.
        if !orca_session_has_content(&row, &rec, non_empty_journals.contains(&sid), &state) {
            continue;
        }
        let (ws_label, ws_full) = workspace_from_record(&rec);
        let workspace = row
            .get("workspace")
            .or_else(|| row.get("repo"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| if ws_label.is_empty() { "~".into() } else { ws_label });
        let last_msg = row
            .get("lastAssistantMessage")
            .or_else(|| rec.get("lastTurn").and_then(|t| t.get("reply")))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        items.push(json!({
            "id": format!("orca:{sid}"),
            "sessionId": sid,
            "source": "orca",
            "agent": agent,
            "agentName": agent_display_name(&agent),
            "monogram": agent_monogram(&agent),
            "agentsUsed": session_agents_used(&rec, &[], &agent),
            "nativeIds": native_ids(&rec),
            "createdAt": rec["createdAt"],
            "live": true,
            "readOnly": false,
            "title": live_title(&row, &rec),
            "updatedAt": updated,
            "workspace": workspace,
            "workspacePath": ws_full,
            "activity": if state == "working" { known_activity(&sid) } else { None },
            "state": state,
            "lastMessage": truncate_clean(last_msg, 160),
        }));
    }

    items.sort_by(|a, b| {
        let a_work = a.get("state").and_then(|v| v.as_str()) == Some("working");
        let b_work = b.get("state").and_then(|v| v.as_str()) == Some("working");
        b_work.cmp(&a_work).then_with(|| {
            let ua = a.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            let ub = b.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            ub.cmp(&ua)
        })
    });

    (items, live_error)
}

#[derive(Default)]
struct ActivityAccumulator {
    first_id: String,
    at: Option<i64>,
    running: bool,
    commands: usize,
    reads: usize,
    edits: usize,
    searches: usize,
    stopped_tasks: usize,
    agents: usize,
    other: usize,
    failed: usize,
    read_files: Vec<String>,
    steps: Vec<Value>,
    images: Vec<Value>,
    seen_image_srcs: HashSet<String>,
}

impl ActivityAccumulator {
    fn is_empty(&self) -> bool {
        self.commands == 0
            && self.reads == 0
            && self.edits == 0
            && self.searches == 0
            && self.stopped_tasks == 0
            && self.agents == 0
            && self.other == 0
            && self.images.is_empty()
    }

    fn note_id_and_time(&mut self, item_id: &str, at: Option<i64>) {
        if self.first_id.is_empty() && !item_id.is_empty() {
            self.first_id = item_id.to_string();
        }
        if at.is_some() {
            self.at = at;
        }
    }

    fn push_read_file(&mut self, name: &str) {
        let trimmed = name.trim();
        if trimmed.is_empty() || self.read_files.len() >= 8 {
            return;
        }
        if !self.read_files.iter().any(|x| x == trimmed) {
            self.read_files.push(trimmed.to_string());
        }
    }

    fn push_image(&mut self, src: String, alt: String) {
        if src.is_empty() || !self.seen_image_srcs.insert(src.clone()) {
            return;
        }
        self.images.push(json!({ "src": src, "alt": alt }));
    }

    fn push_step(&mut self, kind: &str, name: &str, label: &str, failed: bool, running: bool) {
        if self.steps.len() >= 60 {
            return;
        }
        self.steps.push(json!({
            "kind": kind,
            "name": name,
            "label": truncate_clean(label, 120),
            "failed": failed,
            "running": running,
        }));
    }

    fn finish(self) -> Option<Value> {
        if self.is_empty() {
            return None;
        }
        let id = if self.first_id.is_empty() {
            format!("act-{}", self.at.unwrap_or(0))
        } else {
            format!("act-{}", self.first_id)
        };
        let mut obj = json!({
            "type": "activity",
            "id": id,
            "itemId": id,
            "at": self.at,
            "running": self.running,
            "counts": {
                "commands": self.commands,
                "reads": self.reads,
                "edits": self.edits,
                "searches": self.searches,
                "stoppedTasks": self.stopped_tasks,
                "agents": self.agents,
                "other": self.other,
                "failed": self.failed,
            },
            "files": self.read_files,
            "steps": self.steps,
        });
        if !self.images.is_empty() {
            obj["images"] = Value::Array(self.images);
        }
        Some(obj)
    }
}

fn path_basename(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(['\\', '/']);
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

fn classify_tool_kind(name: &str, input: &Value) -> Option<&'static str> {
    let low = name.trim().to_ascii_lowercase();
    match low.as_str() {
        "update_focus" | "update_steps" => None,
        "bash" | "powershell" | "shell" | "execute" | "exec_command" | "run_command"
        | "terminal" => Some("command"),
        "read" | "read_file" | "view_file" | "view_file_outline" | "view_code_item"
        | "view_image" | "list_dir" | "read_terminal" => Some("read"),
        "edit" | "edit_file" | "write" | "write_file" | "write_to_file"
        | "replace_file_content" | "multi_replace_file_content" | "apply_patch"
        | "notebookedit" => Some("edit"),
        "grep" | "glob" | "grep_search" | "find_by_name" | "search_web" | "websearch"
        | "webfetch" | "read_url_content" => Some("search"),
        "taskstop" => Some("task_stop"),
        "manage_task" => {
            let act = input
                .get("Action")
                .or_else(|| input.get("action"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if act.eq_ignore_ascii_case("kill") {
                Some("task_stop")
            } else {
                Some("other")
            }
        }
        "agent" | "task" | "invoke_subagent" => Some("agent"),
        _ => Some("other"),
    }
}

fn extract_tool_path(input: &Value) -> Option<&str> {
    ["file_path", "path", "AbsolutePath", "TargetFile", "Path", "DirectoryPath"]
        .iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn extract_claude_narration_key(item_id: &str) -> Option<String> {
    let decoded = percent_decode_str(item_id).decode_utf8_lossy();
    let (_, rhs) = decoded.split_once(":block:")?;
    (!rhs.is_empty()).then(|| rhs.to_string())
}

fn is_idle_system_command(body: &serde_json::Map<String, Value>) -> bool {
    body.get("command")
        .and_then(|c| c.get("idle"))
        .and_then(|v| v.as_bool())
        == Some(true)
}

/// Parses Orca history items, including messages, agent switches, errors, AND actionable approvals/questions!
pub fn parse_orca_history(page: &Value) -> (Vec<Value>, Vec<Value>) {
    parse_orca_history_detailed(page, None, false)
}

/// Rich parser for single-chat detail view: includes user-visible Claude progress narrations,
/// compact grouped tool-activity rows with reviewed image thumbnails, and clean idle compaction events.
pub fn parse_orca_history_detailed(
    page: &Value,
    claude_sidecar: Option<&ClaudeSidecar>,
    include_activity: bool,
) -> (Vec<Value>, Vec<Value>) {
    let mut items = Vec::new();
    let mut pending_prompts = Vec::new();
    let mut act = ActivityAccumulator::default();

    let flush_act = |items: &mut Vec<Value>, act: &mut ActivityAccumulator| {
        if include_activity {
            let taken = std::mem::take(act);
            if let Some(v) = taken.finish() {
                items.push(v);
            }
        }
    };

    let actionable_ids: HashSet<String> = page
        .get("actionablePromptIds")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let Some(entries) = page.get("items").and_then(|v| v.as_array()) else {
        return (items, pending_prompts);
    };
    let page_working = page.get("working").and_then(|v| v.as_bool()).unwrap_or(false);
    let turn_failed = crate::turns::latest_report(page).phase == crate::turns::TurnPhase::Failed;

    for entry in entries {
        let Some(body) = entry.get("body").and_then(|v| v.as_object()) else {
            continue;
        };
        let kind = body.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        let observed = entry.get("observedAt").and_then(|v| v.as_i64());
        let item_id = entry
            .get("itemId")
            .or_else(|| entry.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let revision = entry.get("revision").and_then(|v| v.as_i64()).unwrap_or(0);
        let failure_kind = entry
            .pointer("/body/failure/kind")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        // Agents that stop without a receipt leave this warning behind even though the turn ended
        if failure_kind == "cancelUnconfirmed" && !page_working {
            continue;
        }
        // Transient provider retries that recovered cleanly shouldn't clutter finished turns
        if failure_kind == "providerRetrying" && !page_working && !turn_failed {
            continue;
        }

        match kind {
            "turn" => {
                if body.get("state").and_then(|v| v.as_str()) == Some("interrupted") {
                    flush_act(&mut items, &mut act);
                    items.push(json!({
                        "type": "note",
                        "tone": "stopped",
                        "text": "",
                        "itemId": item_id,
                        "at": body.get("completedAt").and_then(|v| v.as_i64()).or(observed),
                    }));
                }
            }
            "tool-call" if include_activity => {
                let name = body
                    .get("name")
                    .or_else(|| body.get("toolName"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let input = body.get("input").unwrap_or(&Value::Null);
                let Some(tkind) = classify_tool_kind(name, input) else {
                    continue;
                };
                let state = body.get("state").and_then(|v| v.as_str()).unwrap_or("");
                let failed = matches!(state, "failed" | "error");
                let running = page_working
                    && matches!(state, "running" | "pending" | "in_progress" | "started");
                act.note_id_and_time(item_id, observed);
                if running {
                    act.running = true;
                }
                if failed {
                    act.failed += 1;
                }
                match tkind {
                    "command" => act.commands += 1,
                    "read" => act.reads += 1,
                    "edit" => act.edits += 1,
                    "search" => act.searches += 1,
                    "task_stop" => act.stopped_tasks += 1,
                    "agent" => act.agents += 1,
                    _ => act.other += 1,
                }

                let file_path = extract_tool_path(input);
                let basename = file_path.map(path_basename).unwrap_or_default();
                if tkind == "read" && !basename.is_empty() {
                    act.push_read_file(&basename);
                }

                let label = match tkind {
                    "command" => input
                        .get("description")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            let cmd = input
                                .get("command")
                                .and_then(|v| v.as_str())
                                .unwrap_or(name);
                            bare_command(cmd).to_string()
                        }),
                    "read" | "edit" => {
                        if !basename.is_empty() {
                            basename.clone()
                        } else {
                            name.to_string()
                        }
                    }
                    "search" => ["query", "pattern", "url"]
                        .iter()
                        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(name)
                        .to_string(),
                    _ => input
                        .get("description")
                        .or_else(|| input.get("prompt"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(name)
                        .to_string(),
                };
                act.push_step(tkind, name, &label, failed, running);

                // Extract reviewed image thumbnails (prefer Claude's embedded tool-result image so
                // thumbnails survive temp-folder cleanup; otherwise use local file path if it's an image).
                let call_id = body.get("callId").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(nid) = claude_sidecar
                    .and_then(|sc| (!call_id.is_empty()).then(|| sc.tool_image_sessions.get(call_id)).flatten())
                {
                    act.push_image(
                        format!("claude-tool-img:{nid}:{call_id}"),
                        if !basename.is_empty() { basename } else { "image".to_string() },
                    );
                } else if tkind == "read" {
                    if let Some(fp) = file_path {
                        if visuals::image_mime_for_path(Path::new(fp)).is_some() {
                            act.push_image(fp.to_string(), basename);
                        }
                    }
                }
            }
            "message" => {
                let role = body.get("role").and_then(|v| v.as_str()).unwrap_or("");
                if role == "user" && is_idle_system_command(body) {
                    continue;
                }
                if role == "reasoning" {
                    if !include_activity {
                        continue;
                    }
                    let is_narration = claude_sidecar.map_or(false, |sc| {
                        extract_claude_narration_key(item_id)
                            .map_or(false, |k| sc.narration_keys.contains(&k))
                    });
                    if !is_narration {
                        continue;
                    }
                    let mut texts = Vec::new();
                    if let Some(blocks) = body.get("blocks").and_then(|v| v.as_array()) {
                        for b in blocks {
                            if b.get("type").and_then(|v| v.as_str()) == Some("text") {
                                if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                                    if !t.trim().is_empty() {
                                        texts.push(t.trim().to_string());
                                    }
                                }
                            }
                        }
                    }
                    let joined = texts.join("\n\n").trim().to_string();
                    if joined.is_empty() {
                        continue;
                    }
                    flush_act(&mut items, &mut act);
                    items.push(json!({
                        "type": "progress",
                        "role": "progress",
                        "text": joined,
                        "itemId": item_id,
                        "at": observed,
                    }));
                    continue;
                }
                if role != "user" && role != "assistant" {
                    continue;
                }
                let mut texts = Vec::new();
                let mut images: Vec<Value> = Vec::new();
                let mut only_image_op = true;
                if let Some(blocks) = body.get("blocks").and_then(|v| v.as_array()) {
                    for b in blocks {
                        let btype = b.get("type").and_then(|v| v.as_str()).unwrap_or("");
                        match btype {
                            "text" => {
                                let is_img_op = b.get("presentation").and_then(|v| v.as_str())
                                    == Some("image-operation");
                                if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                                    if !t.trim().is_empty() {
                                        if !is_img_op {
                                            only_image_op = false;
                                        }
                                        texts.push(t.to_string());
                                    }
                                }
                            }
                            "image" | "image-ref" | "localImage" | "local_image" | "input_image" => {
                                let src = b
                                    .get("path")
                                    .or_else(|| b.get("url"))
                                    .or_else(|| b.get("image_url"))
                                    .or_else(|| b.get("src"))
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty());
                                if let Some(src) = src {
                                    let alt = b
                                        .get("alt")
                                        .or_else(|| b.get("label"))
                                        .or_else(|| b.get("name"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("");
                                    images.push(json!({ "src": src, "alt": alt }));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                // Fold Codex's bare "Viewed image" image-operation rows into the compact activity strip
                if include_activity && role == "assistant" && only_image_op && !images.is_empty() {
                    act.note_id_and_time(item_id, observed);
                    for im in images {
                        let src = im.get("src").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let base = path_basename(&src);
                        let alt = im
                            .get("alt")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| base.clone());
                        act.reads += 1;
                        if !base.is_empty() {
                            act.push_read_file(&base);
                        }
                        act.push_step("read", "image", &alt, false, false);
                        act.push_image(src, alt);
                    }
                    continue;
                }
                let joined = texts.join("\n\n").trim().to_string();
                if joined.is_empty() && images.is_empty() {
                    continue;
                }
                flush_act(&mut items, &mut act);
                let mut msg = json!({
                    "type": "message",
                    "role": role,
                    "text": joined,
                    "itemId": item_id,
                    "at": observed,
                });
                if !images.is_empty() {
                    msg["images"] = Value::Array(images);
                }
                items.push(msg);
            }
            "status" => {
                let tone = body.get("tone").and_then(|v| v.as_str()).unwrap_or("");
                let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
                let is_compaction = body.get("presentation").and_then(|v| v.as_str())
                    == Some("compaction")
                    || body.get("compaction").is_some();
                if is_compaction {
                    flush_act(&mut items, &mut act);
                    let comp = body.get("compaction").unwrap_or(&Value::Null);
                    items.push(json!({
                        "type": "compaction",
                        "idle": comp.get("idle").and_then(|v| v.as_bool()).unwrap_or(false),
                        "tokensBefore": comp.get("tokensBefore").and_then(|v| v.as_i64()),
                        "tokensAfter": comp.get("tokensAfter").and_then(|v| v.as_i64()),
                        "text": text.trim(),
                        "itemId": item_id,
                        "at": observed,
                    }));
                } else if let Some(sw) = body.get("harnessSwitch").and_then(|v| v.as_object()) {
                    flush_act(&mut items, &mut act);
                    items.push(json!({
                        "type": "switch",
                        "text": text,
                        "from": sw.get("fromAgent").and_then(|v| v.as_str()),
                        "to": sw.get("toAgent").and_then(|v| v.as_str()),
                        "at": observed,
                    }));
                } else if !text.trim().is_empty() {
                    flush_act(&mut items, &mut act);
                    items.push(json!({
                        "type": "note",
                        "tone": tone,
                        "failure": failure_kind,
                        "text": text.trim(),
                        "itemId": item_id,
                        "at": observed,
                    }));
                }
            }
            "error" | "notice" => {
                let text = body
                    .get("text")
                    .or_else(|| body.get("message"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if !text.is_empty() {
                    flush_act(&mut items, &mut act);
                    items.push(json!({
                        "type": "note",
                        "tone": if kind == "error" { "error" } else { "" },
                        "failure": failure_kind,
                        "text": text,
                        "itemId": item_id,
                        "at": observed,
                    }));
                }
            }
            "approval" | "question" => {
                let res_state = body
                    .get("resolution")
                    .and_then(|r| r.get("state"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let is_pending = res_state == "pending"
                    || (!item_id.is_empty() && actionable_ids.contains(item_id));
                if is_pending {
                    let mut opts = Vec::new();
                    if let Some(arr) = body.get("options").and_then(|v| v.as_array()) {
                        for o in arr {
                            if let Some(oid) = o.get("id").and_then(|v| v.as_str()) {
                                opts.push(json!({
                                    "id": oid,
                                    "label": o.get("label").and_then(|v| v.as_str()).unwrap_or(oid),
                                    "intent": o.get("intent").and_then(|v| v.as_str()),
                                }));
                            }
                        }
                    }
                    pending_prompts.push(json!({
                        "itemId": item_id,
                        "revision": revision,
                        "kind": kind,
                        "title": body
                            .get("title")
                            .or_else(|| body.get("question"))
                            .and_then(|v| v.as_str())
                            .unwrap_or(""),
                        "questions": if kind == "question" { prompt_questions(body) } else { Value::Null },
                        "description": body.get("description").and_then(|v| v.as_str()),
                        "toolName": body.get("toolName").and_then(|v| v.as_str()),
                        "detail": body.get("detail"),
                        "options": opts,
                        "at": observed,
                    }));
                }
            }
            _ => {}
        }
    }

    flush_act(&mut items, &mut act);
    (items, pending_prompts)
}

/// Every question the agent asked at once, each with its own choices. The answer must name them by ID.
fn prompt_questions(body: &serde_json::Map<String, Value>) -> Value {
    match body.get("questions").and_then(|v| v.as_array()).filter(|a| !a.is_empty()) {
        Some(all) => json!(all),
        None => json!([{
            "id": "",
            "question": body.get("question"),
            "options": body.get("options"),
            "multiSelect": false,
            "freeTextQuestionId": body.get("freeTextQuestionId"),
            "freeTextInput": body.get("freeTextInput"),
        }]),
    }
}

/// What a running agent is doing right now (its newest tool call), so a long quiet stretch still
/// shows life.
pub fn current_activity(page: &Value) -> Value {
    if !page.get("working").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Value::Null;
    }
    let last = page.get("items").and_then(|v| v.as_array()).and_then(|a| {
        a.iter().rev().map(|it| it.get("body").unwrap_or(&Value::Null)).find(|b| {
            matches!(b.get("kind").and_then(|v| v.as_str()), Some("tool-call" | "message"))
        })
    });
    let Some(body) = last.filter(|b| b.get("kind").and_then(|v| v.as_str()) == Some("tool-call")) else {
        return Value::Null;
    };
    let input = body.get("input").unwrap_or(&Value::Null);
    let detail = ["description", "command", "file_path", "path", "pattern", "query", "url"]
        .iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
        .unwrap_or("");
    json!({
        "tool": body.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        "detail": truncate_clean(bare_command(detail), 110),
    })
}

/// The command itself, without the shell program it is handed to.
fn bare_command(line: &str) -> &str {
    static SHELL: OnceLock<Regex> = OnceLock::new();
    let shell = SHELL.get_or_init(|| {
        Regex::new(r#"(?i)^\s*(?:"[^"]*[\\/])?(?:[^\s"]*[\\/])?(?:powershell|pwsh|cmd|bash|zsh|sh)(?:\.exe)?"?\s+(?:-(?:noprofile|noninteractive|nologo|login|executionpolicy\s+\S+)\s+)*(?:-command|-c|-lc|/c)\s+"#).unwrap()
    });
    let Some(head) = shell.find(line) else {
        return line;
    };
    let inner = line[head.end()..].trim();
    let quote = inner.chars().next().filter(|c| matches!(c, '"' | '\''));
    quote.and_then(|q| inner.strip_prefix(q)).map_or(inner, |x| x.strip_suffix(quote.unwrap()).unwrap_or(x))
}

fn activities() -> &'static Mutex<HashMap<String, Value>> {
    static ALL: OnceLock<Mutex<HashMap<String, Value>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

/// Keeps what a chat's agent is doing for the list of conversations, which does not read the chats.
pub fn note_activity(session_id: &str, activity: &Value) {
    let mut all = activities().lock();
    if activity.is_null() {
        all.remove(session_id);
    } else {
        all.insert(session_id.to_string(), activity.clone());
    }
}

pub fn known_activity(session_id: &str) -> Option<Value> {
    activities().lock().get(session_id).cloned()
}

/// Messages waiting behind the running turn, plus ones Orca handed back.
fn queued_messages(page: &Value) -> Vec<Value> {
    page.get("queuedMessages")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter(|q| q.get("state").and_then(|v| v.as_str()) != Some("returned"))
        .map(|q| {
            json!({
                "id": q.get("messageId"),
                "text": q.pointer("/body/blocks/0/text").and_then(|v| v.as_str()).unwrap_or(""),
            })
        })
        .collect()
}

pub fn count_messages(entries: &[Value]) -> usize {
    entries
        .iter()
        .filter(|it| {
            it.pointer("/body/kind").and_then(|v| v.as_str()) == Some("message")
                && matches!(
                    it.pointer("/body/role").and_then(|v| v.as_str()),
                    Some("user" | "assistant")
                )
        })
        .count()
}

/// A chat whose agent is at work.
#[derive(Debug, Clone, PartialEq)]
pub struct AtWork {
    pub agent: String,
    pub title: String,
}

/// What the open chats need and are doing.
#[derive(Default)]
pub struct LiveScan {
    pub prompts: Vec<Value>,
    /// By session ID
    pub at_work: HashMap<String, AtWork>,
}

/// Reads the open chats: requests waiting for the person, and who is at work on what. `None` when
/// Orca does not answer.
pub fn scan_live_chats() -> Option<LiveScan> {
    let (live_rows, err) = load_live_agents();
    if err.is_some() {
        return None;
    }
    let mut at_work = HashMap::new();
    let mut out = Vec::new();
    for row in live_rows.iter().take(16) {
        let Some(sid) = row.get("orcaSessionId").and_then(|v| v.as_str()) else {
            continue;
        };
        let state = row.get("state").and_then(|v| v.as_str()).unwrap_or("");
        // Check sessions that are working, waiting, or updated recently
        let updated = row.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
        let recent = now_ms() - updated < 30 * 60 * 1000;
        if state != "working" && state != "waiting" && !recent {
            continue;
        }
        let Ok(hist) = orca_rpc::runtime_rpc(
            "agentSession.history",
            json!({ "sessionId": sid, "direction": "tail", "limit": 20 }),
            3500,
        ) else {
            continue;
        };
        let page = hist.get("page").unwrap_or(&Value::Null);
        note_activity(sid, &current_activity(page));
        if page["working"] == json!(true) {
            let text = |key: &str| row.get(key).and_then(|v| v.as_str()).unwrap_or("");
            let agent = Some(text("agent")).filter(|a| !a.is_empty()).unwrap_or("codex").to_string();
            at_work.insert(sid.to_string(), AtWork { agent, title: truncate_clean(text("title"), 70) });
        }
        let has_actionable = page
            .get("actionablePromptIds")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        if !has_actionable {
            continue;
        }
        let (_, prompts) = parse_orca_history(page);
        let agent = row.get("agent").and_then(|v| v.as_str()).unwrap_or("codex");
        let title = row.get("title").and_then(|v| v.as_str()).unwrap_or("");
        for mut p in prompts {
            if let Some(obj) = p.as_object_mut() {
                obj.insert("sessionId".into(), json!(sid));
                obj.insert("id".into(), json!(format!("orca:{sid}")));
                obj.insert("agent".into(), json!(agent));
                obj.insert("agentName".into(), json!(agent_display_name(agent)));
                obj.insert("sessionTitle".into(), json!(truncate_clean(title, 70)));
            }
            out.push(p);
        }
    }
    Some(LiveScan { prompts: out, at_work })
}

pub fn parse_orca_session_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let sid = trimmed
        .strip_prefix("orca:")
        .ok_or_else(|| "Not a live Orca session".to_string())?
        .trim();
    if sid.len() != 36
        || !sid
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == '-')
    {
        return Err("Invalid session ID".to_string());
    }
    Ok(sid.to_string())
}

pub fn build_orca_detail(session_id: &str) -> Result<Value, String> {
    let (live_rows, live_error) = load_live_agents();
    let row = live_rows
        .iter()
        .find(|r| r.get("orcaSessionId").and_then(|v| v.as_str()) == Some(session_id))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let (records, tabs) = load_orca_session_records();
    let rec = records
        .get(session_id)
        .cloned()
        .unwrap_or_else(|| json!({}));

    if live_error.is_some() && rec.as_object().map_or(true, |o| o.is_empty()) && !tabs.iter().any(|t| t == session_id) {
        return Err(live_error.unwrap_or_else(|| "ORCA_NOT_RUNNING".to_string()));
    }

    let page = match orca_rpc::history_back_to(session_id, 12, 8_000, |entries| count_messages(entries) >= 60) {
        Ok(p) => p,
        Err(err) => {
            let lower = err.to_ascii_lowercase();
            let is_journal_closed = lower.contains("journal")
                && (lower.contains("closed") || lower.contains("replaced"));
            if !is_journal_closed {
                return Err(err);
            }
            // Brief retry for transient journal replacement, then fall back to cached history
            std::thread::sleep(Duration::from_millis(250));
            match orca_rpc::history_back_to(session_id, 12, 8_000, |entries| count_messages(entries) >= 60) {
                Ok(p) => p,
                Err(_) => orca_rpc::cached_history_page(session_id)
                    .unwrap_or_else(|| json!({ "items": [], "working": false, "hasOlder": false })),
            }
        }
    };
    let nids = native_ids(&rec);
    let claude_home = rec.pointer("/accountHome/path").and_then(|v| v.as_str());
    let claude_sidecar = visuals::load_claude_sidecar_for_ids(&nids, claude_home);
    let (items, pending_prompts) = parse_orca_history_detailed(
        &page,
        (!claude_sidecar.is_empty()).then_some(&claude_sidecar),
        true,
    );

    let options = orca_rpc::runtime_rpc(
        "agentSession.options",
        json!({ "sessionId": session_id }),
        6000,
    )
    .unwrap_or_else(|_| json!({}));

    let working = page
        .get("working")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let turn = crate::turns::latest_report(&page);
    let state = if !pending_prompts.is_empty() {
        "waiting".to_string()
    } else if working {
        "working".to_string()
    } else if turn.limit.is_some() {
        "limit".to_string()
    } else if turn.phase == crate::turns::TurnPhase::Failed {
        "error".to_string()
    } else {
        let s = row.get("state").and_then(|v| v.as_str()).unwrap_or("");
        if s.is_empty() || (s == "done" && items.is_empty() && rec.get("lastTurn").is_none()) {
            if items.is_empty() && rec.get("lastTurn").is_none() {
                "idle".into()
            } else {
                "done".into()
            }
        } else {
            s.to_string()
        }
    };

    let agent = row
        .get("agent")
        .or_else(|| rec.get("provider"))
        .and_then(|v| v.as_str())
        .unwrap_or("codex")
        .to_string();

    let mut switch_agents = Vec::new();
    for it in &items {
        if it.get("type").and_then(|v| v.as_str()) == Some("switch") {
            if let Some(f) = it.get("from").and_then(|v| v.as_str()) {
                switch_agents.push(f.to_string());
            }
            if let Some(t) = it.get("to").and_then(|v| v.as_str()) {
                switch_agents.push(t.to_string());
            }
        }
    }
    let agents_used = session_agents_used(&rec, &switch_agents, &agent);

    let mut title = live_title(&row, &rec);
    if title.is_empty() {
        if let Some(first_u) = items
            .iter()
            .find(|it| it.get("role").and_then(|v| v.as_str()) == Some("user"))
            .and_then(|it| it.get("text").and_then(|v| v.as_str()))
        {
            title = truncate_clean(first_u, 90);
        }
    }

    let mut updated = row
        .get("updatedAt")
        .or_else(|| rec.get("updatedAt"))
        .or_else(|| rec.get("createdAt"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if let Some(at) = rec
        .get("lastTurn")
        .and_then(|t| t.get("at"))
        .and_then(|v| v.as_i64())
    {
        updated = updated.max(at);
    }
    if let Some(at) = items
        .last()
        .and_then(|it| it.get("at"))
        .and_then(|v| v.as_i64())
    {
        updated = updated.max(at);
    }

    let (ws_label, ws_full) = workspace_from_record(&rec);
    let workspace = row
        .get("workspace")
        .or_else(|| row.get("repo"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| if ws_label.is_empty() { "~".into() } else { ws_label });

    let current_opts = options.get("current").unwrap_or(&Value::Null);
    let current_model = current_opts
        .get("model")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let current_effort = current_opts
        .get("effort")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let permission_mode = current_opts
        .get("permissionMode")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let context_usage = options
        .get("contextUsage")
        .and_then(|c| c.get("current"))
        .and_then(|c| c.get("used"))
        .and_then(|u| {
            let used = u.get("usedTokens").and_then(|v| v.as_i64())?;
            let win = u.get("windowTokens").and_then(|v| v.as_i64())?;
            if win <= 0 {
                return None;
            }
            let pct = u
                .get("percentage")
                .and_then(|v| v.as_f64())
                .unwrap_or_else(|| (100.0 * used as f64 / win as f64).round());
            Some(json!({
                "usedTokens": used,
                "windowTokens": win,
                "percentage": pct,
            }))
        });

    Ok(json!({
        "id": format!("orca:{session_id}"),
        "sessionId": session_id,
        "source": "orca",
        "agent": agent,
        "agentName": agent_display_name(&agent),
        "monogram": agent_monogram(&agent),
        "agentsUsed": agents_used,
        "live": true,
        "readOnly": false,
        "title": title,
        "updatedAt": updated,
        "workspace": workspace,
        "workspacePath": ws_full,
        "state": state,
        "working": working,
        "model": current_model,
        "effort": current_effort,
        "permissionMode": permission_mode,
        "contextUsage": context_usage,
        "items": items,
        "hasOlder": page.get("hasOlder").and_then(|v| v.as_bool()).unwrap_or(false),
        "activity": current_activity(&page),
        "queuedMessages": queued_messages(&page),
        "limitResetsAt": turn.limit.as_ref().and_then(|l| l.resets_at),
        "pendingPrompts": pending_prompts,
        "autoContinue": crate::auto_continue::get_rule(session_id),
    }))
}

fn resolve_worktree_selector(path_selector: &str) -> Option<String> {
    let res = orca_rpc::run_orca_json(
        &[
            "worktree".into(),
            "show".into(),
            "--worktree".into(),
            path_selector.to_string(),
            "--json".into(),
        ],
        10,
    )
    .and_then(orca_rpc::unwrap_cli_result)
    .ok()?;
    let wt = res.get("worktree")?;
    if let Some(addr) = wt
        .get("address")
        .and_then(|a| a.get("worktree"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        return Some(addr.to_string());
    }
    if let Some(id) = wt
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        return Some(format!("id:{id}"));
    }
    Some(path_selector.to_string())
}

/// Ensures `ws_path` exists on disk and is registered inside Orca (auto-adding it as `git` or
/// `folder` if needed), returning the verified `--worktree` selector ready for `agent launch`.
pub fn ensure_orca_workspace(ws_path: &Path) -> Result<String, String> {
    if !ws_path.is_dir() {
        return Err("WORKSPACE_NOT_FOUND".to_string());
    }
    let clean = paths::clean_windows_path(ws_path);
    let clean_str = clean.to_string_lossy().to_string();
    let path_selector = format!("path:{clean_str}");

    if let Some(sel) = resolve_worktree_selector(&path_selector) {
        return Ok(sel);
    }

    // Not yet registered in Orca — register automatically (git repo if `.git` exists, else folder)
    let is_git = clean.join(".git").exists();
    let first_kind = if is_git { "git" } else { "folder" };
    let add_res = orca_rpc::run_orca_json(
        &[
            "repo".into(),
            "add".into(),
            "--path".into(),
            clean_str.clone(),
            "--kind".into(),
            first_kind.into(),
            "--json".into(),
        ],
        18,
    )
    .and_then(orca_rpc::unwrap_cli_result);

    let add_ok = match add_res {
        Ok(_) => Ok(()),
        Err(ref e) if is_git => {
            // Fallback to plain folder workspace if git repo detection rejected a nested/partial .git
            orca_rpc::run_orca_json(
                &[
                    "repo".into(),
                    "add".into(),
                    "--path".into(),
                    clean_str.clone(),
                    "--kind".into(),
                    "folder".into(),
                    "--json".into(),
                ],
                18,
            )
            .and_then(orca_rpc::unwrap_cli_result)
            .map(|_| ())
            .map_err(|_| e.clone())
        }
        Err(e) => Err(e),
    };

    if let Err(err) = add_ok {
        let low = err.to_ascii_lowercase();
        if !low.contains("already") {
            return Err(format!("WORKSPACE_REGISTER_FAILED: {err}"));
        }
    }

    // Orca indexes newly added worktrees asynchronously (~300-700ms) — poll briefly until ready
    for _ in 0..14 {
        if let Some(sel) = resolve_worktree_selector(&path_selector) {
            return Ok(sel);
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    Ok(path_selector)
}

fn resolve_default_model_id(agent: &str) -> Option<String> {
    let cat = get_agent_models(agent, false);
    let models = cat.get("models").and_then(|v| v.as_array())?;
    models
        .iter()
        .find(|m| m.get("isDefault").and_then(|v| v.as_bool()) == Some(true))
        .or_else(|| models.first())
        .and_then(|m| m.get("id").and_then(|v| v.as_str()))
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

/// Applies a model or effort; `false` means the agent refused it and keeps its current one.
fn set_session_option_with_retry(sid: &str, key: &str, value: Value) -> bool {
    if orca_rpc::set_session_option(sid, key, value.clone()).is_ok() {
        return true;
    }
    std::thread::sleep(Duration::from_millis(450));
    orca_rpc::set_session_option(sid, key, value).is_ok()
}

/// A slow `orca status` must not block work, so a live connection counts as running.
fn require_orca() -> Result<(), String> {
    let is_running =
        |s: &Value| s.get("running").and_then(|v| v.as_bool()) == Some(true);
    if is_running(&get_status(false)) || orca_rpc::runtime_rpc("agent.list", json!({}), 4_000).is_ok() {
        return Ok(());
    }
    Err("ORCA_NOT_RUNNING".to_string())
}

fn prefers_post_launch_options(agent: &str) -> bool {
    matches!(agent, "opencode2" | "opencode" | "antigravity")
}

fn is_launch_option_rejection(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    [
        "does not support effort",
        "cannot apply the requested launch preferences",
        "does not support launch-time model selection",
        "does not support --model",
    ]
    .iter()
    .any(|needle| low.contains(needle))
}

/// Opens an empty chat with the chosen model, then posts the first message under `message_id`.
pub fn launch_orca_session(
    agent: &str,
    workspace: Option<&str>,
    prompt: &str,
    model: Option<&str>,
    effort: Option<&str>,
    message_id: &str,
) -> Result<Value, String> {
    let prompt_clean = prompt.trim();
    if prompt_clean.is_empty() {
        return Err("EMPTY_PROMPT".to_string());
    }
    require_orca()?;
    let _ = crate::orca_control::heal_agent_paths_live();
    if agent == "claude" && claude_needs_signin(&get_accounts(false)) {
        return Err("CLAUDE_SIGNIN_REQUIRED".to_string());
    }

    let ws_raw = match workspace.filter(|s| !s.trim().is_empty()) {
        Some(w) => paths::expand_workspace_path(w),
        None => paths::home_dir(),
    };
    let ws_path = paths::clean_windows_path(&ws_raw);
    let ws_arg = ensure_orca_workspace(&ws_path)?;

    let explicit_model: Option<String> = model
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let effort_clean = effort.map(|s| s.trim()).filter(|s| !s.is_empty());

    let base_args: Vec<String> = vec![
        "agent".into(),
        "launch".into(),
        "--agent".into(),
        agent.to_string(),
        "--worktree".into(),
        ws_arg,
        "--surface".into(),
        "chat".into(),
        "--json".into(),
    ];

    // OpenCode refuses `--model` at launch, and Orca CLI's static validator for Antigravity
    // lags behind the live ACP catalog (e.g. rejecting `xhigh`). Setting options on the
    // created chat applies them against the live provider session instead.
    let mut options_after = prefers_post_launch_options(agent);
    let launch_model = if !options_after {
        // Orca CLI requires `--model` whenever `--effort` is passed at launch
        explicit_model
            .clone()
            .or_else(|| effort_clean.and_then(|_| resolve_default_model_id(agent)))
    } else {
        None
    };

    let mut launch_args = base_args.clone();
    if let Some(ref m) = launch_model {
        launch_args.extend(["--model".into(), m.clone()]);
        if let Some(e) = effort_clean {
            launch_args.extend(["--effort".into(), e.to_string()]);
        }
    }

    let res = match orca_rpc::run_orca_json(&launch_args, 50).and_then(orca_rpc::unwrap_cli_result) {
        Ok(v) => v,
        Err(err) if launch_model.is_some() && is_launch_option_rejection(&err) => {
            // Orca CLI's static validator rejected a model/effort that the live catalog offered;
            // open the chat cleanly and apply the user's choices via session options instead.
            options_after = true;
            orca_rpc::run_orca_json(&base_args, 50).and_then(orca_rpc::unwrap_cli_result)?
        }
        Err(err) => return Err(err),
    };
    let sid = res
        .pointer("/outcome/sessionId")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            res.pointer("/receipt/detail")
                .and_then(|v| v.as_str())
                .unwrap_or("Orca did not return a session ID")
                .to_string()
        })?
        .to_string();

    let mut warnings: Vec<&str> = Vec::new();
    if options_after {
        if let Some(ref m) = explicit_model {
            if !set_session_option_with_retry(&sid, "model", json!(m)) {
                warnings.push("MODEL_NOT_APPLIED");
            }
        }
    }
    if options_after || launch_model.is_none() {
        if let Some(e) = effort_clean {
            if !set_session_option_with_retry(&sid, "effort", json!(e)) {
                warnings.push("EFFORT_NOT_APPLIED");
            }
        }
    }
    orca_rpc::send_text(&sid, agent, message_id, prompt_clean)?;

    crate::prefs::remember_workspace(&ws_path.to_string_lossy());
    Ok(json!({
        "ok": true,
        "id": format!("orca:{sid}"),
        "sessionId": sid,
        "messageId": message_id,
        "agent": agent,
        "warnings": warnings,
        "workspace": paths::path_label(&ws_path.to_string_lossy()),
        "workspacePath": ws_path.to_string_lossy().to_string(),
    }))
}

pub fn send_orca_message(
    raw_id: &str,
    text: &str,
    target_agent: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    message_id: &str,
) -> Result<Value, String> {
    let sid = parse_orca_session_id(raw_id)?;
    let text_clean = text.trim();
    if text_clean.is_empty() {
        return Err("EMPTY_PROMPT".to_string());
    }
    require_orca()?;
    let _ = crate::orca_control::heal_agent_paths_live();

    let (live_rows, _) = load_live_agents();
    let row = live_rows
        .iter()
        .find(|r| r.get("orcaSessionId").and_then(|v| v.as_str()) == Some(sid.as_str()));
    let (records, _) = load_orca_session_records();
    let current_agent = row
        .and_then(|r| r.get("agent"))
        .or_else(|| records.get(&sid).and_then(|r| r.get("provider")))
        .and_then(|v| v.as_str())
        .or(target_agent)
        .unwrap_or("codex")
        .to_string();
    let desired_agent = target_agent
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&current_agent);

    if desired_agent == "claude" && claude_needs_signin(&get_accounts(false)) {
        return Err("CLAUDE_SIGNIN_REQUIRED".to_string());
    }

    let mut effective_model: Option<String> = model
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let effort_clean = effort.map(|s| s.trim()).filter(|s| !s.is_empty());

    let mut warnings: Vec<&str> = Vec::new();
    let switching = desired_agent != current_agent;
    if switching {
        if effort_clean.is_some() && effective_model.is_none() {
            effective_model = resolve_default_model_id(desired_agent);
        }
        orca_rpc::set_target_selection(&sid, desired_agent, effective_model.as_deref(), effort_clean)?;
    } else if effective_model.is_some() || effort_clean.is_some() {
        // Only touch options that differ from what the chat already uses
        let current = orca_rpc::runtime_rpc("agentSession.options", json!({ "sessionId": sid }), 4000)
            .ok()
            .and_then(|o| o.get("current").cloned())
            .unwrap_or(Value::Null);
        let wanted = [
            ("model", effective_model.as_deref(), "MODEL_NOT_APPLIED"),
            ("effort", effort_clean, "EFFORT_NOT_APPLIED"),
        ];
        for (key, value, warning) in wanted {
            let Some(v) = value else { continue };
            if current.get(key).and_then(|c| c.as_str()) != Some(v)
                && !set_session_option_with_retry(&sid, key, json!(v))
            {
                warnings.push(warning);
            }
        }
    }

    // If the session is paused waiting on a multiple-choice question (not a permission approval),
    // sending a regular reply would otherwise deadlock in the queue behind the unanswered question.
    let is_busy_or_waiting = row
        .and_then(|r| r.get("state"))
        .and_then(|v| v.as_str())
        .is_some_and(|s| matches!(s, "working" | "waiting"));
    if is_busy_or_waiting {
        if let Ok(page) = orca_rpc::history_page(&sid, 20, 4_000) {
            let (_, prompts) = parse_orca_history(&page);
            let has_question = prompts.iter().any(|p| p["kind"] == "question");
            let has_approval = prompts.iter().any(|p| p["kind"] == "approval");
            if has_question && !has_approval {
                let _ = orca_rpc::stop_session(&sid);
            }
        }
    }

    orca_rpc::send_text(&sid, &current_agent, message_id, text_clean)?;

    Ok(json!({
        "ok": true,
        "id": format!("orca:{sid}"),
        "sessionId": sid,
        "messageId": message_id,
        "agent": desired_agent,
        "warnings": warnings,
        "switchedFrom": if switching { json!(current_agent) } else { Value::Null },
    }))
}

fn format_question_answers_text(
    prompt: Option<&Value>,
    option_id: Option<&str>,
    answers: Option<&Value>,
) -> String {
    let questions = prompt
        .and_then(|p| p.get("questions"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let top_options = prompt
        .and_then(|p| p.get("options"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let resolve_label = |qid: &str, oid: &str| -> String {
        for q in &questions {
            let matches_q = qid.is_empty()
                || q.get("id").and_then(|v| v.as_str()).unwrap_or("") == qid;
            if matches_q {
                if let Some(opts) = q.get("options").and_then(|v| v.as_array()) {
                    if let Some(found) = opts.iter().find(|o| o.get("id").and_then(|v| v.as_str()) == Some(oid)) {
                        if let Some(lbl) = found.get("label").and_then(|v| v.as_str()) {
                            let clean = lbl.trim();
                            if !clean.is_empty() {
                                return clean.to_string();
                            }
                        }
                    }
                }
            }
        }
        if let Some(found) = top_options.iter().find(|o| o.get("id").and_then(|v| v.as_str()) == Some(oid)) {
            if let Some(lbl) = found.get("label").and_then(|v| v.as_str()) {
                let clean = lbl.trim();
                if !clean.is_empty() {
                    return clean.to_string();
                }
            }
        }
        oid.trim().to_string()
    };

    let question_text = |qid: &str| -> String {
        questions
            .iter()
            .find(|q| q.get("id").and_then(|v| v.as_str()).unwrap_or("") == qid)
            .and_then(|q| q.get("question").or_else(|| q.get("header")).and_then(|v| v.as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("")
            .to_string()
    };

    let mut lines: Vec<(String, String)> = Vec::new();
    if let Some(arr) = answers.and_then(|v| v.as_array()) {
        for entry in arr {
            let qid = entry.get("questionId").and_then(|v| v.as_str()).unwrap_or("");
            let mut parts: Vec<String> = entry
                .get("optionIds")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .map(|oid| resolve_label(qid, oid))
                .filter(|s| !s.is_empty())
                .collect();
            if let Some(other) = entry.get("other").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                parts.push(other.to_string());
            }
            if !parts.is_empty() {
                lines.push((question_text(qid), parts.join(" — ")));
            }
        }
    } else if let Some(map) = answers.and_then(|v| v.as_object()) {
        // Mobile sends `{ questionId: "optId" | ["opt1", ...] }`
        let ordered_qids: Vec<String> = if !questions.is_empty() {
            let mut ids: Vec<String> = questions
                .iter()
                .filter_map(|q| q.get("id").and_then(|v| v.as_str()).map(str::to_string))
                .filter(|id| map.contains_key(id))
                .collect();
            for k in map.keys() {
                if !ids.contains(k) {
                    ids.push(k.clone());
                }
            }
            ids
        } else {
            map.keys().cloned().collect()
        };
        for qid in ordered_qids {
            let Some(val) = map.get(&qid) else { continue };
            let mut parts = Vec::new();
            if let Some(s) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                parts.push(resolve_label(&qid, s));
            } else if let Some(arr) = val.as_array() {
                for item in arr {
                    if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        parts.push(resolve_label(&qid, s));
                    }
                }
            }
            if !parts.is_empty() {
                lines.push((question_text(&qid), parts.join(" — ")));
            }
        }
    } else if let Some(oid) = option_id.map(str::trim).filter(|s| !s.is_empty()) {
        let qtext = questions
            .first()
            .and_then(|q| q.get("question").and_then(|v| v.as_str()))
            .unwrap_or("")
            .trim()
            .to_string();
        lines.push((qtext, resolve_label("", oid)));
    }

    if lines.is_empty() {
        return String::new();
    }
    if lines.len() == 1 && lines[0].0.is_empty() {
        return lines[0].1.clone();
    }
    lines
        .into_iter()
        .map(|(q, a)| if q.is_empty() { a } else { format!("- {q}\n  {a}") })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Answers an agent question prompt via Orca's native RPC first. If Orca restricts prompt RPCs to
/// its own UI (for any agent), cleanly cancels the waiting question prompt and sends the user's
/// chosen answers as a regular chat message. Never used for permission approvals.
pub fn answer_question_or_fallback(
    session_id: &str,
    item_id: &str,
    revision: i64,
    option_id: Option<&str>,
    answers: Option<Value>,
) -> Result<Value, String> {
    match orca_rpc::respond_to_question(session_id, item_id, revision, option_id, answers.clone()) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(err) if !orca_rpc::is_orca_desktop_only_prompt_error(&err) => Err(err),
        Err(err) => {
            let page = orca_rpc::history_page(session_id, 40, 6_000).map_err(|_| err.clone())?;
            let (_, prompts) = parse_orca_history(&page);
            let matched = prompts
                .iter()
                .find(|p| p.get("itemId").and_then(|v| v.as_str()) == Some(item_id))
                .or_else(|| prompts.iter().find(|p| p["kind"] == "question"));
            if let Some(p) = matched {
                if p.get("kind").and_then(|v| v.as_str()) != Some("question") {
                    return Err("ORCA_PROMPT_DESKTOP_ONLY".to_string());
                }
            }
            let reply = format_question_answers_text(matched, option_id, answers.as_ref());
            if reply.trim().is_empty() {
                return Err("EMPTY_PROMPT".to_string());
            }
            let _ = orca_rpc::stop_session(session_id);
            orca_rpc::send_text(session_id, "codex", &orca_rpc::new_operation_id(), &reply)?;
            Ok(json!({ "ok": true, "deliveredAsMessage": true }))
        }
    }
}

// ---------------------------------------------------------------------------
// Read-only Local Archives (Codex / Claude / OpenCode / Antigravity)
// ---------------------------------------------------------------------------

fn file_mtime_ms(path: &Path) -> i64 {
    path.metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(now_ms)
}

fn read_head_lines(path: &Path, max_bytes: usize) -> Vec<String> {
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let mut buf = vec![0u8; max_bytes];
    let Ok(n) = f.read(&mut buf) else {
        return Vec::new();
    };
    buf.truncate(n);
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    if n >= max_bytes && !text.ends_with('\n') && !lines.is_empty() {
        lines.pop();
    }
    lines
}

fn read_tail_lines(path: &Path, max_bytes: u64) -> Vec<String> {
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    if size > max_bytes {
        let _ = f.seek(SeekFrom::Start(size - max_bytes));
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    if size > max_bytes && !lines.is_empty() {
        lines.remove(0);
    }
    lines
}

fn content_text(val: Option<&Value>) -> String {
    match val {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => {
            let mut parts = Vec::new();
            for item in arr {
                let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if matches!(kind, "input_text" | "output_text" | "text") {
                    if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            parts.push(t.to_string());
                        }
                    }
                }
            }
            parts.join("\n")
        }
        _ => String::new(),
    }
}

fn is_real_prompt(text: &str) -> bool {
    let v = text.trim();
    if v.len() < 2 {
        return false;
    }
    let low = v.to_ascii_lowercase();
    let skip_prefixes = [
        "# agents.md",
        "<environment_context>",
        "<user_instructions>",
        "# instructions",
        "<permissions instructions>",
        "<collaboration_mode>",
    ];
    if skip_prefixes.iter().any(|p| low.starts_with(p)) {
        return false;
    }
    if low.chars().take(200).collect::<String>().contains("<environment_context>") {
        return false;
    }
    true
}

fn clean_prompt_title(text: &str) -> String {
    let s = text
        .trim()
        .trim_start_matches('>')
        .trim_start_matches('-')
        .trim_start_matches('*')
        .trim();
    truncate_clean(s, 100)
}

/// The newest transcripts in `dir` and up to `depth` levels of folders below it.
fn collect_recent_jsonl_in(dir: &Path, depth: usize, limit: usize) -> Vec<PathBuf> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut files = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), depth)];
    while let Some((cur, left)) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&cur) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    if left > 0 {
                        stack.push((p, left - 1));
                    }
                } else if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    files.push((file_mtime_ms(&p), p));
                }
            }
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().take(limit).map(|(_, p)| p).collect()
}

fn is_codex_subagent_meta(payload: &Value) -> bool {
    if let Some(src) = payload.get("source") {
        if src.as_object().is_some_and(|o| o.contains_key("subagent")) {
            return true;
        }
        if src
            .as_str()
            .is_some_and(|s| s.to_ascii_lowercase().contains("subagent"))
        {
            return true;
        }
    }
    if payload
        .get("agent_role")
        .or_else(|| payload.get("agent_nickname"))
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty())
    {
        return true;
    }
    false
}

fn load_codex_archives() -> Vec<Value> {
    let base = paths::codex_sessions_dir();
    let mut items = Vec::new();
    // Scan a wider window so skipped subagent/empty rollouts never crowd out real user chats.
    for path in collect_recent_jsonl_in(&base, 3, 80) {
        if items.len() >= 18 {
            break;
        }
        let mut title = String::new();
        let mut cwd = String::new();
        let mut seen_meta = false;
        let mut is_subagent = false;
        let mut has_user_msg = false;

        for line in read_head_lines(&path, 900_000) {
            let Ok(obj) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let t = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let payload = obj.get("payload").unwrap_or(&Value::Null);
            if t == "session_meta" {
                // Only trust the FIRST session_meta: forked subagents replay the parent's vscode meta later.
                if !seen_meta {
                    seen_meta = true;
                    if is_codex_subagent_meta(payload) {
                        is_subagent = true;
                        break;
                    }
                    if let Some(c) = payload.get("cwd").and_then(|v| v.as_str()) {
                        cwd = c.to_string();
                    }
                }
            } else if t == "response_item"
                && payload.get("type").and_then(|v| v.as_str()) == Some("message")
                && payload.get("role").and_then(|v| v.as_str()) == Some("user")
            {
                let txt = content_text(payload.get("content"));
                if is_real_prompt(&txt) {
                    has_user_msg = true;
                    title = clean_prompt_title(&txt);
                    break;
                }
            }
        }
        if is_subagent || !has_user_msg {
            continue;
        }
        let info = crate::codex_direct::inspect_rollout_path(&path);
        if !info.cwd.is_empty() {
            cwd = info.cwd.clone();
        }
        let last_seen = if info.last_updated_ms > 0 {
            info.last_updated_ms
        } else {
            file_mtime_ms(&path)
        };
        if title.is_empty() {
            title = path
                .file_stem()
                .map(|s| s.to_string_lossy().replace("rollout-", ""))
                .unwrap_or_else(|| "Codex".into());
        }
        let rel = path
            .strip_prefix(&base)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.file_name().unwrap_or_default().to_string_lossy().to_string());
        let id = format!("codex:{rel}");
        let (state, working, resume_at, limit_resets_at) =
            crate::codex_direct::effective_status(&id, &info);
        items.push(json!({
            "id": id,
            "sessionId": id,
            "source": "codex",
            "directCodex": true,
            "agent": "codex",
            "agentName": "Codex",
            "monogram": "CX",
            "live": true,
            "readOnly": false,
            "title": title,
            "updatedAt": last_seen,
            "workspace": paths::path_label(&cwd),
            "workspacePath": cwd,
            "model": info.model,
            "effort": info.effort,
            "working": working,
            "activity": if working { info.current_activity.clone() } else { None },
            "state": state,
            "resumeAt": resume_at,
            "limitResetsAt": limit_resets_at,
        }));
    }
    items
}

fn claude_project_label(path: &Path) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"-Downloads-(.+)$").unwrap());
    let name = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let cleaned = re
        .captures(&name)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or(name);
    cleaned.replace('-', " ").trim().to_string()
}

fn claude_last_message_ms(path: &Path) -> Option<i64> {
    for line in read_tail_lines(path, 65_536).into_iter().rev() {
        let Ok(obj) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let tp = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if matches!(tp, "user" | "assistant" | "last-prompt") {
            if let Some(ts) = parse_rfc3339_ms(obj.get("timestamp").and_then(|v| v.as_str())) {
                return Some(ts);
            }
        }
    }
    None
}

fn load_claude_archives() -> Vec<Value> {
    let base = paths::claude_projects_dir();
    let mut items = Vec::new();
    // A chat sits right in its project's folder; deeper files belong to the helpers it started
    for path in collect_recent_jsonl_in(&base, 1, 50) {
        if items.len() >= 18 {
            break;
        }
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("agent-"))
        {
            continue;
        }
        let mut title = String::new();
        let mut first_prompt = String::new();
        let mut last_prompt = String::new();
        let mut saw_sidechain = false;
        let mut saw_main_message = false;

        for line in read_head_lines(&path, 800_000) {
            let Ok(obj) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if obj.get("isSidechain").and_then(|v| v.as_bool()) == Some(true) {
                saw_sidechain = true;
                continue;
            }
            match obj.get("type").and_then(|v| v.as_str()).unwrap_or("") {
                "custom-title" => {
                    if let Some(t) = obj.get("customTitle").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            title = truncate_clean(t, 100);
                        }
                    }
                }
                "last-prompt" => {
                    if let Some(t) = obj.get("lastPrompt").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            last_prompt = t.to_string();
                            saw_main_message = true;
                        }
                    }
                }
                "user" if obj.get("isMeta").and_then(|v| v.as_bool()) != Some(true) => {
                    let txt = content_text(obj.get("message").and_then(|m| m.get("content")));
                    if is_real_prompt(&txt) {
                        saw_main_message = true;
                        if first_prompt.is_empty() {
                            first_prompt = txt;
                        }
                    }
                }
                "assistant" => {
                    saw_main_message = true;
                }
                _ => {}
            }
        }
        // Skip sidechain-only helper transcripts and completely empty sessions
        if !saw_main_message && (saw_sidechain || title.is_empty()) {
            continue;
        }
        if title.is_empty() {
            title = if !last_prompt.is_empty() {
                clean_prompt_title(&last_prompt)
            } else {
                clean_prompt_title(&first_prompt)
            };
        }
        if title.is_empty() {
            let proj = claude_project_label(&path);
            title = if proj.is_empty() { "Claude".into() } else { proj };
        }
        let last_seen = claude_last_message_ms(&path).unwrap_or_else(|| file_mtime_ms(&path));
        let mut rel = path
            .strip_prefix(&base)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if let Some(s) = rel.strip_suffix(".jsonl") {
            rel = s.to_string();
        }
        items.push(json!({
            "id": format!("claude:{rel}"),
            "source": "claude",
            "agent": "claude",
            "agentName": "Claude",
            "monogram": "CL",
            "live": false,
            "readOnly": true,
            "title": title,
            "updatedAt": last_seen,
            "workspace": claude_project_label(&path),
            "workspacePath": "",
            "state": "archive",
        }));
    }
    items
}

fn load_opencode_archives() -> Vec<Value> {
    let db = paths::opencode_db();
    let Ok(con) = SqliteConn::open_readonly(&db) else {
        return Vec::new();
    };
    let rows = con
        .query(
            "select id, title, time_updated, directory from session_v2 \
             where parent_id is null and time_archived is null \
               and (exists (select 1 from session_message m where m.session_id = session_v2.id) \
                 or exists (select 1 from message m where m.session_id = session_v2.id)) \
             order by time_updated desc limit 18",
            &[],
        )
        .or_else(|_| {
            con.query(
                "select id, title, time_updated, directory from session_v2 \
                 where parent_id is null and time_archived is null \
                   and trim(coalesce(title, '')) != '' \
                 order by time_updated desc limit 18",
                &[],
            )
        });
    let Ok(rows) = rows else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for r in rows {
        let id = r.first().and_then(|v| v.as_str()).unwrap_or("");
        if id.is_empty() {
            continue;
        }
        let raw_title = r.get(1).and_then(|v| v.as_str()).unwrap_or("");
        let title = if raw_title.trim().is_empty()
            || raw_title.to_ascii_lowercase().starts_with("new session -")
        {
            "OpenCode".to_string()
        } else {
            truncate_clean(raw_title, 100)
        };
        let updated = r.get(2).and_then(|v| v.as_i64()).unwrap_or(0);
        let dir = r.get(3).and_then(|v| v.as_str()).unwrap_or("");
        items.push(json!({
            "id": format!("opencode:{id}"),
            "source": "opencode",
            "agent": "opencode2",
            "agentName": "OpenCode",
            "monogram": "OC",
            "live": false,
            "readOnly": true,
            "title": title,
            "updatedAt": updated,
            "workspace": paths::path_label(dir),
            "workspacePath": dir,
            "state": "archive",
        }));
    }
    items
}

fn load_antigravity_archives() -> Vec<Value> {
    let db = paths::antigravity_db();
    let Ok(con) = SqliteConn::open_readonly(&db) else {
        return Vec::new();
    };
    let Ok(rows) = con.query(
        "select conversation_id, title, preview, step_count, last_modified_time, workspace_uris, status from conversation_summaries where title != '' and step_count > 0 and (parent_conversation_id is null or parent_conversation_id = '') order by last_modified_time desc limit 14",
        &[],
    ) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for r in rows {
        let cid = r.first().and_then(|v| v.as_str()).unwrap_or("");
        if cid.is_empty() {
            continue;
        }
        let title = truncate_clean(r.get(1).and_then(|v| v.as_str()).unwrap_or(""), 100);
        let preview = truncate_clean(r.get(2).and_then(|v| v.as_str()).unwrap_or(""), 160);
        let steps = r.get(3).and_then(|v| v.as_i64()).unwrap_or(0);
        let ts_raw = r.get(4).and_then(|v| v.as_str()).unwrap_or("");
        let updated = chrono::DateTime::parse_from_rfc3339(ts_raw)
            .ok()
            .map(|d| d.timestamp_millis())
            .unwrap_or(0);
        let ws_uris = r.get(5).and_then(|v| v.as_str()).unwrap_or("");
        let ws_raw = serde_json::from_str::<Value>(ws_uris)
            .ok()
            .and_then(|v| v.as_array()?.first()?.as_str().map(|s| s.to_string()))
            .unwrap_or_default();
        let running = r.get(6).and_then(|v| v.as_str()) == Some("CASCADE_RUN_STATUS_RUNNING");
        items.push(json!({
            "id": format!("antigravity:{cid}"),
            "source": "antigravity",
            "agent": "antigravity",
            "agentName": "Antigravity",
            "monogram": "AG",
            "live": false,
            "readOnly": true,
            "title": title,
            "updatedAt": updated,
            "workspace": paths::path_label(&ws_raw),
            "workspacePath": ws_raw,
            "lastMessage": preview,
            "stepCount": steps,
            "running": running,
            "state": if running { "working" } else { "archive" },
        }));
    }
    items
}

pub fn invalidate_archives_cache() {
    orca_rpc::cache_invalidate("archives:all");
}

pub fn get_archives(force: bool) -> Value {
    cache_get_or_load("archives:all", Duration::from_secs(30), force, || {
        let mut items = Vec::new();
        items.extend(load_codex_archives());
        items.extend(load_claude_archives());
        items.extend(load_opencode_archives());
        items.extend(load_antigravity_archives());
        items.sort_by(|a, b| {
            let ua = a.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            let ub = b.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            ub.cmp(&ua)
        });
        json!({ "items": items })
    })
}

/// Returns combined deduplicated list: Rooms + Live Orca Sessions + Archives
/// (hiding internal sessions owned by Rooms and archive duplicates of live Orca/Room sessions!).
pub fn get_all_sessions(force: bool) -> Value {
    let (orca_raw, orca_error) = load_orca_sessions();
    let rooms = crate::rooms::list_rooms_summary();
    let room_sids = crate::rooms::all_room_orca_session_ids();
    let room_titles = crate::rooms::all_room_titles();

    let native: Vec<String> = orca_raw
        .iter()
        .flat_map(|it| it["nativeIds"].as_array().into_iter().flatten())
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();

    // Hide individual Orca sessions that belong to a Multi-Agent Room
    let orca_items: Vec<Value> = orca_raw
        .into_iter()
        .filter(|it| {
            let sid = it.get("sessionId").and_then(|v| v.as_str()).unwrap_or("");
            !room_sids.contains(sid)
        })
        .collect();

    let arch_val = get_archives(force);
    let arch_raw = arch_val
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    // Deduplicate archive items that mirror an already-listed live Orca session or internal Room prompt
    // (title, first and last moment); an earlier agent's file ends somewhere inside the chat's life
    let mut live_sigs: Vec<(String, i64, i64)> = orca_items
        .iter()
        .map(|it| {
            let t = it
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_lowercase();
            let u = it.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            (t, it["createdAt"].as_i64().unwrap_or(u).min(u), u)
        })
        .collect();
    live_sigs.extend(room_titles.into_iter().map(|(t, at)| (t, at, at)));

    let mut deduped_arch = Vec::new();
    for item in arch_raw {
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let upd = item.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
        let is_internal_room_prompt = title.starts_with("[team mode")
            || title.starts_with("[team room")
            || title.starts_with("[shared room context")
            || title.starts_with("[conversation context carried over");
        let id = item["id"].as_str().unwrap_or("");
        let is_dup = is_internal_room_prompt
            || native.iter().any(|n| id.contains(n.as_str()))
            || (!title.is_empty()
                && live_sigs
                    .iter()
                    .any(|(lt, from, to)| lt == &title && upd > from - 300_000 && upd < to + 300_000));
        if !is_dup {
            let mut item = item;
            if item.get("directCodex").and_then(|v| v.as_bool()) == Some(true) {
                if let Some(cid) = item.get("id").and_then(|v| v.as_str()).map(str::to_string) {
                    if let Some(obj) = item.as_object_mut() {
                        if let Some(run) = crate::codex_direct::get_run_snapshot(&cid) {
                            if run.state == "working" {
                                obj.insert("state".into(), json!("working"));
                                obj.insert("working".into(), json!(true));
                                obj.insert("updatedAt".into(), json!(run.started_at));
                            } else if run.state == "limit" {
                                obj.insert("state".into(), json!("limit"));
                                obj.insert("working".into(), json!(false));
                                if let Some(rt) = run.limit_resets_at {
                                    obj.insert("limitResetsAt".into(), json!(rt));
                                }
                            } else if run.state == "error" {
                                obj.insert("state".into(), json!("error"));
                                obj.insert("working".into(), json!(false));
                            }
                        }
                        if obj.get("state").and_then(|v| v.as_str()) != Some("working") {
                            if let Some(rule) = crate::auto_continue::get_rule(&cid) {
                                if rule.enabled && rule.status == "waiting_reset" {
                                    obj.insert("state".into(), json!("waiting_reset"));
                                    obj.insert("resumeAt".into(), json!(rule.resume_at));
                                }
                            }
                        }
                    }
                }
            }
            deduped_arch.push(item);
        }
    }

    let pinned_set: HashSet<String> = crate::prefs::pinned_sessions().into_iter().collect();

    let mut combined = Vec::new();
    combined.extend(rooms);
    combined.extend(orca_items);
    combined.extend(deduped_arch);

    for item in &mut combined {
        let is_pinned = item
            .get("id")
            .and_then(|v| v.as_str())
            .is_some_and(|id| pinned_set.contains(id));
        if let Some(obj) = item.as_object_mut() {
            obj.insert("pinned".into(), json!(is_pinned));
        }
    }

    // Keep all sources (rooms, Orca chats, and external archives) in one true chronological order
    // by latest activity, with pinned chats always preserved at the front so slicing never drops them.
    combined.sort_by(|a, b| {
        let pa = a.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false);
        let pb = b.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false);
        pb.cmp(&pa).then_with(|| {
            let ua = a.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            let ub = b.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            ub.cmp(&ua)
        })
    });

    json!({
        "generatedAt": now_ms(),
        "items": combined,
        "orcaError": orca_error,
    })
}

fn resolve_under(base: &Path, rel: &str, suffix: &str) -> Result<PathBuf, String> {
    let norm = rel.replace('\\', "/").trim().to_string();
    if norm.is_empty() || norm.starts_with('/') || norm.split('/').any(|p| p == "..") {
        return Err("Invalid archive path".to_string());
    }
    let mut cand = base.join(&norm);
    if !suffix.is_empty() && !cand.to_string_lossy().ends_with(suffix) {
        cand = PathBuf::from(format!("{}{}", cand.to_string_lossy(), suffix));
    }
    let base_res = base.canonicalize().map_err(|_| "Archive folder not found".to_string())?;
    let cand_res = cand.canonicalize().map_err(|_| "Archive file not found".to_string())?;
    if !cand_res.starts_with(&base_res) || !cand_res.is_file() {
        return Err("Archive file not found".to_string());
    }
    Ok(cand_res)
}

fn cap_messages(mut items: Vec<Value>) -> (Vec<Value>, bool) {
    const MAX: usize = 300;
    const HEAD: usize = 24;
    if items.len() <= MAX {
        return (items, false);
    }
    let hidden = items.len() - MAX;
    let tail_start = items.len() - (MAX - HEAD);
    let mut out = Vec::with_capacity(MAX + 1);
    out.extend(items.drain(0..HEAD));
    out.push(json!({ "type": "divider", "hiddenCount": hidden }));
    out.extend(items.into_iter().skip(tail_start - HEAD));
    (out, true)
}

fn parse_rfc3339_ms(raw: Option<&str>) -> Option<i64> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.timestamp_millis())
}

fn content_images(val: Option<&Value>) -> Vec<Value> {
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if matches!(kind, "input_image" | "local_image" | "localImage" | "image" | "image-ref") {
            let src = item
                .get("image_url")
                .or_else(|| item.get("path"))
                .or_else(|| item.get("url"))
                .or_else(|| item.get("src"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(src) = src {
                let alt = item
                    .get("alt")
                    .or_else(|| item.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                out.push(json!({ "src": src, "alt": alt }));
            }
        }
    }
    out
}

fn classify_codex_parsed_cmd(item: &Value) -> (&'static str, String, Option<String>) {
    if let Some(first) = item.pointer("/parsed_cmd/0") {
        let ptype = first.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let cmd = first.get("cmd").and_then(|v| v.as_str()).unwrap_or("");
        let path = first
            .get("path")
            .or_else(|| first.get("file_path"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        match ptype {
            "read" | "list_files" => {
                let label = path
                    .as_deref()
                    .map(path_basename)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| bare_command(cmd).to_string());
                return ("read", label, path);
            }
            "search" => {
                let label = first
                    .get("query")
                    .or_else(|| first.get("pattern"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| bare_command(cmd).to_string());
                return ("search", label, path);
            }
            _ => {
                let first_line = cmd
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("");
                if !first_line.is_empty() {
                    return ("command", bare_command(first_line).to_string(), path);
                }
            }
        }
    }
    let fallback = item
        .get("command")
        .and_then(|v| {
            v.as_str().map(str::to_string).or_else(|| {
                v.as_array()
                    .and_then(|a| a.last())
                    .and_then(|x| x.as_str())
                    .map(str::to_string)
            })
        })
        .unwrap_or_else(|| "exec".to_string());
    let first_line = fallback
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("exec");
    ("command", bare_command(first_line).to_string(), None)
}

fn build_codex_transcript(path: &Path) -> (Vec<Value>, bool) {
    let size = path.metadata().map(|m| m.len()).unwrap_or(0);
    let truncated = size > 8_000_000;
    let lines = if !truncated {
        read_head_lines(path, 10_000_000)
    } else {
        let mut v = read_head_lines(path, 512_000);
        v.extend(read_tail_lines(path, 4_000_000));
        v
    };

    // Pass 1: parse objects & track which tool call_ids already have outputs and whether CommandExecution events exist
    let mut parsed: Vec<Value> = Vec::with_capacity(lines.len());
    let mut completed_call_ids: HashSet<String> = HashSet::new();
    let mut has_command_exec_events = false;
    let mut last_lifecycle_active = false;
    for line in &lines {
        let trimmed = line.trim();
        if trimmed.len() < 2 || !trimmed.starts_with('{') {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let t = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let payload = obj.get("payload").unwrap_or(&Value::Null);
        let pt = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if t == "response_item" && (pt == "custom_tool_call_output" || pt == "function_call_output") {
            if let Some(cid) = payload.get("call_id").and_then(|v| v.as_str()) {
                completed_call_ids.insert(cid.to_string());
            }
        } else if t == "event_msg" {
            if pt == "item_completed"
                && payload.pointer("/item/type").and_then(|v| v.as_str()) == Some("CommandExecution")
            {
                has_command_exec_events = true;
            } else if pt == "task_started" {
                last_lifecycle_active = true;
            } else if pt == "task_complete" || pt == "turn_aborted" {
                last_lifecycle_active = false;
            }
        }
        parsed.push(obj);
    }

    let mut items = Vec::new();
    let mut act = ActivityAccumulator::default();
    let mut seq_idx = 0usize;

    let flush_act = |items: &mut Vec<Value>, act: &mut ActivityAccumulator| {
        let taken = std::mem::take(act);
        if let Some(v) = taken.finish() {
            items.push(v);
        }
    };

    for obj in &parsed {
        seq_idx += 1;
        let ts = parse_rfc3339_ms(obj.get("timestamp").and_then(|v| v.as_str()));
        let t = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let payload = obj.get("payload").unwrap_or(&Value::Null);
        let pt = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");

        if t == "event_msg" && pt == "item_completed" {
            let item = payload.get("item").unwrap_or(&Value::Null);
            let itype = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let item_id = item
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let status = item.get("status").and_then(|v| v.as_str()).unwrap_or("");
            if itype == "CommandExecution" {
                let exit_code = item.get("exit_code").and_then(|v| v.as_i64()).unwrap_or(0);
                let failed = status == "failed" || exit_code != 0;
                let (tkind, label, fp) = classify_codex_parsed_cmd(item);
                let fallback_id = format!("cmd-{seq_idx}");
                act.note_id_and_time(if item_id.is_empty() { &fallback_id } else { item_id }, ts);
                if failed {
                    act.failed += 1;
                }
                match tkind {
                    "read" => {
                        act.reads += 1;
                        if let Some(ref p) = fp {
                            let base = path_basename(p);
                            if !base.is_empty() {
                                act.push_read_file(&base);
                            }
                            if visuals::image_mime_for_path(Path::new(p)).is_some() {
                                act.push_image(p.clone(), base);
                            }
                        }
                    }
                    "search" => act.searches += 1,
                    _ => act.commands += 1,
                }
                act.push_step(tkind, "exec", &label, failed, false);
            } else if itype == "FileChange" {
                let failed = status == "failed";
                let fallback_id = format!("fc-{seq_idx}");
                act.note_id_and_time(if item_id.is_empty() { &fallback_id } else { item_id }, ts);
                if failed {
                    act.failed += 1;
                }
                let mut changed_paths: Vec<String> = Vec::new();
                if let Some(map) = item.get("changes").and_then(|v| v.as_object()) {
                    changed_paths.extend(map.keys().cloned());
                } else if let Some(arr) = item.get("changes").and_then(|v| v.as_array()) {
                    for entry in arr {
                        if let Some(s) = entry.as_str() {
                            changed_paths.push(s.to_string());
                        } else if let Some(s) = entry.get("path").and_then(|v| v.as_str()) {
                            changed_paths.push(s.to_string());
                        }
                    }
                }
                let count = changed_paths.len().max(1);
                act.edits += count;
                if changed_paths.is_empty() {
                    act.push_step("edit", "FileChange", "Edited file", failed, false);
                } else {
                    for cp in changed_paths {
                        let base = path_basename(&cp);
                        act.push_step("edit", "FileChange", if base.is_empty() { &cp } else { &base }, failed, false);
                    }
                }
            }
            continue;
        }

        if t == "response_item" && (pt == "custom_tool_call" || pt == "function_call") {
            let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let call_id = payload.get("call_id").and_then(|v| v.as_str()).unwrap_or("");
            let in_flight = last_lifecycle_active
                && !call_id.is_empty()
                && !completed_call_ids.contains(call_id);
            let low = name.to_ascii_lowercase();
            // Avoid double-counting completed `exec` calls when `CommandExecution` events are present
            let is_exec_like = matches!(low.as_str(), "exec" | "shell" | "shell_command" | "exec_command" | "powershell" | "bash");
            if is_exec_like && has_command_exec_events && !in_flight {
                continue;
            }
            if low == "wait" {
                continue;
            }
            let args_val: Value = if pt == "function_call" {
                payload
                    .get("arguments")
                    .and_then(|v| v.as_str())
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    .unwrap_or(Value::Null)
            } else {
                let raw = payload.get("input").and_then(|v| v.as_str()).unwrap_or("");
                serde_json::from_str::<Value>(raw).unwrap_or_else(|_| json!({ "command": raw }))
            };
            let tkind = classify_tool_kind(name, &args_val).unwrap_or_else(|| {
                if low.contains("agent") || low == "spawn_agent" {
                    "agent"
                } else if is_exec_like {
                    "command"
                } else {
                    "other"
                }
            });
            let fallback_id = format!("call-{seq_idx}");
            act.note_id_and_time(if call_id.is_empty() { &fallback_id } else { call_id }, ts);
            if in_flight {
                act.running = true;
            }
            match tkind {
                "command" => act.commands += 1,
                "read" => act.reads += 1,
                "edit" => act.edits += 1,
                "search" => act.searches += 1,
                "task_stop" => act.stopped_tasks += 1,
                "agent" => act.agents += 1,
                _ => act.other += 1,
            }
            let file_path = extract_tool_path(&args_val);
            let base = file_path.map(path_basename).unwrap_or_default();
            if tkind == "read" && !base.is_empty() {
                act.push_read_file(&base);
            }
            if let Some(fp) = file_path {
                if (low == "view_image" || tkind == "read") && visuals::image_mime_for_path(Path::new(fp)).is_some() {
                    act.push_image(fp.to_string(), if base.is_empty() { "image".to_string() } else { base.clone() });
                }
            }
            let label = match tkind {
                "command" => args_val
                    .get("command")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.lines().map(str::trim).find(|l| !l.is_empty()))
                    .map(|l| bare_command(l).to_string())
                    .unwrap_or_else(|| name.to_string()),
                "read" | "edit" => if !base.is_empty() { base } else { name.to_string() },
                "search" => ["query", "pattern", "url"]
                    .iter()
                    .find_map(|k| args_val.get(*k).and_then(|v| v.as_str()))
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(name)
                    .to_string(),
                _ => name.to_string(),
            };
            act.push_step(tkind, name, &label, false, in_flight);
            continue;
        }

        if t != "response_item" || pt != "message" {
            continue;
        }
        let role = payload.get("role").and_then(|v| v.as_str()).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        let text = content_text(payload.get("content")).trim().to_string();
        let images = content_images(payload.get("content"));
        if (text.is_empty() && images.is_empty())
            || (role == "user" && !text.is_empty() && !is_real_prompt(&text))
            || (role == "assistant" && text == "No response requested.")
        {
            continue;
        }

        flush_act(&mut items, &mut act);
        let phase = payload.get("phase").and_then(|v| v.as_str()).unwrap_or("");
        if role == "assistant" && phase == "commentary" {
            items.push(json!({
                "type": "progress",
                "role": "progress",
                "text": text,
                "itemId": format!("codex-prog-{seq_idx}"),
                "at": ts,
            }));
        } else {
            let mut msg = json!({
                "type": "message",
                "role": role,
                "text": text,
                "itemId": format!("codex-msg-{seq_idx}"),
                "at": ts,
            });
            if !images.is_empty() {
                msg["images"] = Value::Array(images);
            }
            items.push(msg);
        }
    }

    flush_act(&mut items, &mut act);
    let (capped, was_capped) = cap_messages(items);
    (capped, truncated || was_capped)
}

fn build_claude_transcript(path: &Path) -> (Vec<Value>, bool) {
    let size = path.metadata().map(|m| m.len()).unwrap_or(0);
    let truncated = size > 8_000_000;
    let lines = if !truncated {
        read_head_lines(path, 10_000_000)
    } else {
        let mut v = read_head_lines(path, 1_000_000);
        v.extend(read_tail_lines(path, 2_500_000));
        v
    };
    let mut items = Vec::new();
    for line in lines {
        let Ok(obj) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let role = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        if obj.get("isMeta").and_then(|v| v.as_bool()) == Some(true)
            || obj.get("isSidechain").and_then(|v| v.as_bool()) == Some(true)
            || (role == "user" && obj.get("toolUseResult").is_some())
        {
            continue;
        }
        let ts = parse_rfc3339_ms(obj.get("timestamp").and_then(|v| v.as_str()));
        if role == "assistant"
            && obj.get("staysIfReplyIsCut").and_then(|v| v.as_bool()) == Some(true)
        {
            if let Some(arr) = obj.pointer("/message/content").and_then(|v| v.as_array()) {
                let nar = arr
                    .iter()
                    .filter_map(|b| b.get("thinking").or_else(|| b.get("text")).and_then(|v| v.as_str()))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                if !nar.is_empty() {
                    items.push(json!({ "type": "progress", "role": "progress", "text": nar, "at": ts }));
                    continue;
                }
            }
        }
        let text = content_text(obj.get("message").and_then(|m| m.get("content")))
            .trim()
            .to_string();
        if text.is_empty()
            || (role == "user" && !is_real_prompt(&text))
            || (role == "assistant" && text == "No response requested.")
        {
            continue;
        }
        items.push(json!({ "type": "message", "role": role, "text": text, "at": ts }));
    }
    let (capped, was_capped) = cap_messages(items);
    (capped, truncated || was_capped)
}

fn build_opencode_transcript(session_id: &str) -> Result<(Vec<Value>, bool), String> {
    let db = paths::opencode_db();
    let con = SqliteConn::open_readonly(&db)?;
    let rows = con.query(
        "select id, type, data, time_created from (select id, type, seq, data, time_created from session_message where session_id = ? and type in ('user','assistant') order by seq desc limit 160) order by seq asc",
        &[SqlParam::Text(session_id)],
    )?;
    let mut items = Vec::new();
    for r in rows {
        let msg_id = r.first().and_then(|v| v.as_str()).unwrap_or("");
        let kind = r.get(1).and_then(|v| v.as_str()).unwrap_or("");
        let data_str = r.get(2).and_then(|v| v.as_str()).unwrap_or("{}");
        let ts = r.get(3).and_then(|v| v.as_i64()).filter(|&t| t > 0);
        let data: Value = serde_json::from_str(data_str).unwrap_or_else(|_| json!({}));
        let at = ts.or_else(|| data.pointer("/time/created").and_then(|v| v.as_i64()));
        if kind == "user" {
            let text = data
                .get("metadata")
                .and_then(|m| m.get("displayText"))
                .or_else(|| data.get("text"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if !text.is_empty() {
                items.push(json!({ "type": "message", "role": "user", "text": text, "at": at }));
            }
        } else if kind == "assistant" && !msg_id.is_empty() {
            let parts = con
                .query(
                    "select data from session_part where message_id = ? and type = 'text' order by ordinal asc",
                    &[SqlParam::Text(msg_id)],
                )
                .unwrap_or_default();
            let mut texts = Vec::new();
            for p in parts {
                if let Some(ps) = p.first().and_then(|v| v.as_str()) {
                    if let Ok(pv) = serde_json::from_str::<Value>(ps) {
                        if let Some(t) = pv.get("text").and_then(|v| v.as_str()) {
                            if !t.trim().is_empty() {
                                texts.push(t.to_string());
                            }
                        }
                    }
                }
            }
            let joined = texts.join("\n\n").trim().to_string();
            if !joined.is_empty() && joined != "No response requested." {
                items.push(json!({ "type": "message", "role": "assistant", "text": joined, "at": at }));
            }
        }
    }
    let (capped, was_capped) = cap_messages(items);
    Ok((capped, was_capped))
}

pub fn build_archive_detail(raw_id: &str) -> Result<Value, String> {
    let (source, rest) = raw_id
        .split_once(':')
        .ok_or_else(|| "Invalid archive ID".to_string())?;
    let all = get_archives(false);
    let meta = all
        .get("items")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|it| it.get("id").and_then(|v| v.as_str()) == Some(raw_id))
        })
        .cloned()
        .unwrap_or_else(|| {
            json!({
                "id": raw_id,
                "source": source,
                "agent": if source == "opencode" { "opencode2" } else { source },
                "agentName": agent_display_name(source),
                "monogram": agent_monogram(source),
                "title": rest,
                "updatedAt": now_ms(),
                "workspace": "",
                "workspacePath": "",
            })
        });

    let mut codex_info: Option<crate::codex_direct::CodexTailInfo> = None;
    let (mut items, truncated) = match source {
        "codex" => {
            let p = resolve_under(&paths::codex_sessions_dir(), rest, ".jsonl")?;
            codex_info = Some(crate::codex_direct::inspect_rollout_path(&p));
            build_codex_transcript(&p)
        }
        "claude" => {
            let p = resolve_under(&paths::claude_projects_dir(), rest, ".jsonl")?;
            build_claude_transcript(&p)
        }
        "opencode" => build_opencode_transcript(rest)?,
        "antigravity" => (Vec::new(), false),
        _ => return Err("Unknown archive source".to_string()),
    };

    if source == "codex" {
        if let Some(run) = crate::codex_direct::get_run_snapshot(raw_id) {
            if run.state == "working" {
                let already_shown = items
                    .iter()
                    .rev()
                    .take(4)
                    .any(|it| {
                        it.get("role").and_then(|v| v.as_str()) == Some("user")
                            && it.get("text").and_then(|v| v.as_str()).map(str::trim)
                                == Some(run.prompt.trim())
                    });
                if !already_shown {
                    items.push(json!({
                        "type": "message",
                        "role": "user",
                        "text": run.prompt,
                        "at": run.started_at,
                    }));
                }
            }
        }
    }

    // Build a real handoff summary so "Continue in New Session" carries real context!
    let mut handoff_lines = Vec::new();
    let title = meta.get("title").and_then(|v| v.as_str()).unwrap_or("");
    if !title.is_empty() {
        handoff_lines.push(format!("Previous session: {title}"));
    }
    if items.is_empty() {
        if let Some(preview) = meta.get("lastMessage").and_then(|v| v.as_str()) {
            if !preview.is_empty() {
                handoff_lines.push(format!("Summary: {preview}"));
            }
        }
    } else {
        let recent: Vec<&Value> = items
            .iter()
            .filter(|it| it.get("type").and_then(|v| v.as_str()) == Some("message"))
            .rev()
            .take(6)
            .collect();
        let author = meta.get("agentName").and_then(|v| v.as_str()).unwrap_or("assistant");
        for m in recent.into_iter().rev() {
            let from_agent = m.get("role").and_then(|v| v.as_str()) == Some("assistant");
            let role = if from_agent { author } else { "User" };
            let txt = truncate_clean(m.get("text").and_then(|v| v.as_str()).unwrap_or(""), 420);
            handoff_lines.push(format!("[{role}]: {txt}"));
        }
    }
    let handoff_prompt = if handoff_lines.is_empty() {
        String::new()
    } else {
        format!(
            "Continue from this previous conversation:\n\n{}\n\nNext step: ",
            handoff_lines.join("\n")
        )
    };

    let mut out = meta;
    if let Some(obj) = out.as_object_mut() {
        if let Some(info) = codex_info {
            let (state, working, resume_at, limit_resets_at) =
                crate::codex_direct::effective_status(raw_id, &info);
            obj.insert("sessionId".into(), json!(raw_id));
            obj.insert("directCodex".into(), json!(true));
            obj.insert("live".into(), json!(true));
            obj.insert("readOnly".into(), json!(false));
            obj.insert("working".into(), json!(working));
            obj.insert("activity".into(), if working { json!(info.current_activity) } else { Value::Null });
            obj.insert("state".into(), json!(state));
            obj.insert("model".into(), json!(info.model));
            obj.insert("effort".into(), json!(info.effort));
            obj.insert("resumeAt".into(), json!(resume_at));
            obj.insert("limitResetsAt".into(), json!(limit_resets_at));
            obj.insert("queuedMessages".into(), json!([]));
            obj.insert("pendingPrompts".into(), json!([]));
            obj.insert("autoContinue".into(), json!(crate::auto_continue::get_rule(raw_id)));
            if !info.cwd.is_empty() {
                obj.insert("workspace".into(), json!(paths::path_label(&info.cwd)));
                obj.insert("workspacePath".into(), json!(info.cwd));
            }
        } else {
            obj.insert("live".into(), json!(false));
            obj.insert("readOnly".into(), json!(true));
        }
        obj.insert("truncated".into(), json!(truncated));
        obj.insert("items".into(), json!(items));
        obj.insert("handoffPrompt".into(), json!(handoff_prompt));
    }
    Ok(out)
}

/// Builds consolidated app state (Orca status + installed agents + dynamic limits + pending prompts + health/RAM diagnostics).
/// Formats the user-facing app version (e.g., `v1.1.27`, or `v1.1.27+` for uncommitted builds).
/// Falls back cleanly to `v<pkg_version>` when built outside a Git repository.
pub fn format_app_version(pkg_version: &str, commit_count: &str, dirty: bool) -> String {
    let base = pkg_version.trim();
    let suffix = if dirty { "+" } else { "" };
    if let Ok(n) = commit_count.trim().parse::<u64>() {
        if n > 0 {
            let mut parts = base.split('.');
            let major = parts.next().unwrap_or("1");
            let minor = parts.next().unwrap_or("0");
            return format!("v{major}.{minor}.{n}{suffix}");
        }
    }
    let clean = base.trim_start_matches('v');
    format!("v{}{suffix}", if clean.is_empty() { "1.0.0" } else { clean })
}

pub fn app_build_info() -> Value {
    let dirty = option_env!("ORCA_CONTROL_DIRTY") == Some("1");
    let count = option_env!("ORCA_CONTROL_COMMIT_COUNT").unwrap_or("");
    let commit = option_env!("ORCA_CONTROL_COMMIT_HASH")
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let built_at = option_env!("ORCA_CONTROL_BUILD_TS_MS")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|&t| t > 0);
    json!({
        "version": format_app_version(env!("CARGO_PKG_VERSION"), count, dirty),
        "commit": commit,
        "builtAt": built_at,
        "dirty": dirty,
    })
}

pub fn build_app_state(force: bool) -> Value {
    let prefs = crate::prefs::get_prefs();
    let status = get_status(force);
    let orca_running = status
        .get("running")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let accounts = get_accounts(force);
    let installed = get_installed_agents(force);
    let installed_rows = installed
        .get("agents")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut agents_out = Vec::new();
    for row in &installed_rows {
        let Some(aid) = row.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let available = !(aid == "claude" && claude_needs_signin(&accounts));
        let status_code = if !available { "signin" } else { "ready" };
        agents_out.push(json!({
            "id": aid,
            "name": row.get("name").and_then(|v| v.as_str()).unwrap_or(&agent_display_name(aid)),
            "monogram": agent_monogram(aid),
            "default": row.get("default").and_then(|v| v.as_bool()).unwrap_or(false),
            "available": available,
            "statusCode": status_code,
        }));
    }

    let limits = crate::limits::with_saved_readings(
        crate::limits::build_dynamic_limits(&accounts, &installed_rows, orca_running, &prefs),
        crate::limits::extract_claude_org_hint(&accounts),
    );
    let diagnostics = crate::orca_control::check_agent_paths();
    let mut pending_prompts = if orca_running {
        scan_live_chats().unwrap_or_default().prompts
    } else {
        Vec::new()
    };
    for p in &mut pending_prompts {
        // A member's own chat is hidden; its question is answered in the room
        let room = p.get("sessionId").and_then(|v| v.as_str()).and_then(crate::rooms::room_of_session);
        if let Some(room_id) = room {
            p["id"] = json!(room_id);
        }
    }

    let app_info = app_build_info();
    json!({
        "generatedAt": now_ms(),
        "version": app_info["version"],
        "appInfo": app_info,
        "orca": status,
        "agents": agents_out,
        "limits": limits,
        "diagnostics": diagnostics,
        "pendingPrompts": pending_prompts,
        "autoContinue": crate::auto_continue::all_rules_value(),
        "prefs": prefs,
        "mobileHosts": crate::mobile_bridge::clean_candidate_hosts(),
    })
}

// ---------------------------------------------------------------------------
// Attachments, Idempotent Mobile Sends & Session Changed-Files Review
// ---------------------------------------------------------------------------

const MAX_ATTACHMENT_BYTES: usize = 15 * 1024 * 1024;
const MAX_FILE_PREVIEW_BYTES: usize = 64 * 1024;

pub fn attachments_dir() -> PathBuf {
    let dir = paths::app_data_dir().join("attachments");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn sanitize_attachment_name(raw: &str) -> String {
    let leaf = raw
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("attachment");
    let cleaned: String = leaf
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('.').trim();
    if trimmed.is_empty() {
        return "attachment.bin".to_string();
    }
    let stem = trimmed.split('.').next().unwrap_or("").to_ascii_lowercase();
    let reserved = matches!(
        stem.as_str(),
        "" | "con" | "prn" | "aux" | "nul"
            | "com1" | "com2" | "com3" | "com4" | "com5" | "com6" | "com7" | "com8" | "com9"
            | "lpt1" | "lpt2" | "lpt3" | "lpt4" | "lpt5" | "lpt6" | "lpt7" | "lpt8" | "lpt9"
    );
    let base = if reserved { format!("file_{trimmed}") } else { trimmed.to_string() };
    if base.len() > 80 {
        let ext = Path::new(&base)
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| e.len() <= 10)
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let keep = 80usize.saturating_sub(ext.len());
        format!("{}{}", &base[..keep.min(base.len())], ext)
    } else {
        base
    }
}

pub fn save_attachment_base64(name: &str, data_base64: &str) -> Result<Value, String> {
    let raw_b64 = data_base64
        .trim()
        .split_once("base64,")
        .map(|(_, b)| b)
        .unwrap_or(data_base64.trim());
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw_b64)
        .map_err(|_| "INVALID_ATTACHMENT_DATA".to_string())?;
    if bytes.is_empty() {
        return Err("EMPTY_ATTACHMENT".to_string());
    }
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err("ATTACHMENT_TOO_LARGE".to_string());
    }
    let safe = sanitize_attachment_name(name);
    let id = uuid::Uuid::new_v4().simple().to_string();
    let short_id = &id[..10];
    let dest = attachments_dir().join(format!("{short_id}_{safe}"));
    std::fs::write(&dest, &bytes).map_err(|e| format!("ATTACHMENT_WRITE_FAILED: {e}"))?;
    let mime = visuals::image_mime_for_path(&dest);
    Ok(json!({
        "ok": true,
        "path": dest.to_string_lossy().to_string(),
        "name": safe,
        "isImage": mime.is_some(),
        "mime": mime,
        "sizeBytes": bytes.len(),
    }))
}

pub fn save_attachment_from_path(src_path: &str) -> Result<Value, String> {
    let src = Path::new(src_path.trim());
    let meta = std::fs::metadata(src).map_err(|_| "ATTACHMENT_NOT_FOUND".to_string())?;
    if !meta.is_file() {
        return Err("ATTACHMENT_NOT_FOUND".to_string());
    }
    let size = meta.len() as usize;
    if size == 0 {
        return Err("EMPTY_ATTACHMENT".to_string());
    }
    if size > MAX_ATTACHMENT_BYTES {
        return Err("ATTACHMENT_TOO_LARGE".to_string());
    }
    let orig_name = src
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "attachment".to_string());
    let safe = sanitize_attachment_name(&orig_name);
    let id = uuid::Uuid::new_v4().simple().to_string();
    let short_id = &id[..10];
    let dest = attachments_dir().join(format!("{short_id}_{safe}"));
    std::fs::copy(src, &dest).map_err(|e| format!("ATTACHMENT_COPY_FAILED: {e}"))?;
    let mime = visuals::image_mime_for_path(&dest);
    Ok(json!({
        "ok": true,
        "path": dest.to_string_lossy().to_string(),
        "name": orig_name,
        "isImage": mime.is_some(),
        "mime": mime,
        "sizeBytes": size,
    }))
}

fn path_to_file_uri(path: &Path) -> String {
    let fwd = path.to_string_lossy().replace('\\', "/");
    let encoded = fwd.replace('%', "%25").replace(' ', "%20");
    format!("file:///{}", encoded.trim_start_matches('/'))
}

/// Appends validated image/file attachments to a prompt so agents can inspect them directly
/// and both desktop & mobile transcripts render inline image previews cleanly.
pub fn format_prompt_with_attachments(prompt: &str, attachments: &[String], skip_images: bool) -> String {
    let mut lines: Vec<String> = Vec::new();
    let trimmed = prompt.trim();
    if !trimmed.is_empty() {
        lines.push(trimmed.to_string());
    }
    let mut att_lines: Vec<String> = Vec::new();
    for raw in attachments {
        let p = Path::new(raw.trim());
        if !p.is_file() {
            continue;
        }
        let name = path_basename(&p.to_string_lossy());
        let is_img = visuals::image_mime_for_path(p).is_some();
        if is_img {
            if !skip_images {
                att_lines.push(format!("![{name}]({})", path_to_file_uri(p)));
            }
        } else {
            att_lines.push(format!("[Attached file: {}]", p.to_string_lossy()));
        }
    }
    if !att_lines.is_empty() {
        lines.push(att_lines.join("\n"));
    }
    lines.join("\n\n")
}

fn idempotent_send_cache() -> &'static Mutex<HashMap<String, (i64, Value)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (i64, Value)>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub fn check_idempotent_send(client_msg_id: Option<&str>) -> Option<Value> {
    let key = client_msg_id.map(str::trim).filter(|s| !s.is_empty())?;
    let mut guard = idempotent_send_cache().lock();
    let now = now_ms();
    guard.retain(|_, (at, _)| now.saturating_sub(*at) < 30 * 60_000);
    guard.get(key).map(|(_, v)| v.clone())
}

pub fn record_idempotent_send(client_msg_id: Option<&str>, result: &Value) {
    let Some(key) = client_msg_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    let mut guard = idempotent_send_cache().lock();
    if guard.len() > 250 {
        guard.clear();
    }
    guard.insert(key.to_string(), (now_ms(), result.clone()));
}

pub fn resolve_session_workspace(raw_id: &str) -> Option<PathBuf> {
    if raw_id.starts_with("room:") {
        let ws = crate::rooms::get_room_workspace(raw_id)?;
        let p = paths::expand_workspace_path(&ws);
        return p.is_dir().then_some(p);
    }
    if let Ok(sid) = parse_orca_session_id(raw_id) {
        let (records, _) = load_orca_session_records();
        if let Some(rec) = records.get(&sid) {
            let (_, ws_full) = workspace_from_record(rec);
            if !ws_full.is_empty() {
                let p = paths::expand_workspace_path(&ws_full);
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
        return None;
    }
    if crate::codex_direct::is_codex_chat_id(raw_id) {
        if let Ok(info) = crate::codex_direct::inspect_chat(raw_id) {
            if !info.cwd.is_empty() {
                let p = PathBuf::from(&info.cwd);
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
        return None;
    }
    let all = get_archives(false);
    let ws = all
        .get("items")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.iter().find(|it| it.get("id").and_then(|v| v.as_str()) == Some(raw_id)))
        .and_then(|it| it.get("workspacePath").and_then(|v| v.as_str()))?;
    if ws.is_empty() {
        return None;
    }
    let p = paths::expand_workspace_path(ws);
    p.is_dir().then_some(p)
}

fn run_git_capture(ws: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(ws)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .creation_flags(orca_rpc::CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn get_session_files(raw_id: &str) -> Result<Value, String> {
    let Some(ws) = resolve_session_workspace(raw_id) else {
        return Ok(json!({
            "ok": true,
            "workspacePath": "",
            "isGitRepo": false,
            "files": [],
        }));
    };
    let clean_ws = paths::clean_windows_path(&ws);
    let mut files: Vec<Value> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let is_git = run_git_capture(&clean_ws, &["rev-parse", "--is-inside-work-tree"])
        .map(|s| s.trim() == "true")
        .unwrap_or(false);

    if is_git {
        let mut stats: HashMap<String, (i64, i64)> = HashMap::new();
        for numstat_args in [&["diff", "--numstat"][..], &["diff", "--cached", "--numstat"][..]] {
            if let Some(txt) = run_git_capture(&clean_ws, numstat_args) {
                for line in txt.lines() {
                    let parts: Vec<&str> = line.split('\t').collect();
                    if parts.len() >= 3 {
                        let a = parts[0].parse::<i64>().unwrap_or(0);
                        let d = parts[1].parse::<i64>().unwrap_or(0);
                        let key = parts[2].trim().replace('\\', "/");
                        let e = stats.entry(key).or_insert((0, 0));
                        e.0 += a;
                        e.1 += d;
                    }
                }
            }
        }
        if let Some(porcelain) = run_git_capture(&clean_ws, &["status", "--porcelain=v1", "-uall"]) {
            for line in porcelain.lines() {
                if line.len() < 4 {
                    continue;
                }
                let code = &line[..2];
                let mut rel = line[3..].trim();
                if let Some((_, rhs)) = rel.split_once(" -> ") {
                    rel = rhs.trim();
                }
                let rel_clean = rel.trim_matches('"').replace('\\', "/");
                if rel_clean.is_empty() || !seen.insert(rel_clean.to_ascii_lowercase()) {
                    continue;
                }
                let status = if code == "??" || code.contains('A') {
                    "added"
                } else if code.contains('D') {
                    "deleted"
                } else if code.contains('R') {
                    "renamed"
                } else {
                    "modified"
                };
                let full = clean_ws.join(rel_clean.replace('/', "\\"));
                let size = full.metadata().map(|m| m.len()).unwrap_or(0);
                let is_img = visuals::image_mime_for_path(&full).is_some();
                let (added, removed) = stats.get(&rel_clean).copied().unwrap_or((0, 0));
                files.push(json!({
                    "path": full.to_string_lossy().to_string(),
                    "relativePath": rel_clean,
                    "name": path_basename(&rel_clean),
                    "status": status,
                    "added": added,
                    "removed": removed,
                    "isImage": is_img,
                    "sizeBytes": size,
                }));
                if files.len() >= 120 {
                    break;
                }
            }
        }
    }

    // Sort: images/added/modified first, then by relativePath
    files.sort_by(|a, b| {
        let sa = a["relativePath"].as_str().unwrap_or("");
        let sb = b["relativePath"].as_str().unwrap_or("");
        sa.cmp(sb)
    });

    Ok(json!({
        "ok": true,
        "workspacePath": clean_ws.to_string_lossy().to_string(),
        "isGitRepo": is_git,
        "files": files,
    }))
}

pub fn read_session_file(raw_id: &str, requested_path: &str) -> Result<Value, String> {
    let ws = resolve_session_workspace(raw_id).ok_or_else(|| "WORKSPACE_NOT_FOUND".to_string())?;
    let clean_ws = paths::clean_windows_path(&ws);
    let canon_ws = clean_ws
        .canonicalize()
        .map_err(|_| "WORKSPACE_NOT_FOUND".to_string())?;

    let req = requested_path.trim();
    if req.is_empty() {
        return Err("INVALID_FILE_PATH".to_string());
    }
    let cand = {
        let p = Path::new(req);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            clean_ws.join(req.replace('/', "\\"))
        }
    };
    let canon_cand = cand
        .canonicalize()
        .map_err(|_| "FILE_NOT_FOUND".to_string())?;
    if !canon_cand.starts_with(&canon_ws) || !canon_cand.is_file() {
        return Err("FILE_PATH_DENIED".to_string());
    }

    let rel = canon_cand
        .strip_prefix(&canon_ws)
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path_basename(&canon_cand.to_string_lossy()));
    let name = path_basename(&rel);

    if visuals::image_mime_for_path(&canon_cand).is_some() {
        let (data_url, mime, bytes) = visuals::encode_image_data_url(&canon_cand)?;
        return Ok(json!({
            "ok": true,
            "isImage": true,
            "name": name,
            "relativePath": rel,
            "path": canon_cand.to_string_lossy().to_string(),
            "dataUrl": data_url,
            "mime": mime,
            "sizeBytes": bytes,
        }));
    }

    let diff = run_git_capture(&clean_ws, &["diff", "HEAD", "--", &rel])
        .or_else(|| run_git_capture(&clean_ws, &["diff", "--", &rel]))
        .map(|d| {
            if d.len() > MAX_FILE_PREVIEW_BYTES {
                format!("{}\n…", truncate_clean(&d, MAX_FILE_PREVIEW_BYTES))
            } else {
                d
            }
        })
        .filter(|s| !s.trim().is_empty());

    let meta = std::fs::metadata(&canon_cand).map_err(|_| "FILE_NOT_FOUND".to_string())?;
    let total_size = meta.len();
    let mut fh = File::open(&canon_cand).map_err(|e| format!("FILE_READ_ERROR: {e}"))?;
    let mut buf = vec![0u8; (total_size as usize).min(MAX_FILE_PREVIEW_BYTES)];
    let n = fh.read(&mut buf).map_err(|e| format!("FILE_READ_ERROR: {e}"))?;
    buf.truncate(n);
    let is_binary = buf.iter().take(1024).any(|&b| b == 0);
    let content = if is_binary {
        String::new()
    } else {
        String::from_utf8_lossy(&buf).into_owned()
    };

    Ok(json!({
        "ok": true,
        "isImage": false,
        "isBinary": is_binary,
        "name": name,
        "relativePath": rel,
        "path": canon_cand.to_string_lossy().to_string(),
        "sizeBytes": total_size,
        "truncated": (total_size as usize) > MAX_FILE_PREVIEW_BYTES,
        "diff": diff,
        "content": content,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_shown_without_their_shell() {
        let powershell = r#""C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "Get-ChildItem -Name""#;
        assert_eq!(bare_command(powershell), "Get-ChildItem -Name");
        assert_eq!(bare_command("/bin/bash -lc 'npm test'"), "npm test");
        assert_eq!(bare_command("bash -c ls"), "ls");
        assert_eq!(bare_command("npm run build"), "npm run build");
        assert_eq!(bare_command("sh build.sh"), "sh build.sh");
        assert_eq!(bare_command("src/shell -c x.rs"), "src/shell -c x.rs");
    }

    #[test]
    fn a_chat_knows_the_ids_of_its_transcripts() {
        let rec = json!({ "providerHandleChain": [
            { "handle": { "provider": "claude", "sessionId": "e0151088-fc75", "leafUuid": "x" } },
            { "handle": { "provider": "claude", "sessionId": "e0151088-fc75", "leafUuid": "y" } },
            { "handle": { "provider": "codex", "threadId": "01a29a6f-8d26" } },
            { "handle": { "transport": "acp", "nativeId": "ses_d6673168" } },
            { "handle": {} },
        ] });
        assert_eq!(native_ids(&rec), ["e0151088-fc75", "01a29a6f-8d26", "ses_d6673168"]);
        assert!(native_ids(&json!({})).is_empty());
    }

    #[test]
    fn a_chats_helpers_are_not_listed_as_chats() {
        let base = std::env::temp_dir().join(format!("orca-control-archive-{}", uuid::Uuid::new_v4()));
        let helpers = base.join("project/chat/subagents");
        std::fs::create_dir_all(helpers.join("workflows/run")).unwrap();
        for file in [base.join("project/chat.jsonl"), helpers.join("agent-1.jsonl"), helpers.join("workflows/run/agent-2.jsonl")] {
            std::fs::write(file, "{}").unwrap();
        }
        assert_eq!(collect_recent_jsonl_in(&base, 1, 18), [base.join("project").join("chat.jsonl")]);
        assert_eq!(collect_recent_jsonl_in(&base, 5, 18).len(), 3);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn opening_orca_does_not_make_old_chats_look_new() {
        let rec = json!({ "createdAt": 10, "updatedAt": 900, "lastTurn": { "at": 50 } });
        assert_eq!(last_activity(&json!({}), &rec), 50);
        assert_eq!(last_activity(&json!({ "updatedAt": 70 }), &rec), 70);
        assert_eq!(last_activity(&json!({ "updatedAt": 20 }), &rec), 50);
        assert_eq!(last_activity(&json!({}), &json!({ "createdAt": 10, "updatedAt": 30 })), 30);
        assert_eq!(last_activity(&json!({}), &json!({})), 0);
    }

    #[test]
    fn subagent_and_empty_session_filters_and_question_answer_formatting() {
        // Codex subagents (thread_spawn, guardian, named role) are filtered; normal desktop/cli stay
        assert!(is_codex_subagent_meta(&json!({ "source": { "subagent": { "thread_spawn": { "parent_thread_id": "p1" } } } })));
        assert!(is_codex_subagent_meta(&json!({ "source": { "subagent": { "other": "guardian" } } })));
        assert!(is_codex_subagent_meta(&json!({ "source": "vscode", "agent_role": "explorer" })));
        assert!(!is_codex_subagent_meta(&json!({ "source": "vscode", "originator": "Codex Desktop" })));

        // Empty Orca tabs (no title, no lastTurn, no journal rows, idle) are filtered; working or populated stay
        assert!(!orca_session_has_content(&json!({}), &json!({ "provider": "opencode2" }), false, "idle"));
        assert!(orca_session_has_content(&json!({}), &json!({ "provider": "opencode2" }), false, "working"));
        assert!(orca_session_has_content(&json!({}), &json!({ "provider": "opencode2" }), true, "idle"));
        assert!(orca_session_has_content(&json!({}), &json!({ "conversationName": "Real chat" }), false, "done"));

        // Question fallback formatting handles both Desktop array and Mobile object formats with labels
        let prompt = json!({
            "kind": "question",
            "questions": [
                { "id": "q1", "question": "Unread chats?", "options": [{ "id": "o1", "label": "Natural order" }] },
                { "id": "q2", "question": "Start now?", "options": [{ "id": "y", "label": "Yes" }] }
            ]
        });
        let desktop_ans = json!([
            { "questionId": "q1", "optionIds": ["o1"], "other": "Agree" },
            { "questionId": "q2", "optionIds": ["y"] }
        ]);
        let txt_d = format_question_answers_text(Some(&prompt), None, Some(&desktop_ans));
        assert!(txt_d.contains("Unread chats?") && txt_d.contains("Natural order") && txt_d.contains("Agree") && txt_d.contains("Yes"));

        let mobile_ans = json!({ "q1": "o1", "q2": "y" });
        let txt_m = format_question_answers_text(Some(&prompt), None, Some(&mobile_ans));
        assert!(txt_m.contains("Natural order") && txt_m.contains("Yes"));
    }


    #[test]
    fn opencode_visibility_explicit_show_and_favorites() {
        let models = vec![
            json!({ "id": "opencode/model-a" }),
            json!({ "id": "opencode/model-b" }),
            json!({ "id": "openrouter/google/gemini" }),
            json!({ "id": "opencode/unset-new" }),
        ];
        let mut state = OpenCodeDesktopState::default();
        state.visibility.insert("opencode/model-a".into(), "show".into());
        state.visibility.insert("openrouter/google/gemini".into(), "hide".into());
        state.favorites.insert("opencode/model-b".into());

        let kept: Vec<&str> = filter_opencode_models(&models, &state)
            .into_iter()
            .filter_map(|v| v.get("id").and_then(|s| s.as_str()))
            .collect();
        assert_eq!(kept, vec!["opencode/model-a", "opencode/model-b"]);
    }

    #[test]
    fn opencode_visibility_hide_only_fallback() {
        let models = vec![
            json!({ "id": "opencode/model-a" }),
            json!({ "id": "openrouter/hidden-one" }),
        ];
        let mut state = OpenCodeDesktopState::default();
        state.visibility.insert("openrouter/hidden-one".into(), "hide".into());

        let kept: Vec<&str> = filter_opencode_models(&models, &state)
            .into_iter()
            .filter_map(|v| v.get("id").and_then(|s| s.as_str()))
            .collect();
        assert_eq!(kept, vec!["opencode/model-a"]);
    }

    #[test]
    fn opencode_visibility_empty_passthrough() {
        let models = vec![
            json!({ "id": "opencode/model-a" }),
            json!({ "id": "openrouter/model-b" }),
        ];
        let state = OpenCodeDesktopState::default();
        assert_eq!(filter_opencode_models(&models, &state).len(), 2);
    }

    #[test]
    fn post_launch_option_policy_covers_antigravity_and_cli_rejections() {
        assert!(prefers_post_launch_options("antigravity"));
        assert!(prefers_post_launch_options("opencode2"));
        assert!(prefers_post_launch_options("opencode"));
        assert!(!prefers_post_launch_options("codex"));
        assert!(!prefers_post_launch_options("claude"));

        assert!(is_launch_option_rejection(
            "Agent antigravity model gemini-4-neon does not support effort xhigh."
        ));
        assert!(is_launch_option_rejection(
            "Agent claude model haiku does not support effort xhigh."
        ));
        assert!(is_launch_option_rejection(
            "Agent codex cannot apply the requested launch preferences."
        ));
        assert!(is_launch_option_rejection(
            "Agent opencode2 does not support --model at launch."
        ));
        assert!(!is_launch_option_rejection("ORCA_NOT_RUNNING"));
        assert!(!is_launch_option_rejection("WORKSPACE_NOT_FOUND"));
    }

    #[test]
    fn app_version_formatting_and_fallback() {
        assert_eq!(format_app_version("1.1.0", "27", false), "v1.1.27");
        assert_eq!(format_app_version("1.1.0", "27", true), "v1.1.27+");
        // Built outside Git -> falls back cleanly to package version
        assert_eq!(format_app_version("1.1.0", "", false), "v1.1.0");
        assert_eq!(format_app_version("1.1.0", "not-a-number", true), "v1.1.0+");

        let info = app_build_info();
        let ver = info["version"].as_str().unwrap_or("");
        assert!(ver.starts_with("v1.1."), "unexpected version: {ver}");
        assert!(info["builtAt"].as_i64().unwrap_or(0) > 0);
    }

    #[test]
    fn detailed_history_extracts_narrations_grouped_activities_images_and_clean_compaction() {
        let mut sidecar = ClaudeSidecar::default();
        sidecar.narration_keys.insert("msg_1:1".into());
        sidecar
            .tool_image_sessions
            .insert("toolu_read_img".into(), "native-sess-1".into());

        let page = json!({
            "working": false,
            "items": [
                {
                    "itemId": "orca:u1",
                    "observedAt": 1000,
                    "body": { "kind": "message", "role": "user", "blocks": [{ "type": "text", "text": "راجع اللعبة" }] }
                },
                {
                    "itemId": "claude:native-sess-1:block%3Amsg_0%3A0",
                    "observedAt": 1010,
                    "body": { "kind": "message", "role": "reasoning", "blocks": [{ "type": "text", "text": "Internal English thought" }] }
                },
                {
                    "itemId": "orca:tool1",
                    "observedAt": 1020,
                    "body": { "kind": "tool-call", "name": "Bash", "callId": "toolu_bash1", "state": "completed", "input": { "command": "ls", "description": "List files" } }
                },
                {
                    "itemId": "orca:tool2",
                    "observedAt": 1030,
                    "body": { "kind": "tool-call", "name": "Read", "callId": "toolu_read_img", "state": "completed", "input": { "file_path": "C:\\Temp\\seen-olives.jpg" } }
                },
                {
                    "itemId": "claude:native-sess-1:block%3Amsg_1%3A1",
                    "observedAt": 1040,
                    "body": { "kind": "message", "role": "reasoning", "blocks": [{ "type": "text", "text": "الفحص كشف مشكلتين." }] }
                },
                {
                    "itemId": "claude:native-sess-1:block%3Amsg_2%3A0",
                    "observedAt": 1050,
                    "body": { "kind": "message", "role": "assistant", "blocks": [{ "type": "text", "text": "كله تمام." }] }
                },
                {
                    "itemId": "orca:idle-compact-cmd",
                    "observedAt": 2000,
                    "body": { "kind": "message", "role": "user", "blocks": [{ "type": "text", "text": "/compact" }], "command": { "name": "compact", "idle": true } }
                },
                {
                    "itemId": "claude:native-sess-1:compact-1",
                    "observedAt": 2010,
                    "body": { "kind": "status", "text": "Context compacted", "presentation": "compaction", "compaction": { "tokensBefore": 700000, "tokensAfter": 12000, "idle": true } }
                }
            ]
        });

        let (items, _) = parse_orca_history_detailed(&page, Some(&sidecar), true);
        let types: Vec<&str> = items.iter().filter_map(|x| x["type"].as_str()).collect();
        assert_eq!(types, vec!["message", "activity", "progress", "message", "compaction"]);

        // Internal thinking is excluded; user-visible narration is preserved
        assert_eq!(items[2]["text"].as_str(), Some("الفحص كشف مشكلتين."));
        // Activity summarizes commands + reads + embedded Claude tool image
        assert_eq!(items[1]["counts"]["commands"].as_u64(), Some(1));
        assert_eq!(items[1]["counts"]["reads"].as_u64(), Some(1));
        assert_eq!(items[1]["files"][0].as_str(), Some("seen-olives.jpg"));
        assert_eq!(
            items[1]["images"][0]["src"].as_str(),
            Some("claude-tool-img:native-sess-1:toolu_read_img")
        );
        // Idle /compact bubble is hidden, and compaction status is structured with idle=true
        assert_eq!(items[4]["idle"].as_bool(), Some(true));

        // count_messages ignores reasoning messages so pagination reaches real chat turns
        assert_eq!(count_messages(page["items"].as_array().unwrap()), 3);

        // Plain parse_orca_history (used by rooms) excludes activity & progress items
        let (plain, _) = parse_orca_history(&page);
        let plain_types: Vec<&str> = plain.iter().filter_map(|x| x["type"].as_str()).collect();
        assert_eq!(plain_types, vec!["message", "message", "compaction"]);
    }

    #[test]
    fn codex_transcript_extracts_timestamps_activities_and_commentary_progress() {
        let dir = std::env::temp_dir().join(format!("orca-codex-tr-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("rollout-test.jsonl");
        let lines = [
            r#"{"timestamp":"2026-12-30T21:00:00.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Check the build"}]}}"#,
            r#"{"timestamp":"2026-12-30T21:00:05.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","id":"c1","status":"completed","exit_code":0,"parsed_cmd":[{"type":"unknown","cmd":"cargo test"}]}}}"#,
            r#"{"timestamp":"2026-12-30T21:00:07.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"FileChange","id":"f1","status":"completed","changes":{"C:\\Work\\src\\main.rs":{"kind":"update"}}}}}"#,
            r#"{"timestamp":"2026-12-30T21:00:09.000Z","type":"response_item","payload":{"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"Running tests now."}]}}"#,
            r#"{"timestamp":"2026-12-30T21:00:15.000Z","type":"response_item","payload":{"type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"All tests passed."}]}}"#,
        ];
        std::fs::write(&file, lines.join("\n")).unwrap();

        let (items, truncated) = build_codex_transcript(&file);
        assert!(!truncated);
        let types: Vec<&str> = items.iter().filter_map(|x| x["type"].as_str()).collect();
        assert_eq!(types, vec!["message", "activity", "progress", "message"]);
        assert_eq!(items[0]["role"].as_str(), Some("user"));
        assert!(items[0]["at"].as_i64().unwrap_or(0) > 0);
        assert_eq!(items[1]["counts"]["commands"].as_u64(), Some(1));
        assert_eq!(items[1]["counts"]["edits"].as_u64(), Some(1));
        assert!(items[1]["at"].as_i64().unwrap_or(0) > 0);
        assert_eq!(items[2]["text"].as_str(), Some("Running tests now."));
        assert!(items[2]["at"].as_i64().unwrap_or(0) > 0);
        assert_eq!(items[3]["text"].as_str(), Some("All tests passed."));
        assert!(items[3]["at"].as_i64().unwrap_or(0) > 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn attachment_sanitization_and_idempotency_cache_work() {
        assert_eq!(sanitize_attachment_name("../../evil/photo 1.png"), "photo_1.png");
        assert!(sanitize_attachment_name("CON.txt").starts_with("file_"));

        let dir = std::env::temp_dir().join(format!("orca-att-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("my shot.png");
        let txt = dir.join("notes.txt");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(&txt, b"hello").unwrap();

        let formatted = format_prompt_with_attachments(
            "Check these",
            &[img.to_string_lossy().to_string(), txt.to_string_lossy().to_string()],
            false,
        );
        assert!(formatted.contains("![my shot.png](file:///"));
        assert!(formatted.contains("%20shot.png)"));
        assert!(formatted.contains("[Attached file:"));

        let key = format!("test-idemp-{}", uuid::Uuid::new_v4());
        assert!(check_idempotent_send(Some(&key)).is_none());
        record_idempotent_send(Some(&key), &json!({ "ok": true, "id": "orca:1" }));
        assert_eq!(
            check_idempotent_send(Some(&key)).and_then(|v| v["id"].as_str().map(str::to_string)),
            Some("orca:1".to_string())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore]
    fn live_opencode_models_diagnostic() {
        let res = get_agent_models("opencode2", true);
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        let arr = res.get("models").and_then(|v| v.as_array()).unwrap();
        assert!(!arr.is_empty());
    }
}
