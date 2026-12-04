//! HTTPS (rustls, no OpenSSL from the TV: its libcrypto is 1.0.2)

use std::io::Read;
use std::time::Duration;

#[derive(Clone)]
pub struct Net {
    pub(crate) agent: ureq::Agent,
}

impl Net {
    pub fn new() -> Net {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_recv_response(Some(Duration::from_secs(10)))
            .timeout_recv_body(Some(Duration::from_secs(30)))
            .user_agent("Mozilla/5.0 (Web0S; Linux) JustinDR-native/0.2")
            // Channel hosts stay connected between zaps (one Akamai host per channel)
            .max_idle_age(Duration::from_secs(300))
            .max_idle_connections_per_host(2)
            .build();
        Net { agent: config.into() }
    }

    /// A whole small reply (playlists, JSON) as text
    pub fn text(&self, url: &str) -> Result<String, String> {
        let mut res = self.agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
        res.body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| format!("{url}: {e}"))
    }

    /// A reply as a stream (segments: demuxed while they arrive)
    pub fn reader(&self, url: &str) -> Result<impl Read + use<>, String> {
        let res = self.agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
        Ok(res.into_body().into_reader())
    }
}
