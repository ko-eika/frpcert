//! DNS-01 记录传播检查：直接问权威 NS，确认 ACME 服务器能查到的 TXT 值已经就位。
//!
//! Let's Encrypt 的 DNS-01 校验会从根开始迭代解析并直接问权威 NS，
//! 所以只要权威 NS 上能看到记录就可以提交挑战，不必等公共递归 DNS 的负缓存过期。
//!
//! 注意：一个权威 NS 主机名（如 `dns19.hichina.com`）通常会解析出多个 anycast IP，
//! 其中部分 IP 可能从本机网络不可达（例如没有 IPv6 出口时的 AAAA 地址）。
//! 因此这里按「NS 主机名」分组并发查询，同组任一 IP 看到记录即可，完全没应答的 NS
//! 不会阻塞；只要应答过的权威 NS 都看到记录就继续提交挑战。

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hickory_resolver::Resolver;
use hickory_resolver::config::{NameServerConfig, ResolveHosts, ResolverConfig};
use hickory_resolver::lookup::Lookup;
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::proto::rr::{RData, RecordType};
use thiserror::Error;
use tokio::task::JoinSet;
use tracing::{debug, info, warn};

type TokioDns = Resolver<TokioRuntimeProvider>;

/// 拿不到权威 NS 时兜底用的公共递归 DNS。
pub const PUBLIC_RESOLVERS: [IpAddr; 4] = [
    IpAddr::V4(Ipv4Addr::new(223, 5, 5, 5)),
    IpAddr::V4(Ipv4Addr::new(119, 29, 29, 29)),
    IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
    IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
];

/// 一组逻辑上代表同一个 NS 的地址（一个权威 NS 主机名可能解析出多个 anycast IP）。
#[derive(Debug, Clone)]
pub struct NameServerGroup {
    /// 日志与错误信息里显示的名字（权威 NS 主机名，公共递归 DNS 直接用 IP）。
    pub name: String,
    /// 该 NS 的候选 IP；任一个应答即视为该 NS 可达。
    pub ips: Vec<IpAddr>,
}

impl NameServerGroup {
    pub fn single(ip: IpAddr) -> Self {
        Self {
            name: ip.to_string(),
            ips: vec![ip],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Propagation {
    /// 期望的 TXT 值已经可见（`require_all` 时要求所有应答过的 NS，否则至少一个）。
    Visible,
    /// 没有任何 NS 回应查询（常见于出口禁 UDP 53），无法判断；记录本身已通过 API 写入。
    Unverifiable,
}

#[derive(Debug, Error)]
pub enum PropagationError {
    #[error("没有可用的 DNS 服务器")]
    NoNameservers,
    #[error("{seconds} 秒后仍未在 {missing} 上查到期望的 TXT 记录")]
    Timeout { seconds: u64, missing: String },
}

/// 从 `/etc/resolv.conf` 文本提取可用的 `nameserver`。
///
/// 手动解析而不是交给 hickory 的 system_conf：宿主机 `resolv.conf` 里常见的
/// 带 zone 的链路本地 IPv6（如 `fe80::1%enp3s0-ovs`）会让 hickory 整体解析失败。
pub fn nameservers_from_resolv_conf(text: &str) -> Vec<IpAddr> {
    let mut servers = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let mut parts = line.split_whitespace();
        if parts.next() != Some("nameserver") {
            continue;
        }
        let Some(token) = parts.next() else {
            continue;
        };
        if token.contains('%') {
            continue;
        }
        if let Ok(ip) = token.parse::<IpAddr>()
            && !servers.contains(&ip)
        {
            servers.push(ip);
        }
    }
    servers
}

/// 用于查询 NS 记录等常规解析的系统解析器：读 `/etc/resolv.conf`，无效条目跳过，
/// 读不到或全无效时回落到公共递归 DNS。
fn system_resolver() -> Option<TokioDns> {
    let mut servers = std::fs::read_to_string("/etc/resolv.conf")
        .map(|text| nameservers_from_resolv_conf(&text))
        .unwrap_or_default();
    if servers.is_empty() {
        servers.extend_from_slice(&PUBLIC_RESOLVERS);
    }
    let config = ResolverConfig::from_name_servers(
        servers
            .into_iter()
            .map(NameServerConfig::udp_and_tcp)
            .collect(),
    );
    let mut builder = Resolver::builder_with_config(config, TokioRuntimeProvider::default());
    let options = builder.options_mut();
    options.cache_size = 0;
    options.timeout = Duration::from_secs(5);
    options.attempts = 2;
    options.ndots = 0;
    options.use_hosts_file = ResolveHosts::Never;
    builder.build().ok()
}

/// 只问指定 NS、不走缓存的解析器。
fn direct_resolver(ip: IpAddr) -> Option<TokioDns> {
    let config = ResolverConfig::from_name_servers(vec![NameServerConfig::udp_and_tcp(ip)]);
    let mut builder = Resolver::builder_with_config(config, TokioRuntimeProvider::default());
    let options = builder.options_mut();
    options.cache_size = 0;
    options.timeout = Duration::from_secs(3);
    options.attempts = 1;
    options.ndots = 0;
    options.use_hosts_file = ResolveHosts::Never;
    builder.build().ok()
}

fn has_txt_value(lookup: &Lookup, value: &str) -> bool {
    lookup.answers().iter().any(|record| match &record.data {
        RData::TXT(txt) => txt
            .txt_data
            .iter()
            .any(|part| part.as_ref() == value.as_bytes()),
        _ => false,
    })
}

/// 某一轮查询后判断是否已经可以提交挑战。
///
/// - `require_all = true`（权威 NS）：所有**应答过的** NS 都要看到记录；完全没应答的
///   NS 视为网络不可达、不阻塞（否则多 anycast IP / 无 IPv6 出口时会一直等）；
/// - `require_all = false`（公共递归 DNS）：任意一个看到即可。
fn propagation_satisfied(answered: &[bool], visible: &[bool], require_all: bool) -> bool {
    if require_all {
        let mut answered_any = false;
        for (answered, visible) in answered.iter().zip(visible) {
            if !answered {
                continue;
            }
            answered_any = true;
            if !visible {
                return false;
            }
        }
        answered_any
    } else {
        visible.iter().any(|visible| *visible)
    }
}

/// 轮询 `groups` 里的 DNS 服务器，直到 `fqdn` 的 TXT 记录里出现 `value`。
///
/// 每轮对所有 (NS, IP) 并发查询，单轮耗时上限就是一次 DNS 超时；
/// 超时后如果没有任何 NS 应答，返回 [`Propagation::Unverifiable`]，由调用方决定是否继续。
pub async fn wait_for_txt(
    fqdn: &str,
    value: &str,
    groups: &[NameServerGroup],
    require_all: bool,
    timeout: Duration,
    interval: Duration,
) -> Result<Propagation, PropagationError> {
    if groups.is_empty() {
        return Err(PropagationError::NoNameservers);
    }
    let targets: Vec<(usize, Option<Arc<TokioDns>>)> = groups
        .iter()
        .enumerate()
        .flat_map(|(group_idx, group)| {
            group
                .ips
                .iter()
                .map(move |ip| (group_idx, direct_resolver(*ip).map(Arc::new)))
        })
        .collect();
    let deadline = Instant::now() + timeout;
    let mut round = 0u32;
    loop {
        round += 1;
        let mut set = JoinSet::new();
        for (group_idx, resolver) in &targets {
            let group_idx = *group_idx;
            let resolver = resolver.clone();
            let fqdn_owned = fqdn.to_string();
            let value_owned = value.to_string();
            set.spawn(async move {
                let Some(resolver) = resolver else {
                    return (group_idx, None);
                };
                match resolver.lookup(fqdn_owned.as_str(), RecordType::TXT).await {
                    Ok(lookup) => (group_idx, Some(has_txt_value(&lookup, &value_owned))),
                    Err(err) => {
                        debug!(%fqdn_owned, %err, "查询 TXT 失败");
                        (group_idx, None)
                    }
                }
            });
        }
        let mut answered = vec![false; groups.len()];
        let mut visible = vec![false; groups.len()];
        while let Some(joined) = set.join_next().await {
            let Ok((group_idx, outcome)) = joined else {
                continue;
            };
            if let Some(ok) = outcome {
                answered[group_idx] = true;
                if ok {
                    visible[group_idx] = true;
                }
            }
        }
        let visible_names: Vec<&str> = groups
            .iter()
            .zip(&visible)
            .filter(|(_, visible)| **visible)
            .map(|(group, _)| group.name.as_str())
            .collect();
        let missing_names: Vec<&str> = groups
            .iter()
            .zip(&answered)
            .zip(&visible)
            .filter(|((_, answered), visible)| **answered && !**visible)
            .map(|((group, _), _)| group.name.as_str())
            .collect();
        let answered_count = answered.iter().filter(|answered| **answered).count();
        if propagation_satisfied(&answered, &visible, require_all) {
            info!(%fqdn, round, servers = %visible_names.join(","), "TXT 记录已可见");
            return Ok(Propagation::Visible);
        }
        if Instant::now() >= deadline {
            if answered_count == 0 {
                warn!(%fqdn, "没有任何 DNS 服务器回应，跳过传播确认，交给 ACME 服务器校验");
                return Ok(Propagation::Unverifiable);
            }
            return Err(PropagationError::Timeout {
                seconds: timeout.as_secs(),
                missing: missing_names.join(","),
            });
        }
        if round == 1 || round.is_multiple_of(6) {
            info!(
                %fqdn,
                round,
                answered = answered_count,
                total = groups.len(),
                visible = visible_names.len(),
                waiting = %missing_names.join(","),
                "等待 TXT 记录在 DNS 上传播"
            );
        }
        tokio::time::sleep(interval).await;
    }
}

/// 查询 `zone` 的权威 NS 并按主机名分组、解析出候选 IP；拿不到时返回空列表，由调用方兜底。
pub async fn authoritative_nameservers(zone: &str) -> Vec<NameServerGroup> {
    let Some(resolver) = system_resolver() else {
        debug!("没有可用的 DNS 服务器，无法查询权威 NS");
        return Vec::new();
    };
    let lookup = match resolver.lookup(zone, RecordType::NS).await {
        Ok(lookup) => lookup,
        Err(err) => {
            debug!(%zone, %err, "查询 NS 记录失败");
            return Vec::new();
        }
    };
    let mut names: Vec<String> = Vec::new();
    for record in lookup.answers() {
        let RData::NS(ns) = &record.data else {
            continue;
        };
        let name = ns.to_string().trim_end_matches('.').to_ascii_lowercase();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    let mut groups = Vec::new();
    for name in names {
        match resolver.lookup_ip(&name).await {
            Ok(addrs) => {
                let mut ips: Vec<IpAddr> = Vec::new();
                for ip in addrs.iter() {
                    if ip.is_loopback()
                        || ip.is_unspecified()
                        || matches!(ip, IpAddr::V6(v6) if v6.is_unicast_link_local())
                    {
                        continue;
                    }
                    if !ips.contains(&ip) {
                        ips.push(ip);
                    }
                }
                // IPv4 优先：容器/宿主机常常没有可用的 IPv6 出口。
                ips.sort_by_key(|ip| ip.is_ipv6());
                if ips.is_empty() {
                    debug!(%name, "权威 NS 没有可用地址");
                } else {
                    groups.push(NameServerGroup { name, ips });
                }
            }
            Err(err) => debug!(%name, %err, "解析权威 NS 地址失败"),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolv_conf_parser_skips_scoped_link_local_and_garbage() {
        let text = "\
# comment
nameserver 192.168.1.1
nameserver fe80::1%enp3s0-ovs
search lan
options edns0
nameserver 8.8.8.8
nameserver 8.8.8.8
nameserver not-an-ip
nameserver
";
        assert_eq!(
            nameservers_from_resolv_conf(text),
            vec![
                IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)),
                IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),
            ]
        );
    }

    #[test]
    fn propagation_satisfied_tolerates_unreachable_authoritative_ns() {
        // 两个权威 NS：一个应答且看到记录，另一个完全没应答（不可达）→ 可以通过
        assert!(propagation_satisfied(&[true, false], &[true, false], true));
        // 应答了但还没看到记录 → 继续等
        assert!(!propagation_satisfied(&[true, true], &[true, false], true));
        // 全都没应答 → 不算可见
        assert!(!propagation_satisfied(
            &[false, false],
            &[false, false],
            true
        ));
    }

    #[test]
    fn propagation_satisfied_for_public_resolvers_needs_any_visible() {
        assert!(propagation_satisfied(
            &[true, false, true, false],
            &[false, false, true, false],
            false
        ));
        assert!(!propagation_satisfied(
            &[true, true, false, false],
            &[false, false, false, false],
            false
        ));
    }
}
