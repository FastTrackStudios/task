//! The client, over the fake server's HTTP face, makes the promises every
//! `Remote` makes.

use caldav::Credentials;
use caldav_client::HttpRemote;
use caldav_fake::MemoryServer;

caldav_conformance::suite!(|| HttpRemote::new(
    MemoryServer::new().http(),
    "https://fake.test/",
    &Credentials::Basic {
        user: "me".into(),
        password: "not-a-real-password".into(),
    },
    "caldav",
));
