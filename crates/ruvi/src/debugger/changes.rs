//! What the variables were at the last stop, to show what changed since.

use std::collections::BTreeMap;

use super::stopped::{LOCAL, VariablePath};

/// The values of a call. Two variables of a function can have the same name,
/// so a path can have several.
pub(super) type Values = BTreeMap<VariablePath, Vec<String>>;

/// The values last seen in each call, by how many calls it is away from the
/// first one, with the name of its function.
#[derive(Clone, Debug, Default)]
pub(super) struct Seen(BTreeMap<usize, (String, Values)>);

impl Seen {
    /// Keeps the values of a call.
    pub(super) fn keep(&mut self, depth: usize, function: &str, values: Values) {
        self.0.insert(depth, (function.to_owned(), values));
    }

    /// Takes in what a later stop, `calls` deep, saw.
    pub(super) fn update(&mut self, later: Self, calls: usize) {
        self.0.extend(later.0);
        // The deeper ones ended.
        self.0.retain(|&depth, _| depth <= calls);
    }

    /// Whether the variable at `path` had another value, or is new in a call
    /// that was seen.
    pub(super) fn differs(
        &self,
        (depth, function): (usize, &str),
        path: &VariablePath,
        value: &str,
    ) -> bool {
        let Some((_, before)) = self.0.get(&depth).filter(|(name, _)| name == function) else {
            return false;
        };
        match before.get(path) {
            Some(values) => values.iter().all(|before| before != value),
            // A part of a variable can be new only because it was closed.
            None => matches!(path.as_slice(), [scope, _] if scope == LOCAL),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(names: &[&str]) -> VariablePath {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn tells_what_is_not_as_it_was() {
        let a = path(&[LOCAL, "a"]);
        let mut seen = Seen::default();
        assert!(!seen.differs((2, "add"), &a, "1"), "a call not seen before");
        let values = Values::from([(a.clone(), vec!["1".to_owned(), "2".to_owned()])]);
        seen.keep(2, "add", values);
        assert!(!seen.differs((2, "add"), &a, "1"));
        assert!(!seen.differs((2, "add"), &a, "2"), "a second `a`");
        assert!(seen.differs((2, "add"), &a, "3"));
        assert!(!seen.differs((2, "other"), &a, "3"));
        assert!(!seen.differs((3, "add"), &a, "3"), "it called itself");
        assert!(seen.differs((2, "add"), &path(&[LOCAL, "new"]), "3"));
        let part = path(&[LOCAL, "a", "x"]);
        assert!(!seen.differs((2, "add"), &part, "3"), "it was closed");
    }

    #[test]
    fn forgets_the_calls_that_ended() {
        let a = path(&[LOCAL, "a"]);
        let values = || Values::from([(a.clone(), vec!["1".to_owned()])]);
        let mut seen = Seen::default();
        seen.keep(3, "add", values());
        let mut later = Seen::default();
        later.keep(2, "main", values());
        seen.update(later, 2);
        assert!(!seen.differs((3, "add"), &a, "2"));
        assert!(seen.differs((2, "main"), &a, "2"));
    }
}
