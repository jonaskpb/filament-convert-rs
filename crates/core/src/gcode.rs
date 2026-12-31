//! Finds a pressure advance value inside PrusaSlicer filament start G-code.

/// Klipper and linear advance 1.5 values stay well below this. Anything larger is
/// a `K` for the old linear advance 1.0, which uses a different unit.
const MAX_PLAUSIBLE: f64 = 2.0;

/// Returns the value for a 0.4 mm nozzle, trimmed of trailing noise.
pub fn pressure_advance(gcode: &str) -> Option<String> {
    let mut found = None;
    for line in gcode.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        if let Some(argument) = argument(line)
            && let Some(value) = pick(argument)
        {
            // Files that support several printers put the newer M572 after M900.
            found = Some(value);
        }
    }
    found
}

/// True when the G-code does more than set pressure advance.
pub fn has_other_commands(gcode: &str) -> bool {
    gcode.lines().any(|line| {
        let line = line.split(';').next().unwrap_or("").trim();
        let only_template =
            line.starts_with('{') && line.ends_with('}') && argument(line).is_none();
        !line.is_empty() && !only_template && argument(line).is_none()
    })
}

fn argument(line: &str) -> Option<&str> {
    [
        ("M900", "K"),
        ("M572", "S"),
        ("SET_PRESSURE_ADVANCE", "ADVANCE="),
    ]
    .into_iter()
    .find_map(|(command, parameter)| {
        let start = line.find(command)? + command.len();
        let rest = &line[start..];
        Some(rest[rest.find(parameter)? + parameter.len()..].trim_start())
    })
}

/// Reads a plain number, or the best branch of `{if …}0.05{elsif …}0.03{else}0{endif}`.
fn pick(argument: &str) -> Option<String> {
    if !argument.starts_with('{') {
        return plausible(argument);
    }
    let mut fallback = None;
    for branch in argument.split('{').skip(1) {
        let (condition, value) = branch.split_once('}')?;
        let condition = condition.replace(' ', "");
        if condition.starts_with("endif") {
            break;
        }
        // Bowden and MINI branches describe a different extruder.
        if condition.contains("MINI") || condition.contains("BOWDEN") {
            continue;
        }
        if condition.contains("==0.4") {
            return plausible(value);
        }
        if condition == "else" {
            fallback = plausible(value);
        }
    }
    fallback
}

fn plausible(text: &str) -> Option<String> {
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let number: f64 = text[..end].parse().ok()?;
    (number > 0.0 && number <= MAX_PLAUSIBLE).then(|| number.to_string())
}
