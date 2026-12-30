//! Calls to `zofio-app`, through the functions that Tauri adds to the page.

use js_sys::{Function, Promise, Reflect};
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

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
pub fn artwork_address(file: &str) -> Option<String> {
    tauri("core", "convertFileSrc")
        .and_then(|convert| convert.call2(&JsValue::NULL, &file.into(), &"artwork".into()))
        .ok()?
        .as_string()
}
