//! The open views, by number. The app holds a view's number, never a pointer: a number that was
//! closed (or never given out) finds nothing, so every call with it does nothing.

use std::collections::HashMap;

pub(crate) struct Registry<T> {
    items: HashMap<u64, T>,
    /// Items taken out for a while (`take`), by number, so `put_back` can only return one of them,
    /// and only once; one removed meanwhile isn't put back.
    out: HashMap<u64, ()>,
    /// The next number to give out. Numbers start at 1 and are never given out twice.
    next: u64,
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Registry { items: HashMap::new(), out: HashMap::new(), next: 1 }
    }
}

impl<T> Registry<T> {
    pub(crate) fn insert(&mut self, item: T) -> u64 {
        let id = self.next;
        self.next += 1;
        self.items.insert(id, item);
        id
    }

    #[cfg(test)]
    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut T> {
        self.items.get_mut(&id)
    }

    /// Removes the item `id`; one taken out for a while (`take`) isn't put back.
    pub(crate) fn remove(&mut self, id: u64) -> Option<T> {
        self.out.remove(&id);
        self.items.remove(&id)
    }

    /// Takes the item `id` out for a while, to be returned with `put_back`.
    pub(crate) fn take(&mut self, id: u64) -> Option<Taken<T>> {
        let item = self.items.remove(&id)?;
        self.out.insert(id, ());
        Some(Taken { id, item })
    }

    /// Returns an item taken out. One removed meanwhile isn't put back: it's handed back to the
    /// caller, to finish removing.
    #[must_use]
    pub(crate) fn put_back(&mut self, taken: Taken<T>) -> Option<T> {
        if self.out.remove(&taken.id).is_some() {
            self.items.insert(taken.id, taken.item);
            None
        } else {
            Some(taken.item)
        }
    }

    /// How many items there are, counting those taken out for a while.
    pub(crate) fn len(&self) -> usize {
        self.items.len() + self.out.len()
    }
}

/// An item taken out of a [`Registry`] for a while.
pub(crate) struct Taken<T> {
    id: u64,
    item: T,
}

impl<T> std::ops::Deref for Taken<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.item
    }
}

impl<T> std::ops::DerefMut for Taken<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.item
    }
}

#[cfg(test)]
mod tests {
    use super::Registry;

    #[test]
    fn a_closed_number_finds_nothing_and_is_never_given_out_again() {
        let mut views = Registry::default();
        let first = views.insert("first");
        let second = views.insert("second");
        assert_ne!(first, 0);
        assert_ne!(first, second);
        assert_eq!(views.len(), 2);
        assert_eq!(views.remove(first), Some("first"));
        assert_eq!(views.get_mut(first), None);
        assert_eq!(views.remove(first), None);
        assert_eq!(views.len(), 1);
        let third = views.insert("third");
        assert!(third != first && third != second);
        assert_eq!(views.get_mut(0), None);
        assert_eq!(views.get_mut(second), Some(&mut "second"));
    }

    #[test]
    fn an_item_taken_out_for_a_while_comes_back_unless_removed_meanwhile() {
        let mut views = Registry::default();
        let id = views.insert(String::from("page"));
        let mut taken = views.take(id).unwrap();
        // While it's out: still counted, not found, and can't be taken twice.
        assert_eq!(views.len(), 1);
        assert!(views.get_mut(id).is_none());
        assert!(views.take(id).is_none());
        taken.push('!');
        assert_eq!(views.put_back(taken), None);
        assert_eq!(views.get_mut(id).map(|s| s.as_str()), Some("page!"));
        // Removed while out (closed by a call made meanwhile): it isn't put back, but handed back.
        let taken = views.take(id).unwrap();
        assert_eq!(views.remove(id), None);
        assert_eq!(views.len(), 0);
        assert_eq!(views.put_back(taken).as_deref(), Some("page!"));
        assert!(views.get_mut(id).is_none());
        assert_eq!(views.len(), 0);
    }
}
