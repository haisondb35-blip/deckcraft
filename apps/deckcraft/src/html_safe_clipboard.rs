//! The system clipboard, read so that a missing HTML flavour is just missing.
//!
//! On Windows `arboard` reports an "HTML Format" it can't read (the clipboard holds none, as
//! after copying slides or text from many programs) as an unknown error, "failed to read
//! clipboard string", not as content that isn't there. craft-platform's `SystemClipboard::read`
//! then stops at HTML and the whole paste fails with that message. This wrapper reads HTML only
//! when the clipboard says it holds some, and takes a failed HTML read as no HTML, so the next
//! flavour asked for (text, a picture) is still tried.

use std::path::PathBuf;

use craft::platform::clipboard::{ClipboardBackend, ClipboardError, ClipboardImage, Flavor, HTML};

/// `inner`, with HTML reads that can't fail a paste.
pub struct HtmlSafe<B>(pub B);

impl<B: ClipboardBackend> ClipboardBackend for HtmlSafe<B> {
    fn write(&mut self, flavors: &[Flavor]) -> Result<usize, ClipboardError> {
        self.0.write(flavors)
    }

    fn read(&mut self, mimes: &[&str], limit: u64) -> Result<Option<Flavor>, ClipboardError> {
        if !mimes.contains(&HTML) {
            return self.0.read(mimes, limit);
        }
        // One flavour at a time, in the order asked, so HTML can be passed over.
        for &mime in mimes {
            if mime == HTML {
                if !self.0.has(&[HTML]) {
                    continue;
                }
                match self.0.read(&[HTML], limit) {
                    Ok(Some(flavor)) => return Ok(Some(flavor)),
                    Ok(None) | Err(ClipboardError::Other(_)) => continue,
                    Err(error) => return Err(error),
                }
            }
            if let Some(flavor) = self.0.read(&[mime], limit)? {
                return Ok(Some(flavor));
            }
        }
        Ok(None)
    }

    fn read_image(&mut self, limit: u64) -> Result<Option<ClipboardImage>, ClipboardError> {
        self.0.read_image(limit)
    }

    fn read_files(&mut self, limit: usize) -> Result<Option<Vec<PathBuf>>, ClipboardError> {
        self.0.read_files(limit)
    }

    fn has(&mut self, mimes: &[&str]) -> bool {
        self.0.has(mimes)
    }

    fn readable_any_time(&self) -> bool {
        self.0.readable_any_time()
    }

    fn offer(&mut self, flavors: Vec<Flavor>) {
        self.0.offer(flavors);
    }

    fn formats(&mut self) -> Vec<String> {
        self.0.formats()
    }

    fn owns(&mut self) -> Option<bool> {
        self.0.owns()
    }

    fn take_arrived(&mut self) -> bool {
        self.0.take_arrived()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft::platform::clipboard::TEXT;

    /// A clipboard holding `text` and claiming HTML it can't read, as Windows does.
    struct BrokenHtml {
        text: &'static str,
        claims_html: bool,
    }

    impl ClipboardBackend for BrokenHtml {
        fn write(&mut self, _flavors: &[Flavor]) -> Result<usize, ClipboardError> {
            Ok(0)
        }
        fn read(&mut self, mimes: &[&str], _limit: u64) -> Result<Option<Flavor>, ClipboardError> {
            match mimes.first().copied() {
                Some(HTML) => {
                    Err(ClipboardError::Other("Unknown error while interacting with the clipboard: failed to read clipboard string".into()))
                }
                Some(TEXT) => Ok(Some(Flavor::text(self.text))),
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
            mimes.contains(&HTML) && self.claims_html
        }
    }

    #[test]
    fn an_unreadable_html_flavour_falls_through_to_text() {
        for claims_html in [false, true] {
            let mut clipboard = HtmlSafe(BrokenHtml { text: "Slide 1", claims_html });
            let read = clipboard.read(&[HTML, TEXT], 1 << 20);
            assert!(matches!(&read, Ok(Some(flavor)) if flavor.mime == TEXT && flavor.data == b"Slide 1"), "claims HTML {claims_html}: {read:?}");
        }
    }

    #[test]
    fn reads_without_html_are_passed_through() {
        let mut clipboard = HtmlSafe(BrokenHtml { text: "x", claims_html: true });
        assert!(matches!(clipboard.read(&[TEXT], 10), Ok(Some(_))));
    }
}
