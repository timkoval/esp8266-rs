use alloc::vec;
use alloc::vec::Vec;

use smoltcp::iface::{Config as IfaceConfig, Interface, PollResult, SocketHandle, SocketSet};
use smoltcp::socket::dhcpv4::{Event as DhcpEvent, Socket as DhcpSocket};
use smoltcp::socket::tcp::{self, Socket as TcpSocket, SocketBuffer};
use smoltcp::socket::udp::{self, PacketBuffer, PacketMetadata};
use smoltcp::time::Instant;
use smoltcp::wire::{
    EthernetAddress, HardwareAddress, IpAddress, IpCidr, IpEndpoint, Ipv4Address, Ipv4Cidr,
};

use crate::device::{FrameIo, IoDevice};
use crate::dhcp_server;

pub const AP_IP: Ipv4Address = Ipv4Address::new(192, 168, 4, 1);
pub const AP_PREFIX_LEN: u8 = 24;
pub const AP_MASK: Ipv4Address = Ipv4Address::new(255, 255, 255, 0);
pub const HTTP_PORT: u16 = 80;
#[cfg(target_arch = "xtensa")]
fn mark(msg: &'static [u8]) {
    if !crate::debug_logging() {
        return;
    }
    extern "C" {
        fn ets_printf(fmt: *const u8, ...) -> i32;
    }
    unsafe {
        let _ = ets_printf(msg.as_ptr());
    }
}

#[cfg(not(target_arch = "xtensa"))]
fn mark(_msg: &'static [u8]) {}

#[cfg(target_arch = "xtensa")]
fn mark_pair(tag: &'static [u8], a: u32, b: u32) {
    if !crate::debug_logging() {
        return;
    }
    extern "C" {
        fn ets_printf(fmt: *const u8, ...) -> i32;
    }
    unsafe {
        let _ = ets_printf(b"relay: %s %u %u\n\0".as_ptr(), tag.as_ptr(), a, b);
    }
}

#[cfg(not(target_arch = "xtensa"))]
fn mark_pair(_tag: &'static [u8], _a: u32, _b: u32) {}

const DHCP_SERVER_PORT: u16 = 67;
const DHCP_CLIENT_PORT: u16 = 68;

const TCP_RX_SIZE: usize = 1536;
const TCP_TX_SIZE: usize = 1024;
const UDP_RX_PACKETS: usize = 4;
const UDP_TX_PACKETS: usize = 2;
const UDP_RX_BYTES: usize = 1024;
const UDP_TX_BYTES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterfaceMode {
    SoftAp,
    Station,
    ApSta,
}

pub struct NetStack<I: FrameIo> {
    device: IoDevice<I>,
    iface: Interface,
    sockets: SocketSet<'static>,
    tcp: SocketHandle,
    dhcp_client: Option<SocketHandle>,
    dhcp_server: Option<SocketHandle>,
    ap_enabled: bool,
    station_cidr: Option<Ipv4Cidr>,
    station_router: Option<Ipv4Address>,
}

impl<I: FrameIo> NetStack<I> {
    fn new_dhcp_client() -> DhcpSocket<'static> {
        let mut socket = DhcpSocket::new();
        let mut retry = smoltcp::socket::dhcpv4::RetryConfig::default();
        retry.discover_timeout = smoltcp::time::Duration::from_millis(500);
        retry.initial_request_timeout = smoltcp::time::Duration::from_millis(500);
        socket.set_retry_config(retry);
        socket
    }

    pub fn new(device: I, mac: [u8; 6], seed: u64, mode: InterfaceMode, now: Instant) -> Self {
        mark(b"M1\n\0");
        let mut device = IoDevice::new(device);
        mark(b"M2\n\0");
        let mut config = IfaceConfig::new(HardwareAddress::Ethernet(EthernetAddress(mac)));
        config.random_seed = seed;
        let iface = Interface::new(config, &mut device, now);
        mark(b"M3\n\0");
        let mut sockets: SocketSet<'static> = SocketSet::new(Vec::new());

        let tcp = Self::new_tcp_listen(&mut sockets);
        mark(b"M4\n\0");

        let mut stack = Self {
            device,
            iface,
            sockets,
            tcp,
            dhcp_client: None,
            dhcp_server: None,
            ap_enabled: matches!(mode, InterfaceMode::SoftAp | InterfaceMode::ApSta),
            station_cidr: None,
            station_router: None,
        };

        if matches!(mode, InterfaceMode::Station | InterfaceMode::ApSta) {
            let handle = stack.sockets.add(Self::new_dhcp_client());
            stack.dhcp_client = Some(handle);
        }
        if matches!(mode, InterfaceMode::SoftAp | InterfaceMode::ApSta) {
            stack.add_dhcp_server();
        }
        mark(b"M5\n\0");
        stack.apply_addrs();

        if matches!(mode, InterfaceMode::SoftAp | InterfaceMode::ApSta) {
            stack.iface.set_any_ip(false);
        }
        mark(b"M6\n\0");

        stack
    }

    pub fn set_hardware_addr(&mut self, mac: [u8; 6]) {
        self.iface
            .set_hardware_addr(HardwareAddress::Ethernet(EthernetAddress(mac)));
    }

    pub fn device(&self) -> &IoDevice<I> {
        &self.device
    }

    pub fn device_mut(&mut self) -> &mut IoDevice<I> {
        &mut self.device
    }

    pub fn station_ip(&self) -> Option<Ipv4Address> {
        self.station_cidr.map(|cidr| cidr.address())
    }

    pub fn station_cidr(&self) -> Option<Ipv4Cidr> {
        self.station_cidr
    }

    pub fn station_router(&self) -> Option<Ipv4Address> {
        self.station_router
    }

    pub fn ap_enabled(&self) -> bool {
        self.ap_enabled
    }

    pub fn ap_ip(&self) -> Option<Ipv4Address> {
        if self.ap_enabled {
            Some(AP_IP)
        } else {
            None
        }
    }

    pub fn poll(&mut self, now: Instant) -> PollResult {
        let result = self.iface.poll(now, &mut self.device, &mut self.sockets);
        let dhcp_result = self.poll_dhcp_client();
        self.service_dhcp_server();
        self.relisten_if_closed();
        if dhcp_result {
            PollResult::SocketStateChanged
        } else {
            result
        }
    }

    pub fn enter_softap(&mut self) {
        if self.dhcp_client.is_some() {
            if let Some(handle) = self.dhcp_client.take() {
                let _ = self.sockets.remove(handle);
            }
        }
        self.station_cidr = None;
        self.station_router = None;
        self.ap_enabled = true;
        if self.dhcp_server.is_none() {
            self.add_dhcp_server();
        }
        self.apply_addrs();
    }

    pub fn enter_station(&mut self) {
        if self.dhcp_server.is_some() {
            if let Some(handle) = self.dhcp_server.take() {
                let _ = self.sockets.remove(handle);
            }
        }
        if self.dhcp_client.is_none() {
            let handle = self.sockets.add(Self::new_dhcp_client());
            self.dhcp_client = Some(handle);
        }
        self.ap_enabled = false;
        self.apply_addrs();
    }

    /// Enable both the SoftAP address/DHCP server and the station DHCP client.
    pub fn enter_ap_sta(&mut self) {
        self.ap_enabled = true;
        if self.dhcp_client.is_none() {
            let handle = self.sockets.add(Self::new_dhcp_client());
            self.dhcp_client = Some(handle);
        }
        if self.dhcp_server.is_none() {
            self.add_dhcp_server();
        }
        self.apply_addrs();
    }

    /// Drop the SoftAP address and DHCP server after a station join.
    pub fn drop_softap(&mut self) {
        if !self.ap_enabled {
            return;
        }
        self.ap_enabled = false;
        if let Some(handle) = self.dhcp_server.take() {
            let _ = self.sockets.remove(handle);
        }
        self.apply_addrs();
    }

    pub fn tcp_state(&self) -> tcp::State {
        self.sockets.get::<TcpSocket>(self.tcp).state()
    }

    pub fn tcp_recv(&mut self, out: &mut [u8]) -> Result<usize, tcp::RecvError> {
        self.sockets.get_mut::<TcpSocket>(self.tcp).recv_slice(out)
    }

    pub fn tcp_send(&mut self, data: &[u8]) -> Result<usize, tcp::SendError> {
        self.sockets.get_mut::<TcpSocket>(self.tcp).send_slice(data)
    }

    pub fn tcp_may_send(&self) -> bool {
        self.sockets.get::<TcpSocket>(self.tcp).may_send()
    }

    pub fn tcp_may_recv(&self) -> bool {
        self.sockets.get::<TcpSocket>(self.tcp).may_recv()
    }

    pub fn tcp_close(&mut self) {
        self.sockets.get_mut::<TcpSocket>(self.tcp).close();
    }

    pub fn tcp_abort(&mut self) {
        self.sockets.get_mut::<TcpSocket>(self.tcp).abort();
    }

    fn add_dhcp_server(&mut self) {
        let mut socket = udp::Socket::new(
            PacketBuffer::new(
                vec![PacketMetadata::EMPTY; UDP_RX_PACKETS],
                vec![0u8; UDP_RX_BYTES],
            ),
            PacketBuffer::new(
                vec![PacketMetadata::EMPTY; UDP_TX_PACKETS],
                vec![0u8; UDP_TX_BYTES],
            ),
        );
        let _ = socket.bind(DHCP_SERVER_PORT);
        let handle = self.sockets.add(socket);
        self.dhcp_server = Some(handle);
    }

    fn apply_addrs(&mut self) {
        let ap_enabled = self.ap_enabled;
        let station = self.station_cidr;
        self.iface.update_ip_addrs(|addrs| {
            addrs.clear();
            if ap_enabled {
                let _ = addrs.push(IpCidr::new(IpAddress::Ipv4(AP_IP), AP_PREFIX_LEN));
            }
            if let Some(cidr) = station {
                let _ = addrs.push(IpCidr::Ipv4(cidr));
            }
        });
    }

    fn poll_dhcp_client(&mut self) -> bool {
        let Some(handle) = self.dhcp_client else {
            return false;
        };
        let event = self.sockets.get_mut::<DhcpSocket>(handle).poll();
        match event {
            Some(DhcpEvent::Configured(config)) => {
                self.station_cidr = Some(config.address);
                self.station_router = config.router;
                if let Some(router) = config.router {
                    let _ = self.iface.routes_mut().add_default_ipv4_route(router);
                }
                self.apply_addrs();
                true
            }
            Some(DhcpEvent::Deconfigured) => {
                self.station_cidr = None;
                self.station_router = None;
                self.apply_addrs();
                true
            }
            None => false,
        }
    }

    fn service_dhcp_server(&mut self) {
        let Some(handle) = self.dhcp_server else {
            return;
        };
        let mut buf = [0u8; 600];
        loop {
            let received = {
                let socket = self.sockets.get_mut::<udp::Socket>(handle);
                socket.recv_slice(&mut buf)
            };
            let (len, _meta) = match received {
                Ok(value) => value,
                Err(_) => break,
            };
            mark_pair(b"dhcp rx\0", len as u32, 0);
            let Some(reply) = dhcp_server::handle(&buf[..len], AP_IP, AP_MASK) else {
                mark(b"dhcp ignored\n\0");
                continue;
            };
            mark_pair(b"dhcp reply\0", reply.len() as u32, 0);
            let destination = IpEndpoint::new(
                IpAddress::Ipv4(Ipv4Address::new(255, 255, 255, 255)),
                DHCP_CLIENT_PORT,
            );
            let socket = self.sockets.get_mut::<udp::Socket>(handle);
            match socket.send_slice(&reply, destination) {
                Ok(()) => mark_pair(b"dhcp sent\0", reply.len() as u32, 0),
                Err(_) => mark(b"dhcp send failed\n\0"),
            }
        }
    }

    fn new_tcp_listen(sockets: &mut SocketSet<'static>) -> SocketHandle {
        let mut tcp_socket = TcpSocket::new(
            SocketBuffer::new(vec![0u8; TCP_RX_SIZE]),
            SocketBuffer::new(vec![0u8; TCP_TX_SIZE]),
        );
        let _ = tcp_socket.listen(HTTP_PORT);
        sockets.add(tcp_socket)
    }

    fn relisten_if_closed(&mut self) {
        let socket = self.sockets.get_mut::<TcpSocket>(self.tcp);
        if socket.state() == tcp::State::Closed {
            let _ = socket.listen(HTTP_PORT);
            mark(b"relay: relisten\n\0");
        }
    }

    /// Replace a finished connection sitting in TIME-WAIT with a fresh
    /// listening socket so the next client can connect immediately.
    pub fn recycle_timewait(&mut self) {
        if self.sockets.get::<TcpSocket>(self.tcp).state() == tcp::State::TimeWait {
            let _ = self.sockets.remove(self.tcp);
            self.tcp = Self::new_tcp_listen(&mut self.sockets);
            mark(b"relay: recycle\n\0");
        }
    }
}
