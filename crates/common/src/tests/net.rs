// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The listening sockets of `socketserver.TCPServer`, on the loopback only.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};

use crate::net::{bound_port, tcp_server};

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

#[test]
fn a_server_listens_where_it_was_bound() {
    for reuse in [false, true] {
        let server = tcp_server(loopback(0), reuse).unwrap();
        let address = server.local_addr().unwrap();
        assert!(address.is_ipv4() && address.port() != 0);
        let mut client = TcpStream::connect(address).unwrap();
        let (mut conn, _) = server.accept().unwrap();
        client.write_all(b"ping").unwrap();
        let mut got = [0u8; 4];
        conn.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"ping");
    }
}

#[test]
fn a_taken_port_is_refused_without_reuse_address() {
    let first = tcp_server(loopback(0), false).unwrap();
    let port = first.local_addr().unwrap().port();
    let refused = tcp_server(loopback(port), false).unwrap_err();
    assert_eq!(refused.kind(), std::io::ErrorKind::AddrInUse);
}

#[test]
fn reuse_address_does_on_each_system_what_it_does_for_python() {
    // Windows: SO_REUSEADDR lets a second server bind a port another one listens on, as Python's HTTPServer
    // could; Linux: it does not (that would need SO_REUSEPORT)
    let first = tcp_server(loopback(0), true).unwrap();
    let port = first.local_addr().unwrap().port();
    let second = tcp_server(loopback(port), true);
    if cfg!(windows) {
        assert_eq!(second.unwrap().local_addr().unwrap().port(), port);
    } else {
        assert_eq!(second.unwrap_err().kind(), std::io::ErrorKind::AddrInUse);
    }
}

#[test]
fn a_bound_port_is_free_again_afterwards() {
    let port = bound_port(loopback(0)).unwrap();
    assert_ne!(port, 0);
    let server = tcp_server(loopback(port), false).unwrap();
    assert_eq!(server.local_addr().unwrap().port(), port);
}

#[cfg(target_os = "linux")]
#[test]
fn an_ipv6_server_takes_ipv4_as_well() {
    // DualStackServer: IPV6_V6ONLY off, so an IPv4 client reaches a server on [::]
    let server = tcp_server("[::]:0".parse().unwrap(), true).unwrap();
    let port = server.local_addr().unwrap().port();
    TcpStream::connect(loopback(port)).unwrap();
    server.accept().unwrap();
}
