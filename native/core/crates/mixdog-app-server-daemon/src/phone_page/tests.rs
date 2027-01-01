use super::*;
use tokio::net::TcpListener;

struct Server(SocketAddr);

#[async_trait::async_trait]
impl PageGuard for Server {
    async fn admits(&self, theirs: SocketAddr, ours: SocketAddr) -> bool {
        assert_eq!(theirs, self.0);
        assert_eq!(ours.ip(), theirs.ip());
        true
    }
}

#[tokio::test]
async fn a_page_keeps_the_other_direction_after_either_half_closes() {
    for (address, phone_first) in [("127.0.0.1", false), ("127.0.0.1", true), ("::1", true)] {
        let listener = match TcpListener::bind((address, 0)).await {
            #[cfg(unix)]
            Err(error) if address == "::1" && error.raw_os_error() == Some(libc::EAFNOSUPPORT) => continue,
            result => result.unwrap(),
        };
        let server = Server(listener.local_addr().unwrap());
        let (mut phone, mut stream) = tokio::io::duplex(1024);
        let exchange = async {
            let request = page::request(server.0.port()).unwrap() + "X";
            phone.write_all(request.as_bytes()).await.unwrap();
            let (mut site, _) = listener.accept().await.unwrap();
            let mut ok = [0; 12];
            phone.read_exact(&mut ok).await.unwrap();
            assert_eq!(&ok, b"{\"ok\":true}\n");
            assert_eq!(site.read_u8().await.unwrap(), b'X');
            let (mut read, mut write) = tokio::io::split(phone);
            let (mut rx, mut tx) = site.split();
            let send = async {
                write.write_all(&vec![1; 1 << 20]).await.unwrap();
                write.shutdown().await.unwrap();
            };
            let receive = async {
                let mut bytes = Vec::new();
                rx.read_to_end(&mut bytes).await.unwrap();
                assert_eq!(bytes, vec![1; 1 << 20]);
            };
            let reply = async {
                tx.write_all(&vec![2; 1 << 20]).await.unwrap();
                tx.shutdown().await.unwrap();
            };
            let hear = async {
                let mut bytes = Vec::new();
                read.read_to_end(&mut bytes).await.unwrap();
                assert_eq!(bytes, vec![2; 1 << 20]);
            };
            if phone_first {
                tokio::join!(send, receive);
                tokio::join!(reply, hear);
            } else {
                tokio::join!(reply, hear);
                tokio::join!(send, receive);
            }
        };
        let (result, ()) = timeout(Duration::from_secs(15), async { tokio::join!(carry(&mut stream, &server), exchange) }).await.unwrap();
        result.unwrap();
    }
}

#[tokio::test]
async fn a_page_distinguishes_the_daemon_from_no_listener() {
    let root = tempfile::tempdir().unwrap();
    let guard = crate::compose_web_page::Guard::new(root.path(), None, root.path(), mixdog_rt::testing::tokens().interactive_io);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let ask = async |reason| {
        let (mut phone, mut stream) = tokio::io::duplex(128);
        phone.write_all(page::request(port).unwrap().as_bytes()).await.unwrap();
        carry(&mut stream, &guard).await.unwrap();
        drop(stream);
        let mut text = String::new();
        phone.read_to_string(&mut text).await.unwrap();
        assert_eq!(text, page::answer(Err(reason)));
    };
    let ((), connection) = tokio::join!(ask(No::Own), listener.accept());
    drop(connection.unwrap());
    drop(listener);
    ask(No::Nobody).await;
}
