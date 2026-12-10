use super::keys::{color_image_png, paste_image_pixels};
use super::{SlideApp, Value, json};
use craft::platform::clipboard::HTML;
use craft::ui::runtime::commands::{ClipContent, ClipItem, ClipboardHandle};
use deckcraft_engine::clipboard_data;

/// The MIME type DeckCraft's own copied slides and objects go under on the system clipboard, so
/// any DeckCraft window pastes them as they are (brian-local cross-window clipboard).
pub(crate) const OBJECTS_MIME: &str = "application/x-deckcraft-objects";

/// Whether pasted `text` (and the clipboard's `html`) only name a picture that is on the clipboard
/// too, as a browser's Copy Image leaves them: the picture's address, perhaps followed by its alt
/// text, or HTML that is a lone `<img>`. Then Ctrl+V pastes the picture, as PowerPoint does.
/// Text with NULs is UTF-16 read as UTF-8 (Firefox's `text/x-moz-url`), never words to keep.
pub(crate) fn names_a_picture(text: &str, html: Option<&str>) -> bool {
    if text.contains('\0') {
        return true;
    }
    if let Some(h) = html
        && h.to_ascii_lowercase().contains("<img")
        && visible_text(h).trim().is_empty()
    {
        return true;
    }
    let mut lines = text.trim().lines();
    let first = lines.next().unwrap_or("").trim();
    let link = ["http://", "https://", "file://", "data:image/"].iter().any(|p| first.to_ascii_lowercase().starts_with(p));
    link && !first.contains(char::is_whitespace) && lines.count() <= 1
}

/// The text of an HTML fragment outside its tags (and outside comments and `<style>`/`<script>`
/// bodies, which browsers sometimes put around a copied picture).
fn visible_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut i = 0;
    while i < html.len() {
        let rest = &lower[i..];
        let skip_to = |end: &str| rest.find(end).map(|e| i + e + end.len()).unwrap_or(html.len());
        if rest.starts_with("<!--") {
            i = skip_to("-->");
        } else if rest.starts_with("<style") {
            i = skip_to("</style>");
        } else if rest.starts_with("<script") {
            i = skip_to("</script>");
        } else if rest.starts_with('<') {
            i = skip_to(">");
        } else {
            let end = rest.find('<').map_or(html.len(), |e| i + e);
            out.push_str(&html[i..end]);
            i = end;
        }
    }
    out.replace("&nbsp;", " ")
}

impl SlideApp {
    /// Copies or cuts the selection and offers the engine's reply to the installed clipboard.
    pub(crate) fn publish_clipboard(&mut self, ctx: &egui::Context, cut: bool) {
        let command = if cut { "edit.cut" } else { "edit.copy" };
        if let Ok(reply) = self.run(command, json!({})) {
            self.offer_clipboard(ctx, &reply);
        }
    }

    /// Offers an already executed copy reply without executing the command again.
    pub(crate) fn offer_clipboard(&mut self, ctx: &egui::Context, reply: &Value) {
        let text = reply.get("text").and_then(Value::as_str).unwrap_or("");
        let html = reply.get("html").and_then(Value::as_str).filter(|html| !html.is_empty());
        let mut items = if self.session.clipboard.slides.is_empty()
            && let Some(html) = html
        {
            vec![ClipItem::Html(html.into()), ClipItem::Text(text.into())]
        } else if !text.is_empty() {
            vec![ClipItem::Text(text.into())]
        } else {
            Vec::new()
        };
        // Slides or objects also go out as DeckCraft's own bytes, so any DeckCraft window pastes
        // them as they are, and as a picture of them for other apps.
        let stamp = clipboard_data::new_stamp();
        let objects = clipboard_data::encode(&self.session.clipboard, stamp);
        if let Some(bytes) = objects {
            if let Some(image) = deckcraft_engine::cmd::edit::clipboard_png(&self.session)
                .and_then(|png| deckcraft_render::decode_image(&png))
                .map(|rgba| egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
            {
                items.push(ClipItem::Image(image.into()));
            }
            items.push(ClipItem::custom(OBJECTS_MIME, bytes));
        }
        if items.is_empty() {
            return;
        }
        match ClipboardHandle::of(ctx).offer(&items) {
            Ok(_) => self.clip_stamp = stamp,
            Err(error) => self.set_status(error.to_string()),
        }
    }

    /// Before a paste: when the system clipboard holds slides or objects some DeckCraft window
    /// copied (this one or another), paste those. `true` when it does; a copy this window made
    /// keeps the session's clipboard (and its paste offsets).
    pub(super) fn adopt_clipboard_objects(&mut self, ctx: &egui::Context) -> bool {
        let Ok(Some(flavor)) = ClipboardHandle::of(ctx).read(&[OBJECTS_MIME]) else { return false };
        let Some((stamp, clip)) = clipboard_data::decode(&flavor.data) else { return false };
        if stamp != self.clip_stamp {
            self.clip_stamp = stamp;
            self.session.clipboard = clip;
        }
        true
    }

    /// Pastes this event's content, or reads the installed clipboard for a bare paste chord.
    pub(crate) fn paste(&mut self, ctx: &egui::Context, pasted: Option<ClipContent>) {
        let result = (|| -> Result<(), String> {
            let clipboard = ClipboardHandle::of(ctx);
            let pasted = pasted.unwrap_or_default();
            // Slides or objects a DeckCraft window copied paste as they are, not as text or a picture.
            if self.adopt_clipboard_objects(ctx) {
                return self.run("edit.paste", json!({})).map(|_| ());
            }
            if let Some(image) = pasted.image {
                return self.paste_picture(&image);
            }
            let event_text = pasted.text.filter(|text| !text.is_empty());
            let read_image = || -> Result<Option<egui::ColorImage>, String> {
                let Some(image) = clipboard.read_image().map_err(|e| e.to_string())? else { return Ok(None) };
                let size = [image.width as usize, image.height as usize];
                paste_image_pixels(size)?;
                Ok(Some(egui::ColorImage::from_rgba_unmultiplied(size, &image.rgba)))
            };
            if event_text.is_none()
                && let Some(image) = read_image()?
            {
                return self.paste_picture(&image);
            }
            let html = clipboard
                .read(&[HTML])
                .map_err(|e| e.to_string())?
                .map(|flavor| String::from_utf8(flavor.data).map_err(|e| format!("invalid clipboard HTML: {e}")))
                .transpose()?
                .filter(|html| !html.is_empty());
            if event_text.as_deref().is_some_and(|text| names_a_picture(text, html.as_deref()))
                && let Some(image) = read_image()?
            {
                return self.paste_picture(&image);
            }
            let text = match event_text {
                Some(text) => Some(text.to_string()),
                None => clipboard.read_text().map_err(|e| e.to_string())?.filter(|text| !text.is_empty()),
            };
            let mut params = json!({});
            if let Some(text) = text {
                params["text"] = json!(text);
            }
            if let Some(html) = html {
                params["html"] = json!(html);
            }
            self.run("edit.paste", params).map(|_| ())
        })();
        if let Err(error) = result {
            self.set_status(error);
        }
    }

    /// Read the clipboard for this command only: no pending request can change a later Ctrl+V.
    pub(crate) fn paste_text(&mut self, ctx: &egui::Context) {
        let result = (|| -> Result<(), String> {
            // The text last copied inside DeckCraft stands in for a host that has no readable system clipboard
            // (the web app) and for DeckCraft's own sentinel, never for a picture or HTML the user copied elsewhere.
            let clipboard = ClipboardHandle::of(ctx);
            let system = clipboard.read_text().map_err(|e| e.to_string())?.filter(|text| !text.is_empty());
            let text = match system {
                Some(text) if text != "\u{2060}" => text,
                Some(_) => self.session.clipboard.plain.clone(),
                None if clipboard.formats().iter().all(|mime| mime.starts_with("text/plain")) => self.session.clipboard.plain.clone(),
                None => String::new(),
            };
            if text.is_empty() {
                return Ok(());
            }
            self.run("edit.pasteText", json!({"text": text})).map(|_| ())
        })();
        if let Err(error) = result {
            self.set_status(error);
        }
    }

    pub(super) fn paste_picture(&mut self, image: &egui::ColorImage) -> Result<(), String> {
        let png = color_image_png(image)?;
        self.run("insert.picture", json!({"name": "Pasted image.png", "data": deckcraft_engine::cmd::base64_encode(&png)})).map(|_| ())
    }
}
