//! 本地前置网关：对客户端说 HTTP/1.1（chunked / SSE），对 Strata CLI 说 HTTP/1.0。
//!
//! Strata 的服务端是 Python 标准库 `http.server`：应答 `HTTP/1.0`，每个响应都带
//! `Connection: close`，流式响应没有长度、靠关闭连接结束。这里把它重新分帧成
//! HTTP/1.1：流式响应按 chunked 逐块转发（hyper 会立刻写出去），非流式响应保留
//! `Content-Length`。流式响应在写失败（客户端断开）时随之关闭上游连接，Strata
//! 依赖这个信号取消生成。
//!
//! 对外端口取配置里的端口（`Profile::port`），CLI 自己绑随机端口（`--port 0`），
//! 实际端口由运行时状态里的 `api_url` 读回，通过 [`GatewayHandle::retarget`] 更新。

use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::HeaderName;
use hyper::server::conn::http1 as server_http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

type BoxError = Box<dyn std::error::Error + Send + Sync>;
type ProxyBody = BoxBody<Bytes, BoxError>;

/// 连接上游（CLI）的超时；生成本身不设超时。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// 正在运行的网关。丢弃它就会通知监听任务退出。
pub struct GatewayHandle {
    /// 每次启动递增，用来丢弃迟到的结束消息。
    pub seq: u64,
    pub external_port: u16,
    pub host: String,
    target: Arc<AtomicU16>,
    stop: Option<oneshot::Sender<()>>,
}

impl GatewayHandle {
    pub fn new(
        seq: u64,
        host: String,
        external_port: u16,
        target: Arc<AtomicU16>,
        stop: oneshot::Sender<()>,
    ) -> Self {
        Self {
            seq,
            host,
            external_port,
            target,
            stop: Some(stop),
        }
    }

    /// 运行时重启后 CLI 换了随机端口，只更新转发目标，不重新绑定对外端口。
    /// 返回更新前的端口，便于只在新旧不同时记一条日志。
    pub fn retarget(&self, port: u16) -> u16 {
        self.target.swap(port, Ordering::Relaxed)
    }
}

impl Drop for GatewayHandle {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

/// 监听对外端口并转发到 `target`（CLI 的随机端口，0 表示服务尚未就绪）。
///
/// 返回 `Some(错误)` 表示异常结束（监听失败等）；正常停止返回 `None`。
pub async fn serve(
    host: String,
    port: u16,
    target: Arc<AtomicU16>,
    mut stop: oneshot::Receiver<()>,
) -> Option<String> {
    // 切换配置时旧监听可能还没释放；短暂重试，避免把可恢复的占用当成永久失败。
    let mut attempt = 0;
    let listener = loop {
        match TcpListener::bind((host.as_str(), port)).await {
            Ok(listener) => break listener,
            Err(error)
                if error.kind() == std::io::ErrorKind::AddrInUse && attempt < 9 =>
            {
                attempt += 1;
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            Err(error) => return Some(format!("无法监听 {host}:{port}（{error}）")),
        }
    };

    let mut connections = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = &mut stop => break,
            accepted = listener.accept() => {
                let (stream, _peer) = match accepted {
                    Ok(pair) => pair,
                    Err(_) => {
                        // 句柄耗尽等持续性错误：别原地空转。
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                };
                let target = target.clone();
                connections.spawn(async move {
                    let service = service_fn(move |request| {
                        let target = target.clone();
                        async move { forward(request, target).await }
                    });
                    let mut builder = server_http1::Builder::new();
                    // 与 Python http.server 的量级对齐，并允许客户端只关写端（读完备后仍等应答）。
                    builder
                        .keep_alive(true)
                        .half_close(true)
                        .max_headers(256)
                        .max_buf_size(64 * 1024)
                        .timer(TokioTimer::new())
                        .header_read_timeout(Some(Duration::from_secs(30)));
                    let _ = builder
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
            // 回收已结束的连接任务，避免只增不减。
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
        }
    }
    connections.shutdown().await;
    None
}

async fn forward(
    request: Request<Incoming>,
    target: Arc<AtomicU16>,
) -> Result<Response<ProxyBody>, Infallible> {
    let port = target.load(Ordering::Relaxed);
    if port == 0 {
        return Ok(error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "the model service is not ready yet",
        ));
    }
    match forward_inner(request, port).await {
        Ok(response) => Ok(response),
        Err(error) => Ok(error_response(
            StatusCode::BAD_GATEWAY,
            &format!("the Strata service is unreachable: {error}"),
        )),
    }
}

async fn forward_inner(
    request: Request<Incoming>,
    port: u16,
) -> Result<Response<ProxyBody>, BoxError> {
    let path = request
        .uri()
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or("/");
    // 源站形式（origin-form）：低层 hyper 客户端会把绝对 URI 原样写进请求行，
    // 而 Python 的 http.server 只按 `/v1/...` 这样的路径路由。
    let uri: hyper::Uri = path.parse()?;

    let mut upstream = Request::builder()
        .method(request.method().clone())
        .uri(uri)
        .version(hyper::Version::HTTP_11);
    let named = named_hop_by_hop(request.headers());
    for (name, value) in request.headers() {
        if is_hop_by_hop(name) || name.as_str() == "expect" || named.contains(name) {
            continue;
        }
        // Host 原样透传：Strata 的 Host 白名单与 Origin 检查都按它判断。
        upstream = upstream.header(name, value);
    }
    let upstream = upstream.body(request.into_body())?;

    let stream = tokio::time::timeout(
        CONNECT_TIMEOUT,
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await??;
    let _ = stream.set_nodelay(true);

    let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
        .max_headers(256)
        .max_buf_size(64 * 1024)
        .handshake(TokioIo::new(stream))
        .await?;
    // 驱动上游连接直到响应体读完；上游每次响应后都会关连接。
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let response = sender.send_request(upstream).await?;
    let (parts, body) = response.into_parts();

    let mut builder = Response::builder()
        .status(parts.status)
        .version(hyper::Version::HTTP_11);
    let named = named_hop_by_hop(&parts.headers);
    for (name, value) in parts.headers.iter() {
        if is_hop_by_hop(name) || named.contains(name) {
            continue;
        }
        builder = builder.header(name, value);
    }
    // 流式响应没有 Content-Length：hyper 会在 HTTP/1.1 上用 chunked 分帧并逐块写出。
    let body = body
        .map_err(|error| -> BoxError { Box::new(error) })
        .boxed();
    Ok(builder.body(body)?)
}

fn error_response(status: StatusCode, message: &str) -> Response<ProxyBody> {
    let body = serde_json::json!({ "error": { "message": message } }).to_string();
    let body = Full::new(Bytes::from(body))
        .map_err(|never| match never {})
        .boxed();
    Response::builder()
        .status(status)
        .version(hyper::Version::HTTP_11)
        .header("Content-Type", "application/json; charset=utf-8")
        .body(body)
        .expect("static response is valid")
}

/// `Connection: X-Foo` 点名的头同样是逐跳头（RFC 9110 7.6.1）。
fn named_hop_by_hop(headers: &hyper::HeaderMap) -> Vec<HeaderName> {
    let mut named = Vec::new();
    for value in headers.get_all(hyper::header::CONNECTION) {
        let Ok(text) = value.to_str() else {
            continue;
        };
        for token in text.split(',') {
            let token = token.trim();
            if token.is_empty() {
                continue;
            }
            if let Ok(name) = HeaderName::from_bytes(token.as_bytes()) {
                named.push(name);
            }
        }
    }
    named
}

/// 逐跳头不能跨连接转发（RFC 9110 7.6.1）；`Expect` 也由本跳处理。
fn is_hop_by_hop(name: &HeaderName) -> bool {
    matches!(
        name.as_str(),
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "proxy-connection"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// 一个说 HTTP/1.0 的假上游：流式路径没有长度、靠关连接结束，普通路径带 Content-Length。
    async fn mock_upstream(seen: Arc<Mutex<Vec<String>>>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let seen = seen.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut piece = [0u8; 1024];
                    loop {
                        let read = stream.read(&mut piece).await.unwrap_or(0);
                        if read == 0 {
                            return;
                        }
                        buf.extend_from_slice(&piece[..read]);
                        if buf.windows(4).any(|window| window == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    seen.lock().unwrap().push(text.clone());
                    let path = text
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .to_owned();
                    if path.starts_with("/stream") {
                        let head = "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(head.as_bytes()).await;
                        for chunk in ["data: one\n\n", "data: two\n\n", "data: [DONE]\n\n"] {
                            let _ = stream.write_all(chunk.as_bytes()).await;
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                    } else {
                        let body = br#"{"a":1}"#;
                        let head = format!(
                            "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes()).await;
                        let _ = stream.write_all(body).await;
                    }
                    let _ = stream.shutdown().await;
                });
            }
        });
        port
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    async fn request(port: u16, path: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: example.test\r\nConnection: close, X-Hop\r\nX-Hop: secret\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        stream.read_to_end(&mut out).await.unwrap_or(0);
        String::from_utf8_lossy(&out).into_owned()
    }

    #[tokio::test]
    async fn reframes_http10_streaming_as_http11_chunked() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let upstream = mock_upstream(seen.clone()).await;
        let external = free_port();
        let target = Arc::new(AtomicU16::new(upstream));
        let (stop, stop_rx) = oneshot::channel();
        let handle = tokio::spawn(serve(
            "127.0.0.1".to_owned(),
            external,
            target.clone(),
            stop_rx,
        ));
        for _ in 0..200 {
            if TcpStream::connect(("127.0.0.1", external)).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        // 流式：HTTP/1.1 + chunked，没有 Content-Length，结尾是终止块。
        let streamed = request(external, "/stream").await;
        let lower = streamed.to_ascii_lowercase();
        assert!(streamed.starts_with("HTTP/1.1 200"), "{streamed}");
        assert!(lower.contains("transfer-encoding: chunked"), "{streamed}\nseen={seen:?}");
        assert!(!lower.contains("content-length:"), "{streamed}");
        assert!(streamed.contains("data: one"), "{streamed}");
        assert!(streamed.ends_with("0\r\n\r\n"), "{streamed:?}");

        // 非流式：Content-Length 原样保留。
        let json = request(external, "/json").await;
        let lower = json.to_ascii_lowercase();
        assert!(json.starts_with("HTTP/1.1 200"), "{json}");
        assert!(lower.contains("content-length: 7"), "{json}");
        assert!(!lower.contains("transfer-encoding"), "{json}");
        assert!(json.ends_with(r#"{"a":1}"#), "{json}");

        // Host 原样透传（Strata 的 Host/Origin 检查依赖它），Connection 点名的头被剥掉。
        let seen = seen.lock().unwrap();
        assert!(
            seen.iter()
                .all(|request| request.to_ascii_lowercase().contains("host: example.test")),
            "{seen:?}"
        );
        assert!(
            seen.iter()
                .all(|request| !request.to_ascii_lowercase().contains("x-hop")),
            "{seen:?}"
        );
        drop(seen);

        // 服务未就绪（目标端口 0）：503，而不是去连一个不存在的端口。
        target.store(0, Ordering::Relaxed);
        let unavailable = request(external, "/json").await;
        assert!(unavailable.starts_with("HTTP/1.1 503"), "{unavailable}");

        let _ = stop.send(());
        let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
    }

    /// 手动联调：`STRATA_GW_UPSTREAM=<真实 Strata 端口> cargo test --bin strata-base-ui against_live_strata -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "manual: needs a running Strata server (STRATA_GW_UPSTREAM)"]
    async fn against_live_strata() {
        let upstream: u16 = std::env::var("STRATA_GW_UPSTREAM")
            .expect("STRATA_GW_UPSTREAM")
            .parse()
            .expect("port");
        let external = free_port();
        let target = Arc::new(AtomicU16::new(upstream));
        let (stop, stop_rx) = oneshot::channel();
        let handle = tokio::spawn(serve(
            "127.0.0.1".to_owned(),
            external,
            target,
            stop_rx,
        ));
        for _ in 0..200 {
            if TcpStream::connect(("127.0.0.1", external)).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let body = r#"{"model":"qwen3.8-flash-next","stream":true,"messages":[{"role":"user","content":"hi"}],"max_tokens":8}"#;
        let mut stream = TcpStream::connect(("127.0.0.1", external)).await.unwrap();
        let request = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{external}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        stream.read_to_end(&mut out).await.unwrap_or(0);
        let text = String::from_utf8_lossy(&out).into_owned();
        println!("{text}");
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        assert!(
            text.to_ascii_lowercase().contains("transfer-encoding: chunked"),
            "{text}"
        );
        assert!(text.contains("data: "), "{text}");
        assert!(text.ends_with("0\r\n\r\n"), "{text:?}");
        let _ = stop.send(());
        let _ = tokio::time::timeout(Duration::from_secs(2), handle).await;
    }
}

