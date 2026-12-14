//! The open views, by number. The app holds a view's number, never a pointer: a number that was
//! closed (or never given out) finds nothing, so every call with it does nothing.

use std::collections::HashMap;

pub(crate) struct Registry<T> {
    items: HashMap<u64, T>,
    /// The next number to give out. Numbers start at 1 and are never given out twice.
    next: u64,
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Registry { items: HashMap::new(), next: 1 }
    }
}

impl<T> Registry<T> {
    pub(crate) fn insert(&mut self, item: T) -> u64 {
        let id = self.next;
        self.next += 1;
        self.items.insert(id, item);
        id
    }

    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut T> {
        self.items.get_mut(&id)
    }

    pub(crate) fn remove(&mut self, id: u64) -> Option<T> {
        self.items.remove(&id)
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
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
}
