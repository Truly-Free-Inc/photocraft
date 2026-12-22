//! `window.photocraft`: the page command API (`craft-web-api`, storytold/craft-libs#413), the same
//! `request`, `execute`, `commands`, `docInspect`, `uiInspect` and `screenshot` every Craft web
//! build has. Each call is a control request on the channel the desktop control server feeds
//! (`PhotocraftApp::with_control`), so a page drives the same methods an agent does over
//! `photocraft --control` (`docs/control-protocol.md`).
//!
//! The crate's table names two methods PhotoCraft spells differently, so [`adapt`] maps them:
//! `document.inspect` is an engine command here (run through `engine.execute`), and
//! `ui.screenshot` takes no `data` flag (it always inlines the PNG when no `path` is given).

use serde_json::{Value, json};

/// The control method and params PhotoCraft's control table answers for a page call.
pub(crate) fn adapt(method: String, params: Value) -> (String, Value) {
    match method.as_str() {
        "document.inspect" => ("engine.execute".into(), json!({"command": "document.inspect", "params": object_or_empty(params)})),
        "ui.screenshot" => {
            let mut params = object_or_empty(params);
            if let Some(fields) = params.as_object_mut() {
                fields.remove("data");
            }
            (method, params)
        }
        _ => (method, params),
    }
}

fn object_or_empty(params: Value) -> Value {
    if params.is_object() { params } else { json!({}) }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use install::{Wake, install};

#[cfg(target_arch = "wasm32")]
mod install {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc::Sender;

    use craft_web_api::methods::Methods;
    use craft_web_api::page::{self, PageApi, Request};
    use photocraft_ui_egui::ControlRequest;
    use serde_json::json;

    /// The running app's context, set once the runner has built the app; woken for each call.
    pub(crate) type Wake = Rc<RefCell<Option<egui::Context>>>;

    /// Gives a queued request up when the page stops waiting (its timeout), so the app never runs
    /// a call the page was told had failed.
    struct GiveUp(Option<Box<dyn FnOnce()>>);

    impl Drop for GiveUp {
        fn drop(&mut self) {
            if let Some(give_up) = self.0.take() {
                give_up();
            }
        }
    }

    /// Installs `window.photocraft`, its calls queued on `tx` for the app's control channel.
    pub(crate) fn install(tx: Sender<ControlRequest>, wake: Wake) -> Result<(), wasm_bindgen::JsValue> {
        let request: Request = Rc::new(move |method, params| {
            let (method, params) = super::adapt(method, params);
            let (req, rx) = ControlRequest::new(method, params);
            let dispatch = req.dispatch.clone();
            if tx.send(req).is_err() {
                return Box::pin(async { json!({"ok": false, "error": "PhotoCraft is not running"}) });
            }
            if let Some(ctx) = wake.borrow().as_ref() {
                ctx.request_repaint();
            }
            let reply = page::reply(rx);
            Box::pin(async move {
                let mut guard = GiveUp(Some(Box::new(move || {
                    let _ = dispatch.give_up();
                })));
                let value = reply.await;
                guard.0 = None;
                value
            })
        });
        Rc::new(PageApi::new("photocraft", Methods::default(), request)).install()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_inspect_runs_as_the_engine_command() {
        let (method, params) = adapt("document.inspect".into(), json!({"layers": true}));
        assert_eq!(method, "engine.execute");
        assert_eq!(params, json!({"command": "document.inspect", "params": {"layers": true}}));
    }

    #[test]
    fn a_page_screenshot_drops_the_data_flag_photocraft_refuses() {
        let (method, params) = adapt("ui.screenshot".into(), json!({"data": true, "focus": false}));
        assert_eq!(method, "ui.screenshot");
        assert!(params.get("data").is_none() && params.get("focus").is_some(), "{params}");
    }
}
