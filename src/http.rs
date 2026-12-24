use std::{cell::RefCell, collections::HashMap, env};

use anyhow::{Result, anyhow};
use reqx::blocking::{Client, ClientBuilder};

use crate::core::{SpotlitError, UpdateProxy, UpdateProxyMode};

const PROXY_ENV_KEYS: &[&str] = &["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"];

pub(crate) fn request_error(error: reqx::Error) -> SpotlitError {
    if error.code() == reqx::ErrorCode::Timeout {
        SpotlitError::NetworkTimeout(error.to_string())
    } else {
        SpotlitError::platform(error)
    }
}

pub(crate) fn proxy_url(
    proxy: &UpdateProxy,
    mut env_var: impl FnMut(&str) -> Option<String>,
) -> Option<String> {
    match proxy.mode {
        UpdateProxyMode::Environment => PROXY_ENV_KEYS
            .iter()
            .filter_map(|name| env_var(name))
            .map(|value| value.trim().to_string())
            .find(|value| !value.is_empty()),
        UpdateProxyMode::Direct => None,
        UpdateProxyMode::Custom => Some(proxy.url.trim().to_string()),
    }
}

pub(crate) fn configure_proxy(
    builder: ClientBuilder,
    proxy: &UpdateProxy,
) -> Result<ClientBuilder> {
    let Some(proxy_url) = proxy_url(proxy, |name| env::var(name).ok()) else {
        return Ok(builder);
    };

    let proxy_uri = proxy_url
        .parse()
        .map_err(|_| anyhow!("Invalid HTTP proxy address"))?;
    Ok(builder.http_proxy(proxy_uri))
}

// Share connections within one source job, never across different proxy selections.
pub(crate) struct SourceHttp {
    proxy: UpdateProxy,
    clients: RefCell<HashMap<&'static str, Client>>,
    cancelled: Option<Box<dyn Fn() -> bool + Send>>,
}

impl SourceHttp {
    pub fn new(proxy: UpdateProxy) -> Self {
        Self {
            proxy,
            clients: RefCell::default(),
            cancelled: None,
        }
    }

    pub fn with_cancel_check(mut self, cancelled: impl Fn() -> bool + Send + 'static) -> Self {
        self.cancelled = Some(Box::new(cancelled));
        self
    }

    pub fn client(
        &self,
        host: &'static str,
        build: impl FnOnce() -> crate::core::Result<ClientBuilder>,
    ) -> crate::core::Result<Client> {
        // Check before reusing a connection for the next page or fallback request.
        if self.cancelled.as_ref().is_some_and(|cancelled| cancelled()) {
            return Err(SpotlitError::platform("source request cancelled"));
        }
        if let Some(client) = self.clients.borrow().get(host) {
            return Ok(client.clone());
        }
        let client = configure_proxy(build()?, &self.proxy)
            .map_err(SpotlitError::platform)?
            .build()
            .map_err(SpotlitError::platform)?;
        self.clients.borrow_mut().insert(host, client.clone());
        Ok(client)
    }
}

pub(crate) fn client_builder(host: &str) -> ClientBuilder {
    let platform = if cfg!(windows) {
        "Windows NT 10.0; Win64; x64"
    } else {
        "X11; Linux x86_64"
    };
    let ua = format!(
        "Mozilla/5.0 ({platform}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/148.0.0.0 Safari/537.36"
    );
    Client::builder(host)
        .try_default_header("User-Agent", &ua)
        .expect("static Chrome User-Agent is a valid header")
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };

    #[test]
    fn cancellation_prevents_reuse_for_the_next_page() {
        const HOST: &str = "https://example.invalid";
        let http = super::SourceHttp::new(Default::default());
        http.client(HOST, || Ok(super::client_builder(HOST)))
            .unwrap();
        let cancelled = http.with_cancel_check(|| true);
        assert!(cancelled.client(HOST, || panic!("cancelled")).is_err());
    }

    #[test]
    fn source_jobs_do_not_share_a_proxy_for_the_same_host() {
        use crate::core::{UpdateProxy, UpdateProxyMode};
        const HOST: &str = "https://example.invalid";
        for _ in 0..2 {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let http = super::SourceHttp::new(UpdateProxy {
                mode: UpdateProxyMode::Custom,
                url: format!("http://{}", listener.local_addr().unwrap()),
            });
            let first = http
                .client(HOST, || Ok(super::client_builder(HOST)))
                .unwrap();
            let cached = http
                .client(HOST, || panic!("job should reuse its own pool"))
                .unwrap();
            drop(first);
            let request = thread::spawn(move || {
                cached
                    .get("/")
                    .request_timeout(Duration::from_secs(2))
                    .send()
                    .is_err()
            });
            listener.set_nonblocking(true).unwrap();
            let start = std::time::Instant::now();
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(start.elapsed() < Duration::from_secs(3));
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(e) => panic!("{e}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut line = String::new();
            BufReader::new(&socket).read_line(&mut line).unwrap();
            assert_eq!(line, "CONNECT example.invalid:443 HTTP/1.1\r\n");
            socket
                .write_all(
                    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            assert!(request.join().unwrap());
        }
    }

    #[test]
    fn sends_one_desktop_chrome_user_agent() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let headers: Vec<_> = BufReader::new(&stream)
                .lines()
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
                .filter_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("user-agent")
                        .then(|| value.trim().to_owned())
                })
                .collect();
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .unwrap();
            headers
        });
        super::client_builder(&host)
            .request_timeout(Duration::from_secs(3))
            .build()
            .unwrap()
            .get("/")
            .send()
            .unwrap();
        let headers = server.join().unwrap();
        let [ua] = headers.as_slice() else {
            panic!("expected exactly one User-Agent: {headers:?}")
        };
        assert!(
            ua.starts_with("Mozilla/5.0 (")
                && ua.contains(" Chrome/")
                && ua.ends_with(" Safari/537.36")
        );
        assert!(!ua.to_ascii_lowercase().contains("spotlit") && !ua.contains("github.com"));
    }
}
