//! Form mode: the window shows a template and a form for its text fields, and nothing else.
//!
//! The person picks a template (one the host offers, or a file of their own), changes each field's
//! text and its font, size and colour, and downloads the result as a flat PNG or a layered PSD. The editor's menus,
//! panels and tools are not drawn, and the session refuses every command but the field edits
//! ([`photocraft_engine::form_mode`]), so a shortcut or an action can't change anything else
//! either. Every change goes through the engine's `type.edit` and `type.setStyle` commands.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use craft::ui::contract::{Bind, Entry, Show as _};
use craft::ui::pickers::Select;
use craft::ui::runtime::env::{Label, with_env};
use egui::{Color32, RichText};
use photocraft_doc::{DocId, LayerId};
use photocraft_engine::form_mode::{self, Field};
use serde_json::json;

use crate::PhotocraftApp;

/// Templates the host offers: (name, file bytes). The web shell fills it as the files arrive.
pub type Offered = Arc<Mutex<Vec<(String, Arc<Vec<u8>>)>>>;

/// The longest side of the preview, in pixels.
const PREVIEW_SIDE: u32 = 2048;

/// The form's own state; the template and its fields live in the session.
#[derive(Default)]
pub struct FormUi {
    /// Templates the host offers, in the order they arrived.
    pub offered: Offered,
    /// Each text field's text while it is typed, so the edit box keeps the person's input as is.
    drafts: HashMap<LayerId, String>,
    /// The preview texture and the document revision it shows.
    preview: Option<((DocId, u64), egui::TextureHandle)>,
    /// The font families to choose from, read once.
    families: Option<Vec<String>>,
    /// The last refusal or failure, shown above the form.
    error: Option<String>,
    /// The file the Download button makes.
    format: Download,
}

/// What the form downloads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Download {
    /// The template as one flat image.
    #[default]
    Png,
    /// The template with its layers, text layers still editable.
    Psd,
}

impl PhotocraftApp {
    /// Show only the template form from now on (see [`crate::form_mode`]). Returns the list the
    /// host adds its offered templates to.
    pub fn enter_form_mode(&mut self) -> Offered {
        form_mode::set(&mut self.session, true);
        let form = self.form.get_or_insert_with(FormUi::default);
        form.offered.clone()
    }

    /// Whether the window shows the template form instead of the editor.
    pub fn in_form_mode(&self) -> bool {
        self.form.is_some()
    }
}

/// Draw the form mode window: the form on the left, the template's preview in the rest.
pub(crate) fn show(app: &mut PhotocraftApp, ui: &mut egui::Ui) {
    let Some(mut form) = app.form.take() else { return };
    egui::Panel::left(egui::IdSalt::new("form mode fields")).resizable(true).default_size(340.0).show(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| form_panel(app, &mut form, ui));
    });
    egui::CentralPanel::default().show(ui, |ui| preview(app, &mut form, ui));
    app.form = Some(form);
}

fn form_panel(app: &mut PhotocraftApp, form: &mut FormUi, ui: &mut egui::Ui) {
    ui.add_space(8.0);
    ui.heading(tl!("Template"));
    let offered: Vec<(String, Arc<Vec<u8>>)> = form.offered.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let current = app.session.active().map(|st| st.doc.name.clone());
    for (name, bytes) in offered {
        let chosen = current.as_deref() == Some(name.as_str());
        if ui.selectable_label(chosen, &name).clicked() && !chosen {
            open_template(app, form, &name, &bytes);
        }
    }
    if ui.button(tl!("Open your own template…")).clicked()
        && let Err(e) = app.open_dialog_file()
    {
        form.error = Some(e);
    }
    ui.separator();
    if let Some(error) = &form.error {
        ui.label(RichText::new(error).color(ui.visuals().error_fg_color));
        ui.separator();
    }
    if app.session.active().is_none() {
        ui.label(tl!("Choose a template to start."));
        return;
    }
    let fields = form_mode::fields(&app.session);
    if fields.is_empty() {
        ui.label(tl!("This template has no text to fill in."));
    }
    if form.families.is_none() {
        form.families = Some(families(app));
    }
    for field in &fields {
        field_editor(app, form, ui, field);
        ui.add_space(6.0);
        ui.separator();
    }
    ui.horizontal(|ui| {
        if ui.button(tl!("Undo")).clicked() {
            run(app, form, "edit.undo", json!({}));
            form.drafts.clear();
        }
        if ui.button(tl!("Redo")).clicked() {
            run(app, form, "edit.redo", json!({}));
            form.drafts.clear();
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(tl!("Download as"));
        ui.radio_value(&mut form.format, Download::Png, tl!("PNG (flat image)"));
        ui.radio_value(&mut form.format, Download::Psd, tl!("PSD (layers)"));
    });
    if ui.button(RichText::new(tl!("Download")).strong()).clicked() {
        let done = match form.format {
            Download::Png => crate::export_dialog::quick_export_png(app),
            Download::Psd => download_psd(app),
        };
        form.error = done.err();
    }
}

/// Saves a copy of the template as a PSD (a browser download on the web). The copy keeps the
/// layers; the open template keeps its own name and file, and its edits stay unsaved.
fn download_psd(app: &mut PhotocraftApp) -> Result<serde_json::Value, String> {
    let st = app.session.active().ok_or("no document")?;
    let stem = st.doc.name.rsplit_once('.').map_or(st.doc.name.as_str(), |(a, _)| a);
    let suggested = format!("{stem}.psd");
    app.pick_save(&suggested, write_psd_copy)
}

/// Writes a copy of the active template to `path` (a `.psd`), leaving the open template as it is.
fn write_psd_copy(app: &mut PhotocraftApp, path: String) -> Result<serde_json::Value, String> {
    let settings = app.save_settings();
    match app.write_document(path, &settings, true)? {
        Some((path, warnings)) => Ok(json!({"path": path, "warnings": warnings})),
        // A background save finishes on a later frame and reports there.
        None => Ok(json!({"pending": true})),
    }
}

#[cfg(test)]
mod tests;

/// One field: its text, then its font, size and colour.
fn field_editor(app: &mut PhotocraftApp, form: &mut FormUi, ui: &mut egui::Ui, field: &Field) {
    let layer = field.layer.0;
    ui.label(RichText::new(&field.label).strong());
    let draft = form.drafts.entry(field.layer).or_insert_with(|| field.text.clone());
    let edit = ui.add(egui::TextEdit::multiline(draft).desired_rows(1).desired_width(f32::INFINITY));
    if edit.changed() {
        let text = draft.clone();
        run(app, form, "type.edit", json!({"layer": layer, "text": text, "coalesce": format!("form text {layer}")}));
    } else if !edit.has_focus() && *draft != field.text {
        // Undo, or a refusal, changed the layer under the box: show what the layer holds.
        *draft = field.text.clone();
    }
    ui.horizontal(|ui| {
        let mut families: Vec<Entry<String>> = form.families.iter().flatten().map(|f| Entry::new(f.clone(), Label::from(f.clone()))).collect();
        if !form.families.iter().flatten().any(|f| *f == field.font) {
            // A family the template names but the engine doesn't list (not served yet) stays shown.
            let shown = if field.font.is_empty() { tl!("Default").to_string() } else { field.font.clone() };
            families.insert(0, Entry::new(field.font.clone(), Label::from(shown)));
        }
        let salt = ui.scope_id().with(("form font", layer));
        let picked = with_env(
            ui,
            |env| env.id_salt = Some(salt),
            |ui| Select::new(Label::from(tl!("Font").to_string()), Bind::given(field.font.clone()), &families).show(ui).value().cloned(),
        );
        if let Some(font) = picked.filter(|f| *f != field.font) {
            run(app, form, "type.setStyle", json!({"layer": layer, "font": font}));
        }
        let mut size = field.size_pt;
        let drag = ui.add(egui::DragValue::new(&mut size).range(1.0..=1296.0).speed(0.5).suffix(" pt"));
        if drag.changed() && (size - field.size_pt).abs() > f32::EPSILON {
            run(app, form, "type.setStyle", json!({"layer": layer, "size": size, "coalesce": format!("form size {layer}")}));
        }
        let [r, g, b, a] = field.color;
        let mut color = Color32::from_rgba_unmultiplied(r, g, b, a);
        if egui::color_picker::color_edit_button_srgba(ui, &mut color, egui::color_picker::Alpha::Opaque).changed() {
            let hex = format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b());
            run(app, form, "type.setStyle", json!({"layer": layer, "color": hex, "coalesce": format!("form color {layer}")}));
        }
    });
}

/// The template as it looks now, fitted to the space.
fn preview(app: &mut PhotocraftApp, form: &mut FormUi, ui: &mut egui::Ui) {
    let Some(st) = app.session.active() else {
        ui.centered_and_justified(|ui| ui.label(tl!("No template open")));
        return;
    };
    let key = (st.doc.id, st.revision);
    if form.preview.as_ref().is_none_or(|(k, _)| *k != key) {
        let comp = photocraft_compose::thumbnail(&st.doc, PREVIEW_SIDE);
        let image = egui::ColorImage::from_rgba_unmultiplied([comp.width as usize, comp.height as usize], &comp.pixels);
        let texture = ui.ctx().load_texture("form mode preview", image, egui::TextureOptions::LINEAR);
        form.preview = Some((key, texture));
    }
    if let Some((_, texture)) = &form.preview {
        let room = ui.available_size();
        ui.centered_and_justified(|ui| {
            ui.add(egui::Image::new(texture).max_size(room).maintain_aspect_ratio(true).shrink_to_fit());
        });
    }
}

fn open_template(app: &mut PhotocraftApp, form: &mut FormUi, name: &str, bytes: &[u8]) {
    form.drafts.clear();
    form.error = app.open_bytes(name, bytes).err();
}

/// Run a field edit; a refusal is shown above the form.
fn run(app: &mut PhotocraftApp, form: &mut FormUi, id: &str, params: serde_json::Value) {
    form.error = app.run(id, params).err();
}

/// The font families the engine can draw (served fonts on the web).
fn families(app: &mut PhotocraftApp) -> Vec<String> {
    let listed = app.session.execute("type.fonts", json!({})).ok();
    let mut out: Vec<String> =
        listed.as_ref().and_then(|v| v["families"].as_array()).map(|a| a.iter().filter_map(|f| f.as_str().map(str::to_string)).collect()).unwrap_or_default();
    out.sort();
    out.dedup();
    out
}
