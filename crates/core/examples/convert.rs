//! Converts files from the command line:
//! `cargo run --example convert -- OUT_DIR FILE...`

use std::path::Path;

use filament_core::{Firmware, Flow, Format, Options, convert, export, parse, resolve};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = args.next().ok_or("usage: convert OUT_DIR FILE...")?;
    let mut loaded = Vec::new();
    for path in args {
        match parse(&path, &std::fs::read(&path)?) {
            Ok(profiles) => loaded.extend(profiles),
            Err(reason) => eprintln!("{path}: {reason}"),
        }
    }
    let options = Options {
        flow: Flow::High,
        firmware: Firmware::Auto,
    };
    for format in [Format::Bambu, Format::Prusa] {
        let converted: Vec<_> = resolve(&loaded)
            .iter()
            .filter(|p| p.format == format && !p.is_abstract())
            .map(|p| convert(p, options))
            .collect();
        if let Some(file) = export(&converted) {
            std::fs::write(Path::new(&out).join(&file.file_name), file.bytes)?;
            println!("{} profiles -> {}", converted.len(), file.file_name);
        }
    }
    Ok(())
}
