//! One connection of a page. Only the program at the other end of the very socket we keep can answer for it.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use mixdog_ai::transport::tcp;
use mixdog_core_api::domain::keepalive::KeepaliveSchedule;
use mixdog_reach::PageStream;
use mixdog_reach_wire::page::{self, No};
use mixdog_remote::web_page::PageGuard;
use mixdog_rt::time::timeout;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

pub(crate) async fn serve(mut phone: PageStream, guard: Arc<dyn PageGuard>) {
    let _ = tcp::apply(phone.socket(), &KeepaliveSchedule::SPEC.tcp);
    let end = phone.end();
    tokio::select! {
        biased;
        () = end.cancelled() => (),
        _ = carry(&mut phone, guard.as_ref()) => (),
    }
}

async fn carry(phone: &mut (impl AsyncRead + AsyncWrite + Unpin), guard: &dyn PageGuard) -> io::Result<()> {
    let request = async {
        let mut line = page::Line::default();
        while !line.push(phone.read_u8().await.ok()?)? {}
        line.port()
    };
    let Ok(Some(port)) = timeout(Duration::from_secs(10), request).await else { return Ok(()) };
    let server = open(port, guard).await;
    phone.write_all(page::answer(server.as_ref().map(|_| ()).map_err(|no| *no)).as_bytes()).await?;
    phone.flush().await?;
    if let Ok(mut server) = server {
        tokio::io::copy_bidirectional(phone, &mut server).await?;
    }
    Ok(())
}

async fn open(port: u16, guard: &dyn PageGuard) -> Result<TcpStream, No> {
    for address in [SocketAddr::from((Ipv4Addr::LOCALHOST, port)), SocketAddr::from((Ipv6Addr::LOCALHOST, port))] {
        let server = match timeout(Duration::from_secs(5), TcpStream::connect(address)).await {
            Ok(Ok(stream)) => stream,
            Ok(Err(error)) if error.kind() == io::ErrorKind::ConnectionRefused => continue,
            // An IPv4-only kernel has no second listener to ask.
            #[cfg(unix)]
            Ok(Err(error)) if address.is_ipv6() && error.raw_os_error() == Some(libc::EAFNOSUPPORT) => continue,
            _ => return Err(No::Failed),
        };
        server.set_nodelay(true).map_err(|_| No::Failed)?;
        let _ = tcp::apply(&server, &KeepaliveSchedule::SPEC.tcp);
        let ours = server.local_addr().map_err(|_| No::Failed)?;
        if !guard.admits(address, ours).await {
            return Err(No::Own);
        }
        return Ok(server);
    }
    Err(No::Nobody)
}

#[cfg(test)]
mod tests;
