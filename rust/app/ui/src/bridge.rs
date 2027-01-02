//! Calls to `zofio-app`, through the functions that Tauri adds to the page.

use js_sys::{Function, Promise, Reflect};
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};
use zofio_core::Artwork;

/// The colours of a cover are taken from this many pixels in each direction.
const SAMPLES: u32 = 24;

fn tauri(module: &str, function: &str) -> Result<Function, JsValue> {
    let mut value: JsValue = js_sys::global().into();
    for name in ["__TAURI__", module, function] {
        value = Reflect::get(&value, &name.into())?;
    }
    value.dyn_into()
}

pub fn to_js(value: &impl Serialize) -> Result<JsValue, JsValue> {
    let serializer = serde_wasm_bindgen::Serializer::json_compatible();
    Ok(value.serialize(&serializer)?)
}

fn explain(error: &JsValue) -> String {
    error
        .as_string()
        .unwrap_or_else(|| format!("Something went wrong: {error:?}"))
}

/// Runs a command and waits for its answer. `arguments` must be a struct or a map.
pub async fn call<T: DeserializeOwned>(
    command: &str,
    arguments: &impl Serialize,
) -> Result<T, String> {
    let promise = tauri("core", "invoke")
        .and_then(|invoke| invoke.call2(&JsValue::NULL, &command.into(), &to_js(arguments)?))
        .map(Promise::from)
        .map_err(|error| explain(&error))?;
    let answer = JsFuture::from(promise)
        .await
        .map_err(|error| explain(&error))?;
    serde_wasm_bindgen::from_value(answer).map_err(|error| error.to_string())
}

/// Calls `handle` for every event of this name, for as long as the page is open.
pub fn listen<T: DeserializeOwned>(event: &str, handle: impl Fn(T) + 'static) {
    let callback = Closure::<dyn Fn(JsValue)>::new(move |event: JsValue| {
        let payload = Reflect::get(&event, &"payload".into()).unwrap_or_default();
        if let Ok(payload) = serde_wasm_bindgen::from_value(payload) {
            handle(payload);
        }
    });
    if let Ok(listen) = tauri("event", "listen") {
        let _ = listen.call2(&JsValue::NULL, &event.into(), callback.as_ref());
    }
    callback.forget();
}

/// Calls `handle` when the phone's Back button is pressed, instead of leaving the app.
pub fn on_back_button(handle: impl Fn() + 'static) {
    let callback = Closure::<dyn Fn()>::new(handle);
    if let Ok(listen) = tauri("app", "onBackButtonPress") {
        let _ = listen.call1(&JsValue::NULL, callback.as_ref());
    }
    callback.forget();
}

/// The address of a saved picture. It differs between systems, so Tauri makes it.
fn artwork_address(file: &str) -> Option<String> {
    tauri("core", "convertFileSrc")
        .and_then(|convert| convert.call2(&JsValue::NULL, &file.into(), &"artwork".into()))
        .ok()?
        .as_string()
}

/// The address of a cover, about `size` pixels wide if there is a choice.
pub fn picture(artwork: &Artwork, size: u32) -> Option<String> {
    match artwork {
        Artwork::Cached { file } => artwork_address(file),
        Artwork::Url { url } => Some(match url.rsplit_once("=w") {
            Some((start, _)) if start.contains("googleusercontent") => {
                format!("{start}=w{size}-h{size}-l90-rj")
            }
            _ => url.clone(),
        }),
    }
}

/// Some pixels of a picture, as RGBA. `None` if it cannot be loaded or may not be read.
pub async fn read_pixels(address: &str) -> Option<Vec<u8>> {
    let image = HtmlImageElement::new().ok()?;
    image.set_cross_origin(Some("anonymous"));
    image.set_referrer_policy("no-referrer");
    image.set_src(address);
    JsFuture::from(image.decode()).await.ok()?;
    let canvas: HtmlCanvasElement = leptos::prelude::document()
        .create_element("canvas")
        .ok()?
        .unchecked_into();
    canvas.set_width(SAMPLES);
    canvas.set_height(SAMPLES);
    let context: CanvasRenderingContext2d = canvas.get_context("2d").ok()??.unchecked_into();
    let size = f64::from(SAMPLES);
    context
        .draw_image_with_html_image_element_and_dw_and_dh(&image, 0.0, 0.0, size, size)
        .ok()?;
    let pixels = context.get_image_data(0.0, 0.0, size, size).ok()?;
    Some(pixels.data().0)
}

/// Reads something that [`remember`] has kept on this device.
pub fn remembered<T: DeserializeOwned>(name: &str) -> Option<T> {
    let storage = leptos::prelude::window().local_storage().ok()??;
    let text = storage.get_item(name).ok()??;
    serde_wasm_bindgen::from_value(js_sys::JSON::parse(&text).ok()?).ok()
}

/// Keeps something small that the user would not miss much.
pub fn remember(name: &str, value: &impl Serialize) {
    let save = || {
        let text = js_sys::JSON::stringify(&to_js(value).ok()?).ok()?;
        let storage = leptos::prelude::window().local_storage().ok()??;
        storage.set_item(name, &String::from(text)).ok()
    };
    let _ = save();
}
