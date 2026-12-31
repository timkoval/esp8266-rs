use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use esp8266_net::device::FrameIo;
use esp8266_net::stack::{InterfaceMode, NetStack};
use smoltcp::iface::{Config, Interface, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::dhcpv4::{Event as DhcpEvent, Socket as DhcpSocket};
use smoltcp::socket::tcp::{self, Socket as TcpSocket, SocketBuffer};
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, HardwareAddress, IpAddress, IpCidr, IpEndpoint, Ipv4Address};

#[derive(Default)]
struct Wire {
    to_server: VecDeque<Vec<u8>>,
    to_client: VecDeque<Vec<u8>>,
}

struct WireEnd {
    wire: Rc<RefCell<Wire>>,
    is_server: bool,
}

impl FrameIo for WireEnd {
    fn receive(&mut self, buf: &mut [u8]) -> Option<usize> {
        let mut wire = self.wire.borrow_mut();
        let queue = if self.is_server {
            &mut wire.to_server
        } else {
            &mut wire.to_client
        };
        let frame = queue.pop_front()?;
        let len = frame.len();
        buf[..len].copy_from_slice(&frame);
        Some(len)
    }

    fn transmit(&mut self, frame: &[u8]) {
        let mut wire = self.wire.borrow_mut();
        let queue = if self.is_server {
            &mut wire.to_client
        } else {
            &mut wire.to_server
        };
        queue.push_back(frame.to_vec());
    }
}

struct TestClientDevice {
    end: WireEnd,
    rx: Vec<u8>,
    tx: Vec<u8>,
}

impl TestClientDevice {
    fn new(end: WireEnd) -> Self {
        Self {
            end,
            rx: vec![0; 1600],
            tx: vec![0; 1600],
        }
    }
}

struct ClientRx<'a>(&'a [u8]);
struct ClientTx<'a>(&'a mut WireEnd, &'a mut [u8]);

impl RxToken for ClientRx<'_> {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        f(self.0)
    }
}

impl TxToken for ClientTx<'_> {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let result = f(&mut self.1[..len]);
        self.0.transmit(&self.1[..len]);
        result
    }
}

impl Device for TestClientDevice {
    type RxToken<'a>
        = ClientRx<'a>
    where
        Self: 'a;
    type TxToken<'a>
        = ClientTx<'a>
    where
        Self: 'a;

    fn receive(&mut self, _timestamp: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let len = self.end.receive(&mut self.rx)?;
        Some((
            ClientRx(&self.rx[..len]),
            ClientTx(&mut self.end, &mut self.tx),
        ))
    }

    fn transmit(&mut self, _timestamp: Instant) -> Option<Self::TxToken<'_>> {
        Some(ClientTx(&mut self.end, &mut self.tx))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ethernet;
        caps.max_transmission_unit = 1514;
        caps.max_burst_size = Some(1);
        caps
    }
}

#[test]
fn softap_dhcp_and_http_tcp_round_trip() {
    let wire = Rc::new(RefCell::new(Wire::default()));
    let server_end = WireEnd {
        wire: wire.clone(),
        is_server: true,
    };
    let client_end = WireEnd {
        wire: wire.clone(),
        is_server: false,
    };

    let server_mac = [0x02, 0, 0, 0, 0, 1];
    let client_mac = [0x02, 0, 0, 0, 0, 2];
    let start = Instant::from_millis(0);
    let mut server = NetStack::new(server_end, server_mac, 7, InterfaceMode::SoftAp, start);

    let mut client_dev = TestClientDevice::new(client_end);
    let cfg = Config::new(HardwareAddress::Ethernet(EthernetAddress(client_mac)));
    let mut client_iface = Interface::new(cfg, &mut client_dev, start);
    let mut client_sockets: SocketSet<'static> = SocketSet::new(Vec::new());
    let dhcp_handle = client_sockets.add(DhcpSocket::new());
    let tcp_handle = client_sockets.add(TcpSocket::new(
        SocketBuffer::new(vec![0u8; 1024]),
        SocketBuffer::new(vec![0u8; 1024]),
    ));

    let mut client_ip = None;
    let mut now_ms = 10i64;
    for _ in 0..200 {
        let now = Instant::from_millis(now_ms);
        server.poll(now);
        client_iface.poll(now, &mut client_dev, &mut client_sockets);
        if let Some(DhcpEvent::Configured(config)) =
            client_sockets.get_mut::<DhcpSocket>(dhcp_handle).poll()
        {
            client_ip = Some(config.address);
            let address = config.address;
            let router = config.router;
            client_iface.update_ip_addrs(|addrs| {
                addrs.clear();
                let _ = addrs.push(IpCidr::Ipv4(address));
            });
            if let Some(router) = router {
                let _ = client_iface.routes_mut().add_default_ipv4_route(router);
            }
        }
        if client_ip.is_some() {
            break;
        }
        now_ms += 10;
    }
    let client_cidr = client_ip.expect("client should obtain a DHCP lease");
    assert_eq!(client_cidr.address().octets()[..3], [192, 168, 4]);
    assert!(client_cidr.address().octets()[3] >= 10);

    let server_ip = IpEndpoint::new(IpAddress::Ipv4(Ipv4Address::new(192, 168, 4, 1)), 80);
    let client_socket = client_sockets.get_mut::<TcpSocket>(tcp_handle);
    client_socket
        .connect(client_iface.context(), server_ip, 40000)
        .unwrap();

    let request = b"GET /status HTTP/1.1\r\nHost: fake\r\n\r\n";
    let mut sent = 0;
    let mut response = Vec::new();
    let mut server_response_sent = false;
    let mut server_state_was_established = false;

    for _ in 0..1000 {
        let now = Instant::from_millis(now_ms);
        server.poll(now);
        client_iface.poll(now, &mut client_dev, &mut client_sockets);

        if server.tcp_state() == tcp::State::Established {
            server_state_was_established = true;
            let client_socket = client_sockets.get_mut::<TcpSocket>(tcp_handle);
            while sent < request.len() && client_socket.can_send() {
                let n = client_socket.send_slice(&request[sent..]).unwrap();
                if n == 0 {
                    break;
                }
                sent += n;
            }

            let mut scratch = [0u8; 512];
            while let Ok(n) = server.tcp_recv(&mut scratch) {
                if n == 0 {
                    break;
                }
                if !server_response_sent {
                    let _ = server.tcp_send(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    );
                    server.tcp_close();
                    server_response_sent = true;
                }
            }
        }

        let client_socket = client_sockets.get_mut::<TcpSocket>(tcp_handle);
        if client_socket.can_recv() {
            let mut buf = [0u8; 512];
            while let Ok(n) = client_socket.recv_slice(&mut buf) {
                if n == 0 {
                    break;
                }
                response.extend_from_slice(&buf[..n]);
            }
        }
        if server_response_sent && response.ends_with(b"\r\n\r\nok") {
            break;
        }
        now_ms += 10;
    }

    assert!(sent > 0, "client should have sent request bytes");
    assert!(
        server_state_was_established,
        "server TCP listener should reach Established"
    );
    assert!(
        response.ends_with(b"\r\n\r\nok"),
        "response: {:?}",
        String::from_utf8_lossy(&response)
    );
}
