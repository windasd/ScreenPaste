//! Port of `src/ScreenPaste/Output/PinSelection.cs`.

use std::fmt;
use std::sync::Arc;

/// The pins picked together (Snipaste's Ctrl+click and Ctrl+A on a pin): a move, a fade, a
/// reset, a close or a destroy on one of them then acts on them all. Immutable, every change
/// gives a new selection; items are told apart by identity (`Arc::ptr_eq`), in the order they
/// were picked. Generic so it is tested without windows; PinManager keeps the pins'.
pub struct PinSelection<T: ?Sized> {
    items: Vec<Arc<T>>,
}

impl<T: ?Sized> PinSelection<T> {
    pub fn empty() -> Self {
        Self { items: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// In the order they were picked.
    pub fn items(&self) -> &[Arc<T>] {
        &self.items
    }

    /// Whether this very item (not merely an equal one) is picked.
    pub fn contains(&self, item: &Arc<T>) -> bool {
        self.items.iter().any(|i| Arc::ptr_eq(i, item))
    }

    /// Ctrl+click: pick `item`, or drop it when it is picked already.
    pub fn toggle(&self, item: &Arc<T>) -> Self {
        if self.contains(item) {
            self.without(item)
        } else {
            let mut items = self.items.clone();
            items.push(Arc::clone(item));
            Self { items }
        }
    }

    /// Ctrl+A: pick `items` too, each once.
    pub fn with<'a>(&self, items: impl IntoIterator<Item = &'a Arc<T>>) -> Self
    where
        T: 'a,
    {
        let next = items
            .into_iter()
            .fold(self.items.clone(), |mut next, item| {
                if !next.iter().any(|i| Arc::ptr_eq(i, item)) {
                    next.push(Arc::clone(item));
                }
                next
            });
        Self { items: next }
    }

    /// Drop `item` (a pin that closed); the same selection when it was not picked.
    pub fn without(&self, item: &Arc<T>) -> Self {
        Self {
            items: self
                .items
                .iter()
                .filter(|i| !Arc::ptr_eq(i, item))
                .cloned()
                .collect(),
        }
    }

    pub fn clear(&self) -> Self {
        Self::empty()
    }

    /// What a command on `item` acts on: the whole selection when it is picked, else just
    /// itself.
    pub fn group_for(&self, item: &Arc<T>) -> Vec<Arc<T>> {
        if self.contains(item) {
            self.items.clone()
        } else {
            vec![Arc::clone(item)]
        }
    }
}

impl<T: ?Sized> Default for PinSelection<T> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<T: ?Sized> Clone for PinSelection<T> {
    fn clone(&self) -> Self {
        Self {
            items: self.items.clone(),
        }
    }
}

/// Two selections are equal when they hold the same items, by identity, in the same order.
impl<T: ?Sized> PartialEq for PinSelection<T> {
    fn eq(&self, other: &Self) -> bool {
        self.items.len() == other.items.len()
            && self
                .items
                .iter()
                .zip(&other.items)
                .all(|(a, b)| Arc::ptr_eq(a, b))
    }
}

impl<T: ?Sized> Eq for PinSelection<T> {}

impl<T: ?Sized + fmt::Debug> fmt::Debug for PinSelection<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.items).finish()
    }
}

#[cfg(test)]
mod tests {
    //! The pins picked together (Snipaste's Ctrl+click and Ctrl+A on a pin), which then move,
    //! fade, reset and close as one. Immutable, and by identity: two pins showing the same
    //! thing are still two pins. Generic, so it is tested without windows.

    use super::*;

    #[derive(Debug, PartialEq)]
    struct Item(&'static str);

    struct Items {
        a: Arc<Item>,
        b: Arc<Item>,
        c: Arc<Item>,
    }

    fn items() -> Items {
        Items {
            a: Arc::new(Item("a")),
            b: Arc::new(Item("b")),
            c: Arc::new(Item("c")),
        }
    }

    /// The selection's items, by identity, as the given ones.
    fn assert_items(expected: &[&Arc<Item>], actual: &[Arc<Item>]) {
        assert_eq!(expected.len(), actual.len(), "{actual:?}");
        for (e, a) in expected.iter().zip(actual) {
            assert!(Arc::ptr_eq(e, a), "expected {e:?}, got {a:?}");
        }
    }

    #[test]
    fn empty_holds_nothing() {
        let Items { a, .. } = items();
        let selection = PinSelection::<Item>::empty();

        assert!(selection.is_empty());
        assert_eq!(0, selection.len());
        assert!(!selection.contains(&a));
    }

    #[test]
    fn toggle_adds_an_item_not_yet_picked() {
        let Items { a, .. } = items();

        let selection = PinSelection::empty().toggle(&a);

        assert!(selection.contains(&a));
        assert_eq!(1, selection.len());
    }

    #[test]
    fn toggle_removes_an_item_already_picked() {
        let Items { a, b, .. } = items();

        let selection = PinSelection::empty().toggle(&a).toggle(&b).toggle(&a);

        assert!(!selection.contains(&a));
        assert_items(&[&b], selection.items());
    }

    #[test]
    fn toggle_leaves_the_original_as_it_was() {
        let Items { a, b, .. } = items();
        let before = PinSelection::empty().toggle(&a);

        let after = before.toggle(&b);

        assert_items(&[&a], before.items());
        assert_items(&[&a, &b], after.items());
    }

    #[test]
    fn with_adds_each_item_once_in_the_order_given() {
        let Items { a, b, c } = items();

        let selection = PinSelection::empty().toggle(&b).with([&a, &b, &c, &a]);

        assert_items(&[&b, &a, &c], selection.items());
    }

    #[test]
    fn without_removes_only_that_item() {
        let Items { a, b, c } = items();
        let selection = PinSelection::empty().with([&a, &b, &c]);

        assert_items(&[&a, &c], selection.without(&b).items());
        assert_eq!(selection, selection.without(&Arc::new(Item("x"))));
    }

    #[test]
    fn clear_empties_it() {
        let Items { a, b, .. } = items();
        let selection = PinSelection::empty().with([&a, &b]);

        assert!(selection.clear().is_empty());
    }

    #[test]
    fn contains_goes_by_identity() {
        let Items { a, .. } = items();
        let selection = PinSelection::empty().toggle(&a);

        assert!(!selection.contains(&Arc::new(Item("a"))));
    }

    #[test]
    fn group_for_a_picked_item_is_the_whole_selection() {
        let Items { a, b, .. } = items();
        let selection = PinSelection::empty().with([&a, &b]);

        assert_items(&[&a, &b], &selection.group_for(&b));
    }

    #[test]
    fn group_for_an_item_not_picked_is_just_that_item() {
        let Items { a, b, c } = items();
        let selection = PinSelection::empty().with([&a, &b]);

        assert_items(&[&c], &selection.group_for(&c));
    }
}
