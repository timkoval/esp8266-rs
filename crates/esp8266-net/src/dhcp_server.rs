use alloc::vec;
use alloc::vec::Vec;

use smoltcp::wire::{DhcpMessageType, DhcpPacket, DhcpRepr, EthernetAddress, Ipv4Address};

pub const SERVER_IP: Ipv4Address = Ipv4Address::new(192, 168, 4, 1);
pub const SERVER_MASK: Ipv4Address = Ipv4Address::new(255, 255, 255, 0);
pub const DEFAULT_LEASE_SECONDS: u32 = 3600;

/// Build a DHCPOFFER/DHCPACK reply for a DISCOVER/REQUEST packet.
pub fn handle(payload: &[u8], server_ip: Ipv4Address, mask: Ipv4Address) -> Option<Vec<u8>> {
    let packet = DhcpPacket::new_checked(payload).ok()?;
    let repr = DhcpRepr::parse(&packet).ok()?;

    let reply_type = match repr.message_type {
        DhcpMessageType::Discover => DhcpMessageType::Offer,
        DhcpMessageType::Request => DhcpMessageType::Ack,
        _ => return None,
    };

    let server_ip = if server_ip == Ipv4Address::new(0, 0, 0, 0) {
        SERVER_IP
    } else {
        server_ip
    };
    let your_ip = match repr.requested_ip {
        Some(ip) if leaseable(ip, server_ip, mask) => ip,
        _ => lease_ip(server_ip, mask, repr.client_hardware_address),
    };

    let reply = DhcpRepr {
        message_type: reply_type,
        transaction_id: repr.transaction_id,
        secs: 0,
        client_hardware_address: repr.client_hardware_address,
        client_ip: repr.client_ip,
        your_ip,
        server_ip,
        router: Some(server_ip),
        subnet_mask: Some(mask),
        relay_agent_ip: repr.relay_agent_ip,
        broadcast: repr.client_ip == Ipv4Address::new(0, 0, 0, 0) || repr.broadcast,
        requested_ip: None,
        client_identifier: None,
        server_identifier: Some(server_ip),
        parameter_request_list: None,
        dns_servers: None,
        max_size: None,
        lease_duration: Some(DEFAULT_LEASE_SECONDS),
        renew_duration: None,
        rebind_duration: None,
        additional_options: &[],
    };

    let mut buf = vec![0u8; reply.buffer_len()];
    let mut out = DhcpPacket::new_unchecked(&mut buf[..]);
    reply.emit(&mut out).ok()?;
    Some(buf)
}

fn lease_ip(server_ip: Ipv4Address, mask: Ipv4Address, mac: EthernetAddress) -> Ipv4Address {
    let octets = server_ip.octets();
    let mac = mac.as_bytes();
    let host = 10 + (mac[5] as u16 % 190) as u8;
    let candidate = Ipv4Address::new(octets[0], octets[1], octets[2], host);
    if leaseable(candidate, server_ip, mask) {
        candidate
    } else {
        Ipv4Address::new(octets[0], octets[1], octets[2], 20)
    }
}

fn leaseable(ip: Ipv4Address, server_ip: Ipv4Address, mask: Ipv4Address) -> bool {
    let ip = u32::from_be_bytes(ip.octets());
    let server = u32::from_be_bytes(server_ip.octets());
    let mask = u32::from_be_bytes(mask.octets());
    let network = server & mask;
    let broadcast = network | !mask;
    (ip & mask) == network && ip != network && ip != broadcast && ip != server
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(message_type: DhcpMessageType, mac: [u8; 6]) -> Vec<u8> {
        let repr = DhcpRepr {
            message_type,
            transaction_id: 0x1234_5678,
            secs: 0,
            client_hardware_address: EthernetAddress(mac),
            client_ip: Ipv4Address::new(0, 0, 0, 0),
            your_ip: Ipv4Address::new(0, 0, 0, 0),
            server_ip: Ipv4Address::new(0, 0, 0, 0),
            router: None,
            subnet_mask: None,
            relay_agent_ip: Ipv4Address::new(0, 0, 0, 0),
            broadcast: true,
            requested_ip: None,
            client_identifier: None,
            server_identifier: None,
            parameter_request_list: None,
            dns_servers: None,
            max_size: None,
            lease_duration: None,
            renew_duration: None,
            rebind_duration: None,
            additional_options: &[],
        };
        let mut buf = vec![0u8; repr.buffer_len()];
        let mut pkt = DhcpPacket::new_unchecked(&mut buf[..]);
        repr.emit(&mut pkt).unwrap();
        buf
    }

    #[test]
    fn discover_gets_offer_in_subnet() {
        let mac = [0x02, 0, 0, 0, 0, 0x42];
        let reply = handle(
            &request(DhcpMessageType::Discover, mac),
            SERVER_IP,
            SERVER_MASK,
        )
        .expect("offer");
        let pkt = DhcpPacket::new_checked(&reply[..]).unwrap();
        let repr = DhcpRepr::parse(&pkt).unwrap();
        assert_eq!(repr.message_type, DhcpMessageType::Offer);
        assert_eq!(repr.transaction_id, 0x1234_5678);
        assert_eq!(repr.server_ip, SERVER_IP);
        assert_eq!(repr.router, Some(SERVER_IP));
        assert_eq!(repr.subnet_mask, Some(SERVER_MASK));
        let octets = repr.your_ip.octets();
        assert_eq!(&octets[..3], &[192, 168, 4]);
        assert!(octets[3] >= 10);
        assert!(repr.broadcast);
    }

    #[test]
    fn request_gets_ack() {
        let mac = [0x02, 0, 0, 0, 0, 0x42];
        let reply = handle(
            &request(DhcpMessageType::Request, mac),
            SERVER_IP,
            SERVER_MASK,
        )
        .expect("ack");
        let pkt = DhcpPacket::new_checked(&reply[..]).unwrap();
        let repr = DhcpRepr::parse(&pkt).unwrap();
        assert_eq!(repr.message_type, DhcpMessageType::Ack);
        assert_eq!(&repr.your_ip.octets()[..3], &[192, 168, 4]);
    }

    #[test]
    fn ignores_other_messages() {
        assert!(handle(
            &request(DhcpMessageType::Offer, [0; 6]),
            SERVER_IP,
            SERVER_MASK
        )
        .is_none());
        assert!(handle(&[0u8; 8], SERVER_IP, SERVER_MASK).is_none());
    }
}
