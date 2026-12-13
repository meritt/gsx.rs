#![expect(unsafe_code, reason = "a C ABI takes and returns raw pointers")]

use std::ffi::{CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::LazyLock;

use gsx_core::document::{self, Media as CoreMedia};
use gsx_core::project::{
    FACT_MAX_ITEMS, Facts as CoreFacts, Format, MediaFact as CoreMediaFact, MediaKind, Overflow, Placement,
};
use gsx_core::{targets, wire};

pub use gsx_core::VERSION;

#[derive(Debug)]
pub struct Output(CString);

#[derive(Debug)]
pub struct Error(CString);

#[repr(C)]
#[derive(Debug)]
pub struct Media {
    pub id: *const u8,
    pub id_len: usize,
    pub cover: *const u8,
    pub cover_len: usize,
}

fn c_string(text: String) -> CString {
    CString::new(text).unwrap_or_else(|e| {
        let text = String::from_utf8_lossy(&e.into_vec()).replace('\0', "\u{FFFD}");
        CString::new(text).expect("no interior NUL")
    })
}

/// # Safety
/// `slot` is `NULL` or writable.
unsafe fn guarded<T>(slot: *mut *mut Error, f: impl FnOnce() -> Result<T, String>) -> Option<T> {
    if !slot.is_null() {
        // SAFETY: `slot` is not NULL, and the caller promises it is writable.
        unsafe { *slot = ptr::null_mut() };
    }
    let message = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(value)) => return Some(value),
        Ok(Err(message)) => message,
        Err(panic) => panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_else(|| "panic".to_owned()),
    };
    if !slot.is_null() {
        // SAFETY: `slot` is not NULL, and the caller promises it is writable.
        unsafe { *slot = Box::into_raw(Box::new(Error(c_string(message)))) };
    }
    None
}

/// # Safety
/// `slot` is `NULL` or writable.
unsafe fn output(slot: *mut *mut Error, f: impl FnOnce() -> Result<String, String>) -> *mut Output {
    // SAFETY: `slot` is as this function's contract states.
    unsafe { guarded(slot, || f().map(|json| Output(c_string(json)))) }
        .map_or(ptr::null_mut(), |output| Box::into_raw(Box::new(output)))
}

/// # Safety
/// `entries` is properly aligned and points to `len` readable entries with
/// `len * size_of::<T>() <= isize::MAX`, or `len` is 0.
unsafe fn slice<'a, T>(entries: *const T, len: usize, what: &str) -> Result<&'a [T], String> {
    match (entries.is_null(), len) {
        (_, 0) => Ok(&[]),
        (true, _) => Err(format!("{what} is NULL")),
        (false, _) if len.checked_mul(std::mem::size_of::<T>()).is_none_or(|bytes| bytes > isize::MAX as usize) => {
            Err(format!("{what} length {len} exceeds isize::MAX"))
        }
        // SAFETY: not NULL, within isize::MAX bytes, and the caller promises `len` aligned readable entries.
        (false, _) => Ok(unsafe { std::slice::from_raw_parts(entries, len) }),
    }
}

/// # Safety
/// `bytes` points to `len` bytes, or `len` is 0.
unsafe fn string<'a>(bytes: *const u8, len: usize, what: &str) -> Result<&'a str, String> {
    // SAFETY: `bytes` is as this function's contract states.
    std::str::from_utf8(unsafe { slice(bytes, len, what) }?).map_err(|_| format!("{what} must be UTF-8"))
}

/// # Safety
/// `bytes` is `NULL` or points to `len` bytes.
unsafe fn optional_string<'a>(bytes: *const u8, len: usize, what: &str) -> Result<Option<&'a str>, String> {
    if bytes.is_null() {
        return Ok(None);
    }
    // SAFETY: not NULL, and the caller promises `len` readable bytes.
    unsafe { string(bytes, len, what) }.map(Some)
}

pub const GSX_MEDIA_NONE: u32 = 0;
pub const GSX_MEDIA_IMAGE: u32 = 1;
pub const GSX_MEDIA_VIDEO: u32 = 2;
pub const GSX_MEDIA_GIF: u32 = 3;
pub const GSX_MEDIA_AUDIO: u32 = 4;

pub const GSX_PLACEMENT_NONE: u32 = 0;
pub const GSX_PLACEMENT_POST: u32 = 1;
pub const GSX_PLACEMENT_REEL: u32 = 2;
pub const GSX_PLACEMENT_STORY: u32 = 3;
pub const GSX_OVERFLOW_TRUNCATE: u32 = 0;
pub const GSX_OVERFLOW_THREAD: u32 = 1;

pub const GSX_FORMAT_IMAGE: u32 = 0;
pub const GSX_FORMAT_GIF: u32 = 1;
pub const GSX_FORMAT_VIDEO: u32 = 2;
pub const GSX_FORMAT_AUDIO: u32 = 3;

pub const GSX_MEDIA_ID_MAX_BYTES: usize = 128;
pub const GSX_MEDIA_GROUP_MIN: usize = 2;
pub const GSX_MEDIA_GROUP_MAX: usize = 64;

const _: () = assert!(
    GSX_MEDIA_ID_MAX_BYTES == document::MEDIA_ID_MAX_BYTES
        && GSX_MEDIA_GROUP_MIN == document::MEDIA_GROUP_MIN
        && GSX_MEDIA_GROUP_MAX == document::MEDIA_GROUP_MAX
);

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MediaFact {
    pub id: *const u8,
    pub id_len: usize,
    pub format: u32,
    pub alt: *const u8,
    pub alt_len: usize,
    pub spoiler: u8,
    pub inline: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Facts {
    pub media: u32,
    pub media_count: usize,
    pub placement: u32,
    pub title: *const u8,
    pub title_len: usize,
    pub target_url: *const u8,
    pub target_url_len: usize,
    pub max_characters: i64,
    pub characters_reserved_per_url: i64,
    pub caption_limit: i64,
    pub description_limit: i64,
    pub entities_allowed: u8,
    pub items: *const MediaFact,
    pub items_len: usize,
    pub hashtag_limit: i64,
    pub spoiler_text: *const u8,
    pub spoiler_text_len: usize,
    pub overflow: u32,
}

#[unsafe(no_mangle)]
pub extern "C" fn gsx_facts_default() -> Facts {
    Facts {
        media: GSX_MEDIA_NONE,
        media_count: 0,
        placement: GSX_PLACEMENT_NONE,
        title: ptr::null(),
        title_len: 0,
        target_url: ptr::null(),
        target_url_len: 0,
        max_characters: -1,
        characters_reserved_per_url: -1,
        caption_limit: -1,
        description_limit: -1,
        entities_allowed: 0,
        items: ptr::null(),
        items_len: 0,
        hashtag_limit: -1,
        spoiler_text: ptr::null(),
        spoiler_text_len: 0,
        overflow: GSX_OVERFLOW_TRUNCATE,
    }
}

impl Facts {
    /// # Safety
    /// `items` is `NULL` with `items_len` 0 or over the ceiling, or points to `items_len` entries
    /// whose `id` points to `id_len` bytes and whose `alt` is `NULL` or points to `alt_len` bytes.
    unsafe fn items(&self) -> Result<Option<Vec<CoreMediaFact<'_>>>, String> {
        let over = self.items_len > FACT_MAX_ITEMS;
        if self.items.is_null() && (self.items_len == 0 || over) {
            return Ok(None);
        }
        // SAFETY: the caller promises `items_len` readable entries.
        let entries = unsafe { slice(self.items, self.items_len, "items") }?;
        let mut list = Vec::with_capacity(if over { 0 } else { entries.len() });
        for entry in entries {
            // SAFETY: the caller promises each entry's pointers.
            let id = unsafe { string(entry.id, entry.id_len, "item id") }?;
            // SAFETY: as above.
            let alt = unsafe { optional_string(entry.alt, entry.alt_len, "item alt") }?;
            let format = match entry.format {
                GSX_FORMAT_IMAGE => Format::Image,
                GSX_FORMAT_GIF => Format::Gif,
                GSX_FORMAT_VIDEO => Format::Video,
                GSX_FORMAT_AUDIO => Format::Audio,
                other => return Err(format!("item format {other} is not GSX_FORMAT_*")),
            };
            if !over {
                list.push(CoreMediaFact { id, format, alt, spoiler: entry.spoiler != 0, inline: entry.inline != 0 });
            }
        }
        Ok(Some(list))
    }

    /// # Safety
    /// `title` is `NULL` or points to `title_len` bytes; `target_url` is `NULL` or points to
    /// `target_url_len` bytes; `spoiler_text` is `NULL` or points to `spoiler_text_len` bytes.
    unsafe fn core<'a>(&'a self, items: Option<&'a [CoreMediaFact<'a>]>) -> Result<CoreFacts<'a>, String> {
        let limit = |value: i64, what: &str| match value {
            ..0 => Ok(None),
            _ => u32::try_from(value).map(Some).map_err(|_| format!("{what} {value} is over 2^32 - 1")),
        };
        // SAFETY: the caller promises `title` is NULL or points to `title_len` readable bytes.
        let title = unsafe { optional_string(self.title, self.title_len, "title") }?;
        // SAFETY: the caller promises `target_url` is NULL or points to `target_url_len` readable bytes.
        let target_url = unsafe { optional_string(self.target_url, self.target_url_len, "target_url") }?;
        // SAFETY: the caller promises `spoiler_text` is NULL or points to `spoiler_text_len` readable bytes.
        let spoiler_text = unsafe { optional_string(self.spoiler_text, self.spoiler_text_len, "spoiler_text") }?;
        Ok(CoreFacts {
            media: match self.media {
                GSX_MEDIA_NONE => None,
                GSX_MEDIA_IMAGE => Some(MediaKind::Image),
                GSX_MEDIA_VIDEO => Some(MediaKind::Video),
                GSX_MEDIA_GIF => Some(MediaKind::Gif),
                GSX_MEDIA_AUDIO => Some(MediaKind::Audio),
                other => return Err(format!("media kind {other} is not GSX_MEDIA_*")),
            },
            media_count: self.media_count,
            placement: match self.placement {
                GSX_PLACEMENT_NONE => None,
                GSX_PLACEMENT_POST => Some(Placement::Post),
                GSX_PLACEMENT_REEL => Some(Placement::Reel),
                GSX_PLACEMENT_STORY => Some(Placement::Story),
                other => return Err(format!("placement {other} is not GSX_PLACEMENT_*")),
            },
            title,
            target_url,
            max_characters: limit(self.max_characters, "max_characters")?,
            characters_reserved_per_url: limit(self.characters_reserved_per_url, "characters_reserved_per_url")?,
            caption_limit: limit(self.caption_limit, "caption_limit")?,
            description_limit: limit(self.description_limit, "description_limit")?,
            hashtag_limit: limit(self.hashtag_limit, "hashtag_limit")?,
            spoiler_text,
            overflow: match self.overflow {
                GSX_OVERFLOW_TRUNCATE => Overflow::Truncate,
                GSX_OVERFLOW_THREAD => Overflow::Thread,
                other => return Err(format!("overflow {other} is not GSX_OVERFLOW_*")),
            },
            entities_allowed: self.entities_allowed != 0,
            items,
        })
    }
}

/// # Safety
/// `text` points to `len` bytes; `media` points to `media_len` entries whose `id` points to
/// `id_len` bytes and whose `cover` is `NULL` or points to `cover_len` bytes; all stay valid for
/// the call. `error` is `NULL` or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gsx_parse(
    text: *const u8,
    len: usize,
    media: *const Media,
    media_len: usize,
    error: *mut *mut Error,
) -> *mut Output {
    // SAFETY: every pointer is as this function's contract states.
    unsafe { output(error, || Ok(wire::parse(slice(text, len, "text")?, &media_list(media, media_len)?))) }
}

/// # Safety
/// As for `gsx_parse`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gsx_serialize(
    text: *const u8,
    len: usize,
    media: *const Media,
    media_len: usize,
    error: *mut *mut Error,
) -> *mut Output {
    // SAFETY: every pointer is as this function's contract states.
    unsafe { output(error, || Ok(wire::serialize(slice(text, len, "text")?, &media_list(media, media_len)?))) }
}

/// # Safety
/// As for `gsx_parse`; `target` points to `target_len` bytes; `facts` is `NULL` (no facts) or
/// points to a `gsx_facts` whose `title`, `target_url` and `spoiler_text` are `NULL` or point to
/// their respective byte lengths. `items` is `NULL` with `items_len` 0 (no items fact) or greater
/// than `gsx_fact_max_items()` (a count-only refusal), or points to `items_len` aligned media
/// facts, each `id` and `alt` as `id` and `cover` of `gsx_parse` media.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gsx_project(
    text: *const u8,
    len: usize,
    media: *const Media,
    media_len: usize,
    target: *const u8,
    target_len: usize,
    facts: *const Facts,
    error: *mut *mut Error,
) -> *mut Output {
    // SAFETY: every pointer is as this function's contract states.
    unsafe {
        output(error, || {
            let text = slice(text, len, "text")?;
            let name = string(target, target_len, "target")?;
            let target = targets::target(name).ok_or_else(|| format!("unknown target \"{name}\""))?;
            let media = media_list(media, media_len)?;
            let Some(facts) = facts.as_ref() else {
                return Ok(wire::project(text, &media, target, &CoreFacts::default()));
            };
            let items = facts.items()?;
            let count = facts.items_len;
            let facts = facts.core(items.as_deref())?;
            wire::refused_items(count as u64)
                .or_else(|| wire::refused(&facts))
                .map_or_else(|| Ok(wire::project(text, &media, target, &facts)), Err)
        })
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gsx_fact_max_items() -> usize {
    FACT_MAX_ITEMS
}

/// # Safety
/// `error` is `NULL` or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gsx_targets(error: *mut *mut Error) -> *mut Output {
    // SAFETY: `error` is as this function's contract states.
    unsafe { output(error, || Ok(wire::targets())) }
}

/// # Safety
/// `id` points to `len` bytes, or `len` is 0, or `len > GSX_MEDIA_ID_MAX_BYTES`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gsx_is_media_id(id: *const u8, len: usize) -> bool {
    if len == 0 || len > GSX_MEDIA_ID_MAX_BYTES || id.is_null() {
        return false;
    }
    // SAFETY: `id` is not NULL and `len <= GSX_MEDIA_ID_MAX_BYTES`; the caller promises `len` readable bytes.
    unsafe { string(id, len, "media id") }.is_ok_and(document::is_media_id)
}

#[unsafe(no_mangle)]
pub extern "C" fn gsx_media_id_max_bytes() -> usize {
    GSX_MEDIA_ID_MAX_BYTES
}

#[unsafe(no_mangle)]
pub extern "C" fn gsx_media_group_min() -> usize {
    GSX_MEDIA_GROUP_MIN
}

#[unsafe(no_mangle)]
pub extern "C" fn gsx_media_group_max() -> usize {
    GSX_MEDIA_GROUP_MAX
}

#[unsafe(no_mangle)]
pub extern "C" fn gsx_media_id_pattern() -> *const c_char {
    static PATTERN: LazyLock<CString> = LazyLock::new(|| c_string(document::MEDIA_ID_PATTERN.to_owned()));
    PATTERN.as_ptr()
}

/// # Safety
/// `media` points to `media_len` entries as `gsx_parse` states.
unsafe fn media_list<'a>(media: *const Media, media_len: usize) -> Result<Vec<CoreMedia<'a>>, String> {
    // SAFETY: the caller promises `media_len` readable entries.
    let entries = unsafe { slice(media, media_len, "media") }?;
    let mut list = Vec::with_capacity(entries.len());
    for entry in entries {
        // SAFETY: the caller promises each entry's pointers as `gsx_parse` states.
        let id = unsafe { string(entry.id, entry.id_len, "media id") }?;
        // SAFETY: as above.
        let cover = unsafe { optional_string(entry.cover, entry.cover_len, "media cover") }?;
        list.push(CoreMedia { id, cover });
    }
    Ok(list)
}

/// # Safety
/// `output` is `NULL` or came from this library and is not freed yet; `len` is `NULL` or writable.
/// The string lives until `gsx_output_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gsx_output_json(output: *const Output, len: *mut usize) -> *const c_char {
    // SAFETY: `output` is `NULL` or a live `Output`, as this function's contract states.
    let json = unsafe { output.as_ref() }.map(|output| &output.0);
    if !len.is_null() {
        // SAFETY: not NULL, and the caller promises it is writable.
        unsafe { *len = json.map_or(0, |json| json.as_bytes().len()) };
    }
    json.map_or(ptr::null(), |json| json.as_ptr())
}

/// # Safety
/// `output` is `NULL` or came from this library and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gsx_output_free(output: *mut Output) {
    if !output.is_null() {
        // SAFETY: the pointer came from `Box::into_raw` in this library and is freed once.
        drop(unsafe { Box::from_raw(output) });
    }
}

/// # Safety
/// `error` is `NULL` or came from this library and is not freed yet. The string lives until
/// `gsx_error_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gsx_error_message(error: *const Error) -> *const c_char {
    if error.is_null() {
        return ptr::null();
    }
    // SAFETY: `error` is not NULL and is a live `Error`, as this function's contract states.
    unsafe { (*error).0.as_ptr() }
}

/// # Safety
/// `error` is `NULL` or came from this library and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gsx_error_free(error: *mut Error) {
    if !error.is_null() {
        // SAFETY: the pointer came from `Box::into_raw` in `guarded` and is freed once.
        drop(unsafe { Box::from_raw(error) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gsx_version() -> *const c_char {
    static VERSION: LazyLock<CString> = LazyLock::new(|| c_string(gsx_core::VERSION.to_owned()));
    VERSION.as_ptr()
}

#[cfg(test)]
mod tests {
    use std::ffi::CStr;

    use super::*;

    fn parse(text: &[u8], media: &[Media]) -> Result<String, String> {
        let mut error = ptr::null_mut();
        // SAFETY: local buffers with their lengths and a local slot.
        let output = unsafe { gsx_parse(text.as_ptr(), text.len(), media.as_ptr(), media.len(), &raw mut error) };
        read(output, error)
    }

    fn project(text: &[u8], target: &str, facts: Option<&Facts>) -> Result<String, String> {
        project_with(text, &[], target, facts)
    }

    fn project_with(text: &[u8], ids: &[&str], target: &str, facts: Option<&Facts>) -> Result<String, String> {
        let media: Vec<Media> = ids
            .iter()
            .map(|id| Media { id: id.as_ptr(), id_len: id.len(), cover: ptr::null(), cover_len: 0 })
            .collect();
        let mut error = ptr::null_mut();
        let facts = facts.map_or(ptr::null(), ptr::from_ref);
        // SAFETY: local buffers with their lengths and a local slot.
        let output = unsafe {
            gsx_project(
                text.as_ptr(),
                text.len(),
                media.as_ptr(),
                media.len(),
                target.as_ptr(),
                target.len(),
                facts,
                &raw mut error,
            )
        };
        read(output, error)
    }

    fn read(output: *mut Output, error: *mut Error) -> Result<String, String> {
        // SAFETY: the output or the error came from this library and is read before it is freed.
        unsafe {
            if output.is_null() {
                assert!(!error.is_null());
                let message = gsx_error_message(error);
                assert!(!message.is_null());
                let message = CStr::from_ptr(message).to_str().unwrap().to_owned();
                gsx_error_free(error);
                return Err(message);
            }
            assert!(error.is_null());
            let mut len = 0;
            let json = gsx_output_json(output, &raw mut len);
            assert!(!json.is_null());
            let bytes = std::slice::from_raw_parts(json.cast::<u8>(), len + 1);
            assert_eq!(bytes[len], 0);
            let json = std::str::from_utf8(&bytes[..len]).unwrap().to_owned();
            gsx_output_free(output);
            Ok(json)
        }
    }

    fn media(id: &str, cover: Option<&str>) -> Media {
        Media {
            id: id.as_ptr(),
            id_len: id.len(),
            cover: cover.map_or(ptr::null(), str::as_ptr),
            cover_len: cover.map_or(0, str::len),
        }
    }

    #[test]
    fn returns_the_wire_json() {
        let text = "a *b* ::media{id=\"v\"}";
        let core = [CoreMedia { id: "v", cover: Some("c") }, CoreMedia { id: "c", cover: None }];
        let media = [media("v", Some("c")), media("c", None)];
        assert_eq!(parse(text.as_bytes(), &media).unwrap(), wire::parse(text.as_bytes(), &core));
        assert_eq!(parse(b"", &[]).unwrap(), wire::parse(b"", &[]));
        let doc = document::parse("::time", &[]).unwrap();
        assert_eq!(doc.diagnostics()[0].code, document::Code::MarkdownMalformed);
        assert_eq!(parse(b"::time", &[]).unwrap(), wire::result(&Ok(doc)));
        assert_eq!(parse(b"a\0b", &[]).unwrap(), wire::invalid_text(1, Some(0)));
        assert_eq!(parse(b"a\xffb", &[]).unwrap(), wire::invalid_text(1, None));
    }

    #[test]
    fn guarded_reports_a_panic_and_the_next_parse_succeeds() {
        let mut error = ptr::null_mut();
        // SAFETY: the local error slot is writable.
        let result = unsafe { output(&raw mut error, || std::panic::panic_any("internal failure".to_owned())) };
        assert!(result.is_null());
        assert_eq!(read(result, error).unwrap_err(), "internal failure");
        assert_eq!(parse(b"hello", &[]).unwrap(), wire::parse(b"hello", &[]));
    }

    #[test]
    fn serializes() {
        let text = "_a_ ::media{id=\"v\"}";
        let core = [CoreMedia { id: "v", cover: None }];
        let media = [media("v", None)];
        let mut error = ptr::null_mut();
        // SAFETY: local buffers with their lengths and a local slot.
        let output = unsafe { gsx_serialize(text.as_ptr(), text.len(), media.as_ptr(), media.len(), &raw mut error) };
        assert_eq!(read(output, error).unwrap(), wire::serialize(text.as_bytes(), &core));
        // SAFETY: a NULL text with a length is what the call must reject; a local slot.
        let output = unsafe { gsx_serialize(ptr::null(), 1, ptr::null(), 0, &raw mut error) };
        assert_eq!(read(output, error).unwrap_err(), "text is NULL");
    }

    #[test]
    fn projects_with_facts() {
        let text = "# T\n\nbody";
        let x = targets::target("x-plain").unwrap();
        assert_eq!(
            project(text.as_bytes(), "x-plain", None).unwrap(),
            wire::project(text.as_bytes(), &[], x, &CoreFacts::default())
        );
        let (title, spoiler) = ("Title", "Spoiler");
        let facts = Facts {
            media: GSX_MEDIA_VIDEO,
            media_count: 1,
            placement: GSX_PLACEMENT_STORY,
            title: title.as_ptr(),
            title_len: title.len(),
            max_characters: 100,
            entities_allowed: 2,
            hashtag_limit: 3,
            spoiler_text: spoiler.as_ptr(),
            spoiler_text_len: spoiler.len(),
            overflow: GSX_OVERFLOW_THREAD,
            ..gsx_facts_default()
        };
        let core = CoreFacts {
            media: Some(MediaKind::Video),
            media_count: 1,
            placement: Some(Placement::Story),
            title: Some(title),
            max_characters: Some(100),
            hashtag_limit: Some(3),
            spoiler_text: Some(spoiler),
            overflow: Overflow::Thread,
            entities_allowed: true,
            ..CoreFacts::default()
        };
        let youtube = targets::target("youtube-plain").unwrap();
        assert_eq!(
            project(text.as_bytes(), "youtube-plain", Some(&facts)).unwrap(),
            wire::project(text.as_bytes(), &[], youtube, &core)
        );
        assert_eq!(project(b"", "nope", None).unwrap_err(), r#"unknown target "nope""#);
        assert_eq!(project(b"", "a\"b\\", None).unwrap_err(), r#"unknown target "a"b\""#);
        let bad = Facts { media: 5, ..facts };
        assert_eq!(project(b"", "x-plain", Some(&bad)).unwrap_err(), "media kind 5 is not GSX_MEDIA_*");
        let bad = Facts { placement: 4, ..facts };
        assert_eq!(project(b"", "x-plain", Some(&bad)).unwrap_err(), "placement 4 is not GSX_PLACEMENT_*");
        let bad = Facts { overflow: 2, ..facts };
        assert_eq!(project(b"", "x-plain", Some(&bad)).unwrap_err(), "overflow 2 is not GSX_OVERFLOW_*");
        let bad = Facts { caption_limit: 1 << 32, ..facts };
        assert_eq!(project(b"", "x-plain", Some(&bad)).unwrap_err(), "caption_limit 4294967296 is over 2^32 - 1");

        let text = "Look\n\n::media{id=\"a\"}\n\nend";
        let (id, alt) = ("a", "A cat");
        let item = MediaFact {
            id: id.as_ptr(),
            id_len: id.len(),
            format: GSX_FORMAT_GIF,
            alt: alt.as_ptr(),
            alt_len: alt.len(),
            spoiler: 1,
            inline: 2,
        };
        let items = [item];
        let facts = Facts { items: items.as_ptr(), items_len: 1, ..facts };
        let core_items = [CoreMediaFact { id, format: Format::Gif, alt: Some(alt), spoiler: true, inline: true }];
        let core = CoreFacts { items: Some(&core_items), ..core };
        let discord = targets::target("discord-blocks").unwrap();
        let media = [CoreMedia { id, cover: None }];
        let output = project_with(text.as_bytes(), &[id], "discord-blocks", Some(&facts)).unwrap();
        assert_eq!(output, wire::project(text.as_bytes(), &media, discord, &core));
        assert!(output.contains(r#""reference":"media:a","alt":"A cat","spoiler":true"#), "{output}");
        let bad = [MediaFact { format: 4, ..item }];
        let bad = Facts { items: bad.as_ptr(), ..facts };
        assert_eq!(project(b"", "x-plain", Some(&bad)).unwrap_err(), "item format 4 is not GSX_FORMAT_*");
        let hostile = "x\"/><img src=\"media:evil";
        let bad = [item, MediaFact { id: hostile.as_ptr(), id_len: hostile.len(), ..item }];
        let bad = Facts { items: bad.as_ptr(), items_len: 2, ..facts };
        assert_eq!(project(b"", "telegram-html-rich", Some(&bad)).unwrap_err(), "item 1 id is not a media ID");
        let long = "a".repeat(65_537);
        let bad = Facts { title: long.as_ptr(), title_len: long.len(), ..facts };
        assert_eq!(project(b"", "x-plain", Some(&bad)).unwrap_err(), "title is over 65536 UTF-16 units");
        let bad = Facts { items: ptr::null(), ..facts };
        assert_eq!(project(b"", "x-plain", Some(&bad)).unwrap_err(), "items is NULL");
        let none: [MediaFact; 0] = [];
        let unlisted = Facts { items: ptr::null(), items_len: 0, ..facts };
        let output = project_with(text.as_bytes(), &[id], "x-plain", Some(&unlisted)).unwrap();
        assert!(output.contains("media_attached") && !output.contains("media_missing"), "{output}");
        let empty = Facts { items: none.as_ptr(), items_len: 0, ..facts };
        let output = project_with(text.as_bytes(), &[id], "x-plain", Some(&empty)).unwrap();
        assert!(output.contains("media_missing") && !output.contains("media_attached"), "{output}");
        let mut error = ptr::null_mut();
        // SAFETY: a local slot.
        let output = unsafe { gsx_targets(&raw mut error) };
        assert_eq!(read(output, error).unwrap(), wire::targets());
    }

    #[test]
    fn refuses_oversized_item_counts_after_binding_validation() {
        let id = b"bad id";
        let item = MediaFact {
            id: id.as_ptr(),
            id_len: id.len(),
            format: GSX_FORMAT_IMAGE,
            alt: ptr::null(),
            alt_len: 0,
            spoiler: 0,
            inline: 0,
        };
        let count = gsx_fact_max_items() + 1;
        let mut items = vec![item; count];
        let count_only = Facts { items_len: count, ..gsx_facts_default() };
        let listed = Facts { items: items.as_ptr(), ..count_only };
        for facts in [&count_only, &listed] {
            assert_eq!(project(b"\xff", "x-plain", Some(facts)).unwrap_err(), "items has 1025 entries, over 1024");
            assert_eq!(project(b"\xff", "missing", Some(facts)).unwrap_err(), "unknown target \"missing\"");
            let bad = Facts { title: b"\xff".as_ptr(), title_len: 1, ..*facts };
            assert_eq!(project(b"", "x-plain", Some(&bad)).unwrap_err(), "title must be UTF-8");
        }
        items[count - 1].format = 4;
        let listed = Facts { items: items.as_ptr(), ..count_only };
        assert_eq!(project(b"", "x-plain", Some(&listed)).unwrap_err(), "item format 4 is not GSX_FORMAT_*");
    }

    #[test]
    fn rejects_bad_arguments() {
        let mut error = ptr::null_mut();
        // SAFETY: a NULL text with a length is what the call must reject; the error is read before
        // it is freed.
        unsafe {
            assert!(gsx_parse(ptr::null(), 1, ptr::null(), 0, &raw mut error).is_null());
            assert_eq!(CStr::from_ptr(gsx_error_message(error)).to_str().unwrap(), "text is NULL");
            gsx_error_free(error);
            assert!(gsx_parse(ptr::null(), 0, ptr::null(), 1, &raw mut error).is_null());
            assert_eq!(CStr::from_ptr(gsx_error_message(error)).to_str().unwrap(), "media is NULL");
            gsx_error_free(error);
            let output = gsx_parse(ptr::null(), 0, ptr::null(), 0, ptr::null_mut());
            assert!(!output.is_null());
            gsx_output_free(output);
            let mut len = 99;
            assert!(gsx_output_json(ptr::null(), &raw mut len).is_null());
            assert_eq!(len, 0);
            assert!(gsx_error_message(ptr::null()).is_null());
        }
        let defaults = gsx_facts_default();
        assert_eq!(project(b"Hello", "x-plain", Some(&defaults)).unwrap(), project(b"Hello", "x-plain", None).unwrap());
        let bad = [0xffu8];
        let entry = Media { id: bad.as_ptr(), id_len: 1, cover: ptr::null(), cover_len: 0 };
        assert_eq!(parse(b"a", &[entry]).unwrap_err(), "media id must be UTF-8");
        // SAFETY: the version is a static NUL-terminated string.
        assert_eq!(unsafe { CStr::from_ptr(gsx_version()) }.to_str().unwrap(), gsx_core::VERSION);
    }

    #[test]
    fn validates_media_ids() {
        let longest = "a".repeat(GSX_MEDIA_ID_MAX_BYTES);
        let too_long = "a".repeat(GSX_MEDIA_ID_MAX_BYTES + 1);
        let valid: [&[u8]; 3] = [b"p", b"0a._:-z", longest.as_bytes()];
        let invalid: [&[u8]; 6] = [b"", b".a", b"a b", "é".as_bytes(), too_long.as_bytes(), &[b'a', 0xff]];
        // SAFETY: local buffers with their lengths, and a NULL pointer with length 0.
        unsafe {
            assert!(valid.iter().all(|id| gsx_is_media_id(id.as_ptr(), id.len())));
            assert!(!invalid.iter().any(|id| gsx_is_media_id(id.as_ptr(), id.len())));
            assert!(!gsx_is_media_id(ptr::null(), 0));
            assert!(!gsx_is_media_id(ptr::null(), usize::MAX));
        }
    }

    #[test]
    fn exposes_the_media_rule() {
        assert_eq!(gsx_media_id_max_bytes(), document::MEDIA_ID_MAX_BYTES);
        assert_eq!(gsx_media_group_min(), document::MEDIA_GROUP_MIN);
        assert_eq!(gsx_media_group_max(), document::MEDIA_GROUP_MAX);
        // SAFETY: the pattern is a static NUL-terminated string.
        let pattern = unsafe { CStr::from_ptr(gsx_media_id_pattern()) };
        assert_eq!(pattern.to_str().unwrap(), document::MEDIA_ID_PATTERN);
        assert_eq!(gsx_media_id_pattern(), pattern.as_ptr());
    }
}
