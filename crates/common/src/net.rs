// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Listening TCP sockets as Python 3.12's `socketserver.TCPServer` makes them in `server_bind()` and
//! `server_activate()`: SO_REUSEADDR only where the server class asks for it (`allow_reuse_address`, which
//! `http.server.HTTPServer` sets, on Windows too), IPV6_V6ONLY off on an IPv6 socket (`http.server`'s
//! `DualStackServer`, the only IPv6 server), and `listen(5)` (`request_queue_size`). Rust's `TcpListener::bind`
//! sets SO_REUSEADDR on Linux but not on Windows, and listens with 128. Also the socket Python binds only to learn
//! a free port. The socket is made as Python makes it: not inherited by child programs.

use std::io;
use std::net::{SocketAddr, TcpListener};

/// `socketserver.TCPServer.request_queue_size`: the backlog the servers listen with.
pub const REQUEST_QUEUE_SIZE: i32 = 5;

/// A socket of `address`'s family, bound to it and listening as a `socketserver.TCPServer` is: SO_REUSEADDR when
/// `reuse_address`, IPV6_V6ONLY off for an IPv6 address (set as DualStackServer sets it, a failure ignored), then
/// `listen(5)`.
pub fn tcp_server(address: SocketAddr, reuse_address: bool) -> io::Result<TcpListener> {
    sys::tcp_server(address, reuse_address)
}

/// `with socket.socket() as s: s.bind(address); port = s.getsockname()[1]`: the port a socket bound to `address`
/// got (0: a free one), the socket closed again without ever listening.
pub fn bound_port(address: SocketAddr) -> io::Result<u16> {
    sys::bound_port(address)
}

/// A `sockaddr_in` or `sockaddr_in6`, as both systems lay them out: the family in the machine's order, the port
/// and IPv4 address in the network's, IPv6's flow label and scope id after the address.
#[cfg(any(windows, target_os = "linux"))]
#[repr(C, align(4))]
struct RawAddress {
    bytes: [u8; 28],
}

#[cfg(any(windows, target_os = "linux"))]
impl RawAddress {
    fn new(address: &SocketAddr, inet: u16, inet6: u16) -> (RawAddress, usize) {
        let mut bytes = [0u8; 28];
        bytes[2..4].copy_from_slice(&address.port().to_be_bytes());
        let len = match address {
            SocketAddr::V4(v4) => {
                bytes[0..2].copy_from_slice(&inet.to_ne_bytes());
                bytes[4..8].copy_from_slice(&v4.ip().octets());
                16
            }
            SocketAddr::V6(v6) => {
                bytes[0..2].copy_from_slice(&inet6.to_ne_bytes());
                bytes[4..8].copy_from_slice(&v6.flowinfo().to_be_bytes());
                bytes[8..24].copy_from_slice(&v6.ip().octets());
                bytes[24..28].copy_from_slice(&v6.scope_id().to_ne_bytes());
                28
            }
        };
        (RawAddress { bytes }, len)
    }

    /// The port of an address `getsockname` wrote.
    fn port(&self) -> u16 {
        u16::from_be_bytes([self.bytes[2], self.bytes[3]])
    }
}

#[cfg(windows)]
mod sys {
    use std::io;
    use std::net::{SocketAddr, TcpListener};
    use std::os::windows::io::{FromRawSocket, RawSocket};
    use std::sync::Once;

    use super::{RawAddress, REQUEST_QUEUE_SIZE};

    const AF_INET: u16 = 2;
    const AF_INET6: u16 = 23;
    const SOCK_STREAM: i32 = 1;
    const SOL_SOCKET: i32 = 0xffff;
    const SO_REUSEADDR: i32 = 4;
    const IPPROTO_IPV6: i32 = 41;
    const IPV6_V6ONLY: i32 = 27;
    const WSA_FLAG_OVERLAPPED: u32 = 0x01;
    const WSA_FLAG_NO_HANDLE_INHERIT: u32 = 0x80;
    const INVALID_SOCKET: usize = !0;

    #[link(name = "ws2_32")]
    extern "system" {
        fn WSAStartup(version: u16, data: *mut u64) -> i32;
        fn WSASocketW(family: i32, kind: i32, protocol: i32, info: *const u8, group: u32, flags: u32) -> usize;
        fn setsockopt(socket: usize, level: i32, name: i32, value: *const u8, len: i32) -> i32;
        fn bind(socket: usize, address: *const RawAddress, len: i32) -> i32;
        fn listen(socket: usize, backlog: i32) -> i32;
        fn getsockname(socket: usize, address: *mut RawAddress, len: *mut i32) -> i32;
        fn closesocket(socket: usize) -> i32;
        fn WSAGetLastError() -> i32;
    }

    /// A socket that is closed when dropped, unless it became a listener.
    struct Socket(usize);

    impl Drop for Socket {
        fn drop(&mut self) {
            // SAFETY: the socket is ours and still open; nothing uses it after this.
            unsafe { closesocket(self.0) };
        }
    }

    fn last_error() -> io::Error {
        // SAFETY: reads this thread's last WinSock error; no arguments.
        io::Error::from_raw_os_error(unsafe { WSAGetLastError() })
    }

    /// `socket.socket(family, SOCK_STREAM)`: WinSock started once (as Python's socket module starts it), then
    /// WSASocketW with Python's flags.
    fn socket(address: &SocketAddr) -> io::Result<Socket> {
        static STARTED: Once = Once::new();
        STARTED.call_once(|| {
            // WSADATA is about 400 bytes; 1 KiB, 8-byte aligned, holds it
            let mut data = [0u64; 128];
            // SAFETY: version 2.2 and a buffer larger than WSADATA; the result is checked by the socket call below.
            unsafe { WSAStartup(0x0202, data.as_mut_ptr()) };
        });
        let family = if address.is_ipv4() { AF_INET } else { AF_INET6 };
        // SAFETY: plain values and no protocol info; the result is checked against INVALID_SOCKET.
        let raw = unsafe {
            WSASocketW(
                i32::from(family),
                SOCK_STREAM,
                0,
                std::ptr::null(),
                0,
                WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT,
            )
        };
        if raw == INVALID_SOCKET {
            return Err(last_error());
        }
        Ok(Socket(raw))
    }

    fn set(socket: &Socket, level: i32, name: i32, value: i32) -> io::Result<()> {
        let bytes = value.to_ne_bytes();
        // SAFETY: an open socket and a 4-byte value that lives through the call.
        if unsafe { setsockopt(socket.0, level, name, bytes.as_ptr(), 4) } != 0 {
            return Err(last_error());
        }
        Ok(())
    }

    fn bind_to(socket: &Socket, address: &SocketAddr) -> io::Result<()> {
        let (raw, len) = RawAddress::new(address, AF_INET, AF_INET6);
        // SAFETY: an open socket and an address of `len` bytes that lives through the call.
        if unsafe { bind(socket.0, &raw, len as i32) } != 0 {
            return Err(last_error());
        }
        Ok(())
    }

    pub fn tcp_server(address: SocketAddr, reuse_address: bool) -> io::Result<TcpListener> {
        let socket = socket(&address)?;
        if address.is_ipv6() {
            let _ = set(&socket, IPPROTO_IPV6, IPV6_V6ONLY, 0);
        }
        if reuse_address {
            set(&socket, SOL_SOCKET, SO_REUSEADDR, 1)?;
        }
        bind_to(&socket, &address)?;
        // SAFETY: an open, bound socket.
        if unsafe { listen(socket.0, REQUEST_QUEUE_SIZE) } != 0 {
            return Err(last_error());
        }
        let raw = socket.0;
        std::mem::forget(socket);
        // SAFETY: a listening socket of ours, handed over to TcpListener, which closes it.
        Ok(unsafe { TcpListener::from_raw_socket(raw as RawSocket) })
    }

    pub fn bound_port(address: SocketAddr) -> io::Result<u16> {
        let socket = socket(&address)?;
        bind_to(&socket, &address)?;
        let mut raw = RawAddress { bytes: [0; 28] };
        let mut len = 28i32;
        // SAFETY: an open, bound socket and a 28-byte buffer whose size is given.
        if unsafe { getsockname(socket.0, &mut raw, &mut len) } != 0 {
            return Err(last_error());
        }
        Ok(raw.port())
    }
}

#[cfg(target_os = "linux")]
mod sys {
    use std::io;
    use std::net::{SocketAddr, TcpListener};
    use std::os::fd::FromRawFd;

    use super::{RawAddress, REQUEST_QUEUE_SIZE};

    const AF_INET: u16 = 2;
    const AF_INET6: u16 = 10;
    const SOCK_STREAM: i32 = 1;
    const SOCK_CLOEXEC: i32 = 0o2_000_000;
    const SOL_SOCKET: i32 = 1;
    const SO_REUSEADDR: i32 = 2;
    const IPPROTO_IPV6: i32 = 41;
    const IPV6_V6ONLY: i32 = 26;

    extern "C" {
        fn socket(family: i32, kind: i32, protocol: i32) -> i32;
        fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
        fn bind(fd: i32, address: *const RawAddress, len: u32) -> i32;
        fn listen(fd: i32, backlog: i32) -> i32;
        fn getsockname(fd: i32, address: *mut RawAddress, len: *mut u32) -> i32;
        fn close(fd: i32) -> i32;
    }

    /// A socket that is closed when dropped, unless it became a listener.
    struct Socket(i32);

    impl Drop for Socket {
        fn drop(&mut self) {
            // SAFETY: the descriptor is ours and still open; nothing uses it after this.
            unsafe { close(self.0) };
        }
    }

    /// `socket.socket(family, SOCK_STREAM)`, close-on-exec as Python makes it.
    fn new_socket(address: &SocketAddr) -> io::Result<Socket> {
        let family = if address.is_ipv4() { AF_INET } else { AF_INET6 };
        // SAFETY: plain values; the result is checked.
        let fd = unsafe { socket(i32::from(family), SOCK_STREAM | SOCK_CLOEXEC, 0) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Socket(fd))
    }

    fn set(socket: &Socket, level: i32, name: i32, value: i32) -> io::Result<()> {
        let bytes = value.to_ne_bytes();
        // SAFETY: an open socket and a 4-byte value that lives through the call.
        if unsafe { setsockopt(socket.0, level, name, bytes.as_ptr(), 4) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn bind_to(socket: &Socket, address: &SocketAddr) -> io::Result<()> {
        let (raw, len) = RawAddress::new(address, AF_INET, AF_INET6);
        // SAFETY: an open socket and an address of `len` bytes that lives through the call.
        if unsafe { bind(socket.0, &raw, len as u32) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn tcp_server(address: SocketAddr, reuse_address: bool) -> io::Result<TcpListener> {
        let socket = new_socket(&address)?;
        if address.is_ipv6() {
            let _ = set(&socket, IPPROTO_IPV6, IPV6_V6ONLY, 0);
        }
        if reuse_address {
            set(&socket, SOL_SOCKET, SO_REUSEADDR, 1)?;
        }
        bind_to(&socket, &address)?;
        // SAFETY: an open, bound socket.
        if unsafe { listen(socket.0, REQUEST_QUEUE_SIZE) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = socket.0;
        std::mem::forget(socket);
        // SAFETY: a listening socket of ours, handed over to TcpListener, which closes it.
        Ok(unsafe { TcpListener::from_raw_fd(fd) })
    }

    pub fn bound_port(address: SocketAddr) -> io::Result<u16> {
        let socket = new_socket(&address)?;
        bind_to(&socket, &address)?;
        let mut raw = RawAddress { bytes: [0; 28] };
        let mut len = 28u32;
        // SAFETY: an open, bound socket and a 28-byte buffer whose size is given.
        if unsafe { getsockname(socket.0, &mut raw, &mut len) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(raw.port())
    }
}

/// Elsewhere (no target of Thoron's): Rust's own sockets.
#[cfg(not(any(windows, target_os = "linux")))]
mod sys {
    use std::io;
    use std::net::{SocketAddr, TcpListener};

    pub fn tcp_server(address: SocketAddr, _reuse_address: bool) -> io::Result<TcpListener> {
        TcpListener::bind(address)
    }

    pub fn bound_port(address: SocketAddr) -> io::Result<u16> {
        Ok(TcpListener::bind(address)?.local_addr()?.port())
    }
}
