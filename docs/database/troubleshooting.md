# Troubleshooting

- **No provider matches this configuration:** set a registered explicit `driver` or use a scheme recognized by the provider registry. Database support is opt-in Cargo functionality.
- **Provider capability mismatch:** keep the provider declaration and returned engine capability sets identical; otherwise registry connection fails closed.
- **Connection budget exceeded:** sum configured `max_connections` values and raise the explicit process budget or reduce pool limits.
- **Connection failure has no server details:** AXVORA errors intentionally avoid driver messages that could contain credentials. Inspect the provider's secure, redacted diagnostics.
- **SQLite in-memory data appears missing:** a plain `:memory:` database belongs to one connection; use a single pool connection for this test setup or a named shared-memory URI supported by the driver.
- **No PostgreSQL/MySQL integration:** these providers are planned and have not passed real-server tests.

Do not paste connection URLs into logs or issue reports. Include provider ID, operation, sanitized driver code, runtime/toolchain, and server version instead.
