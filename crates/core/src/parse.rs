use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use serde_json::Value;

use crate::profile::{Format, Profile};

/// Upper bound for one unpacked archive entry. Real profiles are a few kilobytes.
const MAX_ENTRY_BYTES: u64 = 4 * 1024 * 1024;

/// Reads every filament profile in a file. The format is detected from the
/// content, not the extension.
///
/// Errors are complete sentences meant to be shown to the user.
pub fn parse(file_name: &str, bytes: &[u8]) -> Result<Vec<Profile>, String> {
    if bytes.starts_with(b"PK\x03\x04") {
        return parse_archive(bytes);
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "This is not a text file. Use a .json, .ini or .bbsflmt export.")?
        .trim_start_matches('\u{feff}');
    if text.trim_start().starts_with('{') {
        parse_bambu(file_name, text).map(|p| vec![p])
    } else {
        parse_prusa(file_name, text)
    }
}

fn parse_archive(bytes: &[u8]) -> Result<Vec<Profile>, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| "This archive is damaged. Export it again.")?;
    let mut profiles = Vec::new();
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let Ok(name) = entry.name().map(|name| name.to_string()) else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".json") {
            continue;
        }
        let mut text = String::new();
        if entry
            .take(MAX_ENTRY_BYTES)
            .read_to_string(&mut text)
            .is_err()
        {
            continue;
        }
        // Bundles also hold a table of contents plus printer and process presets.
        profiles.extend(parse_bambu(&name, &text));
    }
    if profiles.is_empty() {
        return Err("This archive contains no filament profiles.".into());
    }
    Ok(profiles)
}

fn parse_bambu(file_name: &str, text: &str) -> Result<Profile, String> {
    let json: Value = serde_json::from_str(text)
        .map_err(|e| format!("The JSON is not valid (line {}).", e.line()))?;
    let Value::Object(object) = json else {
        return Err("This JSON is not a Bambu Studio profile.".into());
    };

    let mut values = BTreeMap::new();
    for (key, value) in object {
        let list = match value {
            Value::Array(items) => items.iter().map(scalar).collect(),
            Value::Null | Value::Object(_) => continue,
            other => vec![scalar(&other)],
        };
        values.insert(key, list);
    }

    let mut take = |key: &str| values.remove(key).unwrap_or_default();
    let kind = take("type").into_iter().next();
    let name = take("name").into_iter().next();
    let mut parents = take("inherits");
    parents.extend(take("include"));
    parents.retain(|p| !p.is_empty());

    match kind.as_deref() {
        Some("machine" | "machine_model") => {
            return Err("This is a printer preset, not a filament.".into());
        }
        Some("process") => return Err("This is a process preset, not a filament.".into()),
        _ => {}
    }
    let looks_like_filament = kind.as_deref() == Some("filament")
        || values
            .keys()
            .any(|k| k.starts_with("filament_") || k.starts_with("nozzle_temperature"));
    if !looks_like_filament {
        return Err("This JSON contains no filament settings.".into());
    }

    Ok(Profile {
        format: Format::Bambu,
        name: name
            .map(|n| n.trim().to_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| stem(file_name)),
        values,
        parents,
        missing_parents: Vec::new(),
    })
}

fn scalar(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn parse_prusa(file_name: &str, text: &str) -> Result<Vec<Profile>, String> {
    let mut flat = BTreeMap::new();
    let mut profiles: Vec<Profile> = Vec::new();
    let mut has_sections = false;
    let mut in_filament = false;

    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with([';', '#']) {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            has_sections = true;
            in_filament = false;
            if let Some(name) = header.strip_prefix("filament:") {
                in_filament = true;
                profiles.push(prusa_profile(name.trim().to_owned(), BTreeMap::new()));
            }
            continue;
        }
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let (key, raw) = (key.trim(), raw.trim());
        if !has_sections {
            flat.insert(key.to_owned(), raw.to_owned());
        } else if in_filament && let Some(profile) = profiles.last_mut() {
            if key == "inherits" {
                profile.parents = split_strings(raw);
            } else {
                profile.values.insert(key.to_owned(), split_value(key, raw));
            }
        }
    }

    if has_sections {
        if profiles.is_empty() {
            return Err("This bundle contains no filament profiles.".into());
        }
        return Ok(profiles);
    }

    if !flat.contains_key("filament_type") && !flat.contains_key("temperature") {
        return Err("This file contains no filament settings.".into());
    }
    let parents = flat
        .remove("inherits")
        .map(|raw| split_strings(&raw))
        .unwrap_or_default();
    let values: BTreeMap<_, _> = flat
        .into_iter()
        .map(|(key, raw)| {
            let value = split_value(&key, &raw);
            (key, value)
        })
        .collect();
    let mut profile = prusa_profile(stem(file_name), values);
    if let Some(name) = profile.get("filament_settings_id") {
        profile.name = name.to_owned();
    }
    profile.parents = parents;
    Ok(vec![profile])
}

fn prusa_profile(name: String, values: BTreeMap<String, Vec<String>>) -> Profile {
    Profile {
        format: Format::Prusa,
        name,
        values,
        parents: Vec::new(),
        missing_parents: Vec::new(),
    }
}

/// PrusaSlicer separates text lists with `;` and number lists with `,`.
fn split_value(key: &str, raw: &str) -> Vec<String> {
    let single_text = matches!(key, "filament_vendor" | "compatible_printers_condition");
    let text_list = matches!(
        key,
        "filament_type"
            | "filament_colour"
            | "filament_notes"
            | "filament_settings_id"
            | "start_filament_gcode"
            | "end_filament_gcode"
            | "filament_ramming_parameters"
            | "compatible_printers"
            | "compatible_prints"
    );
    if single_text {
        vec![raw.to_owned()]
    } else if text_list || raw.starts_with('"') {
        split_strings(raw)
    } else {
        raw.split(',').map(|v| v.trim().to_owned()).collect()
    }
}

/// Splits `a;"b;\nc"` the way PrusaSlicer does: escapes count only inside quotes.
fn split_strings(raw: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut chars = raw.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        if chars.peek().is_none() {
            return items;
        }
        let mut item = String::new();
        if chars.next_if_eq(&'"').is_some() {
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some('n') => item.push('\n'),
                        Some('r') => item.push('\r'),
                        Some(other) => item.push(other),
                        None => {}
                    },
                    _ => item.push(c),
                }
            }
            while chars.next_if(|&c| c != ';').is_some() {}
        } else {
            while let Some(c) = chars.next_if(|&c| c != ';') {
                item.push(c);
            }
            item.truncate(item.trim_end().len());
        }
        items.push(item);
        chars.next();
    }
}

fn stem(file_name: &str) -> String {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
    if stem.is_empty() { "Filament" } else { stem }.to_owned()
}
