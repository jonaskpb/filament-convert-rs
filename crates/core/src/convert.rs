use std::collections::BTreeSet;

use crate::gcode;
use crate::material::{self, Typical};
use crate::profile::{Format, Profile};

/// The ceiling for hotends such as the V6 on an MK3S or MINI+, in mm³/s.
const NORMAL_FLOW_LIMIT: f64 = 15.0;

/// Which class of Prusa hotend a PrusaSlicer profile is written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Normal,
    High,
}

/// How pressure advance is written into PrusaSlicer's filament start G-code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Firmware {
    /// `M900` for normal flow printers, `M572` for high flow printers.
    Auto,
    Marlin,
    Buddy,
    Klipper,
    Omit,
}

/// The printers Bambu Studio knows, under its own names.
pub const BAMBU_PRINTERS: [&str; 16] = [
    "Bambu Lab A1",
    "Bambu Lab A1 mini",
    "Bambu Lab A2L",
    "Bambu Lab H2C",
    "Bambu Lab H2D",
    "Bambu Lab H2D Pro",
    "Bambu Lab H2S",
    "Bambu Lab H3C",
    "Bambu Lab P1P",
    "Bambu Lab P1S",
    "Bambu Lab P2S",
    "Bambu Lab P3C",
    "Bambu Lab X1",
    "Bambu Lab X1 Carbon",
    "Bambu Lab X1E",
    "Bambu Lab X2D",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Only applies when writing PrusaSlicer profiles.
    pub flow: Flow,
    /// Only applies when writing PrusaSlicer profiles.
    pub firmware: Firmware,
    /// One of [`BAMBU_PRINTERS`]. Only applies when writing Bambu Studio profiles,
    /// which stay compatible with every printer without it.
    pub printer: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Material,
    Temperature,
    Cooling,
    Retraction,
    Motion,
}

impl Group {
    pub const ALL: [Self; 5] = [
        Self::Material,
        Self::Temperature,
        Self::Cooling,
        Self::Retraction,
        Self::Motion,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Material => "Material",
            Self::Temperature => "Temperature",
            Self::Cooling => "Cooling",
            Self::Retraction => "Retraction",
            Self::Motion => "Speed and flow",
        }
    }
}

/// Where a converted value came from.
#[derive(Clone, Debug, PartialEq)]
pub enum Origin {
    /// Same value, new name.
    Carried,
    /// Derived from the source; the text says how.
    Adjusted(String),
    /// Not in the source, so a typical value was filled in.
    Default,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub group: Group,
    pub label: &'static str,
    pub unit: &'static str,
    /// Source setting and its value, when there was one.
    pub source: Option<(String, String)>,
    pub key: &'static str,
    pub value: String,
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Converted {
    /// The format this was converted *to*.
    pub format: Format,
    pub name: String,
    /// The only Bambu Lab printer this is for. `None` means any.
    pub printer: Option<&'static str>,
    /// `#RRGGBB`, when the profile defines one.
    pub colour: Option<String>,
    pub fields: Vec<Field>,
    pub notes: String,
    pub warnings: Vec<String>,
    /// Source settings with no counterpart in the target slicer.
    pub skipped: Vec<(String, String)>,
}

impl Converted {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|f| f.key == key)
            .map(|f| f.value.as_str())
    }
}

/// Converts a profile to the other slicer's format.
pub fn convert(profile: &Profile, options: Options) -> Converted {
    let mut c = Converter::new(profile);
    let name = match profile.format {
        Format::Bambu => {
            to_prusa(&mut c, options);
            clean_name(&profile.name)
        }
        Format::Prusa => {
            to_bambu(&mut c);
            bambu_name(&profile.name)
        }
    };
    let mut converted = c.finish(name);
    if converted.format == Format::Bambu {
        converted.printer = options.printer;
    }
    converted
}

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Int,
    Float,
    Percent,
    Bool,
}

struct Converter<'a> {
    source: &'a Profile,
    group: Group,
    used: BTreeSet<&'static str>,
    fields: Vec<Field>,
    extra_notes: Vec<&'static str>,
    warnings: Vec<String>,
}

impl<'a> Converter<'a> {
    fn new(source: &'a Profile) -> Self {
        Self {
            source,
            group: Group::Material,
            used: BTreeSet::new(),
            fields: Vec::new(),
            extra_notes: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// Reads a source value and marks it as handled.
    fn read(&mut self, key: &'static str) -> Option<&'a str> {
        self.used.insert(key);
        self.source.get(key)
    }

    fn number(&mut self, key: &'static str) -> Option<f64> {
        parse_number(self.read(key)?)
    }

    fn push(
        &mut self,
        (label, unit): (&'static str, &'static str),
        source_key: Option<&'static str>,
        key: &'static str,
        value: impl Into<String>,
        origin: Origin,
    ) {
        let source = source_key.and_then(|k| Some((k.to_owned(), self.source.get(k)?.to_owned())));
        self.fields.push(Field {
            group: self.group,
            label,
            unit,
            source,
            key,
            // A line break would let a value smuggle extra settings into an INI file.
            value: value.into().replace(['\n', '\r'], " "),
            origin,
        });
    }

    /// Copies a setting if the source has a usable value. Returns whether it did.
    fn copy(
        &mut self,
        label: (&'static str, &'static str),
        kind: Kind,
        from: &'static str,
        to: &'static str,
    ) -> bool {
        let Some(raw) = self.read(from) else {
            return false;
        };
        let Some(value) = normalise(kind, raw) else {
            self.warnings
                .push(format!("{from} has an unreadable value and was ignored."));
            return false;
        };
        let origin = if self.varies(from) {
            Origin::Adjusted("The source has one value per nozzle. The first is used.".into())
        } else {
            Origin::Carried
        };
        self.push(label, Some(from), to, value, origin);
        true
    }

    /// Like [`Self::copy`], but fills in a fallback so the output is complete.
    fn copy_or(
        &mut self,
        label: (&'static str, &'static str),
        kind: Kind,
        from: &'static str,
        to: &'static str,
        fallback: &str,
    ) {
        if !self.copy(label, kind, from, to) {
            self.push(label, None, to, fallback, Origin::Default);
        }
    }

    fn varies(&self, key: &str) -> bool {
        self.source.values.get(key).is_some_and(|values| {
            values
                .iter()
                .any(|v| v != &values[0] && v != "nil" && !v.is_empty())
        })
    }

    fn finish(mut self, name: String) -> Converted {
        let target = self.source.format.other();
        self.used.insert("filament_notes");
        let mut notes: Vec<String> = Vec::new();
        notes.extend(
            self.source
                .get("filament_notes")
                .map(|n| n.replace('\r', "")),
        );
        notes.extend(self.extra_notes.iter().map(|&n| n.to_owned()));
        notes.push(format!(
            "Converted from {} profile",
            self.source.format.app_name()
        ));

        let defaults = self
            .fields
            .iter()
            .filter(|f| f.origin == Origin::Default)
            .count();
        if defaults > 0
            && let Some(parent) = self.source.missing_parents.first()
        {
            self.warnings.insert(
                0,
                format!(
                    "This profile builds on \u{201c}{parent}\u{201d}, which is not loaded. \
                     {defaults} settings use typical values until you add it."
                ),
            );
        }

        let colour_key = match self.source.format {
            Format::Bambu => "default_filament_colour",
            Format::Prusa => "filament_colour",
        };
        Converted {
            format: target,
            name,
            printer: None,
            colour: self
                .source
                .get(colour_key)
                .filter(|c| is_hex_colour(c))
                .map(str::to_owned),
            notes: notes.join("\n"),
            warnings: self.warnings,
            skipped: skipped(self.source, &self.used),
            fields: self.fields,
        }
    }
}

/// Retraction overrides exist one-to-one in both slicers and are optional in both.
const RETRACTION: [((&str, &str), Kind, &str, &str); 9] = [
    (
        ("Length", "mm"),
        Kind::Float,
        "filament_retraction_length",
        "filament_retract_length",
    ),
    (
        ("Retract speed", "mm/s"),
        Kind::Float,
        "filament_retraction_speed",
        "filament_retract_speed",
    ),
    (
        ("Deretract speed", "mm/s"),
        Kind::Float,
        "filament_deretraction_speed",
        "filament_deretract_speed",
    ),
    (
        ("Z hop", "mm"),
        Kind::Float,
        "filament_z_hop",
        "filament_retract_lift",
    ),
    (
        ("Minimum travel", "mm"),
        Kind::Float,
        "filament_retraction_minimum_travel",
        "filament_retract_before_travel",
    ),
    (
        ("Extra on restart", "mm"),
        Kind::Float,
        "filament_retract_restart_extra",
        "filament_retract_restart_extra",
    ),
    (
        ("On layer change", ""),
        Kind::Bool,
        "filament_retract_when_changing_layer",
        "filament_retract_layer_change",
    ),
    (("Wipe", ""), Kind::Bool, "filament_wipe", "filament_wipe"),
    (
        ("Retract before wipe", ""),
        Kind::Percent,
        "filament_retract_before_wipe",
        "filament_retract_before_wipe",
    ),
];

fn to_prusa(c: &mut Converter, options: Options) {
    let material = c.read("filament_type").unwrap_or("PLA");
    let typical = material::typical(material);

    c.group = Group::Material;
    material_type(c, material, material::to_prusa(material));
    copy_material(c, "filament_flow_ratio", "extrusion_multiplier", &typical);
    c.copy(
        ("Colour", ""),
        Kind::Text,
        "default_filament_colour",
        "filament_colour",
    );
    if let Some(shrink) = c.number("filament_shrink").filter(|s| *s != 100.0) {
        c.push(
            ("Shrinkage", ""),
            Some("filament_shrink"),
            "filament_shrinkage_compensation_xy",
            format!("{}%", tidy(100.0 - shrink)),
            Origin::Adjusted("Bambu stores the remaining size, PrusaSlicer the loss.".into()),
        );
    }
    if c.number("required_nozzle_HRC")
        .is_some_and(|hrc| hrc >= 40.0)
    {
        c.push(
            ("Abrasive", ""),
            Some("required_nozzle_HRC"),
            "filament_abrasive",
            "1",
            Origin::Adjusted("Needs a nozzle of at least 40 HRC.".into()),
        );
        c.extra_notes.push("Requires hardened nozzle (HRC >= 40)");
        c.warnings
            .push("This filament needs a hardened nozzle.".into());
    }

    c.group = Group::Temperature;
    nozzle_temperatures(
        c,
        ["nozzle_temperature_initial_layer", "nozzle_temperature"],
        ["first_layer_temperature", "temperature"],
        typical.nozzle,
    );
    // The textured PEI plate is the closest match for Prusa's sheets.
    let textured = c.source.get("textured_plate_temp").is_some();
    c.used
        .extend(["hot_plate_temp", "hot_plate_temp_initial_layer"]);
    let (first, other) = if textured {
        ("textured_plate_temp_initial_layer", "textured_plate_temp")
    } else {
        ("hot_plate_temp_initial_layer", "hot_plate_temp")
    };
    let bed = c.source.get(other).unwrap_or(typical.bed);
    c.copy_or(
        ("Bed, first layer", "°C"),
        Kind::Int,
        first,
        "first_layer_bed_temperature",
        bed,
    );
    c.copy_or(
        ("Bed", "°C"),
        Kind::Int,
        other,
        "bed_temperature",
        typical.bed,
    );
    c.copy(
        ("Chamber", "°C"),
        Kind::Int,
        "chamber_temperatures",
        "chamber_temperature",
    );

    c.group = Group::Cooling;
    c.copy_or(
        ("Slow down for cooling", ""),
        Kind::Bool,
        "slow_down_for_layer_cooling",
        "cooling",
        "1",
    );
    if !c.copy(
        ("Fan always on", ""),
        Kind::Bool,
        "reduce_fan_stop_start_freq",
        "fan_always_on",
    ) {
        let always_on = if material::needs_little_fan(material) {
            "0"
        } else {
            "1"
        };
        c.push(
            ("Fan always on", ""),
            None,
            "fan_always_on",
            always_on,
            Origin::Default,
        );
    }
    c.copy_or(
        ("Fan minimum", "%"),
        Kind::Int,
        "fan_min_speed",
        "min_fan_speed",
        "100",
    );
    c.copy_or(
        ("Fan maximum", "%"),
        Kind::Int,
        "fan_max_speed",
        "max_fan_speed",
        "100",
    );
    let bridge_source = if c.read("enable_overhang_bridge_fan") == Some("0") {
        "fan_max_speed"
    } else {
        "overhang_fan_speed"
    };
    c.used.insert("overhang_fan_speed");
    c.copy_or(
        ("Fan for bridges", "%"),
        Kind::Int,
        bridge_source,
        "bridge_fan_speed",
        "100",
    );
    copy_layers(
        c,
        [
            ("close_fan_the_first_x_layers", "disable_fan_first_layers"),
            ("full_fan_speed_layer", "full_fan_speed_layer"),
            ("fan_cooling_layer_time", "fan_below_layer_time"),
            ("slow_down_layer_time", "slowdown_below_layer_time"),
            ("slow_down_min_speed", "min_print_speed"),
        ],
    );

    c.group = Group::Retraction;
    for (label, kind, bambu, prusa) in RETRACTION {
        c.copy(label, kind, bambu, prusa);
    }

    c.group = Group::Motion;
    let label = ("Maximum flow", "mm³/s");
    let (from, to) = (
        "filament_max_volumetric_speed",
        "filament_max_volumetric_speed",
    );
    match c.number(from) {
        Some(native) if options.flow == Flow::Normal && native > NORMAL_FLOW_LIMIT => c.push(
            label,
            Some(from),
            to,
            tidy(NORMAL_FLOW_LIMIT),
            Origin::Adjusted("Limited to what a normal flow hotend can melt.".into()),
        ),
        // PrusaSlicer would read 0 as "no limit".
        Some(native) if native > 0.0 => {
            c.copy(label, Kind::Float, from, to);
        }
        _ => c.push(label, None, to, typical.flow, Origin::Default),
    }
    c.used.insert("enable_pressure_advance");
    if let Some(value) = c.number("pressure_advance").filter(|v| *v > 0.0) {
        let command = match (options.firmware, options.flow) {
            (Firmware::Omit, _) => None,
            (Firmware::Marlin, _) | (Firmware::Auto, Flow::Normal) => Some("M900 K"),
            (Firmware::Buddy, _) | (Firmware::Auto, Flow::High) => Some("M572 S"),
            (Firmware::Klipper, _) => Some("SET_PRESSURE_ADVANCE ADVANCE="),
        };
        if let Some(command) = command {
            c.push(
                ("Pressure advance", ""),
                Some("pressure_advance"),
                "start_filament_gcode",
                format!("{command}{}", tidy(value)),
                Origin::Adjusted(
                    "Written as start G-code. Bambu printers calibrate this themselves, \
                     so treat it as a starting point."
                        .into(),
                ),
            );
        }
    }
}

fn to_bambu(c: &mut Converter) {
    let material = c.read("filament_type").unwrap_or("PLA");
    let typical = material::typical(material);
    let nozzle = c.source.get("temperature").and_then(parse_number);
    let material = material::to_bambu(material, nozzle);

    c.group = Group::Material;
    let original = c.source.get("filament_type").unwrap_or("PLA");
    material_type(c, original, material);
    copy_material(c, "extrusion_multiplier", "filament_flow_ratio", &typical);
    c.copy(
        ("Colour", ""),
        Kind::Text,
        "filament_colour",
        "default_filament_colour",
    );
    if let Some(loss) = c
        .number("filament_shrinkage_compensation_xy")
        .filter(|s| *s != 0.0)
    {
        c.push(
            ("Shrinkage", ""),
            Some("filament_shrinkage_compensation_xy"),
            "filament_shrink",
            format!("{}%", tidy(100.0 - loss)),
            Origin::Adjusted("PrusaSlicer stores the loss, Bambu the remaining size.".into()),
        );
    }
    if c.read("filament_abrasive") == Some("1") {
        c.push(
            ("Abrasive", ""),
            Some("filament_abrasive"),
            "required_nozzle_HRC",
            "40",
            Origin::Adjusted("Bambu states the nozzle hardness it needs.".into()),
        );
        c.warnings
            .push("This filament needs a hardened nozzle.".into());
    }

    c.group = Group::Temperature;
    nozzle_temperatures(
        c,
        ["first_layer_temperature", "temperature"],
        ["nozzle_temperature_initial_layer", "nozzle_temperature"],
        typical.nozzle,
    );
    // Bambu warns when the nozzle temperature leaves this range, so centre it.
    let temperatures: Vec<f64> = c
        .fields
        .iter()
        .filter(|f| f.key.starts_with("nozzle_temperature"))
        .filter_map(|f| parse_number(&f.value))
        .collect();
    let low = temperatures.iter().copied().fold(f64::INFINITY, f64::min) - 20.0;
    let high = temperatures.iter().copied().fold(0.0, f64::max) + 20.0;
    for (label, key, value) in [
        (
            "Recommended from",
            "nozzle_temperature_range_low",
            low.max(0.0),
        ),
        ("Recommended to", "nozzle_temperature_range_high", high),
    ] {
        c.push(
            (label, "°C"),
            None,
            key,
            tidy(value),
            Origin::Adjusted("20 °C either side of the printing temperature.".into()),
        );
    }
    let bed = c.source.get("bed_temperature").unwrap_or(typical.bed);
    for (first, other, plate, plate_first) in [
        (
            "hot_plate_temp_initial_layer",
            "hot_plate_temp",
            "Smooth plate",
            "Smooth plate, first layer",
        ),
        (
            "textured_plate_temp_initial_layer",
            "textured_plate_temp",
            "Textured plate",
            "Textured plate, first layer",
        ),
        (
            "eng_plate_temp_initial_layer",
            "eng_plate_temp",
            "Engineering plate",
            "Engineering plate, first layer",
        ),
    ] {
        c.copy_or(
            (plate_first, "°C"),
            Kind::Int,
            "first_layer_bed_temperature",
            first,
            bed,
        );
        c.copy_or(
            (plate, "°C"),
            Kind::Int,
            "bed_temperature",
            other,
            typical.bed,
        );
    }
    // Without these, Bambu Studio would fall back to 35 °C for every material.
    for key in [
        "cool_plate_temp_initial_layer",
        "cool_plate_temp",
        "supertack_plate_temp_initial_layer",
        "supertack_plate_temp",
    ] {
        c.push(
            (
                if key.starts_with("cool") {
                    "Cool plate"
                } else {
                    "SuperTack plate"
                },
                "°C",
            ),
            None,
            key,
            "0",
            Origin::Adjusted("Prusa has no such plate. 0 marks it as unsupported.".into()),
        );
    }
    c.copy(
        ("Chamber", "°C"),
        Kind::Int,
        "chamber_temperature",
        "chamber_temperatures",
    );

    c.group = Group::Cooling;
    c.copy_or(
        ("Slow down for cooling", ""),
        Kind::Bool,
        "cooling",
        "slow_down_for_layer_cooling",
        "1",
    );
    let always_on = if material::needs_little_fan(material) {
        "0"
    } else {
        "1"
    };
    c.copy_or(
        ("Fan always on", ""),
        Kind::Bool,
        "fan_always_on",
        "reduce_fan_stop_start_freq",
        always_on,
    );
    c.copy_or(
        ("Fan minimum", "%"),
        Kind::Int,
        "min_fan_speed",
        "fan_min_speed",
        "35",
    );
    c.copy_or(
        ("Fan maximum", "%"),
        Kind::Int,
        "max_fan_speed",
        "fan_max_speed",
        "100",
    );
    c.copy_or(
        ("Fan for bridges", "%"),
        Kind::Int,
        "bridge_fan_speed",
        "overhang_fan_speed",
        "100",
    );
    c.push(
        ("Separate bridge fan", ""),
        None,
        "enable_overhang_bridge_fan",
        "1",
        Origin::Adjusted("Bambu needs this switch for the bridge fan speed.".into()),
    );
    copy_layers(
        c,
        [
            ("disable_fan_first_layers", "close_fan_the_first_x_layers"),
            ("full_fan_speed_layer", "full_fan_speed_layer"),
            ("fan_below_layer_time", "fan_cooling_layer_time"),
            ("slowdown_below_layer_time", "slow_down_layer_time"),
            ("min_print_speed", "slow_down_min_speed"),
        ],
    );

    c.group = Group::Retraction;
    for (label, kind, bambu, prusa) in RETRACTION {
        c.copy(label, kind, prusa, bambu);
    }

    c.group = Group::Motion;
    let label = ("Maximum flow", "mm³/s");
    let key = "filament_max_volumetric_speed";
    match c.number(key) {
        Some(limit) if limit > 0.0 => {
            c.copy(label, Kind::Float, key, key);
        }
        Some(_) => c.push(
            label,
            Some(key),
            key,
            typical.flow,
            Origin::Adjusted(
                "PrusaSlicer had no limit. This is a safe value for the material.".into(),
            ),
        ),
        None => c.push(label, None, key, typical.flow, Origin::Default),
    }
    let start = c.source.get("start_filament_gcode").unwrap_or("");
    if let Some(value) = gcode::pressure_advance(start) {
        c.push(
            ("Pressure advance", ""),
            Some("start_filament_gcode"),
            "pressure_advance",
            value,
            Origin::Adjusted(
                "Read from the start G-code. Bambu's own calibration replaces it.".into(),
            ),
        );
    }
    if !gcode::has_other_commands(start) {
        c.used.insert("start_filament_gcode");
    }
}

fn material_type(c: &mut Converter, original: &str, translated: &str) {
    let known = c.source.get("filament_type").is_some();
    let origin = match (known, original == translated) {
        (false, _) => Origin::Default,
        (true, true) => Origin::Carried,
        (true, false) => Origin::Adjusted(format!(
            "{} calls this material {translated}.",
            c.source.format.other().app_name()
        )),
    };
    c.push(
        ("Type", ""),
        Some("filament_type"),
        "filament_type",
        translated,
        origin,
    );
}

/// Settings that share a name in both slicers, plus the flow multiplier.
fn copy_material(
    c: &mut Converter,
    flow_from: &'static str,
    flow_to: &'static str,
    typical: &Typical,
) {
    c.copy(
        ("Vendor", ""),
        Kind::Text,
        "filament_vendor",
        "filament_vendor",
    );
    c.copy_or(
        ("Diameter", "mm"),
        Kind::Float,
        "filament_diameter",
        "filament_diameter",
        "1.75",
    );
    if c.number("filament_density") == Some(0.0) {
        c.push(
            ("Density", "g/cm³"),
            Some("filament_density"),
            "filament_density",
            typical.density,
            Origin::Adjusted("The source leaves it at 0. This is typical for the material.".into()),
        );
    } else {
        c.copy_or(
            ("Density", "g/cm³"),
            Kind::Float,
            "filament_density",
            "filament_density",
            typical.density,
        );
    }
    c.copy(
        ("Cost", "per kg"),
        Kind::Float,
        "filament_cost",
        "filament_cost",
    );
    c.copy(
        ("Soluble", ""),
        Kind::Bool,
        "filament_soluble",
        "filament_soluble",
    );
    c.copy_or(("Flow ratio", ""), Kind::Float, flow_from, flow_to, "1");
}

fn nozzle_temperatures(
    c: &mut Converter,
    [first_from, from]: [&'static str; 2],
    [first_to, to]: [&'static str; 2],
    typical: &str,
) {
    let other = c.source.get(from).unwrap_or(typical);
    c.copy_or(
        ("Nozzle, first layer", "°C"),
        Kind::Int,
        first_from,
        first_to,
        other,
    );
    c.copy_or(("Nozzle", "°C"), Kind::Int, from, to, typical);
}

fn copy_layers(c: &mut Converter, keys: [(&'static str, &'static str); 5]) {
    let rows = [
        (("Fan off for first", "layers"), Kind::Int, "1"),
        (("Full fan from layer", ""), Kind::Int, "0"),
        (("Fan on below", "s/layer"), Kind::Int, "60"),
        (("Slow down below", "s/layer"), Kind::Int, "8"),
        (("Slowest print speed", "mm/s"), Kind::Float, "15"),
    ];
    for ((label, kind, fallback), (from, to)) in rows.into_iter().zip(keys) {
        c.copy_or(label, kind, from, to, fallback);
    }
}

fn normalise(kind: Kind, raw: &str) -> Option<String> {
    match kind {
        Kind::Text => Some(raw.trim().to_owned()),
        Kind::Int => parse_number(raw).map(|n| tidy(n.round())),
        Kind::Float => parse_number(raw).map(tidy),
        Kind::Percent => parse_number(raw).map(|n| format!("{}%", tidy(n))),
        Kind::Bool => match raw {
            "1" | "true" => Some("1".into()),
            "0" | "false" => Some("0".into()),
            _ => None,
        },
    }
}

fn parse_number(raw: &str) -> Option<f64> {
    let number: f64 = raw.trim().trim_end_matches('%').parse().ok()?;
    number.is_finite().then_some(number)
}

/// Prints without floating point noise: `99.60000000000001` → `99.6`.
fn tidy(number: f64) -> String {
    ((number * 1e6).round() / 1e6).to_string()
}

fn is_hex_colour(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Neither slicer accepts these characters in a preset name.
fn clean_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | '[' | ']' | ':' | '/' | '\\' | '|' | '?' | '*' | '"' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let clean = clean.trim();
    if clean.is_empty() { "Filament" } else { clean }.to_owned()
}

/// Bambu Studio reads the text after `@` as the only compatible printer, which
/// would hide `Prusament PLA @COREONE` from every Bambu printer.
fn bambu_name(name: &str) -> String {
    let name = clean_name(name);
    match name.split_once('@') {
        Some((base, printer)) if !base.trim().is_empty() && !printer.trim().is_empty() => {
            format!("{} ({})", base.trim(), printer.replace('@', " ").trim())
        }
        _ => clean_name(&name.replace('@', " ")),
    }
}

fn skipped(source: &Profile, used: &BTreeSet<&'static str>) -> Vec<(String, String)> {
    source
        .values
        .keys()
        .filter(|key| !used.contains(key.as_str()))
        .filter(|key| match source.format {
            Format::Bambu => {
                !matches!(
                    key.as_str(),
                    "from"
                        | "version"
                        | "instantiation"
                        | "is_custom_defined"
                        | "setting_id"
                        | "filament_id"
                        | "filament_settings_id"
                        | "base_id"
                        | "description"
                ) && !key.starts_with("compatible_print")
            }
            // A full config export also holds print and printer settings.
            Format::Prusa => {
                (key.starts_with("filament_") && *key != "filament_settings_id")
                    || key.starts_with("overhang_fan_speed")
                    || key.starts_with("chamber_")
                    || matches!(
                        key.as_str(),
                        "start_filament_gcode"
                            | "end_filament_gcode"
                            | "enable_dynamic_fan_speeds"
                            | "idle_temperature"
                    )
            }
        })
        .filter_map(|key| Some((key.clone(), source.get(key)?.to_owned())))
        .collect()
}
