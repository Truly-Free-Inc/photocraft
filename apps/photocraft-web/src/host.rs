//! Host modes: a page that runs PhotoCraft (in an `<iframe>` with `?host=parent`, or in its own
//! document with `data-host="page"` on the canvas) opens files in it and stores what it saves
//! instead of the browser downloading them. The messages and both transports are
//! `craft-web-host`'s (storytold/craft-libs#358), the contract every Craft web build speaks, with
//! the `photocraft:` prefix; this module is PhotoCraft's part of it. With no host the app runs as
//! before, with downloads.
//!
//! - `photocraft:ready` once the app runs; PhotoCraft reads bytes, so it says `file: false`.
//! - `photocraft:open` opens the file as a dropped file is opened. One with no name, sent as a
//!   `File`, over [`MAX_OPEN_BYTES`] or unreadable is refused with `photocraft:failed`.
//! - `photocraft:save` carries every file PhotoCraft would otherwise download, under its own
//!   name, with no `id`: a save is done once it is posted. `saveAs` is set when the write follows
//!   a save dialog (Save As, Save a Copy, Export); a plain Save of a named document sends `false`.
//! - `photocraft:dirty` whenever unsaved changes appear or go away.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::PoisonError;

use craft_web_host::web::{FileData, Host, Message};

use crate::web::Inbox;

const APP: &str = "photocraft";

/// The largest file taken from the host page, refused before it is copied into the app's memory.
const MAX_OPEN_BYTES: usize = 512 << 20;

/// The page hosting PhotoCraft.
#[derive(Clone)]
pub(crate) struct Bridge {
    host: Host,
    /// Set when the app asked for a save dialog: the next write is to a new file.
    to_new_file: Rc<Cell<bool>>,
}

impl Bridge {
    /// The bridge for this page, hearing the host's files into `inbox` and waking `wake`, or
    /// `None` when PhotoCraft isn't hosted.
    pub(crate) fn connect(canvas: &web_sys::HtmlCanvasElement, inbox: Inbox, wake: Rc<RefCell<Option<egui::Context>>>) -> Option<Self> {
        let bridge = Self { host: Host::connect(APP, canvas)?, to_new_file: Rc::default() };
        let listener = bridge.clone();
        bridge.host.listen(move |message| {
            if let Message::Open { name, data } = message {
                listener.open(name.as_deref(), &data, &inbox, &wake);
            }
        });
        Some(bridge)
    }

    fn open(&self, name: Option<&str>, data: &FileData, inbox: &Inbox, wake: &RefCell<Option<egui::Context>>) {
        let Some(name) = name else {
            self.refuse("photocraft:open needs the file's `name`: PhotoCraft opens a file by its extension");
            return;
        };
        match data.bytes(MAX_OPEN_BYTES) {
            Ok(bytes) => {
                inbox.lock().unwrap_or_else(PoisonError::into_inner).push((name.to_string(), bytes));
                if let Some(ctx) = wake.borrow().as_ref() {
                    ctx.request_repaint();
                }
            }
            Err(refused) => self.refuse(&format!("photocraft:open {name}: not opened ({refused:?}); PhotoCraft opens up to {} MiB sent as `bytes`", MAX_OPEN_BYTES >> 20)),
        }
    }

    fn refuse(&self, why: &str) {
        log::warn!("photocraft-web: {why}");
        self.post_failed(why);
    }

    /// The app runs: the host can send a document.
    pub(crate) fn post_ready(&self) {
        if let Err(e) = self.host.post_ready(env!("CARGO_PKG_VERSION"), false) {
            log::error!("photocraft-web: couldn't tell the host the app is ready: {e}");
        }
    }

    pub(crate) fn post_failed(&self, error: &str) {
        if let Err(e) = self.host.post_failed(error, None) {
            log::error!("photocraft-web: couldn't tell the host about {error}: {e}");
        }
    }

    /// Unsaved changes appeared or went away (the crate posts only a change).
    pub(crate) fn post_dirty(&self, dirty: bool) {
        self.host.post_dirty(dirty);
    }

    /// A save dialog was asked for: the next write goes to a new file.
    pub(crate) fn note_save_dialog(&self) {
        self.to_new_file.set(true);
    }

    /// Hands a write to the host in place of a download.
    pub(crate) fn save(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let name = std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().to_string());
        self.host.post_save(&name, bytes, None, self.to_new_file.replace(false))
    }
}
