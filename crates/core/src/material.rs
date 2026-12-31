//! Material names and the fallbacks used when a profile leaves a value out.

pub struct Typical {
    pub nozzle: &'static str,
    pub bed: &'static str,
    pub density: &'static str,
    /// Conservative volumetric speed in mm³/s for an ordinary 0.4 mm nozzle.
    pub flow: &'static str,
}

/// The polymer without fibre or grade suffixes: `PA6-CF` → `PA`.
pub fn family(material: &str) -> &'static str {
    let upper = material.to_ascii_uppercase();
    let base = upper.split(['-', ' ', '+']).next().unwrap_or("");
    match base {
        "PA" | "PA6" | "PA11" | "PA12" | "PA66" | "PPA" | "NYLON" => "PA",
        "TPU" | "TPE" | "TPC" | "FLEX" | "PEBA" => "TPU",
        "PETG" | "PCTG" | "CPE" | "NGEN" => "PETG",
        "PET" => "PET",
        "ABS" => "ABS",
        "ASA" => "ASA",
        "HIPS" => "HIPS",
        "PC" => "PC",
        "PVDF" => "PVDF",
        _ => "PLA",
    }
}

pub fn typical(material: &str) -> Typical {
    let (nozzle, bed, density, flow) = match family(material) {
        "PETG" => ("240", "80", "1.27", "8"),
        "PET" => ("275", "85", "1.35", "8"),
        "ABS" => ("255", "100", "1.04", "11"),
        "ASA" => ("260", "105", "1.07", "11"),
        "HIPS" => ("230", "100", "1.04", "11"),
        "PA" => ("270", "100", "1.12", "8"),
        "PC" => ("275", "110", "1.2", "8"),
        "PVDF" => ("250", "100", "1.78", "8"),
        "TPU" => ("230", "50", "1.21", "3"),
        _ => ("215", "60", "1.24", "12"),
    };
    Typical {
        nozzle,
        bed,
        density,
        flow,
    }
}

/// Materials that warp or split when the part fan never stops.
pub fn needs_little_fan(material: &str) -> bool {
    matches!(
        family(material),
        "ABS" | "ASA" | "PA" | "PC" | "PVDF" | "HIPS"
    )
}

pub fn to_prusa(material: &str) -> &str {
    // PrusaSlicer's own start G-code checks for the literal "FLEX".
    match material {
        "TPU" | "TPU-AMS" => "FLEX",
        other => other,
    }
}

pub fn to_bambu(material: &str, nozzle: Option<f64>) -> &str {
    match material {
        "FLEX" => "TPU",
        "NYLON" => "PA",
        // Older PrusaSlicer profiles file PETG under PET. Real PET prints much hotter.
        "PET" if nozzle.is_some_and(|t| t < 265.0) => "PETG",
        other => other,
    }
}
