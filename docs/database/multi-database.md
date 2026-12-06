# Multiple databases

`DatabaseCatalog` supports multiple named declarations and validates a total process connection budget. `ProviderRegistry::connect` opens a specific declared configuration. `AxvoraBuilder` accepts provider/config registrations, validates service references, and initializes only databases referenced by registered services. Each service receives only the declared `DatabaseHandle`s through its `ServiceContext`; unreferenced pools are not opened. Database shutdown follows service shutdown.

If an application sets a connection budget on the host builder, the host counts only referenced database configurations. Do not pass an application's entire registry to every service.

Read replicas, tenant databases, schema ownership, cross-database consistency, and per-service pool budgets are not implemented. Count all pools against process/tenant budgets and avoid unbounded per-tenant pool creation.
