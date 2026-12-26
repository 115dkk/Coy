//! Whether a connection came over a USB cable, and from the phone at its other end (ADR 0043).
//!
//! With USB tethering the phone makes a network of two and is its router. Nobody else is in it, so whoever connects from the router's
//! address is the device that the person has plugged in. A modem stick or a hotspot with a cable makes such a network too and lets others
//! into it: they have other addresses than the router. What is not certain counts as no.

use std::net::IpAddr;

use mixdog_rt::{InLane, InteractiveIo};

/// `local` and `peer`: the ends of a connection that was made to this computer. It asks the system, which may take a moment: hence the lane.
pub(crate) fn from_the_phone_itself(lane: &InLane<InteractiveIo>, local: IpAddr, peer: IpAddr) -> bool {
    let (IpAddr::V4(local), IpAddr::V4(peer)) = (local.to_canonical(), peer.to_canonical()) else { return false };
    system::made_by_usb(lane, local, peer)
}

#[cfg(target_os = "linux")]
mod system {
    use std::net::Ipv4Addr;
    use std::path::Path;

    use super::{InLane, InteractiveIo};

    pub(super) fn made_by_usb(lane: &InLane<InteractiveIo>, local: Ipv4Addr, peer: Ipv4Addr) -> bool {
        let Ok(routes) = mixdog_fsio::read_to_string(lane, "/proc/net/route") else { return false };
        let Some(interface) = routed_by(&routes, local, peer) else { return false };
        let driver = mixdog_fsio::read_link(lane, Path::new("/sys/class/net").join(interface).join("device/driver"));
        driver.is_ok_and(|driver| driver.file_name().is_some_and(|name| ["rndis_host", "cdc_ncm", "cdc_ether"].iter().any(|own| name == *own)))
    }

    /// The one interface in whose network both addresses lie and whose router is `peer`. `None` if there are several.
    fn routed_by(routes: &str, local: Ipv4Addr, peer: Ipv4Addr) -> Option<&str> {
        let address = |hex: &str| u32::from_str_radix(hex, 16).ok().map(|n| Ipv4Addr::from(n.to_le_bytes()));
        let rows = || {
            routes.lines().skip(1).filter_map(|line| {
                let mut fields = line.split_ascii_whitespace();
                let (interface, to, router) = (fields.next()?, address(fields.next()?)?, address(fields.next()?)?);
                Some((interface, to, router, address(fields.nth(4)?)?))
            })
        };
        let mut near = rows().filter(|(_, to, router, mask)| {
            let inside = |ip: Ipv4Addr| ip & *mask == *to;
            router.is_unspecified() && !mask.is_unspecified() && inside(local) && inside(peer)
        });
        let (interface, ..) = near.next()?;
        let alone = near.next().is_none();
        (alone && rows().any(|(of, to, router, mask)| of == interface && to.is_unspecified() && mask.is_unspecified() && router == peer)).then_some(interface)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const HEAD: &str = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n";
        const HOME: &str = "eth0\t00000000\t0100A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\neth0\t0000A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n";
        const CABLE: &str = "usb0\t00000000\t812AA8C0\t0003\t0\t0\t101\t00000000\t0\t0\t0\nusb0\t002AA8C0\t00000000\t0001\t0\t0\t101\t00FFFFFF\t0\t0\t0\n";

        #[test]
        fn only_the_router_of_a_network_is_the_phone_that_made_it() {
            let routes = format!("{HEAD}{HOME}{CABLE}");
            let of = |routes: &str, local: &str, peer: &str| routed_by(routes, local.parse().unwrap(), peer.parse().unwrap()).map(str::to_owned);
            assert_eq!(of(&routes, "192.168.42.37", "192.168.42.129").as_deref(), Some("usb0"));
            assert_eq!(of(&routes, "192.168.42.37", "192.168.42.5"), None, "somebody else in it");
            assert_eq!(of(&routes, "192.168.0.7", "192.168.42.129"), None, "it came in on another interface");
            assert_eq!(of(&routes, "192.168.0.7", "192.168.0.1").as_deref(), Some("eth0"), "whose driver is none of USB's");
            let twice = format!("{routes}{}", CABLE.replace("usb0", "wlan0"));
            assert_eq!(of(&twice, "192.168.42.37", "192.168.42.129"), None, "the same network twice");
            assert_eq!(of("", "192.168.42.37", "192.168.42.129"), None);
        }
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::{CStr, OsStr};
    use std::net::Ipv4Addr;
    use std::os::windows::ffi::OsStrExt as _;

    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR, SOCKADDR_IN};
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};

    use super::{InLane, InteractiveIo};

    /// The services of Windows' own drivers for a network over USB: RNDIS (two names) and NCM.
    const SERVICES: [&str; 4] = ["usbrndis6", "usb_rndisx", "usb_rndis", "usbncm"];

    pub(super) fn made_by_usb(_: &InLane<InteractiveIo>, local: Ipv4Addr, peer: Ipv4Addr) -> bool {
        let Some(adapter) = routed_by(local, peer) else { return false };
        let connection = format!(r"SYSTEM\CurrentControlSet\Control\Network\{{4D36E972-E325-11CE-BFC1-08002BE10318}}\{adapter}\Connection");
        let Some(device) = text(&connection, "PnPInstanceId").filter(|device| device.to_ascii_uppercase().starts_with(r"USB\")) else { return false };
        let service = text(&format!(r"SYSTEM\CurrentControlSet\Enum\{device}"), "Service");
        service.is_some_and(|service| SERVICES.iter().any(|own| service.eq_ignore_ascii_case(own)))
    }

    /// The GUID of the adapter that has the address `local` and `peer` for its router.
    fn routed_by(local: Ipv4Addr, peer: Ipv4Addr) -> Option<String> {
        let mut size = 16 * 1024u32;
        for _ in 0..4 {
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            // SAFETY: `buffer` holds at least `size` bytes and stays alive for the call; the family and the flag are documented values.
            let status =
                unsafe { GetAdaptersAddresses(u32::from(AF_INET), GAA_FLAG_INCLUDE_GATEWAYS, std::ptr::null(), buffer.as_mut_ptr().cast(), &mut size) };
            match status {
                ERROR_SUCCESS => {}
                ERROR_BUFFER_OVERFLOW => continue,
                _ => return None,
            }
            let mut adapter = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            // SAFETY: every pointer belongs to the list that the successful call wrote into `buffer`, which outlives the loop.
            unsafe {
                while !adapter.is_null() {
                    let record = &*adapter;
                    adapter = record.Next;
                    let (mut own, mut routed) = (false, false);
                    let mut unicast = record.FirstUnicastAddress;
                    while !unicast.is_null() {
                        own |= v4((*unicast).Address.lpSockaddr) == Some(local);
                        unicast = (*unicast).Next;
                    }
                    let mut gateway = record.FirstGatewayAddress;
                    while !gateway.is_null() {
                        routed |= v4((*gateway).Address.lpSockaddr) == Some(peer);
                        gateway = (*gateway).Next;
                    }
                    if own && routed && !record.AdapterName.is_null() {
                        return CStr::from_ptr(record.AdapterName.cast()).to_str().ok().map(str::to_owned);
                    }
                }
            }
            return None;
        }
        None
    }

    /// # Safety
    /// `address` is null or points at a socket address that is as long as its family needs.
    unsafe fn v4(address: *const SOCKADDR) -> Option<Ipv4Addr> {
        // SAFETY: the caller's word.
        unsafe {
            if address.is_null() || (*address).sa_family != AF_INET {
                return None;
            }
            Some(Ipv4Addr::from(u32::from_be((*address.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr)))
        }
    }

    fn text(key: &str, value: &str) -> Option<String> {
        let wide = |text: &str| OsStr::new(text).encode_wide().chain([0]).collect::<Vec<u16>>();
        let (key, value) = (wide(key), wide(value));
        let mut found = [0u16; 512];
        let mut size = size_of_val(&found) as u32;
        // SAFETY: both names end in a zero, `found` is `size` bytes long, and all of them live for the call.
        let status = unsafe {
            RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), found.as_mut_ptr().cast(), &mut size)
        };
        let end = found.iter().position(|unit| *unit == 0)?;
        (status == ERROR_SUCCESS).then(|| String::from_utf16(&found[..end]).ok())?
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_registry_is_read() {
            assert!(text(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "ProductName").is_some_and(|name| name.contains("Windows")));
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    pub(super) fn made_by_usb(_: &super::InLane<super::InteractiveIo>, _: std::net::Ipv4Addr, _: std::net::Ipv4Addr) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use mixdog_rt::LaneToken as _;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn a_connection_within_this_computer_is_none_over_a_cable() {
        let here = "127.0.0.1".parse().unwrap();
        let io = mixdog_rt::testing::tokens().interactive_io;
        let asked = io.submit_wait(&CancellationToken::new(), move |lane| super::from_the_phone_itself(lane, here, here)).await;
        assert!(!asked.ok().unwrap().await.unwrap());
    }
}
