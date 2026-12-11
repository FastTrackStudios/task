//! The fake keeps the server's and the account store's promises.

use caldav_fake::{MemoryAccounts, MemoryServer};

caldav_conformance::suite!(MemoryServer::new);
caldav_conformance::suite!(accounts: MemoryAccounts::new);
