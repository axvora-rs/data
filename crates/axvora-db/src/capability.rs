use std::collections::BTreeSet;

/// A non-SQL database family keeps its native semantics instead of pretending
/// to provide relational operations.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DatabaseFamily {
    Relational,
    Document,
    KeyValue,
    WideColumn,
    Analytical,
    Graph,
}

/// Operations a provider explicitly guarantees.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DatabaseCapability {
    ConnectionPool,
    NativeAsync,
    Transactions,
    Savepoints,
    Streaming,
    SchemaInspection,
    Migrations,
    Tls,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DatabaseCapabilities {
    pub family: DatabaseFamily,
    features: BTreeSet<DatabaseCapability>,
}

impl DatabaseCapabilities {
    pub fn new(family: DatabaseFamily) -> Self {
        Self {
            family,
            features: BTreeSet::new(),
        }
    }

    pub fn with(mut self, capability: DatabaseCapability) -> Self {
        self.features.insert(capability);
        self
    }

    pub fn supports(&self, capability: DatabaseCapability) -> bool {
        self.features.contains(&capability)
    }

    pub fn iter(&self) -> impl Iterator<Item = DatabaseCapability> + '_ {
        self.features.iter().copied()
    }
}
