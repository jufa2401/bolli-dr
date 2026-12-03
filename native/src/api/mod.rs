//! DR's API layer (non-UI): persistence, login, the account's own data. Blocking calls: run them on a worker
//! thread, never on the UI thread (see native/docs/account.md).

pub mod account;
pub mod auth;
pub mod http;
pub mod store;
