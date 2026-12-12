//! The app in a browser page, which hands over an object to draw with and then sends events.

use crate::{Answer, App, Event, Host, Key, Save, State};
use js_sys::{Array, Promise, Uint8Array};
use std::sync::Arc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    /// The page's side of [`Host`]; archival-sync-cloud's `web/src/web.ts` declares its shape.
    #[derive(Clone)]
    #[wasm_bindgen(typescript_type = "object")]
    pub type Page;

    #[wasm_bindgen(method, js_name = render)]
    fn draw(this: &Page, state: JsValue);
    #[wasm_bindgen(method, js_name = recall)]
    fn kept(this: &Page, key: &str) -> Option<String>;
    #[wasm_bindgen(method, js_name = remember)]
    fn keep(this: &Page, key: &str, value: Option<String>);
    #[wasm_bindgen(method, js_name = save)]
    fn download(this: &Page, name: &str, parts: Array);
    #[cfg(feature = "cloud")]
    #[wasm_bindgen(method, js_name = service)]
    fn address(this: &Page) -> String;
    #[wasm_bindgen(method, js_name = sessionToken)]
    fn token(this: &Page) -> Promise;
    #[wasm_bindgen(method, js_name = openUrl)]
    fn visit(this: &Page, url: &str);
    #[wasm_bindgen(method, js_name = signIn)]
    fn begin_sign_in(this: &Page);
    #[wasm_bindgen(method, js_name = signOut)]
    fn end_session(this: &Page) -> Promise;
}

struct Download {
    page: Page,
    name: String,
    parts: Array,
}

#[async_trait::async_trait(?Send)]
impl Save for Download {
    async fn write(&mut self, part: Vec<u8>) -> Answer<()> {
        self.parts.push(&Uint8Array::from(part.as_slice()));
        Ok(())
    }

    async fn finish(self: Box<Self>) -> Answer<()> {
        self.page.download(&self.name, self.parts);
        Ok(())
    }
}

#[async_trait::async_trait(?Send)]
impl Host for Page {
    fn render(&self, state: &State) {
        let serializer = serde_wasm_bindgen::Serializer::json_compatible();
        if let Ok(state) = serde::Serialize::serialize(state, &serializer) {
            self.draw(state);
        }
    }

    fn recall(&self, key: Key) -> Option<String> {
        self.kept(key.as_str())
    }

    fn remember(&self, key: Key, value: Option<&str>) {
        self.keep(key.as_str(), value.map(str::to_string));
    }

    async fn save(&self, name: &str) -> Answer<Option<Box<dyn Save>>> {
        Ok(Some(Box::new(Download {
            page: self.clone(),
            name: name.to_string(),
            parts: Array::new(),
        })))
    }

    #[cfg(feature = "cloud")]
    fn service(&self) -> String {
        self.address()
    }

    fn open_url(&self, url: &str) {
        self.visit(url);
    }

    async fn session_token(&self) -> Option<String> {
        JsFuture::from(self.token()).await.ok()?.as_string()
    }

    fn sign_in(&self) {
        self.begin_sign_in();
    }

    async fn sign_out(&self) {
        let _ = JsFuture::from(self.end_session()).await;
    }
}

#[wasm_bindgen]
pub struct Engine(Arc<App<Page>>);

#[wasm_bindgen]
impl Engine {
    #[wasm_bindgen(constructor)]
    pub fn new(page: Page) -> Engine {
        Engine(App::new(page))
    }

    pub async fn start(&self) {
        self.0.start().await;
    }

    pub async fn send(&self, event: JsValue) -> Result<(), JsError> {
        let event: Event =
            serde_wasm_bindgen::from_value(event).map_err(|e| JsError::new(&e.to_string()))?;
        self.0.send(event).await;
        Ok(())
    }
}
