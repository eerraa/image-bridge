//! A tiny HTTP server that imitates the Images API on a loopback port.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct Received {
    pub method: String,
    pub path: String,
    /// Lower-case names.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Received {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone)]
pub enum Reply {
    Json(u16, String),
    /// A 429 with a Retry-After header.
    Limited(u64, String),
    Redirect(String),
    /// Read the request, then drop the connection without answering.
    Hangup,
    /// Read the request, then stay silent.
    Stall,
    /// Announce a longer body than is sent.
    CutOff(u16),
}

pub struct Server {
    pub url: String,
    received: Arc<Mutex<Vec<Received>>>,
}

impl Server {
    pub fn start(
        port: u16,
        handler: impl Fn(&Received) -> Reply + Send + Sync + 'static,
    ) -> Server {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind a loopback port");
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let received = Arc::new(Mutex::new(Vec::new()));
        let log = received.clone();
        let handler = Arc::new(handler);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (log, handler) = (log.clone(), handler.clone());
                std::thread::spawn(move || {
                    let _ = serve(stream, &log, &*handler);
                });
            }
        });
        Server { url, received }
    }

    pub fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }
}

fn serve(
    stream: TcpStream,
    log: &Mutex<Vec<Received>>,
    handler: &dyn Fn(&Received) -> Reply,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.trim().split_once(':') {
            headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    let mut request = Received {
        method,
        path,
        headers,
        body: Vec::new(),
    };
    let length = request
        .header("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    request.body = vec![0; length];
    reader.read_exact(&mut request.body)?;
    log.lock().unwrap().push(request.clone());

    let mut stream = stream;
    let mut head = |status: u16, extra: &str, length: usize| {
        write!(
            stream,
            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\nx-request-id: req-fake\r\n\
             {extra}content-length: {length}\r\nconnection: close\r\n\r\n"
        )
    };
    match handler(&request) {
        Reply::Json(status, body) => {
            head(status, "", body.len())?;
            stream.write_all(body.as_bytes())?;
        }
        Reply::Limited(seconds, body) => {
            head(429, &format!("retry-after: {seconds}\r\n"), body.len())?;
            stream.write_all(body.as_bytes())?;
        }
        Reply::Redirect(to) => head(307, &format!("location: {to}\r\n"), 0)?,
        Reply::CutOff(status) => {
            head(status, "", 5000)?;
            stream.write_all(b"{\"error\":{\"code\":\"moderation_blocked\"")?;
        }
        Reply::Hangup => {}
        Reply::Stall => std::thread::sleep(std::time::Duration::from_secs(60)),
    }
    stream.flush()
}
