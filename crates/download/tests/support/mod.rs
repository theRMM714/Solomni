use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct RequestRecord {
    pub method: String,
    pub target: String,
    pub headers: BTreeMap<String, String>,
}

impl RequestRecord {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub send: Option<usize>,
    pub without_length: bool,
}

impl Reply {
    pub fn new(status: u16, body: Vec<u8>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body,
            send: None,
            without_length: false,
        }
    }

    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }

    /// 声明完整 Content-Length，但只发 `send` 字节就断开，模拟传输中断。
    pub fn cut(mut self, send: usize) -> Self {
        self.send = Some(send);
        self
    }

    /// 不发 Content-Length，让响应以关闭连接为结束（总长未知）。
    pub fn without_length(mut self) -> Self {
        self.without_length = true;
        self
    }
}

pub struct Server {
    pub base: String,
    pub requests: Arc<Mutex<Vec<RequestRecord>>>,
}

impl Server {
    pub fn url(&self) -> String {
        self.at("asset.bin")
    }

    pub fn at(&self, path: &str) -> String {
        format!("{}/{}", self.base, path.trim_start_matches('/'))
    }

    pub fn requests(&self) -> Vec<RequestRecord> {
        self.requests.lock().unwrap().clone()
    }
}

/// 目的：起一个本机 HTTP/1.1 测试源，每次连接只处理一个请求；断开由关闭连接表达。
pub fn start(handler: impl Fn(&RequestRecord, usize) -> Reply + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
    let address = listener.local_addr().expect("test server address");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let Some(record) = read_request(&mut stream) else {
                continue;
            };
            let index = {
                let mut list = seen.lock().unwrap();
                list.push(record.clone());
                list.len() - 1
            };
            let reply = handler(&record, index);
            write_reply(&mut stream, &reply);
            let _ = stream.shutdown(Shutdown::Both);
        }
    });
    Server {
        base: format!("http://{address}"),
        requests,
    }
}

fn read_request(stream: &mut TcpStream) -> Option<RequestRecord> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let count = stream.read(&mut chunk).ok()?;
        if count == 0 {
            return None;
        }
        bytes.extend_from_slice(&chunk[..count]);
        if bytes.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_owned();
    let target = first.next()?.to_owned();
    let mut headers = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    Some(RequestRecord {
        method,
        target,
        headers,
    })
}

fn write_reply(stream: &mut TcpStream, reply: &Reply) {
    let reason = match reply.status {
        200 => "OK",
        206 => "Partial Content",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        416 => "Range Not Satisfiable",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Status",
    };
    let mut head = format!(
        "HTTP/1.1 {} {reason}\r\nConnection: close\r\n",
        reply.status
    );
    let mut has_length = false;
    for (name, value) in &reply.headers {
        if name.eq_ignore_ascii_case("content-length") {
            has_length = true;
        }
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if !has_length && !reply.without_length {
        head.push_str(&format!("Content-Length: {}\r\n", reply.body.len()));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let count = reply.send.unwrap_or(reply.body.len()).min(reply.body.len());
    let _ = stream.write_all(&reply.body[..count]);
    let _ = stream.flush();
}
