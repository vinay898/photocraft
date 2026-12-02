use super::*;
use crate::Services;
use photocraft_doc::{Layer, LayerContent, TextLayer};
use photocraft_engine::Session;
use std::{cell::RefCell, rc::Rc};

/// An app in form mode over a template with a photo and a text field, whose writes land in the
/// returned buffer.
fn form_app() -> (Box<PhotocraftApp>, Rc<RefCell<Vec<u8>>>) {
    let written = Rc::new(RefCell::new(Vec::new()));
    let sink = written.clone();
    let mut app = PhotocraftApp::new(
        Session::new(),
        Services {
            export: Some(Box::new(|doc, path, settings| {
                photocraft_io::export(doc, path, &settings.io_options()).map(|r| (r.bytes, r.warnings)).map_err(|e| e.to_string())
            })),
            write: Some(Box::new(move |_, bytes| {
                *sink.borrow_mut() = bytes.to_vec();
                Ok(())
            })),
            write_unconfirmed: true,
            ..Default::default()
        },
    );
    app.run("file.new", json!({"width": 16, "height": 12, "name": "card.pcraft"})).unwrap();
    app.session
        .edit("setup", |doc, _| {
            let photo = Layer::raster("photo", doc.pixel_format());
            doc.layers.push(photo);
            doc.layers.push(Layer::new("title", LayerContent::Text(TextLayer { text: "Hello".into(), ..Default::default() })));
            Ok(())
        })
        .unwrap();
    app.enter_form_mode();
    (app, written)
}

#[test]
fn psd_download_keeps_the_layers_and_leaves_the_template_open_as_it_was() {
    let (mut app, written) = form_app();
    let before = app.session.active().map(|st| (st.doc.name.clone(), st.path.clone(), st.saved_revision)).unwrap();
    write_psd_copy(&mut app, "card.psd".into()).unwrap();
    let bytes = written.borrow().clone();
    let opened = photocraft_io::import_with_options("card.psd", &bytes, &Default::default()).unwrap().document;
    assert!(opened.layers.len() > 1, "the PSD is flat: {} layer(s)", opened.layers.len());
    assert!(opened.walk().iter().any(|(_, _, l)| matches!(l.content, LayerContent::Text(_))), "the text field is no longer a text layer");
    let after = app.session.active().map(|st| (st.doc.name.clone(), st.path.clone(), st.saved_revision)).unwrap();
    assert_eq!(before, after, "the download renamed or saved the open template");
}
