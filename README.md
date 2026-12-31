# Filament Converter

Converts filament profiles between Bambu Studio and PrusaSlicer, in both directions. It is written entirely in Rust: the conversion is a plain library, and the interface is [egui](https://github.com/emilk/egui) compiled to WebAssembly. Files never leave the browser.

## Kudos

This project exists because of [**filament-converter**](https://github.com/voxpelli/filament-converter) by [Pelle Wessman (@voxpelli)](https://github.com/voxpelli). It worked out how Bambu Studio settings map to PrusaSlicer, and the conversion here started as a port of it. If you only need Bambu to PrusaSlicer, try the [original in your browser](https://voxpelli.github.io/filament-converter/): it is small, has no dependencies and is lovely to use. Thank you, Pelle!

## Run it with Docker

```sh
docker run --rm -p 8080:8080 ghcr.io/jonaskpb/filament-convert-rs:latest
```

Then open http://localhost:8080. The image runs on amd64 and arm64, as an unprivileged user.

## Develop

You need [rustup](https://rustup.rs) and [Trunk](https://trunkrs.dev) (`brew install trunk`). The right compiler is picked up from `rust-toolchain.toml`.

```sh
trunk serve --open       # development, http://localhost:8080
trunk build --release    # static site in dist/
cargo test               # conversion tests
```

`dist/` uses relative URLs, so it can be hosted from any folder.

To convert files without the browser:

```sh
cargo run --example convert -- OUT_DIR FILE...
```

## Release

Push a version tag. GitHub Actions runs the tests, then publishes the image to GHCR.

```sh
git tag v0.1.0
git push origin v0.1.0
```

This creates the image tags `0.1.0`, `0.1` and `latest`. Pre-releases such as `v0.2.0-rc.1` only get their own tag.

## Files

| | Reads | Writes |
|---|---|---|
| Bambu Studio | `.json`, `.bbsflmt`, `.zip` | `.json`, or `.zip` for several profiles |
| PrusaSlicer | `.ini` preset, config or bundle | `.ini` config bundle |

The format is detected from the content. If a profile inherits from another one, load both and the values are merged.

## Layout

- `crates/core`: parsing, inheritance, conversion and export. No browser code.
- `crates/web`: the egui app. `platform.rs` holds everything that touches the browser.

## Where the slicers differ

- **Missing values** are filled with typical ones for the material and marked in the interface.
- **Pressure advance** is start G-code in PrusaSlicer: `M900` for normal flow printers, `M572` for MK4, Core One and XL. In the other direction it is read from the 0.4 mm branch of the start G-code.
- **Maximum flow** is limited to 15 mm³/s for normal flow printers. A PrusaSlicer value of 0 means "no limit" and becomes a safe value for the material.
- **Cool plates** are set to 0 (unsupported) in Bambu profiles, because PrusaSlicer has no temperature for them.
- **Names** lose their `@`: Bambu Studio treats the text after it as the only compatible printer.
- **AMS slots** only offer custom filaments made for your printer. Choose it under "Bambu Lab printer" before downloading, and the profile is written for that model with every nozzle size, with a name like `Prusament PLA @Bambu Lab P1S`. With "Any", it works for slicing on every printer but is missing from the AMS dialog.
- **Other start and end G-code** is not converted. It is listed under "Not carried over".

## Known limits

The interface is drawn on a canvas, so screen readers cannot read it.

## License

[MIT](LICENSE). The fonts in `crates/web/fonts` are Public Sans and JetBrains Mono, both under the SIL Open Font License.
