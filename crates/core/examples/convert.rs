//! Converts files from the command line:
//! `cargo run --example convert -- OUT_DIR FILE...`
//!
//! Set `BAMBU_PRINTER`, such as "Bambu Lab P1S", to write Bambu profiles for one printer.

use std::path::Path;

use filament_core::{
    BAMBU_PRINTERS, Firmware, Flow, Format, Options, convert, export, parse, resolve,
};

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
    let printer = match std::env::var("BAMBU_PRINTER") {
        Ok(name) => Some(
            BAMBU_PRINTERS
                .into_iter()
                .find(|p| *p == name)
                .ok_or(format!("BAMBU_PRINTER must be one of {BAMBU_PRINTERS:?}"))?,
        ),
        Err(_) => None,
    };
    let options = Options {
        flow: Flow::High,
        firmware: Firmware::Auto,
        printer,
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
