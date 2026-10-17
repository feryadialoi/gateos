//! SSRF protection for user-supplied MCP server URLs
//! (SECURITY-SENSITIVE — changes require review per threat-model).
//!
//! Two layers:
//! 1. `validate_url` — static URL checks (scheme, port, credentials, IP literals).
//! 2. `PublicDnsResolver` — a reqwest DNS resolver that blocks resolution to
//!    loopback/private/link-local/CGNAT/multicast addresses on every lookup
//!    (including through redirects and DNS rebinding attempts).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;
use std::sync::Arc;

use url::Url;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum SsrfError {
    #[error("invalid URL")]
    InvalidUrl,
    #[error("scheme not supported; use https")]
    UnsupportedScheme,
    #[error("port not supported; use the scheme's default port")]
    UnsupportedPort,
    #[error("target is in a blocked network range")]
    BlockedRange,
    #[error("DNS resolution failed or resolved to a blocked address")]
    ResolutionFailed,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SsrfPolicy {
    pub allow_private_networks: bool,
}

impl SsrfPolicy {
    /// Static URL validation. Returns the normalized URL.
    pub fn validate_url(&self, raw: &str) -> Result<Url, SsrfError> {
        let url = Url::parse(raw).map_err(|_| SsrfError::InvalidUrl)?;

        if let Some(host) = url.host_str() {
            if host.trim().is_empty() {
                return Err(SsrfError::InvalidUrl);
            }
        } else {
            return Err(SsrfError::InvalidUrl);
        }

        // No userinfo (credentials embedded in URLs are a smell and a confusion vector).
        if !url.username().is_empty() || url.password().is_some() {
            return Err(SsrfError::InvalidUrl);
        }

        match url.scheme() {
            "https" => {}
            "http" if self.allow_private_networks => {}
            "http" => return Err(SsrfError::UnsupportedScheme),
            _ => return Err(SsrfError::UnsupportedScheme),
        }

        if let Some(port) = url.port() {
            let default_ok = match url.scheme() {
                "https" if port == 443 => true,
                "http" if port == 80 => true,
                // Development allowance still restricts to sane web ports.
                "http"
                    if self.allow_private_networks
                        && (port == 8080 || port == 3000 || port == 9090) =>
                {
                    true
                }
                _ => false,
            };
            if !default_ok {
                return Err(SsrfError::UnsupportedPort);
            }
        }

        // IP-literal targets are checked statically here and again at resolution time.
        match url.host() {
            Some(url::Host::Ipv4(ip)) => {
                if !self.allow_private_networks && Self::ip_is_restricted(IpAddr::V4(ip)) {
                    return Err(SsrfError::BlockedRange);
                }
            }
            Some(url::Host::Ipv6(ip)) => {
                if !self.allow_private_networks && Self::ip_is_restricted(IpAddr::V6(ip)) {
                    return Err(SsrfError::BlockedRange);
                }
            }
            Some(url::Host::Domain(_)) => {}
            None => return Err(SsrfError::InvalidUrl),
        }

        Ok(url)
    }

    /// Checks one resolved address against the restricted ranges.
    pub fn ip_is_restricted(ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(v4) => Self::ipv4_is_restricted(v4),
            IpAddr::V6(v6) => {
                // IPv4-mapped IPv6 addresses are checked as IPv4.
                if let Some(mapped) = v6.to_ipv4_mapped() {
                    Self::ipv4_is_restricted(mapped)
                } else {
                    Self::ipv6_is_restricted(v6)
                }
            }
        }
    }

    fn ipv4_is_restricted(ip: Ipv4Addr) -> bool {
        let o = ip.octets();
        // 0.0.0.0/8 (including 0.0.0.0), 10/8, 100.64/10, 127/8, 169.254/16,
        // 172.16/12, 192.0.0/24, 192.168/16, 198.18/15, 224/4, 240/4, 255.255.255.255
        o[0] == 0
            || o[0] == 10
            || (o[0] == 100 && (64..=127).contains(&o[1]))
            || o[0] == 127
            || (o[0] == 169 && o[1] == 254)
            || (o[0] == 172 && (16..=31).contains(&o[1]))
            || (o[0] == 192 && o[1] == 0 && o[2] == 0)
            || (o[0] == 192 && o[1] == 168)
            || (o[0] == 198 && (18..=19).contains(&o[1]))
            || (o[0] & 0b1111_0000) == 0b1110_0000 // multicast 224/4
            || (o[0] & 0b1111_0000) == 0b1111_0000 // reserved 240/4
    }

    fn ipv6_is_restricted(ip: Ipv6Addr) -> bool {
        let seg = ip.segments();
        ip.is_loopback()
            || ip.is_unspecified()
            || (seg[0] & 0xfe00) == 0xfc00 // ULA fc00::/7 (top 7 bits)
            || (seg[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
            || (seg[0] & 0xff00) == 0xff00 // multicast ff00::/8
            || (seg[0] == 0x2001 && seg[1] == 0x0db8) // documentation 2001:db8::/32
    }
}

/// reqwest-compatible DNS resolver that only resolves public addresses.
/// Implements the per-lookup filter so redirects and rebinding attempts are
/// covered by the same policy.
#[derive(Clone)]
pub struct PublicDnsResolver {
    policy: SsrfPolicy,
}

impl PublicDnsResolver {
    pub fn new(policy: SsrfPolicy) -> Self {
        Self { policy }
    }

    /// Resolves a hostname and returns only addresses permitted by the policy.
    pub async fn resolve_checked(&self, host: &str) -> Result<Vec<IpAddr>, SsrfError> {
        if let Ok(ip) = IpAddr::from_str(host) {
            if !self.policy.allow_private_networks && SsrfPolicy::ip_is_restricted(ip) {
                return Err(SsrfError::BlockedRange);
            }
            return Ok(vec![ip]);
        }

        let addrs = tokio::net::lookup_host((host, 443u16))
            .await
            .map_err(|_| SsrfError::ResolutionFailed)?;

        let mut out = Vec::new();
        for a in addrs {
            let ip = a.ip();
            if !self.policy.allow_private_networks && SsrfPolicy::ip_is_restricted(ip) {
                // Existence of any blocked resolution is treated as suspicious
                // (multi-A mix: an attacker controlling DNS can steer traffic).
                return Err(SsrfError::BlockedRange);
            }
            if !out.contains(&ip) {
                out.push(ip);
            }
        }
        if out.is_empty() {
            return Err(SsrfError::ResolutionFailed);
        }
        Ok(out)
    }
}

/// Adapter for reqwest's `dns::Resolve`: every lookup passes through the policy.
impl reqwest::dns::Resolve for PublicDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        let resolver = self.clone();
        Box::pin(async move {
            let ips = resolver
                .resolve_checked(&host)
                .await
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            let addrs: reqwest::dns::Addrs =
                Box::new(ips.into_iter().map(|ip| std::net::SocketAddr::new(ip, 443)));
            Ok(addrs)
        })
    }
}

#[allow(dead_code)]
pub fn build_resolver(policy: SsrfPolicy) -> Arc<PublicDnsResolver> {
    Arc::new(PublicDnsResolver::new(policy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> SsrfPolicy {
        SsrfPolicy::default()
    }

    #[test]
    fn valid_https_url_accepted() {
        assert!(policy().validate_url("https://mcp.notion.com/mcp").is_ok());
        assert!(
            policy()
                .validate_url("https://api.githubcopilot.com/mcp/")
                .is_ok()
        );
        assert!(
            policy()
                .validate_url("https://mcp.example.com:443/x")
                .is_ok()
        );
    }

    #[test]
    fn schemes_and_ports_restricted() {
        assert_eq!(
            policy().validate_url("ftp://example.com"),
            Err(SsrfError::UnsupportedScheme)
        );
        assert_eq!(
            policy().validate_url("http://example.com"),
            Err(SsrfError::UnsupportedScheme)
        );
        assert_eq!(
            policy().validate_url("https://example.com:22"),
            Err(SsrfError::UnsupportedPort)
        );
        assert!(policy().validate_url("https://example.com:443").is_ok());
    }

    #[test]
    fn userinfo_rejected() {
        assert_eq!(
            policy().validate_url("https://user:pass@example.com"),
            Err(SsrfError::InvalidUrl)
        );
    }

    #[test]
    fn ip_literals_blocked() {
        assert_eq!(
            policy().validate_url("https://127.0.0.1/mcp"),
            Err(SsrfError::BlockedRange)
        );
        assert_eq!(
            policy().validate_url("https://[::1]/mcp"),
            Err(SsrfError::BlockedRange)
        );
        assert_eq!(
            policy().validate_url("https://169.254.169.254/computeMetadata/v1"),
            Err(SsrfError::BlockedRange)
        );
        assert_eq!(
            policy().validate_url("https://10.0.0.5/mcp"),
            Err(SsrfError::BlockedRange)
        );
        assert_eq!(
            policy().validate_url("https://192.168.1.1/mcp"),
            Err(SsrfError::BlockedRange)
        );
        assert_eq!(
            policy().validate_url("https://[::ffff:10.0.0.1]/mcp"),
            Err(SsrfError::BlockedRange)
        );
        // public IP literal fine
        assert!(policy().validate_url("https://93.184.216.34/mcp").is_ok());
    }

    #[test]
    fn dev_allows_private_networks() {
        let dev = SsrfPolicy {
            allow_private_networks: true,
        };
        assert!(dev.validate_url("http://localhost:9090/mcp").is_ok());
        assert!(dev.validate_url("http://127.0.0.1:9090/mcp").is_ok());
        assert!(
            dev.validate_url("http://localhost:1234/mcp").is_err(),
            "dev ports still restricted"
        );
        assert!(dev.validate_url("https://[fe80::1]/mcp").is_ok());
    }

    #[test]
    fn ipv4_ranges_cover_metadata_and_cgnat() {
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            100, 64, 1, 1
        ))));
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            169, 254, 0, 1
        ))));
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            172, 16, 0, 1
        ))));
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            172, 31, 255, 255
        ))));
        assert!(!SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            172, 32, 0, 1
        ))));
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            0, 0, 0, 0
        ))));
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            100, 127, 255, 255
        ))));
        assert!(!SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            100, 128, 0, 1
        ))));
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            224, 0, 0, 22
        ))));
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            240, 0, 0, 1
        ))));
        assert!(!SsrfPolicy::ip_is_restricted(IpAddr::V4(Ipv4Addr::new(
            8, 8, 8, 8
        ))));
    }

    #[test]
    fn ipv6_ranges_cover_ula_and_multicast() {
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V6(
            "fc00::1".parse().unwrap()
        )));
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V6(
            "fd12:3456::1".parse().unwrap()
        )));
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V6(
            "ff02::1".parse().unwrap()
        )));
        assert!(SsrfPolicy::ip_is_restricted(IpAddr::V6(
            "fe80::1".parse().unwrap()
        )));
        assert!(!SsrfPolicy::ip_is_restricted(IpAddr::V6(
            "2606:4700::1".parse().unwrap()
        )));
    }

    #[test]
    fn resolver_blocks_local_hostname_resolution() {
        // localhost resolves to loopback in every environment; the checked
        // resolver must refuse it when private networks are disallowed.
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let r = PublicDnsResolver::new(policy());
            let out = r.resolve_checked("localhost").await;
            assert!(matches!(
                out,
                Err(SsrfError::BlockedRange) | Err(SsrfError::ResolutionFailed)
            ));
        });
    }
}
