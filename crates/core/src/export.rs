use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

use serde_json::{Map, Value, json};
use zip::write::SimpleFileOptions;

use crate::convert::Converted;
use crate::profile::Format;

/// A file ready to be offered as a download.
#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    pub file_name: String,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// Writes one importable file. All profiles must target the same slicer.
///
/// Returns `None` for an empty list.
pub fn export(profiles: &[Converted]) -> Option<Export> {
    let first = profiles.first()?;
    let names = unique_names(profiles);
    let single = profiles.len() == 1;
    Some(match first.format {
        Format::Prusa => {
            let sections: Vec<String> = profiles
                .iter()
                .zip(&names)
                .map(|(profile, name)| prusa_section(profile, name))
                .collect();
            Export {
                file_name: if single {
                    format!("{}.ini", names[0])
                } else {
                    "PrusaSlicer filaments.ini".into()
                },
                mime: "text/plain",
                bytes: sections.join("\n").into_bytes(),
            }
        }
        Format::Bambu if single => Export {
            file_name: format!("{}.json", bambu_name(first, &names[0])),
            mime: "application/json",
            bytes: bambu_json(first, &names[0]).into_bytes(),
        },
        Format::Bambu => Export {
            file_name: "Bambu Studio filaments.zip".into(),
            mime: "application/zip",
            bytes: archive(profiles, &names),
        },
    })
}

/// The text of a single profile, exactly as it is exported.
pub fn render(profile: &Converted) -> String {
    match profile.format {
        Format::Prusa => prusa_section(profile, &profile.name),
        Format::Bambu => bambu_json(profile, &profile.name),
    }
}

fn unique_names(profiles: &[Converted]) -> Vec<String> {
    let mut taken = HashSet::new();
    profiles
        .iter()
        .map(|profile| {
            let mut name = profile.name.clone();
            let mut n = 2;
            // Case-insensitive, because presets become files on disk.
            while !taken.insert(name.to_lowercase()) {
                name = format!("{} ({n})", profile.name);
                n += 1;
            }
            name
        })
        .collect()
}

fn prusa_section(profile: &Converted, name: &str) -> String {
    let mut out = format!("[filament:{name}]\n");
    for field in &profile.fields {
        let value = match field.key {
            "start_filament_gcode" => quote(&field.value),
            _ => field.value.clone(),
        };
        let _ = writeln!(out, "{} = {value}", field.key);
    }
    let _ = writeln!(out, "filament_notes = {}", quote(&profile.notes));
    out
}

/// Unquoted text would be cut at the first `;`.
fn quote(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', "")
        .replace('\n', "\\n");
    format!("\"{escaped}\"")
}

/// The AMS dialog only lists custom filaments that have an `@` in their name, and
/// shows the part before it.
fn bambu_name(profile: &Converted, name: &str) -> String {
    match profile.printer {
        Some(printer) => format!("{name} @{printer}"),
        None => name.to_owned(),
    }
}

fn bambu_json(profile: &Converted, name: &str) -> String {
    let name = bambu_name(profile, name);
    let mut object = Map::new();
    object.insert("type".into(), json!("filament"));
    object.insert("name".into(), json!(name));
    object.insert("from".into(), json!("User"));
    object.insert("filament_id".into(), json!(filament_id(&name)));
    object.insert("inherits".into(), json!(""));
    // Bambu Studio refuses files without a version or a settings id.
    object.insert("version".into(), json!("2.0.0.0"));
    object.insert("filament_settings_id".into(), json!([name]));
    if let Some(printer) = profile.printer {
        // Bambu Studio has one printer preset per nozzle size.
        let presets = ["0.2", "0.4", "0.6", "0.8"].map(|size| format!("{printer} {size} nozzle"));
        object.insert("compatible_printers".into(), json!(presets));
    }
    for field in &profile.fields {
        object.insert(field.key.into(), json!([field.value]));
    }
    object.insert("filament_notes".into(), json!(profile.notes));
    let mut text = serde_json::to_string_pretty(&Value::Object(object)).unwrap_or_default();
    text.push('\n');
    text
}

/// Custom filaments are identified by `P` and seven hex digits. Deriving them from
/// the name means a second import updates the same filament.
fn filament_id(name: &str) -> String {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("P{:07x}", hash & 0x0fff_ffff)
}

fn archive(profiles: &[Converted], names: &[String]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let write = |zip: &mut zip::ZipWriter<_>| -> zip::result::ZipResult<()> {
        for (profile, name) in profiles.iter().zip(names) {
            let file = format!("{}.json", bambu_name(profile, name));
            zip.start_file(file, SimpleFileOptions::DEFAULT)?;
            zip.write_all(bambu_json(profile, name).as_bytes())?;
        }
        Ok(())
    };
    write(&mut zip).expect("writing to memory cannot fail");
    zip.finish()
        .expect("writing to memory cannot fail")
        .into_inner()
}
