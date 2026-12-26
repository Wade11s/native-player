//! The order a list is put in by what its items are (P3.5, issue #29).
//!
//! The port of upstream GridPlayer's `gridplayer/utils/list_order.py`
//! (`item_name`, `list_base`, `sorted_items`, `in_order`) over this app's own
//! list items, pinned by the oracle's `list_order_cases` (72).
//!
//! Two upstream facts the replay depends on:
//!
//! - **stable sorts**: Python's `list.sort` is stable, so items a key cannot
//!   tell apart keep their order. Rust's `sort_by` is stable too.
//! - **the base folder**: `item_name` names an item by its title, else by its
//!   path *relative to the folder the list was read from* when it is under it,
//!   else by its file name. `list_base` is that folder only for a list whose
//!   source is a folder, so a list read from a `.m3u` names files by path.
//!
//! `shuffle` is the one sort whose upstream permutation is Python's MT19937
//! seeded by the caller; this module's shuffle is its own documented
//! generator, and the oracle replay asserts the weaker, honest property the
//! README pins: the result is a permutation of the input, and the same seed
//! gives the same order.

use crate::library::natural::NaturalKey;
use crate::media_lists::m3u::{file_name_of, is_strm_file_name, relative_to};
use crate::playlist::enums::ListSort;

/// One item as the ordering rules see it: a file or link and what the list
/// says about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderItem {
    /// The file's path or the link as written.
    pub uri: String,
    /// Whether `uri` is a path (upstream `Path`) rather than a link (`str`).
    pub uri_is_path: bool,
    /// What the list calls it.
    pub title: Option<String>,
    /// How long the list says it is.
    pub duration_ms: Option<i64>,
    /// The group it is in.
    pub group: Option<String>,
    /// How often the site it is on says it was viewed.
    pub view_count: Option<i64>,
    /// When the site it is on says it was published.
    pub published: Option<i64>,
}

/// The name an item goes by on the list (upstream `item_name`).
pub fn item_name(item: &OrderItem, base: Option<&str>) -> String {
    if let Some(title) = item.title.as_deref().filter(|title| !title.is_empty()) {
        return title.to_owned();
    }

    if item.uri_is_path {
        if let Some(base) = base {
            if let Some(relative) = relative_to(&item.uri, base) {
                return relative;
            }
        }

        if is_strm_file_name(&file_name_of(&item.uri)) {
            let name = file_name_of(&item.uri);
            return name[..name.rfind('.').unwrap_or(name.len())].to_owned();
        }

        return file_name_of(&item.uri);
    }

    item.uri.clone()
}

/// The items in the order `sort` puts them in; the ones it cannot tell apart
/// stay as they were (upstream `sorted_items`).
pub fn sorted_items(items: &[OrderItem], sort: ListSort, base: Option<&str>) -> Vec<OrderItem> {
    sorted_indices(items, sort, base, None)
        .into_iter()
        .map(|index| items[index].clone())
        .collect()
}

/// The places of `items` in the order `sort` puts them in (the replay's
/// identity-preserving form of [`sorted_items`]).
///
/// `shuffle_seed` is only read for [`ListSort::Shuffle`].
pub fn sorted_indices(
    items: &[OrderItem],
    sort: ListSort,
    base: Option<&str>,
    shuffle_seed: Option<u64>,
) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..items.len()).collect();

    match sort {
        ListSort::Name => {
            let keys: Vec<NaturalKey> =
                items.iter().map(|item| NaturalKey::new(&item_name(item, base))).collect();
            indices.sort_by(|one, other| keys[*one].cmp(&keys[*other]));
        }
        ListSort::Length => {
            indices.sort_by_key(|index| {
                let item = &items[*index];
                (item.duration_ms.is_none(), item.duration_ms.unwrap_or(0))
            });
        }
        ListSort::Group => {
            let group_keys: Vec<NaturalKey> = items
                .iter()
                .map(|item| NaturalKey::new(item.group.as_deref().unwrap_or("")))
                .collect();
            let name_keys: Vec<NaturalKey> = items
                .iter()
                .map(|item| NaturalKey::new(&item_name(item, base)))
                .collect();
            indices.sort_by(|one, other| {
                group_keys[*one]
                    .cmp(&group_keys[*other])
                    .then_with(|| name_keys[*one].cmp(&name_keys[*other]))
            });
        }
        ListSort::Views => {
            indices.sort_by_key(|index| sort_down(items[*index].view_count));
        }
        ListSort::Published => {
            indices.sort_by_key(|index| sort_down(items[*index].published));
        }
        ListSort::Shuffle => shuffle_indices(&mut indices, shuffle_seed.unwrap_or(0)),
    }

    indices
}

/// The list put in the order it was sorted in and back to front where it was
/// turned: as it is where it was in neither (upstream `in_order`).
///
/// `sort` is the list's own sort (`None` for a list that keeps the order it
/// was put in), not a choice being applied.
pub fn in_order(
    items: &[OrderItem],
    sort: Option<ListSort>,
    is_reversed: bool,
    base: Option<&str>,
    shuffle_seed: Option<u64>,
) -> Vec<usize> {
    let mut indices = match sort {
        Some(sort) => sorted_indices(items, sort, base, shuffle_seed),
        None => (0..items.len()).collect(),
    };

    if is_reversed {
        indices.reverse();
    }

    indices
}

/// Largest first, and `None` after all (upstream `_sort_down`).
fn sort_down(value: Option<i64>) -> (bool, i64) {
    (value.is_none(), -(value.unwrap_or(0)))
}

/// A deterministic in-place shuffle: a documented generator of this app's
/// own (upstream uses Python's `random.shuffle`; the oracle replay checks the
/// permutation, not its MT19937 order).
pub fn shuffle_indices(indices: &mut [usize], seed: u64) {
    let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;

    for position in (1..indices.len()).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let pick = ((state >> 33) as usize) % (position + 1);
        indices.swap(position, pick);
    }
}

/// The folder a list was read from, when it was one (upstream `list_base`).
pub fn list_base(kind: Option<&str>, location: Option<&str>) -> Option<String> {
    match (kind, location) {
        (Some("folder"), Some(location)) => Some(location.to_owned()),
        _ => None,
    }
}
