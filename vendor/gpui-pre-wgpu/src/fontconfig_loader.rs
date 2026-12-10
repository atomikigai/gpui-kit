//! Minimal zero-dependency `libfontconfig.so.1` loader for on-demand Linux/FreeBSD font discovery.
//!
//! Instead of scanning and parsing every installed font file at startup (`fontdb::load_system_fonts`),
//! queries fontconfig's binary mmap cache on demand by family name, missing codepoint, or family list.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::PathBuf;
use std::ptr::{self, NonNull};
use std::sync::{Once, OnceLock};

#[repr(C)]
struct FcConfig {
    _private: [u8; 0],
}
#[repr(C)]
struct FcPattern {
    _private: [u8; 0],
}
#[repr(C)]
struct FcObjectSet {
    _private: [u8; 0],
}
#[repr(C)]
struct FcCharSet {
    _private: [u8; 0],
}
#[repr(C)]
struct FcFontSet {
    nfont: c_int,
    _sfont: c_int,
    fonts: *mut *mut FcPattern,
}

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

const FC_MATCH_PATTERN: c_int = 0;
const FC_RESULT_MATCH: c_int = 0;
const FC_SPACING_MONO: c_int = 100;

const FC_FAMILY: *const c_char = c"family".as_ptr();
const FC_FILE: *const c_char = c"file".as_ptr();
const FC_CHARSET: *const c_char = c"charset".as_ptr();
const FC_SPACING: *const c_char = c"spacing".as_ptr();

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

pub(crate) struct Fontconfig {
    init: Once,
    fc_init: unsafe extern "C" fn() -> c_int,
    fc_pattern_create: unsafe extern "C" fn() -> *mut FcPattern,
    fc_pattern_destroy: unsafe extern "C" fn(*mut FcPattern),
    fc_pattern_add_string: unsafe extern "C" fn(*mut FcPattern, *const c_char, *const u8) -> c_int,
    fc_pattern_add_integer: unsafe extern "C" fn(*mut FcPattern, *const c_char, c_int) -> c_int,
    fc_pattern_add_charset:
        unsafe extern "C" fn(*mut FcPattern, *const c_char, *const FcCharSet) -> c_int,
    fc_pattern_get_string:
        unsafe extern "C" fn(*const FcPattern, *const c_char, c_int, *mut *mut u8) -> c_int,
    fc_object_set_create: unsafe extern "C" fn() -> *mut FcObjectSet,
    fc_object_set_add: unsafe extern "C" fn(*mut FcObjectSet, *const c_char) -> c_int,
    fc_object_set_destroy: unsafe extern "C" fn(*mut FcObjectSet),
    fc_font_list:
        unsafe extern "C" fn(*mut FcConfig, *mut FcPattern, *mut FcObjectSet) -> *mut FcFontSet,
    fc_font_set_destroy: unsafe extern "C" fn(*mut FcFontSet),
    fc_charset_create: unsafe extern "C" fn() -> *mut FcCharSet,
    fc_charset_add_char: unsafe extern "C" fn(*mut FcCharSet, c_uint) -> c_int,
    fc_charset_destroy: unsafe extern "C" fn(*mut FcCharSet),
    fc_config_substitute: unsafe extern "C" fn(*mut FcConfig, *mut FcPattern, c_int) -> c_int,
    fc_default_substitute: unsafe extern "C" fn(*mut FcPattern),
    fc_font_match:
        unsafe extern "C" fn(*mut FcConfig, *mut FcPattern, *mut c_int) -> *mut FcPattern,
}

// Function pointers and Once are thread-safe; libfontconfig >= 2.11 is internally thread-safe.
unsafe impl Send for Fontconfig {}
unsafe impl Sync for Fontconfig {}

struct PatternGuard<'a> {
    fc: &'a Fontconfig,
    ptr: NonNull<FcPattern>,
}

impl Drop for PatternGuard<'_> {
    fn drop(&mut self) {
        unsafe { (self.fc.fc_pattern_destroy)(self.ptr.as_ptr()) };
    }
}

struct ObjectSetGuard<'a> {
    fc: &'a Fontconfig,
    ptr: NonNull<FcObjectSet>,
}

impl Drop for ObjectSetGuard<'_> {
    fn drop(&mut self) {
        unsafe { (self.fc.fc_object_set_destroy)(self.ptr.as_ptr()) };
    }
}

struct FontSetGuard<'a> {
    fc: &'a Fontconfig,
    ptr: NonNull<FcFontSet>,
}

impl Drop for FontSetGuard<'_> {
    fn drop(&mut self) {
        unsafe { (self.fc.fc_font_set_destroy)(self.ptr.as_ptr()) };
    }
}

struct CharSetGuard<'a> {
    fc: &'a Fontconfig,
    ptr: NonNull<FcCharSet>,
}

impl Drop for CharSetGuard<'_> {
    fn drop(&mut self) {
        unsafe { (self.fc.fc_charset_destroy)(self.ptr.as_ptr()) };
    }
}

unsafe fn load_sym<T: Copy>(handle: *mut c_void, name: &'static CStr) -> Option<T> {
    let ptr = unsafe { dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { std::mem::transmute_copy(&ptr) })
}

impl Fontconfig {
    pub(crate) fn get() -> Option<&'static Self> {
        static INSTANCE: OnceLock<Option<Fontconfig>> = OnceLock::new();
        INSTANCE.get_or_init(Self::load).as_ref()
    }

    fn load() -> Option<Self> {
        // Keep the handle open for process lifetime; we never dlclose it.
        let handle = unsafe {
            let h = dlopen(c"libfontconfig.so.1".as_ptr(), RTLD_LAZY | RTLD_LOCAL);
            if h.is_null() {
                dlopen(c"libfontconfig.so".as_ptr(), RTLD_LAZY | RTLD_LOCAL)
            } else {
                h
            }
        };
        if handle.is_null() {
            return None;
        }
        unsafe {
            Some(Self {
                init: Once::new(),
                fc_init: load_sym(handle, c"FcInit")?,
                fc_pattern_create: load_sym(handle, c"FcPatternCreate")?,
                fc_pattern_destroy: load_sym(handle, c"FcPatternDestroy")?,
                fc_pattern_add_string: load_sym(handle, c"FcPatternAddString")?,
                fc_pattern_add_integer: load_sym(handle, c"FcPatternAddInteger")?,
                fc_pattern_add_charset: load_sym(handle, c"FcPatternAddCharSet")?,
                fc_pattern_get_string: load_sym(handle, c"FcPatternGetString")?,
                fc_object_set_create: load_sym(handle, c"FcObjectSetCreate")?,
                fc_object_set_add: load_sym(handle, c"FcObjectSetAdd")?,
                fc_object_set_destroy: load_sym(handle, c"FcObjectSetDestroy")?,
                fc_font_list: load_sym(handle, c"FcFontList")?,
                fc_font_set_destroy: load_sym(handle, c"FcFontSetDestroy")?,
                fc_charset_create: load_sym(handle, c"FcCharSetCreate")?,
                fc_charset_add_char: load_sym(handle, c"FcCharSetAddChar")?,
                fc_charset_destroy: load_sym(handle, c"FcCharSetDestroy")?,
                fc_config_substitute: load_sym(handle, c"FcConfigSubstitute")?,
                fc_default_substitute: load_sym(handle, c"FcDefaultSubstitute")?,
                fc_font_match: load_sym(handle, c"FcFontMatch")?,
            })
        }
    }

    fn ensure_init(&self) {
        self.init.call_once(|| unsafe {
            (self.fc_init)();
        });
    }

    fn pattern_string(
        &self,
        pattern: *const FcPattern,
        object: *const c_char,
        index: c_int,
    ) -> Option<&str> {
        let mut raw: *mut u8 = ptr::null_mut();
        let status = unsafe { (self.fc_pattern_get_string)(pattern, object, index, &mut raw) };
        if status != FC_RESULT_MATCH || raw.is_null() {
            return None;
        }
        unsafe { CStr::from_ptr(raw.cast::<c_char>()) }
            .to_str()
            .ok()
    }

    /// Return all system font file paths belonging to `family`.
    pub(crate) fn files_for_family(&self, family: &str) -> Vec<PathBuf> {
        let Ok(c_family) = CString::new(family) else {
            return Vec::new();
        };
        self.ensure_init();
        let Some(pat) = NonNull::new(unsafe { (self.fc_pattern_create)() }) else {
            return Vec::new();
        };
        let pat = PatternGuard { fc: self, ptr: pat };
        unsafe {
            (self.fc_pattern_add_string)(
                pat.ptr.as_ptr(),
                FC_FAMILY,
                c_family.as_bytes_with_nul().as_ptr(),
            );
        }

        let Some(os) = NonNull::new(unsafe { (self.fc_object_set_create)() }) else {
            return Vec::new();
        };
        let os = ObjectSetGuard { fc: self, ptr: os };
        unsafe {
            (self.fc_object_set_add)(os.ptr.as_ptr(), FC_FILE);
        }

        let Some(set) = NonNull::new(unsafe {
            (self.fc_font_list)(ptr::null_mut(), pat.ptr.as_ptr(), os.ptr.as_ptr())
        }) else {
            return Vec::new();
        };
        let set = FontSetGuard { fc: self, ptr: set };

        let mut paths = Vec::new();
        let count = unsafe { (*set.ptr.as_ptr()).nfont }.max(0) as usize;
        let fonts = unsafe { (*set.ptr.as_ptr()).fonts };
        if fonts.is_null() {
            return paths;
        }
        for i in 0..count {
            let entry = unsafe { *fonts.add(i) };
            if entry.is_null() {
                continue;
            }
            if let Some(file) = self.pattern_string(entry, FC_FILE, 0) {
                let path = PathBuf::from(file);
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        paths
    }

    /// Resolve the best system font file covering Unicode scalar `ch`.
    pub(crate) fn file_for_char(&self, ch: char, prefer_monospace: bool) -> Option<PathBuf> {
        self.ensure_init();
        let pat = NonNull::new(unsafe { (self.fc_pattern_create)() })?;
        let pat = PatternGuard { fc: self, ptr: pat };

        let cs = NonNull::new(unsafe { (self.fc_charset_create)() })?;
        let cs = CharSetGuard { fc: self, ptr: cs };
        unsafe {
            (self.fc_charset_add_char)(cs.ptr.as_ptr(), ch as u32);
            (self.fc_pattern_add_charset)(pat.ptr.as_ptr(), FC_CHARSET, cs.ptr.as_ptr());
            if prefer_monospace {
                (self.fc_pattern_add_integer)(pat.ptr.as_ptr(), FC_SPACING, FC_SPACING_MONO);
            }
            (self.fc_config_substitute)(ptr::null_mut(), pat.ptr.as_ptr(), FC_MATCH_PATTERN);
            (self.fc_default_substitute)(pat.ptr.as_ptr());
        }

        let mut result: c_int = 0;
        let matched = NonNull::new(unsafe {
            (self.fc_font_match)(ptr::null_mut(), pat.ptr.as_ptr(), &mut result)
        })?;
        let matched = PatternGuard {
            fc: self,
            ptr: matched,
        };
        if result != FC_RESULT_MATCH {
            return None;
        }
        self.pattern_string(matched.ptr.as_ptr(), FC_FILE, 0)
            .map(PathBuf::from)
    }

    /// Return all installed system font family names directly from fontconfig's cache.
    pub(crate) fn all_family_names(&self) -> Vec<String> {
        self.ensure_init();
        let Some(pat) = NonNull::new(unsafe { (self.fc_pattern_create)() }) else {
            return Vec::new();
        };
        let pat = PatternGuard { fc: self, ptr: pat };
        let Some(os) = NonNull::new(unsafe { (self.fc_object_set_create)() }) else {
            return Vec::new();
        };
        let os = ObjectSetGuard { fc: self, ptr: os };
        unsafe {
            (self.fc_object_set_add)(os.ptr.as_ptr(), FC_FAMILY);
        }

        let Some(set) = NonNull::new(unsafe {
            (self.fc_font_list)(ptr::null_mut(), pat.ptr.as_ptr(), os.ptr.as_ptr())
        }) else {
            return Vec::new();
        };
        let set = FontSetGuard { fc: self, ptr: set };

        let count = unsafe { (*set.ptr.as_ptr()).nfont }.max(0) as usize;
        let fonts = unsafe { (*set.ptr.as_ptr()).fonts };
        let mut names = Vec::with_capacity(count);
        if fonts.is_null() {
            return names;
        }
        for i in 0..count {
            let entry = unsafe { *fonts.add(i) };
            if entry.is_null() {
                continue;
            }
            if let Some(family) = self.pattern_string(entry, FC_FAMILY, 0) {
                names.push(family.to_owned());
            }
        }
        names
    }
}
