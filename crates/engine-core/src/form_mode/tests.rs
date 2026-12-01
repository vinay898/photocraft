use super::*;
use photocraft_doc::variables::VariableDef;
use photocraft_doc::{Layer, TextLayer};
use serde_json::json;

/// A template with a type layer bound to the variable "headline", an unbound type layer "note"
/// and a raster layer "photo".
fn template() -> (Session, LayerId, LayerId) {
    let mut s = crate::session();
    s.execute("file.new", json!({"width": 64, "height": 48})).unwrap();
    let ids = s
        .edit("setup", |doc, _| {
            let fmt = doc.pixel_format();
            let photo = Layer::raster("photo", fmt);
            let title = Layer::new("title", LayerContent::Text(TextLayer { text: "Old".into(), ..Default::default() }));
            let note = Layer::new("note", LayerContent::Text(TextLayer { text: "Fine print".into(), ..Default::default() }));
            let (t, n) = (title.id, note.id);
            doc.layers.push(photo);
            doc.layers.push(title);
            doc.layers.push(note);
            doc.variables.defs.push(VariableDef { name: "headline".into(), layer: t, kind: VarKind::TextReplacement });
            Ok((t, n))
        })
        .unwrap();
    (s, ids.0, ids.1)
}

fn text_of(s: &Session, id: LayerId) -> String {
    match &s.active().unwrap().doc.layer(id).unwrap().content {
        LayerContent::Text(t) => t.text.clone(),
        _ => panic!("not a text layer"),
    }
}

#[test]
fn text_variables_are_the_fields_when_a_template_has_them() {
    let (s, title, _) = template();
    let f = fields(&s);
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!((f[0].layer, f[0].label.as_str(), f[0].text.as_str()), (title, "headline", "Old"));
}

#[test]
fn every_type_layer_is_a_field_without_text_variables() {
    let (mut s, _, _) = template();
    s.edit("drop variables", |doc, _| {
        doc.variables.defs.clear();
        Ok(())
    })
    .unwrap();
    let labels: Vec<_> = fields(&s).into_iter().map(|f| f.label).collect();
    assert!(labels.contains(&"title".to_string()) && labels.contains(&"note".to_string()), "{labels:?}");
}

#[test]
fn form_mode_edits_a_fields_text_and_style() {
    let (mut s, title, _) = template();
    set(&mut s, true);
    assert!(is_on(&s));
    s.execute("type.edit", json!({"layer": title.0, "text": "New headline"})).unwrap();
    assert_eq!(text_of(&s, title), "New headline");
    let before = fields(&s)[0].size_pt;
    s.execute("type.setStyle", json!({"layer": title.0, "size": before + 10.0, "color": "#ff0000"})).unwrap();
    let after = &fields(&s)[0];
    assert!(after.size_pt > before, "{after:?}");
    assert_eq!(after.color[..3], [255, 0, 0]);
}

#[test]
fn form_mode_refuses_everything_else() {
    let (mut s, title, note) = template();
    set(&mut s, true);
    let layers = s.active().unwrap().doc.walk().len();
    // Other commands, even ones that look harmless.
    assert!(s.execute("layer.new", json!({})).is_err());
    assert!(s.execute("image.adjustments.invert", json!({})).is_err());
    assert_eq!(s.active().unwrap().doc.walk().len(), layers);
    // A field's layer can't move, and a layer that is not a field can't change at all.
    assert!(s.execute("type.edit", json!({"layer": title.0, "move": [5, 5]})).is_err());
    assert!(s.execute("type.edit", json!({"layer": note.0, "text": "x"})).is_err());
    assert_eq!(text_of(&s, note), "Fine print");
    // Off again, the session runs everything.
    set(&mut s, false);
    assert!(!is_on(&s));
    s.execute("type.edit", json!({"layer": note.0, "text": "x"})).unwrap();
}

#[test]
fn form_mode_lets_the_window_change_app_settings() {
    // The Switched to CPU prompt stores its answer with `prefs.set`; refusing it left the prompt open.
    let (mut s, _, _) = template();
    set(&mut s, true);
    s.execute("prefs.set", json!({"values": {"performance.renderingMode": "cpu"}})).unwrap();
}
