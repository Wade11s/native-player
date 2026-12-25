//! RAII wrappers for the values libmpv hands back.
//!
//! Every allocation libmpv returns (`char *` from `mpv_get_property_string`,
//! an `mpv_node` filled by `mpv_get_property`/`mpv_command_ret`) has to be
//! released with `mpv_free`/`mpv_free_node_contents`, and the release call
//! lives in that same dylib — hence the `Arc<LibmpvInner>` each guard keeps
//! (AGENTS.md §5: "free every `mpv_node` … via RAII"). The guards are
//! `!Send` on purpose: the session layer allocates and frees them on the
//! thread that owns the call.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;
use std::sync::Arc;

use super::abi::{self, MpvFormat, MpvNode, MpvNodeList};
use super::library::LibmpvInner;

/// A `char *` owned by us that must be released with `mpv_free`.
#[derive(Debug)]
pub struct MpvOwnedCString {
    api: Arc<LibmpvInner>,
    ptr: NonNull<c_char>,
}

impl MpvOwnedCString {
    /// Take ownership of a string returned by libmpv.
    ///
    /// # Safety
    ///
    /// `ptr` must be NULL or a pointer returned by a libmpv allocation
    /// function documented as freeable with `mpv_free`.
    pub(crate) unsafe fn from_raw(api: Arc<LibmpvInner>, ptr: *mut c_char) -> Option<Self> {
        NonNull::new(ptr).map(|ptr| MpvOwnedCString { api, ptr })
    }

    /// The string contents.
    pub fn as_c_str(&self) -> &CStr {
        // SAFETY: libmpv strings are NUL terminated and valid until freed,
        // which only happens in `Drop`.
        unsafe { CStr::from_ptr(self.ptr.as_ptr()) }
    }

    /// The string contents, lossily decoded from UTF-8 (mpv strings are
    /// usually UTF-8 but file tags and filenames may use a legacy codepage —
    /// see the `MPV_FORMAT_STRING` docs in `client.h`).
    pub fn to_string_lossy(&self) -> String {
        self.as_c_str().to_string_lossy().into_owned()
    }
}

impl Drop for MpvOwnedCString {
    fn drop(&mut self) {
        // SAFETY: the pointer came from libmpv and is freed exactly once,
        // here, while the dylib is still mapped (`api` holds the `Arc`).
        unsafe { (self.api.symbols.free)(self.ptr.as_ptr().cast::<c_void>()) };
    }
}

/// An `mpv_node` whose contents libmpv allocated.
///
/// Dropping the guard calls `mpv_free_node_contents` — exactly once, and
/// only for nodes the client API filled (a node the caller built by hand is
/// not freed by libmpv and must not be wrapped in this guard).
#[derive(Debug)]
pub struct MpvNodeGuard {
    api: Arc<LibmpvInner>,
    node: MpvNode,
}

impl MpvNodeGuard {
    /// Wrap a node filled by libmpv.
    pub(crate) fn new(api: Arc<LibmpvInner>, node: MpvNode) -> Self {
        MpvNodeGuard { api, node }
    }

    /// The node's format (one of [`super::abi::format`]).
    pub fn format(&self) -> MpvFormat {
        self.node.format
    }

    /// Borrow the node.
    pub fn view(&self) -> MpvNodeRef<'_> {
        MpvNodeRef { node: &self.node }
    }

    /// The raw node, for callers that need to pass it on (still owned here).
    pub fn as_raw(&self) -> &MpvNode {
        &self.node
    }
}

impl Drop for MpvNodeGuard {
    fn drop(&mut self) {
        // SAFETY: the node was filled by libmpv and is freed exactly once.
        unsafe { (self.api.symbols.free_node_contents)(&mut self.node) };
    }
}

/// A borrowed view of one `mpv_node`.
#[derive(Debug, Clone, Copy)]
pub struct MpvNodeRef<'a> {
    node: &'a MpvNode,
}

impl<'a> MpvNodeRef<'a> {
    /// The node's format.
    pub fn format(&self) -> MpvFormat {
        self.node.format
    }

    /// The string value of a [`abi::format::STRING`] node.
    pub fn as_c_str(&self) -> Option<&'a CStr> {
        if self.node.format != abi::format::STRING {
            return None;
        }
        // SAFETY: the union's `string` member is valid for STRING nodes; mpv
        // never stores NULL there.
        let ptr = unsafe { self.node.u.string };
        if ptr.is_null() {
            return None;
        }
        // SAFETY: NUL-terminated, owned by mpv, valid for `'a`.
        Some(unsafe { CStr::from_ptr(ptr) })
    }

    /// The string value, lossily decoded.
    pub fn as_str(&self) -> Option<String> {
        self.as_c_str()
            .map(|value| value.to_string_lossy().into_owned())
    }

    /// The integer value of an [`abi::format::INT64`] node.
    pub fn as_i64(&self) -> Option<i64> {
        if self.node.format != abi::format::INT64 {
            return None;
        }
        // SAFETY: `int64` is the valid union member for INT64.
        Some(unsafe { self.node.u.int64 })
    }

    /// The value of a [`abi::format::DOUBLE`] node.
    pub fn as_f64(&self) -> Option<f64> {
        if self.node.format != abi::format::DOUBLE {
            return None;
        }
        // SAFETY: `double_` is the valid union member for DOUBLE.
        Some(unsafe { self.node.u.double_ })
    }

    /// The boolean value of a [`abi::format::FLAG`] node.
    pub fn as_flag(&self) -> Option<bool> {
        if self.node.format != abi::format::FLAG {
            return None;
        }
        // SAFETY: `flag` is the valid union member for FLAG.
        Some(unsafe { self.node.u.flag } != 0)
    }

    /// The bytes of a [`abi::format::BYTE_ARRAY`] node (e.g. `screenshot-raw`).
    pub fn as_byte_array(&self) -> Option<&'a [u8]> {
        if self.node.format != abi::format::BYTE_ARRAY {
            return None;
        }
        // SAFETY: `ba` is the valid union member for BYTE_ARRAY; mpv keeps
        // `data`/`size` consistent while the node is valid.
        let byte_array = unsafe { self.node.u.ba };
        let byte_array = unsafe { byte_array.as_ref()? };
        if byte_array.data.is_null() || byte_array.size == 0 {
            return Some(&[]);
        }
        // SAFETY: mpv guarantees `data` points at `size` readable bytes.
        Some(unsafe { std::slice::from_raw_parts(byte_array.data.cast::<u8>(), byte_array.size) })
    }

    /// The entries of an array or map node.
    pub fn as_list(&self) -> Option<MpvNodeListRef<'a>> {
        if self.node.format != abi::format::NODE_ARRAY && self.node.format != abi::format::NODE_MAP
        {
            return None;
        }
        // SAFETY: `list` is the valid union member for both list formats and
        // stays valid while the owning node (and its guard) lives.
        let list = unsafe { self.node.u.list };
        // SAFETY: mpv does not return NULL lists for list formats.
        let list = unsafe { list.as_ref()? };
        Some(MpvNodeListRef { list })
    }

    /// Look up a key in a [`abi::format::NODE_MAP`] node.
    pub fn get(&self, key: &str) -> Option<MpvNodeRef<'a>> {
        self.as_list()?.get(key)
    }
}

/// A borrowed view of an `mpv_node_list` (array or map).
#[derive(Debug, Clone, Copy)]
pub struct MpvNodeListRef<'a> {
    list: &'a MpvNodeList,
}

impl<'a> MpvNodeListRef<'a> {
    /// Number of entries.
    pub fn len(&self) -> usize {
        usize::try_from(self.list.num).unwrap_or(0)
    }

    /// Whether the list has no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn values(&self) -> &'a [MpvNode] {
        let len = self.len();
        if len == 0 || self.list.values.is_null() {
            return &[];
        }
        // SAFETY: mpv keeps `num` valid values for list nodes.
        unsafe { std::slice::from_raw_parts(self.list.values, len) }
    }

    /// The value at `index` (array indexing, or the value of the `index`-th
    /// map pair).
    pub fn value(&self, index: usize) -> Option<MpvNodeRef<'a>> {
        self.values().get(index).map(|node| MpvNodeRef { node })
    }

    /// The key of the `index`-th map pair; `None` for arrays.
    pub fn key(&self, index: usize) -> Option<&'a str> {
        if self.list.keys.is_null() || index >= self.len() {
            return None;
        }
        // SAFETY: for maps mpv keeps `num` valid key pointers.
        let key = unsafe { *self.list.keys.add(index) };
        if key.is_null() {
            return None;
        }
        // SAFETY: NUL-terminated, owned by mpv, valid for `'a`.
        unsafe { CStr::from_ptr(key) }.to_str().ok()
    }

    /// Iterate over `(index, value)` pairs.
    pub fn iter(&self) -> impl Iterator<Item = (usize, MpvNodeRef<'a>)> + '_ {
        (0..self.len()).filter_map(|index| self.value(index).map(|value| (index, value)))
    }

    /// Iterate over `(key, value)` map pairs (empty for arrays).
    pub fn entries(&self) -> impl Iterator<Item = (&'a str, MpvNodeRef<'a>)> + '_ {
        (0..self.len()).filter_map(|index| {
            let key = self.key(index)?;
            Some((key, self.value(index)?))
        })
    }

    /// Look up a key in a map node.
    pub fn get(&self, key: &str) -> Option<MpvNodeRef<'a>> {
        self.entries()
            .find(|(candidate, _)| *candidate == key)
            .map(|(_, value)| value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_built_map_node_reads_back() {
        // Build the same shape `track-list` has, but with static storage, so
        // the accessors can be tested without libmpv (`MpvNodeGuard` itself
        // needs a real allocation, covered by the integration tests).
        let key_track = c"id".as_ptr().cast_mut();
        let key_lang = c"lang".as_ptr().cast_mut();
        let mut keys: Vec<*mut c_char> = vec![key_track, key_lang];
        let mut values = vec![
            MpvNode {
                u: abi::MpvNodeUnion { int64: 1 },
                format: abi::format::INT64,
            },
            MpvNode {
                u: abi::MpvNodeUnion {
                    string: c"eng".as_ptr().cast_mut(),
                },
                format: abi::format::STRING,
            },
        ];
        let mut list = MpvNodeList {
            num: 2,
            values: values.as_mut_ptr(),
            keys: keys.as_mut_ptr(),
        };
        let node = MpvNode {
            u: abi::MpvNodeUnion { list: &mut list },
            format: abi::format::NODE_MAP,
        };

        let view = MpvNodeRef { node: &node };
        let list_ref = view.as_list().expect("a map node is a list");
        assert_eq!(list_ref.len(), 2);
        assert!(!list_ref.is_empty());
        assert_eq!(list_ref.key(0), Some("id"));
        assert_eq!(list_ref.key(1), Some("lang"));
        assert_eq!(view.get("id").and_then(|value| value.as_i64()), Some(1));
        assert_eq!(
            view.get("lang").and_then(|value| value.as_str()).as_deref(),
            Some("eng")
        );
        assert!(view.get("missing").is_none());
        assert_eq!(list_ref.entries().count(), 2);
        assert!(list_ref.value(9).is_none());
        assert!(list_ref.key(9).is_none());
    }

    #[test]
    fn a_scalar_node_exposes_only_its_own_format() {
        let node = MpvNode {
            u: abi::MpvNodeUnion { double_: 1.5 },
            format: abi::format::DOUBLE,
        };
        let view = MpvNodeRef { node: &node };
        assert_eq!(view.as_f64(), Some(1.5));
        assert_eq!(view.as_i64(), None);
        assert_eq!(view.as_str(), None);
        assert_eq!(view.as_flag(), None);
        assert!(view.as_list().is_none());
        assert!(view.as_byte_array().is_none());
    }

    #[test]
    fn an_empty_node_has_no_value() {
        let node = MpvNode::none();
        let view = MpvNodeRef { node: &node };
        assert_eq!(view.format(), abi::format::NONE);
        assert!(view.as_i64().is_none());
        assert!(view.as_list().is_none());
    }
}
