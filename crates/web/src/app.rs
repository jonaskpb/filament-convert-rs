use egui::{
    Align, Button, Color32, CursorIcon, Frame, Layout, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, TextStyle, ThemePreference, Ui, pos2, vec2,
};
use filament_core::{
    BAMBU_PRINTERS, Converted, Field, Firmware, Flow, Format, Group, Options, Origin, Profile,
    convert, export, parse, render, resolve,
};
use serde::{Deserialize, Serialize};

use crate::platform::{self, Inbox};
use crate::spools::{self, Labels, Winder};
use crate::theme::{self, Palette, heading, palette};

const PAGE_WIDTH: f32 = 1120.0;
const NARROW: f32 = 760.0;
/// From this width the empty state fits between the spools.
const WIDE: f32 = 1000.0;
const LIST_WIDTH: f32 = 340.0;
/// Space between the profile list and the settings, which is also the drag handle.
const DIVIDER: f32 = 28.0;
/// Above this, a file is a vendor library and nobody wants all of it.
const PRESELECT_LIMIT: usize = 50;
const FIRMWARE: [(Firmware, &str); 5] = [
    (Firmware::Auto, "Match the printer"),
    (Firmware::Marlin, "M900 (MK3S, MINI)"),
    (Firmware::Buddy, "M572 (MK4, Core One, XL)"),
    (Firmware::Klipper, "Klipper"),
    (Firmware::Omit, "Leave out"),
];

/// Choices that survive a reload. Profiles are never stored.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    from_prusa: bool,
    normal_flow: bool,
    high_flow: bool,
    firmware: usize,
    /// One of `BAMBU_PRINTERS`, or empty for any.
    printer: String,
    list_width: f32,
    theme: ThemePreference,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            from_prusa: false,
            normal_flow: true,
            high_flow: true,
            firmware: 0,
            printer: String::new(),
            list_width: LIST_WIDTH,
            theme: ThemePreference::System,
        }
    }
}

impl Settings {
    fn source(&self) -> Format {
        if self.from_prusa {
            Format::Prusa
        } else {
            Format::Bambu
        }
    }

    fn flows(&self) -> Vec<Flow> {
        // Flow only matters when writing for Prusa printers.
        if self.from_prusa {
            return vec![Flow::High];
        }
        let mut flows = Vec::new();
        if self.normal_flow {
            flows.push(Flow::Normal);
        }
        if self.high_flow {
            flows.push(Flow::High);
        }
        flows
    }

    fn options(&self, flow: Flow) -> Options {
        let firmware = FIRMWARE.get(self.firmware).unwrap_or(&FIRMWARE[0]).0;
        Options {
            flow,
            firmware,
            printer: self.printer(),
        }
    }

    fn printer(&self) -> Option<&'static str> {
        BAMBU_PRINTERS.into_iter().find(|p| *p == self.printer)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Settings,
    File,
}

struct Item {
    profile: Profile,
    included: bool,
}

pub struct App {
    settings: Settings,
    inbox: Inbox,
    winder: Winder,
    items: Vec<Item>,
    /// `items` with inheritance applied, index for index.
    resolved: Vec<Profile>,
    active: Option<usize>,
    /// The active profile, converted, and its file text.
    preview: Option<(Converted, String)>,
    search: String,
    view: View,
    problems: Vec<String>,
    downloaded: Option<String>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install(&cc.egui_ctx);
        let mut settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
            .unwrap_or_default();
        if !settings.normal_flow && !settings.high_flow {
            settings.normal_flow = true;
        }
        cc.egui_ctx.set_theme(settings.theme);
        let inbox = Inbox::new(cc.egui_ctx.clone());
        inbox.listen_for_open_shortcut();
        Self {
            settings,
            inbox,
            winder: Winder::new(platform::prefers_reduced_motion()),
            items: Vec::new(),
            resolved: Vec::new(),
            active: None,
            preview: None,
            search: String::new(),
            view: View::Settings,
            problems: Vec::new(),
            downloaded: None,
        }
    }

    // State changes

    fn receive_files(&mut self) {
        let files = self.inbox.take();
        if files.is_empty() {
            return;
        }
        self.problems.clear();
        let mut first_new = None;
        for file in files {
            let parsed = file.content.and_then(|bytes| parse(&file.name, &bytes));
            match parsed {
                Ok(profiles) => {
                    let visible = profiles.iter().filter(|p| !p.is_abstract()).count();
                    for profile in profiles {
                        let key = (profile.format, profile.name.clone());
                        if first_new.is_none() && !profile.is_abstract() {
                            first_new = Some(key.clone());
                        }
                        self.add(profile, visible <= PRESELECT_LIMIT);
                    }
                }
                Err(reason) => self.problems.push(format!("{}: {reason}", file.name)),
            }
        }
        self.resolved = resolve(
            &self
                .items
                .iter()
                .map(|i| i.profile.clone())
                .collect::<Vec<_>>(),
        );
        if let Some((format, name)) = first_new {
            self.settings.from_prusa = format == Format::Prusa;
            self.search.clear();
            self.active = self
                .items
                .iter()
                .position(|i| i.profile.format == format && i.profile.name == name);
            self.winder.start();
        }
        self.refresh();
    }

    /// Adding a profile again replaces the older version.
    fn add(&mut self, profile: Profile, included: bool) {
        // Library files list thousands of names, which are already unique.
        let existing = if self.items.len() > 2000 {
            None
        } else {
            self.items
                .iter()
                .position(|i| i.profile.format == profile.format && i.profile.name == profile.name)
        };
        let item = Item { profile, included };
        match existing {
            Some(i) => self.items[i] = item,
            None => self.items.push(item),
        }
    }

    fn remove(&mut self, index: usize) {
        self.items.remove(index);
        self.resolved = resolve(
            &self
                .items
                .iter()
                .map(|i| i.profile.clone())
                .collect::<Vec<_>>(),
        );
        self.active = self.visible().into_iter().next();
        self.refresh();
    }

    fn clear(&mut self) {
        let source = self.settings.source();
        self.items.retain(|i| i.profile.format != source);
        self.resolved.retain(|p| p.format != source);
        self.active = None;
        self.search.clear();
        self.refresh();
    }

    fn swap(&mut self) {
        self.settings.from_prusa = !self.settings.from_prusa;
        self.search.clear();
        self.problems.clear();
        self.active = self.visible().into_iter().next();
        self.winder.start();
        self.refresh();
    }

    /// Recomputes the preview. Call after anything that affects the output.
    fn refresh(&mut self) {
        self.downloaded = None;
        let flow = self.settings.flows()[0];
        self.preview = self
            .active
            .and_then(|i| self.resolved.get(i))
            .map(|profile| {
                let converted = convert(profile, self.settings.options(flow));
                let text = render(&converted);
                (converted, text)
            });
    }

    /// Profiles for the current direction that match the search.
    fn visible(&self) -> Vec<usize> {
        let source = self.settings.source();
        let query = self.search.trim().to_lowercase();
        self.items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.profile.format == source && !i.profile.is_abstract())
            .filter(|(_, i)| query.is_empty() || i.profile.name.to_lowercase().contains(&query))
            .map(|(index, _)| index)
            .collect()
    }

    fn count(&self) -> (usize, usize) {
        let source = self.settings.source();
        let mine = self
            .items
            .iter()
            .filter(|i| i.profile.format == source && !i.profile.is_abstract());
        mine.fold((0, 0), |(all, on), i| {
            (all + 1, on + usize::from(i.included))
        })
    }

    fn download(&mut self) {
        let source = self.settings.source();
        let flows = self.settings.flows();
        let mut converted = Vec::new();
        for flow in &flows {
            for (item, profile) in self.items.iter().zip(&self.resolved) {
                if !item.included || profile.format != source || profile.is_abstract() {
                    continue;
                }
                let mut result = convert(profile, self.settings.options(*flow));
                if flows.len() > 1 {
                    result.name.push_str(match flow {
                        Flow::Normal => " @NORMAL",
                        Flow::High => " @HIGH",
                    });
                }
                converted.push(result);
            }
        }
        if let Some(file) = export(&converted) {
            match platform::download(&file) {
                Ok(()) => self.downloaded = Some(file.file_name),
                Err(_) => self.problems = vec!["The browser blocked the download. Allow downloads for this page and try again.".into()],
            }
        }
    }

    fn load_sample(&self) {
        let (name, text) = match self.settings.source() {
            Format::Bambu => ("Sample.json", include_str!("../samples/bambu.json")),
            Format::Prusa => ("Sample.ini", include_str!("../samples/prusa.ini")),
        };
        self.inbox.push(name.into(), Ok(text.into()));
    }

    // Interface

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Filament Converter").font(heading(20.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let dark = ui.visuals().dark_mode;
                if ui
                    .button(if dark { "Light theme" } else { "Dark theme" })
                    .clicked()
                {
                    self.settings.theme = if dark {
                        ThemePreference::Light
                    } else {
                        ThemePreference::Dark
                    };
                    ui.ctx().set_theme(self.settings.theme);
                }
            });
        });
    }

    fn hero(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let loaded = self.preview.is_some();
        let dragging = ui.input(|i| !i.raw.hovered_files.is_empty());
        let (drop_target, open) = if self.winder.reduced_motion {
            (f32::from(u8::from(dragging)), f32::from(u8::from(!loaded)))
        } else {
            (
                ui.ctx().animate_bool(ui.scope_id().with("drop"), dragging),
                ui.ctx()
                    .animate_bool_with_time(ui.scope_id().with("open"), !loaded, 0.35),
            )
        };
        let room = ui.ctx().content_rect().height();
        let wide = ui.available_width() >= WIDE;
        let tallest = if wide {
            (room * 0.55).clamp(300.0, 430.0)
        } else {
            210.0
        };
        if wide {
            ui.add_space(open * ((room - tallest - 120.0) / 2.0).max(0.0));
        }
        let height = egui::lerp(190.0..=tallest, open);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());

        let tint = self.preview.as_ref().and_then(|(c, _)| c.colour.as_deref());
        self.winder.advance(ui.ctx(), theme::filament_colour(tint));

        let files = |format| match format {
            Format::Bambu => ".json or .zip",
            Format::Prusa => ".ini",
        };
        let (from, to) = (self.settings.source(), self.settings.source().other());
        let labels = Labels {
            source: (from.app_name(), files(from)),
            target: (to.app_name(), files(to)),
        };
        let middle = spools::paint(
            ui.painter(),
            rect,
            &p,
            &self.winder,
            &labels,
            loaded,
            drop_target,
        );

        let button = Rect::from_center_size(middle, vec2(48.0, 48.0));
        // A detached child, because `Ui::put` would move the cursor back up here.
        let response = ui
            .new_child(egui::UiBuilder::new().id_salt("swap").max_rect(button))
            .add(Button::new("").corner_radius(24).min_size(button.size()))
            .on_hover_text(format!(
                "Convert {} to {} instead",
                to.app_name(),
                from.app_name()
            ))
            .on_hover_cursor(CursorIcon::PointingHand);
        spools::swap_icon(ui.painter(), button.center(), p.ink);
        if response.clicked() {
            self.swap();
        }
        if !loaded {
            if wide {
                let between = Rect::from_min_max(
                    pos2(middle.x - 250.0, middle.y + 32.0),
                    pos2(middle.x + 250.0, rect.bottom() + 80.0),
                );
                let builder = egui::UiBuilder::new().id_salt("empty").max_rect(between);
                self.empty_state(&mut ui.new_child(builder));
            } else {
                self.empty_state(ui);
            }
        }
    }

    fn empty_state(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let source = self.settings.source().app_name();
        ui.vertical_centered(|ui| {
            ui.add_space(12.0);
            ui.label(
                RichText::new(format!("Drop {source} filament profiles here")).font(heading(24.0)),
            );
            ui.label(
                RichText::new("The direction follows the file. Nothing leaves your browser.")
                    .color(p.weak),
            );
            ui.add_space(8.0);
            let label = format!("Choose files  {}", platform::open_shortcut(ui.ctx()));
            if primary(ui, &p, &label, true).clicked() {
                self.inbox.pick_files();
            }
            if ui.link("Try it with a sample profile").clicked() {
                self.load_sample();
            }
            ui.add_space(20.0);
            let help = match self.settings.source() {
                Format::Bambu => {
                    "To get a file from Bambu Studio, choose File, Export, Export Preset Bundle, \
                     then Filament presets."
                }
                Format::Prusa => {
                    "To get a file from PrusaSlicer, choose File, Export, Export Config or \
                     Export Config Bundle."
                }
            };
            ui.scope(|ui| {
                ui.set_max_width(ui.available_width().min(460.0));
                ui.label(RichText::new(help).small().color(p.weak));
            });
        });
    }

    fn problems(&mut self, ui: &mut Ui) {
        if self.problems.is_empty() {
            return;
        }
        let p = palette(ui);
        let mut dismiss = false;
        Frame::new()
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, p.warning))
            .corner_radius(4)
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for problem in self.problems.iter().take(5) {
                    ui.label(RichText::new(problem).color(p.warning));
                }
                if self.problems.len() > 5 {
                    ui.label(format!(
                        "{} more files could not be read.",
                        self.problems.len() - 5
                    ));
                }
                dismiss = ui.link("Dismiss").clicked();
            });
        if dismiss {
            self.problems.clear();
        }
    }

    fn profile_list(&mut self, ui: &mut Ui, height: f32) {
        let p = palette(ui);
        let (total, included) = self.count();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Profiles").font(heading(16.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.link("Clear").clicked() {
                    self.clear();
                }
                ui.add_space(6.0);
                if ui.link("Add").clicked() {
                    self.inbox.pick_files();
                }
            });
        });
        if total > 8 {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search profiles")
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(8, 7)),
            );
        }
        let visible = self.visible();
        if total > 1 {
            let all = visible.iter().all(|&i| self.items[i].included) && !visible.is_empty();
            let mut toggle = all;
            let label = format!("{included} of {total} selected");
            if ui
                .checkbox(&mut toggle, RichText::new(label).small())
                .changed()
            {
                for &i in &visible {
                    self.items[i].included = toggle;
                }
                self.downloaded = None;
            }
        }
        if visible.is_empty() {
            ui.label(RichText::new("No profile has that name.").color(p.weak));
            return;
        }

        let mut open = None;
        let mut remove = None;
        let row = 34.0;
        ScrollArea::vertical()
            .id_salt("profiles")
            .max_height(height)
            .auto_shrink([false, true])
            .show_rows(ui, row, visible.len(), |ui, range| {
                for &i in &visible[range] {
                    let active = self.active == Some(i);
                    let item = &mut self.items[i];
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_height(row);
                            if total > 1 {
                                let check = ui.checkbox(&mut item.included, "");
                                if check.on_hover_text("Include in the download").changed() {
                                    self.downloaded = None;
                                }
                            }
                            let close = if active { 30.0 } else { 0.0 };
                            let width = ui.available_width() - close;
                            let full = item.profile.name.as_str();
                            let padding = 2.0 * ui.spacing().button_padding.x + 2.0;
                            let shown = shorten(ui, full, width - padding);
                            let name =
                                Button::selectable(active, (shown.as_str(), egui::Atom::grow()))
                                    .truncate()
                                    .min_size(vec2(width, row - 4.0));
                            let response = ui
                                .allocate_ui_with_layout(
                                    vec2(width, row),
                                    Layout::left_to_right(Align::Center),
                                    |ui| ui.add(name),
                                )
                                .inner;
                            let response = if shown == full {
                                response
                            } else {
                                response.on_hover_text(full)
                            };
                            if response.clicked() {
                                open = Some(i);
                            }
                            if active
                                && ui
                                    .add(Button::new("×").frame(false))
                                    .on_hover_text("Remove from the list")
                                    .clicked()
                            {
                                remove = Some(i);
                            }
                        });
                    });
                }
            });
        if let Some(i) = remove {
            self.remove(i);
        } else if let Some(i) = open
            && self.active != Some(i)
        {
            self.active = Some(i);
            self.winder.start();
            self.refresh();
        }
    }

    /// Lets the list be resized and returns its width.
    fn list_divider(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        // The settings need about 400 points to stay readable.
        let widest = (area.width() - DIVIDER - 400.0).max(200.0);
        let width = self.settings.list_width.clamp(200.0, widest);
        let handle = Rect::from_min_size(
            pos2(area.left() + width, area.top()),
            vec2(DIVIDER, area.height()),
        );
        let response = ui
            .interact(
                handle,
                ui.scope_id().with("divider"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeHorizontal);
        if response.double_clicked() {
            self.settings.list_width = LIST_WIDTH;
        } else if let Some(pointer) = response.interact_pointer_pos()
            && response.dragged()
        {
            let width = pointer.x - area.left() - DIVIDER / 2.0;
            self.settings.list_width = width.clamp(200.0, widest);
        }
        let p = palette(ui);
        let stroke = if response.hovered() || response.dragged() {
            Stroke::new(2.0, p.ink)
        } else {
            Stroke::new(1.0, p.line)
        };
        ui.painter()
            .vline(handle.center().x, handle.y_range(), stroke);
        self.settings.list_width.clamp(200.0, widest)
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let narrow = ui.available_width() < NARROW;
        let before = (
            self.settings.normal_flow,
            self.settings.high_flow,
            self.settings.firmware,
            self.settings.printer(),
        );
        if self.settings.from_prusa {
            self.printer_picker(ui);
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label("Write for");
                let Settings {
                    normal_flow,
                    high_flow,
                    firmware,
                    ..
                } = &mut self.settings;
                for (on, label, help) in [
                    (
                        normal_flow,
                        "Normal flow",
                        "MK3S and MINI+. Maximum flow is limited to 15 mm³/s.",
                    ),
                    (
                        high_flow,
                        "High flow",
                        "MK4, Core One and XL. Keeps the original maximum flow.",
                    ),
                ] {
                    ui.checkbox(on, label).on_hover_text(help);
                }
                if narrow {
                    ui.end_row();
                } else {
                    ui.add_space(12.0);
                }
                ui.label("Pressure advance");
                egui::ComboBox::from_id_salt("firmware")
                    .selected_text(FIRMWARE[(*firmware).min(FIRMWARE.len() - 1)].1)
                    .width(190.0)
                    .show_ui(ui, |ui| {
                        for (i, (_, label)) in FIRMWARE.iter().enumerate() {
                            ui.selectable_value(firmware, i, *label);
                        }
                    });
            });
        }
        // At least one target has to stay selected.
        if !self.settings.normal_flow && !self.settings.high_flow {
            (self.settings.normal_flow, self.settings.high_flow) = (before.0, before.1);
        }
        if before
            != (
                self.settings.normal_flow,
                self.settings.high_flow,
                self.settings.firmware,
                self.settings.printer(),
            )
        {
            self.refresh();
        }

        let (_, included) = self.count();
        let files = included * self.settings.flows().len();
        let label = match files {
            0 => "Select a profile to download".to_owned(),
            1 => "Download profile".to_owned(),
            n => format!("Download {n} profiles"),
        };
        let layout = if narrow {
            Layout::top_down(Align::Min)
        } else {
            Layout::left_to_right(Align::Center)
        };
        let size = vec2(ui.available_width(), 42.0);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            if primary(ui, &p, &label, files > 0).clicked() {
                self.download();
            }
            let target = self.settings.source().other();
            let import = match target {
                Format::Prusa => "In PrusaSlicer, open it with File, Import, Import Config Bundle.",
                Format::Bambu => "In Bambu Studio, open it with File, Import, Import Configs.",
            };
            let text = match &self.downloaded {
                Some(name) => format!("Downloaded {name}. {import}"),
                None if files > 1 && self.settings.flows().len() > 1 => {
                    "Each profile is written twice, ending in @NORMAL and @HIGH.".into()
                }
                None => import.into(),
            };
            ui.label(RichText::new(text).small().color(p.weak));
        });
    }

    fn printer_picker(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let short = |name: &'static str| name.trim_start_matches("Bambu Lab ");
        let chosen = self.settings.printer();
        ui.horizontal_wrapped(|ui| {
            ui.label("Bambu Lab printer");
            egui::ComboBox::from_id_salt("printer")
                .selected_text(chosen.map_or("Any", short))
                .width(130.0)
                .height(420.0)
                .show_ui(ui, |ui| {
                    let printer = &mut self.settings.printer;
                    ui.selectable_value(printer, String::new(), "Any");
                    for name in BAMBU_PRINTERS {
                        ui.selectable_value(printer, name.to_owned(), short(name));
                    }
                });
            let hint = match chosen {
                Some(_) => "Only shows up for this printer, also when you set an AMS slot.",
                None => "Choose yours to be able to pick the filament for an AMS slot.",
            };
            ui.label(RichText::new(hint).small().color(p.weak));
        });
    }

    fn detail(&mut self, ui: &mut Ui) {
        let Some((converted, text)) = &self.preview else {
            return;
        };
        let p = palette(ui);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&converted.name).font(heading(22.0)));
            ui.add_space(8.0);
            ui.selectable_value(&mut self.view, View::Settings, "Settings");
            ui.selectable_value(&mut self.view, View::File, "File");
        });
        for warning in &converted.warnings {
            ui.label(RichText::new(warning).color(p.warning));
        }
        if self.view == View::File {
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(text.clone());
            }
            ui.add(
                egui::TextEdit::multiline(&mut text.as_str())
                    .font(TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .margin(Margin::same(14)),
            );
            return;
        }

        let colour = self.winder.colour();
        for group in Group::ALL {
            let fields: Vec<_> = converted
                .fields
                .iter()
                .filter(|f| f.group == group)
                .collect();
            if fields.is_empty() {
                continue;
            }
            ui.add_space(10.0);
            ui.label(RichText::new(group.title()).font(heading(16.0)));
            Frame::new()
                .fill(p.sheet)
                .corner_radius(4)
                .inner_margin(Margin::symmetric(14, 6))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.spacing_mut().interact_size.y = 20.0;
                    for (i, field) in fields.iter().enumerate() {
                        if i > 0 {
                            let y = ui.cursor().top();
                            ui.painter().hline(
                                ui.max_rect().x_range(),
                                y,
                                Stroke::new(1.0, p.line.gamma_multiply(0.6)),
                            );
                        }
                        setting_row(ui, &p, field, colour);
                    }
                });
        }
        if !converted.skipped.is_empty() {
            ui.add_space(10.0);
            let title = format!("Not carried over ({})", converted.skipped.len());
            egui::CollapsingHeader::new(RichText::new(title).font(heading(16.0)))
                .id_salt("skipped")
                .show(ui, |ui| {
                    let app = self.settings.source().other().app_name();
                    ui.label(
                        RichText::new(format!("{app} has no matching setting for these."))
                            .color(p.weak),
                    );
                    for (key, value) in &converted.skipped {
                        let line = format!("{key} = {}", value.replace('\n', " "));
                        ui.add(egui::Label::new(RichText::new(line).monospace()).truncate());
                    }
                });
        }
        ui.add_space(24.0);
        ui.label(
            RichText::new("Check temperatures and flow before your first print.")
                .small()
                .color(p.weak),
        );
        ui.add_space(24.0);
    }
}

fn primary(ui: &mut Ui, p: &Palette, label: &str, enabled: bool) -> egui::Response {
    ui.scope(|ui| {
        // Button::fill would also override the hover colour.
        let widgets = &mut ui.visuals_mut().widgets;
        for (widget, fill) in [
            (&mut widgets.inactive, p.action),
            (&mut widgets.hovered, p.action.lerp_to_gamma(p.ink, 0.25)),
            (&mut widgets.active, p.action.lerp_to_gamma(p.ink, 0.4)),
        ] {
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::NONE;
            widget.fg_stroke = Stroke::new(1.0, p.on_action);
        }
        let text = RichText::new(label).font(heading(16.0));
        ui.add_enabled(enabled, Button::new(text).min_size(vec2(0.0, 42.0)))
    })
    .inner
}

/// One setting: old name and value, a piece of filament, new name and value.
/// The filament shows what happened: straight through, knotted, or missing.
fn setting_row(ui: &mut Ui, p: &Palette, field: &Field, colour: Color32) {
    let width = ui.available_width();
    let narrow = width < 560.0;
    let link = if narrow { 28.0 } else { 64.0 };
    let label = if narrow { 0.0 } else { 170.0 };
    let gaps = ui.spacing().item_spacing.x * if narrow { 2.0 } else { 3.0 };
    let side = ((width - label - link - gaps) / 2.0).max(60.0);

    ui.add_space(6.0);
    if narrow {
        ui.label(RichText::new(field.label).font(heading(14.0)));
    }
    ui.horizontal_top(|ui| {
        if !narrow {
            column(ui, label, |ui| {
                ui.label(field.label);
            });
        }
        column(ui, side, |ui| match &field.source {
            Some((key, value)) => setting(ui, p, key, value, field.unit),
            None => {
                ui.label(RichText::new("Not set").color(p.weak));
            }
        });
        let (rect, response) = ui.allocate_exact_size(vec2(link, 20.0), Sense::hover());
        connection(ui.painter(), rect, p, &field.origin, colour);
        response.on_hover_text(match &field.origin {
            Origin::Carried => "Same value",
            Origin::Adjusted(_) => "Adjusted",
            Origin::Default => "Filled in with a typical value",
        });
        column(ui, side, |ui| {
            setting(ui, p, field.key, &field.value, field.unit);
            match &field.origin {
                Origin::Carried => {}
                Origin::Adjusted(why) => {
                    ui.label(RichText::new(why).small().color(p.weak));
                }
                Origin::Default => {
                    ui.label(
                        RichText::new("Typical value, check it")
                            .small()
                            .color(p.warning),
                    );
                }
            }
        });
    });
    ui.add_space(6.0);
}

/// Cuts long names in the middle. The end tells similar profiles apart, as in
/// `Prusament PC Blend Carbon Fiber @COREONEL HT0.6`.
fn shorten(ui: &Ui, name: &str, width: f32) -> String {
    let font = TextStyle::Button.resolve(ui.style());
    let fits = |text: &str| {
        let galley =
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), Color32::PLACEHOLDER);
        galley.size().x <= width
    };
    if fits(name) {
        return name.to_owned();
    }
    let chars: Vec<char> = name.chars().collect();
    let tail = match chars.iter().rposition(|&c| c == '@') {
        Some(at) if at > 0 => at,
        _ => chars.len().saturating_sub(12),
    };
    let end: String = chars[tail..].iter().collect();
    let cut = |head: usize| {
        let start: String = chars[..head].iter().collect();
        format!("{}… {end}", start.trim_end())
    };
    // The longest start that fits. Without one, the button cuts off the end.
    let (mut low, mut high) = (0, tail);
    while low < high {
        let middle = (low + high).div_ceil(2);
        if fits(&cut(middle)) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    if low == 0 { name.to_owned() } else { cut(low) }
}

fn column(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(width);
        add(ui);
    });
}

fn setting(ui: &mut Ui, p: &Palette, key: &str, value: &str, unit: &str) {
    // Start G-code can run to dozens of lines.
    let mut shown: String = value.replace('\n', " ").chars().take(80).collect();
    if value.chars().count() > 80 {
        shown.push('…');
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        if let Ok(swatch) = Color32::from_hex(value) {
            let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            ui.painter().circle(
                rect.center(),
                7.0,
                swatch,
                Stroke::new(1.0, spools::edge(swatch)),
            );
        }
        ui.label(RichText::new(shown).font(heading(15.0)));
        if !unit.is_empty() {
            ui.label(RichText::new(unit).small().color(p.weak));
        }
    });
    ui.add(egui::Label::new(RichText::new(key).monospace().size(11.5).color(p.weak)).truncate());
}

fn connection(painter: &egui::Painter, rect: Rect, p: &Palette, origin: &Origin, colour: Color32) {
    let y = rect.center().y;
    let (left, right) = (pos2(rect.left(), y), pos2(rect.right() - 4.0, y));
    match origin {
        Origin::Default => {
            painter.extend(egui::Shape::dashed_line(
                &[left, right],
                Stroke::new(1.5, p.line),
                4.0,
                4.0,
            ));
        }
        _ => {
            painter.line_segment([left, right], Stroke::new(5.0, spools::edge(colour)));
            painter.line_segment([left, right], Stroke::new(3.0, colour));
        }
    }
    if matches!(origin, Origin::Adjusted(_)) {
        let middle = pos2((left.x + right.x) / 2.0, y);
        painter.circle(middle, 6.0, colour, Stroke::new(1.0, spools::edge(colour)));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let dropped = ui.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            self.inbox.read_dropped(dropped);
        }
        self.receive_files();

        let ground = palette(ui).ground;
        egui::CentralPanel::default()
            .frame(Frame::new().fill(ground))
            .show(ui, |ui| {
                let narrow = ui.available_width() < NARROW;
                let gutter = if narrow { 16.0 } else { 28.0 };
                let margin = ((ui.available_width() - PAGE_WIDTH) / 2.0).max(gutter);
                let page = ui.max_rect().shrink2(vec2(margin, 0.0));

                // On wide windows only the settings scroll; phones scroll everything.
                if narrow || self.preview.is_none() {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.add_space(margin);
                            column(ui, page.width(), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                self.top(ui);
                                if self.preview.is_some() {
                                    self.toolbar(ui);
                                    ui.add_space(8.0);
                                    self.profile_list(ui, 180.0);
                                    ui.add_space(8.0);
                                    self.detail(ui);
                                }
                            });
                        });
                    });
                } else {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(page), |ui| {
                        self.top(ui);
                        self.toolbar(ui);
                        ui.add_space(12.0);
                        let area = ui.available_rect_before_wrap();
                        let width = self.list_divider(ui, area);
                        let list = area.with_max_x(area.left() + width);
                        let detail = area.with_min_x(list.right() + DIVIDER);
                        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
                            let height = ui.available_height() - 110.0;
                            self.profile_list(ui, height);
                        });
                        ui.scope_builder(egui::UiBuilder::new().max_rect(detail), |ui| {
                            ScrollArea::vertical()
                                .id_salt(("detail", self.active))
                                .auto_shrink(false)
                                .show(ui, |ui| {
                                    ui.set_width(detail.width() - 14.0);
                                    self.detail(ui);
                                });
                        });
                    });
                }
            });
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.settings);
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

impl App {
    fn top(&mut self, ui: &mut Ui) {
        ui.add_space(14.0);
        self.header(ui);
        self.hero(ui);
        ui.add_space(8.0);
        self.problems(ui);
    }
}
