//! Browser-only glue: the page's status box, panics, and fetching the map
//! named by `maps/manifest.json` (written by the Pages deploy, M1.7).

use std::sync::{Arc, Mutex};

use eframe::wasm_bindgen::closure::Closure;
use eframe::wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, BlobPropertyBag, HtmlAnchorElement, HtmlElement, HtmlInputElement,
    ReadableStreamDefaultReader, ReadableStreamReadResult, RequestCache, RequestInit, Response,
    Url,
};

use crate::{Loaded, Progress, manifest};

fn status() -> Option<HtmlElement> {
    web_sys::window()?
        .document()?
        .get_element_by_id("status")?
        .dyn_into()
        .ok()
}

/// Shows `message` in the page's status box, over the canvas.
pub fn show_status(message: &str) {
    if let Some(status) = status() {
        status.set_text_content(Some(message));
        let _ = status.style().set_property("display", "flex");
    }
}

/// Hides the status box once the app draws itself.
pub fn hide_status() {
    if let Some(status) = status() {
        let _ = status.style().set_property("display", "none");
    }
}

/// Puts panics in the page, not only in the console.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        show_status(&format!(
            "Rust Hour stopped because of an internal error. Reload the page to try \
             again; if it happens again, please report it with the details below.\n\n{info}"
        ));
        previous(info);
    }));
}

/// Fetches the map to show and hands it to the app through `progress`.
pub async fn load(progress: Arc<Mutex<Progress>>) {
    let loaded = fetch_map(&progress).await;
    let patches = fetch_patch().await;
    let mut p = progress.lock().expect("not poisoned");
    p.patches = patches;
    p.result = Some(loaded);
}

async fn fetch_map(progress: &Mutex<Progress>) -> Loaded {
    let demo = |why: &str| Loaded::Demo(Some(format!("{why} Showing a small demo town instead.")));
    let no_maps = "No maps are published on this site yet.";
    // Not content-hashed, unlike the maps: always revalidate, or a stale
    // copy can name a map file that a redeploy has removed.
    let manifest = match fetch("maps/manifest.json", true, |_| ()).await {
        // A missing list, or a dev server's fallback page, means no maps.
        Ok(None) => return demo(no_maps),
        Ok(Some(bytes)) if bytes.starts_with(b"<") => return demo(no_maps),
        Ok(Some(bytes)) => match manifest::parse_manifest(&String::from_utf8_lossy(&bytes)) {
            Ok(m) => m,
            Err(e) => return demo(&e),
        },
        Err(e) => {
            return Loaded::Failed(format!(
                "The list of maps could not be downloaded. Check your connection and \
                 retry.\n\nDetails: maps/manifest.json: {e}."
            ));
        }
    };
    progress.lock().expect("not poisoned").maps = manifest.iter().map(|e| e.area.clone()).collect();
    let search = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default();
    let entry = match manifest::choose(&manifest, manifest::query_param(&search, "map")) {
        Ok(entry) => entry,
        Err(why) => return demo(&why),
    };
    {
        let mut p = progress.lock().expect("not poisoned");
        p.area.clone_from(&entry.area);
        p.total = entry.bytes;
    }
    let url = format!("maps/{}", entry.file);
    let fetched = fetch(&url, false, |n| {
        progress.lock().expect("not poisoned").received = n;
    })
    .await;
    match fetched {
        Ok(Some(bytes)) => Loaded::Map(bytes),
        Ok(None) => Loaded::Failed(format!(
            "The map “{}” is missing on this site. Reload the page; the site may have \
             just been updated.\n\nDetails: {url}: HTTP 404.",
            entry.area
        )),
        Err(e) => Loaded::Failed(format!(
            "The map “{}” could not be downloaded. Check your connection and retry.\n\n\
             Details: {url}: {e}.",
            entry.area
        )),
    }
}

/// Fetches the page's `?patch=<url>` (percent-encoded, relative to the
/// page), to apply once the map is shown.
async fn fetch_patch() -> Vec<crate::PatchFile> {
    let Some(search) = web_sys::window().and_then(|w| w.location().search().ok()) else {
        return Vec::new();
    };
    let Some(url) = manifest::query_param(&search, "patch") else {
        return Vec::new();
    };
    let url = js_sys::decode_uri_component(url).map_or_else(|_| url.to_owned(), String::from);
    let text = match fetch(&url, true, |_| ()).await {
        Ok(Some(bytes)) => String::from_utf8(bytes).map_err(|_| "not a text file".to_owned()),
        Ok(None) => Err("not found (HTTP 404)".to_owned()),
        Err(e) => Err(e),
    };
    vec![(url, text)]
}

/// Lets the user pick a patch file; once read, it lands in `slot`.
pub fn pick_patch(slot: Arc<Mutex<Option<crate::PatchFile>>>) {
    let Some(input) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.create_element("input").ok())
        .and_then(|e| e.dyn_into::<HtmlInputElement>().ok())
    else {
        return;
    };
    input.set_type("file");
    input.set_accept(".toml,.json");
    let picked = input.clone();
    let on_change = Closure::once_into_js(move || {
        let Some(file) = picked.files().and_then(|f| f.get(0)) else {
            return;
        };
        wasm_bindgen_futures::spawn_local(async move {
            let text = JsFuture::from(file.text())
                .await
                .map(|t| t.as_string().unwrap_or_default())
                .map_err(|e| js_error(&e));
            *slot.lock().expect("not poisoned") = Some((file.name(), text));
        });
    });
    input.set_onchange(Some(on_change.unchecked_ref()));
    input.click();
}

/// Offers `text` as a download named `name`.
pub fn download(name: &str, text: &str) -> Result<(), String> {
    let parts = js_sys::Array::of1(&JsValue::from_str(text));
    let options = BlobPropertyBag::new();
    options.set_type("application/toml");
    let blob =
        Blob::new_with_str_sequence_and_options(&parts, &options).map_err(|e| js_error(&e))?;
    let url = Url::create_object_url_with_blob(&blob).map_err(|e| js_error(&e))?;
    let link: HtmlAnchorElement = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.create_element("a").ok())
        .and_then(|e| e.dyn_into().ok())
        .ok_or("no document")?;
    link.set_href(&url);
    link.set_download(name);
    link.click();
    let _ = Url::revoke_object_url(&url);
    Ok(())
}

/// The page's `?road=<id>`, to select once the map is shown.
pub fn requested_road() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    manifest::query_param(&search, "road").map(str::to_owned)
}

/// Reloads the page with `?map=<area>`: the URL stays shareable, and Back
/// returns to the previous map. The wasm itself comes from the HTTP cache.
pub fn open_map(area: &str) {
    if let Some(location) = web_sys::window().map(|w| w.location()) {
        let search = location.search().unwrap_or_default();
        let _ = location.set_search(&manifest::with_map(&search, area));
    }
}

/// GETs `url` (relative to the page), reporting the bytes received so far.
/// `Ok(None)` means 404. `no_cache` revalidates any cached copy first.
async fn fetch(
    url: &str,
    no_cache: bool,
    mut on_progress: impl FnMut(u64),
) -> Result<Option<Vec<u8>>, String> {
    let window = web_sys::window().ok_or("no browser window")?;
    let init = RequestInit::new();
    if no_cache {
        init.set_cache(RequestCache::NoCache);
    }
    let response: Response = JsFuture::from(window.fetch_with_str_and_init(url, &init))
        .await
        .map_err(|e| js_error(&e))?
        .dyn_into()
        .map_err(|e| js_error(&e))?;
    if response.status() == 404 {
        return Ok(None);
    }
    if !response.ok() {
        return Err(format!(
            "HTTP {} {}",
            response.status(),
            response.status_text()
        ));
    }
    let Some(body) = response.body() else {
        return Ok(Some(Vec::new()));
    };
    // Without options, getReader() always returns a default reader.
    let reader: ReadableStreamDefaultReader = body.get_reader().unchecked_into();
    let mut bytes = Vec::new();
    loop {
        let chunk: ReadableStreamReadResult = JsFuture::from(reader.read())
            .await
            .map_err(|e| js_error(&e))?
            .unchecked_into();
        if chunk.get_done().unwrap_or(false) {
            return Ok(Some(bytes));
        }
        bytes.extend(js_sys::Uint8Array::new(&chunk.get_value()).to_vec());
        on_progress(bytes.len() as u64);
    }
}

fn js_error(e: &JsValue) -> String {
    e.dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| e.as_string())
        .unwrap_or_else(|| format!("{e:?}"))
}
