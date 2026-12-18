//! The system clipboard as DeckCraft reads and writes it, around craft-platform's
//! `SystemClipboard`.
//!
//! - **Slides and objects.** On Windows `SystemClipboard` writes only the standard formats and
//!   reads nothing else, so the slides DeckCraft copies (`application/x-deckcraft-objects`) never
//!   reached the clipboard and a paste found only their picture. Formats named
//!   `application/x-…` go out beside the standard ones and are read back through
//!   `craft-clipboard`, by the same name.
//! - **HTML.** `arboard` on Windows reports an "HTML Format" it can't read as an unknown error
//!   ("failed to read clipboard string"), not as content that isn't there, which stopped the
//!   whole paste. HTML is read only when the clipboard holds some, and a failed read counts as
//!   none, so the next format asked for is still tried.

use std::path::PathBuf;

use craft::platform::clipboard::{ClipboardBackend, ClipboardError, ClipboardImage, Flavor, HTML};

/// Whether `mime` is an app's own format rather than one `SystemClipboard` knows.
fn is_own(mime: &str) -> bool {
    mime.starts_with("application/x-")
}

/// Where an app's own formats are kept beside a copy.
pub trait OwnFormats: Send {
    /// Adds `data` under `name` without clearing what is there.
    fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String>;
    /// The bytes under `name`, when the clipboard holds that format.
    fn get(&mut self, name: &str) -> Option<Vec<u8>>;
    /// Whether the clipboard holds `name`.
    fn holds(&mut self, name: &str) -> bool;
}

/// The operating system's clipboard, through `craft-clipboard`.
#[cfg(windows)]
pub struct SystemOwn;

#[cfg(windows)]
impl OwnFormats for SystemOwn {
    fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        craft_clipboard::add_own(name, data)
    }
    fn get(&mut self, name: &str) -> Option<Vec<u8>> {
        craft_clipboard::own(name)
    }
    fn holds(&mut self, name: &str) -> bool {
        craft_clipboard::holds_own(name)
    }
}

/// `inner` with DeckCraft's own formats kept and HTML reads that can't fail a paste.
pub struct DeckClipboard<B, O> {
    pub inner: B,
    pub own: O,
}

#[cfg(windows)]
impl<B> DeckClipboard<B, SystemOwn> {
    pub fn new(inner: B) -> Self {
        Self { inner, own: SystemOwn }
    }
}

impl<B: ClipboardBackend, O: OwnFormats> DeckClipboard<B, O> {
    fn read_one(&mut self, mime: &str, limit: u64) -> Result<Option<Flavor>, ClipboardError> {
        if is_own(mime) {
            if !self.own.holds(mime) {
                return Ok(None);
            }
            let Some(data) = self.own.get(mime) else { return Ok(None) };
            if data.len() as u64 > limit {
                return Err(ClipboardError::TooLarge { limit });
            }
            return Ok(Some(Flavor::new(mime.to_owned(), data)));
        }
        if mime == HTML {
            if !self.inner.has(&[HTML]) {
                return Ok(None);
            }
            return match self.inner.read(&[HTML], limit) {
                Err(ClipboardError::Other(_)) => Ok(None),
                read => read,
            };
        }
        self.inner.read(&[mime], limit)
    }
}

impl<B: ClipboardBackend, O: OwnFormats> ClipboardBackend for DeckClipboard<B, O> {
    fn write(&mut self, flavors: &[Flavor]) -> Result<usize, ClipboardError> {
        let standard: Vec<usize> = (0..flavors.len()).filter(|&i| !is_own(&flavors[i].mime)).collect();
        let shown: Vec<Flavor> = standard.iter().map(|&i| flavors[i].clone()).collect();
        let written = self.inner.write(&shown)?;
        for flavor in flavors.iter().filter(|flavor| is_own(&flavor.mime)) {
            if let Err(error) = self.own.add(&flavor.mime, &flavor.data) {
                log::warn!("clipboard: couldn't add {}: {error}", flavor.mime);
            }
        }
        // The index is into what the caller offered.
        Ok(standard.get(written).copied().unwrap_or(written))
    }

    fn read(&mut self, mimes: &[&str], limit: u64) -> Result<Option<Flavor>, ClipboardError> {
        if !mimes.iter().any(|&mime| mime == HTML || is_own(mime)) {
            return self.inner.read(mimes, limit);
        }
        for &mime in mimes {
            if let Some(flavor) = self.read_one(mime, limit)? {
                return Ok(Some(flavor));
            }
        }
        Ok(None)
    }

    fn read_image(&mut self, limit: u64) -> Result<Option<ClipboardImage>, ClipboardError> {
        self.inner.read_image(limit)
    }

    fn read_files(&mut self, limit: usize) -> Result<Option<Vec<PathBuf>>, ClipboardError> {
        self.inner.read_files(limit)
    }

    fn has(&mut self, mimes: &[&str]) -> bool {
        let (own, standard): (Vec<&str>, Vec<&str>) = mimes.iter().partition(|mime| is_own(mime));
        own.into_iter().any(|mime| self.own.holds(mime)) || (!standard.is_empty() && self.inner.has(&standard))
    }

    fn readable_any_time(&self) -> bool {
        self.inner.readable_any_time()
    }

    fn offer(&mut self, flavors: Vec<Flavor>) {
        self.inner.offer(flavors);
    }

    fn formats(&mut self) -> Vec<String> {
        self.inner.formats()
    }

    fn owns(&mut self) -> Option<bool> {
        self.inner.owns()
    }

    fn take_arrived(&mut self) -> bool {
        self.inner.take_arrived()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use craft::platform::clipboard::TEXT;

    const SLIDES: &str = "application/x-deckcraft-objects";

    /// A clipboard keeping only text, and claiming HTML it can't read, as Windows does.
    #[derive(Default)]
    struct Standard {
        text: Option<String>,
        claims_html: bool,
    }

    impl ClipboardBackend for Standard {
        fn write(&mut self, flavors: &[Flavor]) -> Result<usize, ClipboardError> {
            assert!(flavors.iter().all(|flavor| !is_own(&flavor.mime)), "own formats reach the standard writer");
            self.text = flavors.iter().find(|flavor| flavor.mime == TEXT).map(|flavor| String::from_utf8_lossy(&flavor.data).into_owned());
            Ok(0)
        }
        fn read(&mut self, mimes: &[&str], _limit: u64) -> Result<Option<Flavor>, ClipboardError> {
            match mimes.first().copied() {
                Some(HTML) => {
                    Err(ClipboardError::Other("Unknown error while interacting with the clipboard: failed to read clipboard string".into()))
                }
                Some(TEXT) => Ok(self.text.as_deref().map(Flavor::text)),
                _ => Ok(None),
            }
        }
        fn read_image(&mut self, _limit: u64) -> Result<Option<ClipboardImage>, ClipboardError> {
            Ok(None)
        }
        fn read_files(&mut self, _limit: usize) -> Result<Option<Vec<PathBuf>>, ClipboardError> {
            Ok(None)
        }
        fn has(&mut self, mimes: &[&str]) -> bool {
            mimes.iter().any(|&mime| (mime == HTML && self.claims_html) || (mime == TEXT && self.text.is_some()))
        }
    }

    #[derive(Default)]
    struct Own(BTreeMap<String, Vec<u8>>);

    impl OwnFormats for Own {
        fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
            self.0.insert(name.to_owned(), data.to_vec());
            Ok(())
        }
        fn get(&mut self, name: &str) -> Option<Vec<u8>> {
            self.0.get(name).cloned()
        }
        fn holds(&mut self, name: &str) -> bool {
            self.0.contains_key(name)
        }
    }

    #[test]
    fn copied_slides_paste_back_as_slides() {
        let mut clipboard = DeckClipboard { inner: Standard::default(), own: Own::default() };
        let copy = [Flavor::text("Slide 1"), Flavor::new(SLIDES, vec![1, 2, 3])];
        assert!(clipboard.write(&copy).is_ok());
        assert!(clipboard.has(&[SLIDES]));
        let read = clipboard.read(&[SLIDES], 1 << 20);
        assert!(matches!(&read, Ok(Some(flavor)) if flavor.mime == SLIDES && flavor.data == [1, 2, 3]), "{read:?}");
        // The standard formats still went out for other programs.
        assert!(matches!(clipboard.read(&[TEXT], 1 << 20), Ok(Some(_))));
    }

    #[test]
    fn an_unreadable_html_flavour_falls_through_to_text() {
        for claims_html in [false, true] {
            let mut clipboard = DeckClipboard { inner: Standard { text: Some("Slide 1".into()), claims_html }, own: Own::default() };
            let read = clipboard.read(&[HTML, TEXT], 1 << 20);
            assert!(matches!(&read, Ok(Some(flavor)) if flavor.mime == TEXT && flavor.data == b"Slide 1"), "claims HTML {claims_html}: {read:?}");
        }
    }
}
