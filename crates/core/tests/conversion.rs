use filament_core::*;

const NORMAL: Options = Options {
    flow: Flow::Normal,
    firmware: Firmware::Auto,
    printer: None,
};
const HIGH: Options = Options {
    flow: Flow::High,
    firmware: Firmware::Auto,
    printer: None,
};

const PLA: &str = r##"{
  "name": "addnorth PLA Economy", "filament_type": ["PLA"], "filament_vendor": ["addnorth"],
  "filament_density": ["1.24"], "filament_cost": ["23"], "default_filament_colour": ["#1E88E5"],
  "filament_flow_ratio": ["0.98", "0.98"], "nozzle_temperature": ["240", "240"],
  "nozzle_temperature_initial_layer": ["235", "235"], "textured_plate_temp": ["65"],
  "textured_plate_temp_initial_layer": ["66"], "hot_plate_temp": ["60"], "chamber_temperatures": ["0"],
  "enable_overhang_bridge_fan": ["1"], "overhang_fan_speed": ["90"], "fan_max_speed": ["80"],
  "filament_retraction_length": ["nil", "nil"], "filament_max_volumetric_speed": ["22", "22"],
  "pressure_advance": ["0.02"], "enable_pressure_advance": ["0"], "required_nozzle_HRC": ["3"],
  "filament_notes": "File Version:2.5; pack\nsecond \"line\""
}"##;

const PA: &str = r#"{
  "name": "addnorth PA Adura ", "filament_type": ["PA"], "nozzle_temperature": ["265"],
  "nozzle_temperature_initial_layer": ["265"], "chamber_temperatures": ["50"],
  "filament_retraction_length": ["1"], "filament_z_hop": ["0.4"], "filament_retraction_speed": ["nil"],
  "filament_max_volumetric_speed": ["8", "11"], "required_nozzle_HRC": ["40"]
}"#;

fn one(name: &str, text: &str) -> Profile {
    let mut all = resolve(&parse(name, text.as_bytes()).unwrap());
    all.retain(|p| !p.is_abstract());
    assert_eq!(all.len(), 1);
    all.remove(0)
}

fn origin<'a>(c: &'a Converted, key: &str) -> &'a Origin {
    &c.fields.iter().find(|f| f.key == key).unwrap().origin
}

// Bambu Studio → PrusaSlicer

#[test]
fn carries_bambu_values_over() {
    let c = convert(&one("a.json", PLA), NORMAL);
    for (key, value) in [
        ("temperature", "240"),
        ("first_layer_temperature", "235"),
        ("bed_temperature", "65"),
        ("first_layer_bed_temperature", "66"),
        ("chamber_temperature", "0"),
        ("extrusion_multiplier", "0.98"),
        ("bridge_fan_speed", "90"),
        ("fan_always_on", "1"),
        ("filament_vendor", "addnorth"),
    ] {
        assert_eq!(c.get(key), Some(value), "{key}");
    }
    assert_eq!(c.colour.as_deref(), Some("#1E88E5"));
    assert_eq!(
        c.get("filament_retract_length"),
        None,
        "nil must stay unset"
    );
}

#[test]
fn caps_flow_only_for_normal_hotends() {
    let profile = one("a.json", PLA);
    let normal = convert(&profile, NORMAL);
    assert_eq!(normal.get("filament_max_volumetric_speed"), Some("15"));
    assert!(matches!(
        origin(&normal, "filament_max_volumetric_speed"),
        Origin::Adjusted(_)
    ));
    assert_eq!(
        convert(&profile, HIGH).get("filament_max_volumetric_speed"),
        Some("22")
    );
}

#[test]
fn pressure_advance_matches_the_printer() {
    let profile = one("a.json", PLA);
    let gcode = |flow, firmware| {
        convert(
            &profile,
            Options {
                flow,
                firmware,
                printer: None,
            },
        )
        .get("start_filament_gcode")
        .map(str::to_owned)
    };
    assert_eq!(gcode(Flow::Normal, Firmware::Auto).unwrap(), "M900 K0.02");
    assert_eq!(gcode(Flow::High, Firmware::Auto).unwrap(), "M572 S0.02");
    assert_eq!(gcode(Flow::High, Firmware::Marlin).unwrap(), "M900 K0.02");
    assert_eq!(
        gcode(Flow::Normal, Firmware::Klipper).unwrap(),
        "SET_PRESSURE_ADVANCE ADVANCE=0.02"
    );
    assert_eq!(gcode(Flow::Normal, Firmware::Omit), None);
}

#[test]
fn abrasive_nylon() {
    let c = convert(&one("a.json", PA), HIGH);
    assert_eq!(c.name, "addnorth PA Adura");
    assert_eq!(c.get("filament_abrasive"), Some("1"));
    assert_eq!(c.get("fan_always_on"), Some("0"));
    assert_eq!(c.get("filament_retract_length"), Some("1"));
    assert_eq!(c.get("filament_retract_lift"), Some("0.4"));
    assert_eq!(c.get("filament_retract_speed"), None);
    assert!(c.notes.contains("Requires hardened nozzle"));
    // 8 and 11 differ per nozzle, which the user should know about.
    assert!(matches!(
        origin(&c, "filament_max_volumetric_speed"),
        Origin::Adjusted(_)
    ));
}

#[test]
fn explicit_fan_setting_beats_the_material_guess() {
    let c = convert(
        &one(
            "a.json",
            r#"{"filament_type":["ABS"],"reduce_fan_stop_start_freq":["1"]}"#,
        ),
        HIGH,
    );
    assert_eq!(c.get("fan_always_on"), Some("1"));
}

#[test]
fn missing_values_are_marked_and_fit_the_material() {
    let c = convert(&one("a.json", r#"{"filament_type":["ABS"]}"#), HIGH);
    assert_eq!(c.get("temperature"), Some("255"));
    assert_eq!(c.get("bed_temperature"), Some("100"));
    assert_eq!(origin(&c, "temperature"), &Origin::Default);
}

#[test]
fn prusa_text_is_quoted() {
    let text = render(&convert(&one("a.json", PLA), NORMAL));
    assert!(text.starts_with("[filament:addnorth PLA Economy]\n"));
    assert!(text.contains(r#"filament_notes = "File Version:2.5; pack\nsecond \"line\"\nConverted from Bambu Studio profile""#));
}

#[test]
fn hostile_values_cannot_add_settings() {
    let json = r#"{"name":"x]\n[print:evil","filament_type":["PLA\nfoo = 1"],"filament_vendor":["a\nb = 2"]}"#;
    let text = render(&convert(&one("a.json", json), NORMAL));
    assert_eq!(text.matches('[').count(), 1);
    assert!(
        !text
            .lines()
            .any(|l| l.starts_with("foo") || l.starts_with("b ="))
    );
}

// PrusaSlicer → Bambu Studio

const BUNDLE: &str = r##"
# comment
[print:0.20mm]
layer_height = 0.2
[filament:*common*]
filament_type = PLA
bed_temperature = 60
first_layer_bed_temperature = 60
fan_always_on = 1
[filament:*abrasive*]
filament_abrasive = 1
bed_temperature = 70
[filament:Prusament PLA @COREONE]
inherits = *common*; *abrasive*
temperature = 215
first_layer_temperature = 230
filament_colour = #FF8000
filament_max_volumetric_speed = 0
filament_retract_lift = nil
filament_retract_before_wipe = 70%
filament_shrinkage_compensation_xy = 0.4%
filament_notes = "a; b\nc"
start_filament_gcode = "M572 S{if nozzle_diameter[0]==0.6}0.02{elsif nozzle_diameter[0]==0.4}0.036{else}0{endif}\nM142 S36 ; heatbreak"
"##;

#[test]
fn converts_a_prusa_bundle_with_inheritance() {
    let c = convert(&one("b.ini", BUNDLE), NORMAL);
    for (key, value) in [
        ("nozzle_temperature", "215"),
        ("nozzle_temperature_initial_layer", "230"),
        ("nozzle_temperature_range_low", "195"),
        ("nozzle_temperature_range_high", "250"),
        ("textured_plate_temp", "70"),
        ("textured_plate_temp_initial_layer", "60"),
        ("cool_plate_temp", "0"),
        ("required_nozzle_HRC", "40"),
        ("reduce_fan_stop_start_freq", "1"),
        ("filament_max_volumetric_speed", "12"),
        ("filament_retract_before_wipe", "70%"),
        ("filament_shrink", "99.6%"),
        ("pressure_advance", "0.036"),
        ("default_filament_colour", "#FF8000"),
    ] {
        assert_eq!(c.get(key), Some(value), "{key}");
    }
    assert_eq!(c.get("filament_z_hop"), None);
    assert!(
        c.skipped.iter().any(|(k, _)| k == "start_filament_gcode"),
        "M142 is lost"
    );
}

#[test]
fn bambu_json_is_importable() {
    let c = convert(&one("b.ini", BUNDLE), NORMAL);
    let json: serde_json::Value = serde_json::from_str(&render(&c)).unwrap();
    // An @ would tie the preset to a printer called "COREONE".
    assert_eq!(json["name"], "Prusament PLA (COREONE)");
    assert_eq!(json["filament_settings_id"][0], json["name"]);
    assert_eq!(json["version"], "2.0.0.0");
    assert_eq!(
        json["filament_notes"],
        "a; b\nc\nConverted from PrusaSlicer profile"
    );
}

/// The AMS dialog lists a custom filament when `compatible_printers` names the
/// printer's preset and the name has an `@` with unique text before it.
#[test]
fn a_chosen_printer_puts_the_filament_in_the_ams_list() {
    let options = Options {
        printer: Some("Bambu Lab P3C"),
        ..NORMAL
    };
    let c = convert(&one("b.ini", BUNDLE), options);
    let json: serde_json::Value = serde_json::from_str(&render(&c)).unwrap();
    assert_eq!(json["name"], "Prusament PLA (COREONE) @Bambu Lab P3C");
    assert_eq!(json["filament_settings_id"][0], json["name"]);
    assert_eq!(
        json["compatible_printers"],
        serde_json::json!([
            "Bambu Lab P3C 0.2 nozzle",
            "Bambu Lab P3C 0.4 nozzle",
            "Bambu Lab P3C 0.6 nozzle",
            "Bambu Lab P3C 0.8 nozzle"
        ])
    );

    let names: Vec<_> = parse("a.zip", &export(&[c.clone(), c]).unwrap().bytes)
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(
        names,
        [
            "Prusament PLA (COREONE) @Bambu Lab P3C",
            "Prusament PLA (COREONE) (2) @Bambu Lab P3C"
        ]
    );
}

#[test]
fn without_a_printer_filaments_fit_all_of_them() {
    let c = convert(&one("b.ini", BUNDLE), NORMAL);
    assert!(!render(&c).contains("compatible_printers"));
    let to_prusa = Options {
        printer: Some("Bambu Lab P3C"),
        ..NORMAL
    };
    let pla = one("a.json", PLA);
    assert_eq!(
        render(&convert(&pla, to_prusa)),
        render(&convert(&pla, NORMAL))
    );
}

#[test]
fn reads_a_flat_preset() {
    let c = one(
        "My PETG.ini",
        "filament_type = PET;PLA\ntemperature = 240,210\nfilament_settings_id = \"\"\n",
    );
    assert_eq!(c.name, "My PETG");
    let c = convert(&c, NORMAL);
    assert_eq!(c.get("filament_type"), Some("PETG"));
    assert_eq!(c.get("nozzle_temperature"), Some("240"));
}

#[test]
fn ignores_linear_advance_1_values() {
    let ini = "filament_type = PLA\nstart_filament_gcode = \"M900 K{if printer_notes=~/.*BOWDEN.*/}200{else}30{endif}\"";
    assert_eq!(
        convert(&one("a.ini", ini), NORMAL).get("pressure_advance"),
        None
    );
}

// Shared behaviour

#[test]
fn round_trip_keeps_the_settings_both_slicers_share() {
    let there = convert(&one("a.json", PLA), HIGH);
    let back = convert(&one("a.ini", &render(&there)), HIGH);
    let original = one("a.json", PLA);
    for key in [
        "filament_type",
        "filament_vendor",
        "filament_density",
        "filament_flow_ratio",
        "nozzle_temperature",
        "nozzle_temperature_initial_layer",
        "textured_plate_temp",
        "textured_plate_temp_initial_layer",
        "overhang_fan_speed",
        "fan_max_speed",
        "filament_max_volumetric_speed",
        "pressure_advance",
        "default_filament_colour",
    ] {
        assert_eq!(back.get(key), original.get(key), "{key}");
    }
}

#[test]
fn parents_can_come_from_other_files() {
    let child = parse(
        "c.json",
        br#"{"type":"filament","name":"Child","inherits":"Base","nozzle_temperature":["nil","9"]}"#,
    )
    .unwrap();
    let alone = convert(&resolve(&child)[0], HIGH);
    assert!(alone.warnings[0].contains("Base"));
    let base = parse(
        "b.json",
        br#"{"type":"filament","name":"Base","nozzle_temperature":["222"]}"#,
    )
    .unwrap();
    let both = resolve(&[child, base].concat());
    let c = convert(&both[0], HIGH);
    assert_eq!(c.get("temperature"), Some("222"));
    assert!(c.warnings.is_empty());
}

#[test]
fn inheritance_cycles_end() {
    let ini = "[filament:A]\ninherits = B\ntemperature = 1\n[filament:B]\ninherits = A\nbed_temperature = 2\n";
    let all = resolve(&parse("a.ini", ini.as_bytes()).unwrap());
    assert_eq!(all[0].get("bed_temperature"), Some("2"));
}

#[test]
fn several_bambu_profiles_become_a_readable_archive() {
    let c = convert(&one("b.ini", BUNDLE), NORMAL);
    let file = export(&[c.clone(), c]).unwrap();
    assert!(file.file_name.ends_with(".zip"));
    let names: Vec<_> = parse(&file.file_name, &file.bytes)
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(
        names,
        ["Prusament PLA (COREONE)", "Prusament PLA (COREONE) (2)"]
    );
}

#[test]
fn rejects_files_that_are_not_filaments() {
    for (name, text) in [
        ("a.json", "{ nope"),
        ("a.json", "[1]"),
        ("a.json", r#"{"type":"process","name":"x"}"#),
        ("a.json", r#"{"dependencies":{}}"#),
        ("a.ini", "layer_height = 0.2"),
        ("a.ini", "[print:x]\nlayer_height = 0.2"),
        ("a.txt", ""),
        ("a.zip", "PK\u{3}\u{4}garbage"),
    ] {
        assert!(parse(name, text.as_bytes()).is_err(), "{text}");
    }
    assert!(parse("a.bin", &[0xff, 0xfe, 0x00]).is_err());
}
