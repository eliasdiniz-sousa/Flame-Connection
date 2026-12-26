use std::net::Ipv4Addr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ipv4PacketInfo {
    pub src: Ipv4Addr,
    pub dst: Ipv4Addr,
    pub protocol: u8,
    pub total_len: usize,
}

/// Parses the IPv4 header of a raw Layer-3 packet.
/// Returns `None` if the buffer is too short, not IPv4, or has an invalid IHL/length.
#[inline]
pub fn parse_ipv4(buf: &[u8]) -> Option<Ipv4PacketInfo> {
    if buf.len() < 20 {
        return None;
    }
    if (buf[0] >> 4) != 4 {
        return None;
    }
    let ihl = ((buf[0] & 0x0f) as usize) * 4;
    if ihl < 20 || buf.len() < ihl {
        return None;
    }
    let total_len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
    if total_len < ihl {
        return None;
    }
    Some(Ipv4PacketInfo {
        src: Ipv4Addr::new(buf[12], buf[13], buf[14], buf[15]),
        dst: Ipv4Addr::new(buf[16], buf[17], buf[18], buf[19]),
        protocol: buf[9],
        total_len,
    })
}

#[inline]
pub fn prefix_mask(prefix_len: u8) -> u32 {
    if prefix_len == 0 {
        0
    } else if prefix_len >= 32 {
        u32::MAX
    } else {
        u32::MAX << (32 - prefix_len)
    }
}

#[inline]
pub fn is_in_subnet(ip: Ipv4Addr, network: Ipv4Addr, prefix_len: u8) -> bool {
    let mask = prefix_mask(prefix_len);
    (u32::from(ip) & mask) == (u32::from(network) & mask)
}

#[inline]
pub fn subnet_broadcast(network: Ipv4Addr, prefix_len: u8) -> Ipv4Addr {
    let mask = prefix_mask(prefix_len);
    Ipv4Addr::from((u32::from(network) & mask) | !mask)
}

#[inline]
pub fn is_subnet_broadcast(ip: Ipv4Addr, network: Ipv4Addr, prefix_len: u8) -> bool {
    ip == subnet_broadcast(network, prefix_len) || ip == Ipv4Addr::BROADCAST
}

#[cfg(test)]
pub fn make_test_ipv4(src: Ipv4Addr, dst: Ipv4Addr, protocol: u8, payload: &[u8]) -> Vec<u8> {
    let total_len = 20 + payload.len();
    let mut pkt = vec![0u8; total_len];
    pkt[0] = 0x45;
    let len_bytes = (total_len as u16).to_be_bytes();
    pkt[2] = len_bytes[0];
    pkt[3] = len_bytes[1];
    pkt[8] = 64;
    pkt[9] = protocol;
    pkt[12..16].copy_from_slice(&src.octets());
    pkt[16..20].copy_from_slice(&dst.octets());
    pkt[20..].copy_from_slice(payload);
    pkt
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_ipv4() {
        let src = Ipv4Addr::new(10, 77, 0, 2);
        let dst = Ipv4Addr::new(10, 77, 0, 1);
        let pkt = make_test_ipv4(src, dst, 6, b"flame");
        let info = parse_ipv4(&pkt).expect("valid ipv4");
        assert_eq!(info.src, src);
        assert_eq!(info.dst, dst);
        assert_eq!(info.protocol, 6);
        assert_eq!(info.total_len, 25);
    }

    #[test]
    fn rejects_invalid_packets() {
        assert!(parse_ipv4(&[0x45; 8]).is_none());
        let mut ipv6 = vec![0u8; 40];
        ipv6[0] = 0x60;
        assert!(parse_ipv4(&ipv6).is_none());
    }

    #[test]
    fn subnet_and_broadcast_work() {
        let net = Ipv4Addr::new(10, 77, 0, 0);
        assert!(is_in_subnet(Ipv4Addr::new(10, 77, 0, 1), net, 24));
        assert!(!is_in_subnet(Ipv4Addr::new(10, 77, 1, 1), net, 24));
        assert_eq!(subnet_broadcast(net, 24), Ipv4Addr::new(10, 77, 0, 255));
        assert!(is_subnet_broadcast(Ipv4Addr::new(10, 77, 0, 255), net, 24));
        assert!(is_subnet_broadcast(Ipv4Addr::BROADCAST, net, 24));
    }
}
