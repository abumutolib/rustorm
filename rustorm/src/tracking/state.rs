/// The state of an entity within the change tracker.
///
/// Mirrors Entity Framework's `EntityState`:
/// - `Added` — will be INSERTed on `save_changes()`
/// - `Modified` — will be UPDATEd on `save_changes()`
/// - `Deleted` — will be DELETEd on `save_changes()`
/// - `Unchanged` — tracked but no pending changes
/// - `Detached` — not tracked by the context
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityState {
    Added,
    Modified,
    Deleted,
    Unchanged,
    Detached,
}

impl std::fmt::Display for EntityState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EntityState::Added => write!(f, "Added"),
            EntityState::Modified => write!(f, "Modified"),
            EntityState::Deleted => write!(f, "Deleted"),
            EntityState::Unchanged => write!(f, "Unchanged"),
            EntityState::Detached => write!(f, "Detached"),
        }
    }
}
