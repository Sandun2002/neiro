use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde_json::Value;
use tokio::sync::RwLock;

const FRESH_TTL: Duration = Duration::from_secs(120);
const STALE_TTL: Duration = Duration::from_secs(1800);
const SYSTEM_DNS_TIMEOUT: Duration = Duration::from_millis(1500);
const DOH_TIMEOUT: Duration = Duration::from_secs(4);
const PREFER_DOH_DURATION: Duration = Duration::from_secs(60);
const MAX_CACHE_HOSTS: usize = 256;
const DOH_ENDPOINTS: &[&str] = &["https://1.1.1.1/dns-query", "https://8.8.8.8/dns-query"];

struct CachedDnsEntry {
    ips: Vec<IpAddr>,
    fetched_at: Instant,
}

struct ResolverInner {
    cache: RwLock<HashMap<String, CachedDnsEntry>>,
    prefer_doh_until: RwLock<HashMap<String, Instant>>,
    in_flight_refresh: RwLock<HashSet<String>>,
    doh_client: reqwest::Client,
}

#[derive(Clone)]
pub struct ResilientDnsResolver {
    inner: Arc<ResolverInner>,
}

impl Default for ResilientDnsResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl ResilientDnsResolver {
    pub fn new() -> Self {
        let doh_client = reqwest::Client::builder()
            .http1_only()
            .connect_timeout(Duration::from_secs(2))
            .timeout(DOH_TIMEOUT)
            .pool_max_idle_per_host(0)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            inner: Arc::new(ResolverInner {
                cache: RwLock::new(HashMap::new()),
                prefer_doh_until: RwLock::new(HashMap::new()),
                in_flight_refresh: RwLock::new(HashSet::new()),
                doh_client,
            }),
        }
    }

    pub async fn evict_host(&self, host: &str) {
        let key = host.to_ascii_lowercase();
        {
            let mut guard = self.inner.cache.write().await;
            guard.remove(&key);
        }
        let now = Instant::now();
        let mut doh_guard = self.inner.prefer_doh_until.write().await;
        if doh_guard.len() >= MAX_CACHE_HOSTS {
            doh_guard.retain(|_, &mut until| until > now);
        }
        doh_guard.insert(key, now + PREFER_DOH_DURATION);
    }

    #[cfg(test)]
    pub(crate) async fn is_doh_preferred(&self, host: &str) -> bool {
        let key = host.to_ascii_lowercase();
        let guard = self.inner.prefer_doh_until.read().await;
        guard.get(&key).is_some_and(|&until| Instant::now() < until)
    }

    async fn query_doh_endpoint(&self, endpoint: &str, host: &str) -> Option<Vec<IpAddr>> {
        let url = format!("{endpoint}?name={host}&type=A");
        let resp = self
            .inner
            .doh_client
            .get(&url)
            .header("Accept", "application/dns-json")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json = resp.json::<Value>().await.ok()?;
        let ips = parse_doh_a_records(&json);
        if ips.is_empty() {
            None
        } else {
            Some(ips)
        }
    }

    async fn query_doh(&self, host: &str) -> Option<Vec<IpAddr>> {
        let f1 = self.query_doh_endpoint(DOH_ENDPOINTS[0], host);
        let f2 = self.query_doh_endpoint(DOH_ENDPOINTS[1], host);
        tokio::pin!(f1);
        tokio::pin!(f2);
        tokio::select! {
            res1 = &mut f1 => match res1 {
                Some(ips) => Some(ips),
                None => f2.await,
            },
            res2 = &mut f2 => match res2 {
                Some(ips) => Some(ips),
                None => f1.await,
            },
        }
    }

    async fn store_cache(&self, key: String, ips: Vec<IpAddr>) {
        let mut guard = self.inner.cache.write().await;
        if guard.len() >= MAX_CACHE_HOSTS && !guard.contains_key(&key) {
            if let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, entry)| entry.fetched_at)
                .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest_key);
            }
        }
        guard.insert(
            key,
            CachedDnsEntry {
                ips,
                fetched_at: Instant::now(),
            },
        );
    }

    async fn spawn_background_refresh(&self, host: String, key: String) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        {
            let mut in_flight = self.inner.in_flight_refresh.write().await;
            if !in_flight.insert(key.clone()) {
                return;
            }
        }
        let resolver = self.clone();
        tokio::spawn(async move {
            let mut refreshed = None;
            if let Ok(Ok(addrs)) = tokio::time::timeout(
                SYSTEM_DNS_TIMEOUT,
                tokio::net::lookup_host((host.as_str(), 0)),
            )
            .await
            {
                let mut ips: Vec<IpAddr> = addrs.map(|sa| sa.ip()).collect();
                sort_ipv4_first(&mut ips);
                if !ips.is_empty() {
                    refreshed = Some(ips);
                }
            }
            if refreshed.is_none() {
                refreshed = resolver.query_doh(&host).await;
            }
            if let Some(ips) = refreshed {
                resolver.store_cache(key.clone(), ips).await;
            }
            resolver.inner.in_flight_refresh.write().await.remove(&key);
        });
    }

    async fn resolve_host(&self, host: &str) -> Result<Vec<IpAddr>, String> {
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(vec![ip]);
        }

        let key = host.to_ascii_lowercase();
        let prefer_doh = {
            let guard = self.inner.prefer_doh_until.read().await;
            guard.get(&key).is_some_and(|&until| Instant::now() < until)
        };
        if prefer_doh {
            if let Some(ips) = self.query_doh(host).await {
                self.store_cache(key.clone(), ips.clone()).await;
                self.inner.prefer_doh_until.write().await.remove(&key);
                return Ok(ips);
            }
        }

        let stale_fallback = {
            let guard = self.inner.cache.read().await;
            if let Some(entry) = guard.get(&key) {
                let age = entry.fetched_at.elapsed();
                if age < FRESH_TTL {
                    return Ok(entry.ips.clone());
                }
                if age < STALE_TTL {
                    Some(entry.ips.clone())
                } else {
                    None
                }
            } else {
                None
            }
        };

        // Stale-while-revalidate: return stale IPs immediately and refresh in the background.
        if !prefer_doh {
            if let Some(ips) = stale_fallback {
                self.spawn_background_refresh(host.to_string(), key).await;
                return Ok(ips);
            }
        }

        // Primary: system DNS with a bounded timeout and IPv4-first ordering.
        if let Ok(Ok(addrs)) =
            tokio::time::timeout(SYSTEM_DNS_TIMEOUT, tokio::net::lookup_host((host, 0))).await
        {
            let mut ips: Vec<IpAddr> = addrs.map(|sa| sa.ip()).collect();
            sort_ipv4_first(&mut ips);
            if !ips.is_empty() {
                self.store_cache(key, ips.clone()).await;
                return Ok(ips);
            }
        }

        // Fallback: reuse stale cached IPs during transient DNS outages.
        if let Some(ips) = stale_fallback {
            return Ok(ips);
        }

        // Emergency cold-cache fallback: IP-literal parallel DoH (zero OS DNS lookups).
        if !prefer_doh {
            if let Some(ips) = self.query_doh(host).await {
                self.store_cache(key, ips.clone()).await;
                return Ok(ips);
            }
        }

        Err(format!("DNS resolution failed for {host}"))
    }
}

pub(crate) fn sort_ipv4_first(ips: &mut Vec<IpAddr>) {
    let mut v4 = Vec::with_capacity(ips.len());
    let mut v6 = Vec::new();
    for ip in ips.drain(..) {
        match ip {
            IpAddr::V4(_) => {
                if !v4.contains(&ip) {
                    v4.push(ip);
                }
            }
            IpAddr::V6(_) => {
                if !v6.contains(&ip) {
                    v6.push(ip);
                }
            }
        }
    }
    ips.extend(v4);
    ips.extend(v6);
}

pub(crate) fn parse_doh_a_records(json: &Value) -> Vec<IpAddr> {
    let mut ips = Vec::new();
    if let Some(answers) = json.get("Answer").and_then(|v| v.as_array()) {
        for entry in answers {
            let rec_type = entry.get("type").and_then(|v| v.as_u64());
            if matches!(rec_type, Some(1) | Some(28)) {
                if let Some(data) = entry.get("data").and_then(|v| v.as_str()) {
                    if let Ok(ip) = data.trim().parse::<IpAddr>() {
                        ips.push(ip);
                    }
                }
            }
        }
    }
    sort_ipv4_first(&mut ips);
    ips
}

impl Resolve for ResilientDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        let resolver = self.clone();
        Box::pin(async move {
            let ips = resolver
                .resolve_host(&host)
                .await
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            let addrs: Addrs = Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn test_sort_ipv4_first_orders_v4_before_v6_and_dedups() {
        let v6_a = IpAddr::V6(Ipv6Addr::LOCALHOST);
        let v4_a = IpAddr::V4(Ipv4Addr::new(142, 250, 190, 78));
        let v4_b = IpAddr::V4(Ipv4Addr::new(172, 217, 16, 46));
        let mut ips = vec![v6_a, v4_a, v6_a, v4_b, v4_a];
        sort_ipv4_first(&mut ips);
        assert_eq!(ips, vec![v4_a, v4_b, v6_a]);
    }

    #[test]
    fn test_parse_doh_a_records_extracts_valid_ips() {
        let payload = serde_json::json!({
            "Answer": [
                { "type": 5, "data": "music.youtube.com.cdn.example." },
                { "type": 28, "data": "2607:f8b0:4005:805::200e" },
                { "type": 1, "data": "142.250.190.78" },
                { "type": 1, "data": "not-an-ip" },
                { "type": 1, "data": "142.250.190.78" }
            ]
        });
        let ips = parse_doh_a_records(&payload);
        assert_eq!(ips.len(), 2);
        assert!(ips[0].is_ipv4());
        assert_eq!(ips[0], "142.250.190.78".parse::<IpAddr>().unwrap());
        assert!(ips[1].is_ipv6());
        assert_eq!(ips[1], "2607:f8b0:4005:805::200e".parse::<IpAddr>().unwrap());
    }

    #[tokio::test]
    async fn test_cache_returns_fresh_and_evicts_host() {
        let resolver = ResilientDnsResolver::new();
        let ip: IpAddr = "142.250.190.78".parse().unwrap();
        resolver
            .store_cache("music.youtube.com".to_string(), vec![ip])
            .await;

        let hit = resolver.resolve_host("MUSIC.YOUTUBE.COM").await.unwrap();
        assert_eq!(hit, vec![ip]);

        resolver.evict_host("Music.YouTube.com").await;
        let guard = resolver.inner.cache.read().await;
        assert!(!guard.contains_key("music.youtube.com"));
        drop(guard);
        assert!(resolver.is_doh_preferred("music.youtube.com").await);
        assert!(resolver.is_doh_preferred("MUSIC.YOUTUBE.COM").await);
    }

    #[tokio::test]
    async fn test_evict_host_marks_doh_preferred() {
        let resolver = ResilientDnsResolver::new();
        assert!(!resolver.is_doh_preferred("rr1---sn.googlevideo.com").await);
        resolver.evict_host("RR1---SN.GOOGLEVIDEO.COM").await;
        assert!(resolver.is_doh_preferred("rr1---sn.googlevideo.com").await);
    }

    #[tokio::test]
    async fn test_stale_while_revalidate_returns_immediately() {
        let resolver = ResilientDnsResolver::new();
        let ip: IpAddr = "142.250.190.78".parse().unwrap();
        let host = "stale-swr.invalid";
        {
            let mut guard = resolver.inner.cache.write().await;
            guard.insert(
                host.to_string(),
                CachedDnsEntry {
                    ips: vec![ip],
                    fetched_at: Instant::now() - (FRESH_TTL + Duration::from_secs(30)),
                },
            );
        }

        let start = Instant::now();
        let result = resolver.resolve_host(host).await.unwrap();
        let elapsed = start.elapsed();

        assert_eq!(result, vec![ip]);
        assert!(
            elapsed < Duration::from_millis(200),
            "Expected immediate SWR return (< 200ms), got {elapsed:?}"
        );
    }
}
