use crate::protocol::ALPN;
use anyhow::{Context, Result};
use iroh::{
    Endpoint, EndpointAddr, RelayMap, RelayMode, RelayUrl,
    endpoint::{Connection, presets},
};
use iroh_tickets::endpoint::EndpointTicket;
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum NetworkMode {
    /// Direct P2P with automatic UDP hole punching + E2E-encrypted public relay fallback (zero server needed).
    #[default]
    Auto,
    /// Direct P2P + self-hosted custom relay URL (e.g. `https://relay.example.com`).
    CustomRelay(String),
    /// Direct IP / LAN P2P only (disables relays; ideal for local networks and offline tests).
    LanOnly,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConnectionPathInfo {
    pub is_direct: bool,
    pub is_relay: bool,
    pub rtt_ms: Option<u32>,
    pub label: String,
}

pub async fn bind_host_endpoint(mode: &NetworkMode) -> Result<Endpoint> {
    let ep = match mode {
        NetworkMode::Auto => Endpoint::builder(presets::N0)
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .context("failed to bind P2P host endpoint")?,
        NetworkMode::CustomRelay(url) => {
            let relay_url: RelayUrl = url.parse().context("invalid custom relay URL")?;
            let map = RelayMap::from(relay_url);
            Endpoint::builder(presets::N0)
                .relay_mode(RelayMode::Custom(map))
                .alpns(vec![ALPN.to_vec()])
                .bind()
                .await
                .context("failed to bind P2P host endpoint with custom relay")?
        }
        NetworkMode::LanOnly => Endpoint::builder(presets::N0DisableRelay)
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .context("failed to bind LAN-only host endpoint")?,
    };

    if !matches!(mode, NetworkMode::LanOnly) {
        let _ = tokio::time::timeout(Duration::from_secs(4), ep.online()).await;
    }
    Ok(ep)
}

pub async fn bind_client_endpoint(mode: &NetworkMode) -> Result<Endpoint> {
    let ep = match mode {
        NetworkMode::Auto => Endpoint::builder(presets::N0)
            .bind()
            .await
            .context("failed to bind P2P viewer endpoint")?,
        NetworkMode::CustomRelay(url) => {
            let relay_url: RelayUrl = url.parse().context("invalid custom relay URL")?;
            let map = RelayMap::from(relay_url);
            Endpoint::builder(presets::N0)
                .relay_mode(RelayMode::Custom(map))
                .bind()
                .await
                .context("failed to bind P2P viewer endpoint with custom relay")?
        }
        NetworkMode::LanOnly => Endpoint::builder(presets::N0DisableRelay)
            .bind()
            .await
            .context("failed to bind LAN-only viewer endpoint")?,
    };
    Ok(ep)
}

pub fn make_ticket(ep: &Endpoint) -> String {
    EndpointTicket::new(ep.addr()).to_string()
}

pub fn parse_ticket(ticket: &str) -> Result<EndpointAddr> {
    let parsed = EndpointTicket::from_str(ticket.trim()).context("invalid P2P endpoint ticket")?;
    Ok(parsed.endpoint_addr().clone())
}

pub fn connection_path_info(conn: &Connection) -> ConnectionPathInfo {
    let paths = conn.paths();
    let selected = paths
        .iter()
        .find(|p| p.is_selected())
        .or_else(|| paths.iter().next());
    match selected {
        Some(path) => {
            let rtt_ms = Some(path.rtt().as_millis().min(9999) as u32);
            let is_direct = path.is_ip();
            let is_relay = path.is_relay();
            let label = match (is_direct, is_relay, rtt_ms) {
                (true, _, Some(ms)) => format!("Direct P2P · {ms} ms"),
                (true, _, None) => "Direct P2P".to_string(),
                (_, true, Some(ms)) => format!("Encrypted Relay · {ms} ms"),
                (_, true, None) => "Encrypted Relay".to_string(),
                _ => "Connected".to_string(),
            };
            ConnectionPathInfo {
                is_direct,
                is_relay,
                rtt_ms,
                label,
            }
        }
        None => ConnectionPathInfo {
            is_direct: false,
            is_relay: false,
            rtt_ms: None,
            label: "Connecting...".to_string(),
        },
    }
}
