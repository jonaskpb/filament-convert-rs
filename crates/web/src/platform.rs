//! Everything that needs the browser: picking, reading and saving files.

use std::cell::RefCell;
use std::rc::Rc;

use filament_core::Export;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{
    Blob, BlobPropertyBag, Document, HtmlAnchorElement, HtmlInputElement, KeyboardEvent, Url,
};

pub struct LoadedFile {
    pub name: String,
    pub content: Result<Vec<u8>, String>,
}

/// Files arrive asynchronously; the app collects them once per frame.
#[derive(Clone)]
pub struct Inbox {
    files: Rc<RefCell<Vec<LoadedFile>>>,
    ctx: egui::Context,
}

impl Inbox {
    pub fn new(ctx: egui::Context) -> Self {
        Self {
            files: Rc::default(),
            ctx,
        }
    }

    pub fn take(&self) -> Vec<LoadedFile> {
        self.files.take()
    }

    pub fn push(&self, name: String, content: Result<Vec<u8>, String>) {
        self.files.borrow_mut().push(LoadedFile { name, content });
        self.ctx.request_repaint();
    }

    pub fn read_dropped(&self, files: Vec<egui::DroppedFileHandle>) {
        for file in files {
            let inbox = self.clone();
            spawn_local(async move {
                let name = file.path().to_string_lossy().into_owned();
                let content = file.bytes_async().await;
                inbox.push(name, content);
            });
        }
    }

    /// Opens the browser's file dialog.
    pub fn pick_files(&self) {
        let input: HtmlInputElement = document()
            .create_element("input")
            .expect("input elements always exist")
            .unchecked_into();
        input.set_type("file");
        input.set_multiple(true);
        input.set_accept(".json,.ini,.bbsflmt,.zip");

        let inbox = self.clone();
        let picked = input.clone();
        let on_change = Closure::once_into_js(move || {
            let Some(list) = picked.files() else { return };
            for file in (0..list.length()).filter_map(|i| list.get(i)) {
                let inbox = inbox.clone();
                spawn_local(async move {
                    let content = read(&file).await;
                    inbox.push(file.name(), content);
                });
            }
        });
        input.set_onchange(Some(on_change.unchecked_ref()));
        input.click();
    }

    /// Makes Cmd/Ctrl+O open our dialog instead of the browser's.
    pub fn listen_for_open_shortcut(&self) {
        let inbox = self.clone();
        let on_key = Closure::<dyn Fn(KeyboardEvent)>::new(move |event: KeyboardEvent| {
            let command = event.meta_key() || event.ctrl_key();
            if command && event.key().eq_ignore_ascii_case("o") {
                event.prevent_default();
                event.stop_propagation();
                inbox.pick_files();
            }
        });
        // Capture phase, so this runs before egui's own listener.
        let _ = document().add_event_listener_with_callback_and_bool(
            "keydown",
            on_key.as_ref().unchecked_ref(),
            true,
        );
        on_key.forget();
    }
}

async fn read(file: &web_sys::File) -> Result<Vec<u8>, String> {
    let promise: js_sys::Promise = file.array_buffer().unchecked_into();
    let buffer = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|_| "The browser could not read this file.")?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}

pub fn download(export: &Export) -> Result<(), JsValue> {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(export.bytes.as_slice()));
    let options = BlobPropertyBag::new();
    options.set_type(export.mime);
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options)?;
    let url = Url::create_object_url_with_blob(&blob)?;
    let link: HtmlAnchorElement = document().create_element("a")?.unchecked_into();
    link.set_href(&url);
    link.set_download(&export.file_name);
    link.click();
    // Revoking right away can cancel the download in some browsers.
    let revoke = Closure::once_into_js(move || Url::revoke_object_url(&url));
    window()
        .set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 10_000)?;
    Ok(())
}

pub fn prefers_reduced_motion() -> bool {
    window()
        .match_media("(prefers-reduced-motion: reduce)")
        .ok()
        .flatten()
        .is_some_and(|query| query.matches())
}

/// "⌘O" on Apple devices, "Ctrl+O" elsewhere.
pub fn open_shortcut(ctx: &egui::Context) -> &'static str {
    match ctx.os() {
        egui::os::OperatingSystem::Mac | egui::os::OperatingSystem::IOS => "⌘O",
        _ => "Ctrl+O",
    }
}

pub fn canvas() -> web_sys::HtmlCanvasElement {
    document()
        .get_element_by_id("app")
        .expect("index.html contains #app")
        .unchecked_into()
}

pub fn finish_loading(started: bool) {
    let Some(message) = document().get_element_by_id("loading") else {
        return;
    };
    if started {
        message.remove();
    } else {
        message.set_text_content(Some(
            "The converter could not start. It needs a browser with WebGL turned on.",
        ));
    }
}

fn window() -> web_sys::Window {
    web_sys::window().expect("runs in a browser window")
}

fn document() -> Document {
    window().document().expect("runs in a browser window")
}
