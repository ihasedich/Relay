use crate::models::{Provider, ProviderFilter, Relay};
use rand::Rng;
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

/// Picks 1 representative relay per `(provider, country_code, city)` so the entire global
/// catalog can be latency-probed quickly.
///
/// Ordered in two tiers: first 1 city per `(provider, country_code)` so every country lights up
/// with a real latency badge quickly, followed by secondary cities in multi-city countries.
pub fn select_representative_targets(
    relays: &[Relay],
    allow_mv: bool,
    allow_pia: bool,
    allow_proton: bool,
    filter: ProviderFilter,
) -> Vec<(String, Ipv4Addr)> {
    // Pick the highest-weight (lowest-load) relay per (provider, country, city) so
    // latency scans and Fastest Connect don't land on saturated #1 nodes.
    let mut best_by_city: HashMap<(Provider, String, String), &Relay> = HashMap::new();
    let mut city_order: Vec<(Provider, String, String)> = Vec::new();

    for relay in relays {
        let allowed = match relay.provider {
            Provider::Mullvad => allow_mv,
            Provider::Pia => allow_pia,
            Provider::Proton => allow_proton,
        };
        if !allowed || !filter.matches(relay.provider) {
            continue;
        }
        let city_key = (
            relay.provider,
            relay.country_code.clone(),
            relay.city.clone(),
        );
        match best_by_city.get_mut(&city_key) {
            Some(existing) => {
                let candidate_rank = (relay.is_standard_routing(), relay.weight);
                let existing_rank = (existing.is_standard_routing(), existing.weight);
                if candidate_rank > existing_rank {
                    *existing = relay;
                }
            }
            None => {
                city_order.push(city_key.clone());
                best_by_city.insert(city_key, relay);
            }
        }
    }

    let mut seen_countries: HashSet<(Provider, String)> = HashSet::new();
    let mut primary = Vec::new();
    let mut secondary = Vec::new();

    for city_key in city_order {
        let Some(relay) = best_by_city.get(&city_key) else {
            continue;
        };
        let country_key = (relay.provider, relay.country_code.clone());
        if seen_countries.insert(country_key) {
            primary.push((relay.id.clone(), relay.ipv4_addr));
        } else {
            secondary.push((relay.id.clone(), relay.ipv4_addr));
        }
    }
    primary.extend(secondary);
    primary
}

/// Picks a backup relay for any `(provider, country_code, city)` whose first representative
/// didn't reply to ICMP (some individual relays filter ICMP while siblings in the same city reply).
pub fn select_backup_targets(
    relays: &[Relay],
    allow_mv: bool,
    allow_pia: bool,
    allow_proton: bool,
    filter: ProviderFilter,
    answered_ids: &HashSet<String>,
    first_wave_ids: &HashSet<String>,
) -> Vec<(String, Ipv4Addr)> {
    let mut answered_cities: HashSet<(Provider, String, String)> = HashSet::new();
    for relay in relays {
        if answered_ids.contains(&relay.id) {
            answered_cities.insert((
                relay.provider,
                relay.country_code.clone(),
                relay.city.clone(),
            ));
        }
    }

    type CityKey = (Provider, String, String);
    type CityCandidate = (bool, u32, String, Ipv4Addr);
    let mut best_by_city: HashMap<CityKey, CityCandidate> = HashMap::new();
    for relay in relays {
        let allowed = match relay.provider {
            Provider::Mullvad => allow_mv,
            Provider::Pia => allow_pia,
            Provider::Proton => allow_proton,
        };
        if !allowed || !filter.matches(relay.provider) {
            continue;
        }
        if first_wave_ids.contains(&relay.id) {
            continue;
        }
        let key = (
            relay.provider,
            relay.country_code.clone(),
            relay.city.clone(),
        );
        if answered_cities.contains(&key) {
            continue;
        }
        let candidate = (
            relay.is_standard_routing(),
            relay.weight,
            relay.id.clone(),
            relay.ipv4_addr,
        );
        best_by_city
            .entry(key)
            .and_modify(|cur| {
                if (candidate.0, candidate.1) > (cur.0, cur.1) {
                    *cur = candidate.clone();
                }
            })
            .or_insert(candidate);
    }
    best_by_city
        .into_values()
        .map(|(_, _, id, ip)| (id, ip))
        .collect()
}

/// Probes a batch of `(relay_id, ipv4)` targets with adaptive pacing, streaming incremental
/// `(relay_id, rtt_ms)` batches to `on_batch` as replies arrive.
///
/// Uses native unprivileged `SOCK_DGRAM` + `IPPROTO_ICMP` on Linux/macOS (zero subprocesses,
/// zero root privileges, adaptive rate-limit detection + retry) with automatic fallback to OS
/// `ping` subprocesses on Windows or restricted Linux environments.
pub async fn probe_relays_batch<F>(
    targets: Vec<(String, Ipv4Addr)>,
    timeout: Duration,
    mut on_batch: F,
) -> HashMap<String, u32>
where
    F: FnMut(Vec<(String, u32)>) + Send + 'static,
{
    if targets.is_empty() {
        return HashMap::new();
    }

    // Deduplicate by IPv4 so shared IPs are only probed once.
    let mut ip_to_ids: HashMap<Ipv4Addr, Vec<String>> = HashMap::new();
    let mut unique_ips: Vec<Ipv4Addr> = Vec::new();
    for (id, ip) in targets {
        let entry = ip_to_ids.entry(ip).or_insert_with(|| {
            unique_ips.push(ip);
            Vec::new()
        });
        entry.push(id);
    }

    #[cfg(unix)]
    {
        let ips_clone = unique_ips.clone();
        let ip_map_clone = ip_to_ids.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<(String, u32)>>();

        let blocking = tokio::task::spawn_blocking(move || {
            unix_dgram_icmp_batch(&ips_clone, &ip_map_clone, timeout, &tx)
        });

        let mut results: HashMap<String, u32> = HashMap::new();
        while let Some(batch) = rx.recv().await {
            for (id, ms) in &batch {
                results.insert(id.clone(), *ms);
            }
            if !batch.is_empty() {
                on_batch(batch);
            }
        }

        if matches!(blocking.await, Ok(Ok(()))) {
            return results;
        }
        // Socket creation failed (e.g. restricted ping_group_range) -> fall back to system `ping`
    }

    fallback_subprocess_batch(unique_ips, ip_to_ids, timeout, on_batch).await
}

/// Probes a small candidate pool for `rounds` iterations and returns the minimum RTT per relay.
/// Used right before auto-connecting to eliminate single-packet jitter spikes.
pub async fn probe_relays_min_rtt(
    targets: Vec<(String, Ipv4Addr)>,
    rounds: usize,
    timeout: Duration,
) -> HashMap<String, u32> {
    let mut best: HashMap<String, u32> = HashMap::new();
    let rounds = rounds.max(1);
    for round in 0..rounds {
        let wave = probe_relays_batch(targets.clone(), timeout, |_| {}).await;
        for (id, ms) in wave {
            best.entry(id)
                .and_modify(|cur| *cur = (*cur).min(ms))
                .or_insert(ms);
        }
        if round + 1 < rounds {
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }
    best
}

/// RFC 1071 16-bit one's-complement Internet checksum.
pub fn icmp_checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let (chunks, remainder) = data.as_chunks::<2>();
    for &[hi, lo] in chunks {
        sum += u16::from_be_bytes([hi, lo]) as u32;
    }
    if let Some(&last) = remainder.first() {
        sum += (last as u32) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// Builds a 16-byte ICMP Echo Request packet carrying a 4-byte wave magic token and sequence.
fn build_echo_request(seq: u16, magic: [u8; 4]) -> [u8; 16] {
    let mut pkt = [0u8; 16];
    pkt[0] = 8; // ICMP Echo Request
    pkt[1] = 0; // Code 0
    // bytes 2..4 = checksum
    // bytes 4..6 = identifier (kernel fills for Linux DGRAM ICMP)
    pkt[6..8].copy_from_slice(&seq.to_be_bytes());
    pkt[8..12].copy_from_slice(&magic);
    pkt[12..14].copy_from_slice(&seq.to_be_bytes());
    pkt[14] = b'R';
    pkt[15] = b'L';
    let cksum = icmp_checksum(&pkt);
    pkt[2..4].copy_from_slice(&cksum.to_be_bytes());
    pkt
}

/// Parses an ICMP Echo Reply from either Linux (no IPv4 header) or macOS (prepended IPv4 header),
/// verifying our wave `magic` token and returning the matching sequence number.
pub fn parse_echo_reply_seq(buf: &[u8], expected_magic: [u8; 4]) -> Option<u16> {
    if buf.len() < 16 {
        return None;
    }
    let icmp = if (buf[0] >> 4) == 4 {
        let ihl = ((buf[0] & 0x0F) as usize) * 4;
        if ihl < 20 || buf.len() < ihl + 16 {
            return None;
        }
        &buf[ihl..]
    } else {
        buf
    };

    if icmp.len() < 16 || icmp[0] != 0 || icmp[1] != 0 {
        return None;
    }
    if icmp[8..12] != expected_magic || icmp[14] != b'R' || icmp[15] != b'L' {
        return None;
    }
    let seq_hdr = u16::from_be_bytes([icmp[6], icmp[7]]);
    let seq_body = u16::from_be_bytes([icmp[12], icmp[13]]);
    if seq_hdr != seq_body {
        return None;
    }
    Some(seq_hdr)
}

#[cfg(unix)]
fn unix_dgram_icmp_batch(
    unique_ips: &[Ipv4Addr],
    ip_to_ids: &HashMap<Ipv4Addr, Vec<String>>,
    timeout: Duration,
    tx: &tokio::sync::mpsc::UnboundedSender<Vec<(String, u32)>>,
) -> Result<(), std::io::Error> {
    use std::mem;

    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, libc::IPPROTO_ICMP) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }

    struct FdGuard(libc::c_int);
    impl Drop for FdGuard {
        fn drop(&mut self) {
            unsafe {
                libc::close(self.0);
            }
        }
    }
    let _guard = FdGuard(fd);

    // Non-blocking socket + generous receive buffer
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL, 0);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        let rcvbuf: libc::c_int = 262_144;
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            std::ptr::from_ref(&rcvbuf).cast(),
            size_of::<libc::c_int>() as libc::socklen_t,
        );
    }

    let magic: [u8; 4] = rand::thread_rng().gen();
    let mut queue: VecDeque<(Ipv4Addr, u8)> = unique_ips.iter().map(|&ip| (ip, 0u8)).collect();
    let mut inflight: HashMap<u16, (Ipv4Addr, Instant, u8)> =
        HashMap::with_capacity(unique_ips.len().min(128));
    let mut answered: HashSet<Ipv4Addr> = HashSet::with_capacity(unique_ips.len());
    let mut pending_emit: Vec<(String, u32)> = Vec::new();
    let mut last_emit = Instant::now();
    let mut recv_buf = [0u8; 512];
    let mut next_seq: u16 = 1;

    // Adaptive inter-packet pacing: starts fast (~83 pps for direct links), automatically
    // backs off to ~21 pps and retries once if a router/VPN ICMP rate limiter drops bursts.
    let mut gap_ms: f64 = 12.0;
    let mut clean_streak: u32 = 0;
    let drop_detect = timeout.min(Duration::from_millis(680));
    let final_timeout = timeout.max(Duration::from_millis(850));

    let drain_replies = |inflight: &mut HashMap<u16, (Ipv4Addr, Instant, u8)>,
                         answered: &mut HashSet<Ipv4Addr>,
                         pending_emit: &mut Vec<(String, u32)>,
                         recv_buf: &mut [u8; 512],
                         gap_ms: &mut f64,
                         clean_streak: &mut u32| {
        loop {
            let mut src: libc::sockaddr_in = unsafe { mem::zeroed() };
            let mut src_len = size_of::<libc::sockaddr_in>() as libc::socklen_t;
            let n = unsafe {
                libc::recvfrom(
                    fd,
                    recv_buf.as_mut_ptr().cast(),
                    recv_buf.len(),
                    0,
                    std::ptr::from_mut(&mut src).cast(),
                    &mut src_len,
                )
            };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock {
                    break;
                }
                // Clearing transient ICMP errors (EHOSTUNREACH/ENETUNREACH/EINTR/etc.) from
                // sk_err must not abort draining valid Echo Replies still queued in the socket.
                if err.kind() == std::io::ErrorKind::Interrupted
                    || matches!(
                        err.raw_os_error(),
                        Some(
                            libc::EHOSTUNREACH
                                | libc::ENETUNREACH
                                | libc::ECONNREFUSED
                                | libc::EMSGSIZE
                                | libc::EACCES
                                | libc::EPERM
                        )
                    )
                {
                    continue;
                }
                break;
            }
            if n == 0 {
                break;
            }
            let n = n as usize;
            if let Some(seq) = parse_echo_reply_seq(&recv_buf[..n], magic) {
                let src_ip = Ipv4Addr::from(u32::from_be(src.sin_addr.s_addr));
                if let Some((expected_ip, sent_at, _att)) = inflight.get(&seq).copied() {
                    if expected_ip == src_ip {
                        inflight.remove(&seq);
                        if answered.insert(expected_ip) {
                            let ms =
                                (sent_at.elapsed().as_secs_f64() * 1000.0).round().max(1.0) as u32;
                            if let Some(ids) = ip_to_ids.get(&expected_ip) {
                                for id in ids {
                                    pending_emit.push((id.clone(), ms));
                                }
                            }
                        }
                        *clean_streak += 1;
                        if *clean_streak >= 18 && *gap_ms > 8.0 {
                            *gap_ms = (*gap_ms - 1.0).max(8.0);
                            *clean_streak = 0;
                        }
                    }
                }
            }
        }
    };

    let reap_expired = |inflight: &mut HashMap<u16, (Ipv4Addr, Instant, u8)>,
                        queue: &mut VecDeque<(Ipv4Addr, u8)>,
                        answered: &HashSet<Ipv4Addr>,
                        gap_ms: &mut f64,
                        clean_streak: &mut u32,
                        now: Instant| {
        let mut expired: Vec<u16> = Vec::new();
        for (&seq, &(_ip, sent_at, att)) in inflight.iter() {
            let limit = if att == 0 { drop_detect } else { final_timeout };
            if now.saturating_duration_since(sent_at) >= limit {
                expired.push(seq);
            }
        }
        if !expired.is_empty() {
            let mut requeued_any = false;
            for seq in expired {
                if let Some((ip, _sent_at, att)) = inflight.remove(&seq) {
                    if att == 0 && !answered.contains(&ip) {
                        queue.push_back((ip, 1));
                        requeued_any = true;
                    }
                }
            }
            if requeued_any {
                *gap_ms = (*gap_ms * 1.5 + 6.0).min(46.0);
                *clean_streak = 0;
            }
        }
    };

    while !queue.is_empty() || !inflight.is_empty() {
        // Stop immediately if the caller dropped the receiver (e.g. task aborted/superseded).
        if tx.is_closed() {
            return Ok(());
        }

        if let Some((ip, att)) = queue.pop_front() {
            if answered.contains(&ip) {
                continue;
            }

            let seq = next_seq;
            next_seq = if next_seq >= 60_000 { 1 } else { next_seq + 1 };
            let pkt = build_echo_request(seq, magic);

            let mut addr: libc::sockaddr_in = unsafe { mem::zeroed() };
            addr.sin_family = libc::AF_INET as libc::sa_family_t;
            addr.sin_port = 0;
            addr.sin_addr = libc::in_addr {
                s_addr: u32::from_ne_bytes(ip.octets()),
            };

            let sent_at = Instant::now();
            let rc = unsafe {
                libc::sendto(
                    fd,
                    pkt.as_ptr().cast(),
                    pkt.len(),
                    0,
                    std::ptr::from_ref(&addr).cast(),
                    size_of::<libc::sockaddr_in>() as libc::socklen_t,
                )
            };
            if rc >= 0 {
                inflight.insert(seq, (ip, sent_at, att));
            } else if att == 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.raw_os_error() == Some(libc::ENOBUFS)
                {
                    queue.push_back((ip, 1));
                    gap_ms = (gap_ms * 1.5 + 4.0).min(46.0);
                }
            }

            let clear_sock_err = || {
                let mut so_err: libc::c_int = 0;
                let mut len = size_of::<libc::c_int>() as libc::socklen_t;
                unsafe {
                    libc::getsockopt(
                        fd,
                        libc::SOL_SOCKET,
                        libc::SO_ERROR,
                        std::ptr::from_mut(&mut so_err).cast(),
                        &mut len,
                    );
                }
            };

            // Poll for replies during the inter-packet pacing window so RTT timestamps stay exact
            let wait_until = Instant::now() + Duration::from_secs_f64(gap_ms / 1000.0);
            loop {
                let rem = wait_until.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    break;
                }
                let poll_ms = (rem.as_millis() as libc::c_int).clamp(1, 25);
                let mut pfd = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let ready = unsafe { libc::poll(&mut pfd, 1, poll_ms) };
                if ready > 0 && (pfd.revents & (libc::POLLIN | libc::POLLERR)) != 0 {
                    if (pfd.revents & libc::POLLERR) != 0 {
                        clear_sock_err();
                    }
                    drain_replies(
                        &mut inflight,
                        &mut answered,
                        &mut pending_emit,
                        &mut recv_buf,
                        &mut gap_ms,
                        &mut clean_streak,
                    );
                }
            }

            reap_expired(
                &mut inflight,
                &mut queue,
                &answered,
                &mut gap_ms,
                &mut clean_streak,
                Instant::now(),
            );
        } else {
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pfd, 1, 25) };
            if ready > 0 && (pfd.revents & (libc::POLLIN | libc::POLLERR)) != 0 {
                if (pfd.revents & libc::POLLERR) != 0 {
                    let mut so_err: libc::c_int = 0;
                    let mut len = size_of::<libc::c_int>() as libc::socklen_t;
                    unsafe {
                        libc::getsockopt(
                            fd,
                            libc::SOL_SOCKET,
                            libc::SO_ERROR,
                            std::ptr::from_mut(&mut so_err).cast(),
                            &mut len,
                        );
                    }
                }
                drain_replies(
                    &mut inflight,
                    &mut answered,
                    &mut pending_emit,
                    &mut recv_buf,
                    &mut gap_ms,
                    &mut clean_streak,
                );
            }
            reap_expired(
                &mut inflight,
                &mut queue,
                &answered,
                &mut gap_ms,
                &mut clean_streak,
                Instant::now(),
            );
        }

        if !pending_emit.is_empty() && last_emit.elapsed() >= Duration::from_millis(85) {
            if tx.send(mem::take(&mut pending_emit)).is_err() {
                return Ok(());
            }
            last_emit = Instant::now();
        }
    }

    if !pending_emit.is_empty() {
        let _ = tx.send(pending_emit);
    }
    Ok(())
}

/// Cross-platform fallback using bounded concurrent OS `ping` commands (Windows + restricted Linux).
async fn fallback_subprocess_batch<F>(
    unique_ips: Vec<Ipv4Addr>,
    ip_to_ids: HashMap<Ipv4Addr, Vec<String>>,
    timeout: Duration,
    mut on_batch: F,
) -> HashMap<String, u32>
where
    F: FnMut(Vec<(String, u32)>) + Send + 'static,
{
    let sem = Arc::new(Semaphore::new(12));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(Ipv4Addr, u32)>();

    let mut join_set = tokio::task::JoinSet::new();
    for ip in unique_ips {
        let sem = Arc::clone(&sem);
        let tx = tx.clone();
        join_set.spawn(async move {
            if tx.is_closed() {
                return;
            }
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            if tx.is_closed() {
                return;
            }
            if let Some(ms) = subprocess_ping_once(ip, timeout).await {
                let _ = tx.send((ip, ms));
            }
        });
    }
    drop(tx);

    let mut results = HashMap::new();
    let mut batch: Vec<(String, u32)> = Vec::new();
    let mut last_flush = Instant::now();

    while let Some((ip, ms)) = rx.recv().await {
        if let Some(ids) = ip_to_ids.get(&ip) {
            for id in ids {
                results.insert(id.clone(), ms);
                batch.push((id.clone(), ms));
            }
        }
        if batch.len() >= 10 || last_flush.elapsed() >= Duration::from_millis(120) {
            on_batch(std::mem::take(&mut batch));
            last_flush = Instant::now();
        }
    }
    if !batch.is_empty() {
        on_batch(batch);
    }
    results
}

async fn subprocess_ping_once(ip: Ipv4Addr, timeout: Duration) -> Option<u32> {
    let ip_str = ip.to_string();
    let timeout_secs = timeout.as_secs().max(1).to_string();
    let timeout_ms = timeout.as_millis().clamp(200, 5000).to_string();

    let mut cmd = tokio::process::Command::new("ping");
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    {
        cmd.args(["-n", "1", "-w", &timeout_ms, &ip_str]);
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let _ = timeout_secs;
    }
    #[cfg(target_os = "macos")]
    {
        cmd.args(["-n", "-c", "1", "-t", &timeout_secs, &ip_str]);
        let _ = timeout_ms;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        cmd.args(["-n", "-c", "1", "-W", &timeout_secs, &ip_str]);
        let _ = timeout_ms;
    }

    let out = tokio::time::timeout(timeout + Duration::from_millis(400), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_ping_output_ms(&stdout)
}

/// Extracts RTT in milliseconds from standard Linux, macOS, and Windows (including localized)
/// `ping` output lines (e.g. `time=18.4 ms`, `time<1ms`, `Zeit=23ms`).
pub fn parse_ping_output_ms(output: &str) -> Option<u32> {
    for line in output.lines() {
        let lower = line.to_ascii_lowercase();
        for needle in ["time=", "time<", "zeit=", "zeit<", "temps=", "temps<"] {
            if let Some(pos) = lower.find(needle) {
                let after = &lower[pos + needle.len()..];
                let num: String = after
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                if let Ok(val) = num.parse::<f64>() {
                    return Some(val.round().max(1.0) as u32);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cross_platform_ping_outputs() {
        assert_eq!(
            parse_ping_output_ms("64 bytes from 1.1.1.1: icmp_seq=1 ttl=57 time=14.6 ms"),
            Some(15)
        );
        assert_eq!(
            parse_ping_output_ms("Reply from 1.1.1.1: bytes=32 time<1ms TTL=57"),
            Some(1)
        );
        assert_eq!(
            parse_ping_output_ms("Antwort von 1.1.1.1: Bytes=32 Zeit=23ms TTL=57"),
            Some(23)
        );
        assert_eq!(parse_ping_output_ms("Request timed out."), None);
    }

    #[test]
    fn echo_reply_parses_linux_and_macos_frames() {
        let magic = [0xDE, 0xAD, 0xBE, 0xEF];
        let mut req = build_echo_request(42, magic);
        // Checksum over request verifies to 0
        assert_eq!(icmp_checksum(&req), 0);

        // Turn into Linux reply (type = 0)
        req[0] = 0;
        assert_eq!(parse_echo_reply_seq(&req, magic), Some(42));
        assert_eq!(parse_echo_reply_seq(&req, [1, 2, 3, 4]), None);

        // Wrap in a 20-byte IPv4 header (macOS DGRAM ICMP format)
        let mut mac_frame = vec![0u8; 20];
        mac_frame[0] = 0x45; // IPv4, IHL = 5 (20 bytes)
        mac_frame.extend_from_slice(&req);
        assert_eq!(parse_echo_reply_seq(&mac_frame, magic), Some(42));
    }
}
