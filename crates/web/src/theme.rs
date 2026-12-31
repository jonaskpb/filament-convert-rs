use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{
    Color32, CornerRadius, FontData, FontFamily, FontId, Stroke, TextStyle, Theme, Visuals,
};

/// Uncoloured PLA. Used when a profile does not define a colour.
pub const NATURAL_FILAMENT: Color32 = Color32::from_rgb(0xD8, 0xC4, 0x96);

/// Bare aluminium by day, slate by night. The only strong colour on screen
/// should be the filament that is loaded.
#[derive(Clone, Copy)]
pub struct Palette {
    pub ground: Color32,
    pub sheet: Color32,
    pub ink: Color32,
    pub weak: Color32,
    pub line: Color32,
    pub action: Color32,
    pub on_action: Color32,
    pub warning: Color32,
}

const LIGHT: Palette = Palette {
    ground: Color32::from_rgb(0xE3, 0xE8, 0xEC),
    sheet: Color32::from_rgb(0xF6, 0xF8, 0xF9),
    ink: Color32::from_rgb(0x15, 0x22, 0x2B),
    weak: Color32::from_rgb(0x4C, 0x5D, 0x69),
    line: Color32::from_rgb(0xBF, 0xCA, 0xD2),
    action: Color32::from_rgb(0x0B, 0x4F, 0x6C),
    on_action: Color32::WHITE,
    warning: Color32::from_rgb(0x8A, 0x46, 0x00),
};

const DARK: Palette = Palette {
    ground: Color32::from_rgb(0x18, 0x23, 0x2C),
    sheet: Color32::from_rgb(0x21, 0x2F, 0x3A),
    ink: Color32::from_rgb(0xE4, 0xEB, 0xF0),
    weak: Color32::from_rgb(0xA2, 0xB3, 0xBF),
    line: Color32::from_rgb(0x3A, 0x4C, 0x59),
    action: Color32::from_rgb(0x86, 0xCB, 0xE6),
    on_action: Color32::from_rgb(0x0C, 0x1D, 0x27),
    warning: Color32::from_rgb(0xF2, 0xB8, 0x62),
};

pub fn palette(ui: &egui::Ui) -> Palette {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn heading(size: f32) -> FontId {
    FontId::new(size, semibold())
}

pub fn install(ctx: &egui::Context) {
    let font = |name: &str, data: &'static [u8], family: FontFamily| {
        ctx.add_font(FontInsert::new(
            name,
            FontData::from_static(data),
            vec![InsertFontFamily {
                family,
                priority: FontPriority::Highest,
            }],
        ));
    };
    font(
        "sans",
        include_bytes!("../fonts/PublicSans-Regular.ttf"),
        FontFamily::Proportional,
    );
    font(
        "semibold",
        include_bytes!("../fonts/PublicSans-SemiBold.ttf"),
        semibold(),
    );
    font(
        "mono",
        include_bytes!("../fonts/JetBrainsMono-Regular.ttf"),
        FontFamily::Monospace,
    );

    for (theme, p, base) in [
        (Theme::Light, LIGHT, Visuals::light()),
        (Theme::Dark, DARK, Visuals::dark()),
    ] {
        ctx.style_mut_of(theme, |style| {
            style.visuals = visuals(base.clone(), p);
            style.text_styles = [
                (TextStyle::Heading, heading(22.0)),
                (TextStyle::Body, FontId::proportional(15.0)),
                (TextStyle::Button, FontId::proportional(15.0)),
                (TextStyle::Small, FontId::proportional(13.0)),
                (TextStyle::Monospace, FontId::monospace(13.0)),
            ]
            .into();
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 7.0);
            style.spacing.interact_size.y = 32.0;
        });
    }
}

fn visuals(mut v: Visuals, p: Palette) -> Visuals {
    v.panel_fill = p.ground;
    v.window_fill = p.sheet;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.extreme_bg_color = p.sheet;
    v.faint_bg_color = p.sheet;
    v.weak_text_color = Some(p.weak);
    v.hyperlink_color = p.action;
    v.warn_fg_color = p.warning;
    v.selection.bg_fill = p.action.gamma_multiply(0.28);
    v.selection.stroke = Stroke::new(1.5, p.action);
    let hover = p.sheet.lerp_to_gamma(p.action, 0.12);
    for (widget, fill, border) in [
        (&mut v.widgets.noninteractive, p.sheet, p.line),
        (&mut v.widgets.inactive, p.sheet, p.line),
        (&mut v.widgets.hovered, hover, p.action),
        (&mut v.widgets.active, hover, p.action),
        (&mut v.widgets.open, hover, p.line),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0, border);
        widget.fg_stroke = Stroke::new(1.0, p.ink);
        widget.corner_radius = CornerRadius::same(4);
        widget.expansion = 0.0;
    }
    v
}

/// Reads `#RRGGBB`.
pub fn filament_colour(hex: Option<&str>) -> Color32 {
    hex.and_then(|h| Color32::from_hex(h).ok())
        .unwrap_or(NATURAL_FILAMENT)
}
