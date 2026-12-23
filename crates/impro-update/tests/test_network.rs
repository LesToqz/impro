//! The real HTTP code of each platform against a server in this process. Nothing leaves the computer.
use impro_update::{platform::WebNetwork, Network, Reply, Stop};
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::Ordering::SeqCst,
        mpsc::{channel, Receiver},
        Arc,
    },
    time::{Duration, Instant},
};

/// Serves one path after the other and reports the head of every request.
struct Server {
    address: String,
    requests: Receiver<String>,
}

impl Server {
    fn new(answer: impl Fn(&str, &mut TcpStream) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (tell, requests) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut head = String::new();
                let mut lines = BufReader::new(stream.try_clone().unwrap());
                while lines.read_line(&mut head).is_ok_and(|read| read > 2) {}
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                if tell.send(head).is_err() {
                    return;
                }
                answer(&path, &mut stream);
            }
        });
        Self { address, requests }
    }
    fn request(&self) -> String {
        self.requests.recv_timeout(Duration::from_secs(10)).unwrap()
    }
}

fn send(stream: &mut TcpStream, head: &str, body: &[u8]) {
    let length = body.len();
    let _ = write!(
        stream,
        "HTTP/1.1 {head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.write_all(body);
}

fn get(url: &str) -> (Option<Reply>, Vec<u8>) {
    let mut body = Vec::new();
    let reply = WebNetwork::default().get(url, &Stop::new(false), &mut |bytes: &[u8]| {
        body.extend_from_slice(bytes);
        true
    });
    (reply, body)
}
fn status(reply: &Option<Reply>) -> Option<u32> {
    reply.as_ref().map(|reply| reply.status)
}

#[test]
fn a_page_arrives_whole_and_the_request_says_nothing_about_the_person() {
    let page: Vec<u8> = (0..300_000_u32).map(|i| (i * 7) as u8).collect();
    let sent = page.clone();
    let server =
        Server::new(move |_, stream| send(stream, "200 OK\r\nSet-Cookie: seen=1; Path=/", &sent));
    // Escaped characters reach the server as they are: the addresses of downloads are signed.
    let path = "/a%2Bb/c?sig=x%3D%2F&n=1";
    for _ in 0..2 {
        let (reply, body) = get(&format!("{}{path}", server.address));
        assert_eq!(status(&reply), Some(200));
        assert_eq!(body, page);
        let head = server.request();
        let mut lines = head.lines();
        assert_eq!(lines.next(), Some(&*format!("GET {path} HTTP/1.1")));
        for line in lines.filter(|line| !line.is_empty()) {
            let (name, value) = line.split_once(':').unwrap();
            match name.to_ascii_lowercase().as_str() {
                "user-agent" => assert_eq!(value.trim(), "impro"),
                "host" | "connection" | "accept" | "accept-encoding" => {}
                _ => panic!("unexpected header {line:?}"),
            }
        }
    }
}

#[test]
fn a_redirect_is_reported_and_not_followed() {
    let server = Server::new(|_, stream| {
        send(
            stream,
            "302 Found\r\nLocation: https://files.example/x?sig=a%2Bb%3D",
            b"moved",
        )
    });
    let (reply, body) = get(&format!("{}/old", server.address));
    assert_eq!(
        reply,
        Some(Reply {
            status: 302,
            location: "https://files.example/x?sig=a%2Bb%3D".into()
        })
    );
    assert!(body.is_empty());
    server.request();
    assert!(server.requests.try_recv().is_err());
}

#[test]
fn an_error_has_a_status_and_no_body() {
    let server = Server::new(|path, stream| {
        let head = match path {
            "/limit" => "403 Forbidden",
            "/gone" => "404 Not Found",
            _ => "500 Internal Server Error",
        };
        send(stream, head, b"{\"message\":\"no\"}")
    });
    for (path, wanted) in [("limit", 403), ("gone", 404), ("broken", 500)] {
        let (reply, body) = get(&format!("{}/{path}", server.address));
        assert_eq!(status(&reply), Some(wanted));
        assert!(body.is_empty(), "{path}");
    }
}

#[test]
fn a_transfer_ends_when_the_receiver_has_enough() {
    let server = Server::new(|_, stream| send(stream, "200 OK", &vec![7; 4 << 20]));
    let (mut calls, mut bytes) = (0, 0);
    let reply = WebNetwork::default().get(
        &format!("{}/large", server.address),
        &Stop::new(false),
        &mut |part: &[u8]| {
            calls += 1;
            bytes += part.len();
            calls < 3
        },
    );
    assert_eq!(status(&reply), Some(200));
    assert_eq!(calls, 3);
    assert!(bytes < 4 << 20);
}

#[test]
fn nobody_at_the_address_is_not_an_answer() {
    // A port that was free a moment ago.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    assert_eq!(get(&format!("http://127.0.0.1:{port}/")).0, None);
    for url in ["", "https://", "not an address", "http://127.0.0.1"] {
        assert_eq!(get(url).0, None, "{url:?}");
    }
}

/// `cancel` ends a request at once, whatever it is waiting for.
fn cancelled(answer: impl Fn(&str, &mut TcpStream) + Send + 'static) {
    let server = Server::new(answer);
    let network = Arc::new(WebNetwork::default());
    let stop = Arc::new(Stop::new(false));
    let (tell, ended) = channel();
    let url = format!("{}/slow", server.address);
    std::thread::spawn({
        let (network, stop) = (network.clone(), stop.clone());
        move || {
            network.get(&url, &stop, &mut |_: &[u8]| true);
            tell.send(Instant::now()).unwrap();
        }
    });
    server.request();
    std::thread::sleep(Duration::from_millis(200));
    assert!(ended.try_recv().is_err(), "it was still waiting");
    let before = Instant::now();
    stop.store(true, SeqCst);
    network.cancel();
    let after = ended.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(after - before < Duration::from_secs(1));
    // Stopped before it began: no request at all.
    assert_eq!(
        network.get(
            &format!("{}/x", server.address),
            &stop,
            &mut |_: &[u8]| { true }
        ),
        None
    );
    assert!(server.requests.try_recv().is_err());
    network.cancel(); // with nothing under way
}

#[test]
fn a_request_without_an_answer_can_be_cancelled() {
    cancelled(|_, _| std::thread::sleep(Duration::from_secs(8)));
}

#[test]
fn a_transfer_that_stalls_can_be_cancelled() {
    cancelled(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nonly some");
        std::thread::sleep(Duration::from_secs(8));
    });
}
