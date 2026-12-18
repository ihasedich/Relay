//! Pure-Rust Linux Kernel WireGuard Generic Netlink driver.
//!
//! Configures and queries Linux kernel WireGuard interfaces directly via `AF_NETLINK`
//! (`NETLINK_GENERIC`, family `"wireguard"`), requiring zero external `wg` binary.

use anyhow::{anyhow, Context, Result};
use std::io;
use std::mem;
use std::net::{IpAddr, SocketAddr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

const NETLINK_GENERIC: i32 = 16;
const GENL_ID_CTRL: u16 = 0x10;
const CTRL_CMD_GETFAMILY: u8 = 3;
const CTRL_ATTR_FAMILY_ID: u16 = 1;
const CTRL_ATTR_FAMILY_NAME: u16 = 2;

const NLM_F_REQUEST: u16 = 0x01;
const NLM_F_ACK: u16 = 0x04;
const NLM_F_ROOT: u16 = 0x100;
const NLM_F_MATCH: u16 = 0x200;
const NLM_F_DUMP: u16 = NLM_F_ROOT | NLM_F_MATCH;

const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const NLA_F_NESTED: u16 = 1 << 15;

// From /usr/include/linux/wireguard.h
const WG_GENL_NAME: &str = "wireguard";
const WG_GENL_VERSION: u8 = 1;

const WG_CMD_GET_DEVICE: u8 = 0;
const WG_CMD_SET_DEVICE: u8 = 1;

const WGDEVICE_F_REPLACE_PEERS: u32 = 1;
const WGPEER_F_REPLACE_ALLOWEDIPS: u32 = 2;

const WGDEVICE_A_IFNAME: u16 = 2;
const WGDEVICE_A_PRIVATE_KEY: u16 = 3;
const WGDEVICE_A_FLAGS: u16 = 5;
const WGDEVICE_A_FWMARK: u16 = 7;
const WGDEVICE_A_PEERS: u16 = 8;

const WGPEER_A_PUBLIC_KEY: u16 = 1;
const WGPEER_A_FLAGS: u16 = 3;
const WGPEER_A_ENDPOINT: u16 = 4;
const WGPEER_A_PERSISTENT_KEEPALIVE_INTERVAL: u16 = 5;
const WGPEER_A_LAST_HANDSHAKE_TIME: u16 = 6;
const WGPEER_A_RX_BYTES: u16 = 7;
const WGPEER_A_TX_BYTES: u16 = 8;
const WGPEER_A_ALLOWEDIPS: u16 = 9;

const WGALLOWEDIP_A_FAMILY: u16 = 1;
const WGALLOWEDIP_A_IPADDR: u16 = 2;
const WGALLOWEDIP_A_CIDR_MASK: u16 = 3;

#[derive(Debug, Clone, Default)]
pub struct WgPeerStats {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub last_handshake_epoch_secs: u64,
}

#[derive(Debug, Clone)]
pub struct WgDeviceParams {
    pub ifname: String,
    pub private_key: [u8; 32],
    pub fwmark: u32,
    pub peer_public_key: [u8; 32],
    pub endpoint: SocketAddr,
    pub persistent_keepalive: u16,
    pub allow_ipv6: bool,
}

fn align4(len: usize) -> usize {
    (len + 3) & !3
}

struct NlBuf {
    data: Vec<u8>,
}

impl NlBuf {
    fn new() -> Self {
        Self {
            data: Vec::with_capacity(512),
        }
    }

    fn push_nlmsg_and_genl(&mut self, msg_type: u16, flags: u16, seq: u32, cmd: u8, version: u8) {
        // nlmsghdr (16 bytes)
        self.data.extend_from_slice(&0u32.to_ne_bytes()); // nlmsg_len (patched on finish)
        self.data.extend_from_slice(&msg_type.to_ne_bytes());
        self.data.extend_from_slice(&flags.to_ne_bytes());
        self.data.extend_from_slice(&seq.to_ne_bytes());
        self.data.extend_from_slice(&0u32.to_ne_bytes()); // nlmsg_pid
        // genlmsghdr (4 bytes)
        self.data.push(cmd);
        self.data.push(version);
        self.data.extend_from_slice(&0u16.to_ne_bytes()); // reserved
    }

    fn finish_nlmsg(&mut self) {
        let len = self.data.len() as u32;
        self.data[0..4].copy_from_slice(&len.to_ne_bytes());
    }

    fn push_nla(&mut self, attr_type: u16, payload: &[u8]) {
        let nla_len = (4 + payload.len()) as u16;
        self.data.extend_from_slice(&nla_len.to_ne_bytes());
        self.data.extend_from_slice(&attr_type.to_ne_bytes());
        self.data.extend_from_slice(payload);
        let pad = align4(self.data.len()) - self.data.len();
        self.data.resize(self.data.len() + pad, 0);
    }

    fn push_nla_str(&mut self, attr_type: u16, s: &str) {
        let mut bytes = s.as_bytes().to_vec();
        bytes.push(0);
        self.push_nla(attr_type, &bytes);
    }

    fn push_nla_u8(&mut self, attr_type: u16, v: u8) {
        self.push_nla(attr_type, &[v]);
    }

    fn push_nla_u16(&mut self, attr_type: u16, v: u16) {
        self.push_nla(attr_type, &v.to_ne_bytes());
    }

    fn push_nla_u32(&mut self, attr_type: u16, v: u32) {
        self.push_nla(attr_type, &v.to_ne_bytes());
    }

    fn begin_nested(&mut self, attr_type: u16) -> usize {
        let start = self.data.len();
        self.data.extend_from_slice(&0u16.to_ne_bytes()); // nla_len placeholder
        self.data
            .extend_from_slice(&(attr_type | NLA_F_NESTED).to_ne_bytes());
        start
    }

    fn end_nested(&mut self, start: usize) {
        let len = (self.data.len() - start) as u16;
        self.data[start..start + 2].copy_from_slice(&len.to_ne_bytes());
        let pad = align4(self.data.len()) - self.data.len();
        self.data.resize(self.data.len() + pad, 0);
    }
}

fn open_netlink_socket() -> Result<OwnedFd> {
    let fd = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_CLOEXEC,
            NETLINK_GENERIC,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error()).context("Failed to open NETLINK_GENERIC socket");
    }
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };

    let mut addr: libc::sockaddr_nl = unsafe { mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as u16;
    addr.nl_pid = 0;
    addr.nl_groups = 0;

    let rc = unsafe {
        libc::bind(
            owned.as_raw_fd(),
            std::ptr::from_ref(&addr).cast::<libc::sockaddr>(),
            size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if rc < 0 {
        return Err(io::Error::last_os_error()).context("Failed to bind NETLINK_GENERIC socket");
    }

    // Prevent hanging forever on recv
    let tv = libc::timeval {
        tv_sec: 5,
        tv_usec: 0,
    };
    unsafe {
        libc::setsockopt(
            owned.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            std::ptr::from_ref(&tv).cast::<libc::c_void>(),
            size_of::<libc::timeval>() as libc::socklen_t,
        );
    }

    Ok(owned)
}

fn send_netlink(fd: &OwnedFd, data: &[u8]) -> Result<()> {
    let mut dst: libc::sockaddr_nl = unsafe { mem::zeroed() };
    dst.nl_family = libc::AF_NETLINK as u16;

    loop {
        let sent = unsafe {
            libc::sendto(
                fd.as_raw_fd(),
                data.as_ptr() as *const libc::c_void,
                data.len(),
                0,
                std::ptr::from_ref(&dst).cast::<libc::sockaddr>(),
                size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            )
        };
        if sent >= 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err).context("Netlink sendto failed");
    }
}

fn recv_netlink(fd: &OwnedFd, buf: &mut [u8]) -> Result<usize> {
    loop {
        let n = unsafe {
            libc::recv(
                fd.as_raw_fd(),
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len(),
                0,
            )
        };
        if n >= 0 {
            return Ok(n as usize);
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err).context("Netlink recv failed");
    }
}

struct NlaIter<'a> {
    buf: &'a [u8],
}

impl<'a> NlaIter<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf }
    }
}

impl<'a> Iterator for NlaIter<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        if self.buf.len() < 4 {
            return None;
        }
        let nla_len = u16::from_ne_bytes([self.buf[0], self.buf[1]]) as usize;
        let nla_type = u16::from_ne_bytes([self.buf[2], self.buf[3]]);
        if nla_len < 4 || nla_len > self.buf.len() {
            return None;
        }
        let payload = &self.buf[4..nla_len];
        let step = align4(nla_len).min(self.buf.len());
        self.buf = &self.buf[step..];
        Some((nla_type & 0x3FFF, payload))
    }
}

fn resolve_wireguard_family_id(fd: &OwnedFd) -> Result<u16> {
    let mut msg = NlBuf::new();
    msg.push_nlmsg_and_genl(GENL_ID_CTRL, NLM_F_REQUEST, 1, CTRL_CMD_GETFAMILY, 1);
    msg.push_nla_str(CTRL_ATTR_FAMILY_NAME, WG_GENL_NAME);
    msg.finish_nlmsg();

    send_netlink(fd, &msg.data)?;

    let mut recv_buf = vec![0u8; 8192];
    let n = recv_netlink(fd, &mut recv_buf)?;
    if n < 20 {
        return Err(anyhow!("Truncated GENL_ID_CTRL response"));
    }

    let msg_type = u16::from_ne_bytes([recv_buf[4], recv_buf[5]]);
    if msg_type == NLMSG_ERROR {
        let err_code = i32::from_ne_bytes([recv_buf[16], recv_buf[17], recv_buf[18], recv_buf[19]]);
        if err_code != 0 {
            return Err(anyhow!(
                "Kernel WireGuard netlink family unavailable (is wireguard module loaded?): {}",
                io::Error::from_raw_os_error(-err_code)
            ));
        }
    }

    let msg_len = u32::from_ne_bytes([recv_buf[0], recv_buf[1], recv_buf[2], recv_buf[3]]) as usize;
    let end = msg_len.min(n);
    if end < 20 {
        return Err(anyhow!("Invalid GENL response length"));
    }

    for (attr_type, payload) in NlaIter::new(&recv_buf[20..end]) {
        if attr_type == CTRL_ATTR_FAMILY_ID && payload.len() >= 2 {
            return Ok(u16::from_ne_bytes([payload[0], payload[1]]));
        }
    }

    Err(anyhow!(
        "Could not resolve 'wireguard' Generic Netlink family ID"
    ))
}

fn encode_endpoint_sockaddr(endpoint: SocketAddr) -> Vec<u8> {
    match endpoint {
        SocketAddr::V4(v4) => {
            let mut sa: libc::sockaddr_in = unsafe { mem::zeroed() };
            sa.sin_family = libc::AF_INET as u16;
            sa.sin_port = v4.port().to_be();
            sa.sin_addr = libc::in_addr {
                s_addr: u32::from_ne_bytes(v4.ip().octets()),
            };
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    std::ptr::from_ref(&sa).cast::<u8>(),
                    size_of::<libc::sockaddr_in>(),
                )
            };
            bytes.to_vec()
        }
        SocketAddr::V6(v6) => {
            let mut sa: libc::sockaddr_in6 = unsafe { mem::zeroed() };
            sa.sin6_family = libc::AF_INET6 as u16;
            sa.sin6_port = v6.port().to_be();
            sa.sin6_addr = libc::in6_addr {
                s6_addr: v6.ip().octets(),
            };
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    std::ptr::from_ref(&sa).cast::<u8>(),
                    size_of::<libc::sockaddr_in6>(),
                )
            };
            bytes.to_vec()
        }
    }
}

/// Applies WireGuard device & peer configuration to an existing Linux `wireguard` interface.
pub fn configure_wireguard(params: &WgDeviceParams) -> Result<()> {
    let fd = open_netlink_socket()?;
    let family_id = resolve_wireguard_family_id(&fd)?;

    let mut msg = NlBuf::new();
    msg.push_nlmsg_and_genl(
        family_id,
        NLM_F_REQUEST | NLM_F_ACK,
        2,
        WG_CMD_SET_DEVICE,
        WG_GENL_VERSION,
    );
    msg.push_nla_str(WGDEVICE_A_IFNAME, &params.ifname);
    msg.push_nla(WGDEVICE_A_PRIVATE_KEY, &params.private_key);
    msg.push_nla_u32(WGDEVICE_A_FLAGS, WGDEVICE_F_REPLACE_PEERS);
    msg.push_nla_u32(WGDEVICE_A_FWMARK, params.fwmark);

    let peers_nest = msg.begin_nested(WGDEVICE_A_PEERS);
    {
        let peer0 = msg.begin_nested(0);
        msg.push_nla(WGPEER_A_PUBLIC_KEY, &params.peer_public_key);
        msg.push_nla_u32(WGPEER_A_FLAGS, WGPEER_F_REPLACE_ALLOWEDIPS);
        let sa_bytes = encode_endpoint_sockaddr(params.endpoint);
        msg.push_nla(WGPEER_A_ENDPOINT, &sa_bytes);
        if params.persistent_keepalive > 0 {
            msg.push_nla_u16(
                WGPEER_A_PERSISTENT_KEEPALIVE_INTERVAL,
                params.persistent_keepalive,
            );
        }

        let allowed_nest = msg.begin_nested(WGPEER_A_ALLOWEDIPS);
        {
            // 0.0.0.0/0
            let a0 = msg.begin_nested(0);
            msg.push_nla_u16(WGALLOWEDIP_A_FAMILY, libc::AF_INET as u16);
            msg.push_nla(WGALLOWEDIP_A_IPADDR, &[0u8; 4]);
            msg.push_nla_u8(WGALLOWEDIP_A_CIDR_MASK, 0);
            msg.end_nested(a0);

            // Optional ::/0
            if params.allow_ipv6 || matches!(params.endpoint.ip(), IpAddr::V6(_)) {
                let a1 = msg.begin_nested(1);
                msg.push_nla_u16(WGALLOWEDIP_A_FAMILY, libc::AF_INET6 as u16);
                msg.push_nla(WGALLOWEDIP_A_IPADDR, &[0u8; 16]);
                msg.push_nla_u8(WGALLOWEDIP_A_CIDR_MASK, 0);
                msg.end_nested(a1);
            }
        }
        msg.end_nested(allowed_nest);
        msg.end_nested(peer0);
    }
    msg.end_nested(peers_nest);
    msg.finish_nlmsg();

    send_netlink(&fd, &msg.data)?;

    let mut recv_buf = vec![0u8; 4096];
    let n = recv_netlink(&fd, &mut recv_buf)?;
    if n < 20 {
        return Err(anyhow!("Truncated WireGuard SET_DEVICE ACK"));
    }

    let msg_type = u16::from_ne_bytes([recv_buf[4], recv_buf[5]]);
    if msg_type == NLMSG_ERROR {
        let err_code = i32::from_ne_bytes([recv_buf[16], recv_buf[17], recv_buf[18], recv_buf[19]]);
        if err_code != 0 {
            return Err(anyhow!(
                "Kernel rejected WireGuard configuration for '{}': {}",
                params.ifname,
                io::Error::from_raw_os_error(-err_code)
            ));
        }
        return Ok(());
    }

    Err(anyhow!(
        "Unexpected Netlink response type {msg_type} for WG_CMD_SET_DEVICE"
    ))
}

/// Queries live RX/TX byte counters and last handshake timestamp from kernel WireGuard.
pub fn get_device_stats(ifname: &str) -> Result<WgPeerStats> {
    let fd = open_netlink_socket()?;
    let family_id = resolve_wireguard_family_id(&fd)?;

    let mut msg = NlBuf::new();
    msg.push_nlmsg_and_genl(
        family_id,
        NLM_F_REQUEST | NLM_F_DUMP,
        3,
        WG_CMD_GET_DEVICE,
        WG_GENL_VERSION,
    );
    msg.push_nla_str(WGDEVICE_A_IFNAME, ifname);
    msg.finish_nlmsg();

    send_netlink(&fd, &msg.data)?;

    let mut stats = WgPeerStats::default();
    let mut recv_buf = vec![0u8; 16384];

    loop {
        let n = recv_netlink(&fd, &mut recv_buf)?;
        if n == 0 {
            break;
        }
        let mut offset = 0usize;
        let mut saw_done = false;

        while offset + 16 <= n {
            let nlmsg_len = u32::from_ne_bytes([
                recv_buf[offset],
                recv_buf[offset + 1],
                recv_buf[offset + 2],
                recv_buf[offset + 3],
            ]) as usize;
            let nlmsg_type = u16::from_ne_bytes([recv_buf[offset + 4], recv_buf[offset + 5]]);

            if nlmsg_len < 16 || offset + nlmsg_len > n {
                break;
            }

            if nlmsg_type == NLMSG_DONE {
                saw_done = true;
                break;
            }
            if nlmsg_type == NLMSG_ERROR {
                if offset + 20 <= n {
                    let err_code = i32::from_ne_bytes([
                        recv_buf[offset + 16],
                        recv_buf[offset + 17],
                        recv_buf[offset + 18],
                        recv_buf[offset + 19],
                    ]);
                    if err_code != 0 {
                        return Err(anyhow!(
                            "WG_CMD_GET_DEVICE failed for '{ifname}': {}",
                            io::Error::from_raw_os_error(-err_code)
                        ));
                    }
                }
                saw_done = true;
                break;
            }

            if nlmsg_len > 20 {
                let attrs = &recv_buf[offset + 20..offset + nlmsg_len];
                for (attr_type, payload) in NlaIter::new(attrs) {
                    if attr_type == WGDEVICE_A_PEERS {
                        for (_, peer_payload) in NlaIter::new(payload) {
                            for (p_attr, p_val) in NlaIter::new(peer_payload) {
                                match p_attr {
                                    WGPEER_A_RX_BYTES => {
                                        if let Some(&bytes) = p_val.first_chunk::<8>() {
                                            stats.rx_bytes = stats
                                                .rx_bytes
                                                .saturating_add(u64::from_ne_bytes(bytes));
                                        }
                                    }
                                    WGPEER_A_TX_BYTES => {
                                        if let Some(&bytes) = p_val.first_chunk::<8>() {
                                            stats.tx_bytes = stats
                                                .tx_bytes
                                                .saturating_add(u64::from_ne_bytes(bytes));
                                        }
                                    }
                                    WGPEER_A_LAST_HANDSHAKE_TIME => {
                                        if let Some(&bytes) = p_val.first_chunk::<8>() {
                                            let tv_sec = i64::from_ne_bytes(bytes);
                                            if tv_sec > 0 {
                                                stats.last_handshake_epoch_secs = stats
                                                    .last_handshake_epoch_secs
                                                    .max(tv_sec as u64);
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }

            offset += align4(nlmsg_len);
        }

        if saw_done {
            break;
        }
    }

    Ok(stats)
}
