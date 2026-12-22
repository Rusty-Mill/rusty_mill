---
category: Changed
changelog: rusty-search-meilisearch calls Meilisearch's REST API through rusty_request and runs on rusty_tokio; meilisearch-sdk and tokio are no longer dependencies.
---
## 2026-12-22 - rusty-search-meilisearch off meilisearch-sdk and tokio

- **Changed:** `rusty-search-meilisearch` now talks to Meilisearch's REST API through `rusty_request`, like the Elasticsearch, Algolia and Solr backends (ADR-0015, card #1309). Index create/delete, document add/delete, search and task polling keep their behaviour and error mapping; the index registry lock is `rusty_tokio::sync::RwLock`. The public `MeilisearchBackend` API is unchanged.
- **Known limitations:** tests still use `wiremock` (dev-only), to be replaced under #1372.
