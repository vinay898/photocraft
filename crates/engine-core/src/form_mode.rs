//! Form mode: a session that only fills in a template's text fields.
//!
//! A template is a document made in PhotoCraft (or a PSD). Its editable fields are the type layers
//! that Image › Variables binds to a Text Replacement variable; a template with no text variables
//! offers every type layer instead. In form mode the session refuses every command but the few
//! that change a field's text, font, size and colour, and the read-only queries the form needs.
//! The refusal is a [`Session::restrict`] gate, so it holds for every caller (panels, shortcuts,
//! actions, automation), not only for the form's own buttons.
//!
//! Layers stay where they are: a field's text replaces the layer's string with its styles kept
//! (`type.edit` with only `text`), and a style change applies to the whole layer (`type.setStyle`
//! with only `font`, `fontStyle`, `size` and `color`). Moving, transforming or reordering layers
//! is refused.
//!
//! Image fields (Pixel Replacement variables, a logo swap) are not offered yet; [`Field`] carries
//! the variable's kind so the form can add them later without a new lookup.

use serde_json::Value;

use crate::Session;
use crate::error::{EngineError, Result};
use photocraft_doc::variables::VarKind;
use photocraft_doc::{LayerContent, LayerId};

/// A [`Session::restrict`] gate: `Err` refuses command `id` with `params` before it runs.
pub type Gate = fn(&Session, &str, &Value) -> Result<()>;

/// What one form field edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// A type layer's text and character style.
    Text,
}

/// One editable field of the active template.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// The layer the field edits.
    pub layer: LayerId,
    /// The label shown in the form: the variable's name, else the layer's name.
    pub label: String,
    pub kind: FieldKind,
    /// The layer's text now.
    pub text: String,
    /// The first character's family ("" = the default family).
    pub font: String,
    /// The first character's size in points.
    pub size_pt: f32,
    /// The first character's colour as 8-bit sRGB with alpha.
    pub color: [u8; 4],
}

/// Commands that only read, which a form needs to show its fields and fonts.
const READ_ONLY: &[&str] = &["type.info", "type.fonts", "variables.list"];
/// Commands that step through the form's own edits.
const HISTORY: &[&str] = &["edit.undo", "edit.redo"];
/// The app's own settings, which the window's prompts change (the Switched to CPU prompt stores
/// the rendering mode). They change no document.
const APP_SETTINGS: &[&str] = &["prefs.get", "prefs.set"];
/// The keys `type.edit` may carry in form mode: the text, nothing about the layer's place.
const EDIT_KEYS: &[&str] = &["layer", "text", "coalesce"];
/// The keys `type.setStyle` may carry in form mode: the style the form shows, for the whole layer.
const STYLE_KEYS: &[&str] = &["layer", "font", "fontStyle", "weight", "italic", "size", "color", "coalesce"];

/// The editable fields of the active document (empty with no document): its text variables in the
/// order the template defines them, else every type layer from the top of the Layers panel.
pub fn fields(s: &Session) -> Vec<Field> {
    let Some(st) = s.active() else { return Vec::new() };
    let doc = &st.doc;
    let text_vars: Vec<(LayerId, &str)> =
        doc.variables.defs.iter().filter(|d| matches!(d.kind, VarKind::TextReplacement)).map(|d| (d.layer, d.name.as_str())).collect();
    let field = |layer: &photocraft_doc::Layer, label: String| {
        let LayerContent::Text(t) = &layer.content else { return None };
        let first = t.runs.first().map(|r| &r.style);
        let font = first.map_or_else(|| t.font_family.clone(), |st| st.font_family.clone());
        let size_pt = first.map_or(t.size_pt, |st| st.size_pt);
        let color = first.map_or(t.color, |st| st.color).to_rgba8();
        Some(Field { layer: layer.id, label, kind: FieldKind::Text, text: t.text.clone(), font, size_pt, color })
    };
    if text_vars.is_empty() {
        // Every type layer, top of the Layers panel first.
        return doc.walk().into_iter().rev().filter_map(|(_, _, layer)| field(layer, layer.name.clone())).collect();
    }
    // The variables in the order the template defines them.
    text_vars.iter().filter_map(|(id, name)| doc.layer(*id).and_then(|layer| field(layer, (*name).to_string()))).collect()
}

/// The [`Session::restrict`] gate of form mode: refuses every command but a field's text and style
/// edits, undo and redo, the read-only queries and the app's settings.
pub fn gate(s: &Session, id: &str, params: &Value) -> Result<()> {
    if READ_ONLY.contains(&id) || HISTORY.contains(&id) || APP_SETTINGS.contains(&id) {
        return Ok(());
    }
    let keys = match id {
        "type.edit" => EDIT_KEYS,
        "type.setStyle" => STYLE_KEYS,
        _ => return Err(refused(id, "only a template's text and its font, size and colour can change")),
    };
    if let Some(key) = params.as_object().and_then(|o| o.keys().find(|k| !keys.contains(&k.as_str()))) {
        return Err(refused(id, &format!("`{key}` can't change in form mode")));
    }
    let layer = params.get("layer").and_then(Value::as_u64).ok_or_else(|| refused(id, "name the field's layer"))?;
    if !fields(s).iter().any(|f| f.layer.0 == layer) {
        return Err(refused(id, "that layer is not one of the template's fields"));
    }
    Ok(())
}

fn refused(id: &str, why: &str) -> EngineError {
    EngineError::Disabled(id.to_string(), format!("form mode: {why}"))
}

/// Turn form mode on or off for `s`.
pub fn set(s: &mut Session, on: bool) {
    s.restrict = on.then_some(gate as Gate);
}

/// Whether `s` is in form mode.
pub fn is_on(s: &Session) -> bool {
    s.restrict.is_some_and(|g| std::ptr::fn_addr_eq(g, gate as Gate))
}

#[cfg(test)]
mod tests;
